//! Los atributos de un fichero que SFTP no sabe copiar: el contexto de
//! SELinux, las ACL y los atributos extendidos.
//!
//! Al guardar un fichero de root se escribe uno nuevo y se pone en el sitio
//! del viejo, para que nunca quede a medias. El dueño y los permisos los pone
//! el propio SFTP; lo demás se perdería, y en un equipo con SELinux un fichero
//! con el contexto cambiado puede dejar a un servicio sin leer su
//! configuración. Para eso está el ayudante de aquí ([`Keeper`]): una shell de
//! root, por otro canal de la misma conexión, que copia con
//! `cp --attributes-only` los atributos del viejo al nuevo.
//!
//! - La línea de órdenes es una constante. Las rutas le llegan por la entrada
//!   estándar, una por línea, y se usan siempre entre comillas: nada las
//!   interpreta. (Una ruta con un salto de línea no se puede mandar así: con
//!   ella no se copia nada.)
//! - Por esa misma entrada lee sudo la contraseña, y puede que no la pida (hay
//!   reglas que la piden para unas órdenes y no para `sh`): entonces la línea
//!   se la encuentra el ayudante. Por eso delante de cada pareja de rutas va
//!   [`MARK`], y lo que llegue sin ella se tira: no es una ruta, y no puede
//!   acabar en los argumentos de `cp`, que ve cualquiera del equipo.
//! - Trabaja con rutas, no con el fichero ya abierto. Donde pueda escribir
//!   alguien que no sea root, ese alguien podría poner a tiempo un enlace en el
//!   lugar del fichero nuevo y conseguir que se le cambiara el dueño a otro:
//!   ahí no se usa ([`only_root_writes`]).
//! - Si no se puede, se guarda igual y se dice cuando importa ([`keep`]).

use std::time::Duration;

use anyhow::{Context, Result};
use russh::client::Msg;
use russh_sftp::client::SftpSession;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;

use super::parent_remote;
use super::sudo::RootSession;
use crate::containers::{EXTRA_PATH, shown};
use crate::i18n::tr;
use crate::ssh::SshHandle;
use crate::trf;

/// La línea que va delante de cada pareja de rutas.
const MARK: &str = "[GodRemote:rutas]";

/// Lo que hace el ayudante: por cada pareja de rutas que lee detrás de una
/// [`MARK`], copia los atributos de la primera a la segunda y dice cómo ha ido
/// (`fin 0`, con lo que haya contado `cp` en las líneas de antes). La fecha no:
/// es otro contenido. Va entre comillas simples, así que no puede llevar
/// ninguna. (Con `TMOUT` en el entorno, algunas shells dejarían de esperar.)
const SCRIPT: &str = "TMOUT=0; while IFS= read -r mark; do \
                      [ \"$mark\" = \"[GodRemote:rutas]\" ] || continue; \
                      IFS= read -r from && IFS= read -r to || exit; \
                      cp --attributes-only --preserve=all --no-preserve=timestamps \
                      -- \"$from\" \"$to\" 2>&1 </dev/null; echo \"fin $?\"; done";

/// Cuánto se espera a que arranque y a que conteste. (Es copiar unos
/// atributos: si tarda más, es que no va a contestar.)
const TIMEOUT: Duration = Duration::from_secs(10);

/// Lo más largo que se lee de una línea suya.
const MAX_LINE: u64 = 8 * 1024;

/// La línea que lo lanza. Con `ask`, sudo lee antes la contraseña de la
/// entrada (si se la pide para esto), como al abrir la sesión (véase
/// [`super::sudo::launch_line`]).
fn launch_line(ask: bool) -> String {
    let options = if ask { "-k -S" } else { "-n" };
    format!(
        "exec sh -c 'PATH=\"$PATH:{EXTRA_PATH}\"; export PATH; \
         exec sudo {options} -- sh -c \"$1\"' sh '{SCRIPT}'"
    )
}

/// Cómo ha ido la copia de los atributos.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kept {
    All,
    /// Todo menos algo que el fichero sí llevaba: lo que ha dicho `cp`.
    Most(String),
    /// Nada, con el motivo.
    Nothing(String),
}

/// Un ayudante en marcha. Al soltarlo se cierra su canal, y con él termina.
type Helper = BufReader<russh::ChannelStream<Msg>>;

/// El ayudante de una sesión de root.
pub(super) enum Keeper {
    /// sudo no pide contraseña: uno nuevo para cada copia.
    Each(SshHandle),
    /// Con contraseña, el que se lanzó con ella: sirve mientras dure para
    /// todos los ficheros que se guarden con la sesión.
    One(Mutex<Option<Box<Helper>>>),
}

impl Keeper {
    /// Para cuando sudo no pide contraseña: hasta que se guarde algo no se
    /// lanza nada.
    pub(super) fn free(handle: &SshHandle) -> Self {
        Self::Each(handle.clone())
    }

    /// Con contraseña hay que lanzarlo ya: es lo último que se hace con ella
    /// antes de olvidarla. Que no se pueda no estropea nada.
    pub(super) async fn with_password(handle: &SshHandle, password: &str) -> Self {
        let helper = launch(handle, Some(password)).await.ok();
        Self::One(Mutex::new(helper.map(Box::new)))
    }

    /// Copia los atributos de `from` a `to`, que ya tiene que existir. También
    /// el dueño y los permisos.
    async fn copy(&self, from: &str, to: &str) -> Kept {
        if from.contains('\n') || to.contains('\n') {
            return Kept::Nothing(tr("su ruta lleva un salto de línea").to_string());
        }
        // (Que termine sin contestar es, por ejemplo, que sudo no deja usar
        // `sh`.)
        let asked = async |helper: &mut Helper| {
            let answer = tokio::time::timeout(TIMEOUT, ask(helper, from, to)).await;
            answer.ok()?.ok()
        };
        let kept = match self {
            Self::Each(handle) => match launch(handle, None).await {
                Ok(mut helper) => asked(&mut helper).await,
                Err(_) => None,
            },
            Self::One(slot) => {
                let mut slot = slot.lock().await;
                let kept = match slot.as_deref_mut() {
                    Some(helper) => asked(helper).await,
                    None => None,
                };
                // Al que no contesta no se le vuelve a esperar.
                if kept.is_none() {
                    *slot = None;
                }
                kept
            }
        };
        kept.unwrap_or_else(|| Kept::Nothing(tr("no se ha podido lanzar la copia").to_string()))
    }
}

/// Lanza el ayudante. No espera a ver si sudo quiere: eso se nota al usarlo.
async fn launch(handle: &SshHandle, password: Option<&str>) -> Result<Helper> {
    let open = async {
        let channel = handle.channel_open_session().await?;
        channel.exec(true, launch_line(password.is_some())).await?;
        let mut helper = BufReader::new(channel.into_stream());
        if let Some(password) = password {
            helper.write_all(password.as_bytes()).await?;
            helper.write_all(b"\n").await?;
            helper.flush().await?;
        }
        anyhow::Ok(helper)
    };
    tokio::time::timeout(TIMEOUT, open)
        .await
        .context("el ayudante no arranca")?
}

/// Le pasa una pareja de rutas y espera lo que diga.
async fn ask<S>(helper: &mut BufReader<S>, from: &str, to: &str) -> std::io::Result<Kept>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    helper
        .write_all(format!("{MARK}\n{from}\n{to}\n").as_bytes())
        .await?;
    helper.flush().await?;
    let mut said = String::new();
    loop {
        let mut line = vec![];
        let read = (&mut *helper)
            .take(MAX_LINE)
            .read_until(b'\n', &mut line)
            .await?;
        if read == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        let line = String::from_utf8_lossy(&line);
        let line = line.trim();
        if let Some(code) = line.strip_prefix("fin ") {
            return Ok(match (code, said.is_empty()) {
                ("0", true) => Kept::All,
                ("0", false) => Kept::Most(said),
                _ => Kept::Nothing(said),
            });
        }
        // (Con lo primero que diga basta para saber qué ha pasado.)
        if said.is_empty() {
            said = shown(line, 200);
        }
    }
}

/// En la carpeta de ese fichero, y en todas las que la contienen, solo escribe
/// root: nadie puede cambiar lo que hay en ellas mientras se trabaja con rutas.
async fn only_root_writes(sftp: &SftpSession, file: &str) -> bool {
    let mut dir = file.to_string();
    loop {
        dir = parent_remote(&dir);
        // (Sin seguir enlaces: la ruta es la de verdad, sin ninguno.)
        let safe = sftp.symlink_metadata(dir.as_str()).await.is_ok_and(|dir| {
            dir.file_type().is_dir()
                && dir.uid == Some(0)
                && dir.permissions.is_some_and(|mode| mode & 0o022 == 0)
        });
        if !safe || dir == "/" {
            return safe;
        }
    }
}

/// El equipo usa SELinux.
async fn selinux(sftp: &SftpSession) -> bool {
    sftp.metadata("/sys/fs/selinux/enforce").await.is_ok()
}

/// Le pone al fichero nuevo (`to`) los atributos del que va a sustituir.
/// Devuelve lo que haya que contar si alguno se pierde.
///
/// Se hace antes de escribir en él: sea como sea el `cp` del equipo, el
/// contenido lo pone después quien guarda.
pub(crate) async fn keep(root: &RootSession, from: &str, to: &str) -> Option<String> {
    let kept = if only_root_writes(&root.sftp, from).await {
        root.keeper().copy(from, to).await
    } else {
        Kept::Nothing(tr("en su carpeta no escribe solo root").to_string())
    };
    let selinux = match kept {
        Kept::All => return None,
        _ => selinux(&root.sftp).await,
    };
    lost_text(kept, selinux)
}

/// Qué se dice de lo que no se ha conservado. Con SELinux, siempre: no saberlo
/// puede costar un servicio parado. Sin él solo si el fichero llevaba algo; no
/// haber podido mirarlo no es una noticia en cada guardado.
fn lost_text(kept: Kept, selinux: bool) -> Option<String> {
    match kept {
        Kept::All => None,
        Kept::Most(why) | Kept::Nothing(why) if selinux => Some(trf!(
            "Guardado, pero puede haber perdido su contexto de SELinux ({why}). Si un servicio \
             deja de leerlo, «restorecon» se lo devuelve.",
            why
        )),
        Kept::Most(why) => Some(trf!(
            "Guardado, pero sin alguno de sus atributos extendidos: {why}",
            why
        )),
        Kept::Nothing(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Solo hay palabras nuestras, y las rutas no aparecen: se leen de la
    /// entrada. Las comillas simples son las que separan los argumentos.
    #[test]
    fn the_helper_is_launched_with_a_fixed_line() {
        for (line, options) in [(launch_line(false), "-n"), (launch_line(true), "-k -S")] {
            assert!(
                line.contains(&format!("exec sudo {options} -- sh -c")),
                "{line}"
            );
            assert_eq!(line.matches('\'').count(), 4, "{line}");
            assert!(!line.contains(['\\', '`', '!', '\n']), "{line}");
            assert!(line.ends_with(&format!("' sh '{SCRIPT}'")), "{line}");
        }
        assert!(!SCRIPT.contains('\''));
        assert!(SCRIPT.contains("-- \"$from\" \"$to\""), "{SCRIPT}");
    }

    /// Lo que hace el guion si sudo no llega a pedir la contraseña que se le
    /// manda: la encuentra él en su entrada, y no puede dársela a `cp`.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_password_that_sudo_does_not_read_never_reaches_cp() {
        use std::os::unix::fs::PermissionsExt;
        const PASSWORD: &str = "clave que sudo no ha leído";
        // Un `cp` que apunta con qué se le llama.
        let dir = tempfile::tempdir().unwrap();
        let (cp, log) = (dir.path().join("cp"), dir.path().join("cp.log"));
        let write = "#!/bin/sh\nprintf '[%s]' \"$@\" >> \"$CP_LOG\"\n";
        std::fs::write(&cp, write).unwrap();
        std::fs::set_permissions(&cp, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = std::env::var("PATH").unwrap_or_default();
        // (Entrada y salida, por el mismo par de extremos, como en un canal.)
        let (ours, its) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut shell = std::process::Command::new("sh")
            .args(["-c", SCRIPT])
            .env("PATH", format!("{}:{path}", dir.path().display()))
            .env("CP_LOG", &log)
            .stdin(std::os::fd::OwnedFd::from(its.try_clone().unwrap()))
            .stdout(std::os::fd::OwnedFd::from(its))
            .spawn()
            .unwrap();
        ours.set_nonblocking(true).unwrap();
        let ours = tokio::net::UnixStream::from_std(ours).unwrap();
        let mut helper = BufReader::new(ours);
        helper
            .write_all(format!("{PASSWORD}\n").as_bytes())
            .await
            .unwrap();
        // Y las parejas de detrás no se descolocan, una tras otra.
        let mut expected = String::new();
        for (from, to) in [
            ("/etc/uno", "/etc/.uno.nuevo"),
            ("/etc/dos $(id)", "/etc/2"),
        ] {
            let answer = tokio::time::timeout(TIMEOUT, ask(&mut helper, from, to)).await;
            assert_eq!(answer.expect("no contesta").unwrap(), Kept::All);
            expected += &format!(
                "[--attributes-only][--preserve=all][--no-preserve=timestamps][--][{from}][{to}]"
            );
        }
        assert_eq!(std::fs::read_to_string(&log).unwrap(), expected);
        // Sin nadie al otro lado, termina.
        drop(helper);
        assert!(shell.wait().unwrap().code().is_some());
    }

    #[test]
    fn what_is_lost_is_told_only_when_it_matters() {
        let most = || Kept::Most("cp: no se pudo".into());
        let nothing = || Kept::Nothing("no se ha podido lanzar la copia".into());
        assert_eq!(lost_text(Kept::All, true), None);
        assert_eq!(lost_text(nothing(), false), None);
        for kept in [most(), nothing()] {
            let text = lost_text(kept, true).unwrap();
            assert!(text.contains("SELinux") && text.contains("no se"), "{text}");
        }
        let text = lost_text(most(), false).unwrap();
        assert!(text.contains("cp: no se pudo") && !text.contains("SELinux"));
    }
}
