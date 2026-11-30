//! Ficheros por el portapapeles de un escritorio remoto (hoy, RDP con el
//! canal CLIPRDR): lo que se dicen la interfaz y la sesión.
//!
//! El portapapeles de ficheros del sistema no está al alcance de egui, así
//! que se usa así:
//!
//! - del remoto a este equipo: la sesión avisa de lo que se ha copiado allí
//!   ([`FileEvent::Remote`]) y la interfaz pide guardarlo en una carpeta
//!   ([`FileOrder::Save`]), con progreso y cancelación;
//! - de este equipo al remoto: la interfaz ofrece ficheros
//!   ([`FileOrder::Offer`]) y en el remoto se pegan con Ctrl+V.

use std::path::{Path, PathBuf};

/// Órdenes de la interfaz sobre ficheros.
#[derive(Debug, Clone, PartialEq)]
pub enum FileOrder {
    /// Guardar en `folder` la lista de ficheros `list` (la última de la que
    /// avisó la sesión). Con `overwrite`, lo que ya exista se sustituye; si
    /// no, se deja como está y ese fichero se omite.
    Save {
        list: u64,
        folder: PathBuf,
        overwrite: bool,
    },
    /// Ofrecer estos ficheros o carpetas de este equipo al portapapeles
    /// remoto. `local_text` es el texto que había en el portapapeles local
    /// al ofrecerlos (`None`: ninguno): el Ctrl+V con que se peguen en el
    /// remoto lo volverá a entregar, y entonces no debe sustituirlos.
    Offer {
        paths: Vec<PathBuf>,
        local_text: Option<String>,
    },
    /// Cancelar la descarga en curso.
    Cancel,
}

/// Una entrada de lo copiado en el equipo remoto.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteEntry {
    /// Ruta relativa ya saneada: sin raíz ni `..`, y con nombres que valen
    /// en este sistema. Es donde quedará dentro de la carpeta elegida.
    pub path: PathBuf,
    /// Tamaño anunciado por el servidor, si lo dio (las carpetas no tienen).
    pub size: Option<u64>,
    pub is_dir: bool,
}

/// Ficheros copiados en el equipo remoto.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteFiles {
    /// Identifica esta lista: el remoto puede copiar otra cosa entretanto.
    pub id: u64,
    pub entries: Vec<RemoteEntry>,
    /// Nombres que hubo que cambiar al sanearlos.
    pub renamed: usize,
}

impl RemoteFiles {
    /// Ficheros (no carpetas) de la lista.
    pub fn file_count(&self) -> usize {
        self.entries.iter().filter(|e| !e.is_dir).count()
    }

    /// Suma de los tamaños anunciados.
    pub fn total_size(&self) -> u64 {
        self.entries
            .iter()
            .filter_map(|e| e.size)
            .fold(0, u64::saturating_add)
    }

    /// Ficheros de la lista que ya existen en `folder`.
    pub fn existing_in(&self, folder: &Path) -> Vec<PathBuf> {
        self.entries
            .iter()
            .filter(|e| !e.is_dir)
            .map(|e| folder.join(&e.path))
            .filter(|path| path.symlink_metadata().is_ok())
            .collect()
    }
}

/// Progreso de una descarga.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub files_done: usize,
    pub files: usize,
    /// Ruta relativa del fichero que se está bajando.
    pub current: String,
}

/// Avisos de la sesión sobre ficheros.
#[derive(Debug, Clone, PartialEq)]
pub enum FileEvent {
    /// Si el servidor admite ficheros en el portapapeles.
    Available(bool),
    /// Lo que se acaba de copiar en el remoto; `None`: ya no son ficheros.
    Remote(Option<RemoteFiles>),
    /// Progreso de la descarga en curso; `None`: ya no hay ninguna.
    Progress(Option<Progress>),
    /// Aviso para el usuario, ya traducido.
    Notice { text: String, error: bool },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_sizes_and_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "x").unwrap();
        let entry = |path: &str, size: Option<u64>, is_dir| RemoteEntry {
            path: path.into(),
            size,
            is_dir,
        };
        let list = RemoteFiles {
            id: 1,
            entries: vec![
                entry("a.txt", Some(10), false),
                entry("b.txt", Some(u64::MAX), false),
                entry("carpeta", None, true),
            ],
            renamed: 0,
        };
        assert_eq!(list.file_count(), 2);
        assert_eq!(list.total_size(), u64::MAX);
        assert_eq!(list.existing_in(dir.path()), [dir.path().join("a.txt")]);
    }
}
