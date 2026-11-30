//! Respuestas del servidor FTP (RFC 959): un código de tres cifras y un
//! texto, en una línea (`226 Hecho`) o en varias (`211-…` hasta `211 …`).
//!
//! Lo que llega del servidor no es de fiar: las líneas y las respuestas
//! tienen un tamaño máximo, y lo que no tiene la forma esperada es un error.

use anyhow::{Result, bail};
use tokio::io::{AsyncBufRead, AsyncBufReadExt};

use crate::i18n::tr;

/// Longitud máxima de una línea de respuesta (sin el salto de línea).
pub const MAX_LINE: usize = 8 * 1024;
/// Líneas como mucho de una respuesta (las de `FEAT` o `HELP` son unas
/// decenas).
pub const MAX_LINES: usize = 1000;
/// Texto como mucho en los mensajes de error que citan al servidor.
const MAX_QUOTE: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub code: u16,
    /// El texto de cada línea, sin el código de la primera ni de la última.
    pub lines: Vec<String>,
}

impl Reply {
    /// 1xx: preliminar (la orden sigue en marcha).
    pub fn is_preliminary(&self) -> bool {
        self.code / 100 == 1
    }

    /// 2xx: terminada bien.
    pub fn is_ok(&self) -> bool {
        self.code / 100 == 2
    }

    /// 3xx: falta algo (la contraseña, el destino de un renombrado…).
    pub fn is_intermediate(&self) -> bool {
        self.code / 100 == 3
    }

    /// La primera línea (la que casi siempre lleva el dato).
    pub fn first(&self) -> &str {
        self.lines.first().map_or("", String::as_str)
    }

    /// La respuesta como se cita en un error: código y texto, en una línea
    /// corta y sin caracteres de control.
    pub fn quote(&self) -> String {
        let text: String = self
            .lines
            .iter()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(MAX_QUOTE)
            .collect();
        if text.is_empty() {
            self.code.to_string()
        } else {
            format!("{} {}", self.code, text.trim())
        }
    }
}

/// El código y lo que lo sigue (`' '`, `'-'` o nada) al principio de una
/// línea.
fn code_of(line: &str) -> Option<(u16, Option<u8>)> {
    let bytes = line.as_bytes();
    if bytes.len() < 3 || !bytes[..3].iter().all(u8::is_ascii_digit) {
        return None;
    }
    if !(b'1'..=b'5').contains(&bytes[0]) {
        return None;
    }
    let code = u16::from(bytes[0] - b'0') * 100
        + u16::from(bytes[1] - b'0') * 10
        + u16::from(bytes[2] - b'0');
    match bytes.get(3) {
        None => Some((code, None)),
        Some(&sep @ (b' ' | b'-')) => Some((code, Some(sep))),
        Some(_) => None,
    }
}

/// Junta las líneas de una respuesta.
#[derive(Debug, Default)]
pub struct Parser {
    /// Respuesta de varias líneas a medias: su código y lo leído.
    pending: Option<(u16, Vec<String>)>,
}

impl Parser {
    /// Añade una línea (sin el salto de línea). Devuelve la respuesta en
    /// cuanto está completa.
    pub fn push(&mut self, line: &str) -> Result<Option<Reply>> {
        let line = line.strip_suffix('\r').unwrap_or(line);
        match &mut self.pending {
            None => match code_of(line) {
                Some((code, Some(b'-'))) => {
                    self.pending = Some((code, vec![line[4..].to_string()]));
                    Ok(None)
                }
                Some((code, _)) => Ok(Some(Reply {
                    code,
                    lines: vec![line.get(4..).unwrap_or("").to_string()],
                })),
                None => bail!(
                    "{}",
                    crate::trf!("Respuesta FTP no válida: {line}", line = quote_line(line))
                ),
            },
            Some((code, lines)) => {
                let end = matches!(
                    code_of(line),
                    Some((other, sep)) if other == *code && sep != Some(b'-')
                );
                if lines.len() >= MAX_LINES {
                    bail!("{}", tr("Respuesta FTP demasiado larga"));
                }
                if end {
                    lines.push(line.get(4..).unwrap_or("").to_string());
                    let (code, lines) = self.pending.take().expect("pendiente");
                    return Ok(Some(Reply { code, lines }));
                }
                // Las intermedias pueden repetir el código con guion.
                let text = match code_of(line) {
                    Some((other, Some(b'-'))) if other == *code => &line[4..],
                    _ => line,
                };
                lines.push(text.to_string());
                Ok(None)
            }
        }
    }
}

/// Una línea del servidor, acortada y sin caracteres de control, para
/// citarla en un error.
fn quote_line(line: &str) -> String {
    line.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(80)
        .collect()
}

/// Lee una línea de como mucho `max` bytes (sin contar el salto). `None`
/// si la conexión se ha cerrado sin dejar nada a medias.
pub async fn read_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max: usize,
) -> Result<Option<String>> {
    let mut line = Vec::new();
    loop {
        let buf = reader.fill_buf().await?;
        if buf.is_empty() {
            if line.is_empty() {
                return Ok(None);
            }
            bail!("{}", tr("El servidor cerró la conexión a media respuesta"));
        }
        match buf.iter().position(|&b| b == b'\n') {
            Some(i) => {
                line.extend_from_slice(&buf[..i]);
                reader.consume(i + 1);
                break;
            }
            None => {
                let n = buf.len();
                line.extend_from_slice(buf);
                reader.consume(n);
            }
        }
        if line.len() > max {
            bail!(
                "{}",
                tr("Línea demasiado larga en la respuesta del servidor FTP")
            );
        }
    }
    if line.len() > max {
        bail!(
            "{}",
            tr("Línea demasiado larga en la respuesta del servidor FTP")
        );
    }
    Ok(Some(String::from_utf8_lossy(&line).into_owned()))
}

/// Lee una respuesta entera.
pub async fn read_reply<R: AsyncBufRead + Unpin>(reader: &mut R) -> Result<Reply> {
    let mut parser = Parser::default();
    loop {
        let Some(line) = read_line(reader, MAX_LINE).await? else {
            bail!("{}", tr("El servidor FTP cerró la conexión"));
        };
        if let Some(reply) = parser.push(&line)? {
            return Ok(reply);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(lines: &[&str]) -> Vec<Reply> {
        let mut parser = Parser::default();
        let mut out = vec![];
        for line in lines {
            if let Some(reply) = parser.push(line).unwrap() {
                out.push(reply);
            }
        }
        assert!(parser.pending.is_none(), "respuesta a medias");
        out
    }

    #[test]
    fn single_and_multiline_replies() {
        let replies = parse(&[
            "220 (vsFTPd 3.0.5)\r",
            "211-Features:",
            " EPSV",
            " MLST type*;size*;modify*;",
            "211-Algunos servidores repiten el código",
            "211 End",
            "230",
        ]);
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0].code, 220);
        assert_eq!(replies[0].first(), "(vsFTPd 3.0.5)");
        assert_eq!(replies[1].code, 211);
        assert_eq!(
            replies[1].lines,
            [
                "Features:",
                " EPSV",
                " MLST type*;size*;modify*;",
                "Algunos servidores repiten el código",
                "End"
            ]
        );
        assert!(replies[1].is_ok());
        assert_eq!(replies[2].code, 230);
        assert_eq!(replies[2].quote(), "230");
    }

    #[test]
    fn a_multiline_reply_ends_only_with_its_own_code() {
        // Dentro puede haber líneas que parecen otras respuestas.
        let replies = parse(&[
            "250-Listado:",
            "226 esto no termina nada",
            "250-tampoco esto",
            "250 Fin",
        ]);
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].lines.len(), 4);
        assert_eq!(replies[0].lines[1], "226 esto no termina nada");
    }

    #[test]
    fn garbage_is_an_error() {
        for bad in ["hola", "22 corto", "220x", "620 no existe", "", "abc def"] {
            assert!(Parser::default().push(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn replies_are_bounded() {
        let mut parser = Parser::default();
        parser.push("211-mucho").unwrap();
        let mut failed = false;
        for _ in 0..=MAX_LINES {
            if parser.push(" otra línea").is_err() {
                failed = true;
                break;
            }
        }
        assert!(failed, "una respuesta sin fin no se acepta");
    }

    #[test]
    fn quotes_are_short_and_clean() {
        let reply = Reply {
            code: 550,
            lines: vec![format!("No\u{1b}[31m {}", "x".repeat(1000))],
        };
        let quote = reply.quote();
        assert!(quote.starts_with("550 No"));
        assert!(!quote.contains('\u{1b}'));
        assert!(quote.chars().count() < 320);
    }

    #[tokio::test]
    async fn lines_are_read_with_a_limit() {
        let data = b"220 hola\r\n331-a\r\n331 b\r\n".to_vec();
        let mut reader = tokio::io::BufReader::new(&data[..]);
        assert_eq!(read_reply(&mut reader).await.unwrap().code, 220);
        let reply = read_reply(&mut reader).await.unwrap();
        assert_eq!((reply.code, reply.lines.len()), (331, 2));
        assert!(read_reply(&mut reader).await.is_err(), "conexión cerrada");

        // Una línea enorme (o sin fin) no se acumula.
        let huge = vec![b'2'; MAX_LINE * 4];
        let mut reader = tokio::io::BufReader::with_capacity(512, &huge[..]);
        assert!(read_reply(&mut reader).await.is_err());
        // Y una respuesta cortada a medias tampoco vale.
        let cut = b"211-empieza\r\n y no acaba".to_vec();
        let mut reader = tokio::io::BufReader::new(&cut[..]);
        assert!(read_reply(&mut reader).await.is_err());
    }
}
