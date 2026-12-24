//! El programa que va dentro de un `.tar.gz` o de un `.zip`: lo justo para
//! sacar **un** fichero de la raíz de un paquete de los nuestros.
//!
//! No es un descompresor general, y a propósito: no escribe nada en disco
//! (devuelve los bytes), así que no hay rutas ni enlaces que puedan ir a
//! ninguna parte, y ante cualquier cosa que no espere se niega. El paquete
//! llega aquí ya comprobado con la firma; esto solo evita que uno mal hecho
//! acabe a medias.

use std::io::Read;

use flate2::Crc;
use flate2::read::{DeflateDecoder, GzDecoder};

/// Lo más que puede medir el programa (el de hoy no llega a 100 MB).
const MAX_PROGRAM: u64 = 768 * 1024 * 1024;
/// Lo más que mide un nombre en las cabeceras largas de tar.
const MAX_NAME: u64 = 64 * 1024;

const BLOCK: usize = 512;

/// Por qué no se ha podido abrir: solo para el detalle técnico.
type Result<T> = std::result::Result<T, String>;

/// El nombre de dentro del paquete sin el `./` con que lo escribe `tar`.
fn plain(name: &str) -> &str {
    name.strip_prefix("./").unwrap_or(name)
}

/// Lee `size` bytes justos.
fn take(reader: &mut impl Read, size: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    reader
        .take(size)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 == size {
        Ok(data)
    } else {
        Err("tar: se acaba antes de tiempo".into())
    }
}

/// Se salta `size` bytes.
fn skip(reader: &mut impl Read, size: u64) -> Result<()> {
    let skipped =
        std::io::copy(&mut reader.take(size), &mut std::io::sink()).map_err(|e| e.to_string())?;
    if skipped == size {
        Ok(())
    } else {
        Err("tar: se acaba antes de tiempo".into())
    }
}

/// Un número de una cabecera de tar: en octal, o en binario si no cabe.
fn number(field: &[u8]) -> Result<u64> {
    if field.first().is_some_and(|b| b & 0x80 != 0) {
        // (Los de más de 8 GB: ninguno nuestro llega.)
        return Err("tar: un tamaño fuera de lugar".into());
    }
    let text: String = field
        .iter()
        .take_while(|b| **b != 0)
        .map(|b| char::from(*b))
        .collect();
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(text, 8).map_err(|_| "tar: un número que no lo es".to_string())
}

/// Un texto de una cabecera de tar, hasta su primer nulo.
fn text(field: &[u8]) -> String {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

/// ¿Cuadra la suma de la cabecera?
fn checksum_matches(header: &[u8]) -> bool {
    let sum: u64 = header
        .iter()
        .enumerate()
        // (Su propio campo cuenta como espacios.)
        .map(|(at, byte)| {
            u64::from(if (148..156).contains(&at) {
                b' '
            } else {
                *byte
            })
        })
        .sum();
    number(&header[148..156]).is_ok_and(|expected| expected == sum)
}

/// Lo que cambian las cabeceras «pax» de la entrada siguiente.
#[derive(Default)]
struct Override {
    name: Option<String>,
    size: Option<u64>,
}

impl Override {
    /// Registros `largo clave=valor\n`.
    fn read_pax(&mut self, mut data: &[u8]) -> Result<()> {
        let bad = || "tar: una cabecera pax que no se entiende".to_string();
        while !data.is_empty() {
            let space = data.iter().position(|b| *b == b' ').ok_or_else(bad)?;
            let length: usize = std::str::from_utf8(&data[..space])
                .ok()
                .and_then(|n| n.parse().ok())
                .ok_or_else(bad)?;
            if length <= space + 1 || length > data.len() || data[length - 1] != b'\n' {
                return Err(bad());
            }
            let record = String::from_utf8_lossy(&data[space + 1..length - 1]).into_owned();
            data = &data[length..];
            match record.split_once('=') {
                Some(("path", value)) => self.name = Some(value.to_string()),
                Some(("size", value)) => self.size = Some(value.parse().map_err(|_| bad())?),
                Some(_) => {}
                None => return Err(bad()),
            }
        }
        Ok(())
    }
}

/// Saca `program` de un `.tar.gz`.
pub fn from_tar_gz(data: &[u8], program: &str) -> Result<Vec<u8>> {
    let mut reader = GzDecoder::new(data);
    let mut found = None;
    let mut next = Override::default();
    loop {
        let header = take(&mut reader, BLOCK as u64)?;
        if header.iter().all(|b| *b == 0) {
            // El final son dos bloques vacíos. Lo que quede se lee entero:
            // así se comprueba también la suma del gzip.
            std::io::copy(&mut reader, &mut std::io::sink()).map_err(|e| e.to_string())?;
            break;
        }
        if !checksum_matches(&header) {
            return Err("tar: la suma de una cabecera no cuadra".into());
        }
        let class = header[156];
        let size = number(&header[124..136])?;
        let padding = |size: u64| (BLOCK as u64 - size % BLOCK as u64) % BLOCK as u64;
        // Cabeceras que hablan de la entrada que viene detrás.
        if matches!(class, b'x' | b'g' | b'L' | b'K') {
            if size > MAX_NAME {
                return Err("tar: una cabecera demasiado larga".into());
            }
            let extra = take(&mut reader, size)?;
            skip(&mut reader, padding(size))?;
            match class {
                b'x' => next.read_pax(&extra)?,
                b'L' => next.name = Some(text(&extra)),
                // (Las que valen para todo y los destinos de los enlaces.)
                _ => {}
            }
            continue;
        }
        let entry = std::mem::take(&mut next);
        let size = entry.size.unwrap_or(size);
        let name = entry.name.unwrap_or_else(|| {
            let (name, prefix) = (text(&header[..100]), text(&header[345..500]));
            // (El prefijo solo existe en el formato «ustar».)
            if header[257..263] == *b"ustar\0" && !prefix.is_empty() {
                format!("{prefix}/{name}")
            } else {
                name
            }
        });
        if plain(&name) != program {
            skip(&mut reader, size)?;
            skip(&mut reader, padding(size))?;
            continue;
        }
        // Un fichero de verdad: ni un enlace ni una carpeta con ese nombre.
        if !matches!(class, b'0' | 0) || size == 0 || size > MAX_PROGRAM {
            return Err(format!("tar: {program} no es un fichero"));
        }
        if found.is_some() {
            return Err(format!("tar: {program} está dos veces"));
        }
        found = Some(take(&mut reader, size)?);
        skip(&mut reader, padding(size))?;
    }
    found.ok_or_else(|| format!("tar: no está {program}"))
}

fn u16_at(data: &[u8], at: usize) -> Result<usize> {
    data.get(at..at + 2)
        .map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])))
        .ok_or_else(|| "zip: se acaba antes de tiempo".to_string())
}

fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    data.get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| "zip: se acaba antes de tiempo".to_string())
}

/// Saca `program` de un `.zip`. Se guía por el índice del final, que es el
/// que manda (la cabecera de cada fichero puede no saber cuánto mide).
pub fn from_zip(data: &[u8], program: &str) -> Result<Vec<u8>> {
    const END: &[u8] = b"PK\x05\x06";
    const ENTRY: &[u8] = b"PK\x01\x02";
    const LOCAL: &[u8] = b"PK\x03\x04";
    // El índice se busca desde el final: detrás solo puede ir un comentario.
    let first = data.len().saturating_sub(22 + usize::from(u16::MAX));
    let end = (first..=data.len().saturating_sub(22))
        .rev()
        .find(|at| {
            data[*at..].starts_with(END) && u16_at(data, at + 20) == Ok(data.len() - at - 22)
        })
        .ok_or("zip: no está su índice")?;
    let entries = u16_at(data, end + 10)?;
    let mut at = u32_at(data, end + 16)? as usize;
    let mut found = None;
    for _ in 0..entries {
        if !data.get(at..).is_some_and(|rest| rest.starts_with(ENTRY)) {
            return Err("zip: el índice no se entiende".into());
        }
        let (name, extra, comment) = (
            u16_at(data, at + 28)?,
            u16_at(data, at + 30)?,
            u16_at(data, at + 32)?,
        );
        let title = data
            .get(at + 46..at + 46 + name)
            .ok_or("zip: se acaba antes de tiempo")?;
        if plain(&String::from_utf8_lossy(title)) == program {
            if found.is_some() {
                return Err(format!("zip: {program} está dos veces"));
            }
            found = Some(at);
        }
        at += 46 + name + extra + comment;
    }
    let entry = found.ok_or_else(|| format!("zip: no está {program}"))?;

    let flags = u16_at(data, entry + 8)?;
    let method = u16_at(data, entry + 10)?;
    let crc = u32_at(data, entry + 16)?;
    let packed = u32_at(data, entry + 20)?;
    let size = u32_at(data, entry + 24)?;
    let local = u32_at(data, entry + 42)? as usize;
    // Cifrado, o de más de 4 GB (el tamaño va en otro sitio): no es nuestro.
    if flags & 1 != 0 || packed == u32::MAX || size == u32::MAX {
        return Err(format!("zip: {program} no se puede leer"));
    }
    if size == 0 || u64::from(size) > MAX_PROGRAM {
        return Err(format!("zip: {program} no es un fichero"));
    }
    if !data
        .get(local..)
        .is_some_and(|rest| rest.starts_with(LOCAL))
    {
        return Err("zip: el índice no lleva a su fichero".into());
    }
    let start = local + 30 + u16_at(data, local + 26)? + u16_at(data, local + 28)?;
    let body = data
        .get(start..start + packed as usize)
        .ok_or("zip: se acaba antes de tiempo")?;
    let mut out = Vec::new();
    match method {
        0 => out.extend_from_slice(body),
        8 => {
            // (Uno más de los que debe: así se nota si sobran.)
            DeflateDecoder::new(body)
                .take(u64::from(size) + 1)
                .read_to_end(&mut out)
                .map_err(|e| e.to_string())?;
        }
        other => return Err(format!("zip: método {other}, que no se conoce")),
    }
    let mut check = Crc::new();
    check.update(&out);
    if out.len() != size as usize || check.sum() != crc {
        return Err(format!("zip: {program} está estropeado"));
    }
    Ok(out)
}

#[cfg(test)]
pub(super) mod tests;
