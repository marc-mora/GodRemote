//! Credenciales sacadas de Bitwarden (o de un servidor compatible, como
//! Vaultwarden) con su herramienta oficial de línea de órdenes, `bw`.
//!
//! Un equipo puede indicar, en vez de guardar su contraseña en el baúl de
//! GodRemote, una entrada de Bitwarden: al conectar se lee con
//! `bw get item <id>` y se usan su contraseña, su usuario (si el equipo no
//! tiene el suyo) y su clave TOTP para el segundo factor (el código lo
//! calcula GodRemote: [`crate::totp`]).
//!
//! - **Solo `bw`**: GodRemote no habla con el servidor ni descifra nada. Y no
//!   usa `bw serve`, que mientras está desbloqueado abre en el equipo una API
//!   sin autenticación que cualquier programa podría consultar.
//! - **La sesión de `bw`** (`bw login`, y `bw config server …` con un
//!   servidor propio) la inicia el usuario una vez en un terminal: puede
//!   pedir la verificación en dos pasos, y GodRemote no la hace.
//! - **La contraseña maestra** se pide en un diálogo de GodRemote, nunca se
//!   guarda y se le pasa a `bw unlock` en una variable de entorno que solo
//!   tiene ese proceso (`--passwordenv`): ni en la línea de órdenes, que
//!   cualquier usuario del equipo puede leer (`ps`), ni en un fichero. (`bw`
//!   no la lee de la entrada estándar: o argumento, o fichero, o variable.)
//! - **La llave de sesión** que devuelve `bw unlock --raw` se queda en
//!   memoria (se pone a cero al soltarla) y viaja a las llamadas siguientes
//!   en `BW_SESSION`, también solo en el entorno del hijo. Se olvida —y se
//!   ejecuta `bw lock`— cuando se bloquea el baúl de GodRemote (también por
//!   inactividad) y al cerrar la aplicación (véase `ui::bitwarden_view`).
//! - **Lo que imprime `bw` es entrada no fiable**: cada llamada tiene tiempo
//!   límite y salida acotada, el JSON se valida y los textos se recortan.
//!   Los mensajes de error no llevan secretos.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::i18n::tr;
use crate::keepass::Filled;
use crate::model::{AuthMethod, Session};
use crate::ssh::{Credentials, Prompter};
use crate::totp::Totp;
use crate::trf;

// ----------------------------------------------------------------------
// La referencia que guarda un equipo
// ----------------------------------------------------------------------

/// De qué entrada de Bitwarden sale la contraseña de un equipo (o de los
/// equipos que heredan la autenticación de una carpeta). Solo se guarda su
/// identificador: nada de lo que hay dentro.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BitwardenRef {
    /// Identificador de la entrada: no cambia aunque se renombre o se mueva
    /// de carpeta en Bitwarden.
    #[serde(rename = "entrada")]
    pub item: Uuid,
    /// Su nombre cuando se eligió. Solo sirve para enseñarla.
    #[serde(rename = "nombre", skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// No usar la clave TOTP de la entrada como segundo factor.
    #[serde(rename = "sin_totp", skip_serializing_if = "std::ops::Not::not")]
    pub no_totp: bool,
}

impl BitwardenRef {
    /// Deja el nombre como se guarda: de una línea, recortado y acotado.
    pub fn clean(&mut self) {
        self.name = clip(&self.name, MAX_TEXT);
    }

    /// `true` si dice de qué entrada.
    pub fn is_complete(&self) -> bool {
        !self.item.is_nil()
    }

    /// Lo que le falta, para avisar al guardar la ficha.
    pub fn validate(&self) -> Result<(), String> {
        if self.item.is_nil() {
            return Err(tr("Elige la entrada de Bitwarden de la que sale la contraseña").into());
        }
        Ok(())
    }

    /// La entrada, como se le enseña al usuario.
    pub fn label(&self) -> String {
        if self.name.trim().is_empty() {
            self.item.to_string()
        } else {
            self.name.trim().to_string()
        }
    }
}

// ----------------------------------------------------------------------
// Límites
// ----------------------------------------------------------------------

/// Largo máximo de un nombre, un usuario o una dirección de las que se
/// enseñan.
const MAX_TEXT: usize = 512;
/// Largo máximo de una contraseña o de una clave TOTP.
const MAX_SECRET: usize = 4096;
/// Direcciones que se guardan de cada entrada.
const MAX_URIS: usize = 16;
/// Entradas que se enseñan de una búsqueda.
pub const MAX_ITEMS: usize = 5000;
/// Lo que se lee de los errores de `bw`.
const MAX_STDERR: usize = 64 * 1024;
/// Lo que se enseña de un error que no se reconoce.
const MAX_DETAIL: usize = 240;

/// Tiempos y tamaños de las llamadas a `bw` (las pruebas los acortan).
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// `status`, `get item`, `lock` y `--version`.
    pub quick: Duration,
    /// `unlock` (deriva la clave), `sync` (va al servidor) y `list items`.
    pub slow: Duration,
    /// Salida máxima de una búsqueda (trae las entradas enteras).
    pub list_output: usize,
    /// Salida máxima de lo demás (una entrada, el estado, la llave).
    pub output: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            quick: Duration::from_secs(30),
            slow: Duration::from_secs(90),
            list_output: 32 * 1024 * 1024,
            output: 4 * 1024 * 1024,
        }
    }
}

/// Variable de entorno con la que `bw unlock` recibe la contraseña maestra
/// (`--passwordenv`). Solo la tiene ese proceso.
pub const MASTER_ENV: &str = "GODREMOTE_BW_MASTER";

/// Variables del entorno de GodRemote que no deben llegar a `bw`: la sesión
/// la pone GodRemote, y las demás cambian el formato de lo que imprime.
const CLEARED_ENV: [&str; 7] = [
    "BW_SESSION",
    "BW_RESPONSE",
    "BW_RAW",
    "BW_QUIET",
    "BW_PRETTY",
    "BW_CLEANEXIT",
    MASTER_ENV,
];

// ----------------------------------------------------------------------
// Errores
// ----------------------------------------------------------------------

/// Por qué no se ha podido usar Bitwarden. Los textos van en minúscula,
/// para ir tras «No se ha podido usar Bitwarden: …».
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BwError {
    /// No se encuentra la herramienta (lo que se buscó).
    NotInstalled(String),
    /// `bw` no tiene ninguna sesión iniciada (`bw login`).
    NotLoggedIn,
    /// El baúl de Bitwarden está bloqueado: hace falta la contraseña maestra.
    Locked,
    /// La contraseña maestra no es esa.
    WrongPassword,
    /// No se ha dado la contraseña maestra.
    Cancelled,
    /// La entrada ya no existe (o no es de esta cuenta).
    NotFound,
    /// La entrada está en la papelera.
    InTrash,
    /// La entrada no es de inicio de sesión (es una nota, una tarjeta…).
    NotLogin,
    /// `bw` no ha terminado a tiempo.
    Timeout,
    /// `bw` ha impreso más de lo que se lee.
    TooBig,
    /// Lo que ha impreso no es lo esperado.
    Malformed,
    /// Otro fallo, con lo que dice `bw` (ya limpio y recortado).
    Failed(String),
}

impl std::fmt::Display for BwError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            BwError::NotInstalled(program) => trf!(
                "no se encuentra la herramienta de Bitwarden «{program}» (instálala, por ejemplo \
                 con «npm install -g @bitwarden/cli», o indica su ruta en Ajustes)",
                program
            ),
            BwError::NotLoggedIn => tr(
                "no hay ninguna sesión iniciada en Bitwarden: ejecuta una vez «bw login» en un \
                 terminal (con un servidor propio, antes «bw config server https://…»)",
            )
            .into(),
            BwError::Locked => tr("el baúl de Bitwarden está bloqueado").into(),
            BwError::WrongPassword => {
                tr("la contraseña maestra de Bitwarden no es correcta").into()
            }
            BwError::Cancelled => tr("no se ha dado la contraseña maestra de Bitwarden").into(),
            BwError::NotFound => tr("la entrada ya no está en Bitwarden").into(),
            BwError::InTrash => tr("la entrada está en la papelera de Bitwarden").into(),
            BwError::NotLogin => tr("la entrada de Bitwarden no es de inicio de sesión").into(),
            BwError::Timeout => tr("la herramienta de Bitwarden no ha contestado a tiempo").into(),
            BwError::TooBig => {
                tr("la herramienta de Bitwarden ha devuelto demasiados datos (afina la búsqueda)")
                    .into()
            }
            BwError::Malformed => {
                tr("la herramienta de Bitwarden ha devuelto algo que no se entiende").into()
            }
            BwError::Failed(detail) => trf!("bw dice: {detail}", detail),
        };
        f.write_str(&text)
    }
}

/// Lo que significa un error de `bw` (lo que escribe en su salida de
/// errores). Se compara con sus mensajes en inglés, que no se traducen.
/// `unlocking`: el error es de `bw unlock`, donde un fallo al descifrar
/// quiere decir que la contraseña maestra no es esa.
fn classify(stderr: &str, unlocking: bool) -> BwError {
    let lower = stderr.to_lowercase();
    if lower.contains("you are not logged in") {
        return BwError::NotLoggedIn;
    }
    if lower.contains("vault is locked") {
        return BwError::Locked;
    }
    if unlocking
        && (lower.contains("invalid master password")
            || lower.contains("decryption operation failed")
            || lower.contains("master password is required"))
    {
        return BwError::WrongPassword;
    }
    let detail = last_line(stderr);
    if detail
        .trim_end_matches('.')
        .eq_ignore_ascii_case("not found")
    {
        return BwError::NotFound;
    }
    if detail.is_empty() {
        return BwError::Failed(tr("ha terminado con un error, sin decir cuál").into());
    }
    BwError::Failed(detail)
}

/// La última línea con algo de un mensaje de error de `bw` (es la que dice
/// qué ha pasado: antes van los registros internos y la pila de llamadas),
/// limpia y recortada.
fn last_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .rev()
        .find(|line| {
            !line.is_empty()
                && !line.starts_with("at ")
                && !line.starts_with('}')
                && !line.starts_with("ERROR ")
                && !line.starts_with("Could not find ")
        })
        .unwrap_or_default();
    clip(line, MAX_DETAIL)
}

// ----------------------------------------------------------------------
// El programa
// ----------------------------------------------------------------------

/// Programa `bw` de los ajustes, tal como se escribió (vacío: el del PATH).
static PROGRAM: LazyLock<RwLock<String>> = LazyLock::new(Default::default);

/// Fija el programa `bw` de los ajustes. Se llama en cada fotograma: solo
/// escribe si ha cambiado.
pub fn set_program(program: &str) {
    let program = program.trim();
    let same = PROGRAM
        .read()
        .map(|known| *known == program)
        .unwrap_or(false);
    if !same && let Ok(mut known) = PROGRAM.write() {
        *known = program.to_string();
    }
}

fn configured_program() -> String {
    PROGRAM.read().map(|p| p.clone()).unwrap_or_default()
}

/// Nombres con los que se busca la herramienta en el PATH. En Windows, la
/// instalada con npm es un `bw.cmd`; la independiente, un `bw.exe`.
fn program_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["bw.exe", "bw.cmd"]
    } else {
        &["bw"]
    }
}

/// Carpetas donde se busca, además del PATH: las de Homebrew, npm y snap
/// (a una aplicación abierta desde el escritorio le suele llegar un PATH
/// corto).
fn extra_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![];
    if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            dirs.push(PathBuf::from(appdata).join("npm"));
        }
    } else {
        dirs.extend(
            ["/opt/homebrew/bin", "/usr/local/bin", "/snap/bin"]
                .into_iter()
                .map(PathBuf::from),
        );
        let home = crate::paths::home_dir();
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join(".npm-global/bin"));
    }
    dirs
}

/// Busca un programa por su nombre en el PATH y en [`extra_dirs`]. Las
/// carpetas relativas del PATH («.») no cuentan: no se ejecuta un `bw` de la
/// carpeta en la que se haya abierto GodRemote.
fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .chain(extra_dirs())
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| candidate.is_file())
}

/// El programa que se ejecutará: el de los ajustes (una ruta, o un nombre
/// que se busca en el PATH) o, sin él, `bw`.
pub fn resolve_program(configured: &str) -> Result<PathBuf, BwError> {
    let configured = configured.trim();
    if configured.is_empty() {
        return find_in_path(program_names())
            .ok_or_else(|| BwError::NotInstalled(program_names()[0].to_string()));
    }
    let is_path = configured.starts_with('~') || configured.contains(['/', '\\']);
    if is_path {
        let path = crate::paths::expand_tilde(configured);
        return if path.is_file() {
            Ok(path)
        } else {
            Err(BwError::NotInstalled(path.display().to_string()))
        };
    }
    find_in_path(&[configured]).ok_or_else(|| BwError::NotInstalled(configured.to_string()))
}

/// El programa de los ajustes de la aplicación, ya buscado.
pub fn program() -> Result<PathBuf, BwError> {
    resolve_program(&configured_program())
}

// ----------------------------------------------------------------------
// Llamar a `bw`
// ----------------------------------------------------------------------

/// Lo que ha hecho una llamada.
struct Ran {
    ok: bool,
    /// Su salida (puede llevar secretos: se pone a cero al soltarla).
    stdout: Zeroizing<Vec<u8>>,
    /// Su salida de errores, sin los secretos que se le hayan dado.
    stderr: String,
}

/// Solo un `bw` a la vez: guarda su estado en un fichero, y dos a la vez
/// podrían pisarse.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Añade `data` a un búfer de secretos sin dejar copias sueltas: cuando no
/// cabe, se pasa a uno mayor y el viejo se pone a cero al soltarlo.
fn push_secret(buffer: &mut Zeroizing<Vec<u8>>, data: &[u8]) {
    if buffer.len() + data.len() > buffer.capacity() {
        let wanted = (buffer.len() + data.len()).max(buffer.capacity() * 2);
        let mut bigger = Zeroizing::new(Vec::with_capacity(wanted));
        bigger.extend_from_slice(buffer);
        *buffer = bigger;
    }
    buffer.extend_from_slice(data);
}

/// Lee una tubería en otro hilo, hasta `max` bytes. Con `overflow`, si hay
/// más lo levanta y deja de leer (se parará el proceso); sin él, se queda
/// con los últimos `max` bytes, que en un error son los que dicen qué ha
/// pasado (y sigue leyendo, para que el proceso no se quede esperando a
/// poder escribir).
fn read_pipe(
    mut pipe: impl Read + Send + 'static,
    max: usize,
    overflow: Option<Arc<AtomicBool>>,
) -> std::sync::mpsc::Receiver<Zeroizing<Vec<u8>>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut data = Zeroizing::new(Vec::with_capacity(max.min(64 * 1024)));
        let mut chunk = Zeroizing::new([0u8; 16 * 1024]);
        loop {
            match pipe.read(&mut chunk[..]) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if data.len() + n > max {
                        if let Some(overflow) = &overflow {
                            overflow.store(true, Ordering::SeqCst);
                            break;
                        }
                        let excess = (data.len() + n - max).min(data.len());
                        data.drain(..excess);
                    }
                    push_secret(&mut data, &chunk[..n.min(max)]);
                }
            }
        }
        let _ = tx.send(data);
    });
    rx
}

/// Para un proceso que no termina (y, en Unix, lo que haya lanzado).
fn stop(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-s", "KILL", "--", &format!("-{}", child.id())])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Ejecuta `bw` con estos argumentos. La llave de sesión y la contraseña
/// maestra van solo en el entorno del proceso hijo; nunca en los
/// argumentos. Bloquea hasta que termina o se le acaba el tiempo.
fn run(
    program: &Path,
    args: &[&str],
    session: Option<&str>,
    master: Option<&str>,
    timeout: Duration,
    max_output: usize,
) -> Result<Ran, BwError> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in CLEARED_ENV {
        command.env_remove(name);
    }
    // Que nunca se quede esperando a que alguien teclee algo.
    command.env("BW_NOINTERACTION", "true");
    if let Some(session) = session {
        command.env("BW_SESSION", session);
    }
    if let Some(master) = master {
        command.env(MASTER_ENV, master);
    }
    // El `bw` de npm es un guion de node: node suele estar a su lado, y a
    // una aplicación abierta desde el escritorio le llega un PATH corto.
    if let Some(dir) = program.parent().filter(|d| !d.as_os_str().is_empty()) {
        let mut dirs = vec![dir.to_path_buf()];
        if let Some(inherited) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&inherited).filter(|d| d != dir));
        }
        if let Ok(joined) = std::env::join_paths(dirs) {
            command.env("PATH", joined);
        }
    }
    #[cfg(unix)]
    {
        // Grupo de procesos propio: si hay que pararlo, se para entero.
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        // Sin la ventana de consola que abriría un programa de texto.
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }

    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // (Un programa recién escrito puede estar aún abierto en otro proceso
    // que se está lanzando a la vez: se reintenta un momento.)
    let mut tries = 0;
    let mut child = loop {
        match command.spawn() {
            Ok(child) => break child,
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 40 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(BwError::NotInstalled(program.display().to_string()));
            }
            Err(e) => return Err(BwError::Failed(clip(&e.to_string(), MAX_DETAIL))),
        }
    };
    let overflow = Arc::new(AtomicBool::new(false));
    let stdout = child
        .stdout
        .take()
        .map(|pipe| read_pipe(pipe, max_output, Some(overflow.clone())));
    // (Un error larguísimo no es motivo para parar: se lee entero y se queda
    // su final.)
    let stderr = child
        .stderr
        .take()
        .map(|pipe| read_pipe(pipe, MAX_STDERR, None));
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(_) => break None,
        }
        if overflow.load(Ordering::SeqCst) || Instant::now() >= deadline {
            stop(&mut child);
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    // Lo que hayan leído, sin esperar sin fin a un nieto que se haya quedado
    // con la tubería abierta.
    let collect = |reader: Option<std::sync::mpsc::Receiver<Zeroizing<Vec<u8>>>>| {
        reader
            .and_then(|rx| rx.recv_timeout(Duration::from_secs(5)).ok())
            .unwrap_or_default()
    };
    let stdout = collect(stdout);
    let stderr = collect(stderr);
    if overflow.load(Ordering::SeqCst) {
        return Err(BwError::TooBig);
    }
    let Some(status) = status else {
        return Err(BwError::Timeout);
    };
    // Un secreto nunca debe acabar en un mensaje, aunque `bw` lo repitiera.
    let mut stderr = String::from_utf8_lossy(&stderr).into_owned();
    for secret in [session, master].into_iter().flatten() {
        if secret.len() >= 4 {
            stderr = stderr.replace(secret, "…");
        }
    }
    Ok(Ran {
        ok: status.success(),
        stdout,
        stderr,
    })
}

// ----------------------------------------------------------------------
// Lo que imprime `bw`
// ----------------------------------------------------------------------

/// Un texto que viene de fuera, de una línea, sin caracteres de control y
/// acotado.
fn clip(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// El JSON de una salida: desde el primer `{` (o `[`), por si `bw`
/// antepusiera algún aviso.
fn json_part(data: &[u8], open: u8) -> &[u8] {
    let start = data.iter().position(|b| *b == open).unwrap_or(data.len());
    let data = &data[start..];
    let end = data
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(0, |i| i + 1);
    &data[..end]
}

/// Estado del baúl de Bitwarden según `bw status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultState {
    /// Sin sesión iniciada (`bw login`).
    Unauthenticated,
    Locked,
    Unlocked,
}

/// Lo que dice `bw status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub state: VaultState,
    /// Servidor configurado (vacío: el de Bitwarden).
    pub server: String,
    /// Correo de la cuenta con la sesión iniciada.
    pub email: String,
}

/// Un texto de un JSON ajeno: si no es texto, como si no estuviera.
fn text<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(text) => Some(text),
        _ => None,
    })
}

/// Un secreto de un JSON ajeno: pasa a memoria que se pone a cero.
fn secret<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Zeroizing<String>>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(text) => Some(Zeroizing::new(text)),
        _ => None,
    })
}

/// Un número entero de un JSON ajeno.
fn number<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_i64())
}

/// `true` si el campo tiene algún valor (no `null`).
fn present<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(!serde_json::Value::deserialize(d)?.is_null())
}

/// Las direcciones (`uri`) de una lista de `login.uris`.
fn uris<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let serde_json::Value::Array(list) = serde_json::Value::deserialize(d)? else {
        return Ok(vec![]);
    };
    Ok(list
        .iter()
        .filter_map(|entry| entry.get("uri")?.as_str())
        .map(|uri| clip(uri, MAX_TEXT))
        .filter(|uri| !uri.is_empty())
        .take(MAX_URIS)
        .collect())
}

#[derive(Deserialize)]
struct RawStatus {
    #[serde(default, deserialize_with = "text")]
    status: Option<String>,
    #[serde(default, rename = "serverUrl", deserialize_with = "text")]
    server: Option<String>,
    #[serde(default, rename = "userEmail", deserialize_with = "text")]
    email: Option<String>,
}

/// Lee lo que imprime `bw status`.
pub fn parse_status(data: &[u8]) -> Result<Status, BwError> {
    let raw: RawStatus =
        serde_json::from_slice(json_part(data, b'{')).map_err(|_| BwError::Malformed)?;
    let state = match raw.status.as_deref() {
        Some("unauthenticated") => VaultState::Unauthenticated,
        Some("locked") => VaultState::Locked,
        Some("unlocked") => VaultState::Unlocked,
        _ => return Err(BwError::Malformed),
    };
    Ok(Status {
        state,
        server: clip(raw.server.as_deref().unwrap_or_default(), MAX_TEXT),
        email: clip(raw.email.as_deref().unwrap_or_default(), MAX_TEXT),
    })
}

/// Tipo de las entradas de inicio de sesión en Bitwarden.
const LOGIN_TYPE: i64 = 1;

/// Una entrada tal como la imprime `bw`, con lo único que interesa.
#[derive(Deserialize)]
struct RawItem {
    #[serde(default, deserialize_with = "text")]
    id: Option<String>,
    #[serde(default, rename = "type", deserialize_with = "number")]
    kind: Option<i64>,
    #[serde(default, deserialize_with = "text")]
    name: Option<String>,
    #[serde(default, rename = "organizationId", deserialize_with = "text")]
    organization: Option<String>,
    #[serde(default, rename = "deletedDate", deserialize_with = "present")]
    deleted: bool,
    #[serde(default, deserialize_with = "number")]
    reprompt: Option<i64>,
    #[serde(default)]
    login: Option<RawLogin>,
}

#[derive(Deserialize)]
struct RawLogin {
    #[serde(default, deserialize_with = "text")]
    username: Option<String>,
    #[serde(default, deserialize_with = "secret")]
    password: Option<Zeroizing<String>>,
    #[serde(default, deserialize_with = "secret")]
    totp: Option<Zeroizing<String>>,
    #[serde(default, deserialize_with = "uris")]
    uris: Vec<String>,
}

impl RawLogin {
    fn username(&self) -> String {
        clip(self.username.as_deref().unwrap_or_default(), MAX_TEXT)
    }
}

/// Una entrada de una búsqueda: lo que se enseña para elegirla (nunca su
/// contraseña).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: Uuid,
    pub name: String,
    pub username: String,
    pub uris: Vec<String>,
    /// Trae clave TOTP.
    pub totp: bool,
    /// Trae contraseña.
    pub password: bool,
    /// Es de una organización (compartida), no de la cuenta.
    pub organization: bool,
}

/// Lo que devuelve una búsqueda.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    /// Las entradas de inicio de sesión, por nombre.
    pub items: Vec<Item>,
    /// Había más de [`MAX_ITEMS`]: no están todas.
    pub truncated: bool,
}

/// Lee lo que imprime `bw list items`: solo las entradas de inicio de
/// sesión que no están en la papelera.
pub fn parse_list(data: &[u8]) -> Result<Listing, BwError> {
    let raw: Vec<RawItem> =
        serde_json::from_slice(json_part(data, b'[')).map_err(|_| BwError::Malformed)?;
    let mut listing = Listing::default();
    for item in raw {
        if item.kind != Some(LOGIN_TYPE) || item.deleted {
            continue;
        }
        let Some(id) = item.id.as_deref().and_then(|id| Uuid::parse_str(id).ok()) else {
            continue;
        };
        if listing.items.len() >= MAX_ITEMS {
            listing.truncated = true;
            break;
        }
        let login = item.login.as_ref();
        listing.items.push(Item {
            id,
            name: clip(item.name.as_deref().unwrap_or_default(), MAX_TEXT),
            username: login.map(RawLogin::username).unwrap_or_default(),
            uris: login.map(|l| l.uris.clone()).unwrap_or_default(),
            totp: login.is_some_and(|l| l.totp.as_ref().is_some_and(|t| !t.trim().is_empty())),
            password: login.is_some_and(|l| l.password.as_ref().is_some_and(|p| !p.is_empty())),
            organization: item.organization.is_some(),
        });
    }
    listing
        .items
        .sort_by_cached_key(|item| (item.name.to_lowercase(), item.username.to_lowercase()));
    Ok(listing)
}

/// Lo que se saca de una entrada para conectar.
pub struct Found {
    pub name: String,
    pub username: String,
    pub password: Zeroizing<String>,
    pub totp: Option<Totp>,
    /// La entrada trae una clave TOTP, pero no se entiende (o es de Steam,
    /// que no da cifras).
    pub unusable_totp: bool,
    /// La entrada pide la contraseña maestra cada vez que se usa
    /// («Volver a pedir la contraseña maestra»).
    pub reprompt: bool,
}

/// El generador TOTP de una clave de Bitwarden (base32 o URI `otpauth://`).
/// `Err` si la trae pero no sirve.
fn totp_of(key: &str) -> Result<Option<Totp>, ()> {
    let key = key.trim();
    if key.is_empty() {
        return Ok(None);
    }
    // «steam://…» da letras, no cifras: no sirve para contestar aquí.
    if key.len() > MAX_SECRET || key.to_ascii_lowercase().starts_with("steam://") {
        return Err(());
    }
    Totp::parse(key).map(Some).map_err(|_| ())
}

/// Lee lo que imprime `bw get item <id>`: debe ser esa entrada, de inicio
/// de sesión y fuera de la papelera.
pub fn parse_item(data: &[u8], expected: Uuid) -> Result<Found, BwError> {
    let raw: RawItem =
        serde_json::from_slice(json_part(data, b'{')).map_err(|_| BwError::Malformed)?;
    let id = raw.id.as_deref().and_then(|id| Uuid::parse_str(id).ok());
    if id != Some(expected) {
        return Err(BwError::Malformed);
    }
    if raw.deleted {
        return Err(BwError::InTrash);
    }
    if raw.kind != Some(LOGIN_TYPE) {
        return Err(BwError::NotLogin);
    }
    let login = raw.login.as_ref();
    // Una contraseña desmedida no es una contraseña.
    let password = login
        .and_then(|l| l.password.clone())
        .filter(|p| p.len() <= MAX_SECRET)
        .unwrap_or_default();
    let totp = login
        .and_then(|l| l.totp.as_deref())
        .map(|key| totp_of(key));
    Ok(Found {
        name: clip(raw.name.as_deref().unwrap_or_default(), MAX_TEXT),
        username: login.map(RawLogin::username).unwrap_or_default(),
        password,
        unusable_totp: matches!(totp, Some(Err(()))),
        totp: totp.and_then(Result::ok).flatten(),
        reprompt: raw.reprompt.is_some_and(|r| r != 0),
    })
}

/// Comprueba la llave de sesión que imprime `bw unlock --raw`: una sola
/// palabra en base64, de un largo razonable.
fn parse_session_key(data: &[u8]) -> Result<Zeroizing<String>, BwError> {
    let text = std::str::from_utf8(data)
        .map_err(|_| BwError::Malformed)?
        .trim();
    let valid = (16..=1024).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=-_".contains(&b));
    if !valid {
        return Err(BwError::Malformed);
    }
    Ok(Zeroizing::new(text.to_string()))
}

/// Los argumentos de `bw unlock`: la contraseña maestra NO va en ellos,
/// sino en la variable [`MASTER_ENV`].
pub fn unlock_args() -> [&'static str; 4] {
    ["unlock", "--raw", "--passwordenv", MASTER_ENV]
}

/// Los argumentos de una búsqueda (sin texto: todas las entradas). El texto
/// va pegado a la opción (`--search=…`): así, aunque empiece por un guion,
/// `bw` no lo toma por otra opción.
pub fn list_args(term: &str) -> Vec<String> {
    let mut args = vec!["list".to_string(), "items".to_string()];
    let term = clip(term, 200);
    if !term.is_empty() {
        args.push(format!("--search={term}"));
    }
    args
}

// ----------------------------------------------------------------------
// La sesión de Bitwarden de GodRemote
// ----------------------------------------------------------------------

/// La llave de sesión de `bw` que ha conseguido GodRemote y lo necesario
/// para no preguntar la contraseña maestra diez veces si diez conexiones la
/// necesitan a la vez.
#[derive(Default)]
pub struct Store {
    /// Programa propio (para las pruebas); sin él, el de los ajustes.
    program: Option<PathBuf>,
    limits: Limits,
    /// Llave de la sesión desbloqueada por GodRemote.
    key: Mutex<Option<Zeroizing<String>>>,
    /// Cambia cada vez que se olvida la llave: un desbloqueo que estaba en
    /// marcha no la recupera.
    generation: AtomicU64,
    /// Correo de la cuenta (de `bw status`), para las preguntas.
    email: Mutex<String>,
    /// Turno de las conexiones: quien lo tiene es el único que pregunta.
    turn: tokio::sync::Mutex<()>,
    /// Veces que se ha cancelado la pregunta de la contraseña maestra.
    cancelled: AtomicU64,
}

/// El de la aplicación.
pub fn store() -> &'static Arc<Store> {
    static STORE: LazyLock<Arc<Store>> = LazyLock::new(Default::default);
    &STORE
}

impl Store {
    /// Uno que llama a `program` con estos límites (para las pruebas).
    pub fn with_program(program: PathBuf, limits: Limits) -> Self {
        Self {
            program: Some(program),
            limits,
            ..Default::default()
        }
    }

    fn key(&self) -> MutexGuard<'_, Option<Zeroizing<String>>> {
        // Un pánico en otro hilo no deja inservible la sesión.
        self.key.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn program(&self) -> Result<PathBuf, BwError> {
        match &self.program {
            Some(program) => Ok(program.clone()),
            None => program(),
        }
    }

    /// `true` si GodRemote tiene desbloqueado Bitwarden.
    pub fn is_unlocked(&self) -> bool {
        self.key().is_some()
    }

    /// Correo de la cuenta, si se sabe.
    pub fn email(&self) -> String {
        self.email.lock().map(|e| e.clone()).unwrap_or_default()
    }

    /// Llama a `bw` con la llave de sesión, si la hay.
    fn call(&self, args: &[&str], slow: bool, max: usize) -> Result<Ran, BwError> {
        let program = self.program()?;
        let key = self.key().clone();
        let timeout = if slow {
            self.limits.slow
        } else {
            self.limits.quick
        };
        let ran = run(
            &program,
            args,
            key.as_deref().map(|k| k.as_str()),
            None,
            timeout,
            max,
        )?;
        // La llave ha dejado de valer (alguien ha bloqueado o desbloqueado
        // `bw` por su cuenta): se olvida.
        if !ran.ok && classify(&ran.stderr, false) == BwError::Locked {
            self.drop_key_if(key.as_ref());
        }
        Ok(ran)
    }

    /// Olvida la llave si sigue siendo `stale`.
    fn drop_key_if(&self, stale: Option<&Zeroizing<String>>) {
        let mut key = self.key();
        if key.as_ref() == stale && key.is_some() {
            *key = None;
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// La versión de `bw`.
    pub fn version(&self) -> Result<String, BwError> {
        let program = self.program()?;
        let ran = run(
            &program,
            &["--version"],
            None,
            None,
            self.limits.quick,
            64 * 1024,
        )?;
        if !ran.ok {
            return Err(classify(&ran.stderr, false));
        }
        let version = clip(&String::from_utf8_lossy(&ran.stdout), 64);
        if version.is_empty() {
            return Err(BwError::Malformed);
        }
        Ok(version)
    }

    /// Lo que dice `bw status` (con la llave de GodRemote, si la hay).
    pub fn status(&self) -> Result<Status, BwError> {
        let key = self.key().clone();
        let ran = self.call(&["status"], false, 64 * 1024)?;
        if !ran.ok {
            return Err(classify(&ran.stderr, false));
        }
        let status = parse_status(&ran.stdout)?;
        if status.state != VaultState::Unlocked {
            // Con la llave de GodRemote debería salir desbloqueado: ya no vale.
            self.drop_key_if(key.as_ref());
        }
        if let Ok(mut email) = self.email.lock() {
            email.clone_from(&status.email);
        }
        Ok(status)
    }

    /// Desbloquea Bitwarden con su contraseña maestra y se queda con la
    /// llave de sesión.
    pub fn unlock(&self, master: &str) -> Result<(), BwError> {
        if master.is_empty() {
            return Err(BwError::WrongPassword);
        }
        let program = self.program()?;
        let generation = self.generation.load(Ordering::SeqCst);
        let ran = run(
            &program,
            &unlock_args(),
            None,
            Some(master),
            self.limits.slow,
            64 * 1024,
        )?;
        if !ran.ok {
            return Err(classify(&ran.stderr, true));
        }
        let new_key = parse_session_key(&ran.stdout)?;
        let mut key = self.key();
        // Mientras tanto se ha pedido bloquear: esta llave no se queda.
        if self.generation.load(Ordering::SeqCst) != generation {
            drop(key);
            self.lock_now();
            return Err(BwError::Locked);
        }
        *key = Some(new_key);
        Ok(())
    }

    /// Trae del servidor lo último (`bw sync`).
    pub fn sync(&self) -> Result<(), BwError> {
        self.require_key()?;
        let ran = self.call(&["sync"], true, 64 * 1024)?;
        if !ran.ok {
            return Err(classify(&ran.stderr, false));
        }
        Ok(())
    }

    /// Sin llave no se llama: `bw` diría que está bloqueado, o que no hay
    /// sesión (se mira cuál).
    fn require_key(&self) -> Result<(), BwError> {
        if self.is_unlocked() {
            return Ok(());
        }
        match self.status()?.state {
            VaultState::Unauthenticated => Err(BwError::NotLoggedIn),
            VaultState::Locked => Err(BwError::Locked),
            // (Sin llave pero desbloqueado: `bw` se desbloquea solo.)
            VaultState::Unlocked => Ok(()),
        }
    }

    /// Busca entradas de inicio de sesión (`bw list items --search …`).
    pub fn search(&self, term: &str) -> Result<Listing, BwError> {
        self.require_key()?;
        let args = list_args(term);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let ran = self.call(&args, true, self.limits.list_output)?;
        if !ran.ok {
            return Err(classify(&ran.stderr, false));
        }
        parse_list(&ran.stdout)
    }

    /// Lee una entrada entera (`bw get item <id>`).
    pub fn item(&self, id: Uuid) -> Result<Found, BwError> {
        self.require_key()?;
        let id_text = id.to_string();
        let ran = self.call(&["get", "item", &id_text], false, self.limits.output)?;
        if !ran.ok {
            return Err(classify(&ran.stderr, false));
        }
        parse_item(&ran.stdout, id)
    }

    /// Olvida la llave. Devuelve si había una (si GodRemote había
    /// desbloqueado Bitwarden).
    pub fn forget(&self) -> bool {
        // (Con la llave cogida, para que un desbloqueo que termina ahora vea
        // el cambio de generación antes de guardar la suya.)
        let mut key = self.key();
        let had = key.take().is_some();
        self.generation.fetch_add(1, Ordering::SeqCst);
        had
    }

    /// Ejecuta `bw lock`, que destruye las llaves de sesión.
    fn lock_now(&self) {
        if let Ok(program) = self.program() {
            let _ = run(
                &program,
                &["lock"],
                None,
                None,
                self.limits.quick.min(Duration::from_secs(10)),
                64 * 1024,
            );
        }
    }

    /// Olvida la llave y, si GodRemote había desbloqueado Bitwarden, lo
    /// bloquea (`bw lock`). Bloquea hasta que `bw` termina. Devuelve si lo
    /// había desbloqueado.
    pub fn lock(&self) -> bool {
        let had = self.forget();
        if had {
            self.lock_now();
        }
        had
    }

    /// [`Store::lock`] en otro hilo, para no parar la interfaz.
    pub fn lock_in_background(self: &Arc<Self>) -> bool {
        let had = self.forget();
        if had {
            let store = self.clone();
            std::thread::spawn(move || store.lock_now());
        }
        had
    }

    /// Lo de este almacén, sin bloquear el hilo de las conexiones.
    async fn blocking<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&Store) -> Result<T, BwError> + Send + 'static,
    ) -> Result<T, BwError> {
        let store = self.clone();
        tokio::task::spawn_blocking(move || work(&store))
            .await
            .unwrap_or(Err(BwError::Malformed))
    }

    /// Pregunta la contraseña maestra (hasta tres veces si no es) y
    /// desbloquea; después, sincroniza. `why`: por qué se pregunta, si no
    /// es lo normal.
    async fn unlock_asking(
        self: &Arc<Self>,
        prompter: &Prompter,
        status: &(dyn Fn(String) + Send + Sync),
        cancelled_before: u64,
        why: Option<String>,
    ) -> Result<(), BwError> {
        let mut wrong = 0;
        loop {
            // Quien esperaba turno mientras otro cancelaba esta misma
            // pregunta no la vuelve a hacer.
            if self.cancelled.load(Ordering::SeqCst) != cancelled_before {
                return Err(BwError::Cancelled);
            }
            let email = self.email();
            let question = match (wrong > 0, email.is_empty()) {
                (false, true) => tr("Contraseña maestra de Bitwarden").to_string(),
                (false, false) => {
                    trf!("Contraseña maestra de Bitwarden ({cuenta})", cuenta = email)
                }
                (true, true) => tr("Esa no es. Contraseña maestra de Bitwarden").to_string(),
                (true, false) => trf!(
                    "Esa no es. Contraseña maestra de Bitwarden ({cuenta})",
                    cuenta = email
                ),
            };
            let message = match &why {
                Some(why) => format!("{why}\n\n{question}"),
                None => question,
            };
            // Nunca se ofrece guardarla.
            let Some(answer) = prompter.secret("Bitwarden", &message, false, false).await else {
                self.cancelled.fetch_add(1, Ordering::SeqCst);
                return Err(BwError::Cancelled);
            };
            let master = Zeroizing::new(answer.value);
            status(tr("Desbloqueando Bitwarden…").into());
            match self.blocking(move |store| store.unlock(&master)).await {
                Ok(()) => break,
                Err(BwError::WrongPassword) if wrong < 2 => wrong += 1,
                Err(other) => return Err(other),
            }
        }
        status(tr("Sincronizando Bitwarden…").into());
        if let Err(e) = self.blocking(|store| store.sync()).await {
            status(trf!(
                "No se ha podido sincronizar Bitwarden ({reason}): se usa lo que ya tenía bw",
                reason = e
            ));
        }
        Ok(())
    }

    /// Lee de Bitwarden la entrada de una referencia, desbloqueándolo si
    /// hace falta (y preguntando su contraseña maestra). Una sola lectura de
    /// la entrada. El error es el motivo, listo para enseñar.
    pub async fn lookup(
        self: &Arc<Self>,
        reference: &BitwardenRef,
        prompter: &Prompter,
        status: &(dyn Fn(String) + Send + Sync),
    ) -> Result<Found, String> {
        reference.validate()?;
        let id = reference.item;
        let cancelled_before = self.cancelled.load(Ordering::SeqCst);
        let _turn = self.turn.lock().await;
        status(tr("Leyendo la entrada de Bitwarden…").into());
        let mut unlocked_now = false;
        let mut read = self.blocking(move |store| store.item(id)).await;
        if read.as_ref().err() == Some(&BwError::Locked) {
            self.unlock_asking(prompter, status, cancelled_before, None)
                .await
                .map_err(|e| e.to_string())?;
            unlocked_now = true;
            status(tr("Leyendo la entrada de Bitwarden…").into());
            read = self.blocking(move |store| store.item(id)).await;
        }
        let found = read.map_err(|e| e.to_string())?;
        // La entrada pide la contraseña maestra cada vez: se vuelve a
        // desbloquear con ella, que es la manera de comprobarla.
        if found.reprompt && !unlocked_now {
            let why = trf!(
                "La entrada «{name}» de Bitwarden pide la contraseña maestra cada vez que se usa.",
                name = if found.name.is_empty() {
                    reference.label()
                } else {
                    found.name.clone()
                }
            );
            self.unlock_asking(prompter, status, cancelled_before, Some(why))
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(found)
    }

    /// Completa lo necesario para conectar con lo que diga la entrada de
    /// Bitwarden del equipo. `None` si el equipo no usa Bitwarden.
    ///
    /// Con la entrada: su contraseña pasa a `creds` (como passphrase si el
    /// equipo se autentica con clave privada), su usuario se usa si el
    /// equipo no tiene y su TOTP sirve para el segundo factor si el equipo
    /// no tiene el suyo. Sin ella (no está `bw`, no hay sesión, la entrada ya
    /// no existe…) se dice por qué y `creds` queda como estaba: la conexión
    /// preguntará como siempre.
    pub async fn fill(
        self: &Arc<Self>,
        session: &Session,
        creds: &mut Credentials,
        prompter: &Prompter,
        status: &(dyn Fn(String) + Send + Sync),
    ) -> Option<Filled> {
        let reference = session.bitwarden.as_ref()?;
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
                    if found.unusable_totp {
                        status(
                            tr(
                                "La clave TOTP de la entrada de Bitwarden no se entiende: se \
                                 pedirá el código",
                            )
                            .into(),
                        );
                    }
                    creds.totp = found.totp;
                }
                let entry = if found.name.is_empty() {
                    reference.label()
                } else {
                    found.name
                };
                status(trf!("Credenciales leídas de Bitwarden («{entry}»)", entry));
            }
            Err(reason) => {
                let notice = trf!("No se ha podido usar Bitwarden: {reason}.", reason);
                status(notice.clone());
                // El motivo, también en la pregunta que venga ahora.
                filled.prompter = prompter.with_preface(notice.clone());
                filled.problem = Some(notice);
            }
        }
        // Un equipo SSH sin usuario (lo ponía Bitwarden) no puede ni empezar.
        if filled.session.protocol.is_ssh() && filled.session.username.trim().is_empty() {
            let message = trf!(
                "Usuario para {host} (no lo indican ni el equipo ni Bitwarden)",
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

/// [`Store::fill`] con la sesión de Bitwarden de la aplicación.
pub async fn fill(
    session: &Session,
    creds: &mut Credentials,
    prompter: &Prompter,
    status: &(dyn Fn(String) + Send + Sync),
) -> Option<Filled> {
    store().fill(session, creds, prompter, status).await
}

#[cfg(test)]
mod tests;
