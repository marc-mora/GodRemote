//! Copiar de un servidor a otro sin bajarlo antes: se lee del origen y se
//! escribe en el destino a la vez, en flujo, pasando por este equipo.
//!
//! Los dos lados son cualquier [`RemoteFs`]: SFTP o FTP, en cualquier
//! combinación. El destino es el sistema de ficheros que presta otra tarea
//! (el otro panel del explorador: [`RemoteTarget::Fs`]), la conexión SSH de
//! otra pestaña o un equipo al que se conecta para la copia.
//!
//! Va por la cola de transferencias de la pestaña de origen, con su
//! progreso, su cancelación y sus preguntas cuando el destino ya existe
//! (sustituir, omitir o reanudar). A diferencia de una descarga, un fichero
//! que falla (sin permiso en el destino, un nombre que no vale) no detiene
//! la copia: se anota y se sigue con el resto.
//!
//! Los nombres llegan del servidor de origen, así que no se fían: un nombre
//! que no sea un componente normal (`..`, con `/` o `\`, que no era UTF-8)
//! no se copia, y en el destino no se atraviesan enlaces simbólicos (una
//! carpeta o un fichero del destino que sea un enlace no se escribe).

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use russh::Disconnect;
use russh_sftp::client::SftpSession;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::oneshot;

use super::fs::{AnyFs, RemoteFs, SftpFs};
use super::{CHUNK, ConflictChoice, SftpEvent, Transfer, join_remote, open_session};
use crate::i18n::tr;
use crate::ssh::{Endpoint, Prompter, SshHandle};
use crate::trf;
use std::sync::atomic::Ordering;

/// Niveles de carpetas que se copian como mucho. Si origen y destino son el
/// mismo servidor y el destino está dentro de lo que se copia, cada carpeta
/// copiada aparecería otra vez en el origen: así no se sigue para siempre.
const MAX_DEPTH: usize = 64;

/// Adónde se copia.
pub enum RemoteTarget {
    /// La conexión de otra pestaña abierta (la entrega su tarea con
    /// [`super::SftpCmd::Share`]).
    Shared(oneshot::Receiver<SshHandle>),
    /// Un equipo guardado: se conecta para la copia y se desconecta al
    /// acabar.
    Connect(Box<Endpoint>),
    /// El sistema de ficheros de otra tarea del explorador (el otro panel),
    /// SFTP o FTP: lo entrega con [`super::SftpCmd::ShareFs`].
    Fs(oneshot::Receiver<AnyFs>),
}

/// `true` si el nombre se puede crear tal cual dentro de la carpeta de
/// destino. Más estricto que [`super::safe_component`]: los dos lados son
/// servidores, y en uno con Windows la barra invertida separa carpetas.
fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0'])
        // Un nombre que no era UTF-8 llega cambiado: no es el del origen.
        && !name.contains(char::REPLACEMENT_CHARACTER)
}

/// Último tramo de una ruta remota.
fn base_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

fn invalid_name(name: &str) -> anyhow::Error {
    anyhow!(
        "{}",
        trf!(
            "Nombre que no se puede copiar: {name}",
            name = format!("{name:?}")
        )
    )
}

/// Una copia en marcha: el servidor de origen (el de la tarea que la hace)
/// y lo que hace falta para avisar.
pub(super) struct Copier<'a, S> {
    pub source: &'a S,
    /// Cómo se nombra el destino en las preguntas.
    pub host: &'a str,
    pub t: &'a Transfer,
}

/// El destino ya conectado y lo que hay que cerrar al acabar.
struct Dest {
    fs: AnyFs,
    /// Sesión SFTP abierta solo para la copia.
    session: Option<Arc<SftpSession>>,
    /// Conexión abierta solo para la copia.
    owned: Option<SshHandle>,
}

impl Dest {
    async fn close(self) {
        if let Some(session) = self.session {
            let _ = session.close().await;
        }
        if let Some(handle) = self.owned {
            let _ = handle.disconnect(Disconnect::ByApplication, "", "es").await;
        }
    }
}

/// Lo que se usa a la vez de los dos lados.
struct Sides<'a, S> {
    copy: &'a Copier<'a, S>,
    dest: &'a AnyFs,
}

impl<S: RemoteFs> Copier<'_, S> {
    /// Copia `sources` dentro de `dest_dir` en el destino. `prompter` hace
    /// falta para conectar a un equipo ([`RemoteTarget::Connect`]).
    pub async fn run(
        &self,
        sources: &[String],
        target: RemoteTarget,
        dest_dir: &str,
        prompter: Option<&Prompter>,
    ) -> Result<()> {
        let dest = self.connect(target, prompter).await?;
        let sides = Sides {
            copy: self,
            dest: &dest.fs,
        };
        let result = sides.all(sources, dest_dir).await;
        dest.close().await;
        result
    }

    /// El destino: el sistema de ficheros prestado, o SFTP sobre la conexión
    /// de otra pestaña o sobre una nueva.
    async fn connect(&self, target: RemoteTarget, prompter: Option<&Prompter>) -> Result<Dest> {
        let (handle, owned) = match target {
            RemoteTarget::Fs(fs) => {
                let fs = tokio::time::timeout(Duration::from_secs(10), fs)
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .filter(|fs| !fs.is_closed())
                    .ok_or_else(|| anyhow!("{}", tr("El otro panel ya no está conectado")))?;
                return Ok(Dest {
                    fs,
                    session: None,
                    owned: None,
                });
            }
            RemoteTarget::Shared(handle) => {
                let handle = tokio::time::timeout(Duration::from_secs(10), handle)
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .filter(|h| !h.is_closed())
                    .ok_or_else(|| {
                        anyhow!("{}", tr("La pestaña de destino ya no está conectada"))
                    })?;
                (handle, false)
            }
            RemoteTarget::Connect(endpoint) => {
                let Some(prompter) = prompter else {
                    bail!("{}", tr("Esta conexión no lo admite (no es SFTP)"));
                };
                let t = self.t;
                let status = move |text: String| t.progress(0, &text, true);
                let connect = crate::ssh::connect_endpoint(&endpoint, prompter, &status);
                let connected = tokio::select! {
                    connected = connect => connected.with_context(|| {
                        trf!("No se pudo conectar con {host}", host = self.host)
                    })?,
                    // Mientras pregunta una contraseña, también se puede cancelar.
                    _ = t.cancelled() => bail!("{}", tr("Cancelado")),
                };
                if !connected.to_save.is_empty() {
                    (t.emit)(SftpEvent::SaveSecrets(connected.to_save));
                }
                (connected.handle, true)
            }
        };
        match open_session(&handle).await {
            Ok(session) => {
                let session = Arc::new(session);
                Ok(Dest {
                    fs: AnyFs::Sftp(Arc::new(SftpFs {
                        sftp: session.clone(),
                        handle: Some(handle.clone()),
                    })),
                    session: Some(session),
                    owned: owned.then_some(handle),
                })
            }
            Err(e) => {
                if owned {
                    let _ = handle.disconnect(Disconnect::ByApplication, "", "es").await;
                }
                Err(e)
            }
        }
    }
}

impl<S: RemoteFs> Sides<'_, S> {
    fn t(&self) -> &Transfer {
        self.copy.t
    }

    /// Lo que ha fallado con un fichero: se anota y se sigue, salvo que se
    /// haya cancelado o que se haya perdido una de las dos conexiones (todo
    /// lo demás fallaría igual).
    fn step(&self, path: &str, result: Result<()>) -> Result<()> {
        let Err(error) = result else {
            return Ok(());
        };
        self.t().check()?;
        if self.copy.source.is_closed() || self.dest.is_closed() {
            return Err(error.context(tr("se ha perdido la conexión")));
        }
        self.t().fail(path, &error);
        Ok(())
    }

    /// La carpeta de destino, ya resuelta (con `~` expandido) y comprobada.
    async fn root(&self, dir: &str) -> Result<String> {
        let dir = dir.trim();
        let path = match dir.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                let home = self.dest.canonicalize(".").await?;
                format!("{}{rest}", home.trim_end_matches('/'))
            }
            _ => dir.to_string(),
        };
        if path.is_empty() {
            bail!("{}", tr("Falta la carpeta de destino"));
        }
        let missing = || trf!("La carpeta de destino {path} no existe", path);
        // (Hay servidores que resuelven una ruta aunque no exista.)
        let canonical = self
            .dest
            .canonicalize(path.as_str())
            .await
            .with_context(missing)?;
        let meta = self
            .dest
            .metadata(canonical.as_str())
            .await
            .with_context(missing)?;
        if !meta.is_dir() {
            bail!("{}", trf!("{path} no es una carpeta", path = canonical));
        }
        Ok(canonical)
    }

    async fn all(&self, sources: &[String], dest_dir: &str) -> Result<()> {
        let t = self.t();
        let root = self.root(dest_dir).await?;
        // Conectado: en lugar del último mensaje de la conexión, adónde va.
        t.progress(0, &format!("{}:{root}", self.copy.host), true);
        if sources.len() > 1 {
            t.multiple.store(true, Ordering::Relaxed);
        }
        for source in sources {
            t.check()?;
            let name = base_name(source);
            if !name_ok(name) {
                self.step(source, Err(invalid_name(name)))?;
                continue;
            }
            let target = join_remote(&root, name);
            // Lo elegido a mano se sigue si es un enlace (como al
            // descargar); lo de dentro de una carpeta, no.
            let meta = match self.copy.source.metadata(source.as_str()).await {
                Ok(meta) => meta,
                Err(e) => {
                    self.step(source, Err(e))?;
                    continue;
                }
            };
            if meta.is_dir() {
                t.multiple.store(true, Ordering::Relaxed);
                self.tree(source, &target).await?;
            } else if meta.is_file() {
                let size = meta.size.unwrap_or(0);
                let result = self.file(source, &target, size).await;
                self.step(source, result)?;
            } else {
                let error = anyhow!("{}", tr("no es un fichero normal ni una carpeta"));
                self.step(source, Err(error))?;
            }
        }
        Ok(())
    }

    /// Comprueba que `path` es una carpeta de verdad en el destino (no un
    /// enlace) o la crea.
    async fn dest_dir(&self, path: &str) -> Result<()> {
        match self.dest.symlink_metadata(path).await {
            Ok(meta) if meta.is_dir() => Ok(()),
            Ok(_) => bail!(
                "{}",
                trf!("{path} no es una carpeta (no se siguen enlaces)", path)
            ),
            Err(_) => self
                .dest
                .create_dir(path)
                .await
                .with_context(|| trf!("creando {path}", path)),
        }
    }

    /// Copia una carpeta con todo lo que contiene. Los enlaces simbólicos y
    /// los ficheros especiales de dentro no se copian (como al descargar).
    async fn tree(&self, source: &str, target: &str) -> Result<()> {
        let t = self.t();
        let mut stack = vec![(source.to_string(), target.to_string(), 0)];
        while let Some((sdir, ddir, depth)) = stack.pop() {
            t.check()?;
            if let Err(e) = self.dest_dir(&ddir).await {
                // Sin carpeta en el destino no se puede copiar nada de ella.
                self.step(&sdir, Err(e))?;
                continue;
            }
            let entries = match self.copy.source.read_dir(sdir.as_str()).await {
                Ok(entries) => entries,
                Err(e) => {
                    let error = e.context(trf!("listando {path}", path = sdir));
                    self.step(&sdir, Err(error))?;
                    continue;
                }
            };
            for entry in entries {
                let name = entry.name;
                if name == "." || name == ".." {
                    continue;
                }
                let schild = join_remote(&sdir, &name);
                if !name_ok(&name) {
                    self.step(&schild, Err(invalid_name(&name)))?;
                    continue;
                }
                let dchild = join_remote(&ddir, &name);
                // El tipo es el del propio enlace, no el de su destino.
                if entry.meta.is_dir() {
                    if depth >= MAX_DEPTH {
                        let error = anyhow!(
                            "{}",
                            trf!(
                                "Más de {max} niveles de carpetas: no se copia lo de dentro",
                                max = MAX_DEPTH
                            )
                        );
                        self.step(&schild, Err(error))?;
                        continue;
                    }
                    stack.push((schild, dchild, depth + 1));
                } else if entry.meta.is_file() {
                    let size = entry.meta.size.unwrap_or(0);
                    let result = self.file(&schild, &dchild, size).await;
                    self.step(&schild, result)?;
                }
            }
        }
        Ok(())
    }

    /// Copia un fichero; si el destino ya existe, antes se decide qué hacer.
    async fn file(&self, source: &str, target: &str, size: u64) -> Result<()> {
        let t = self.t();
        let mut resume = false;
        if let Ok(meta) = self.dest.symlink_metadata(target).await {
            if meta.is_dir() {
                bail!("{}", tr("en el destino ya hay una carpeta con ese nombre"));
            }
            if meta.is_symlink() {
                bail!(
                    "{}",
                    tr("en el destino es un enlace simbólico: no se sigue")
                );
            }
            if !meta.is_file() {
                bail!("{}", tr("en el destino es un fichero especial"));
            }
            let shown = format!("{}:{target}", self.copy.host);
            match t.resolve(true, shown, size, meta.size.unwrap_or(0)).await? {
                ConflictChoice::Skip => {
                    t.count(|s| s.skipped += 1);
                    return Ok(());
                }
                ConflictChoice::Replace => {}
                ConflictChoice::Resume => resume = true,
            }
        }
        t.add_total(size);
        self.stream(source, target, resume)
            .await
            .with_context(|| trf!("copiando a {path}", path = target))
    }

    /// Pasa el contenido de un fichero del origen al destino. Con `resume`
    /// no se trunca el destino: se sigue desde el tamaño que ya tiene.
    async fn stream(&self, source: &str, target: &str, resume: bool) -> Result<()> {
        let t = self.t();
        let (from, to) = (self.copy.source, self.dest);
        let (mut src, mut dst) = if resume {
            let offset = to.metadata(target).await?.size.unwrap_or(0);
            if from
                .metadata(source)
                .await?
                .size
                .is_some_and(|size| offset > size)
            {
                bail!(
                    "{}",
                    trf!(
                        "No se puede reanudar {path}: ya es mayor que el origen",
                        path = target
                    )
                );
            }
            let src = from.open_read(source, offset).await?;
            let dst = to.append(target, offset).await?;
            t.count(|s| s.resumed += 1);
            t.progress(offset, source, false);
            (src, dst)
        } else {
            let src = from.open_read(source, 0).await?;
            (src, to.create(target).await?)
        };
        let mut buf = vec![0u8; CHUNK];
        let copied = async {
            loop {
                t.check()?;
                let n = src.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                dst.write_all(&buf[..n]).await?;
                t.advance(n as u64, source, false);
            }
            dst.flush().await?;
            anyhow::Ok(())
        }
        .await;
        if copied.is_err() {
            // Cancelada o fallida a medias: se espera a que el destino
            // reciba lo ya enviado y se cierre, para que al avisar de que ha
            // terminado se quede como está (y se pueda reanudar desde ahí).
            drop(src);
            let _ = tokio::time::timeout(Duration::from_secs(10), to.finish_write(dst)).await;
            return copied;
        }
        from.finish_read(src).await?;
        to.finish_write(dst).await?;
        t.advance(0, source, true);
        t.count(|s| s.copied += 1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_cannot_be_copied() {
        for ok in ["informe.pdf", "con espacios.txt", "ñandú", ".oculto", "a:b"] {
            assert!(name_ok(ok), "{ok}");
        }
        for bad in ["", ".", "..", "a/b", "..\\x", "a\0b", "roto\u{fffd}"] {
            assert!(!name_ok(bad), "{bad:?}");
        }
        assert_eq!(base_name("/srv/datos/informe.pdf"), "informe.pdf");
        assert_eq!(base_name("/srv/datos/carpeta/"), "carpeta");
        assert_eq!(base_name("/srv/.."), "..");
        assert_eq!(base_name("suelto"), "suelto");
        assert_eq!(base_name("/"), "");
    }
}
