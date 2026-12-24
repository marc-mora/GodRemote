//! Los ficheros del servidor que se editan con un programa de este equipo
//! («📝 Editar»): bajar la copia y subir lo que se guarde en ella, sin pisar
//! lo que otro haya cambiado entretanto. Quien vigila la copia es la vista
//! (`crate::ui::sftp_view`).

use std::path::Path;

use anyhow::{Context, Result};
use tokio::io::AsyncReadExt;

use super::fs::RemoteFs;
use super::{CHUNK, Transfer, download_file, reach, refused, told, upload_file};
use crate::trf;

pub use crate::remote_edit::Stamp;

/// Cómo ha ido una subida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saved {
    /// Subido; así ha quedado el del servidor.
    Done(Stamp),
    /// El del servidor ya no es el que se bajó: no se ha tocado. `None` si
    /// ha desaparecido.
    Changed(Option<Stamp>),
}

/// Por qué no se ha podido bajar o subir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub text: String,
    /// Ha sido la conexión y no el servidor: merece la pena repetirlo.
    pub connection: bool,
}

impl Failure {
    pub(super) fn of(error: &anyhow::Error) -> Self {
        Self {
            text: told(error),
            // Lo que falle en este equipo (la copia no se puede leer, el
            // disco está lleno) tampoco se arregla repitiéndolo.
            connection: !refused(error) && error.downcast_ref::<Here>().is_none(),
        }
    }
}

/// Un fallo de este equipo: lo dice quien lo ha provocado.
#[derive(Debug)]
struct Here(String);

impl std::fmt::Display for Here {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Here {}

fn here(what: String, error: std::io::Error) -> anyhow::Error {
    anyhow::Error::new(Here(format!("{what}: {error}")))
}

/// Cómo está el fichero del servidor, o `None` si no está.
async fn stamp<F: RemoteFs>(fs: &F, path: &str) -> Result<Option<Stamp>> {
    let meta = match reach(fs, || fs.metadata(path)).await {
        Ok(meta) => meta,
        Err(e) if missing(&e) => return Ok(None),
        Err(e) => return Err(e),
    };
    // (En FTP la fecha del listado puede ser solo el día: se pide aparte.)
    let mtime = match meta.mtime {
        Some(mtime) if meta.exact_mtime => Some(mtime),
        _ => fs.exact_mtime(path).await?,
    };
    Ok(Some(Stamp {
        size: meta.size.unwrap_or(0),
        mtime,
    }))
}

/// El servidor dice que ese fichero no existe.
fn missing(error: &anyhow::Error) -> bool {
    // (FTP no distingue entre que no esté y que no se pueda leer.)
    #[cfg(feature = "ftp")]
    if crate::ftp::reply_code(error) == Some(550) {
        return true;
    }
    use russh_sftp::client::error::Error as SftpError;
    use russh_sftp::protocol::StatusCode;
    matches!(
        error.downcast_ref(),
        Some(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile
    )
}

/// Baja el fichero (a una carpeta suya, que se crea). La copia se sustituye de
/// una vez, cuando ha llegado entera: una bajada a medias no debe parecer algo
/// que se ha guardado aquí.
pub(super) async fn fetch<F: RemoteFs>(
    fs: &F,
    remote: &str,
    local: &Path,
    t: &Transfer,
) -> Result<Stamp> {
    let folder = local.parent().unwrap_or(local);
    let mut name = local.file_name().unwrap_or_default().to_os_string();
    name.push(".parte");
    let part = local.with_file_name(name);
    let done = async {
        let before = stamp(fs, remote)
            .await?
            .with_context(|| trf!("No existe: {path}", path = remote))?;
        tokio::fs::create_dir_all(folder).await.map_err(|e| {
            Here(trf!(
                "No se pudo crear {path}: {error}",
                path = folder.display(),
                error = e
            ))
        })?;
        download_file(fs, remote, &part, false, t).await?;
        // Un editor que tenga abierta la copia puede no dejar cambiarla por
        // otra (en Windows), pero sí escribir en ella.
        if tokio::fs::rename(&part, local).await.is_err() {
            tokio::fs::copy(&part, local)
                .await
                .map_err(|e| here(trf!("creando {path}", path = local.display()), e))?;
        }
        anyhow::Ok(before)
    }
    .await;
    let _ = tokio::fs::remove_file(&part).await;
    if done.is_err() {
        // (Solo se va si está vacía: si no, es que ya había una copia.)
        let _ = tokio::fs::remove_dir(folder).await;
    }
    done
}

/// Sube la copia si el fichero del servidor sigue como en `expected` (con
/// `None`, esté como esté). `half`: la subida anterior se cortó, así que lo
/// que hay allí puede ser el trozo que dejó.
pub(super) async fn save<F: RemoteFs>(
    fs: &F,
    local: &Path,
    remote: &str,
    expected: Option<Stamp>,
    half: bool,
    t: &Transfer,
) -> Result<Saved> {
    let size = tokio::fs::metadata(local)
        .await
        .map_err(|e| here(trf!("leyendo {path}", path = local.display()), e))?
        .len();
    if let Some(expected) = expected {
        let now = stamp(fs, remote).await?;
        let same = match now {
            Some(now) if now == expected => true,
            // Puede ser nuestro: el trozo que se quedó, o lo mismo que se va a
            // subir (copiado ya desde «Comparar», por ejemplo).
            Some(now) if now.size == size || (half && now.size < size) => {
                begins_with(fs, local, remote).await?
            }
            _ => false,
        };
        if !same {
            return Ok(Saved::Changed(now));
        }
    }
    t.add_total(size);
    upload_file(fs, local, remote, false, t).await?;
    // (Si desaparece justo después, la próxima vez no coincidirá.)
    let after = stamp(fs, remote).await?;
    Ok(Saved::Done(after.unwrap_or(Stamp { size, mtime: None })))
}

/// Lo que hay en el servidor es el principio de la copia de aquí: es nuestro.
async fn begins_with<F: RemoteFs>(fs: &F, local: &Path, remote: &str) -> Result<bool> {
    let mut theirs = fs.open_read(remote, 0).await?;
    let mut ours = tokio::fs::File::open(local)
        .await
        .map_err(|e| here(trf!("leyendo {path}", path = local.display()), e))?;
    let (mut a, mut b) = (vec![0; CHUNK], vec![0; CHUNK]);
    loop {
        let n = theirs.read(&mut a).await?;
        if n == 0 {
            fs.finish_read(theirs).await?;
            return Ok(true);
        }
        if ours.read_exact(&mut b[..n]).await.is_err() || a[..n] != b[..n] {
            return Ok(false);
        }
    }
}
