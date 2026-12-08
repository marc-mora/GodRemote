//! Avisos del escritorio en macOS.
//!
//! Se usa `osascript` («display notification»), que es lo único que
//! funciona sin empaquetar la aplicación ni pedir permisos aparte: la vía
//! propia (`UNUserNotificationCenter`) exige un paquete `.app` firmado con
//! su identificador y la autorización del usuario. A cambio, el aviso lo
//! firma el intérprete de AppleScript y **no se puede saber si se pulsa**
//! (en macOS el aviso no trae a GodRemote al frente).
//!
//! Aquí no se ha podido probar: no hay macOS en el entorno de desarrollo.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Lo que se espera a `osascript`.
const WAIT: Duration = Duration::from_secs(10);

pub(super) fn available() -> bool {
    std::path::Path::new("/usr/bin/osascript").exists()
}

pub(super) fn send(title: &str, body: &str, _tab: Option<u64>) {
    // El guion se pasa como un argumento entero: no hay ninguna shell de
    // por medio, y los textos van entrecomillados como AppleScript espera.
    let script = format!(
        "display notification {} with title {} subtitle {}",
        applescript(body),
        applescript(super::APP_NAME),
        applescript(title),
    );
    let mut child = match Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        // Sin osascript (o sin permiso para ejecutarlo) no se avisa.
        Err(_) => return,
    };
    let deadline = Instant::now() + WAIT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        }
    }
}

/// Un texto como literal de AppleScript. (Ya viene sin caracteres de
/// control: solo hay que escapar las comillas y la barra.)
fn applescript(text: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_quoted_for_applescript() {
        assert_eq!(applescript("web-01"), "\"web-01\"");
        assert_eq!(
            applescript(r#"dice "hola" y \ barra"#),
            r#""dice \"hola\" y \\ barra""#
        );
    }
}
