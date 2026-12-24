//! Credenciales sacadas de una base de KeePass (`.kdbx`).
//!
//! Un equipo puede indicar, en vez de guardar su contraseña en el baúl de
//! GodRemote, una entrada de una base de KeePass: al conectar se abre la
//! base, se lee la entrada y se usa su contraseña (y su usuario, si el equipo
//! no tiene el suyo, y su TOTP para el segundo factor).
//!
//! - **Solo lectura**: la base nunca se modifica (la librería se compila sin
//!   su parte de escritura).
//! - **Entrada no fiable**: antes de derivar la clave se acotan el tamaño del
//!   fichero y los costes que pide su cabecera; después, el número de
//!   entradas, la profundidad de los grupos y el largo de cada texto. Lo que
//!   no se puede acotar desde aquí es la descompresión, que hace la librería
//!   de una vez (véase «Limitaciones conocidas» en el README).
//! - **Memoria**: la contraseña maestra de cada base se recuerda mientras la
//!   aplicación siga abierta y nadie llame a [`forget_all`] (lo hace la
//!   interfaz cuando el baúl de GodRemote se bloquea).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::i18n::tr;
use crate::model::{AuthMethod, Session};
use crate::ssh::{Credentials, Prompter};
use crate::tags::{self, Query, Searchable};
use crate::totp::Totp;
use crate::trf;

// ----------------------------------------------------------------------
// La referencia que guarda un equipo
// ----------------------------------------------------------------------

/// De qué entrada de KeePass sale la contraseña de un equipo (o de los
/// equipos que heredan la autenticación de una carpeta).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeePassRef {
    /// Ruta del fichero `.kdbx`. Viaja como texto (como la ruta de una clave
    /// privada): cada máquina tiene el suyo.
    #[serde(rename = "fichero")]
    pub file: String,
    /// Fichero de clave de la base, si la protege uno.
    #[serde(rename = "fichero_clave", skip_serializing_if = "String::is_empty")]
    pub key_file: String,
    /// Identificador de la entrada: no cambia aunque se renombre o se mueva.
    #[serde(rename = "entrada")]
    pub entry: Uuid,
    /// Dónde estaba la entrada cuando se eligió («Grupo / Título»). Solo
    /// sirve para enseñarla.
    #[serde(rename = "ruta", skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// No usar el TOTP de la entrada como segundo factor.
    #[serde(rename = "sin_totp", skip_serializing_if = "std::ops::Not::not")]
    pub no_totp: bool,
}

impl KeePassRef {
    /// Deja los textos como se guardan: de una línea, recortados y acotados.
    pub fn clean(&mut self) {
        for text in [&mut self.file, &mut self.key_file, &mut self.path] {
            let clean: String = text
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_TEXT)
                .collect();
            *text = clean.trim().to_string();
        }
    }

    /// `true` si dice de qué base y de qué entrada.
    pub fn is_complete(&self) -> bool {
        !self.file.trim().is_empty() && !self.entry.is_nil()
    }

    /// Lo que le falta, para avisar al guardar la ficha.
    pub fn validate(&self) -> Result<(), String> {
        if self.file.trim().is_empty() {
            return Err(tr("Indica el fichero de la base de KeePass (.kdbx)").into());
        }
        if self.entry.is_nil() {
            return Err(tr("Elige la entrada de KeePass de la que sale la contraseña").into());
        }
        Ok(())
    }

    /// Nombre del fichero de la base, para los mensajes.
    pub fn file_name(&self) -> String {
        let path = crate::paths::expand_tilde(&self.file);
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.file.trim().to_string())
    }

    /// La entrada, como se le enseña al usuario.
    pub fn entry_label(&self) -> String {
        if self.path.trim().is_empty() {
            self.entry.to_string()
        } else {
            self.path.trim().to_string()
        }
    }
}

/// Nombre con el que se guarda en el baúl de GodRemote la contraseña maestra
/// de una base. Va por la ruta tal como está escrita en la ficha: así vale
/// en todos los equipos del usuario que la tengan en el mismo sitio.
pub fn vault_key(file: &str) -> String {
    let file = file.trim();
    if file.len() <= 160 {
        return format!("{VAULT_PREFIX}{file}");
    }
    // Una ruta larguísima se resume: el nombre debe seguir siendo manejable.
    use sha2::Digest;
    let digest = sha2::Sha256::digest(file.as_bytes());
    let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("{VAULT_PREFIX}sha256:{hex}")
}

/// Comienzo de los nombres de [`vault_key`].
pub const VAULT_PREFIX: &str = "keepass/";

// ----------------------------------------------------------------------
// Límites
// ----------------------------------------------------------------------

/// Tamaño máximo de una base (las hay con adjuntos, pero no de gigas).
const MAX_FILE: u64 = 64 * 1024 * 1024;
/// Tamaño máximo de un fichero de clave.
const MAX_KEY_FILE: u64 = 4 * 1024 * 1024;
/// Memoria máxima que puede pedir Argon2 (KeePassXC usa 64 MiB de fábrica).
const MAX_ARGON2_MEMORY: u64 = 1024 * 1024 * 1024;
/// Trabajo máximo de Argon2: memoria × pasadas.
const MAX_ARGON2_WORK: u64 = 32 * 1024 * 1024 * 1024;
const MAX_ARGON2_PARALLELISM: u64 = 64;
/// Rondas máximas de AES-KDF (lo habitual son decenas de millones).
const MAX_AES_ROUNDS: u64 = 1_000_000_000;
/// Campos de cabecera que se miran antes de desistir.
const MAX_HEADER_FIELDS: usize = 256;
/// Entradas y grupos que se leen de una base.
const MAX_ENTRIES: usize = 50_000;
const MAX_GROUPS: usize = 20_000;
const MAX_DEPTH: usize = 32;
/// Largo máximo de un nombre o de una ruta de las que se enseñan.
const MAX_TEXT: usize = 1024;
/// Largo máximo de una contraseña o de un secreto TOTP.
const MAX_SECRET: usize = 4096;

// ----------------------------------------------------------------------
// Errores
// ----------------------------------------------------------------------

/// Por qué no se ha podido abrir una base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// El fichero no está o no se puede leer.
    Missing(String),
    /// Hace falta la contraseña maestra: no se sabe ninguna que valga.
    /// `stale`: la que había guardada ha dejado de valer.
    Locked { stale: bool },
    /// La contraseña maestra (o el fichero de clave) no es esa.
    WrongKey,
    /// El fichero de clave no está o no se puede leer.
    KeyFile(String),
    /// No es una base KDBX, está truncada o dañada, o pide demasiado.
    Invalid(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Missing(detail) => write!(
                f,
                "{}",
                trf!("no se puede leer la base de KeePass ({detail})", detail)
            ),
            OpenError::Locked { stale: true } => {
                write!(
                    f,
                    "{}",
                    tr("la contraseña maestra de KeePass guardada ya no vale")
                )
            }
            OpenError::Locked { stale: false } => {
                write!(f, "{}", tr("hace falta la contraseña maestra de KeePass"))
            }
            OpenError::WrongKey => write!(
                f,
                "{}",
                tr("la contraseña maestra de KeePass (o su fichero de clave) no es correcta")
            ),
            OpenError::KeyFile(detail) => write!(
                f,
                "{}",
                trf!(
                    "no se puede leer el fichero de clave de KeePass ({detail})",
                    detail
                )
            ),
            OpenError::Invalid(detail) => {
                write!(
                    f,
                    "{}",
                    trf!("la base de KeePass no es válida: {detail}", detail)
                )
            }
        }
    }
}

// ----------------------------------------------------------------------
// La base, ya leída
// ----------------------------------------------------------------------

/// Una entrada de la base, con lo único que interesa de ella.
pub struct Entry {
    pub uuid: Uuid,
    pub title: String,
    /// Grupos en los que está, de fuera adentro («Servidores / Web»); vacío
    /// si cuelga de la raíz.
    pub group: String,
    pub username: String,
    /// Las etiquetas que tiene en KeePass, con las de los grupos en los que
    /// está.
    pub tags: Vec<String>,
    /// Lo de arriba, para buscar en ello.
    search: Searchable,
    password: Zeroizing<String>,
    /// Configuración TOTP de la entrada, como URI `otpauth://` o base32.
    otp: Option<Zeroizing<String>>,
    /// Está en la papelera de la base.
    pub recycled: bool,
}

impl Entry {
    /// «Grupo / Subgrupo / Título».
    pub fn path(&self) -> String {
        let title = if self.title.is_empty() {
            tr("(sin título)")
        } else {
            &self.title
        };
        if self.group.is_empty() {
            title.to_string()
        } else {
            format!("{} / {title}", self.group)
        }
    }

    pub fn password(&self) -> &str {
        &self.password
    }

    pub fn has_password(&self) -> bool {
        !self.password.is_empty()
    }

    /// El generador TOTP de la entrada, si trae uno que se entienda.
    pub fn totp(&self) -> Option<Totp> {
        Totp::parse(self.otp.as_ref()?).ok()
    }
}

/// Lo leído de una base: sus entradas, ordenadas por ruta.
#[derive(Default)]
pub struct Database {
    entries: Vec<Entry>,
    /// Tenía más entradas o grupos de los que se leen.
    pub truncated: bool,
}

impl Database {
    /// Las entradas vivas (sin las de la papelera).
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|entry| !entry.recycled)
    }

    /// Las entradas que cumplen `text`, con la regla de todos los buscadores
    /// ([`Query`]): por título, grupo, usuario o etiqueta.
    pub fn search<'a>(&'a self, text: &str) -> impl Iterator<Item = &'a Entry> + 'a {
        let query = Query::parse(text);
        self.entries()
            .filter(move |entry| query.finds(&entry.search))
    }

    /// Una entrada por su identificador (también si está en la papelera).
    pub fn find(&self, uuid: Uuid) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.uuid == uuid)
    }

    pub fn len(&self) -> usize {
        self.entries().count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Un texto de la base, acotado y sin caracteres de control.
fn clip(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Las etiquetas de una entrada o de un grupo: las suyas y las de los grupos
/// en los que está (`above`), que en KeePass también se heredan.
fn tags_of(own: &[String], above: &[String]) -> Vec<String> {
    let mut all: Vec<String> = own.iter().chain(above).cloned().collect();
    tags::sanitize(&mut all);
    all
}

/// Un secreto de la base: tal cual, salvo que sea desmedido.
fn secret(text: &str) -> Option<Zeroizing<String>> {
    (!text.is_empty() && text.len() <= MAX_SECRET).then(|| Zeroizing::new(text.to_string()))
}

/// La configuración TOTP de una entrada, venga como venga: el atributo
/// `otp` de KeePassXC (una URI `otpauth://`, o el formato `key=…` antiguo),
/// los atributos «TOTP Seed» y «TOTP Settings» de los complementos de
/// KeePass, o los `TimeOtp-…` de KeePass 2.
fn otp_of(entry: &::keepass::db::Entry) -> Option<Zeroizing<String>> {
    let field = |name: &str| entry.get(name).map(str::trim).filter(|v| !v.is_empty());
    if let Some(otp) = field("otp") {
        // «encoder=steam» no da cifras: no sirve para contestar aquí.
        if otp.to_ascii_lowercase().contains("encoder=steam") {
            return None;
        }
        if otp.len() >= 10 && otp[..10].eq_ignore_ascii_case("otpauth://") {
            return secret(otp);
        }
        // Formato antiguo de KeePassXC: «key=BASE32&step=30&size=6».
        if otp.contains("key=") {
            let value = |name: &str| {
                otp.split('&')
                    .filter_map(|pair| pair.split_once('='))
                    .find(|(key, _)| key.eq_ignore_ascii_case(name))
                    .map(|(_, value)| value)
            };
            return secret(&uri(
                value("key")?,
                "SHA1",
                value("size").unwrap_or("6"),
                value("step").unwrap_or("30"),
            ));
        }
        return secret(otp);
    }
    if let Some(seed) = field("TOTP Seed") {
        // «30;6»: periodo y cifras. «30;S» es el formato de Steam.
        let settings = field("TOTP Settings").unwrap_or("30;6");
        let mut parts = settings.split(';').map(str::trim);
        let period = parts.next().unwrap_or("30");
        let digits = parts.next().unwrap_or("6");
        if !digits.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        return secret(&uri(seed, "SHA1", digits, period));
    }
    if let Some(seed) = field("TimeOtp-Secret-Base32") {
        let algorithm = match field("TimeOtp-Algorithm").unwrap_or("HMAC-SHA-1") {
            "HMAC-SHA-256" => "SHA256",
            "HMAC-SHA-512" => "SHA512",
            _ => "SHA1",
        };
        return secret(&uri(
            seed,
            algorithm,
            field("TimeOtp-Length").unwrap_or("6"),
            field("TimeOtp-Period").unwrap_or("30"),
        ));
    }
    None
}

/// URI `otpauth://` con los parámetros dados (los valida [`Totp::parse`]).
fn uri(seed: &str, algorithm: &str, digits: &str, period: &str) -> String {
    // El secreto es base32: sin nada que haya que escapar, salvo el relleno.
    let seed: String = seed.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    format!(
        "otpauth://totp/KeePass?secret={seed}&algorithm={algorithm}&digits={digits}&period={period}"
    )
}

/// Pasa lo que ha leído la librería a lo poco que se usa aquí, con límites.
fn collect(db: &::keepass::Database) -> Database {
    let bin = db.meta.recyclebin_uuid;
    let mut out = Database::default();
    let mut groups = 0usize;
    // (grupo, ruta de sus grupos, etiquetas de ellos, profundidad, está en
    // la papelera)
    let mut pending = vec![(db.root().id(), String::new(), vec![], 0usize, false)];
    while let Some((id, path, above, depth, recycled)) = pending.pop() {
        let Some(group) = db.group(id) else {
            continue;
        };
        let given = tags_of(&group.tags, &above);
        for entry in group.entries() {
            if out.entries.len() >= MAX_ENTRIES {
                out.truncated = true;
                break;
            }
            let password = entry.get_password().unwrap_or_default();
            let title = clip(entry.get_title().unwrap_or_default(), MAX_TEXT);
            let username = clip(entry.get_username().unwrap_or_default(), MAX_TEXT);
            let tags = tags_of(&entry.tags, &given);
            out.entries.push(Entry {
                uuid: entry.id().uuid(),
                search: Searchable::new(
                    [title.as_str(), &path, &username],
                    tags.iter().map(String::as_str),
                ),
                title,
                group: path.clone(),
                username,
                tags,
                // Una contraseña desmedida no es una contraseña.
                password: secret(password).unwrap_or_default(),
                otp: otp_of(&entry),
                recycled,
            });
        }
        if depth >= MAX_DEPTH {
            out.truncated |= group.group_ids().next().is_some();
            continue;
        }
        for child in group.groups() {
            groups += 1;
            if groups > MAX_GROUPS {
                out.truncated = true;
                break;
            }
            let name = clip(&child.name, MAX_TEXT);
            let mut child_path = if path.is_empty() {
                name
            } else {
                format!("{path} / {name}")
            };
            if child_path.chars().count() > MAX_TEXT {
                child_path = child_path.chars().take(MAX_TEXT).collect();
            }
            let in_bin = recycled || Some(child.id().uuid()) == bin;
            pending.push((child.id(), child_path, given.clone(), depth + 1, in_bin));
        }
    }
    out.entries.sort_by_cached_key(|entry| {
        (
            entry.recycled,
            entry.group.to_lowercase(),
            entry.title.to_lowercase(),
        )
    });
    out
}

// ----------------------------------------------------------------------
// Abrir un fichero
// ----------------------------------------------------------------------

/// Lee un fichero entero, si no pasa de `max` bytes.
fn read_limited(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut data = Vec::new();
    // Uno más del tope, para distinguir «justo el tope» de «más».
    file.take(max + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if data.len() as u64 > max {
        return Err(trf!(
            "{path}: ocupa más de {max} MiB",
            path = path.display(),
            max = max / (1024 * 1024)
        ));
    }
    Ok(data)
}

/// Un entero de la cabecera, en el orden de bytes de KDBX (el pequeño
/// primero), ocupe 4 u 8 bytes.
fn little_endian(bytes: &[u8]) -> Option<u64> {
    match bytes.len() {
        4 => Some(u64::from(u32::from_le_bytes(bytes.try_into().ok()?))),
        8 => Some(u64::from_le_bytes(bytes.try_into().ok()?)),
        _ => None,
    }
}

fn too_costly(what: String) -> OpenError {
    OpenError::Invalid(trf!(
        "pide un coste desmedido para derivar su clave ({what}); no se abre",
        what
    ))
}

/// Un trozo de un diccionario de variantes: su largo (4 bytes) y su
/// contenido. Avanza `at` hasta lo que sigue.
fn chunk<'a>(dictionary: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let start = at.checked_add(4)?;
    let size = u32::from_le_bytes(dictionary.get(*at..start)?.try_into().ok()?) as usize;
    let value = dictionary.get(start..start.checked_add(size)?)?;
    *at = start + size;
    Some(value)
}

/// Comprueba los parámetros de derivación de clave de una cabecera KDBX 4
/// (un diccionario de variantes).
fn check_kdf_parameters(dictionary: &[u8]) -> Result<(), OpenError> {
    let truncated = || OpenError::Invalid(tr("su cabecera está incompleta").into());
    let mut at = 2; // versión del diccionario
    let (mut memory, mut iterations) = (None, None);
    for _ in 0..MAX_HEADER_FIELDS {
        let Some(kind) = dictionary.get(at) else {
            return Err(truncated());
        };
        if *kind == 0 {
            break;
        }
        at += 1;
        let name = chunk(dictionary, &mut at).ok_or_else(truncated)?;
        let value = chunk(dictionary, &mut at).ok_or_else(truncated)?;
        let number = || {
            little_endian(value).ok_or_else(|| {
                OpenError::Invalid(tr("su cabecera tiene un valor mal formado").into())
            })
        };
        match name {
            b"R" => {
                let rounds = number()?;
                if rounds > MAX_AES_ROUNDS {
                    return Err(too_costly(trf!("{rounds} rondas de AES", rounds)));
                }
            }
            b"M" => {
                let bytes = number()?;
                if bytes > MAX_ARGON2_MEMORY {
                    return Err(too_costly(trf!(
                        "{mib} MiB de memoria",
                        mib = bytes / (1024 * 1024)
                    )));
                }
                memory = Some(bytes);
            }
            b"I" => iterations = Some(number()?),
            b"P" => {
                let lanes = number()?;
                if lanes > MAX_ARGON2_PARALLELISM {
                    return Err(too_costly(trf!("{lanes} hilos", lanes)));
                }
            }
            _ => {}
        }
    }
    if let (Some(memory), Some(iterations)) = (memory, iterations)
        && memory.saturating_mul(iterations) > MAX_ARGON2_WORK
    {
        return Err(too_costly(trf!(
            "{iterations} pasadas sobre {mib} MiB",
            iterations,
            mib = memory / (1024 * 1024)
        )));
    }
    Ok(())
}

/// Lo que se sabe de una base por su cabecera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Header {
    /// Versión: 3 o 4.
    major: u16,
    /// Dónde termina la cabecera.
    end: usize,
}

/// Mira la cabecera (que va sin cifrar) antes de dejar que la librería
/// derive la clave: que sea KDBX 3 o 4 y que no pida costes desmedidos. Se
/// revisan todos los campos, por si alguno viniera repetido.
fn check_header(data: &[u8]) -> Result<Header, OpenError> {
    const SIGNATURE: [u8; 8] = [0x03, 0xD9, 0xA2, 0x9A, 0x67, 0xFB, 0x4B, 0xB5];
    let not_kdbx =
        || OpenError::Invalid(tr("no es una base de KeePass en formato KDBX 3 o 4").into());
    let truncated = || OpenError::Invalid(tr("su cabecera está incompleta").into());
    if data.len() < 12 || data[..8] != SIGNATURE {
        return Err(not_kdbx());
    }
    let major = u16::from_le_bytes([data[10], data[11]]);
    // KDBX 3 mide cada campo con 2 bytes; KDBX 4, con 4.
    let size_bytes = match major {
        3 => 2,
        4 => 4,
        _ => return Err(not_kdbx()),
    };
    let mut at = 12;
    let mut kdf_seen = false;
    for _ in 0..MAX_HEADER_FIELDS {
        let id = *data.get(at).ok_or_else(truncated)?;
        let size_field = data
            .get(at + 1..at + 1 + size_bytes)
            .ok_or_else(truncated)?;
        let size = if size_bytes == 2 {
            usize::from(u16::from_le_bytes([size_field[0], size_field[1]]))
        } else {
            u32::from_le_bytes([size_field[0], size_field[1], size_field[2], size_field[3]])
                as usize
        };
        let start = at + 1 + size_bytes;
        let value = start
            .checked_add(size)
            .and_then(|end| data.get(start..end))
            .ok_or_else(truncated)?;
        at = start + size;
        match (major, id) {
            (_, 0) if kdf_seen => return Ok(Header { major, end: at }),
            (_, 0) => return Err(truncated()),
            // TransformRounds de KDBX 3 (AES-KDF).
            (3, 6) => {
                let rounds = little_endian(value).ok_or_else(truncated)?;
                if rounds > MAX_AES_ROUNDS {
                    return Err(too_costly(trf!("{rounds} rondas de AES", rounds)));
                }
                kdf_seen = true;
            }
            // KdfParameters de KDBX 4.
            (4, 11) => {
                check_kdf_parameters(value)?;
                kdf_seen = true;
            }
            _ => {}
        }
    }
    Err(truncated())
}

/// Abre una base y lee sus entradas. Bloquea mientras deriva la clave (del
/// orden de un segundo): no es para el hilo de la interfaz.
pub fn open_file(
    file: &Path,
    key_file: Option<&Path>,
    master: &str,
) -> Result<Database, OpenError> {
    use ::keepass::db::DatabaseOpenError;
    use ::keepass::error::DatabaseKeyError;

    let data = read_limited(file, MAX_FILE).map_err(OpenError::Missing)?;
    let header = check_header(&data)?;
    let mut key = ::keepass::DatabaseKey::new();
    if !master.is_empty() {
        key = key.with_password(master);
    }
    match key_file {
        Some(path) => {
            let bytes =
                Zeroizing::new(read_limited(path, MAX_KEY_FILE).map_err(OpenError::KeyFile)?);
            key = key
                .with_keyfile(&mut bytes.as_slice())
                .map_err(|e| OpenError::KeyFile(e.to_string()))?;
        }
        // Sin contraseña ni fichero de clave no hay con qué abrir.
        None if master.is_empty() => return Err(OpenError::WrongKey),
        None => {}
    }
    // Un fallo interno de la librería con un fichero retorcido no debe
    // llevarse por delante la aplicación.
    let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ::keepass::Database::parse(&data, key).map(|db| collect(&db))
    }));
    match parsed {
        Ok(Ok(database)) => Ok(database),
        Ok(Err(DatabaseOpenError::Key(
            DatabaseKeyError::IncorrectKey | DatabaseKeyError::EmptyKey,
        ))) => Err(OpenError::WrongKey),
        Ok(Err(DatabaseOpenError::Key(e))) => Err(OpenError::KeyFile(e.to_string())),
        // KDBX 3 no autentica la cabecera: con otra clave, el cuerpo (AES o
        // Twofish en CBC) sale con un relleno imposible y la librería lo da
        // por error de descifrado antes de comprobar la clave. Si el cuerpo
        // tiene un largo posible (bloques enteros), es la clave; si no, la
        // base está cortada.
        Ok(Err(DatabaseOpenError::Cryptography(_)))
            if header.major == 3 && (data.len() - header.end).is_multiple_of(16) =>
        {
            Err(OpenError::WrongKey)
        }
        Ok(Err(e)) => Err(OpenError::Invalid(trf!(
            "está dañada o incompleta ({detail})",
            detail = e
        ))),
        Err(_) => Err(OpenError::Invalid(
            tr("la librería de KeePass no ha podido leerla").into(),
        )),
    }
}

// ----------------------------------------------------------------------
// Bases abiertas durante la sesión
// ----------------------------------------------------------------------

/// Qué base es: su fichero y su fichero de clave, ya con la ruta completa.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct DbKey {
    file: PathBuf,
    key_file: Option<PathBuf>,
}

impl DbKey {
    fn of(reference: &KeePassRef) -> Self {
        let key_file = reference.key_file.trim();
        Self {
            file: crate::paths::expand_tilde(&reference.file),
            key_file: (!key_file.is_empty()).then(|| crate::paths::expand_tilde(key_file)),
        }
    }
}

/// Tamaño y fecha de un fichero: si cambian, hay que volver a leerlo.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn of(path: &Path) -> Result<Self, OpenError> {
        let meta = std::fs::metadata(path)
            .map_err(|e| OpenError::Missing(format!("{}: {e}", path.display())))?;
        Ok(Self {
            len: meta.len(),
            modified: meta.modified().ok(),
        })
    }
}

struct Opened {
    master: Zeroizing<String>,
    stamp: Stamp,
    database: Arc<Database>,
}

/// Turno de una base: quien lo tiene es el único que la abre o que pregunta
/// por su contraseña maestra, para que diez conexiones a la vez no hagan
/// diez preguntas.
#[derive(Default)]
struct Gate {
    turn: tokio::sync::Mutex<()>,
    /// Veces que se ha cancelado la pregunta de la contraseña maestra.
    cancelled: AtomicU64,
}

#[derive(Default)]
struct Inner {
    opened: HashMap<DbKey, Opened>,
    /// Contraseñas maestras que ofrece el baúl de GodRemote, por su nombre
    /// en él ([`vault_key`]).
    offered: HashMap<String, Zeroizing<String>>,
    /// Las que el usuario ha pedido guardar en el baúl: (nombre, valor).
    to_save: Vec<(String, Zeroizing<String>)>,
    gates: HashMap<DbKey, Arc<Gate>>,
}

/// Las bases de KeePass abiertas mientras dura la sesión, con sus
/// contraseñas maestras en memoria.
#[derive(Default)]
pub struct Store {
    inner: Mutex<Inner>,
}

/// El de la aplicación.
pub fn store() -> &'static Arc<Store> {
    static STORE: LazyLock<Arc<Store>> = LazyLock::new(Default::default);
    &STORE
}

/// Olvida todas las bases abiertas y sus contraseñas maestras (el baúl de
/// GodRemote se ha bloqueado). Lo pendiente de guardar en él se descarta.
pub fn forget_all() {
    store().forget_all();
}

/// Lo que se saca de una entrada para conectar.
pub struct Found {
    pub username: String,
    pub password: Zeroizing<String>,
    pub totp: Option<Totp>,
}

impl Store {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        // Un pánico en otro hilo no deja inservibles las bases.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn forget_all(&self) {
        let mut inner = self.inner();
        inner.opened.clear();
        inner.offered.clear();
        inner.to_save.clear();
    }

    /// `true` si esa base ya está abierta en esta sesión.
    pub fn is_open(&self, reference: &KeePassRef) -> bool {
        self.inner().opened.contains_key(&DbKey::of(reference))
    }

    /// Bases abiertas ahora mismo.
    pub fn open_count(&self) -> usize {
        self.inner().opened.len()
    }

    /// El baúl de GodRemote tiene guardada una contraseña maestra con ese
    /// nombre ([`vault_key`]): se probará antes de preguntar.
    pub fn offer_master(&self, vault_key: &str, master: &str) {
        let mut inner = self.inner();
        if inner.offered.get(vault_key).map(|known| known.as_str()) != Some(master) {
            inner
                .offered
                .insert(vault_key.to_string(), Zeroizing::new(master.to_string()));
        }
    }

    /// Contraseñas maestras que el usuario ha pedido guardar en el baúl de
    /// GodRemote: (nombre en el baúl, valor). Ya han abierto su base.
    pub fn take_pending_saves(&self) -> Vec<(String, Zeroizing<String>)> {
        std::mem::take(&mut self.inner().to_save)
    }

    /// Hay algo que guardar en el baúl.
    pub fn has_pending_saves(&self) -> bool {
        !self.inner().to_save.is_empty()
    }

    fn queue_save(&self, file: &str, master: &str) {
        let mut inner = self.inner();
        let key = vault_key(file);
        inner.to_save.retain(|(known, _)| *known != key);
        inner
            .to_save
            .push((key, Zeroizing::new(master.to_string())));
    }

    /// La base de una referencia, si ya está abierta y su fichero no ha
    /// cambiado. No bloquea.
    fn fresh(&self, key: &DbKey) -> Result<Option<Arc<Database>>, OpenError> {
        let stamp = Stamp::of(&key.file)?;
        Ok(self
            .inner()
            .opened
            .get(key)
            .filter(|opened| opened.stamp == stamp)
            .map(|opened| opened.database.clone()))
    }

    /// Abre la base de una referencia: con `master` si se da y, si no, con
    /// lo que se sepa (la contraseña con la que ya se abrió en esta sesión o
    /// la que ofrezca el baúl). Con `save`, la contraseña que valga queda
    /// pendiente de guardarse en el baúl de GodRemote. Bloquea mientras
    /// deriva la clave: no es para el hilo de la interfaz.
    pub fn open(
        &self,
        reference: &KeePassRef,
        master: Option<&str>,
        save: bool,
    ) -> Result<Arc<Database>, OpenError> {
        let key = DbKey::of(reference);
        let stamp = Stamp::of(&key.file)?;
        let file = reference.file.trim();
        let in_vault = vault_key(file);
        // Contraseñas con las que probar, por orden.
        let mut candidates: Vec<Zeroizing<String>> = vec![];
        {
            let inner = self.inner();
            let opened = inner.opened.get(&key);
            if let Some(opened) = opened
                && opened.stamp == stamp
                && master.is_none_or(|m| m == opened.master.as_str())
            {
                return Ok(opened.database.clone());
            }
            match master {
                Some(master) => candidates.push(Zeroizing::new(master.to_string())),
                None => {
                    candidates.extend(opened.map(|o| o.master.clone()));
                    if let Some(offered) = inner.offered.get(&in_vault)
                        && !candidates.contains(offered)
                    {
                        candidates.push(offered.clone());
                    }
                }
            }
        }
        let had_candidates = !candidates.is_empty();
        // Una base protegida solo por su fichero de clave no tiene contraseña.
        if master.is_none() && key.key_file.is_some() && !candidates.iter().any(|c| c.is_empty()) {
            candidates.push(Zeroizing::new(String::new()));
        }
        for candidate in candidates {
            match open_file(&key.file, key.key_file.as_deref(), &candidate) {
                Ok(database) => {
                    let database = Arc::new(database);
                    self.inner().opened.insert(
                        key,
                        Opened {
                            master: candidate.clone(),
                            stamp,
                            database: database.clone(),
                        },
                    );
                    if save && !candidate.is_empty() {
                        self.queue_save(file, &candidate);
                    }
                    return Ok(database);
                }
                Err(OpenError::WrongKey) => {}
                Err(other) => return Err(other),
            }
        }
        // Nada de lo que se sabía vale ya.
        if master.is_some() {
            return Err(OpenError::WrongKey);
        }
        let mut inner = self.inner();
        inner.opened.remove(&key);
        inner.offered.remove(&in_vault);
        Err(OpenError::Locked {
            stale: had_candidates,
        })
    }

    fn gate(&self, key: &DbKey) -> Arc<Gate> {
        self.inner().gates.entry(key.clone()).or_default().clone()
    }

    /// [`Store::open`] sin bloquear el hilo de las conexiones.
    async fn open_in_background(
        self: &Arc<Self>,
        reference: &KeePassRef,
        master: Option<Zeroizing<String>>,
        save: bool,
    ) -> Result<Arc<Database>, OpenError> {
        let store = self.clone();
        let reference = reference.clone();
        tokio::task::spawn_blocking(move || {
            store.open(&reference, master.as_ref().map(|m| m.as_str()), save)
        })
        .await
        .unwrap_or_else(|_| {
            Err(OpenError::Invalid(
                tr("la librería de KeePass no ha podido leerla").into(),
            ))
        })
    }

    /// Lee de KeePass lo que indica una referencia, abriendo la base si hace
    /// falta (y preguntando su contraseña maestra la primera vez). El error
    /// es el motivo, listo para enseñar.
    pub async fn lookup(
        self: &Arc<Self>,
        reference: &KeePassRef,
        prompter: &Prompter,
        status: &(dyn Fn(String) + Send + Sync),
    ) -> Result<Found, String> {
        reference.validate()?;
        let key = DbKey::of(reference);
        let name = reference.file_name();
        let gate = self.gate(&key);
        let cancelled_before = gate.cancelled.load(Ordering::SeqCst);
        let _turn = gate.turn.lock().await;

        let mut opened = match self.fresh(&key) {
            Ok(Some(database)) => Ok(database),
            Ok(None) => {
                status(trf!("Abriendo la base de KeePass «{name}»…", name));
                self.open_in_background(reference, None, false).await
            }
            Err(e) => Err(e),
        };
        let mut attempts = 0;
        let database = loop {
            let message = match opened {
                Ok(database) => break database,
                Err(OpenError::Locked { stale: false }) => {
                    trf!("Contraseña maestra de la base de KeePass «{name}»", name)
                }
                Err(OpenError::Locked { stale: true }) => trf!(
                    "La contraseña maestra que había guardada ya no vale. Contraseña maestra de \
                     la base de KeePass «{name}»",
                    name
                ),
                Err(OpenError::WrongKey) if attempts < 3 => trf!(
                    "Esa no es. Contraseña maestra de la base de KeePass «{name}»",
                    name
                ),
                Err(other) => return Err(other.to_string()),
            };
            // Quien esperaba turno mientras otro cancelaba esta misma
            // pregunta no la vuelve a hacer.
            if gate.cancelled.load(Ordering::SeqCst) != cancelled_before {
                return Err(tr("no se ha dado la contraseña maestra de KeePass").into());
            }
            let Some(answer) = prompter.secret("KeePass", &message, false, true).await else {
                gate.cancelled.fetch_add(1, Ordering::SeqCst);
                return Err(tr("no se ha dado la contraseña maestra de KeePass").into());
            };
            attempts += 1;
            status(trf!("Abriendo la base de KeePass «{name}»…", name));
            let master = Zeroizing::new(answer.value);
            opened = self
                .open_in_background(reference, Some(master), answer.save)
                .await;
        };

        let label = reference.entry_label();
        let Some(entry) = database.find(reference.entry) else {
            return Err(trf!(
                "la entrada «{label}» ya no está en la base de KeePass «{name}»",
                label,
                name
            ));
        };
        if entry.recycled {
            return Err(trf!(
                "la entrada «{label}» está en la papelera de la base de KeePass «{name}»",
                label,
                name
            ));
        }
        Ok(Found {
            username: entry.username.clone(),
            password: entry.password.clone(),
            totp: entry.totp(),
        })
    }

    /// Completa lo necesario para conectar con lo que diga la entrada de
    /// KeePass del equipo. `None` si el equipo no usa KeePass.
    ///
    /// Con la entrada: su contraseña pasa a `creds` (como passphrase si el
    /// equipo se autentica con clave privada), su usuario se usa si el
    /// equipo no tiene y su TOTP sirve para el segundo factor si el equipo
    /// no tiene el suyo. Sin ella (no está el fichero, la contraseña maestra
    /// no vale, la entrada ya no existe…) se dice por qué y `creds` queda
    /// como estaba: la conexión preguntará como siempre.
    pub async fn fill(
        self: &Arc<Self>,
        session: &Session,
        creds: &mut Credentials,
        prompter: &Prompter,
        status: &(dyn Fn(String) + Send + Sync),
    ) -> Option<Filled> {
        let reference = session.keepass.as_ref()?;
        let mut filled = Filled {
            session: session.clone(),
            prompter: prompter.clone(),
            problem: None,
        };
        match self.lookup(reference, prompter, status).await {
            Ok(found) => {
                if filled.session.username.trim().is_empty() {
                    filled.session.username = found.username.trim().to_string();
                }
                if !found.password.is_empty() {
                    let password = Some(found.password.to_string());
                    if session.protocol.is_ssh() && session.auth == AuthMethod::Key {
                        creds.passphrase = password;
                    } else {
                        creds.password = password;
                    }
                }
                if creds.totp.is_none() && !reference.no_totp {
                    creds.totp = found.totp;
                }
                status(trf!(
                    "Credenciales leídas de KeePass («{entry}»)",
                    entry = reference.entry_label()
                ));
            }
            Err(reason) => {
                let notice = trf!("No se ha podido usar KeePass: {reason}.", reason);
                status(notice.clone());
                // El motivo, también en la pregunta que venga ahora.
                filled.prompter = prompter.with_preface(notice.clone());
                filled.problem = Some(notice);
            }
        }
        // Un equipo SSH (o FTP no anónimo) sin usuario (lo ponía KeePass) no
        // puede ni empezar.
        if needs_user(&filled.session) {
            let message = trf!(
                "Usuario para {host} (no lo indican ni el equipo ni KeePass)",
                host = session.host.trim()
            );
            if let Some(answer) = filled
                .prompter
                .secret(tr("Usuario"), &message, true, false)
                .await
            {
                filled.session.username = answer.value.trim().to_string();
            }
        }
        Some(filled)
    }
}

/// Un equipo con lo que KeePass ha aportado.
pub struct Filled {
    /// El equipo, con el usuario de la entrada si no tenía el suyo.
    pub session: Session,
    /// Por dónde preguntar al usuario: si KeePass no ha servido, la
    /// siguiente pregunta empieza diciendo por qué.
    pub prompter: Prompter,
    /// Por qué no ha servido KeePass, si no ha servido.
    pub problem: Option<String>,
}

/// `true` si al equipo le falta el usuario y no puede entrar sin él: SSH, o
/// FTP sin «Anónimo» (sin usuario, FTP entraría como `anonymous` sin
/// decirlo). Lo pregunta [`fill`] cuando debía ponerlo la entrada.
pub(crate) fn needs_user(session: &Session) -> bool {
    let named = session.protocol.is_ssh()
        || (session.protocol == crate::model::Protocol::Ftp && !session.ftp.anonymous);
    named && session.username.trim().is_empty()
}

/// [`Store::fill`] con las bases de la aplicación. Si la entrada del equipo
/// es de Bitwarden y no de KeePass, la lee de allí ([`crate::bitwarden`]).
pub async fn fill(
    session: &Session,
    creds: &mut Credentials,
    prompter: &Prompter,
    status: &(dyn Fn(String) + Send + Sync),
) -> Option<Filled> {
    if session.bitwarden.is_some() {
        return crate::bitwarden::fill(session, creds, prompter, status).await;
    }
    store().fill(session, creds, prompter, status).await
}

/// Como [`fill`], para los protocolos que solo usan una contraseña (VNC y
/// RDP): devuelve la que vale (la de KeePass o, si no ha servido, la que ya
/// se tenía).
pub async fn fill_password(
    session: &Session,
    password: Option<String>,
    prompter: &Prompter,
    status: &(dyn Fn(String) + Send + Sync),
) -> (Option<Filled>, Option<String>) {
    let mut creds = Credentials {
        password,
        ..Default::default()
    };
    let filled = fill(session, &mut creds, prompter, status).await;
    (filled, creds.password)
}

#[cfg(test)]
mod tests;
