//! El explorador sobre FTP: [`RemoteFs`] con un pequeño grupo de
//! conexiones de control.
//!
//! En FTP cada transferencia ocupa su conexión de control de principio a
//! fin, así que se abren hasta [`MAX_CONNECTIONS`] (con el mismo usuario y
//! contraseña) para poder seguir navegando mientras se sube o se baja algo.
//! Si el servidor no deja abrir más, se usan las que haya, por turnos.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use zeroize::Zeroizing;

use super::conn::{Control, DataStream, Login, Params, ServerSaid, reply_code, with_arg};
use super::list;
use crate::i18n::tr;
use crate::model::FtpSecurity;
use crate::sftp::fs::{Entry, Kind, Meta, RemoteFs};
use crate::sftp::{Emit, Features, SftpEvent, parent_remote};
use crate::ssh::{Prompter, Route};
use crate::trf;

/// Conexiones de control como mucho con un servidor.
pub const MAX_CONNECTIONS: usize = 3;
/// Una conexión parada más de esto se comprueba (`NOOP`) antes de usarla.
const STALE: Duration = Duration::from_secs(20);
/// Lo que vale el último listado para saber de un fichero suelto.
const LISTING_TTL: Duration = Duration::from_secs(5);

/// Las conexiones con un servidor.
struct Pool {
    params: Params,
    route: Arc<Route>,
    prompter: Prompter,
    user: String,
    password: Zeroizing<String>,
    idle: Mutex<Vec<Control>>,
    permits: Arc<Semaphore>,
    open: AtomicUsize,
}

/// Una conexión prestada; vuelve al grupo al soltarla (salvo que haya
/// quedado rota).
struct Lease {
    conn: Option<Control>,
    pool: Arc<Pool>,
    _permit: OwnedSemaphorePermit,
}

impl Lease {
    fn c(&mut self) -> &mut Control {
        self.conn.as_mut().expect("conexión prestada")
    }

    fn mark_broken(&mut self) {
        if let Some(conn) = &mut self.conn {
            conn.broken = true;
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            let mut idle = self.pool.idle.lock().unwrap_or_else(|e| e.into_inner());
            if conn.broken {
                self.pool.open.fetch_sub(1, Ordering::SeqCst);
                // Si se ha cortado la red, las demás están igual.
                for other in idle.iter_mut() {
                    other.suspect = true;
                }
            } else {
                idle.push(conn);
            }
        }
    }
}

impl Pool {
    /// Abre otra conexión con el usuario y la contraseña que ya valieron.
    async fn connect(&self) -> Result<Control> {
        let status = |_: String| {};
        let (mut conn, _) =
            Control::open(&self.params, self.route.clone(), &self.prompter, &status).await?;
        match conn.login(&self.user, &self.password).await? {
            Login::Done => {}
            Login::Rejected(reply) => return Err(ServerSaid(reply).into()),
        }
        conn.setup().await?;
        Ok(conn)
    }

    async fn lease(self: &Arc<Self>) -> Result<Lease> {
        loop {
            let permit = self
                .permits
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| anyhow!("{}", tr("Conexión FTP cerrada.")))?;
            loop {
                let idle = self.idle.lock().unwrap_or_else(|e| e.into_inner()).pop();
                let Some(mut conn) = idle else {
                    break;
                };
                let trusted = conn.last_used.elapsed() < STALE && !conn.suspect;
                if trusted || conn.noop().await.is_ok() {
                    conn.suspect = false;
                    return Ok(Lease {
                        conn: Some(conn),
                        pool: self.clone(),
                        _permit: permit,
                    });
                }
                // Muerta (el servidor la habrá cerrado por inactividad).
                self.open.fetch_sub(1, Ordering::SeqCst);
            }
            match self.connect().await {
                Ok(conn) => {
                    self.open.fetch_add(1, Ordering::SeqCst);
                    return Ok(Lease {
                        conn: Some(conn),
                        pool: self.clone(),
                        _permit: permit,
                    });
                }
                Err(e) if self.open.load(Ordering::SeqCst) > 0 => {
                    // El servidor no deja abrir más: con las que hay, por
                    // turnos (una plaza menos desde ahora).
                    super::trace!("no se abre otra conexión ({e:#}): se esperará a las abiertas");
                    permit.forget();
                }
                Err(e) => return Err(e),
            }
        }
    }
}

/// Lectura de un fichero (`RETR`).
pub struct FtpReader {
    lease: Lease,
    data: Option<DataStream>,
    finished: bool,
}

/// Escritura de un fichero (`STOR`/`APPE`).
pub struct FtpWriter {
    lease: Lease,
    data: Option<DataStream>,
    finished: bool,
}

impl Drop for FtpReader {
    fn drop(&mut self) {
        // A medias (cancelada o con error): no se sabe en qué punto se
        // quedó el servidor; la conexión no se reutiliza.
        if !self.finished {
            self.lease.mark_broken();
        }
    }
}

impl Drop for FtpWriter {
    fn drop(&mut self) {
        if !self.finished {
            self.lease.mark_broken();
        }
    }
}

impl AsyncRead for FtpReader {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match &mut self.get_mut().data {
            Some(data) => std::pin::Pin::new(data).poll_read(cx, buf),
            None => std::task::Poll::Ready(Ok(())),
        }
    }
}

impl AsyncWrite for FtpWriter {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        match &mut self.get_mut().data {
            Some(data) => std::pin::Pin::new(data).poll_write(cx, buf),
            None => {
                std::task::Poll::Ready(Err(std::io::Error::from(std::io::ErrorKind::NotConnected)))
            }
        }
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match &mut self.get_mut().data {
            Some(data) => std::pin::Pin::new(data).poll_flush(cx),
            None => std::task::Poll::Ready(Ok(())),
        }
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        // El cierre de verdad es `finish_write`.
        std::task::Poll::Ready(Ok(()))
    }
}

/// Último listado leído, para saber de un fichero sin volver a pedirlo.
struct Cached {
    dir: String,
    at: Instant,
    entries: Arc<Vec<Entry>>,
}

/// El sistema de ficheros de una pestaña FTP.
pub struct FtpFs {
    pool: Arc<Pool>,
    home: String,
    feats: super::conn::Feats,
    /// Se puede cambiar permisos (hasta que el servidor diga que no).
    chmod: AtomicBool,
    features: Features,
    emit: Emit,
    cache: Mutex<Option<Cached>>,
}

/// Lo que se necesita para crear el sistema de ficheros de una pestaña a
/// partir de su primera conexión, ya dentro.
pub(super) struct Opened {
    pub params: Params,
    pub route: Arc<Route>,
    pub prompter: Prompter,
    pub user: String,
    pub password: Zeroizing<String>,
    pub first: Control,
    pub emit: Emit,
}

impl FtpFs {
    pub(super) fn new(opened: Opened) -> Self {
        let Opened {
            params,
            route,
            prompter,
            user,
            password,
            first,
            emit,
        } = opened;
        let features = Features {
            protocol: if params.security == FtpSecurity::Plain {
                "FTP"
            } else {
                "FTPS"
            },
            ssh: false,
            chmod: true,
        };
        let (home, feats) = (first.home.clone(), first.feats);
        let pool = Arc::new(Pool {
            params,
            route,
            prompter,
            user,
            password,
            idle: Mutex::new(vec![first]),
            permits: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
            open: AtomicUsize::new(1),
        });
        Self {
            pool,
            home,
            feats,
            chmod: AtomicBool::new(true),
            features,
            emit,
            cache: Mutex::new(None),
        }
    }

    pub fn features(&self) -> Features {
        Features {
            chmod: self.chmod.load(Ordering::Relaxed),
            ..self.features
        }
    }

    /// Se despide de las conexiones que queden.
    pub async fn close(&self) {
        let idle = std::mem::take(&mut *self.pool.idle.lock().unwrap_or_else(|e| e.into_inner()));
        for conn in idle {
            conn.quit().await;
        }
    }

    /// Lo que se ha cambiado deja viejo el último listado.
    fn changed(&self) {
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    async fn listing(&self, dir: &str) -> Result<Arc<Vec<Entry>>> {
        let mut lease = self.pool.lease().await?;
        let c = lease.c();
        c.cwd(dir).await?;
        let data = if c.feats.mlsd {
            c.read_listing("MLSD").await?
        } else {
            // `-a` enseña también los ocultos; no todos los servidores lo
            // entienden.
            match c.read_listing("LIST -a").await {
                Err(e) if reply_code(&e).is_some_and(|code| code / 100 == 5) => {
                    c.read_listing("LIST").await?
                }
                other => other?,
            }
        };
        drop(lease);
        let now = chrono::Utc::now().timestamp();
        let entries = Arc::new(list::parse_listing(&data, self.feats.mlsd, now));
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = Some(Cached {
            dir: dir.to_string(),
            at: Instant::now(),
            entries: entries.clone(),
        });
        Ok(entries)
    }

    /// El listado de `dir`, reciente si lo hay.
    async fn cached_listing(&self, dir: &str) -> Result<Arc<Vec<Entry>>> {
        {
            let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(cached) = &*cache
                && cached.dir == dir
                && cached.at.elapsed() < LISTING_TTL
            {
                return Ok(cached.entries.clone());
            }
        }
        self.listing(dir).await
    }

    /// Una orden suelta que debe terminar bien.
    async fn simple(&self, command: &str, arg: &str) -> Result<()> {
        let mut lease = self.pool.lease().await?;
        lease.c().expect_ok(&with_arg(command, arg)?).await?;
        Ok(())
    }

    async fn mdtm(&self, path: &str) -> Result<Option<u32>> {
        let mut lease = self.pool.lease().await?;
        let reply = lease.c().cmd(&with_arg("MDTM", path)?).await?;
        Ok((reply.code == 213)
            .then(|| list::parse_timestamp(reply.first()))
            .flatten())
    }

    /// Pone la fecha de modificación, si el servidor sabe (`MFMT`, o
    /// `MDTM` con fecha, como vsftpd).
    async fn set_mtime(&self, path: &str, mtime: u32) -> Result<()> {
        let Some(stamp) = list::format_timestamp(mtime) else {
            return Ok(());
        };
        let command = if self.feats.mfmt {
            "MFMT"
        } else if self.feats.mdtm {
            "MDTM"
        } else {
            return Ok(());
        };
        let mut lease = self.pool.lease().await?;
        let line = with_arg(&format!("{command} {stamp}"), path)?;
        let reply = lease.c().cmd(&line).await?;
        super::trace!("{command} {path}: {}", reply.quote());
        Ok(())
    }
}

impl RemoteFs for FtpFs {
    type Reader = FtpReader;
    type Writer = FtpWriter;

    fn share(self: &Arc<Self>) -> crate::sftp::fs::AnyFs {
        crate::sftp::fs::AnyFs::Ftp(self.clone())
    }

    fn watched(&self) -> bool {
        false
    }

    async fn canonicalize(&self, path: &str) -> Result<String> {
        if path == "." {
            return Ok(self.home.clone());
        }
        let mut lease = self.pool.lease().await?;
        let c = lease.c();
        c.cwd(path).await?;
        c.pwd().await
    }

    async fn read_dir(&self, path: &str) -> Result<Vec<Entry>> {
        Ok(self.listing(path).await?.as_ref().clone())
    }

    async fn metadata(&self, path: &str) -> Result<Meta> {
        if path == "/" {
            return Ok(dir_meta());
        }
        if self.feats.mlsd {
            let mut lease = self.pool.lease().await?;
            let reply = lease.c().cmd(&with_arg("MLST", path)?).await?;
            if !reply.is_ok() {
                return Err(ServerSaid(reply).into());
            }
            return list::parse_mlst(&reply)
                .ok_or_else(|| anyhow!("{}", tr("Respuesta de MLST no válida")));
        }
        if !self.feats.size {
            return self.symlink_metadata(path).await;
        }
        // Un fichero tiene tamaño; si no lo tiene, quizá sea una carpeta.
        let mut lease = self.pool.lease().await?;
        let c = lease.c();
        let size = c.cmd(&with_arg("SIZE", path)?).await?;
        if size.code == 213 {
            let bytes = size.first().trim().parse::<u64>().ok();
            return Ok(Meta {
                kind: Kind::File,
                size: bytes,
                mtime: None,
                permissions: None,
                exact_mtime: false,
            });
        }
        match c.cwd(path).await {
            Ok(()) => Ok(dir_meta()),
            Err(_) => Err(ServerSaid(size).into()),
        }
    }

    async fn symlink_metadata(&self, path: &str) -> Result<Meta> {
        let path = path.trim_end_matches('/');
        if path.is_empty() {
            return Ok(dir_meta());
        }
        let (dir, name) = (parent_remote(path), path.rsplit('/').next().unwrap_or(path));
        let entries = self.cached_listing(&dir).await?;
        let Some(entry) = entries.iter().find(|e| e.name == name) else {
            bail!("{}", trf!("No existe: {path}", path));
        };
        let mut meta = entry.meta;
        if meta.is_file()
            && !meta.exact_mtime
            && let Ok(Some(exact)) = self.mdtm(path).await
        {
            meta.mtime = Some(exact);
            meta.exact_mtime = true;
        }
        Ok(meta)
    }

    async fn create_dir(&self, path: &str) -> Result<()> {
        self.changed();
        self.simple("MKD", path).await
    }

    async fn remove_file(&self, path: &str) -> Result<()> {
        self.changed();
        self.simple("DELE", path).await
    }

    async fn remove_dir(&self, path: &str) -> Result<()> {
        self.changed();
        self.simple("RMD", path).await
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.changed();
        let mut lease = self.pool.lease().await?;
        let c = lease.c();
        let reply = c.cmd(&with_arg("RNFR", from)?).await?;
        if reply.code != 350 {
            return Err(ServerSaid(reply).into());
        }
        c.expect_ok(&with_arg("RNTO", to)?).await?;
        Ok(())
    }

    async fn rename_over(&self, from: &str, to: &str) -> Result<()> {
        // En casi todos los servidores RNTO ya sustituye el destino.
        if self.rename(from, to).await.is_ok() {
            return Ok(());
        }
        let _ = self.remove_file(to).await;
        self.rename(from, to).await
    }

    async fn set_permissions(&self, path: &str, mode: u32) -> Result<()> {
        if !self.chmod.load(Ordering::Relaxed) {
            bail!(
                "{}",
                tr("El servidor no deja cambiar permisos (SITE CHMOD)")
            );
        }
        self.changed();
        let mut lease = self.pool.lease().await?;
        let line = with_arg(&format!("SITE CHMOD {:o}", mode & 0o7777), path)?;
        let reply = lease.c().cmd(&line).await?;
        if reply.is_ok() {
            return Ok(());
        }
        // 500/502/504: la orden no existe o no está activada (el 550 es
        // de ese fichero).
        if matches!(reply.code, 500 | 502 | 504) {
            self.chmod.store(false, Ordering::Relaxed);
            (self.emit)(SftpEvent::Features(self.features()));
            return Err(anyhow!(ServerSaid(reply))
                .context(tr("El servidor no deja cambiar permisos (SITE CHMOD)")));
        }
        Err(ServerSaid(reply).into())
    }

    async fn set_attrs(
        &self,
        path: &str,
        permissions: Option<u32>,
        mtime: Option<u32>,
    ) -> Result<()> {
        if let Some(mode) = permissions
            && self.chmod.load(Ordering::Relaxed)
        {
            let _ = self.set_permissions(path, mode).await;
        }
        if let Some(mtime) = mtime {
            self.changed();
            let _ = self.set_mtime(path, mtime).await;
        }
        Ok(())
    }

    async fn open_read(&self, path: &str, offset: u64) -> Result<FtpReader> {
        let mut lease = self.pool.lease().await?;
        let c = lease.c();
        if offset > 0 {
            let reply = c.cmd(&format!("REST {offset}")).await?;
            if reply.code != 350 {
                return Err(anyhow!(ServerSaid(reply))
                    .context(tr("El servidor no deja reanudar la descarga (REST)")));
            }
        }
        let data = c.open_data(&with_arg("RETR", path)?).await?;
        Ok(FtpReader {
            lease,
            data: data.stream,
            finished: false,
        })
    }

    async fn finish_read(&self, mut reader: FtpReader) -> Result<()> {
        let Some(data) = reader.data.take() else {
            reader.finished = true;
            return Ok(());
        };
        drop(data);
        let result = reader.lease.c().finish().await;
        reader.finished = result.is_ok();
        result
    }

    async fn create(&self, path: &str) -> Result<FtpWriter> {
        self.changed();
        let mut lease = self.pool.lease().await?;
        let data = lease.c().open_data(&with_arg("STOR", path)?).await?;
        Ok(FtpWriter {
            lease,
            data: data.stream,
            finished: false,
        })
    }

    async fn append(&self, path: &str, offset: u64) -> Result<FtpWriter> {
        // `offset` es el tamaño que ya tiene: se añade al final.
        let _ = offset;
        self.changed();
        let mut lease = self.pool.lease().await?;
        let data = lease.c().open_data(&with_arg("APPE", path)?).await?;
        Ok(FtpWriter {
            lease,
            data: data.stream,
            finished: false,
        })
    }

    async fn finish_write(&self, mut writer: FtpWriter) -> Result<()> {
        let data = writer.data.take();
        let result = writer.lease.c().finish_upload(data).await;
        writer.finished = result.is_ok();
        self.changed();
        result
    }

    async fn exact_mtime(&self, path: &str) -> Result<Option<u32>> {
        if !self.feats.mdtm {
            return Ok(None);
        }
        self.mdtm(path).await
    }
}

fn dir_meta() -> Meta {
    Meta {
        kind: Kind::Dir,
        size: None,
        mtime: None,
        permissions: None,
        exact_mtime: false,
    }
}
