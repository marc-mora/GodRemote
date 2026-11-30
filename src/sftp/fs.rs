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
}

/// SFTP sobre una conexión SSH.
pub struct SftpFs {
    pub sftp: Arc<SftpSession>,
}

impl RemoteFs for SftpFs {
    type Reader = File;
    type Writer = File;

    async fn canonicalize(&self, path: &str) -> Result<String> {
        Ok(self.sftp.canonicalize(path).await?.to_string())
    }

    async fn read_dir(&self, path: &str) -> Result<Vec<Entry>> {
        let mut entries = vec![];
        for entry in self.sftp.read_dir(path).await? {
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
        Ok(Meta::from_sftp(&self.sftp.metadata(path).await?))
    }

    async fn symlink_metadata(&self, path: &str) -> Result<Meta> {
        Ok(Meta::from_sftp(&self.sftp.symlink_metadata(path).await?))
    }

    async fn create_dir(&self, path: &str) -> Result<()> {
        Ok(self.sftp.create_dir(path).await?)
    }

    async fn remove_file(&self, path: &str) -> Result<()> {
        Ok(self.sftp.remove_file(path).await?)
    }

    async fn remove_dir(&self, path: &str) -> Result<()> {
        Ok(self.sftp.remove_dir(path).await?)
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        Ok(self.sftp.rename(from, to).await?)
    }

    async fn rename_over(&self, from: &str, to: &str) -> Result<()> {
        // Sin la extensión de OpenSSH, `rename` no pisa un destino.
        if !self.sftp.posix_rename(from, to).await? {
            let _ = self.sftp.remove_file(to).await;
            self.sftp.rename(from, to).await?;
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
        Ok(self.sftp.set_metadata(path, attrs).await?)
    }

    async fn open_read(&self, path: &str, offset: u64) -> Result<File> {
        let mut file = self.sftp.open(path).await?;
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
        Ok(self.sftp.create(path).await?)
    }

    async fn append(&self, path: &str, offset: u64) -> Result<File> {
        let mut file = self.sftp.open_with_flags(path, OpenFlags::WRITE).await?;
        file.seek(std::io::SeekFrom::Start(offset)).await?;
        Ok(file)
    }

    async fn finish_write(&self, mut writer: File) -> Result<()> {
        writer.flush().await?;
        writer.shutdown().await?;
        Ok(())
    }
}
