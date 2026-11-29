//! El llavero del escritorio (Secret Service: GNOME Keyring, KWallet…) a
//! través de `secret-tool` (paquete `libsecret-tools`), como se hace con
//! otras herramientas del escritorio en `system_theme.rs`.
//!
//! El secreto va siempre por la entrada estándar, nunca en la línea de
//! órdenes (la verían los demás procesos). Aquí no hay huella ni PIN: lo
//! protege la sesión del usuario (si el llavero está bloqueado, el propio
//! escritorio pide su contraseña).

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use super::{Keystore, LoadError};
use crate::i18n::tr;
use crate::trf;

/// Atributo con el que se reconocen las entradas de GodRemote.
const APPLICATION: &str = "godremote";
/// Lo que se espera como mucho a que el llavero conteste.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// Guardar puede tener que desbloquear el llavero (lo pregunta el
/// escritorio); leer, también.
const WRITE_TIMEOUT: Duration = Duration::from_secs(120);
const READ_TIMEOUT: Duration = Duration::from_secs(120);
/// Largo máximo de lo que se lee de `secret-tool`.
const MAX_OUTPUT: u64 = 64 * 1024;

/// La contraseña maestra de un baúl en el llavero del escritorio.
pub struct SecretTool {
    program: PathBuf,
    /// Ruta del baúl: distingue los de varios perfiles (`GODREMOTE_HOME`).
    vault: String,
    /// Variables de entorno añadidas (las pruebas usan un bus propio).
    env: Vec<(OsString, OsString)>,
}

/// Lo que ha hecho `secret-tool`.
struct Run {
    success: bool,
    stdout: Zeroizing<Vec<u8>>,
    /// Primera línea de lo que ha dicho por el error estándar.
    stderr: String,
}

impl SecretTool {
    pub fn new(vault: &Path) -> Self {
        Self {
            program: PathBuf::from("secret-tool"),
            vault: vault.display().to_string(),
            env: vec![],
        }
    }

    /// Usa otro programa (para las pruebas).
    pub fn with_program(mut self, program: impl Into<PathBuf>) -> Self {
        self.program = program.into();
        self
    }

    /// Añade una variable de entorno a `secret-tool` (para las pruebas: un
    /// bus de D-Bus propio).
    pub fn with_env(mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    fn attributes(&self) -> [&str; 4] {
        ["application", APPLICATION, "vault", &self.vault]
    }

    /// `true` si hay una entrada guardada para este baúl, esté o no
    /// bloqueado el llavero. (`search` no pide abrirlo; lo que escriba del
    /// secreto, si está abierto, se descarta.)
    fn stored(&self) -> Result<bool, String> {
        let mut args = vec!["search"];
        args.extend(self.attributes());
        let run = self.run(&args, None, PROBE_TIMEOUT)?;
        Ok(run.success
            && run
                .stdout
                .split(|byte| *byte == b'\n')
                .any(|line| line.starts_with(b"[")))
    }

    /// Ejecuta `secret-tool` con `input` por la entrada estándar y espera,
    /// como mucho, `timeout`.
    fn run(&self, args: &[&str], input: Option<&[u8]>, timeout: Duration) -> Result<Run, String> {
        let mut command = Command::new(&self.program);
        command
            .args(args)
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // GLib lee los argumentos (la etiqueta, la ruta del baúl) en la
        // codificación de la configuración regional: sin una UTF-8, una «ñ»
        // los hace fallar.
        if !utf8_locale(&self.env) {
            command.env_remove("LC_ALL").env("LC_CTYPE", "C.UTF-8");
        }
        let mut child = command.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                tr("no está instalado secret-tool (paquete libsecret-tools)").to_string()
            } else {
                trf!("no se puede ejecutar secret-tool: {e}", e)
            }
        })?;
        if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
            // (Un secreto cabe de sobra en lo que admite una tubería.)
            let _ = stdin.write_all(input);
        }
        // La salida se lee aparte: así un programa que no la cierra no deja
        // esperando a nadie.
        let read = |pipe: Option<Box<dyn Read + Send>>| {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut data = Zeroizing::new(Vec::new());
                if let Some(pipe) = pipe {
                    let _ = pipe.take(MAX_OUTPUT).read_to_end(&mut data);
                }
                let _ = tx.send(data);
            });
            rx
        };
        let stdout = read(
            child
                .stdout
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
        );
        let stderr = read(
            child
                .stderr
                .take()
                .map(|p| Box::new(p) as Box<dyn Read + Send>),
        );
        let deadline = Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(tr("el llavero del escritorio no ha contestado a tiempo").into());
                }
            }
        };
        let wait = Duration::from_secs(2);
        let stdout = stdout.recv_timeout(wait).unwrap_or_default();
        let stderr = stderr.recv_timeout(wait).unwrap_or_default();
        let stderr = String::from_utf8_lossy(&stderr);
        let first = stderr
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default();
        let first = first.strip_prefix("secret-tool:").unwrap_or(first).trim();
        Ok(Run {
            success: status.success(),
            stdout,
            stderr: first.chars().take(300).collect(),
        })
    }
}

/// `true` si la configuración regional con la que se ejecutará
/// `secret-tool` es UTF-8 (la de este proceso, con lo añadido en `extra`).
fn utf8_locale(extra: &[(OsString, OsString)]) -> bool {
    ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .find_map(|name| {
            let value = extra
                .iter()
                .rev()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .or_else(|| std::env::var_os(name))?;
            (!value.is_empty()).then_some(value)
        })
        .is_some_and(|locale| {
            let locale = locale.to_string_lossy().to_ascii_lowercase();
            locale.contains("utf-8") || locale.contains("utf8")
        })
}

impl Keystore for SecretTool {
    fn probe(&self) -> Result<(), String> {
        // Una búsqueda cualquiera: falla si no hay servicio de secretos. (Lo
        // que encuentre se descarta sin mirarlo.)
        let run = self.run(&["search", "application", APPLICATION], None, PROBE_TIMEOUT)?;
        if run.success {
            Ok(())
        } else if run.stderr.is_empty() {
            Err(tr("el llavero del escritorio no contesta").into())
        } else {
            Err(trf!(
                "no hay llavero del escritorio ({detail})",
                detail = run.stderr
            ))
        }
    }

    fn save(&self, secret: &str) -> Result<(), String> {
        let label = trf!(
            "GodRemote: contraseña maestra del baúl {path}",
            path = self.vault
        );
        let mut args = vec!["store", "--label", &label];
        args.extend(self.attributes());
        let run = self.run(&args, Some(secret.as_bytes()), WRITE_TIMEOUT)?;
        if run.success {
            Ok(())
        } else {
            Err(trf!(
                "el llavero del escritorio no la ha guardado ({detail})",
                detail = run.stderr
            ))
        }
    }

    fn load(&self, _reason: &str) -> Result<Option<Zeroizing<String>>, LoadError> {
        let mut args = vec!["lookup"];
        args.extend(self.attributes());
        let run = self
            .run(&args, None, READ_TIMEOUT)
            .map_err(LoadError::Failed)?;
        if !run.success {
            if !run.stderr.is_empty() {
                return Err(LoadError::Failed(run.stderr));
            }
            // Falla sin decir nada tanto si no hay nada guardado como si el
            // llavero estaba bloqueado y no se ha abierto (se ha cancelado
            // la pregunta del escritorio): se distingue buscando la entrada,
            // que se encuentra aunque esté bloqueada.
            return match self.stored() {
                Ok(true) => Err(LoadError::Cancelled),
                Ok(false) => Ok(None),
                Err(e) => Err(LoadError::Failed(e)),
            };
        }
        let text = std::str::from_utf8(&run.stdout)
            .map(|text| Zeroizing::new(text.to_string()))
            .map_err(|_| LoadError::Failed(tr("lo guardado en el llavero no es texto").into()))?;
        Ok((!text.is_empty()).then_some(text))
    }

    fn delete(&self) -> Result<(), String> {
        let mut args = vec!["clear"];
        args.extend(self.attributes());
        let run = self.run(&args, None, WRITE_TIMEOUT)?;
        // Sin nada que borrar también falla sin decir nada.
        if run.success || run.stderr.is_empty() {
            Ok(())
        } else {
            Err(run.stderr)
        }
    }
}
