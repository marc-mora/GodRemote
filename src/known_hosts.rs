//! El fichero `known_hosts`: las claves de los servidores SSH en las que ya se
//! confía. Es el mismo que usa el `ssh` del sistema, así que se lee con sus
//! reglas (varios nombres en una línea, comodines, nombres con hash, marcas
//! `@revoked` y `@cert-authority`) y, cuando un servidor cambia de clave, se
//! toca **solo lo suyo**: el resto del fichero queda igual, byte a byte.
//!
//! La lectura se hace aquí y no con la de russh, que no entiende las marcas ni
//! los comodines y se equivoca de línea si el fichero tiene comentarios: con
//! ella no se puede saber qué hay que cambiar.

use std::io::{self, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use anyhow::{Context, Result};
use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use russh::keys::{Algorithm, PublicKey};

use crate::i18n::tr;
use crate::trf;

#[cfg(test)]
mod tests;

/// Qué dice el fichero de la clave que enseña un servidor.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// Es la guardada (o una de ellas).
    Known,
    /// No hay ninguna guardada de ese servidor.
    Unknown,
    /// Las guardadas son otras: las del mismo tipo o, si no hay ninguna, todas.
    Changed(Vec<PublicKey>),
    /// Está marcada con `@revoked`: no se acepta nunca.
    Revoked,
}

/// Compara la clave que enseña `host:port` con lo que hay en el fichero. Que
/// no exista es no conocer a nadie; que no se pueda leer es un error, porque
/// podría estar tapando un cambio de clave.
///
/// Una clave de un tipo que no está guardado también es un cambio, como para
/// `ssh`: se le han pedido antes los guardados (véase [`prefer_saved`]), así
/// que ya no los tiene. Tomarlo por un servidor nuevo dejaría a quien se haga
/// pasar por él librarse de la pregunta con una clave de otro tipo.
pub fn check(path: &Path, host: &str, port: u16, key: &PublicKey) -> io::Result<Status> {
    let content = read(path)?;
    let host = written_host(host, port);
    let mut known = false;
    let mut same_type = vec![];
    let mut other_type = vec![];
    for line in lines(&content) {
        let Some((entry, saved)) = entry_for(&content[line.clone()], &host) else {
            continue;
        };
        let same = saved.key_data() == key.key_data();
        match entry.mark {
            Mark::Revoked if same => return Ok(Status::Revoked),
            Mark::Revoked | Mark::Other => {}
            Mark::None if same => known = true,
            Mark::None => {
                let list = if same_kind(&saved.algorithm(), &key.algorithm()) {
                    &mut same_type
                } else {
                    &mut other_type
                };
                // (Puede haber varias líneas con la misma.)
                if !list.contains(&saved) {
                    list.push(saved);
                }
            }
        }
    }
    let saved = if same_type.is_empty() {
        other_type
    } else {
        same_type
    };
    Ok(match saved {
        _ if known => Status::Known,
        saved if saved.is_empty() => Status::Unknown,
        saved => Status::Changed(saved),
    })
}

/// Pone por delante, entre los tipos de clave que se le piden a un servidor,
/// los que ya tiene guardados, como hace `ssh`: uno conocido por su clave RSA
/// no parece otro por enseñar antes la Ed25519.
pub fn prefer_saved(path: &Path, host: &str, port: u16, offered: &mut [Algorithm]) {
    let Ok(content) = read(path) else {
        // (Si no se puede leer, lo dirá la comprobación de la clave.)
        return;
    };
    let host = written_host(host, port);
    let saved: Vec<Algorithm> = lines(&content)
        .filter_map(|line| entry_for(&content[line], &host))
        .filter(|(entry, _)| entry.mark == Mark::None)
        .map(|(_, key)| key.algorithm())
        .collect();
    // (Es un orden estable: los demás se quedan como estaban.)
    offered.sort_by_key(|algorithm| !saved.iter().any(|s| same_kind(s, algorithm)));
}

/// Apunta al final del fichero la clave de un servidor nuevo, si no lo ha hecho
/// ya otra conexión que preguntaba por la misma.
pub fn learn(path: &Path, host: &str, port: u16, key: &PublicKey) -> Result<()> {
    let _turn = turn();
    if matches!(check(path, host, port, key), Ok(Status::Known)) {
        return Ok(());
    }
    russh::keys::known_hosts::learn_known_hosts_path(host, port, key, path)?;
    Ok(())
}

/// Cambia la clave guardada de `host:port` por `key`. Antes deja al lado una
/// copia del fichero (`known_hosts.old`), como `ssh-keygen -R`, y conserva sus
/// permisos.
pub fn replace(path: &Path, host: &str, port: u16, key: &PublicKey) -> Result<()> {
    let _turn = turn();
    // `tipo clave` (y un comentario, que aquí no pinta nada).
    let text = key.to_openssh()?;
    let mut parts = text.split(' ');
    let kind = parts.next().unwrap_or_default();
    let blob = parts.next().unwrap_or_default();
    let write = || {
        let before = read(path)?;
        let after = replaced(&before, &written_host(host, port), key, kind, blob);
        if after == before {
            return Ok(());
        }
        store(path, &before, &after)
    };
    write().with_context(|| {
        trf!(
            "no se puede escribir en {path}",
            path = path.display().to_string()
        )
    })
}

/// El fichero de al lado con lo que había antes del último cambio.
pub fn backup_file(path: &Path) -> PathBuf {
    with_suffix(path, ".old")
}

// ----------------------------------------------------------------------
// El fichero, por líneas
// ----------------------------------------------------------------------

/// La marca del principio de una línea.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    None,
    Revoked,
    /// `@cert-authority` o una que no se conoce: no es la clave de un equipo.
    Other,
}

/// Una línea con una clave, partida en sus campos: qué bytes ocupa cada uno,
/// para poder cambiar uno sin tocar los demás.
#[derive(Debug, Clone)]
struct Entry {
    mark: Mark,
    names: Range<usize>,
    kind: Range<usize>,
    blob: Range<usize>,
}

impl Entry {
    fn parse(line: &[u8]) -> Option<Self> {
        let mut fields = fields(line);
        let first = fields.next()?;
        let (mark, names) = match &line[first.clone()] {
            [b'#', ..] => return None,
            b"@revoked" => (Mark::Revoked, fields.next()?),
            [b'@', ..] => (Mark::Other, fields.next()?),
            _ => (Mark::None, first),
        };
        Some(Self {
            mark,
            names,
            kind: fields.next()?,
            blob: fields.next()?,
        })
    }
}

/// La línea, si es de ese servidor y se entiende su clave (lo demás se salta,
/// como en `ssh`).
fn entry_for(line: &[u8], host: &str) -> Option<(Entry, PublicKey)> {
    let entry = Entry::parse(line)?;
    if !names_match(&line[entry.names.clone()], host) {
        return None;
    }
    let blob = std::str::from_utf8(&line[entry.blob.clone()]).ok()?;
    let key = russh::keys::parse_public_key_base64(blob).ok()?;
    Some((entry, key))
}

/// Las líneas, cada una con su salto (la última puede no llevarlo).
fn lines(content: &[u8]) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut at = 0;
    content.split_inclusive(|b| *b == b'\n').map(move |line| {
        let start = at;
        at += line.len();
        start..at
    })
}

/// Los campos de una línea: lo que hay entre espacios y tabuladores.
fn fields(line: &[u8]) -> impl Iterator<Item = Range<usize>> + '_ {
    let blank = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | b'\n');
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at + line[at..].iter().position(|b| !blank(b))?;
        let len = line[start..].iter().position(blank);
        at = len.map_or(line.len(), |len| start + len);
        Some(start..at)
    })
}

/// Un servidor tal como se escribe en el fichero: en minúsculas y, si el
/// puerto no es el de siempre, con él.
fn written_host(host: &str, port: u16) -> String {
    let host = host.trim().to_ascii_lowercase();
    if port == 22 {
        host
    } else {
        format!("[{host}]:{port}")
    }
}

/// Dos claves del mismo tipo. (Las RSA lo son aunque se firme con otro hash.)
fn same_kind(a: &Algorithm, b: &Algorithm) -> bool {
    matches!((a, b), (Algorithm::Rsa { .. }, Algorithm::Rsa { .. })) || a == b
}

// ----------------------------------------------------------------------
// Los nombres
// ----------------------------------------------------------------------

/// Si los nombres de una línea son los de ese servidor: alguno tiene que
/// casar y ninguno de los que llevan `!`. Un nombre con hash va siempre solo.
fn names_match(names: &[u8], host: &str) -> bool {
    if names.starts_with(b"|") {
        return is_hash_of(names, host);
    }
    let mut found = false;
    for name in names.split(|b| *b == b',') {
        match name.strip_prefix(b"!") {
            Some(name) if name_matches(name, host) => return false,
            Some(_) => {}
            None => found |= name_matches(name, host),
        }
    }
    found
}

fn name_matches(name: &[u8], host: &str) -> bool {
    wildcard(&name.to_ascii_lowercase(), host.as_bytes())
}

/// El nombre es justo el de ese servidor, y no un comodín que lo incluye.
fn is_name_of(name: &[u8], host: &str) -> bool {
    is_hash_of(name, host) || name.eq_ignore_ascii_case(host.as_bytes())
}

/// Un nombre con hash, como los que deja `HashKnownHosts`: `|1|sal|hash`.
fn is_hash_of(name: &[u8], host: &str) -> bool {
    let Some(rest) = name.strip_prefix(b"|1|") else {
        return false;
    };
    let decode = |part: &[u8]| base64::engine::general_purpose::STANDARD.decode(part).ok();
    let mut parts = rest.split(|b| *b == b'|').map(decode);
    let (Some(Some(salt)), Some(Some(hash))) = (parts.next(), parts.next()) else {
        return false;
    };
    Hmac::<sha1::Sha1>::new_from_slice(&salt).is_ok_and(|mac| {
        mac.chain_update(host.as_bytes())
            .verify_slice(&hash)
            .is_ok()
    })
}

/// `*` (cualquier cosa) y `?` (un carácter), como en `ssh`.
fn wildcard(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    // Dónde estaba el último `*` y hasta dónde se lleva comido del texto.
    let mut star = None;
    while t < text.len() {
        match pattern.get(p) {
            Some(b'*') => {
                star = Some((p, t));
                p += 1;
            }
            Some(c) if *c == b'?' || *c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => {
                let Some((at, eaten)) = star else {
                    return false;
                };
                star = Some((at, eaten + 1));
                p = at + 1;
                t = eaten + 1;
            }
        }
    }
    pattern[p..].iter().all(|c| *c == b'*')
}

// ----------------------------------------------------------------------
// El cambio
// ----------------------------------------------------------------------

/// Una línea con una clave de antes de ese servidor.
struct Stale {
    line: usize,
    entry: Entry,
    /// Sus nombres, sin el de este servidor. Vacío si la línea era solo suya.
    others: Vec<u8>,
    /// Cómo lo llamaba la línea (`None` si solo lo incluía un comodín).
    name: Option<Vec<u8>>,
    /// Es del mismo tipo que la nueva.
    same_kind: bool,
}

/// El fichero con `key` (`kind blob` por escrito) en el lugar de la clave
/// guardada de ese servidor. Solo cuentan las líneas suyas y sin marca, y
/// dejan de valer todas, también las de otros tipos (es lo que hace
/// `ssh-keygen -R`): quien se quedara con una de las claves de antes podría
/// seguir haciéndose pasar por él.
///
/// - Una línea que solo es suya cambia de clave y nada más. Si hay varias, la
///   del mismo tipo que la nueva; las demás se quitan.
/// - Una con más nombres (`web1,10.0.0.5 ssh-ed25519 …`) se queda con los
///   demás y con su clave, porque de ellos nadie ha comprobado nada. Si no hay
///   ninguna que solo sea suya, detrás va una nueva con su nombre.
/// - En una con comodines que también lo incluyen se le excluye (`!web1`):
///   si no, la clave de antes seguiría valiendo para él.
fn replaced(content: &[u8], host: &str, key: &PublicKey, kind: &str, blob: &str) -> Vec<u8> {
    let all: Vec<Range<usize>> = lines(content).collect();
    let mut stale: Vec<Stale> = vec![];
    let mut written = false;
    for (line, range) in all.iter().enumerate() {
        let Some((entry, saved)) = entry_for(&content[range.clone()], host) else {
            continue;
        };
        if entry.mark != Mark::None {
            continue;
        }
        if saved.key_data() == key.key_data() {
            written = true;
            continue;
        }
        let names = &content[range.clone()][entry.names.clone()];
        let (others, name) = without(names, host);
        stale.push(Stale {
            line,
            entry,
            others,
            name,
            same_kind: same_kind(&saved.algorithm(), &key.algorithm()),
        });
    }
    // Dónde va la nueva, si no estaba ya: mejor en una línea que era solo suya,
    // que así no hay que añadir ninguna.
    let place = stale
        .iter()
        .min_by_key(|s| (!s.others.is_empty(), !s.same_kind))
        .filter(|_| !written)
        .map(|s| s.line);

    let mut out = Vec::with_capacity(content.len() + 128);
    for (n, range) in all.into_iter().enumerate() {
        let line = &content[range];
        let Some(stale) = stale.iter().find(|s| s.line == n) else {
            out.extend_from_slice(line);
            continue;
        };
        let entry = &stale.entry;
        if stale.others.is_empty() {
            if place == Some(n) {
                out.extend_from_slice(&line[..entry.kind.start]);
                out.extend_from_slice(kind.as_bytes());
                out.extend_from_slice(&line[entry.kind.end..entry.blob.start]);
                out.extend_from_slice(blob.as_bytes());
                out.extend_from_slice(&line[entry.blob.end..]);
            }
            continue;
        }
        out.extend_from_slice(&line[..entry.names.start]);
        out.extend_from_slice(&stale.others);
        out.extend_from_slice(&line[entry.names.end..]);
        if place != Some(n) {
            continue;
        }
        let end: &[u8] = if line.ends_with(b"\r\n") {
            b"\r\n"
        } else {
            b"\n"
        };
        if !line.ends_with(b"\n") {
            out.extend_from_slice(end);
        }
        out.extend_from_slice(stale.name.as_deref().unwrap_or(host.as_bytes()));
        out.extend_from_slice(format!(" {kind} {blob}").as_bytes());
        out.extend_from_slice(end);
    }
    out
}

/// Los nombres de una línea sin el de ese servidor, y cómo lo llamaba. Si no
/// queda ninguno, la línea era solo suya.
fn without(names: &[u8], host: &str) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut name = None;
    let mut others: Vec<&[u8]> = vec![];
    for part in names.split(|b| *b == b',') {
        if is_name_of(part, host) {
            name.get_or_insert_with(|| part.to_vec());
        } else {
            others.push(part);
        }
    }
    // (Unos nombres que solo excluyen no son de nadie.)
    if !others.iter().any(|n| !n.is_empty() && !n.starts_with(b"!")) {
        return (vec![], name);
    }
    let mut others = others.join(&b","[..]);
    if names_match(&others, host) {
        others.extend_from_slice(b",!");
        others.extend_from_slice(host.as_bytes());
    }
    (others, name)
}

// ----------------------------------------------------------------------
// El disco
// ----------------------------------------------------------------------

/// Los cambios que hace GodRemote en el fichero, de uno en uno: dos
/// conexiones a la vez no se pisan.
fn turn() -> MutexGuard<'static, ()> {
    static WRITING: Mutex<()> = Mutex::new(());
    WRITING.lock().unwrap_or_else(|e| e.into_inner())
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    match std::fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        other => other,
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Guarda el fichero sin perder en ningún momento el que había: primero la
/// copia y después el nuevo, que se escribe entero al lado antes de ocupar su
/// sitio.
fn store(path: &Path, before: &[u8], after: &[u8]) -> io::Result<()> {
    // Si es un enlace simbólico, sigue siéndolo: se cambia el de verdad.
    let target = std::fs::canonicalize(path)?;
    let like = std::fs::metadata(&target)?;
    // Con permiso en la carpeta se podría sustituir uno que no se deja
    // escribir, pero quien lo ha dejado así no quiere que se toque.
    if like.permissions().readonly() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            tr("es de solo lectura"),
        ));
    }
    std::fs::OpenOptions::new().append(true).open(&target)?;
    write_whole(&backup_file(path), before, &like)?;
    write_whole(&target, after, &like)
}

/// Escribe un fichero entero, con los permisos y el dueño de `like`.
fn write_whole(path: &Path, data: &[u8], like: &std::fs::Metadata) -> io::Result<()> {
    let tmp = with_suffix(path, &format!(".{}.tmp", std::process::id()));
    let write = || {
        // (Uno de una vez que se cortó.)
        let _ = std::fs::remove_file(&tmp);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&tmp)?;
        file.write_all(data)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // (Solo hace falta, y solo se puede, siendo root.)
            let _ = std::os::unix::fs::fchown(&file, Some(like.uid()), Some(like.gid()));
        }
        file.set_permissions(like.permissions())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}
