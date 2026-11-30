//! Las dos OSC que atiende el propio terminal (véase [`super::intercept`]):
//!
//! - OSC 52, `ESC ] 52 ; c ; <base64> ST`: el servidor pone un texto en el
//!   portapapeles de este equipo. Las peticiones de lectura (`52;c;?`) no se
//!   contestan nunca: el servidor no puede leer el portapapeles.
//! - OSC 8, `ESC ] 8 ; params ; URI ST texto ESC ] 8 ; ; ST`: el texto es un
//!   enlace a esa dirección. Solo se admiten las mismas direcciones que los
//!   enlaces que se reconocen solos (http, https y ftp).

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::trf;

/// Lo más que se copia al portapapeles de una vez (ya decodificado).
pub const MAX_CLIPBOARD: usize = 1024 * 1024;
/// Lo más que puede ocupar una OSC 52 (`52;` + selección + base64).
pub const CLIPBOARD_LIMIT: usize = MAX_CLIPBOARD.div_ceil(3) * 4 + 32;
/// Longitud máxima de la dirección de un enlace (la misma que la de los
/// enlaces que se reconocen solos).
pub const MAX_URI: usize = 2048;
/// Lo más que puede ocupar una OSC 8 (`8;` + parámetros + dirección).
pub const LINK_LIMIT: usize = MAX_URI + 512;
/// Longitud máxima del identificador de un enlace (`id=…`).
const MAX_LINK_ID: usize = 250;

/// Qué hacer cuando el servidor quiere copiar algo al portapapeles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ClipboardPolicy {
    #[default]
    #[serde(rename = "permitir")]
    Allow,
    #[serde(rename = "preguntar")]
    Ask,
    #[serde(rename = "no_permitir")]
    Deny,
}

impl ClipboardPolicy {
    pub const ALL: [ClipboardPolicy; 3] = [Self::Allow, Self::Ask, Self::Deny];

    pub fn label(self) -> &'static str {
        match self {
            Self::Allow => tr("Permitir"),
            Self::Ask => tr("Preguntar"),
            Self::Deny => tr("No permitir"),
        }
    }
}

/// Lo que pide una OSC 52.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardRequest {
    /// Copiar este texto.
    Write(String),
    /// Leer el portapapeles: nunca se contesta.
    Read,
    /// Más de [`MAX_CLIPBOARD`]: no se copia.
    TooBig,
    /// Mal formada, base64 que no lo es, texto que no es UTF-8 o vacío: se
    /// descarta sin más.
    Invalid,
}

/// Interpreta el contenido de una OSC 52 (`52;c;aG9sYQ==`).
pub fn parse_clipboard(payload: &[u8]) -> ClipboardRequest {
    let mut parts = payload.splitn(3, |b| *b == b';');
    let (Some(b"52"), Some(selection), Some(data)) = (parts.next(), parts.next(), parts.next())
    else {
        return ClipboardRequest::Invalid;
    };
    // Portapapeles (c), selección primaria (p), secundaria (q), la de
    // siempre (s) o los búferes de corte (0-7); vacío, la de siempre. Aquí
    // solo hay un portapapeles: todas van a él.
    if !selection.iter().all(|b| b"cpqs01234567".contains(b)) {
        return ClipboardRequest::Invalid;
    }
    if data == b"?" {
        return ClipboardRequest::Read;
    }
    if data.is_empty() {
        return ClipboardRequest::Invalid;
    }
    if data.len() > MAX_CLIPBOARD.div_ceil(3) * 4 {
        return ClipboardRequest::TooBig;
    }
    // Con o sin el relleno «=» del final: los dos se ven por ahí.
    let engine = base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );
    let Ok(bytes) = engine.decode(data) else {
        return ClipboardRequest::Invalid;
    };
    if bytes.len() > MAX_CLIPBOARD {
        return ClipboardRequest::TooBig;
    }
    match String::from_utf8(bytes) {
        Ok(text) if !text.is_empty() => ClipboardRequest::Write(text),
        _ => ClipboardRequest::Invalid,
    }
}

/// Aviso para la barra de estado cuando el servidor copia algo.
pub fn copied_notice(text: &str) -> String {
    trf!(
        "El servidor ha copiado {n} caracteres al portapapeles",
        n = text.chars().count()
    )
}

/// Lo que pide una OSC 8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkCommand {
    /// El texto que siga es un enlace a `uri`. Los fragmentos con el mismo
    /// `id` (y la misma dirección) son un solo enlace.
    Open { uri: String, id: Option<String> },
    /// Fin del enlace (dirección vacía), o una OSC 8 mal formada: lo que
    /// siga ya no es enlace.
    Close,
    /// Una dirección que no se admite (otro esquema, demasiado larga,
    /// caracteres raros): lo que siga no es enlace.
    Rejected,
}

/// Interpreta el contenido de una OSC 8 (`8;id=x;https://…`).
pub fn parse_link(payload: &[u8]) -> LinkCommand {
    let mut parts = payload.splitn(3, |b| *b == b';');
    // (La dirección puede llevar «;»: es todo lo que sigue al segundo.)
    let (Some(b"8"), Some(params), Some(uri)) = (parts.next(), parts.next(), parts.next()) else {
        return LinkCommand::Close;
    };
    if uri.is_empty() {
        return LinkCommand::Close;
    }
    // Una dirección va en ASCII imprimible (lo demás, con %XX).
    let Ok(uri) = std::str::from_utf8(uri) else {
        return LinkCommand::Rejected;
    };
    if uri.len() > MAX_URI || !crate::highlight::is_safe_url(uri) {
        return LinkCommand::Rejected;
    }
    let id = std::str::from_utf8(params)
        .ok()
        .into_iter()
        .flat_map(|params| params.split(':'))
        .find_map(|param| param.strip_prefix("id="))
        .filter(|id| {
            !id.is_empty() && id.len() <= MAX_LINK_ID && id.chars().all(|c| c.is_ascii_graphic())
        })
        .map(str::to_string);
    LinkCommand::Open {
        uri: uri.to_string(),
        id,
    }
}

/// Equipo de una dirección (`https://ana@web.ejemplo:8443/x` → `web.ejemplo`),
/// en minúsculas.
pub fn host_of(uri: &str) -> Option<String> {
    let rest = &uri[uri.find("://")? + 3..];
    let authority = rest.split(['/', '?', '#']).next()?;
    // Lo que va antes de «@» es el usuario: `https://banco.es@otro.com`
    // lleva a otro.com.
    let host = authority.rsplit('@').next()?;
    let host = if host.starts_with('[') {
        // IPv6: [::1]:8080
        &host[..host.find(']').map_or(host.len(), |end| end + 1)]
    } else {
        host.split(':').next()?
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// Extensiones de fichero habituales: un texto como «README.md» o
/// «notas.txt» no es una dirección, aunque lo parezca.
const FILE_EXTENSIONS: &[&str] = &[
    "md", "txt", "rs", "py", "sh", "json", "log", "conf", "cfg", "yml", "yaml", "toml", "lock",
    "html", "htm", "js", "ts", "css", "xml", "csv", "pdf", "png", "jpg", "jpeg", "gif", "svg",
    "zip", "gz", "tar", "tgz", "xz", "deb", "rpm", "exe", "dll", "so", "c", "h", "cpp", "hpp",
    "go", "rb", "java", "kt", "php", "sql", "ini", "bak", "tmp", "iso", "img", "out", "o",
];

/// Equipo que aparenta el texto de un enlace, si parece una dirección:
/// empieza por `esquema://` o por `www.`, o es un nombre con puntos
/// (`banco.es`, `ejemplo.com/entrar`).
pub fn shown_host(text: &str) -> Option<String> {
    let text = text
        .trim()
        .trim_matches(|c: char| matches!(c, '<' | '>' | '(' | ')' | '[' | ']' | '"' | '\''));
    if text.contains(char::is_whitespace) || text.is_empty() {
        return None;
    }
    if text.contains("://") {
        return host_of(text);
    }
    let name = text.split(['/', '?', '#']).next()?;
    let name = name.split(':').next()?.trim_end_matches('.').to_lowercase();
    let labels: Vec<&str> = name.split('.').collect();
    let looks_like_a_name = labels.len() >= 2
        && labels
            .iter()
            .all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'));
    let tld = labels.last().copied().unwrap_or_default();
    let tld_ok = tld.chars().count() >= 2 && tld.chars().all(char::is_alphabetic);
    let www = name.starts_with("www.");
    (looks_like_a_name && tld_ok && (www || !FILE_EXTENSIONS.contains(&tld))).then_some(name)
}

/// Si el texto de un enlace aparenta llevar a un sitio distinto del de su
/// dirección real, el equipo que aparenta. Llevar a un subdominio de lo que
/// se ve (`ejemplo.com` → `docs.ejemplo.com`) no cuenta.
pub fn misleading(text: &str, uri: &str) -> Option<String> {
    let shown = shown_host(text)?;
    let real = host_of(uri).unwrap_or_default();
    let bare = |host: &str| host.strip_prefix("www.").unwrap_or(host).to_string();
    let (shown_bare, real_bare) = (bare(&shown), bare(&real));
    let same = shown_bare == real_bare || real_bare.ends_with(&format!(".{shown_bare}"));
    (!same).then_some(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(text: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(text)
    }

    #[test]
    fn clipboard_requests_are_validated() {
        let write = |payload: String| parse_clipboard(payload.as_bytes());
        assert_eq!(
            write(format!("52;c;{}", b64("hola"))),
            ClipboardRequest::Write("hola".into())
        );
        // Selección vacía o primaria, y sin relleno.
        assert_eq!(
            write(format!("52;;{}", b64("año"))),
            ClipboardRequest::Write("año".into())
        );
        assert_eq!(
            write("52;p;aG9sYQ".into()),
            ClipboardRequest::Write("hola".into())
        );
        // Leer: nunca.
        assert_eq!(write("52;c;?".into()), ClipboardRequest::Read);
        assert_eq!(write("52;;?".into()), ClipboardRequest::Read);
        // Base64 que no lo es, selección rara, sin datos, mal formada o
        // binario que no es texto.
        for bad in [
            "52;c;no es base64!",
            "52;c;aG9s*A==",
            "52;x;aG9sYQ==",
            "52;c;",
            "52;c",
            "52",
            "8;;aG9sYQ==",
        ] {
            assert_eq!(write(bad.into()), ClipboardRequest::Invalid, "{bad}");
        }
        assert_eq!(
            write(format!(
                "52;c;{}",
                base64::engine::general_purpose::STANDARD.encode([0xff, 0xfe, 0])
            )),
            ClipboardRequest::Invalid
        );
        // Justo en el límite cabe; un byte más, no.
        let most = "x".repeat(MAX_CLIPBOARD);
        assert_eq!(
            write(format!("52;c;{}", b64(&most))),
            ClipboardRequest::Write(most.clone())
        );
        assert!(format!("52;c;{}", b64(&most)).len() <= CLIPBOARD_LIMIT);
        assert_eq!(
            write(format!("52;c;{}", b64(&format!("{most}x")))),
            ClipboardRequest::TooBig
        );
        assert_eq!(
            copied_notice("año"),
            "El servidor ha copiado 3 caracteres al portapapeles"
        );
    }

    #[test]
    fn links_only_go_to_web_addresses() {
        assert_eq!(
            parse_link(b"8;;https://ejemplo.com/a;b?c=1"),
            LinkCommand::Open {
                uri: "https://ejemplo.com/a;b?c=1".into(),
                id: None
            }
        );
        assert_eq!(
            parse_link(b"8;foo=1:id=tmux1;http://x.org"),
            LinkCommand::Open {
                uri: "http://x.org".into(),
                id: Some("tmux1".into())
            }
        );
        assert_eq!(parse_link(b"8;;"), LinkCommand::Close);
        assert_eq!(parse_link(b"8;id=x;"), LinkCommand::Close);
        // Mal formada: se toma como un cierre.
        assert_eq!(parse_link(b"8;https://x.org"), LinkCommand::Close);
        assert_eq!(parse_link(b"8"), LinkCommand::Close);
        // Esquemas que no se abren nunca, espacios, controles, demasiado largo.
        for bad in [
            "8;;file:///etc/passwd",
            "8;;file://web/home/ana/notas.txt",
            "8;;javascript:alert(1)",
            "8;;ssh://root@web",
            "8;;mailto:ana@ejemplo.com",
            "8;;https://ejemplo.com/a b",
            "8;;https://ejemplo.com/\u{7f}",
            "8;;https://",
            "8;;-https://x.org",
        ] {
            assert_eq!(parse_link(bad.as_bytes()), LinkCommand::Rejected, "{bad}");
        }
        let long = format!("8;;https://ejemplo.com/{}", "a".repeat(MAX_URI));
        assert_eq!(parse_link(long.as_bytes()), LinkCommand::Rejected);
        assert!(long.len() <= LINK_LIMIT);
        assert_eq!(parse_link(b"8;;https://x.org/\xff"), LinkCommand::Rejected);
    }

    #[test]
    fn link_texts_that_pretend_another_address_are_spotted() {
        assert_eq!(
            host_of("https://ana@Web.Ejemplo:8443/x?y#z").as_deref(),
            Some("web.ejemplo")
        );
        assert_eq!(
            host_of("https://banco.es@otro.com/").as_deref(),
            Some("otro.com")
        );
        assert_eq!(host_of("http://[::1]:80/").as_deref(), Some("[::1]"));
        // Lo que dice el texto frente a adónde lleva.
        let cases = [
            (
                "https://banco.es/entrar",
                "https://banco.es.malo.io/",
                Some("banco.es"),
            ),
            ("www.banco.es", "https://otro.com", Some("www.banco.es")),
            ("banco.es", "https://banco-es.com", Some("banco.es")),
            (
                "(github.com)",
                "https://github.com.evil.io",
                Some("github.com"),
            ),
            (
                "https://banco.es",
                "https://banco.es@otro.com",
                Some("banco.es"),
            ),
            // Mismo sitio, con o sin www, o un subdominio suyo: bien.
            ("ejemplo.com", "https://www.ejemplo.com/a", None),
            ("www.ejemplo.com", "https://ejemplo.com", None),
            ("github.com", "https://gist.github.com/x", None),
            ("HTTPS://GitHub.com/x", "https://github.com/y", None),
            // Textos que no son direcciones.
            ("pulsa aquí", "https://otro.com", None),
            ("README.md", "https://github.com/ana/README.md", None),
            ("notas.txt", "https://otro.com", None),
            ("versión 1.2", "https://otro.com", None),
            ("1.2.3", "https://otro.com", None),
            ("", "https://otro.com", None),
        ];
        for (text, uri, expected) in cases {
            assert_eq!(misleading(text, uri).as_deref(), expected, "{text} → {uri}");
        }
    }
}
