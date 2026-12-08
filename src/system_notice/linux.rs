//! Avisos del escritorio en Linux (y demás Unix que no sea macOS).
//!
//! Se usa el escritorio por D-Bus, con la herramienta que haya: primero
//! `notify-send` (paquete `libnotify-bin`), que desde libnotify 0.8 sabe
//! además decir si el usuario ha pulsado el aviso (`--action`), y si no
//! `gdbus` (viene con GLib), que al menos lo enseña. Sin bus de sesión o
//! sin ninguna de las dos, GodRemote se calla: no hay escritorio al que
//! avisar y no se arranca ninguno.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Nombre de la acción «pulsar el aviso». Es el nombre que los escritorios
/// tratan como «se ha pulsado el cuerpo» y no pintan como botón. No se
/// traduce: lo compara `notify-send`.
const DEFAULT_ACTION: &str = "default";

/// Lo que se enseña un aviso, en milisegundos (0 sería «hasta que lo
/// cierren»; mejor que caduque solo).
const EXPIRE_MS: &str = "12000";

/// Lo que se espera como mucho a una herramienta que solo tiene que
/// contestar.
const QUICK: Duration = Duration::from_secs(5);
/// Tope de lo que se espera a un `notify-send` que aguarda la pulsación:
/// con un escritorio que no cerrara nunca el aviso, el proceso no se queda
/// ahí para siempre.
const WAITING: Duration = Duration::from_secs(900);

/// Con qué se avisa en este equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    /// `notify-send`; `actions`: sabe esperar y decir si se ha pulsado.
    NotifySend { actions: bool },
    /// `gdbus call …Notify` (sin saber si se pulsa).
    Gdbus,
}

/// La herramienta de este equipo, mirada una sola vez.
fn tool() -> Option<Tool> {
    static TOOL: OnceLock<Option<Tool>> = OnceLock::new();
    *TOOL.get_or_init(|| {
        // Sin bus de sesión no hay escritorio: las herramientas intentarían
        // arrancar uno.
        session_bus()?;
        if let Some((_, help)) = capture("notify-send", &["--help"], QUICK) {
            return Some(Tool::NotifySend {
                actions: help.contains("--action"),
            });
        }
        capture("gdbus", &["--version"], QUICK).map(|_| Tool::Gdbus)
    })
}

/// Hay bus de sesión (como en [`crate::system_theme`]).
fn session_bus() -> Option<()> {
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|a| !a.is_empty()) {
        return Some(());
    }
    let socket = std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("bus");
    socket.exists().then_some(())
}

pub(super) fn available() -> bool {
    tool().is_some()
}

pub(super) fn send(title: &str, body: &str, tab: Option<u64>) {
    match tool() {
        Some(Tool::NotifySend { actions }) => notify_send(title, body, tab, actions),
        Some(Tool::Gdbus) => gdbus(title, body),
        None => {}
    }
}

/// `notify-send`. Con `--action`, el proceso se queda esperando y escribe
/// el nombre de la acción si se pulsa el aviso.
fn notify_send(title: &str, body: &str, tab: Option<u64>, actions: bool) {
    let mut command = Command::new("notify-send");
    command.args(["-a", super::APP_NAME, "-u", "normal", "-t", EXPIRE_MS]);
    // Para que el escritorio le ponga el icono de GodRemote si lo tiene
    // instalado (el fichero .desktop del empaquetado).
    command.args(["-h", "string:desktop-entry:godremote"]);
    if actions {
        let label = crate::i18n::tr("Abrir GodRemote");
        command.args(["-A", &format!("{DEFAULT_ACTION}={label}")]);
    }
    // «--» por si un título empieza por «-».
    command.arg("--").arg(title).arg(body);
    let wait = if actions { WAITING } else { QUICK };
    let Some((_, output)) = run(command, wait) else {
        return;
    };
    if actions && output.lines().any(|line| line.trim() == DEFAULT_ACTION) {
        super::activated(tab);
    }
}

/// El aviso por D-Bus con `gdbus`, que viene con GLib
/// (`org.freedesktop.Notifications.Notify`).
fn gdbus(title: &str, body: &str) {
    let mut command = Command::new("gdbus");
    command.args([
        "call",
        "--session",
        "--timeout",
        "4",
        "--dest",
        "org.freedesktop.Notifications",
        "--object-path",
        "/org/freedesktop/Notifications",
        "--method",
        "org.freedesktop.Notifications.Notify",
        &gvariant(super::APP_NAME),
        // Sin identificador al que sustituir y sin icono propio.
        "0",
        "\"\"",
        &gvariant(title),
        &gvariant(body),
        // Sin acciones ni pistas.
        "[]",
        "{}",
        EXPIRE_MS,
    ]);
    let _ = run(command, QUICK);
}

/// Un texto como literal de GVariant, que es lo que espera `gdbus` en cada
/// argumento. (El texto ya viene sin caracteres de control.)
fn gvariant(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// Ejecuta la herramienta y devuelve si terminó bien y lo que escribió.
/// `None` si no está instalada o si se pasa de `wait` (entonces se la mata).
fn run(mut command: Command, wait: Duration) -> Option<(bool, String)> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + wait;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    // Lo que escriben estas herramientas son unos bytes: ya ha terminado,
    // así que la tubería no se puede llenar.
    let mut text = String::new();
    if let Some(stdout) = child.stdout.take() {
        let _ = stdout.take(4096).read_to_string(&mut text);
    }
    Some((status.success(), text))
}

/// Como [`run`], para las comprobaciones (programa y argumentos sueltos).
fn capture(program: &str, args: &[&str], wait: Duration) -> Option<(bool, String)> {
    let mut command = Command::new(program);
    command.args(args);
    run(command, wait)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_quoted_for_gvariant() {
        assert_eq!(gvariant("web-01"), "\"web-01\"");
        assert_eq!(gvariant("con «comillas»"), "\"con «comillas»\"");
        assert_eq!(
            gvariant(r#"dice "hola" y \ barra"#),
            r#""dice \"hola\" y \\ barra""#
        );
    }

    #[test]
    fn a_missing_tool_is_not_a_failure() {
        // Un programa que no existe: ni cuelga ni revienta.
        assert_eq!(
            capture("godremote-no-existe-seguro", &["--help"], QUICK),
            None
        );
    }

    #[test]
    fn a_slow_tool_is_cut_short() {
        let started = Instant::now();
        let result = capture("sleep", &["30"], Duration::from_millis(300));
        assert_eq!(result, None);
        assert!(started.elapsed() < Duration::from_secs(10), "no se cortó");
    }
}
