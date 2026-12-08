//! Informe cuando GodRemote se cierra solo.
//!
//! Un gancho de pánico ([`install`]) guarda, antes de que el programa
//! muera, un fichero de texto en `informes/` del directorio de datos: la
//! fecha, la versión y la edición, el sistema, el hilo, el mensaje y el
//! lugar del pánico, y la traza si la hay. Al volver a abrir, GodRemote
//! avisa de los informes nuevos (véase `ui::crash_view`).
//!
//! **El informe se queda en el equipo**: no se envía a ninguna parte. Y
//! lleva lo justo: el mensaje de un pánico puede traer datos del usuario,
//! así que se recorta, se le quitan las rutas personales ([`redact`]) y no
//! se vuelca ni el estado del programa ni nada del baúl. Se guardan como
//! mucho los [`KEEP`] informes más recientes.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::i18n::tr;
use crate::trf;

/// Informes que se conservan (los más recientes).
pub const KEEP: usize = 10;
/// Informes que se guardan como mucho en una misma sesión.
const MAX_PER_RUN: u32 = 3;
/// Lo más largo que se guarda del mensaje del pánico.
const MAX_MESSAGE: usize = 500;
/// Líneas de la traza que se guardan.
const MAX_TRACE_LINES: usize = 80;
/// Tamaño máximo del informe entero.
const MAX_REPORT: usize = 16 * 1024;

/// Los nombres empiezan así (y acaban en `.txt`).
const PREFIX: &str = "fallo-";
const SUFFIX: &str = ".txt";
/// Fichero con el último informe que el usuario ya ha visto.
const SEEN: &str = "vistos.json";

/// Carpeta de los informes.
pub fn dir() -> PathBuf {
    crate::paths::data_dir().join("informes")
}

/// Variable de entorno con la que GodRemote entra en pánico a propósito al
/// arrancar, para comprobar que el informe se guarda y que al volver a
/// abrir se avisa. Solo sirve para probar esto.
pub const PANIC_ENV: &str = "GODREMOTE_PANICO_DE_PRUEBA";

/// El pánico a propósito, si se ha pedido con [`PANIC_ENV`]. Solo en las
/// compilaciones de desarrollo: en las publicadas no existe, para no
/// repartir una forma de tumbar la aplicación desde el entorno.
pub fn panic_if_asked() {
    #[cfg(debug_assertions)]
    if let Some(reason) = std::env::var_os(PANIC_ENV).filter(|v| !v.is_empty()) {
        panic!("pánico de prueba: {}", reason.to_string_lossy());
    }
}

/// Un pánico, ya recortado y sin rutas personales.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crash {
    /// Fecha y hora locales.
    pub when: String,
    /// Nombre del hilo que entró en pánico.
    pub thread: String,
    pub message: String,
    /// Fichero y línea del código donde saltó.
    pub location: Option<String>,
    pub backtrace: Option<String>,
}

/// Pone el gancho de pánico. Se llama una sola vez, al arrancar.
///
/// No todos los pánicos cierran GodRemote: hay tareas de fondo que los
/// contienen (el servidor X integrado, el descifrado de una base de
/// KeePass, los descodificadores de imágenes). También dejan su informe,
/// pero por si una de ellas falla una y otra vez solo se guardan los
/// [`MAX_PER_RUN`] primeros de cada sesión: ni se llena la carpeta ni se
/// gasta el tiempo en capturar trazas.
pub fn install() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Lo de siempre primero (el mensaje por la salida de error): es lo
        // que menos puede fallar, y así no se pierde pase lo que pase.
        previous(info);
        // Un pánico dentro del gancho aborta el proceso sin remedio (ni
        // `catch_unwind` lo evita): de aquí abajo no puede salir ninguno,
        // así que nada de `unwrap`, de índices ni de rebanadas.
        static BUSY: AtomicBool = AtomicBool::new(false);
        static WRITTEN: AtomicU32 = AtomicU32::new(0);
        if BUSY.swap(true, Ordering::SeqCst) {
            return;
        }
        if WRITTEN.fetch_add(1, Ordering::SeqCst) < MAX_PER_RUN {
            let crash = Crash::from_panic(info);
            let _ = save(&dir(), &crash);
        }
        BUSY.store(false, Ordering::SeqCst);
    }));
}

impl Crash {
    /// Lo que se puede contar de un pánico, ya saneado.
    pub fn from_panic(info: &std::panic::PanicHookInfo<'_>) -> Self {
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let thread = std::thread::current()
            .name()
            .unwrap_or("?")
            .trim()
            .to_string();
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        Self {
            when: now(),
            thread: shorten(&one_line(&thread), 60),
            message: shorten(&redact(&one_line(&message)), MAX_MESSAGE),
            location: info.location().map(|at| {
                shorten(
                    &redact(&format!("{}:{}:{}", at.file(), at.line(), at.column())),
                    200,
                )
            }),
            backtrace: trace(&backtrace),
        }
    }

    /// El texto que se guarda en el fichero.
    pub fn text(&self) -> String {
        let edition = if crate::HAS_EMBEDDED_RDP {
            tr("Edición completa")
        } else {
            tr("Edición SSH reforzada")
        };
        let mut out = String::with_capacity(1024);
        out.push_str(tr("GodRemote: informe de fallo"));
        out.push('\n');
        out.push_str(&trf!("Fecha: {when}", when = self.when));
        out.push('\n');
        out.push_str(&trf!(
            "Versión: {version} ({edition})",
            version = env!("CARGO_PKG_VERSION"),
            edition
        ));
        out.push('\n');
        out.push_str(&trf!(
            "Sistema: {system} {arch}",
            system = std::env::consts::OS,
            arch = std::env::consts::ARCH
        ));
        out.push('\n');
        out.push_str(&trf!("Hilo: {thread}", thread = self.thread));
        out.push('\n');
        out.push_str(&trf!("Mensaje: {message}", message = self.message));
        out.push('\n');
        if let Some(location) = &self.location {
            out.push_str(&trf!("Lugar: {location}", location));
            out.push('\n');
        }
        if let Some(backtrace) = &self.backtrace {
            out.push_str(tr("Traza:"));
            out.push('\n');
            out.push_str(backtrace);
            if !backtrace.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push_str(tr(
            "Este informe se queda en tu equipo: GodRemote no lo envía a ninguna parte.",
        ));
        out.push('\n');
        shorten(&out, MAX_REPORT)
    }
}

/// Fecha y hora locales, para el informe.
fn now() -> String {
    chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S %z")
        .to_string()
}

/// Nombre del fichero de un informe. Lleva la fecha en UTC para que el
/// orden alfabético sea el orden en el tiempo (no se traduce ni se enseña).
fn file_name(stamp: &str, serial: u32) -> String {
    format!("{PREFIX}{stamp}-{serial:03}{SUFFIX}")
}

/// Guarda el informe y deja solo los [`KEEP`] más recientes. Devuelve el
/// nombre del fichero.
pub fn save(dir: &Path, crash: &Crash) -> std::io::Result<String> {
    static SERIAL: AtomicU32 = AtomicU32::new(0);
    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S").to_string();
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed) % 1000;
    let name = file_name(&stamp, serial);
    crate::paths::write_private(&dir.join(&name), crash.text().as_bytes())?;
    prune(dir, KEEP);
    Ok(name)
}

/// Borra los informes que sobran (los más antiguos).
fn prune(dir: &Path, keep: usize) {
    let found = list(dir);
    for name in found.into_iter().skip(keep) {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// Un nombre de informe válido (y no una ruta con sorpresas).
fn is_report(name: &str) -> bool {
    name.starts_with(PREFIX)
        && name.ends_with(SUFFIX)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        && !name.contains("..")
}

/// Los informes guardados, del más reciente al más antiguo.
pub fn list(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_report(name))
        .collect();
    names.sort();
    names.reverse();
    names
}

/// El texto de un informe.
pub fn read(dir: &Path, name: &str) -> Option<String> {
    if !is_report(name) {
        return None;
    }
    let data = std::fs::read(dir.join(name)).ok()?;
    // El fichero lo escribimos nosotros, pero pudo quedar a medias.
    Some(shorten(&String::from_utf8_lossy(&data), MAX_REPORT))
}

/// Borra un informe.
pub fn remove(dir: &Path, name: &str) -> bool {
    is_report(name) && std::fs::remove_file(dir.join(name)).is_ok()
}

/// Borra todos los informes; devuelve cuántos.
pub fn remove_all(dir: &Path) -> usize {
    let names = list(dir);
    let gone = names
        .iter()
        .filter(|name| std::fs::remove_file(dir.join(name)).is_ok())
        .count();
    forget_seen(dir);
    gone
}

/// El último informe que el usuario ya ha visto.
fn last_seen(dir: &Path) -> Option<String> {
    let data = std::fs::read(dir.join(SEEN)).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&data).ok()?;
    let name = value.get("ultimo")?.as_str()?;
    is_report(name).then(|| name.to_string())
}

/// Anota que ya se han visto todos los informes de ahora.
pub fn mark_seen(dir: &Path) {
    let Some(newest) = list(dir).into_iter().next() else {
        forget_seen(dir);
        return;
    };
    let value = serde_json::json!({ "ultimo": newest });
    if let Ok(data) = serde_json::to_vec(&value) {
        let _ = crate::paths::write_private(&dir.join(SEEN), &data);
    }
}

fn forget_seen(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(SEEN));
}

/// Los informes que el usuario todavía no ha visto, del más reciente al
/// más antiguo.
pub fn unseen(dir: &Path) -> Vec<String> {
    let seen = last_seen(dir);
    list(dir)
        .into_iter()
        .take_while(|name| match &seen {
            // Los nombres empiezan por la fecha: ordenan como el tiempo.
            Some(seen) => name.as_str() > seen.as_str(),
            None => true,
        })
        .collect()
}

/// Deja un texto en una sola línea.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Recorta a `max` caracteres (y lo dice).
fn shorten(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => match text.get(..at) {
            Some(cut) => format!("{cut}…"),
            None => String::new(),
        },
        None => text.to_string(),
    }
}

/// Quita del texto las rutas personales: la carpeta de datos de GodRemote
/// y el directorio personal. Un mensaje de pánico puede llevar la ruta de
/// un fichero del usuario, y de ahí su nombre.
pub fn redact(text: &str) -> String {
    let mut out = text.to_string();
    // La carpeta de datos suele estar dentro de la personal: primero la
    // más larga.
    let data = crate::paths::data_dir();
    let home = crate::paths::home_dir();
    for (path, mark) in [(data, "<datos>"), (home, "~")] {
        let path = path.to_string_lossy().to_string();
        if path.len() > 1 {
            out = out.replace(&path, mark);
            // En Windows la misma ruta aparece con barras de los dos tipos.
            out = out.replace(&path.replace('\\', "/"), mark);
        }
    }
    out
}

/// La traza, recortada y sin rutas personales. `None` si no hay nada que
/// contar (las trazas están desactivadas o no se pudo capturar).
fn trace(backtrace: &str) -> Option<String> {
    // (Sin tocar el principio: la sangría de cada marco se lee mejor.)
    let text = backtrace.trim_end();
    let first = text.trim_start();
    if first.is_empty() || first.starts_with("disabled") || first.starts_with("unsupported") {
        return None;
    }
    let mut out = String::new();
    for line in text.lines().take(MAX_TRACE_LINES) {
        out.push_str(&redact(line.trim_end()));
        out.push('\n');
    }
    if text.lines().count() > MAX_TRACE_LINES {
        out.push_str(tr("(traza recortada)"));
        out.push('\n');
    }
    Some(shorten(&out, MAX_REPORT / 2))
}

#[cfg(test)]
mod tests;
