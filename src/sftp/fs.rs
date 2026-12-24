//! El sistema de ficheros remoto que maneja el explorador, el mismo para
//! SFTP y para FTP: listar, crear, renombrar, borrar, permisos y abrir
//! ficheros para leerlos o escribirlos.
//!
//! Las operaciones del explorador (transferencias recursivas, reanudar,
//! sincronizar, cambiar permisos en una carpeta…) están escritas una sola
//! vez sobre este rasgo, en [`super`]. Lo que es propio de SSH (copiar a
//! otro servidor, sumas con `sha256sum`, el editor integrado) no pasa por
//! aquí: solo lo tiene SFTP.

use std::future::Future;
use std::sync::Arc;

use anyhow::Result;
use russh_sftp::client::SftpSession;
use russh_sftp::client::fs::File;
use russh_sftp::protocol::{FileAttributes, OpenFlags};
use tokio::io::{AsyncRead, AsyncSeekExt, AsyncWrite, AsyncWriteExt};

/// Tipo de una entrada remota (el del propio enlace, si lo es).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    Symlink,
    /// Ficheros especiales (dispositivos, tuberías…) o desconocido.
    Other,
}

/// Lo que se sabe de un fichero o carpeta remotos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Meta {
    pub kind: Kind,
    pub size: Option<u64>,
    /// Fecha de modificación (segundos Unix).
    pub mtime: Option<u32>,
    /// Permisos tal como llegan (pueden llevar los bits del tipo).
    pub permissions: Option<u32>,
    /// La fecha es exacta al segundo. En FTP, la del listado `LIST` no lo
    /// es (minutos, o solo el día): véase [`RemoteFs::exact_mtime`].
    pub exact_mtime: bool,
}

impl Meta {
    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Dir
    }

    pub fn is_file(&self) -> bool {
        self.kind == Kind::File
    }

    pub fn is_symlink(&self) -> bool {
        self.kind == Kind::Symlink
    }

    fn from_sftp(attrs: &FileAttributes) -> Self {
        let file_type = attrs.file_type();
        let kind = if file_type.is_dir() {
            Kind::Dir
        } else if file_type.is_symlink() {
            Kind::Symlink
        } else if file_type.is_file() {
            Kind::File
        } else {
            Kind::Other
        };
        Self {
            kind,
            size: attrs.size,
            mtime: attrs.mtime,
            permissions: attrs.permissions,
            exact_mtime: true,
        }
    }
}

/// Una entrada de una carpeta remota.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// Sin seguir enlaces.
    pub meta: Meta,
}

/// Sistema de ficheros remoto. Las rutas son absolutas (POSIX), salvo
/// [`RemoteFs::canonicalize`], que también admite `.` (la carpeta inicial).
///
/// Los futuros son `Send`: las transferencias corren en tareas propias.
pub trait RemoteFs: Send + Sync + 'static {
    type Reader: AsyncRead + Unpin + Send + 'static;
    type Writer: AsyncWrite + Unpin + Send + 'static;

    /// Ruta absoluta y sin rodeos de una carpeta.
    fn canonicalize(&self, path: &str) -> impl Future<Output = Result<String>> + Send;
    /// Contenido de una carpeta, sin `.` ni `..`.
    fn read_dir(&self, path: &str) -> impl Future<Output = Result<Vec<Entry>>> + Send;
    /// Siguiendo enlaces.
    fn metadata(&self, path: &str) -> impl Future<Output = Result<Meta>> + Send;
    /// Sin seguir enlaces.
    fn symlink_metadata(&self, path: &str) -> impl Future<Output = Result<Meta>> + Send;
    fn create_dir(&self, path: &str) -> impl Future<Output = Result<()>> + Send;
    fn remove_file(&self, path: &str) -> impl Future<Output = Result<()>> + Send;
    fn remove_dir(&self, path: &str) -> impl Future<Output = Result<()>> + Send;
    fn rename(&self, from: &str, to: &str) -> impl Future<Output = Result<()>> + Send;
    /// Renombra sustituyendo el destino si ya existe.
    fn rename_over(&self, from: &str, to: &str) -> impl Future<Output = Result<()>> + Send;
    /// Cambia los permisos (los doce bits de `chmod`).
    fn set_permissions(&self, path: &str, mode: u32) -> impl Future<Output = Result<()>> + Send;
    /// Pone permisos y fecha de modificación (lo que no sea `None`). En
    /// FTP es lo que el servidor deje: lo que no admita se queda como está.
    fn set_attrs(
        &self,
        path: &str,
        permissions: Option<u32>,
        mtime: Option<u32>,
    ) -> impl Future<Output = Result<()>> + Send;
    /// Abre un fichero para leerlo desde `offset`.
    fn open_read(
        &self,
        path: &str,
        offset: u64,
    ) -> impl Future<Output = Result<Self::Reader>> + Send;
    /// Termina una lectura que ha llegado al final (en FTP, espera la
    /// confirmación del servidor). Si se suelta sin llamar a esto, la
    /// lectura se da por interrumpida.
    fn finish_read(&self, reader: Self::Reader) -> impl Future<Output = Result<()>> + Send;
    /// Crea (o vacía) un fichero para escribirlo.
    fn create(&self, path: &str) -> impl Future<Output = Result<Self::Writer>> + Send;
    /// Abre un fichero que ya tiene `offset` bytes para seguir escribiendo
    /// a partir de ahí (reanudar).
    fn append(&self, path: &str, offset: u64) -> impl Future<Output = Result<Self::Writer>> + Send;
    /// Termina una escritura: todo lo escrito queda en el servidor.
    fn finish_write(&self, writer: Self::Writer) -> impl Future<Output = Result<()>> + Send;
    /// Fecha exacta de un fichero cuando la del listado no lo es
    /// ([`Meta::exact_mtime`]); `None` si no se puede saber.
    fn exact_mtime(&self, path: &str) -> impl Future<Output = Result<Option<u32>>> + Send {
        let _ = path;
        async { Ok(None) }
    }
    /// El mismo sistema de ficheros, para prestarlo a otra tarea (copiar de
    /// un servidor a otro).
    fn share(self: &Arc<Self>) -> AnyFs;
    /// El modo sudo de esta conexión, si lo admite (solo SFTP: hace falta
    /// el canal de órdenes de SSH). Véase [`super::sudo`].
    fn sudo(&self) -> Option<&super::sudo::Sudo> {
        None
    }
    /// Se sabe que la conexión se ha perdido: no vale la pena seguir.
    fn is_closed(&self) -> bool {
        false
    }
    /// Se sabe enseguida si la conexión se pierde. En FTP no: la que estaba
    /// parada falla al usarla y entonces se abre otra.
    fn watched(&self) -> bool {
        true
    }
}

/// SFTP sobre una conexión SSH.
pub struct SftpFs {
    pub sftp: Arc<SftpSession>,
    /// La conexión de debajo, para saber si se ha perdido.
    pub handle: Option<crate::ssh::SshHandle>,
    /// Modo sudo: mientras está encendido, otra sesión SFTP que corre como
    /// root y por la que van todas las operaciones.
    pub sudo: super::sudo::Sudo,
}

impl SftpFs {
    pub fn new(sftp: Arc<SftpSession>, handle: Option<crate::ssh::SshHandle>) -> Self {
        Self {
            sftp,
            handle,
            sudo: super::sudo::Sudo::default(),
        }
    }

    /// La sesión por la que hablar ahora: la de sudo si está encendido.
    fn session(&self) -> Arc<SftpSession> {
        self.sudo.session().unwrap_or_else(|| self.sftp.clone())
    }
}

impl RemoteFs for SftpFs {
    type Reader = File;
    type Writer = File;

    fn share(self: &Arc<Self>) -> AnyFs {
        AnyFs::Sftp(self.clone())
    }

    fn is_closed(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| h.is_closed())
    }

    fn sudo(&self) -> Option<&super::sudo::Sudo> {
        Some(&self.sudo)
    }

    async fn canonicalize(&self, path: &str) -> Result<String> {
        Ok(self.session().canonicalize(path).await?.to_string())
    }

    async fn read_dir(&self, path: &str) -> Result<Vec<Entry>> {
        let mut entries = vec![];
        for entry in self.session().read_dir(path).await? {
            let name = entry.file_name().to_string();
            if name == "." || name == ".." {
                continue;
            }
            entries.push(Entry {
                name,
                meta: Meta::from_sftp(&entry.metadata()),
            });
        }
        Ok(entries)
    }

    async fn metadata(&self, path: &str) -> Result<Meta> {
        Ok(Meta::from_sftp(&self.session().metadata(path).await?))
    }

    async fn symlink_metadata(&self, path: &str) -> Result<Meta> {
        Ok(Meta::from_sftp(
            &self.session().symlink_metadata(path).await?,
        ))
    }

    async fn create_dir(&self, path: &str) -> Result<()> {
        Ok(self.session().create_dir(path).await?)
    }

    async fn remove_file(&self, path: &str) -> Result<()> {
        Ok(self.session().remove_file(path).await?)
    }

    async fn remove_dir(&self, path: &str) -> Result<()> {
        Ok(self.session().remove_dir(path).await?)
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        Ok(self.session().rename(from, to).await?)
    }

    async fn rename_over(&self, from: &str, to: &str) -> Result<()> {
        // Sin la extensión de OpenSSH, `rename` no pisa un destino.
        let session = self.session();
        if !session.posix_rename(from, to).await? {
            let _ = session.remove_file(to).await;
            session.rename(from, to).await?;
        }
        Ok(())
    }

    async fn set_permissions(&self, path: &str, mode: u32) -> Result<()> {
        self.set_attrs(path, Some(mode), None).await
    }

    async fn set_attrs(
        &self,
        path: &str,
        permissions: Option<u32>,
        mtime: Option<u32>,
    ) -> Result<()> {
        let attrs = FileAttributes {
            permissions,
            atime: mtime,
            mtime,
            ..FileAttributes::empty()
        };
        Ok(self.session().set_metadata(path, attrs).await?)
    }

    async fn open_read(&self, path: &str, offset: u64) -> Result<File> {
        let mut file = self.session().open(path).await?;
        if offset > 0 {
            file.seek(std::io::SeekFrom::Start(offset)).await?;
        }
        Ok(file)
    }

    async fn finish_read(&self, reader: File) -> Result<()> {
        drop(reader);
        Ok(())
    }

    async fn create(&self, path: &str) -> Result<File> {
        Ok(self.session().create(path).await?)
    }

    async fn append(&self, path: &str, offset: u64) -> Result<File> {
        let mut file = self
            .session()
            .open_with_flags(path, OpenFlags::WRITE)
            .await?;
        file.seek(std::io::SeekFrom::Start(offset)).await?;
        Ok(file)
    }

    async fn finish_write(&self, mut writer: File) -> Result<()> {
        writer.flush().await?;
        writer.shutdown().await?;
        Ok(())
    }
}

// --- Cualquiera de los dos -----------------------------------------------------

/// El sistema de ficheros de una pestaña del explorador, sea SFTP o FTP:
/// lo que una tarea presta a otra para copiar de un servidor a otro
/// ([`super::SftpCmd::ShareFs`]).
#[derive(Clone)]
pub enum AnyFs {
    Sftp(Arc<SftpFs>),
    #[cfg(feature = "ftp")]
    Ftp(Arc<crate::ftp::FtpFs>),
}

/// Lectura de un [`AnyFs`].
pub enum AnyReader {
    Sftp(File),
    #[cfg(feature = "ftp")]
    Ftp(crate::ftp::FtpReader),
}

/// Escritura de un [`AnyFs`].
pub enum AnyWriter {
    Sftp(File),
    #[cfg(feature = "ftp")]
    Ftp(crate::ftp::FtpWriter),
}

/// Lo mismo con cualquiera de los sistemas de ficheros.
macro_rules! each {
    ($fs:expr, $inner:ident => $body:expr) => {
        match $fs {
            AnyFs::Sftp($inner) => $body,
            #[cfg(feature = "ftp")]
            AnyFs::Ftp($inner) => $body,
        }
    };
}

/// Lectura o escritura con el otro sistema de ficheros: no debería pasar.
#[cfg(feature = "ftp")]
fn mismatched() -> anyhow::Error {
    anyhow::anyhow!("lectura o escritura de otra conexión")
}

impl RemoteFs for AnyFs {
    type Reader = AnyReader;
    type Writer = AnyWriter;

    fn share(self: &Arc<Self>) -> AnyFs {
        (**self).clone()
    }

    fn is_closed(&self) -> bool {
        each!(self, fs => fs.is_closed())
    }

    fn watched(&self) -> bool {
        each!(self, fs => fs.watched())
    }

    fn sudo(&self) -> Option<&super::sudo::Sudo> {
        each!(self, fs => fs.sudo())
    }

    async fn canonicalize(&self, path: &str) -> Result<String> {
        each!(self, fs => fs.canonicalize(path).await)
    }

    async fn read_dir(&self, path: &str) -> Result<Vec<Entry>> {
        each!(self, fs => fs.read_dir(path).await)
    }

    async fn metadata(&self, path: &str) -> Result<Meta> {
        each!(self, fs => fs.metadata(path).await)
    }

    async fn symlink_metadata(&self, path: &str) -> Result<Meta> {
        each!(self, fs => fs.symlink_metadata(path).await)
    }

    async fn create_dir(&self, path: &str) -> Result<()> {
        each!(self, fs => fs.create_dir(path).await)
    }

    async fn remove_file(&self, path: &str) -> Result<()> {
        each!(self, fs => fs.remove_file(path).await)
    }

    async fn remove_dir(&self, path: &str) -> Result<()> {
        each!(self, fs => fs.remove_dir(path).await)
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        each!(self, fs => fs.rename(from, to).await)
    }

    async fn rename_over(&self, from: &str, to: &str) -> Result<()> {
        each!(self, fs => fs.rename_over(from, to).await)
    }

    async fn set_permissions(&self, path: &str, mode: u32) -> Result<()> {
        each!(self, fs => fs.set_permissions(path, mode).await)
    }

    async fn set_attrs(
        &self,
        path: &str,
        permissions: Option<u32>,
        mtime: Option<u32>,
    ) -> Result<()> {
        each!(self, fs => fs.set_attrs(path, permissions, mtime).await)
    }

    async fn open_read(&self, path: &str, offset: u64) -> Result<AnyReader> {
        match self {
            AnyFs::Sftp(fs) => Ok(AnyReader::Sftp(fs.open_read(path, offset).await?)),
            #[cfg(feature = "ftp")]
            AnyFs::Ftp(fs) => Ok(AnyReader::Ftp(fs.open_read(path, offset).await?)),
        }
    }

    async fn finish_read(&self, reader: AnyReader) -> Result<()> {
        match (self, reader) {
            (AnyFs::Sftp(fs), AnyReader::Sftp(reader)) => fs.finish_read(reader).await,
            #[cfg(feature = "ftp")]
            (AnyFs::Ftp(fs), AnyReader::Ftp(reader)) => fs.finish_read(reader).await,
            #[cfg(feature = "ftp")]
            _ => Err(mismatched()),
        }
    }

    async fn create(&self, path: &str) -> Result<AnyWriter> {
        match self {
            AnyFs::Sftp(fs) => Ok(AnyWriter::Sftp(fs.create(path).await?)),
            #[cfg(feature = "ftp")]
            AnyFs::Ftp(fs) => Ok(AnyWriter::Ftp(fs.create(path).await?)),
        }
    }

    async fn append(&self, path: &str, offset: u64) -> Result<AnyWriter> {
        match self {
            AnyFs::Sftp(fs) => Ok(AnyWriter::Sftp(fs.append(path, offset).await?)),
            #[cfg(feature = "ftp")]
            AnyFs::Ftp(fs) => Ok(AnyWriter::Ftp(fs.append(path, offset).await?)),
        }
    }

    async fn finish_write(&self, writer: AnyWriter) -> Result<()> {
        match (self, writer) {
            (AnyFs::Sftp(fs), AnyWriter::Sftp(writer)) => fs.finish_write(writer).await,
            #[cfg(feature = "ftp")]
            (AnyFs::Ftp(fs), AnyWriter::Ftp(writer)) => fs.finish_write(writer).await,
            #[cfg(feature = "ftp")]
            _ => Err(mismatched()),
        }
    }

    async fn exact_mtime(&self, path: &str) -> Result<Option<u32>> {
        each!(self, fs => fs.exact_mtime(path).await)
    }
}

impl AsyncRead for AnyReader {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            AnyReader::Sftp(file) => std::pin::Pin::new(file).poll_read(cx, buf),
            #[cfg(feature = "ftp")]
            AnyReader::Ftp(reader) => std::pin::Pin::new(reader).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for AnyWriter {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        match self.get_mut() {
            AnyWriter::Sftp(file) => std::pin::Pin::new(file).poll_write(cx, buf),
            #[cfg(feature = "ftp")]
            AnyWriter::Ftp(writer) => std::pin::Pin::new(writer).poll_write(cx, buf),
        }
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            AnyWriter::Sftp(file) => std::pin::Pin::new(file).poll_flush(cx),
            #[cfg(feature = "ftp")]
            AnyWriter::Ftp(writer) => std::pin::Pin::new(writer).poll_flush(cx),
        }
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            AnyWriter::Sftp(file) => std::pin::Pin::new(file).poll_shutdown(cx),
            #[cfg(feature = "ftp")]
            AnyWriter::Ftp(writer) => std::pin::Pin::new(writer).poll_shutdown(cx),
        }
    }
}
