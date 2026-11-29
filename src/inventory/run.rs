//! Lanzar las herramientas de este equipo (`aws`, `az`, `gcloud`,
//! `ansible-inventory`) con límites: siempre la misma orden, con las
//! opciones del usuario como argumentos sueltos (nunca una línea de shell),
//! sin entrada, con tiempo máximo y sin leer más salida de la cuenta.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::{Failure, FailureKind};

/// Salida de errores que se guarda (lo demás se lee y se tira).
const MAX_STDERR: usize = 64 * 1024;

/// Dónde se buscan las herramientas y cuánto se les deja.
#[derive(Debug, Clone)]
pub struct Tools {
    /// Carpetas donde buscar los programas, por orden.
    pub dirs: Vec<PathBuf>,
    /// Tiempo máximo de cada orden.
    pub timeout: Duration,
    /// Salida máxima de cada orden.
    pub max_output: usize,
}

/// Carpetas donde suelen instalarse estas herramientas y que no siempre
/// están en el `PATH` (en macOS, una aplicación abierta desde el Finder
/// solo tiene las del sistema).
fn usual_dirs() -> Vec<PathBuf> {
    let home = crate::paths::home_dir();
    let mut dirs = vec![];
    if cfg!(target_os = "macos") {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        dirs.push(home.join("google-cloud-sdk/bin"));
    } else if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
                dirs.push(base.join("Amazon").join("AWSCLIV2"));
                dirs.push(
                    base.join("Microsoft SDKs")
                        .join("Azure")
                        .join("CLI2")
                        .join("wbin"),
                );
                dirs.push(
                    base.join("Google")
                        .join("Cloud SDK")
                        .join("google-cloud-sdk")
                        .join("bin"),
                );
            }
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            dirs.push(
                local
                    .join("Google")
                    .join("Cloud SDK")
                    .join("google-cloud-sdk")
                    .join("bin"),
            );
        }
    } else {
        dirs.extend(["/usr/local/bin", "/snap/bin"].map(PathBuf::from));
        dirs.push(home.join("google-cloud-sdk/bin"));
    }
    if !cfg!(windows) {
        // Donde deja pip (o pipx) a Ansible y a la CLI de AWS.
        dirs.push(home.join(".local/bin"));
    }
    dirs
}

impl Tools {
    /// Las del `PATH` de la aplicación y las carpetas habituales.
    pub fn system() -> Self {
        let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|path| std::env::split_paths(&path).collect())
            .unwrap_or_default();
        for dir in usual_dirs() {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
        Self::in_dirs(dirs)
    }

    /// Solo las de estas carpetas (para las pruebas).
    pub fn in_dirs(dirs: Vec<PathBuf>) -> Self {
        Self {
            dirs,
            timeout: Duration::from_secs(120),
            max_output: 32 * 1024 * 1024,
        }
    }

    /// Ruta del programa, si está instalado.
    pub fn find(&self, program: &str) -> Option<PathBuf> {
        let names: Vec<String> = if cfg!(windows) {
            // `az` y `gcloud` son ficheros .cmd; `aws`, un .exe.
            [".exe", ".cmd", ".bat"]
                .iter()
                .map(|ext| format!("{program}{ext}"))
                .collect()
        } else {
            vec![program.to_string()]
        };
        self.dirs.iter().find_map(|dir| {
            names
                .iter()
                .map(|name| dir.join(name))
                .find(|candidate| is_program(candidate))
        })
    }

    /// Lanza `program args…` y devuelve lo que escribe. `env` son variables
    /// fijas que quitan colores y preguntas.
    pub fn run(
        &self,
        program: &str,
        args: &[String],
        env: &[(&str, &str)],
    ) -> Result<Vec<u8>, Failure> {
        let shown = display(program, args);
        let failure = |kind: FailureKind, code: Option<i32>, detail: String| Failure {
            kind,
            tool: program.to_string(),
            command: shown.clone(),
            code,
            detail,
        };
        let Some(path) = self.find(program) else {
            return Err(failure(FailureKind::Missing, None, String::new()));
        };
        let mut command = Command::new(&path);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in env {
            command.env(key, value);
        }
        // Su carpeta, la primera del PATH: estas herramientas se llaman a sí
        // mismas (o a su Python) por el nombre.
        if let Some(dir) = path.parent() {
            let mut dirs = vec![dir.to_path_buf()];
            dirs.extend(self.dirs.iter().cloned());
            if let Some(inherited) = std::env::var_os("PATH") {
                for dir in std::env::split_paths(&inherited) {
                    if !dirs.contains(&dir) {
                        dirs.push(dir);
                    }
                }
            }
            if let Ok(joined) = std::env::join_paths(dirs) {
                command.env("PATH", joined);
            }
        }
        #[cfg(unix)]
        {
            // Grupo de procesos propio: si hay que pararla, se para con
            // todo lo que haya lanzado.
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            // Sin la ventana de consola que abriría un programa de texto.
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        // (Un programa recién escrito puede estar aún abierto en otro
        // proceso que se está lanzando a la vez: se reintenta un momento.)
        let mut tries = 0;
        let mut child = loop {
            match command.spawn() {
                Ok(child) => break child,
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 20 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err(failure(FailureKind::Missing, None, String::new()));
                }
                Err(e) => return Err(failure(FailureKind::Failed, None, e.to_string())),
            }
        };
        let overflow = Arc::new(AtomicBool::new(false));
        let out = child.stdout.take().map(|pipe| {
            let overflow = overflow.clone();
            let max = self.max_output;
            spawn_reader(pipe, max, Some(overflow))
        });
        let err = child
            .stderr
            .take()
            .map(|pipe| spawn_reader(pipe, MAX_STDERR, None));
        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {}
                Err(_) => break None,
            }
            if overflow.load(Ordering::Relaxed) || Instant::now() >= deadline {
                stop(&mut child);
                break None;
            }
            std::thread::sleep(Duration::from_millis(25));
        };
        // Lo que hayan leído, sin esperar sin fin a un nieto que se haya
        // quedado con la tubería abierta.
        let collect = |reader: Option<std::sync::mpsc::Receiver<Vec<u8>>>| {
            reader
                .and_then(|rx| rx.recv_timeout(Duration::from_secs(5)).ok())
                .unwrap_or_default()
        };
        let stdout = collect(out);
        let stderr = collect(err);
        if overflow.load(Ordering::Relaxed) {
            return Err(failure(FailureKind::TooBig, None, String::new()));
        }
        let Some(status) = status else {
            return Err(failure(
                FailureKind::Timeout,
                None,
                clean_output(&stderr, 6),
            ));
        };
        if !status.success() {
            let mut detail = clean_output(&stderr, 12);
            if detail.is_empty() {
                detail = clean_output(&stdout, 12);
            }
            let kind = if super::looks_like_login(program, &detail) {
                FailureKind::Login
            } else {
                FailureKind::Failed
            };
            return Err(failure(kind, status.code(), detail));
        }
        Ok(stdout)
    }
}

/// Un fichero que se puede ejecutar.
fn is_program(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Lee una tubería en un hilo, hasta `max` bytes. Si hay más, lo anota en
/// `overflow` (y deja de leer); sin `overflow`, lo que sobra se tira.
fn spawn_reader(
    mut pipe: impl Read + Send + 'static,
    max: usize,
    overflow: Option<Arc<AtomicBool>>,
) -> std::sync::mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut data = vec![];
        let mut chunk = [0u8; 16 * 1024];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let room = max.saturating_sub(data.len());
                    if n > room {
                        data.extend_from_slice(&chunk[..room]);
                        if let Some(flag) = &overflow {
                            flag.store(true, Ordering::Relaxed);
                            break;
                        }
                    } else {
                        data.extend_from_slice(&chunk[..n]);
                    }
                }
            }
        }
        let _ = tx.send(data);
    });
    rx
}

/// Para la orden (y en Unix, lo que haya lanzado ella).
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

/// La orden tal como se enseña al usuario.
pub fn display(program: &str, args: &[String]) -> String {
    let mut out = program.to_string();
    for arg in args {
        out.push(' ');
        if arg.is_empty() || arg.contains([' ', '"', '\'']) {
            out.push('"');
            out.push_str(&arg.replace('"', "\\\""));
            out.push('"');
        } else {
            out.push_str(arg);
        }
    }
    out
}

/// Lo que escribe una herramienta, para enseñarlo: texto sin colores ni
/// caracteres de control, las últimas `lines` líneas con algo y acotado.
pub fn clean_output(data: &[u8], lines: usize) -> String {
    let text = String::from_utf8_lossy(data);
    let mut plain = String::with_capacity(text.len().min(64 * 1024));
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // Secuencia de escape (colores): hasta la letra final.
            if chars.peek() == Some(&'[') {
                chars.next();
                for n in chars.by_ref() {
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        if c == '\n' || !c.is_control() {
            plain.push(c);
        } else if c == '\t' {
            plain.push(' ');
        }
    }
    let kept: Vec<&str> = plain
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    let start = kept.len().saturating_sub(lines);
    let joined = kept[start..].join("\n");
    const MAX: usize = 1500;
    if joined.chars().count() > MAX {
        let tail: String = joined
            .chars()
            .rev()
            .take(MAX)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        format!("…{tail}")
    } else {
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_is_cleaned_and_bounded() {
        let raw = b"\x1b[31mERROR\x1b[0m: algo\x07 fue mal\r\n\n\tdetalle\n";
        assert_eq!(clean_output(raw, 10), "ERROR: algo fue mal\n detalle");
        let many: String = (0..50).map(|i| format!("línea {i}\n")).collect();
        let shown = clean_output(many.as_bytes(), 3);
        assert_eq!(shown, "línea 47\nlínea 48\nlínea 49");
        let long = "x".repeat(5000);
        let shown = clean_output(long.as_bytes(), 3);
        assert!(shown.starts_with('…') && shown.chars().count() == 1501);
    }

    #[test]
    fn commands_are_shown_with_their_arguments() {
        assert_eq!(
            display(
                "az",
                &[
                    "vm".into(),
                    "list".into(),
                    "--subscription".into(),
                    "Mi suscripción".into()
                ]
            ),
            "az vm list --subscription \"Mi suscripción\""
        );
    }

    #[test]
    fn missing_tools_are_reported() {
        let tools = Tools::in_dirs(vec![]);
        let e = tools.run("aws", &["ec2".into()], &[]).unwrap_err();
        assert_eq!(e.kind, FailureKind::Missing);
        assert_eq!(e.command, "aws ec2");
    }

    #[cfg(unix)]
    #[test]
    fn exit_codes_timeouts_and_huge_outputs() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = |name: &str, body: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        script("bien", "printf '%s|' \"$@\"; echo \"$GODREMOTE_PRUEBA\"");
        script("mal", "echo 'An error occurred' >&2; exit 3");
        script("lento", "sleep 30");
        script("enorme", "yes 0123456789");
        // Un fichero sin permiso de ejecución no cuenta.
        std::fs::write(dir.path().join("quieto"), "#!/bin/sh\n").unwrap();
        let mut tools = Tools::in_dirs(vec![dir.path().to_path_buf()]);
        let out = tools
            .run(
                "bien",
                &["uno".into(), "dos tres".into(), "; rm -rf /".into()],
                &[("GODREMOTE_PRUEBA", "fijo")],
            )
            .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "uno|dos tres|; rm -rf /|fijo\n"
        );
        let e = tools.run("mal", &[], &[]).unwrap_err();
        assert_eq!((e.kind, e.code), (FailureKind::Failed, Some(3)));
        assert_eq!(e.detail, "An error occurred");
        assert_eq!(
            tools.run("quieto", &[], &[]).unwrap_err().kind,
            FailureKind::Missing
        );
        tools.timeout = Duration::from_millis(300);
        let started = Instant::now();
        let e = tools.run("lento", &[], &[]).unwrap_err();
        assert_eq!(e.kind, FailureKind::Timeout, "{e:?}");
        assert!(started.elapsed() < Duration::from_secs(10));
        tools.timeout = Duration::from_secs(60);
        tools.max_output = 100_000;
        assert_eq!(
            tools.run("enorme", &[], &[]).unwrap_err().kind,
            FailureKind::TooBig
        );
    }
}
