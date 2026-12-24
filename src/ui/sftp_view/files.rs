//! Lo que se pide sobre un fichero suelto de un panel: seguirlo («📜
//! Seguir») o compararlo con el del otro panel («🔍 Comparar con el otro
//! panel…»).
//!
//! La vista no conoce el árbol de equipos ni sabe conectar: solo dice de qué
//! fichero se trata ([`FileRef`]) y la aplicación se encarga (véase
//! `ui::sftp_link`).

use std::path::PathBuf;

use super::sudo::Sudo;
use super::{Notice, Place, SftpView};
use crate::i18n::tr;
use crate::sftp::join_remote;
use crate::sftp::root::PaneLink;
use crate::trf;

/// Un fichero de uno de los paneles, tal como lo nombra la vista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileRef {
    /// De este equipo.
    Local(PathBuf),
    /// Del servidor de la pestaña (el panel derecho).
    Tab(String),
    /// Del servidor que enseña el panel izquierdo, con su equipo del árbol.
    Host { id: uuid::Uuid, path: String },
}

impl FileRef {
    /// Nombre del fichero, sin su carpeta.
    pub fn name(&self) -> String {
        let path = match self {
            FileRef::Local(path) => {
                return path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
            }
            FileRef::Tab(path) | FileRef::Host { path, .. } => path,
        };
        path.rsplit('/')
            .find(|part| !part.is_empty())
            .unwrap_or(path)
            .to_string()
    }

    /// Ruta completa, para enseñarla.
    pub fn path(&self) -> String {
        match self {
            FileRef::Local(path) => path.display().to_string(),
            FileRef::Tab(path) | FileRef::Host { path, .. } => path.clone(),
        }
    }
}

impl SftpView {
    /// Si el panel de ese fichero tiene el modo sudo encendido, el enlace con
    /// el que abrirlo también como root.
    pub fn root_link(&self, file: &FileRef) -> Option<PaneLink> {
        let pane = match file {
            FileRef::Local(_) => return None,
            FileRef::Tab(_) => &self.remote,
            FileRef::Host { id, .. } => {
                let left = self.left.as_deref().filter(|left| left.host.id == *id)?;
                &left.pane
            }
        };
        (pane.sudo == Sudo::On).then(|| pane.root.clone())
    }

    /// El fichero `name` de la carpeta que ve ese panel.
    pub(super) fn file_ref(&self, place: Place, name: &str) -> Option<FileRef> {
        match place {
            Place::Local => Some(FileRef::Local(self.local_path.join(name))),
            Place::Right => Some(FileRef::Tab(join_remote(&self.remote.path, name))),
            Place::Left => {
                let left = self.left.as_deref()?;
                Some(FileRef::Host {
                    id: left.host.id,
                    path: join_remote(&left.pane.path, name),
                })
            }
        }
    }

    /// El único fichero (no carpeta) marcado en ese panel, si hay uno solo.
    fn one_file(&self, place: Place) -> Option<String> {
        let names = match place {
            Place::Local => self.local_sel.names(),
            _ => self.pane(place)?.sel.names(),
        };
        let [name] = &names[..] else {
            return None;
        };
        self.is_file(place, name).then(|| name.clone())
    }

    /// Ese panel tiene un fichero (no una carpeta) con ese nombre.
    fn is_file(&self, place: Place, name: &str) -> bool {
        match place {
            Place::Local => self
                .local_entries
                .iter()
                .any(|e| e.name == name && !e.is_dir),
            _ => self
                .pane(place)
                .is_some_and(|pane| pane.entries.iter().any(|e| e.name == name && !e.is_dir)),
        }
    }

    /// «📜 Seguir»: la aplicación abrirá la ventana que lo sigue.
    pub(super) fn follow_file(&mut self, place: Place, name: &str) {
        if let Some(file) = self.file_ref(place, name) {
            self.requests.follow = Some(file);
        }
    }

    /// «👁 Vigilar los cambios…»: la aplicación lo añade a los ficheros
    /// vigilados de su equipo.
    pub(super) fn watch_file(&mut self, place: Place, name: &str) {
        if let Some(file) = self.file_ref(place, name) {
            self.requests.watch = Some(file);
        }
    }

    /// «🔍 Comparar con el otro panel…»: se compara con el fichero marcado
    /// en el otro panel o, si no hay ninguno, con el del mismo nombre.
    pub(super) fn compare_file(&mut self, place: Place, name: &str) {
        let other = if place == Place::Right {
            self.left_place()
        } else {
            Place::Right
        };
        let Some(mine) = self.file_ref(place, name) else {
            return;
        };
        let theirs = match self.one_file(other) {
            Some(other_name) => self.file_ref(other, &other_name),
            None if self.is_file(other, name) => self.file_ref(other, name),
            None => None,
        };
        let Some(theirs) = theirs else {
            self.message = Some(Notice::new(
                trf!(
                    "No hay con qué comparar «{name}»: marca un fichero en el otro panel, o abre \
                     la carpeta donde esté el del mismo nombre.",
                    name
                ),
                true,
            ));
            return;
        };
        if mine == theirs {
            self.message = Some(Notice::new(
                tr("Es el mismo fichero en los dos paneles.").to_string(),
                true,
            ));
            return;
        }
        // Siempre en el mismo orden: a la izquierda, el panel izquierdo.
        self.requests.compare = Some(if place == Place::Right {
            (theirs, mine)
        } else {
            (mine, theirs)
        });
    }
}
