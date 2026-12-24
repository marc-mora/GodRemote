//! Navegador tunelizado: abre el navegador que ya esté instalado en este
//! equipo con TODO su tráfico saliendo por la conexión SSH de un equipo del
//! árbol. Así `localhost:8006` en ese navegador es el `localhost` del
//! servidor (su Proxmox, su Cockpit, lo que tenga) sin configurar nada.
//!
//! Cómo: se levanta un proxy SOCKS5 en 127.0.0.1, en un puerto libre, sobre
//! la conexión SSH (el que ya trae [`crate::tunnels`] con
//! [`TunnelKind::Dynamic`]) y se lanza el navegador con
//! `--proxy-server=socks5://…` (el esquema `socks5` hace que los nombres los
//! resuelva el servidor), `--proxy-bypass-list=<-loopback>` (sin esto
//! Chromium nunca manda `localhost` ni `127.0.0.1` al proxy: serían los de
//! esta máquina) y `--user-data-dir` propio de ese equipo.
//!
//! El perfil propio no es un adorno: sin él, un navegador ya abierto
//! recibiría solo la dirección y descartaría todas las banderas, proxy
//! incluido, y el tráfico saldría fuera del túnel.
//!
//! Eso mismo sirve para abrir en él otra dirección (un enlace pulsado en un
//! terminal): se lanza otra vez con su perfil, le deja el recado al que está
//! abierto y termina.
//!
//! GodRemote no empaqueta ningún navegador, no toca las peticiones y no
//! mira qué puertos tiene abiertos el servidor.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use russh::Disconnect;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use uuid::Uuid;

use crate::i18n::tr;
use crate::model::{Tunnel, TunnelKind};
use crate::ssh::{Endpoint, Prompter, SshHandle};
use crate::trf;
use crate::tunnels::{self, TunnelStatus};

/// Dónde descargar un navegador si no hay ninguno instalado.
pub const DOWNLOAD_URL: &str = "https://www.chromium.org/getting-involved/download-chromium/";

/// Largo máximo de la página de inicio de un equipo.
pub const MAX_URL: usize = 500;

// ---------------------------------------------------------------------------
// Ajustes (son de esta máquina: no se sincronizan)
// ---------------------------------------------------------------------------

/// Ajustes del navegador tunelizado. Hablan de programas de esta máquina:
/// no se sincronizan (véase `sync::LOCAL_SETTINGS`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserSettings {
    /// Ruta del navegador (o su nombre, si está en el PATH); vacía: el
    /// primero que se encuentre.
    #[serde(rename = "programa")]
    pub program: String,
    /// Ventana limpia, sin barra de direcciones (`--app`). Solo tiene
    /// efecto en los equipos que tengan página de inicio puesta.
    #[serde(rename = "sin_barra_de_direcciones")]
    pub no_address_bar: bool,
}

// ---------------------------------------------------------------------------
// Encontrar el navegador
// ---------------------------------------------------------------------------

/// Nombres del ejecutable que se buscan en el PATH (Linux).
#[cfg(all(unix, not(target_os = "macos")))]
pub const PROGRAMS: &[&str] = &[
    "chromium",
    "chromium-browser",
    "google-chrome",
    "google-chrome-stable",
    "brave-browser",
    "microsoft-edge",
];

/// Nombres del ejecutable que se buscan en el PATH (Windows).
#[cfg(windows)]
pub const PROGRAMS: &[&str] = &["chrome.exe", "msedge.exe", "brave.exe", "chromium.exe"];

/// Nombres del ejecutable que se buscan en el PATH (macOS).
#[cfg(target_os = "macos")]
pub const PROGRAMS: &[&str] = &[
    "chromium",
    "google-chrome",
    "brave-browser",
    "microsoft-edge",
];

/// Carpetas del PATH, para buscar un programa en ellas.
fn path_dirs() -> Vec<PathBuf> {
    std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default()
}

/// Rutas en las que se busca un navegador, en orden de preferencia: primero
/// las del PATH y después los sitios habituales de cada sistema.
pub fn candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = vec![];
    for dir in path_dirs() {
        for name in PROGRAMS {
            out.push(dir.join(name));
        }
    }
    out.extend(system_candidates());
    out
}

/// Sitios habituales de cada sistema (sin el PATH).
#[cfg(all(unix, not(target_os = "macos")))]
fn system_candidates() -> Vec<PathBuf> {
    let fixed = [
        "/usr/bin",
        "/usr/local/bin",
        "/snap/bin",
        "/var/lib/flatpak/exports/bin",
        "/opt/google/chrome",
        "/opt/microsoft/msedge",
        "/opt/brave.com/brave",
        "/opt/chromium.org/chromium",
    ];
    let mut out: Vec<PathBuf> = vec![];
    for dir in fixed {
        for name in PROGRAMS {
            out.push(Path::new(dir).join(name));
        }
    }
    // Los paquetes de Google, Microsoft y Brave llaman «chrome», «msedge» y
    // «brave» al ejecutable que está dentro de su carpeta.
    out.push(PathBuf::from("/opt/google/chrome/chrome"));
    out.push(PathBuf::from("/opt/microsoft/msedge/msedge"));
    out.push(PathBuf::from("/opt/brave.com/brave/brave"));
    out
}

/// Sitios habituales de cada sistema (sin el PATH).
#[cfg(windows)]
fn system_candidates() -> Vec<PathBuf> {
    /// Ruta del ejecutable dentro de cada carpeta de programas.
    const INSIDE: &[&str] = &[
        r"Google\Chrome\Application\chrome.exe",
        r"Microsoft\Edge\Application\msedge.exe",
        r"BraveSoftware\Brave-Browser\Application\brave.exe",
        r"Chromium\Application\chrome.exe",
    ];
    let mut out: Vec<PathBuf> = vec![];
    for variable in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        let Some(base) = std::env::var_os(variable).filter(|v| !v.is_empty()) else {
            continue;
        };
        for inside in INSIDE {
            out.push(Path::new(&base).join(inside));
        }
    }
    // Y lo que diga el registro de Windows, si lo dice.
    out.extend(PROGRAMS.iter().filter_map(|name| app_path(name)));
    out
}

/// Sitios habituales de cada sistema (sin el PATH).
#[cfg(target_os = "macos")]
fn system_candidates() -> Vec<PathBuf> {
    /// Cada navegador: su paquete `.app` y el ejecutable de dentro.
    const APPS: &[(&str, &str)] = &[
        ("Chromium.app", "Chromium"),
        ("Google Chrome.app", "Google Chrome"),
        ("Brave Browser.app", "Brave Browser"),
        ("Microsoft Edge.app", "Microsoft Edge"),
    ];
    let mut out: Vec<PathBuf> = vec![];
    let homed = crate::paths::home_dir().join("Applications");
    for folder in [Path::new("/Applications"), homed.as_path()] {
        for (app, binary) in APPS {
            out.push(folder.join(app).join("Contents").join("MacOS").join(binary));
        }
    }
    out
}

/// Ruta que el registro de Windows da para un programa («App Paths»).
#[cfg(windows)]
fn app_path(program: &str) -> Option<PathBuf> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
    };

    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let key = wide(&format!(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{program}"
    ));
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        let root: HKEY = root;
        // Primero se pregunta cuánto ocupa y luego se lee: el valor es una
        // ruta, de largo desconocido.
        let mut size: u32 = 0;
        // SAFETY: la cadena de la clave acaba en nulo y vive durante la
        // llamada; sin búfer, la función solo escribe el tamaño en `size`.
        let status = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut size,
            )
        };
        if status != ERROR_SUCCESS || size == 0 || size as usize > 64 * 1024 {
            continue;
        }
        let mut data = vec![0u16; size as usize / 2 + 1];
        let mut got = (data.len() * 2) as u32;
        // SAFETY: `data` tiene sitio para `got` bytes, que es lo que se le
        // dice a la función.
        let status = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                data.as_mut_ptr().cast(),
                &raw mut got,
            )
        };
        if status != ERROR_SUCCESS {
            continue;
        }
        let text = String::from_utf16_lossy(&data);
        let text = text.trim_end_matches('\0').trim_matches('"').trim();
        if !text.is_empty() {
            return Some(PathBuf::from(text));
        }
    }
    None
}

/// La primera ruta de `candidates` que exista según `exists`.
pub fn pick(candidates: &[PathBuf], exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    candidates.iter().find(|path| exists(path)).cloned()
}

/// El navegador que se encuentre en este equipo, si hay alguno.
pub fn detect() -> Option<PathBuf> {
    pick(&candidates(), |path| path.is_file())
}

/// Mensaje de que no hay navegador, con qué instalar.
pub fn not_found() -> String {
    tr(
        "No se encontró ningún navegador basado en Chromium. Instala Chromium, Google Chrome, \
        Microsoft Edge o Brave, o indica su ruta en ⚙ Ajustes ➡ Conexiones ➡ Navegador \
        tunelizado.",
    )
    .to_string()
}

/// El navegador que se usará: el de los ajustes o el primero que se
/// encuentre. `GODREMOTE_NAVEGADOR` fuerza uno concreto (ruta completa).
pub fn resolve(settings: &BrowserSettings) -> Result<PathBuf, String> {
    if let Some(forced) = std::env::var_os("GODREMOTE_NAVEGADOR").filter(|v| !v.is_empty()) {
        let path = PathBuf::from(forced);
        return if path.is_file() {
            Ok(path)
        } else {
            Err(trf!("No existe el navegador {ruta}", ruta = path.display()))
        };
    }
    let chosen = settings.program.trim();
    if chosen.is_empty() {
        return detect().ok_or_else(not_found);
    }
    let path = crate::paths::expand_tilde(chosen);
    if path.is_file() {
        return Ok(path);
    }
    // Un nombre suelto se busca en el PATH.
    if path.components().count() == 1 {
        let dirs = path_dirs();
        if let Some(found) = pick(
            &dirs.iter().map(|dir| dir.join(chosen)).collect::<Vec<_>>(),
            |p| p.is_file(),
        ) {
            return Ok(found);
        }
    }
    Err(trf!("No existe el navegador {ruta}", ruta = path.display()))
}

/// Versión del navegador (lo que contesta a `--version`), para la
/// comprobación de los ajustes.
pub fn version(program: &Path) -> Option<String> {
    let output = Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next().unwrap_or_default().trim().to_string();
    (!line.is_empty()).then_some(line)
}

// ---------------------------------------------------------------------------
// El perfil de cada equipo
// ---------------------------------------------------------------------------

/// Carpeta con los perfiles del navegador, uno por equipo.
pub fn profiles_dir() -> PathBuf {
    crate::paths::data_dir().join("navegador")
}

/// Carpeta del perfil de un equipo.
pub fn profile_dir(session: Uuid) -> PathBuf {
    profiles_dir().join(session.to_string())
}

/// Crea la carpeta del perfil de un equipo, solo para el usuario.
pub fn create_profile(session: Uuid) -> std::io::Result<PathBuf> {
    let dir = profile_dir(session);
    create_private(&dir)?;
    Ok(dir)
}

fn create_private(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// `true` si ese equipo ya tiene perfil guardado.
pub fn has_profile(session: Uuid) -> bool {
    profile_dir(session).is_dir()
}

/// Borra el perfil de un equipo (sus cookies y sus sesiones).
pub fn remove_profile(session: Uuid) -> std::io::Result<()> {
    let dir = profile_dir(session);
    if dir.is_dir() {
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

// El de una conexión temporal se borra solo, así que tiene que saberse cuál
// es: su carpeta no se llama como las de los equipos guardados, y al lado
// lleva un fichero bloqueado por el GodRemote que lo usa.

/// Así empieza el nombre de la carpeta del perfil de una conexión temporal.
const TEMPORARY: &str = "temporal-";

/// Los perfiles de conexiones temporales que usa este GodRemote, con su
/// fichero bloqueado. (`None`: aquí no se puede bloquear.) Si acaba de mala
/// manera, lo suelta el sistema, y el siguiente los borra ([`sweep`]).
static HELD: Mutex<BTreeMap<Uuid, Option<File>>> = Mutex::new(BTreeMap::new());

fn temporary_dir(session: Uuid) -> PathBuf {
    profiles_dir().join(format!("{TEMPORARY}{session}"))
}

fn lock_file(profile: &Path) -> PathBuf {
    profile.with_extension("lock")
}

/// Bloquea el fichero que hay al lado de un perfil temporal. `None` si ya lo
/// tiene bloqueado alguien, o si no se puede.
fn claim(profile: &Path) -> Option<File> {
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_file(profile))
        .ok()?;
    lock.try_lock().ok()?;
    Some(lock)
}

/// Crea el perfil de una conexión temporal, solo para el usuario.
pub fn create_temporary_profile(session: Uuid) -> std::io::Result<PathBuf> {
    let dir = temporary_dir(session);
    create_private(&profiles_dir())?;
    // Primero el fichero: que no haya un momento en que otro GodRemote vea
    // la carpeta y no parezca de nadie.
    HELD.lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(session)
        .or_insert_with(|| claim(&dir));
    create_private(&dir)?;
    Ok(dir)
}

/// Las conexiones temporales de este GodRemote que tienen perfil.
pub fn temporary_profiles() -> Vec<Uuid> {
    let held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    held.keys().copied().collect()
}

/// Lo que se insiste, como mucho, en borrar el perfil de una conexión
/// temporal. (Al salir de GodRemote se espera por él.)
const DISCARD_LIMIT: Duration = Duration::from_secs(4);
const DISCARD_PAUSE: Duration = Duration::from_millis(100);

/// Cierra el navegador de una conexión temporal, si seguía abierto, y borra
/// su perfil: el equipo no está en el árbol, así que nadie lo volvería a
/// usar, y dentro queda por dónde se ha navegado.
///
/// Lo hace en un hilo aparte: al matar el navegador, sus procesos tardan un
/// momento en soltar los ficheros (en Windows no se pueden borrar mientras
/// tanto) y alguno aún puede escribir. Se insiste hasta que la carpeta no
/// vuelve a aparecer.
pub fn discard(session: Uuid, running: Option<RunningBrowser>) -> std::thread::JoinHandle<()> {
    let dir = temporary_dir(session);
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    let lock = held.remove(&session).flatten();
    let task = discard_dir(dir.clone(), running);
    std::thread::spawn(move || {
        let _ = task.join();
        release(&dir, lock);
    })
}

/// Suelta y quita el fichero de un perfil ya borrado.
fn release(profile: &Path, lock: Option<File>) {
    if lock.is_some() && !profile.exists() {
        drop(lock);
        let _ = std::fs::remove_file(lock_file(profile));
    }
}

/// Borra los perfiles de conexiones temporales que nadie llegó a borrar:
/// GodRemote se cerró solo, o lo terminó el sistema. No toca los de los
/// equipos guardados, ni los que use otro GodRemote que siga abierto.
pub fn sweep() -> std::thread::JoinHandle<()> {
    let dir = profiles_dir();
    std::thread::spawn(move || sweep_dir(&dir))
}

fn sweep_dir(profiles: &Path) {
    let Ok(entries) = std::fs::read_dir(profiles) else {
        return;
    };
    for entry in entries.flatten() {
        // La carpeta, o su fichero si ya no está ella.
        let name = entry.file_name();
        let id = name
            .to_str()
            .and_then(|name| name.strip_prefix(TEMPORARY))
            .map(|id| id.strip_suffix(".lock").unwrap_or(id))
            .and_then(|id| Uuid::parse_str(id).ok());
        let Some(id) = id else {
            continue;
        };
        let dir = profiles.join(format!("{TEMPORARY}{id}"));
        if let Some(lock) = claim(&dir) {
            let _ = discard_dir(dir.clone(), None).join();
            release(&dir, Some(lock));
        }
    }
}

fn discard_dir(dir: PathBuf, running: Option<RunningBrowser>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let limit = Instant::now() + DISCARD_LIMIT;
        if let Some(running) = running {
            running.close(limit);
        }
        loop {
            let _ = std::fs::remove_dir_all(&dir);
            std::thread::sleep(DISCARD_PAUSE);
            if !dir.exists() || Instant::now() >= limit {
                return;
            }
        }
    })
}

/// Cuántos equipos tienen perfil guardado.
pub fn profile_count() -> usize {
    std::fs::read_dir(profiles_dir())
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.path().is_dir())
                .filter(|e| {
                    e.file_name()
                        .to_str()
                        .is_some_and(|name| Uuid::parse_str(name).is_ok())
                })
                .count()
        })
        .unwrap_or(0)
}

/// Los equipos cuyo navegador está abierto ahora mismo: su perfil está en
/// uso y no se puede borrar. Lo mantiene al día la aplicación
/// (`browser_view::poll_browsers`) para que lo sepan los dos sitios desde
/// los que se borra un perfil (los ajustes y la ficha del equipo).
static OPEN: Mutex<Vec<Uuid>> = Mutex::new(Vec::new());

/// Anota qué equipos tienen el navegador abierto.
pub fn set_open(ids: Vec<Uuid>) {
    *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = ids;
}

/// `true` si el navegador de ese equipo está abierto.
pub fn is_open(session: Uuid) -> bool {
    OPEN.lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&session)
}

/// Mensaje de que un perfil está en uso: su navegador sigue abierto.
pub fn in_use() -> String {
    tr("Su navegador está abierto: ciérralo antes de borrar su perfil").to_string()
}

// ---------------------------------------------------------------------------
// La lista de los perfiles guardados
// ---------------------------------------------------------------------------

/// Un perfil guardado, con lo que ocupa y cuándo se usó por última vez.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// Equipo al que pertenece (su carpeta se llama por este identificador).
    pub session: Uuid,
    /// Lo que ocupa en disco, en bytes.
    pub size: u64,
    /// Lo más reciente que se tocó dentro, en segundos desde 1970.
    pub used: Option<u64>,
    /// El recuento se cortó por ser enorme: `size` es un mínimo.
    pub partial: bool,
}

/// Entradas que se recorren como mucho al medir un perfil (un perfil de
/// Chromium tiene unos miles de ficheros; mucho más que esto es que algo
/// raro pasa y no merece la pena tener la ventana esperando).
const MAX_ENTRIES: usize = 200_000;

/// Carpetas de profundidad que se bajan como mucho (corta también los
/// enlaces que se muerdan la cola, aunque no se siguen).
const MAX_DEPTH: usize = 24;

/// Lo que ocupa una carpeta, lo más reciente que se tocó dentro y si el
/// recuento se cortó. No sigue enlaces simbólicos (ni para medir ni para
/// bajar): solo cuenta lo que hay de verdad dentro.
fn measure(dir: &Path) -> (u64, Option<u64>, bool) {
    let mut size = 0u64;
    let mut used: Option<u64> = None;
    let mut seen = 0usize;
    let mut stack = vec![(dir.to_path_buf(), 0usize)];
    while let Some((path, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_ENTRIES {
                return (size, used, true);
            }
            let Ok(data) = entry.metadata() else {
                continue;
            };
            if let Ok(at) = data.modified()
                && let Ok(since) = at.duration_since(std::time::UNIX_EPOCH)
            {
                let secs = since.as_secs();
                used = Some(used.map_or(secs, |before| before.max(secs)));
            }
            if data.is_dir() {
                if depth + 1 < MAX_DEPTH {
                    stack.push((entry.path(), depth + 1));
                }
            } else if data.is_file() {
                size = size.saturating_add(data.len());
            }
        }
    }
    (size, used, false)
}

/// Los perfiles guardados, con su tamaño y cuándo se usaron, de mayor a
/// menor. Recorre carpetas del disco: llámalo fuera del hilo que pinta.
pub fn profiles() -> Vec<Profile> {
    let dir = profiles_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return vec![];
    };
    let mut out: Vec<Profile> = vec![];
    for entry in entries.flatten() {
        let Some(session) = entry
            .file_name()
            .to_str()
            .and_then(|name| Uuid::parse_str(name).ok())
        else {
            continue;
        };
        if !entry.path().is_dir() {
            continue;
        }
        let (size, used, partial) = measure(&entry.path());
        out.push(Profile {
            session,
            size,
            used,
            partial,
        });
    }
    out.sort_by(|a, b| b.size.cmp(&a.size).then(a.session.cmp(&b.session)));
    out
}

// ---------------------------------------------------------------------------
// La página de inicio de cada equipo
// ---------------------------------------------------------------------------

/// Valida la página de inicio que escribe el usuario: vacía (la del
/// navegador) o una dirección `http://` o `https://`. Nada que ejecute
/// (`file://`, `javascript:`, `chrome://`…) y nada que el navegador pueda
/// tomar por una bandera.
pub fn check_url(url: &str) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() {
        return Ok(String::new());
    }
    if url.chars().count() > MAX_URL {
        return Err(trf!(
            "La página de inicio del navegador no puede pasar de {max} caracteres",
            max = MAX_URL
        ));
    }
    let scheme = url
        .split_once("://")
        .map(|(scheme, _)| scheme.to_ascii_lowercase())
        .unwrap_or_default();
    let rest = url.split_once("://").map(|(_, rest)| rest).unwrap_or("");
    if (scheme != "http" && scheme != "https") || rest.is_empty() {
        return Err(tr(
            "La página de inicio del navegador tiene que empezar por http:// o https://",
        )
        .into());
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(tr("La página de inicio del navegador no puede llevar espacios").into());
    }
    Ok(url.to_string())
}

// ---------------------------------------------------------------------------
// Las banderas del navegador
// ---------------------------------------------------------------------------

/// Lo que se le pide al navegador para una ventana tunelizada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// Carpeta del perfil (propia de ese equipo).
    pub profile: PathBuf,
    /// Página de inicio, ya validada; vacía: la del navegador.
    pub url: String,
    /// Ventana limpia, sin barra de direcciones. Solo se obedece con una
    /// página de inicio puesta: sin barra y sin dirección no habría a dónde
    /// ir.
    pub no_address_bar: bool,
}

/// Las que hacen falta siempre, se abra lo que se abra.
fn common_flags(launch: &Launch, socks: u16) -> Vec<String> {
    vec![
        // Imprescindible: sin perfil propio, un navegador ya abierto se
        // quedaría solo con la dirección y descartaría el proxy.
        format!("--user-data-dir={}", launch.profile.display()),
        // Con el esquema socks5 los nombres los resuelve el servidor.
        format!("--proxy-server=socks5://127.0.0.1:{socks}"),
        // Sin esto, «localhost» y «127.0.0.1» no pasarían por el proxy:
        // serían los de esta máquina y no los del servidor.
        "--proxy-bypass-list=<-loopback>".to_string(),
        // Que no moleste al abrirse.
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        "--no-service-autorun".to_string(),
        "--disable-session-crashed-bubble".to_string(),
        "--hide-crash-restore-bubble".to_string(),
        "--disable-sync".to_string(),
        "--disable-features=Translate".to_string(),
    ]
}

/// Banderas con las que se lanza el navegador (sin el nombre del programa).
/// `socks` es el puerto del proxy SOCKS5 en 127.0.0.1.
pub fn flags(launch: &Launch, socks: u16) -> Vec<String> {
    let mut args = common_flags(launch, socks);
    let clean = launch.no_address_bar && !launch.url.is_empty();
    if clean {
        args.push(format!("--app={}", launch.url));
    } else {
        args.push("--new-window".to_string());
        if !launch.url.is_empty() {
            args.push(launch.url.clone());
        }
    }
    args
}

/// Banderas para abrir `url` en un navegador que ya lo está: con el mismo
/// perfil, y sin pedir otra ventana, la abre en una pestaña más de la suya.
/// El proxy va también por si se acaba de cerrar y es este el que se queda.
pub fn link_flags(launch: &Launch, socks: u16, url: &str) -> Vec<String> {
    let mut args = common_flags(launch, socks);
    args.push(url.to_string());
    args
}

/// Lanza el navegador con esas banderas.
fn start_browser(program: &Path, flags: Vec<String>) -> Result<Child> {
    let child = Command::new(program)
        .args(flags)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            anyhow::anyhow!(
                "{}",
                trf!(
                    "No se pudo ejecutar {program}: {error}",
                    program = program.display(),
                    error = e
                )
            )
        })?;
    Ok(child)
}

// ---------------------------------------------------------------------------
// El navegador en marcha
// ---------------------------------------------------------------------------

/// De dónde sale la conexión SSH por la que sale el tráfico.
pub enum Source {
    /// Reutilizar una conexión ya autenticada (la del terminal).
    Existing(SshHandle),
    /// Abrir una conexión propia (con su baúl, sus saltos y su proxy).
    Connect(Box<Endpoint>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserState {
    /// Preparándolo todo; con el último mensaje de progreso.
    Starting(String),
    /// Abierto, con el puerto del SOCKS5 en 127.0.0.1.
    Open(u16),
    /// Cerrado (por el usuario, en GodRemote o en el propio navegador).
    Closed,
    Failed(String),
}

enum Event {
    Status(String),
    Open(u16),
    SaveSecrets(Vec<(String, String)>),
    /// No se pudo abrir otra dirección en él, que sigue como estaba.
    Trouble(String),
    Closed(Option<String>),
}

/// Los procesos del navegador de un equipo: el suyo y los que se lanzan
/// después para dejarle una dirección, que terminan enseguida (o, si justo
/// se había cerrado, pasan a ser el suyo).
type Processes = Arc<Mutex<Vec<Child>>>;

/// Un navegador tunelizado abierto (o que lo estuvo).
pub struct RunningBrowser {
    events: std::sync::mpsc::Receiver<Event>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    /// Las direcciones que se le piden una vez abierto.
    links: UnboundedSender<String>,
    /// Sus procesos, para poder matarlos desde aquí (al salir de GodRemote
    /// el runtime de tokio puede irse antes que su tarea).
    processes: Processes,
    pub state: BrowserState,
    /// Secretos pendientes de guardar en el baúl (los recoge la app).
    pub secrets_to_save: Vec<(String, String)>,
    /// Direcciones que no se han podido abrir: por qué (lo cuenta la app).
    pub troubles: Vec<String>,
}

impl RunningBrowser {
    /// Procesa lo que haya ocurrido desde la última llamada.
    pub fn poll(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Status(text) => {
                    if matches!(self.state, BrowserState::Starting(_)) {
                        self.state = BrowserState::Starting(text);
                    }
                }
                Event::Open(port) => self.state = BrowserState::Open(port),
                Event::SaveSecrets(secrets) => self.secrets_to_save.extend(secrets),
                Event::Trouble(error) => self.troubles.push(error),
                Event::Closed(None) => self.state = BrowserState::Closed,
                Event::Closed(Some(error)) => self.state = BrowserState::Failed(error),
            }
        }
    }

    /// Abre otra dirección en este navegador (o, si aún se está abriendo, en
    /// cuanto pueda). `false`: se acaba de cerrar y ya no la atiende.
    pub fn open(&self, url: &str) -> bool {
        self.links.send(url.to_string()).is_ok()
    }

    /// Cierra el navegador y su túnel.
    pub fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        kill(&self.processes);
    }

    /// Lo cierra y espera, hasta `limit`, a que acabe su tarea: a partir de
    /// ahí ya no puede lanzar el navegador ni tocar su perfil.
    fn close(mut self, limit: Instant) {
        self.stop();
        loop {
            let left = limit.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(Event::Closed(_)) | Err(_) => return,
                Ok(_) => {}
            }
        }
    }

    /// Abriéndose o abierto.
    pub fn is_running(&self) -> bool {
        matches!(
            self.state,
            BrowserState::Starting(_) | BrowserState::Open(_)
        )
    }

    /// Puerto del SOCKS5, si ya está abierto.
    pub fn port(&self) -> Option<u16> {
        match self.state {
            BrowserState::Open(port) => Some(port),
            _ => None,
        }
    }
}

impl Drop for RunningBrowser {
    fn drop(&mut self) {
        self.stop();
    }
}

fn lock(processes: &Processes) -> std::sync::MutexGuard<'_, Vec<Child>> {
    processes.lock().unwrap_or_else(|e| e.into_inner())
}

/// Mata los procesos del navegador que sigan vivos.
fn kill(processes: &Processes) {
    for mut child in lock(processes).drain(..) {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// El navegador sigue abierto: queda vivo alguno de sus procesos. (Los que
/// ya han terminado se olvidan.)
fn is_alive(processes: &Processes) -> bool {
    let mut processes = lock(processes);
    processes.retain_mut(|child| !matches!(child.try_wait(), Ok(Some(_))));
    !processes.is_empty()
}

/// Con el navegador ya cerrado: una dirección que se le acabara de pedir. Si
/// no queda ninguna, deja de atenderlas (véase [`RunningBrowser::open`]).
fn last_link(links: &mut UnboundedReceiver<String>) -> Option<String> {
    links.try_recv().ok().or_else(|| {
        links.close();
        links.try_recv().ok()
    })
}

/// Abre el túnel SOCKS5 sobre la conexión y lanza el navegador.
pub fn spawn(
    rt: &tokio::runtime::Handle,
    source: Source,
    program: PathBuf,
    launch: Launch,
    prompter: Prompter,
) -> RunningBrowser {
    let (event_tx, event_rx) = std::sync::mpsc::channel();
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
    let (links, asked) = tokio::sync::mpsc::unbounded_channel();
    let waker = prompter.waker();
    let processes = Processes::default();
    let shared = processes.clone();
    rt.spawn(async move {
        let emit = move |event: Event| {
            let _ = event_tx.send(event);
            waker();
        };
        let result = run(
            source, &program, &launch, &prompter, &emit, stop_rx, asked, &shared,
        )
        .await;
        kill(&shared);
        emit(Event::Closed(result.err().map(|e| format!("{e:#}"))));
    });
    RunningBrowser {
        events: event_rx,
        stop: Some(stop_tx),
        links,
        processes,
        state: BrowserState::Starting(tr("Conectando…").into()),
        secrets_to_save: vec![],
        troubles: vec![],
    }
}

/// Un puerto libre de 127.0.0.1 (se suelta al momento: el túnel lo vuelve a
/// pedir, y si alguien se adelanta se prueba con otro).
fn free_port() -> Result<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

/// Levanta el proxy SOCKS5 de [`crate::tunnels`] en un puerto libre de
/// 127.0.0.1. Devuelve los túneles en marcha y el puerto.
async fn socks_proxy(handle: &SshHandle) -> Result<(tunnels::TunnelSet, u16)> {
    let mut last = None;
    for _ in 0..8 {
        let port = free_port()?;
        let tunnel = Tunnel {
            kind: TunnelKind::Dynamic,
            listen_host: "127.0.0.1".to_string(),
            listen_port: port,
            ..Default::default()
        };
        let failure: Arc<Mutex<Option<String>>> = Default::default();
        let report: tunnels::Report = {
            let failure = failure.clone();
            Arc::new(move |_, status| {
                if let TunnelStatus::Failed(error) = status {
                    *failure.lock().unwrap() = Some(error);
                }
            })
        };
        let set = tunnels::start(handle, std::slice::from_ref(&tunnel), report).await;
        match failure.lock().unwrap().take() {
            None => return Ok((set, port)),
            // Alguien se ha adelantado al puerto: se prueba con otro.
            Some(error) => last = Some(error),
        }
    }
    match last {
        Some(error) => bail!("{error}"),
        None => bail!("{}", tr("No se pudo abrir el proxy SOCKS5 del navegador")),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run(
    source: Source,
    program: &Path,
    launch: &Launch,
    prompter: &Prompter,
    emit: &(dyn Fn(Event) + Send + Sync),
    mut stop: tokio::sync::oneshot::Receiver<()>,
    mut links: UnboundedReceiver<String>,
    processes: &Processes,
) -> Result<()> {
    // 1. La conexión SSH: la del terminal, si sigue viva, o una propia.
    let (handle, own) = match source {
        Source::Existing(handle) => (handle, false),
        Source::Connect(endpoint) => {
            let status = |text: String| emit(Event::Status(text));
            let connected = tokio::select! {
                connected = crate::ssh::connect_endpoint(&endpoint, prompter, &status) => connected?,
                // Cerrado antes de terminar de conectar.
                _ = &mut stop => return Ok(()),
            };
            if !connected.to_save.is_empty() {
                emit(Event::SaveSecrets(connected.to_save));
            }
            (connected.handle, true)
        }
    };

    // 2. El proxy SOCKS5 sobre ella, en un puerto libre de 127.0.0.1.
    emit(Event::Status(tr("Abriendo el túnel del navegador…").into()));
    let (set, port) = socks_proxy(&handle).await?;

    // 3. El navegador, con su perfil y ese proxy.
    let open_link = |url: &str| match start_browser(program, link_flags(launch, port, url)) {
        Ok(process) => lock(processes).push(process),
        Err(e) => emit(Event::Trouble(format!("{e:#}"))),
    };
    let outcome = match start_browser(program, flags(launch, port)) {
        Err(e) => Err(e),
        Ok(process) => {
            lock(processes).push(process);
            emit(Event::Open(port));
            // Abierto hasta que se cierre su ventana, se pare desde
            // GodRemote o se caiga la conexión.
            loop {
                tokio::select! {
                    _ = &mut stop => break Ok(()),
                    Some(url) = links.recv() => open_link(&url),
                    _ = tokio::time::sleep(Duration::from_millis(500)) => {
                        if !is_alive(processes) {
                            match last_link(&mut links) {
                                Some(url) => open_link(&url),
                                None => break Ok(()),
                            }
                        }
                        if handle.is_closed() {
                            break Err(anyhow::anyhow!(
                                "{}",
                                tr("Se perdió la conexión con el servidor")
                            ));
                        }
                    }
                }
            }
        }
    };

    // 4. Al cerrarse, el túnel se va con él (y la conexión, si es propia).
    drop(links);
    kill(processes);
    drop(set);
    tokio::task::yield_now().await;
    if own && !handle.is_closed() {
        let _ = handle.disconnect(Disconnect::ByApplication, "", "es").await;
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(url: &str, no_address_bar: bool) -> Launch {
        Launch {
            profile: PathBuf::from("/datos/navegador/abc"),
            url: url.to_string(),
            no_address_bar,
        }
    }

    #[test]
    fn the_flags_tunnel_everything_including_localhost() {
        let args = flags(&launch("", false), 41234);
        // Lo imprescindible: perfil propio, proxy SOCKS5 y, sobre todo, que
        // «localhost» también pase por el proxy.
        assert!(args.contains(&"--user-data-dir=/datos/navegador/abc".to_string()));
        assert!(args.contains(&"--proxy-server=socks5://127.0.0.1:41234".to_string()));
        assert!(args.contains(&"--proxy-bypass-list=<-loopback>".to_string()));
        // Nada de bajar la seguridad ni de abrir el depurador.
        for forbidden in [
            "--disable-web-security",
            "--ignore-certificate-errors",
            "--remote-debugging-port",
        ] {
            assert!(
                !args.iter().any(|a| a.starts_with(forbidden)),
                "{forbidden} en {args:?}"
            );
        }
        // Sin página de inicio: ventana normal, con barra de direcciones y
        // sin dirección ninguna.
        assert!(args.contains(&"--new-window".to_string()));
        assert!(!args.iter().any(|a| a.starts_with("--app")));
        assert!(args.iter().all(|a| a.starts_with("--")));

        // Con página de inicio: la misma ventana normal, con la dirección.
        let args = flags(&launch("https://localhost:8006", false), 1);
        assert!(args.contains(&"--new-window".to_string()));
        assert_eq!(args.last().unwrap(), "https://localhost:8006");

        // Ventana limpia: solo con página de inicio puesta.
        let args = flags(&launch("https://localhost:8006", true), 1);
        assert!(args.contains(&"--app=https://localhost:8006".to_string()));
        assert!(!args.contains(&"--new-window".to_string()));
        let args = flags(&launch("", true), 1);
        assert!(args.contains(&"--new-window".to_string()));
        assert!(!args.iter().any(|a| a.starts_with("--app")));
    }

    /// Otra dirección en un navegador ya abierto: con el mismo perfil, para
    /// que la reciba él, y sin pedirle otra ventana. Y con el mismo proxy,
    /// por si se acaba de cerrar.
    #[test]
    fn a_link_goes_to_the_same_profile_and_proxy() {
        let url = "http://localhost:3000/x?a=1&b=2#c";
        for home in ["", "https://localhost:8006"] {
            for no_address_bar in [false, true] {
                let args = link_flags(&launch(home, no_address_bar), 41234, url);
                for needed in [
                    "--user-data-dir=/datos/navegador/abc",
                    "--proxy-server=socks5://127.0.0.1:41234",
                    "--proxy-bypass-list=<-loopback>",
                ] {
                    assert!(args.iter().any(|a| a == needed), "{needed} en {args:?}");
                }
                assert!(
                    !args
                        .iter()
                        .any(|a| a == "--new-window" || a.starts_with("--app"))
                );
                // La dirección, entera y al final; y ninguna más.
                assert_eq!(args.last().unwrap(), url);
                assert_eq!(args.iter().filter(|a| !a.starts_with("--")).count(), 1);
            }
        }
    }

    #[test]
    fn only_http_and_https_start_pages() {
        assert_eq!(check_url("  "), Ok(String::new()));
        assert_eq!(
            check_url(" https://localhost:8006/ "),
            Ok("https://localhost:8006/".to_string())
        );
        assert_eq!(
            check_url("http://10.0.0.5:9090"),
            Ok("http://10.0.0.5:9090".to_string())
        );
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "chrome://settings",
            "localhost:8006",
            "HTTPS://",
            "--app=http://x",
            "ftp://servidor/",
            "data:text/html,x",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
        // Espacios dentro: no (el navegador recibe un argumento, no una
        // línea de órdenes, pero una dirección con espacios no es una
        // dirección).
        assert!(check_url("http://host/ a").is_err());
        assert!(check_url(&format!("http://x/{}", "a".repeat(MAX_URL))).is_err());
    }

    /// La detección recorre las rutas en orden y se queda con la primera que
    /// exista. (Con rutas simuladas: la máquina de las pruebas no tiene por
    /// qué tener navegador.)
    #[test]
    fn the_browser_is_picked_in_order() {
        let fake: Vec<PathBuf> = ["/no/esta/chromium", "/si/esta/chrome", "/otro/brave"]
            .iter()
            .map(PathBuf::from)
            .collect();
        let exists = |path: &Path| path.starts_with("/si/esta") || path.starts_with("/otro");
        assert_eq!(pick(&fake, exists), Some(PathBuf::from("/si/esta/chrome")));
        assert_eq!(pick(&fake, |_: &Path| false), None);
        assert_eq!(pick(&[], |_: &Path| true), None);

        // Las rutas que se miran en este sistema: las del PATH con cada
        // nombre y los sitios habituales, sin repetirse en vano.
        let real = candidates();
        assert!(!real.is_empty());
        assert!(real.iter().all(|p| p.is_absolute() || p.parent().is_some()));
        let names: Vec<String> = real
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .collect();
        assert!(
            PROGRAMS
                .iter()
                .any(|name| names.contains(&name.to_string())),
            "{names:?}"
        );
    }

    /// El navegador de los ajustes manda sobre el que se encuentre.
    #[test]
    fn the_configured_browser_wins() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("mi-navegador");
        std::fs::write(&fake, "#!/bin/sh\n").unwrap();
        let settings = BrowserSettings {
            program: fake.display().to_string(),
            ..Default::default()
        };
        assert_eq!(resolve(&settings).unwrap(), fake);

        // Una ruta que no existe se dice, no se busca otra a la callada.
        let missing = BrowserSettings {
            program: dir.path().join("no-existe").display().to_string(),
            ..Default::default()
        };
        let error = resolve(&missing).unwrap_err();
        assert!(error.contains("no-existe"), "{error}");
    }

    /// Medir un perfil suma lo que hay dentro, sin seguir enlaces.
    #[test]
    fn a_profile_is_measured_without_following_links() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a"), vec![0u8; 1000]).unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub").join("b"), vec![0u8; 24]).unwrap();
        let (size, used, partial) = measure(dir.path());
        assert_eq!(size, 1024);
        assert!(!partial);
        assert!(used.is_some(), "la fecha del último cambio");
        // Un enlace a otra carpeta no se cuenta ni se baja por él.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/usr", dir.path().join("enlace")).unwrap();
            let (size, _, partial) = measure(dir.path());
            assert_eq!(size, 1024);
            assert!(!partial);
        }
        // Una carpeta que no existe no es ningún perfil.
        let (size, used, partial) = measure(&dir.path().join("no-existe"));
        assert_eq!((size, used, partial), (0, None, false));
    }

    /// Los equipos con el navegador abierto se anotan para que no se borre
    /// su perfil mientras lo usan.
    #[test]
    fn an_open_browser_keeps_its_profile() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        set_open(vec![a]);
        assert!(is_open(a));
        assert!(!is_open(b));
        set_open(vec![]);
        assert!(!is_open(a));
    }

    /// Un perfil con algo dentro y un «navegador» que no para de escribir en
    /// él (y que lo vuelve a crear si se lo quitan).
    #[cfg(unix)]
    fn busy_browser(profile: &Path) -> Child {
        Command::new("sh")
            .arg("-c")
            .arg("while :; do mkdir -p \"$0/Default\"; echo x > \"$0/Default/Cookies\"; done")
            .arg(profile)
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    /// El perfil de una conexión temporal se borra entero, y no antes de que
    /// su navegador haya dejado de escribir en él.
    #[cfg(unix)]
    #[test]
    fn a_temporary_profile_goes_with_its_browser() {
        let dir = tempfile::tempdir().unwrap();
        // El navegador ya abierto, o uno que se estaba abriendo: al pararlo
        // aún no había proceso que matar.
        for opening in [false, true] {
            let profile = dir.path().join(format!("perfil-{opening}"));
            std::fs::create_dir_all(profile.join("Default")).unwrap();
            std::fs::write(profile.join("Default/History"), "visitas").unwrap();
            let processes = Processes::default();
            lock(&processes).extend((!opening).then(|| busy_browser(&profile)));
            let (event_tx, events) = std::sync::mpsc::channel();
            let (stop, stopped) = tokio::sync::oneshot::channel();
            let task = std::thread::spawn({
                let profile = profile.clone();
                move || {
                    let _ = stopped.blocking_recv();
                    if opening {
                        std::thread::sleep(Duration::from_millis(300));
                        let mut late = busy_browser(&profile);
                        std::thread::sleep(Duration::from_millis(100));
                        let _ = (late.kill(), late.wait());
                    }
                    let _ = event_tx.send(Event::Closed(None));
                }
            });
            let running = RunningBrowser {
                events,
                stop: Some(stop),
                links: tokio::sync::mpsc::unbounded_channel().0,
                processes: processes.clone(),
                state: BrowserState::Open(1080),
                secrets_to_save: vec![],
                troubles: vec![],
            };
            discard_dir(profile.clone(), Some(running)).join().unwrap();
            task.join().unwrap();
            assert!(lock(&processes).is_empty(), "sigue en marcha");
            std::thread::sleep(Duration::from_millis(150));
            assert!(!profile.exists(), "abriéndose: {opening}");
        }
    }

    /// Sin navegador abierto (se cerró antes que la pestaña), solo se borra.
    #[test]
    fn a_temporary_profile_is_removed_without_a_browser() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("perfil");
        std::fs::create_dir_all(profile.join("Default")).unwrap();
        std::fs::write(profile.join("Default/History"), "visitas").unwrap();
        discard_dir(profile.clone(), None).join().unwrap();
        assert!(!profile.exists());
        // Y si no lo había, no pasa nada.
        discard_dir(profile, None).join().unwrap();
    }

    /// Lo que dejó un GodRemote que se cerró de mala manera se borra al abrir
    /// otro; lo de un equipo guardado, o lo que aún usa alguien, no.
    #[test]
    fn only_the_temporary_profiles_nobody_uses_are_swept() {
        let dir = tempfile::tempdir().unwrap();
        let profiles = dir.path();
        let make = |name: String| {
            let profile = profiles.join(name);
            std::fs::create_dir_all(profile.join("Default")).unwrap();
            std::fs::write(profile.join("Default/History"), "visitas").unwrap();
            profile
        };
        let saved = make(Uuid::new_v4().to_string());
        let forgotten = make(format!("{TEMPORARY}{}", Uuid::new_v4()));
        // Su fichero se quedó, pero ya no lo bloquea nadie.
        std::fs::write(lock_file(&forgotten), "").unwrap();
        // (Y uno que ni siquiera lo tiene.)
        let bare = make(format!("{TEMPORARY}{}", Uuid::new_v4()));
        let used = make(format!("{TEMPORARY}{}", Uuid::new_v4()));
        let lock = claim(&used).unwrap();
        // Ni nada que solo se le parezca.
        let other = make(format!("{TEMPORARY}copia"));
        // Un fichero que se quedó sin su perfil.
        let alone = lock_file(&profiles.join(format!("{TEMPORARY}{}", Uuid::new_v4())));
        std::fs::write(&alone, "").unwrap();

        sweep_dir(profiles);
        assert!(!forgotten.exists() && !bare.exists() && !alone.exists());
        assert!(!lock_file(&forgotten).exists() && !lock_file(&bare).exists());
        for kept in [&saved, &used, &other] {
            assert!(kept.join("Default/History").exists(), "{}", kept.display());
        }
        // Al soltarlo el que lo usaba, le toca.
        drop(lock);
        sweep_dir(profiles);
        assert!(!used.exists() && saved.exists() && other.exists());
        // Sin carpeta de perfiles no hay nada que hacer.
        sweep_dir(&profiles.join("no existe"));
    }

    #[test]
    fn each_host_has_its_own_profile() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        assert_ne!(profile_dir(a), profile_dir(b));
        assert!(profile_dir(a).starts_with(profiles_dir()));
        assert_eq!(
            profile_dir(a).file_name().unwrap().to_string_lossy(),
            a.to_string()
        );
    }
}
