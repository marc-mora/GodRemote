//! Lo que las pestañas SFTP piden a la aplicación, que es quien conoce las
//! demás pestañas, el árbol de equipos y los ajustes: los destinos posibles
//! de una copia entre servidores y la conexión del elegido, que la pestaña
//! que la recibe vuelva a leer su carpeta, y guardar y repartir los
//! marcadores (los del servidor, con su equipo; los locales, en los ajustes).

use super::sftp_view::{CopyTarget, SftpState, TargetKind};
use super::{App, Tab, TabKind};
use crate::i18n::tr;
use crate::model::Node;
use crate::sftp::RemoteTarget;
use crate::trf;

/// Cómo se nombra el equipo de una pestaña.
fn tab_host(tab: &Tab) -> String {
    tab.session
        .as_ref()
        .map_or_else(|| tab.title.clone(), |s| s.display_name())
}

impl App {
    /// Atiende a las pestañas SFTP (una vez por fotograma).
    pub(super) fn serve_sftp_tabs(&mut self) {
        self.save_sftp_bookmarks();
        self.answer_copy_targets();
        self.start_requested_copies();
        self.refresh_copy_destinations();
        self.hand_out_sftp_bookmarks();
        self.save_ftp_choices();
    }

    /// Guarda los marcadores que haya cambiado alguna pestaña.
    fn save_sftp_bookmarks(&mut self) {
        let mut tree_changed = false;
        let mut local = None;
        for tab in &mut self.tabs {
            let TabKind::Sftp(view) = &mut tab.kind else {
                continue;
            };
            if std::mem::take(&mut view.bookmarks.local_changed) {
                local = Some(view.bookmarks.local.clone());
            }
            if std::mem::take(&mut view.bookmarks.remote_changed)
                && let Some(id) = tab.session.as_ref().map(|s| s.id)
                // Lo de una carpeta compartida es de quien la publica.
                && !crate::share::is_shared(id)
                && let Some(Node::Session(session)) = self.tree.find_mut(id)
            {
                session.bookmarks = view.bookmarks.remote.clone();
                tree_changed = true;
            }
        }
        if tree_changed {
            self.save_tree();
        }
        if let Some(list) = local {
            self.settings.local_bookmarks = list;
            if let Err(e) = self.settings.save(&crate::paths::settings_file()) {
                self.notify(
                    trf!(
                        "No se pudieron guardar las preferencias: {error}",
                        error = format!("{e:#}")
                    ),
                    true,
                );
            }
        }
    }

    /// Una pestaña quiere copiar a otro servidor: se le dan los destinos
    /// posibles (las otras pestañas SFTP conectadas y los equipos SSH
    /// guardados).
    fn answer_copy_targets(&mut self) {
        let Some((index, sources)) =
            self.tabs
                .iter_mut()
                .enumerate()
                .find_map(|(i, tab)| match &mut tab.kind {
                    TabKind::Sftp(view) => view.requests.copy_targets.take().map(|s| (i, s)),
                    _ => None,
                })
        else {
            return;
        };
        let own = self.tabs[index].id;
        let mut targets = vec![];
        for tab in &self.tabs {
            let TabKind::Sftp(view) = &tab.kind else {
                continue;
            };
            // Solo las que tienen SSH debajo (no las de FTP).
            if tab.id == own || view.state != SftpState::Ready || !view.features().ssh {
                continue;
            }
            let session = tab.session.as_ref();
            let bookmarks = session
                .map(|s| self.tree.session(s.id).unwrap_or(s).bookmarks.clone())
                .unwrap_or_default();
            targets.push(CopyTarget {
                kind: TargetKind::Tab(tab.id),
                name: tab.title.clone(),
                detail: session.map(|s| s.target()).unwrap_or_default(),
                folder: view.remote_folder().to_string(),
                bookmarks,
            });
        }
        for (id, path) in self.tree.session_paths() {
            let Some(session) = self.tree.resolved_session(id) else {
                continue;
            };
            if !session.protocol.is_ssh() {
                continue;
            }
            let detail = match path.rsplit_once(" / ") {
                Some((folder, _)) => format!("{folder} · {}", session.target()),
                None => session.target(),
            };
            targets.push(CopyTarget {
                kind: TargetKind::Session(id),
                name: session.display_name(),
                detail,
                folder: "~".into(),
                bookmarks: session.bookmarks.clone(),
            });
        }
        if let TabKind::Sftp(view) = &mut self.tabs[index].kind {
            view.open_copy_dialog(sources, targets);
        }
    }

    /// Copias confirmadas: se consigue la conexión del destino y se lanzan.
    fn start_requested_copies(&mut self) {
        for index in 0..self.tabs.len() {
            let request = match &mut self.tabs[index].kind {
                TabKind::Sftp(view) => view.requests.copy.take(),
                _ => None,
            };
            let Some(request) = request else {
                continue;
            };
            let resolved = match request.target {
                TargetKind::Tab(id) => self
                    .tabs
                    .iter()
                    .find(|tab| tab.id == id)
                    .and_then(|tab| match &tab.kind {
                        TabKind::Sftp(view) if view.state == SftpState::Ready => view
                            .share_connection()
                            .map(|handle| (RemoteTarget::Shared(handle), tab_host(tab))),
                        _ => None,
                    })
                    .ok_or_else(|| {
                        tr("La pestaña de destino ya no está abierta o no está conectada")
                            .to_string()
                    }),
                TargetKind::Session(id) => match self.tree.resolved_session(id) {
                    Some(session) => self.endpoint_for(&session).map(|endpoint| {
                        (
                            RemoteTarget::Connect(Box::new(endpoint)),
                            session.display_name(),
                        )
                    }),
                    None => Err(tr("Ese equipo ya no está en el árbol").to_string()),
                },
            };
            if let TabKind::Sftp(view) = &mut self.tabs[index].kind {
                match resolved {
                    Ok((target, host)) => view.start_remote_copy(request, target, host),
                    Err(e) => view.notify(e, true),
                }
            }
        }
    }

    /// Las pestañas que han recibido una copia vuelven a leer su carpeta.
    fn refresh_copy_destinations(&mut self) {
        let ids: Vec<u64> = self
            .tabs
            .iter_mut()
            .filter_map(|tab| match &mut tab.kind {
                TabKind::Sftp(view) => Some(std::mem::take(&mut view.requests.refresh_tabs)),
                _ => None,
            })
            .flatten()
            .collect();
        for id in ids {
            if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id)
                && let TabKind::Sftp(view) = &mut tab.kind
            {
                view.refresh_remote();
            }
        }
    }

    /// Cada pestaña SFTP recibe los marcadores de su equipo y los locales,
    /// y sabe si puede cambiar los de su equipo.
    fn hand_out_sftp_bookmarks(&mut self) {
        for tab in &mut self.tabs {
            let TabKind::Sftp(view) = &mut tab.kind else {
                continue;
            };
            let saved = tab.session.as_ref().and_then(|s| self.tree.session(s.id));
            let (remote, locked) = match (saved, tab.session.as_ref()) {
                (Some(s), _) if crate::share::is_shared(s.id) => (
                    &s.bookmarks[..],
                    Some(tr(
                        "Es un equipo de una carpeta compartida: sus marcadores son los que \
                         publica quien la comparte",
                    )),
                ),
                (Some(s), _) => (&s.bookmarks[..], None),
                (None, _) => (
                    &[][..],
                    Some(tr(
                        "Solo se guardan marcadores de los equipos del árbol, y esta conexión \
                         no está guardada",
                    )),
                ),
            };
            if view.bookmarks.remote != remote {
                view.bookmarks.remote = remote.to_vec();
            }
            if view.bookmarks.remote_locked.as_deref() != locked {
                view.bookmarks.remote_locked = locked.map(str::to_string);
            }
            if view.bookmarks.local != self.settings.local_bookmarks {
                view.bookmarks.local = self.settings.local_bookmarks.clone();
            }
        }
    }
}
