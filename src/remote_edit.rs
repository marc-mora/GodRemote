//! Editor de ficheros remotos, la parte sin interfaz: cargar un fichero por
//! SFTP con sus límites, averiguar cómo está escrito (BOM, finales de línea,
//! sangría, sintaxis), guardarlo sin dejarlo a medias y notar si ha cambiado
//! en el servidor desde que se cargó. Los que se abren desde un explorador con
//! el modo sudo se leen y se guardan como root (véase [`crate::sftp::root`]).

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use russh::Disconnect;
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

use crate::i18n::tr;
use crate::sftp::root::{Refused, RootAccess};
use crate::sftp::sudo::RootSession;
use crate::sftp::{attributes, join_remote, parent_remote};
use crate::ssh::{Endpoint, Prompter, SshHandle};
use crate::{mark, trf};

/// Tamaño máximo de un fichero que se abre en el editor. El área de texto
/// solo maqueta y resalta las líneas que se ven, y deshacer guarda los
/// cambios y no copias del texto, así que lo que crece con el tamaño es poco
/// (el texto, una copia de lo guardado y dónde empieza cada línea). Lo que
/// sí recorre el texto entero (buscar, reemplazar todo, comparar con lo
/// guardado) tarda unos milisegundos con 4 MiB. Más allá, lo razonable es
/// un editor de este equipo («📝 Editar»).
pub const MAX_FILE_SIZE: usize = 4 * 1024 * 1024;

/// Línea más larga que se admite. Una línea se maqueta y se dibuja entera:
/// las de cientos de miles de caracteres (JSON minificado, volcados) dejan
/// el editor a tirones aunque el fichero quepa.
pub const MAX_LINE_BYTES: usize = 20_000;

// --- Formato del texto ----------------------------------------------------

/// Finales de línea de un fichero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    /// `\n` (Unix).
    Lf,
    /// `\r\n` (Windows). En el editor el texto lleva solo `\n`; se vuelven
    /// a poner al guardar.
    Crlf,
    /// De los dos tipos (o algún `\r` suelto): no se toca nada, y las
    /// líneas nuevas se escriben con `\n`.
    Mixed,
}

impl LineEnding {
    pub fn label(self) -> &'static str {
        match self {
            LineEnding::Lf => "LF",
            LineEnding::Crlf => "CRLF",
            LineEnding::Mixed => tr("LF y CRLF mezclados"),
        }
    }
}

/// Cómo estaba escrito el fichero, para guardarlo igual.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextFormat {
    /// Empieza por la marca de orden de bytes de UTF-8.
    pub bom: bool,
    pub eol: LineEnding,
}

const BOM: &[u8] = b"\xEF\xBB\xBF";

/// Por qué un fichero no se abre en el editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejected {
    /// Con su tamaño, si se sabe.
    TooLarge(Option<u64>),
    /// Tiene bytes nulos: no es texto.
    Binary,
    NotUtf8,
    /// Con la longitud de la línea más larga.
    LongLine(usize),
    Directory,
    /// Un dispositivo, una tubería…
    Special,
}

impl Rejected {
    /// Explicación para el usuario, con la alternativa.
    pub fn message(&self) -> String {
        let why = match self {
            // (Si redondeado ocupa lo mismo que el máximo, «ocupa 1,0 MB y
            // admite hasta 1,0 MB» no se entendería.)
            Rejected::TooLarge(Some(size))
                if human_size(*size) != human_size(MAX_FILE_SIZE as u64) =>
            {
                trf!(
                    "ocupa {size} y el editor integrado admite hasta {max}",
                    size = human_size(*size),
                    max = human_size(MAX_FILE_SIZE as u64)
                )
            }
            Rejected::TooLarge(_) => trf!(
                "ocupa más de {max}, el máximo del editor integrado",
                max = human_size(MAX_FILE_SIZE as u64)
            ),
            Rejected::Binary => tr("no es un fichero de texto (contiene bytes nulos)").to_string(),
            Rejected::NotUtf8 => tr("no es texto en UTF-8").to_string(),
            Rejected::LongLine(len) => trf!(
                "tiene una línea de {len} caracteres y el editor integrado admite hasta {max}",
                len,
                max = MAX_LINE_BYTES
            ),
            Rejected::Directory => return tr("Es una carpeta, no un fichero").to_string(),
            Rejected::Special => {
                return tr("No es un fichero normal (dispositivo, tubería…)").to_string();
            }
        };
        trf!(
            "No se puede abrir aquí: {why}. Ábrelo con «📝 Editar» en el explorador SFTP, que \
             usa el editor de este equipo.",
            why
        )
    }
}

impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for Rejected {}

/// Tamaño legible, con los decimales al uso del idioma.
pub fn human_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} kB", crate::i18n::decimal(bytes as f64 / 1024.0, 1))
    } else {
        format!(
            "{} MB",
            crate::i18n::decimal(bytes as f64 / (1024.0 * 1024.0), 1)
        )
    }
}

fn detect_eol(text: &str) -> LineEnding {
    let bytes = text.as_bytes();
    let (mut crlf, mut lf, mut cr) = (0usize, 0usize, 0usize);
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => {
                crlf += 1;
                i += 1;
            }
            b'\r' => cr += 1,
            b'\n' => lf += 1,
            _ => {}
        }
        i += 1;
    }
    if crlf == 0 && cr == 0 {
        LineEnding::Lf
    } else if lf == 0 && cr == 0 {
        LineEnding::Crlf
    } else {
        LineEnding::Mixed
    }
}

/// Convierte los bytes de un fichero en el texto que se edita y anota cómo
/// estaba escrito. Rechaza lo que no es texto o no conviene abrir.
pub fn decode(bytes: &[u8]) -> Result<(String, TextFormat), Rejected> {
    if bytes.len() > MAX_FILE_SIZE {
        return Err(Rejected::TooLarge(Some(bytes.len() as u64)));
    }
    let (bom, body) = match bytes.strip_prefix(BOM) {
        Some(rest) => (true, rest),
        None => (false, bytes),
    };
    if body.contains(&0) {
        return Err(Rejected::Binary);
    }
    let text = std::str::from_utf8(body).map_err(|_| Rejected::NotUtf8)?;
    let longest = text.split('\n').map(str::len).max().unwrap_or(0);
    if longest > MAX_LINE_BYTES {
        return Err(Rejected::LongLine(longest));
    }
    let eol = detect_eol(text);
    let text = match eol {
        LineEnding::Crlf => text.replace("\r\n", "\n"),
        LineEnding::Lf | LineEnding::Mixed => text.to_string(),
    };
    Ok((text, TextFormat { bom, eol }))
}

/// Los bytes que se escriben al guardar: el texto con su BOM y sus finales
/// de línea de origen. Ni añade ni quita el salto final.
pub fn encode(text: &str, format: TextFormat) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + text.len() / 16 + BOM.len());
    if format.bom {
        out.extend_from_slice(BOM);
    }
    match format.eol {
        LineEnding::Crlf => {
            let mut previous = 0u8;
            for &byte in text.as_bytes() {
                // Un `\r\n` que se hubiera colado (pegado) no se duplica.
                if byte == b'\n' && previous != b'\r' {
                    out.push(b'\r');
                }
                out.push(byte);
                previous = byte;
            }
        }
        LineEnding::Lf | LineEnding::Mixed => out.extend_from_slice(text.as_bytes()),
    }
    out
}

/// Con qué sangra un fichero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indent {
    Tabs,
    /// Número de espacios por nivel.
    Spaces(u8),
}

impl Indent {
    pub fn label(self) -> String {
        match self {
            Indent::Tabs => tr("tabuladores").to_string(),
            Indent::Spaces(n) => trf!("{n} espacios", n),
        }
    }
}

/// Averigua con qué sangra un texto mirando el principio de sus líneas.
/// `None` si no tiene ninguna línea sangrada.
pub fn detect_indent(text: &str) -> Option<Indent> {
    let (mut tabs, mut spaced) = (0usize, 0usize);
    // Cuántas veces la sangría cambia en 1…8 espacios de una línea a otra.
    let mut steps = [0usize; 9];
    let mut smallest = usize::MAX;
    let mut previous = 0usize;
    for line in text.lines().take(5000) {
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with('\t') {
            tabs += 1;
            previous = 0;
            continue;
        }
        let width = line.len() - line.trim_start_matches(' ').len();
        if width > 0 {
            spaced += 1;
            smallest = smallest.min(width);
        }
        let step = width.abs_diff(previous);
        if (1..=8).contains(&step) {
            steps[step] += 1;
        }
        previous = width;
    }
    if tabs == 0 && spaced == 0 {
        return None;
    }
    if tabs >= spaced {
        return Some(Indent::Tabs);
    }
    // El salto más repetido (a igualdad, el menor), sin contar el de un
    // espacio, que suele ser alineación y no sangría.
    let best = (2..=8).max_by_key(|n| (steps[*n], std::cmp::Reverse(*n)));
    let width = match best {
        Some(n) if steps[n] > 0 => n,
        _ => smallest.clamp(2, 8),
    };
    Some(Indent::Spaces(width as u8))
}

/// Qué resaltado se aplica a un fichero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Syntax {
    /// Sin resaltar.
    Plain,
    Shell,
    Yaml,
    Json,
    /// TOML, INI y ficheros `.conf`: secciones, `clave = valor`, `#` y `;`.
    Config,
    /// Comentarios con `#` y `//`, cadenas y números.
    Generic,
}

impl Syntax {
    pub const ALL: [Syntax; 6] = [
        Syntax::Generic,
        Syntax::Shell,
        Syntax::Yaml,
        Syntax::Json,
        Syntax::Config,
        Syntax::Plain,
    ];

    /// Nombre visible (en español: se traduce al pintarlo con `tr`).
    pub fn label(self) -> &'static str {
        match self {
            Syntax::Plain => mark!("Sin resaltado"),
            Syntax::Shell => "Shell",
            Syntax::Yaml => "YAML",
            Syntax::Json => "JSON",
            Syntax::Config => "TOML / INI / conf",
            Syntax::Generic => mark!("Genérico (# y //)"),
        }
    }

    /// Elige el resaltado por el nombre del fichero y, si no dice nada, por
    /// su primera línea (`#!/bin/sh`).
    pub fn detect(file_name: &str, text: &str) -> Syntax {
        let name = file_name.rsplit('/').next().unwrap_or(file_name);
        let lower = name.to_lowercase();
        let extension = match lower.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => ext,
            _ => "",
        };
        match extension {
            "sh" | "bash" | "zsh" | "ksh" | "ash" | "dash" | "env" | "bats" => {
                return Syntax::Shell;
            }
            "yml" | "yaml" => return Syntax::Yaml,
            "json" | "jsonc" | "json5" | "webmanifest" | "tfstate" => return Syntax::Json,
            "toml" | "ini" | "conf" | "cnf" | "cfg" | "properties" | "service" | "socket"
            | "timer" | "mount" | "automount" | "target" | "path" | "slice" | "network"
            | "netdev" | "link" | "desktop" | "repo" | "rules" => return Syntax::Config,
            "md" | "markdown" | "txt" | "text" | "log" | "csv" | "tsv" | "rst" | "pem" | "crt"
            | "key" | "pub" | "csr" => return Syntax::Plain,
            _ => {}
        }
        match lower.as_str() {
            ".bashrc" | ".bash_profile" | ".bash_aliases" | ".bash_logout" | ".profile"
            | ".zshrc" | ".zprofile" | ".zshenv" | ".zlogin" | ".kshrc" | ".env" | "profile"
            | "bash.bashrc" | "environment" | "pkgbuild" | "apkbuild" => return Syntax::Shell,
            ".gitconfig" | ".editorconfig" | ".npmrc" | ".curlrc" | ".wgetrc" | "config"
            | "sshd_config" | "ssh_config" | "pip.conf" | "my.cnf" => return Syntax::Config,
            ".clang-format" | ".yamllint" => return Syntax::Yaml,
            ".babelrc" | ".eslintrc" | ".prettierrc" => return Syntax::Json,
            "authorized_keys" | "known_hosts" | "readme" | "license" | "copying" => {
                return Syntax::Plain;
            }
            _ => {}
        }
        if lower.starts_with(".env.") {
            return Syntax::Shell;
        }
        let first = text.lines().next().unwrap_or("");
        if let Some(interpreter) = first.strip_prefix("#!") {
            let interpreter = interpreter.trim();
            let program = interpreter.rsplit(['/', ' ']).next().unwrap_or(interpreter);
            if matches!(program, "sh" | "bash" | "zsh" | "ksh" | "dash" | "ash") {
                return Syntax::Shell;
            }
        }
        // Dockerfile, crontab, fstab, hosts, Makefile, nginx…
        Syntax::Generic
    }

    /// Sangría con la que se empieza en un fichero que no tiene ninguna.
    pub fn default_indent(self, file_name: &str) -> Indent {
        let name = file_name.rsplit('/').next().unwrap_or(file_name);
        if name.eq_ignore_ascii_case("makefile") || name.to_lowercase().ends_with(".mk") {
            return Indent::Tabs;
        }
        match self {
            Syntax::Yaml | Syntax::Json => Indent::Spaces(2),
            _ => Indent::Spaces(4),
        }
    }
}

// --- Búsqueda -------------------------------------------------------------

/// Coincidencias que se anotan como mucho (un texto de 4 MiB puede tener
/// millones de una letra).
pub const MAX_MATCHES: usize = 50_000;

/// Minúscula de un carácter, si es una sola (para comparar sin distinguir
/// mayúsculas sin mover las posiciones).
fn fold(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// Busca `needle` en `text` y devuelve los tramos (en bytes) donde aparece,
/// sin solaparse. Como mucho [`MAX_MATCHES`].
pub fn find_all(text: &str, needle: &str, case_sensitive: bool) -> Vec<Range<usize>> {
    let mut found = vec![];
    if needle.is_empty() {
        return found;
    }
    if case_sensitive {
        for (start, part) in text.match_indices(needle).take(MAX_MATCHES) {
            found.push(start..start + part.len());
        }
        return found;
    }
    let pattern: Vec<char> = needle.chars().map(fold).collect();
    // Dónde acaba la coincidencia que empieza en `start`, si la hay.
    let match_at = |start: usize| {
        let mut end = start;
        let mut matched = 0;
        for c in text[start..].chars() {
            if matched == pattern.len() || fold(c) != pattern[matched] {
                break;
            }
            matched += 1;
            end += c.len_utf8();
        }
        (matched == pattern.len()).then_some(end)
    };
    let first = pattern[0];
    // Si empieza por un carácter ASCII, solo puede empezar donde esté ese
    // byte (en mayúscula o minúscula): se buscan esos bytes, que es mucho
    // más rápido que mirar carácter a carácter. Ningún carácter que no sea
    // ASCII tiene como minúscula uno ASCII, salvo el signo de kelvin, que
    // es una «k» (lo comprueba una prueba).
    if first.is_ascii() && first != 'k' {
        let bytes = text.as_bytes();
        let (lower, upper) = (first as u8, first.to_ascii_uppercase() as u8);
        let mut at = 0;
        while let Some(offset) = bytes[at..].iter().position(|b| *b == lower || *b == upper) {
            let start = at + offset;
            match match_at(start) {
                Some(end) => {
                    found.push(start..end);
                    if found.len() >= MAX_MATCHES {
                        break;
                    }
                    at = end;
                }
                None => at = start + 1,
            }
        }
        return found;
    }
    let mut skip_until = 0;
    for (start, c) in text.char_indices() {
        if start < skip_until || fold(c) != first {
            continue;
        }
        if let Some(end) = match_at(start) {
            found.push(start..end);
            skip_until = end;
            if found.len() >= MAX_MATCHES {
                break;
            }
        }
    }
    found
}

/// Número de línea (desde 1) y columna (desde 1, en caracteres) de una
/// posición en bytes.
pub fn line_and_column(text: &str, byte: usize) -> (usize, usize) {
    let byte = byte.min(text.len());
    let before = &text.as_bytes()[..byte];
    let line = before.iter().filter(|b| **b == b'\n').count() + 1;
    let line_start = before
        .iter()
        .rposition(|b| *b == b'\n')
        .map_or(0, |i| i + 1);
    // (La posición puede caer en medio de un carácter: se cuenta lo entero.)
    let column = String::from_utf8_lossy(&before[line_start..])
        .chars()
        .count()
        + 1;
    (line, column)
}

// --- Cargar y guardar por SFTP ---------------------------------------------

/// Tamaño y fecha de un fichero remoto: con qué se comprueba, antes de
/// guardar, que nadie lo ha cambiado desde que se cargó.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    /// Fecha de modificación (segundos Unix), si el servidor la da.
    pub mtime: Option<u32>,
}

impl Stamp {
    fn of(attrs: &FileAttributes) -> Self {
        Stamp {
            size: attrs.size.unwrap_or(0),
            mtime: attrs.mtime,
        }
    }
}

/// Un fichero remoto ya cargado.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    /// Ruta completa y sin enlaces simbólicos: la que se usa para guardar.
    pub path: String,
    pub text: String,
    pub format: TextFormat,
    pub stamp: Stamp,
}

/// Lo que pasó al guardar.
#[derive(Debug, Clone, PartialEq)]
pub enum SaveOutcome {
    Saved {
        stamp: Stamp,
        /// No se pudo sustituir el fichero por uno nuevo y se ha
        /// sobrescrito el que había; con el motivo.
        in_place: Option<String>,
    },
    /// El fichero remoto ya no es el que se cargó: no se ha tocado.
    /// `None` si ha desaparecido.
    Changed(Option<Stamp>),
}

fn status_code(error: &SftpError) -> Option<StatusCode> {
    match error {
        SftpError::Status(status) => Some(status.status_code),
        _ => None,
    }
}

/// Mensaje de un error de SFTP sin su jerga: lo que dijo el servidor.
fn sftp_text(error: &SftpError) -> String {
    match error {
        SftpError::Status(status) => match status.status_code {
            StatusCode::NoSuchFile => tr("no existe").to_string(),
            StatusCode::PermissionDenied => tr("permiso denegado").to_string(),
            _ if status.error_message.trim().is_empty() => status.status_code.to_string(),
            // El texto lo pone el servidor: una línea, y no muy larga.
            _ => {
                let line = status.error_message.lines().next().unwrap_or_default();
                let mut text: String = line.chars().filter(|c| !c.is_control()).take(200).collect();
                if line.chars().count() > 200 {
                    text.push('…');
                }
                text
            }
        },
        other => other.to_string(),
    }
}

/// Un error de SFTP dicho en cristiano, que recuerda si lo dio el servidor
/// o fue la conexión.
#[derive(Debug)]
struct RemoteError {
    text: String,
    connection: bool,
}

impl std::fmt::Display for RemoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for RemoteError {}

fn sftp_error(error: SftpError) -> anyhow::Error {
    anyhow::Error::new(RemoteError {
        text: sftp_text(&error),
        connection: status_code(&error).is_none(),
    })
}

/// `true` si el error no lo ha dado el servidor sino la conexión: el canal
/// se ha cerrado, no contesta… Merece reconectar y reintentar.
pub fn is_connection_error(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        if let Some(remote) = cause.downcast_ref::<RemoteError>() {
            return remote.connection;
        }
        if let Some(sftp) = cause.downcast_ref::<SftpError>() {
            return status_code(sftp).is_none();
        }
        // Leer y escribir dan errores de E/S: los del servidor llevan solo
        // su texto; los del canal, el error de SFTP dentro.
        cause
            .downcast_ref::<std::io::Error>()
            .and_then(|io| io.get_ref())
            .and_then(|inner| inner.downcast_ref::<SftpError>())
            .is_some_and(|sftp| status_code(sftp).is_none())
    })
}

/// Carga un fichero remoto. `path` puede ser relativa a la carpeta inicial
/// o empezar por `~/`.
pub async fn load(sftp: &SftpSession, path: &str) -> Result<Loaded> {
    let path = path.trim();
    let wanted = match path.strip_prefix("~/") {
        Some(rest) => {
            let home = sftp.canonicalize(".").await.map_err(sftp_error)?;
            join_remote(&home.to_string(), rest)
        }
        None => path.to_string(),
    };
    // La ruta real: se guardará sobre el fichero al que apunte un enlace,
    // no sobre el enlace.
    let path = sftp
        .canonicalize(wanted.as_str())
        .await
        .map_err(sftp_error)?
        .to_string();
    let attrs = sftp.metadata(path.as_str()).await.map_err(sftp_error)?;
    if attrs.file_type().is_dir() {
        bail!(Rejected::Directory);
    }
    // (Un servidor que no diga el tipo deja probar.)
    if attrs.permissions.is_some() && !attrs.file_type().is_file() {
        bail!(Rejected::Special);
    }
    if let Some(size) = attrs.size
        && size > MAX_FILE_SIZE as u64
    {
        bail!(Rejected::TooLarge(Some(size)));
    }
    let file = sftp.open(path.as_str()).await.map_err(sftp_error)?;
    // El tamaño anunciado no es de fiar: se lee, como mucho, uno más del
    // máximo, y con eso se sabe si se pasa.
    let mut bytes = Vec::with_capacity(attrs.size.unwrap_or(0).min(MAX_FILE_SIZE as u64) as usize);
    file.take(MAX_FILE_SIZE as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .context(tr("leyendo el fichero"))?;
    if bytes.len() > MAX_FILE_SIZE {
        bail!(Rejected::TooLarge(None));
    }
    let (text, format) = decode(&bytes)?;
    let stamp = Stamp {
        size: bytes.len() as u64,
        mtime: attrs.mtime,
    };
    Ok(Loaded {
        path,
        text,
        format,
        stamp,
    })
}

/// Por qué no se ha podido sustituir el fichero por uno nuevo.
enum NoReplace {
    /// No se puede de este modo, pero el original sigue intacto: se puede
    /// probar a sobrescribirlo. Con el motivo, para decirlo.
    Fallback(String),
    /// Ha fallado algo que tampoco arreglaría sobrescribir (disco lleno,
    /// conexión caída). El original sigue intacto.
    Fatal(anyhow::Error),
}

/// Nombre del fichero temporal que se escribe junto al original.
fn temp_path(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or("fichero");
    // Los nombres de fichero suelen admitir 255 bytes.
    let mut end = name.len().min(180);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    let random = uuid::Uuid::new_v4().simple().to_string();
    join_remote(
        &parent_remote(path),
        &format!(".{}.{}.godremote-tmp", &name[..end], &random[..8]),
    )
}

async fn write_all(mut file: russh_sftp::client::fs::File, data: &[u8]) -> Result<()> {
    file.write_all(data).await?;
    file.flush().await?;
    // (Si el servidor no sabe sincronizar, no hace nada.)
    let _ = file.sync_all().await;
    file.shutdown().await?;
    Ok(())
}

/// Escribe `data` en un fichero temporal junto a `path`, con el dueño y los
/// permisos del original, y lo renombra encima: el fichero nunca queda a
/// medio escribir. Como root (`root`) lleva también los demás atributos del
/// original; si alguno se pierde, se devuelve lo que haya que contar.
async fn replace_via_temp(
    sftp: &SftpSession,
    root: Option<&RootSession>,
    path: &str,
    data: &[u8],
    original: Option<&FileAttributes>,
) -> Result<Option<String>, NoReplace> {
    let fatal_or = |error: SftpError, fallback: String| {
        if status_code(&error).is_some() {
            NoReplace::Fallback(fallback)
        } else {
            NoReplace::Fatal(sftp_error(error))
        }
    };
    let temp = temp_path(path);
    // Solo para su dueño mientras se escribe: el original puede ser privado.
    let private = FileAttributes {
        permissions: Some(0o600),
        ..FileAttributes::empty()
    };
    let file = sftp
        .open_with_flags_and_attributes(
            temp.as_str(),
            OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
            private,
        )
        .await
        .map_err(|e| {
            let why = trf!(
                "no se puede crear un fichero temporal en su carpeta ({error})",
                error = sftp_text(&e)
            );
            fatal_or(e, why)
        })?;
    // A partir de aquí, si algo falla se borra el temporal.
    let result = async {
        let created = file.metadata().await.ok();
        if let Some(original) = original {
            // Mismo dueño y grupo: si no se pueden poner (no somos el dueño
            // ni root), sustituir el fichero se los cambiaría.
            let differs = created.as_ref().is_none_or(|created| {
                (original.uid.is_some() && created.uid != original.uid)
                    || (original.gid.is_some() && created.gid != original.gid)
            });
            if differs && let (Some(uid), Some(gid)) = (original.uid, original.gid) {
                let owner = FileAttributes {
                    uid: Some(uid),
                    gid: Some(gid),
                    ..FileAttributes::empty()
                };
                file.set_metadata(owner).await.map_err(|e| {
                    fatal_or(
                        e,
                        tr("es de otro usuario y un fichero nuevo no conservaría su dueño")
                            .to_string(),
                    )
                })?;
            }
        }
        let lost = match root {
            Some(root) if original.is_some() => attributes::keep(root, path, &temp).await,
            _ => None,
        };
        let mut file = file;
        let written = async {
            file.write_all(data).await?;
            file.flush().await?;
            let _ = file.sync_all().await;
            anyhow::Ok(())
        }
        .await;
        // Sin sitio o sin cuota, sobrescribir el original lo dejaría vacío.
        written
            .context(tr("escribiendo el fichero temporal"))
            .map_err(NoReplace::Fatal)?;
        // (Lo ha tocado una orden del equipo: que lleve esto y nada más.)
        if root.is_some()
            && let Ok(now) = file.metadata().await
            && now.size.is_some_and(|size| size != data.len() as u64)
        {
            return Err(NoReplace::Fatal(anyhow!(
                "{}",
                tr("el fichero temporal no ha quedado como debía")
            )));
        }
        if let Some(mode) = original.and_then(|o| o.permissions) {
            let permissions = FileAttributes {
                permissions: Some(mode & 0o7777),
                ..FileAttributes::empty()
            };
            file.set_metadata(permissions).await.map_err(|e| {
                let why = trf!(
                    "no se pueden poner sus permisos a un fichero nuevo ({error})",
                    error = sftp_text(&e)
                );
                fatal_or(e, why)
            })?;
        }
        file.shutdown()
            .await
            .context(tr("escribiendo el fichero temporal"))
            .map_err(NoReplace::Fatal)?;
        match sftp.posix_rename(temp.as_str(), path).await {
            Ok(true) => Ok(lost),
            Ok(false) => Err(NoReplace::Fallback(
                tr("el servidor no sabe renombrar sobre un fichero que ya existe").to_string(),
            )),
            Err(e) => {
                let why = trf!(
                    "el servidor no deja renombrar sobre él ({error})",
                    error = sftp_text(&e)
                );
                Err(fatal_or(e, why))
            }
        }
    }
    .await;
    if result.is_err() {
        let _ = sftp.remove_file(temp.as_str()).await;
    }
    result
}

/// Guarda `data` en `path`. Antes comprueba que el fichero remoto sigue
/// como en `expected` (salvo con `overwrite`); si no, no toca nada y lo dice.
pub async fn save(
    sftp: &SftpSession,
    path: &str,
    data: &[u8],
    expected: Option<Stamp>,
    overwrite: bool,
) -> Result<SaveOutcome> {
    let saved = save_with(sftp, None, path, data, expected, overwrite).await?;
    Ok(saved.0)
}

/// Lo mismo, como root. Además del resultado devuelve lo que haya que contar
/// si se ha perdido algún atributo del original.
///
/// Con un fichero del sistema no se corre ningún riesgo: si no se puede cambiar
/// el viejo por el nuevo de una vez, no se toca (a medias podría dejar el
/// equipo sin arrancar); y si la ruta lleva ahora a otro sitio, tampoco.
pub async fn save_as_root(
    root: &RootSession,
    path: &str,
    data: &[u8],
    expected: Option<Stamp>,
    overwrite: bool,
) -> Result<(SaveOutcome, Option<String>)> {
    let real = root.sftp.canonicalize(path).await.map_err(sftp_error)?;
    if real.as_str() != path {
        bail!(
            "{}",
            trf!(
                "ahora esa ruta es un enlace a {real}: ábrela otra vez para editar ese fichero",
                real
            )
        );
    }
    save_with(&root.sftp, Some(root), path, data, expected, overwrite).await
}

async fn save_with(
    sftp: &SftpSession,
    root: Option<&RootSession>,
    path: &str,
    data: &[u8],
    expected: Option<Stamp>,
    overwrite: bool,
) -> Result<(SaveOutcome, Option<String>)> {
    let current = match sftp.metadata(path).await {
        Ok(attrs) => Some(attrs),
        Err(e) if status_code(&e) == Some(StatusCode::NoSuchFile) => None,
        Err(e) => return Err(sftp_error(e)),
    };
    if let Some(attrs) = &current
        && attrs.file_type().is_dir()
    {
        bail!(Rejected::Directory);
    }
    let now = current.as_ref().map(Stamp::of);
    if !overwrite && now != expected {
        return Ok((SaveOutcome::Changed(now), None));
    }
    if current.is_some() {
        // Sin permiso de escritura sobre el fichero no se le pasa por
        // encima, aunque la carpeta dejara cambiarlo por otro.
        let probe = sftp
            .open_with_flags(path, OpenFlags::WRITE)
            .await
            .map_err(|e| match status_code(&e) {
                Some(StatusCode::PermissionDenied) if root.is_some() => anyhow!(
                    "{}",
                    tr(
                        "ni root puede escribir en este fichero: suele ser que está protegido \
                        contra cambios (chattr +i)"
                    )
                ),
                Some(StatusCode::PermissionDenied) => {
                    anyhow!("{}", tr("no tienes permiso para escribir en este fichero"))
                }
                _ => sftp_error(e),
            })?;
        let _ = probe.close().await;
    }
    let mut lost = None;
    let in_place = match replace_via_temp(sftp, root, path, data, current.as_ref()).await {
        Ok(told) => {
            lost = told;
            None
        }
        Err(NoReplace::Fatal(error)) => return Err(error),
        Err(NoReplace::Fallback(why)) if root.is_some() => bail!(
            "{}",
            trf!(
                "no se puede cambiar de una vez ({why}), y a medias no se deja un fichero de root. \
                 El del servidor sigue como estaba.",
                why
            )
        ),
        Err(NoReplace::Fallback(why)) => {
            let file = sftp
                .open_with_flags(
                    path,
                    OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
                )
                .await
                .map_err(sftp_error)?;
            write_all(file, data).await.context(tr(
                "se cortó al sobrescribir el fichero: en el servidor puede haber quedado \
                 incompleto (el texto sigue aquí; vuelve a guardar)",
            ))?;
            Some(why)
        }
    };
    let after = sftp.metadata(path).await.map_err(sftp_error)?;
    let stamp = Stamp {
        // (Hay servidores que tardan en reflejar el tamaño.)
        size: after.size.unwrap_or(data.len() as u64),
        mtime: after.mtime,
    };
    Ok((SaveOutcome::Saved { stamp, in_place }, lost))
}

/// Guarda una copia en este equipo, legible solo por el usuario: un
/// fichero de configuración puede llevar contraseñas.
pub fn save_local_copy(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(data)?;
    file.sync_all()
}

// --- Tarea de fondo ---------------------------------------------------------

/// De dónde saca su conexión el editor.
#[derive(Default)]
pub struct EditSource {
    /// La conexión SSH de la pestaña desde la que se abrió, si la tiene a
    /// mano (un terminal).
    pub shared: Option<SshHandle>,
    /// O la que entregará su tarea (un explorador SFTP).
    pub pending: Option<oneshot::Receiver<SshHandle>>,
    /// Cómo conectar por cuenta propia si no hay otra o se ha caído.
    pub endpoint: Option<Box<Endpoint>>,
    /// El fichero se abre como root: la conexión sale de aquí, y lo demás no
    /// se usa.
    pub root: Option<RootAccess>,
}

pub enum EditCmd {
    /// Carga (o vuelve a cargar) el fichero.
    Load,
    Save {
        /// Identifica el guardado en la respuesta.
        id: u64,
        data: Vec<u8>,
        /// Cómo estaba el fichero al cargarlo.
        expected: Option<Stamp>,
        /// Guardar aunque haya cambiado en el servidor.
        overwrite: bool,
    },
}

/// Un fallo, con lo necesario para decidir qué ofrecer.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub message: String,
    /// Ha fallado la conexión, no la operación: se puede reintentar.
    pub connection: bool,
    /// El fichero no es para este editor (demasiado grande, no es texto…):
    /// el mensaje ya lo explica entero.
    pub rejected: bool,
}

pub enum EditEvent {
    /// Progreso de la conexión.
    Status(String),
    Loaded(Box<Loaded>),
    LoadFailed(Failure),
    Saved {
        id: u64,
        stamp: Stamp,
        in_place: Option<String>,
    },
    /// El fichero ha cambiado en el servidor: no se ha guardado.
    Changed {
        id: u64,
        remote: Option<Stamp>,
    },
    SaveFailed {
        id: u64,
        failure: Failure,
    },
    /// Algo que contar del guardado que termina a continuación, aunque haya
    /// ido bien.
    Notice(String),
    /// Se ha acabado la sesión de root con la que se abrió, y por qué. La
    /// siguiente orden pide otra.
    RootLost(String),
    SaveSecrets(Vec<(String, String)>),
}

pub struct EditClient {
    pub cmd: mpsc::UnboundedSender<EditCmd>,
    pub events: std::sync::mpsc::Receiver<EditEvent>,
}

type Emit = Arc<dyn Fn(EditEvent) + Send + Sync>;

/// Arranca la tarea que carga y guarda `path`. No hace nada hasta que
/// recibe una orden.
pub fn spawn(
    rt: &tokio::runtime::Handle,
    path: String,
    source: EditSource,
    prompter: Prompter,
) -> EditClient {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, ev_rx) = std::sync::mpsc::channel();
    let emit: Emit = {
        let prompter = prompter.clone();
        Arc::new(move |ev| {
            let _ = ev_tx.send(ev);
            prompter.wake();
        })
    };
    rt.spawn(run(path, source, prompter, cmd_rx, emit));
    EditClient {
        cmd: cmd_tx,
        events: ev_rx,
    }
}

enum Conn {
    User {
        handle: SshHandle,
        sftp: SftpSession,
        /// La conexión la abrió el editor: la cierra él.
        owned: bool,
    },
    /// Como root. Puede ser la del explorador: se suelta, no se cierra.
    Root(Arc<RootSession>),
}

impl Conn {
    fn is_alive(&self) -> bool {
        match self {
            Conn::User { handle, .. } => !handle.is_closed(),
            Conn::Root(root) => root.is_open(),
        }
    }

    async fn close(self) {
        if let Conn::User {
            handle,
            sftp,
            owned,
        } = self
        {
            let _ = sftp.close().await;
            if owned {
                let _ = handle.disconnect(Disconnect::ByApplication, "", "es").await;
            }
        }
    }
}

/// Espera a que se acabe la sesión de root que se esté usando. Con el usuario
/// normal no hay nada que vigilar: si se cae, se vuelve a conectar al guardar.
async fn root_lost(conn: &Option<Conn>) -> String {
    match conn {
        Some(Conn::Root(root)) => root.lost().await,
        _ => std::future::pending().await,
    }
}

const CHANNEL_TIMEOUT: Duration = Duration::from_secs(20);

async fn open_sftp(handle: &SshHandle) -> Result<SftpSession> {
    let open = async {
        let channel = handle.channel_open_session().await?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .context(tr("El servidor no ofrece el subsistema SFTP"))?;
        SftpSession::new(channel.into_stream())
            .await
            .map_err(|e| anyhow!("{}", trf!("No se pudo iniciar SFTP: {e}", e)))
    };
    match tokio::time::timeout(CHANNEL_TIMEOUT, open).await {
        Ok(result) => result,
        Err(_) => bail!("{}", tr("La conexión no responde")),
    }
}

/// Deja en `conn` una sesión SFTP viva: la que había, una nueva sobre la
/// conexión compartida si sigue en pie o, si no, una conexión propia. Para un
/// fichero de root, una de root.
async fn ensure(
    conn: &mut Option<Conn>,
    source: &mut EditSource,
    prompter: &Prompter,
    emit: &Emit,
) -> Result<()> {
    if conn.as_ref().is_some_and(Conn::is_alive) {
        return Ok(());
    }
    if let Some(dead) = conn.take() {
        dead.close().await;
    }
    let status = {
        let emit = emit.clone();
        move |s: String| emit(EditEvent::Status(s))
    };
    if let Some(access) = &source.root {
        let save = {
            let emit = emit.clone();
            move |secrets| emit(EditEvent::SaveSecrets(secrets))
        };
        *conn = Some(Conn::Root(access.open(prompter, &status, &save).await?));
        return Ok(());
    }
    if let Some(pending) = source.pending.take() {
        // La tarea del explorador contesta enseguida, si sigue viva.
        if let Ok(Ok(handle)) = tokio::time::timeout(Duration::from_secs(5), pending).await {
            source.shared = Some(handle);
        }
    }
    if let Some(handle) = source.shared.clone().filter(|h| !h.is_closed()) {
        match open_sftp(&handle).await {
            Ok(sftp) => {
                *conn = Some(Conn::User {
                    handle,
                    sftp,
                    owned: false,
                });
                return Ok(());
            }
            // Ya no sirve: en adelante, la propia.
            Err(_) => source.shared = None,
        }
    } else {
        source.shared = None;
    }
    let Some(endpoint) = &source.endpoint else {
        bail!(
            "{}",
            tr("La conexión de la pestaña de origen se ha cerrado")
        );
    };
    let connected = crate::ssh::connect_endpoint(endpoint, prompter, &status).await?;
    if !connected.to_save.is_empty() {
        emit(EditEvent::SaveSecrets(connected.to_save));
    }
    emit(EditEvent::Status(tr("Iniciando SFTP…").into()));
    match open_sftp(&connected.handle).await {
        Ok(sftp) => {
            *conn = Some(Conn::User {
                handle: connected.handle,
                sftp,
                owned: true,
            });
            Ok(())
        }
        Err(e) => {
            let _ = connected
                .handle
                .disconnect(Disconnect::ByApplication, "", "es")
                .await;
            Err(e)
        }
    }
}

async fn run(
    mut path: String,
    mut source: EditSource,
    prompter: Prompter,
    mut cmd_rx: mpsc::UnboundedReceiver<EditCmd>,
    emit: Emit,
) {
    let mut conn: Option<Conn> = None;
    loop {
        let cmd = tokio::select! {
            biased;
            cmd = cmd_rx.recv() => cmd,
            why = root_lost(&conn) => {
                conn = None;
                emit(EditEvent::RootLost(why));
                continue;
            }
        };
        let Some(cmd) = cmd else {
            break;
        };
        let failed = |failure: Failure| match &cmd {
            EditCmd::Load => EditEvent::LoadFailed(failure),
            EditCmd::Save { id, .. } => EditEvent::SaveFailed { id: *id, failure },
        };
        if let Err(e) = ensure(&mut conn, &mut source, &prompter, &emit).await {
            emit(failed(Failure {
                message: format!("{e:#}"),
                connection: e.downcast_ref::<Refused>().is_none(),
                rejected: false,
            }));
            continue;
        }
        let Some(live) = &conn else {
            continue;
        };
        let (sftp, root) = match live {
            Conn::User { sftp, .. } => (sftp, None),
            Conn::Root(root) => (&*root.sftp, Some(root)),
        };
        let result = match &cmd {
            EditCmd::Load => load(sftp, &path).await.map(|loaded| {
                path.clone_from(&loaded.path);
                EditEvent::Loaded(Box::new(loaded))
            }),
            EditCmd::Save {
                id,
                data,
                expected,
                overwrite,
            } => {
                let saved = match root {
                    Some(root) => save_as_root(root, &path, data, *expected, *overwrite).await,
                    None => save(sftp, &path, data, *expected, *overwrite)
                        .await
                        .map(|outcome| (outcome, None)),
                };
                saved.map(|(outcome, lost)| {
                    if let Some(lost) = lost {
                        emit(EditEvent::Notice(lost));
                    }
                    match outcome {
                        SaveOutcome::Saved { stamp, in_place } => EditEvent::Saved {
                            id: *id,
                            stamp,
                            in_place,
                        },
                        SaveOutcome::Changed(remote) => EditEvent::Changed { id: *id, remote },
                    }
                })
            }
        };
        match result {
            Ok(event) => emit(event),
            Err(e) => {
                let connection = !live.is_alive() || is_connection_error(&e);
                let message = match live {
                    Conn::Root(root) if connection => root.why_lost().await,
                    _ => None,
                };
                emit(failed(Failure {
                    message: message.unwrap_or_else(|| format!("{e:#}")),
                    connection,
                    rejected: e.downcast_ref::<Rejected>().is_some(),
                }));
                if connection && let Some(dead) = conn.take() {
                    // La próxima orden abrirá otra.
                    dead.close().await;
                }
            }
        }
    }
    // La pestaña se cerró.
    if let Some(conn) = conn {
        conn.close().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_endings_bom_and_final_newline_survive_a_round_trip() {
        let cases: [(&[u8], bool, LineEnding, &str); 8] = [
            (b"uno\ndos\n", false, LineEnding::Lf, "uno\ndos\n"),
            (b"uno\ndos", false, LineEnding::Lf, "uno\ndos"),
            (b"uno\r\ndos\r\n", false, LineEnding::Crlf, "uno\ndos\n"),
            (b"uno\r\ndos", false, LineEnding::Crlf, "uno\ndos"),
            (
                b"\xEF\xBB\xBFuno\r\ndos\r\n",
                true,
                LineEnding::Crlf,
                "uno\ndos\n",
            ),
            (b"\xEF\xBB\xBFuno\n", true, LineEnding::Lf, "uno\n"),
            (b"", false, LineEnding::Lf, ""),
            // Mezclados: el texto se deja tal cual.
            (
                b"uno\r\ndos\ntres\r\n",
                false,
                LineEnding::Mixed,
                "uno\r\ndos\ntres\r\n",
            ),
        ];
        for (bytes, bom, eol, text) in cases {
            let (decoded, format) = decode(bytes).unwrap();
            assert_eq!(format, TextFormat { bom, eol }, "{bytes:?}");
            assert_eq!(decoded, text, "{bytes:?}");
            assert_eq!(encode(&decoded, format), bytes, "{bytes:?}");
        }
        // Un `\r` suelto (finales de Mac antiguo) tampoco se pierde.
        let (text, format) = decode(b"uno\rdos\n").unwrap();
        assert_eq!(format.eol, LineEnding::Mixed);
        assert_eq!(encode(&text, format), b"uno\rdos\n");
    }

    #[test]
    fn edited_text_is_written_with_the_original_line_endings() {
        let (mut text, format) = decode(b"\xEF\xBB\xBFa=1\r\nb=2\r\n").unwrap();
        text.push_str("c=3\n");
        // Un pegado que trajera `\r\n` no acaba en `\r\r\n`.
        text.push_str("d=4\r\n");
        assert_eq!(
            encode(&text, format),
            b"\xEF\xBB\xBFa=1\r\nb=2\r\nc=3\r\nd=4\r\n"
        );
        let (mut text, format) = decode(b"a=1\nb=2").unwrap();
        text.push_str("\nc=3");
        assert_eq!(encode(&text, format), b"a=1\nb=2\nc=3");
    }

    #[test]
    fn what_is_not_text_is_rejected() {
        assert_eq!(decode(b"\x7fELF\x02\x01\x00\x00"), Err(Rejected::Binary));
        // UTF-16 (con su BOM): bytes nulos.
        assert_eq!(decode(b"\xFF\xFEh\x00o\x00"), Err(Rejected::Binary));
        // Latin-1: «año».
        assert_eq!(decode(b"a\xF1o\n"), Err(Rejected::NotUtf8));
        // Una secuencia UTF-8 cortada.
        assert_eq!(decode(b"caf\xC3"), Err(Rejected::NotUtf8));
        assert_eq!(
            decode(&vec![b'a'; MAX_FILE_SIZE + 1]),
            Err(Rejected::TooLarge(Some(MAX_FILE_SIZE as u64 + 1)))
        );
        // Justo el máximo, en líneas normales, sí.
        let mut big = "0123456789abcdef\n".repeat(MAX_FILE_SIZE / 17 + 1);
        big.truncate(MAX_FILE_SIZE);
        assert!(decode(big.as_bytes()).is_ok());
        assert_eq!(
            decode(&vec![b'a'; MAX_LINE_BYTES + 1]),
            Err(Rejected::LongLine(MAX_LINE_BYTES + 1))
        );
        // Texto con acentos, emojis y caracteres de control corrientes.
        let (text, _) = decode("año ñu 🐧\tfin\x1b[0m\n".as_bytes()).unwrap();
        assert_eq!(text, "año ñu 🐧\tfin\x1b[0m\n");
        // Los mensajes proponen la otra forma de editar.
        for rejected in [
            Rejected::TooLarge(Some(5_000_000)),
            Rejected::TooLarge(None),
            Rejected::Binary,
            Rejected::NotUtf8,
            Rejected::LongLine(90_000),
        ] {
            let message = rejected.message();
            assert!(message.contains("«📝 Editar»"), "{message}");
        }
        assert!(
            Rejected::TooLarge(Some(5 * 1024 * 1024))
                .message()
                .contains("5,0 MB")
        );
    }

    #[test]
    fn indentation_is_detected() {
        assert_eq!(detect_indent("a\nb\nc\n"), None);
        assert_eq!(detect_indent(""), None);
        assert_eq!(
            detect_indent("server {\n\tlisten 80;\n\tlocation / {\n\t\troot /srv;\n\t}\n}\n"),
            Some(Indent::Tabs)
        );
        assert_eq!(
            detect_indent("a:\n  b:\n    c: 1\n  d: 2\ne:\n  - f\n"),
            Some(Indent::Spaces(2))
        );
        assert_eq!(
            detect_indent("def f():\n    if x:\n        return 1\n    return 2\n"),
            Some(Indent::Spaces(4))
        );
        // Una sola línea sangrada.
        assert_eq!(detect_indent("a {\n   b;\n}\n"), Some(Indent::Spaces(3)));
        // Alineación de un espacio (comentarios en bloque) no cuenta.
        assert_eq!(
            detect_indent("/*\n * hola\n */\nint f() {\n    return 1;\n}\n"),
            Some(Indent::Spaces(4))
        );
        // Mayoría de tabuladores con alguna línea de espacios.
        assert_eq!(
            detect_indent("a:\n\tb\n\tc\n\td\n  e\n"),
            Some(Indent::Tabs)
        );
    }

    #[test]
    fn syntax_is_chosen_by_name_and_first_line() {
        let detect = |name: &str| Syntax::detect(name, "");
        assert_eq!(detect("/etc/nginx/nginx.conf"), Syntax::Config);
        assert_eq!(detect("sshd_config"), Syntax::Config);
        assert_eq!(detect("/etc/systemd/system/web.service"), Syntax::Config);
        assert_eq!(detect("Cargo.toml"), Syntax::Config);
        assert_eq!(detect("php.INI"), Syntax::Config);
        assert_eq!(detect("docker-compose.yml"), Syntax::Yaml);
        assert_eq!(detect("values.YAML"), Syntax::Yaml);
        assert_eq!(detect("package.json"), Syntax::Json);
        assert_eq!(detect("deploy.sh"), Syntax::Shell);
        assert_eq!(detect("/home/ana/.bashrc"), Syntax::Shell);
        assert_eq!(detect(".env"), Syntax::Shell);
        assert_eq!(detect(".env.production"), Syntax::Shell);
        assert_eq!(detect("Dockerfile"), Syntax::Generic);
        assert_eq!(detect("crontab"), Syntax::Generic);
        assert_eq!(detect("/etc/fstab"), Syntax::Generic);
        assert_eq!(detect("Makefile"), Syntax::Generic);
        assert_eq!(detect("notas.txt"), Syntax::Plain);
        assert_eq!(detect("README.md"), Syntax::Plain);
        // Sin extensión que lo diga, la primera línea.
        assert_eq!(
            Syntax::detect("copia", "#!/bin/bash\necho hola\n"),
            Syntax::Shell
        );
        assert_eq!(
            Syntax::detect("copia", "#!/usr/bin/env sh\n"),
            Syntax::Shell
        );
        assert_eq!(
            Syntax::detect("copia", "#!/usr/bin/python3\n"),
            Syntax::Generic
        );
        // Un fichero oculto sin extensión no es «extensión bashrc».
        assert_eq!(detect(".otracosa"), Syntax::Generic);
        assert_eq!(Syntax::Yaml.default_indent("a.yml"), Indent::Spaces(2));
        assert_eq!(Syntax::Generic.default_indent("Makefile"), Indent::Tabs);
        assert_eq!(Syntax::Shell.default_indent("a.sh"), Indent::Spaces(4));
        // Todos los resaltados están en el desplegable, una vez.
        for syntax in [
            Syntax::Plain,
            Syntax::Shell,
            Syntax::Yaml,
            Syntax::Json,
            Syntax::Config,
            Syntax::Generic,
        ] {
            assert_eq!(Syntax::ALL.iter().filter(|s| **s == syntax).count(), 1);
        }
    }

    #[test]
    fn search_finds_every_match_once() {
        let text = "Listen 80\nlisten 443\n# LISTEN aquí\n";
        assert_eq!(find_all(text, "listen", true), vec![10..16]);
        assert_eq!(find_all(text, "listen", false), vec![0..6, 10..16, 23..29]);
        assert_eq!(find_all(text, "LiStEn", false).len(), 3);
        assert!(find_all(text, "", false).is_empty());
        assert!(find_all(text, "no está", false).is_empty());
        assert!(find_all("", "a", false).is_empty());
        // Sin solaparse.
        assert_eq!(find_all("aaaaa", "aa", true), vec![0..2, 2..4]);
        assert_eq!(find_all("aaaaa", "AA", false), vec![0..2, 2..4]);
        // Con caracteres de varios bytes, las posiciones son de bytes y caen
        // en límites de carácter.
        let text = "año Ñandú ÑANDÚ 🐧 ñandú";
        let found = find_all(text, "ñandú", false);
        assert_eq!(found.len(), 3);
        for range in &found {
            assert_eq!(text[range.clone()].to_lowercase(), "ñandú");
        }
        assert_eq!(find_all(text, "ñandú", true).len(), 1);
        assert_eq!(find_all(text, "🐧", false), vec![21..25]);
        // Solo el signo de kelvin, de todo lo que no es ASCII, tiene como
        // minúscula un carácter ASCII (la búsqueda rápida cuenta con ello).
        let to_ascii: Vec<char> = ('\u{80}'..=char::MAX)
            .filter(|c| fold(*c).is_ascii())
            .collect();
        assert_eq!(to_ascii, ['\u{212A}']);
        assert_eq!(find_all("xÑAx ña", "ñA", false), vec![1..4, 6..9]);
        assert_eq!(find_all("Abc aBC abd", "abc", false), vec![0..3, 4..7]);
        // Una minúscula que ocupa distinto que su mayúscula no descoloca.
        let text = "\u{212A} kelvin";
        assert_eq!(find_all(text, "k", false), vec![0..3, 4..5]);
        // La aguja más larga que lo que queda.
        assert!(find_all("ab", "abc", false).is_empty());
        // Tope de coincidencias.
        let many = "a".repeat(MAX_MATCHES + 100);
        assert_eq!(find_all(&many, "a", false).len(), MAX_MATCHES);
        assert_eq!(find_all(&many, "a", true).len(), MAX_MATCHES);
    }

    #[test]
    fn positions_become_line_and_column() {
        let text = "uno\naño ñ\n\nfin";
        assert_eq!(line_and_column(text, 0), (1, 1));
        assert_eq!(line_and_column(text, 3), (1, 4));
        assert_eq!(line_and_column(text, 4), (2, 1));
        // «año »: la ñ ocupa dos bytes.
        assert_eq!(line_and_column(text, 9), (2, 5));
        assert_eq!(line_and_column(text, 12), (3, 1));
        assert_eq!(line_and_column(text, text.len()), (4, 4));
        assert_eq!(line_and_column(text, 999), (4, 4));
        assert_eq!(line_and_column("", 0), (1, 1));
    }

    #[test]
    fn server_messages_are_kept_short() {
        let status = |message: &str| {
            SftpError::Status(russh_sftp::protocol::Status {
                id: 1,
                status_code: StatusCode::Failure,
                error_message: message.into(),
                language_tag: "en".into(),
            })
        };
        assert_eq!(sftp_text(&status("disco lleno")), "disco lleno");
        let long = sftp_text(&status(&"x".repeat(5000)));
        assert_eq!(long.chars().count(), 201);
        assert_eq!(sftp_text(&status("una\nsegunda línea\x1b[31m")), "una");
        assert_eq!(sftp_text(&status("con \x1b[31mcolor")), "con [31mcolor");
        assert_eq!(sftp_text(&status("   ")), StatusCode::Failure.to_string());
    }

    #[test]
    fn temporary_names_sit_next_to_the_file() {
        let temp = temp_path("/etc/nginx/nginx.conf");
        assert!(temp.starts_with("/etc/nginx/.nginx.conf."), "{temp}");
        assert!(temp.ends_with(".godremote-tmp"), "{temp}");
        assert_ne!(temp, temp_path("/etc/nginx/nginx.conf"));
        assert!(temp_path("/fichero").starts_with("/.fichero."));
        // Un nombre larguísimo (y con caracteres de varios bytes) se recorta
        // sin partir ninguno.
        let long = format!("/tmp/{}", "ñ".repeat(200));
        let name = temp_path(&long);
        let name = name.rsplit('/').next().unwrap();
        assert!(name.len() <= 255, "{}", name.len());
    }
}
