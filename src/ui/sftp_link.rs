//! Lo que las pestañas SFTP piden a la aplicación, que es quien conoce el
//! árbol de equipos, sabe conectar y guarda los ajustes: los equipos que se
//! pueden abrir en el panel izquierdo y su conexión, el título de la
//! pestaña, y guardar y repartir los marcadores (los de un servidor, con su
//! equipo; los locales, en los ajustes).

use super::sftp_view::{PaneHost, Place};
use super::{App, TabKind};
use crate::i18n::tr;
use crate::model::{Node, Protocol, Session};
use crate::trf;

/// Lo que se dice de un equipo guardado que no deja cambiar sus marcadores.
fn shared_note() -> String {
    tr(
        "Es un equipo de una carpeta compartida: sus marcadores son los que publica quien la \
         comparte",
    )
    .to_string()
}

/// Lo que la pestaña de `own` permite solo en ella (los algoritmos antiguos),
/// también para otro equipo que se abre desde ella.
pub(super) fn allow_as_in(session: &mut Session, own: Option<&Session>) {
    if let Some(own) = own {
        session
            .old_algorithms_here
            .clone_from(&own.old_algorithms_here);
    }
}

/// Cómo se abre un equipo en el explorador de ficheros; `None` si no se
/// puede (no es SSH ni FTP, o es FTP y esta edición no lo tiene).
pub(super) fn pane_protocol(session: &Session) -> Option<&'static str> {
    match session.protocol {
        p if p.is_ssh() => Some("SFTP"),
        Protocol::Ftp if crate::HAS_FTP => Some("FTP"),
        _ => None,
    }
}

impl App {
    /// El equipo del panel izquierdo de la pestaña `tab`, para abrir otra
    /// conexión con él (comparar, seguir, una consola) igual que ese panel.
    /// `None` si ya no está en el árbol.
    pub(super) fn left_host(&self, tab: u64, id: uuid::Uuid) -> Option<Session> {
        let mut session = self.tree.resolved_session(id)?;
        let own = self.tabs.iter().find(|open| open.id == tab);
        allow_as_in(&mut session, own.and_then(|open| open.session.as_ref()));
        Some(session)
    }

    /// Atiende a las pestañas SFTP (una vez por fotograma).
    pub(super) fn serve_sftp_tabs(&mut self) {
        self.save_sftp_bookmarks();
        self.answer_left_hosts();
        self.open_left_panes();
        self.serve_reconnect_requests();
        self.name_sftp_tabs();
        self.hand_out_sftp_bookmarks();
        self.save_ftp_choices();
        self.serve_follow_requests();
        self.serve_compare_requests();
        self.serve_watch_requests();
        self.serve_console_requests();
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
            let right = tab.session.as_ref().map(|s| s.id);
            let left = view.left_session();
            for (changed, id, marks) in [
                (
                    std::mem::take(&mut view.bookmarks.remote_changed),
                    right,
                    &view.bookmarks.remote,
                ),
                (
                    std::mem::take(&mut view.bookmarks.left_changed),
                    left,
                    &view.bookmarks.left,
                ),
            ] {
                if changed
                    && let Some(id) = id
                    // Lo de una carpeta compartida es de quien la publica.
                    && !crate::share::is_shared(id)
                    && let Some(Node::Session(session)) = self.tree.find_mut(id)
                {
                    session.bookmarks = marks.clone();
                    tree_changed = true;
                }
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

    /// Lo que se enseña de un equipo (con lo que herede de su carpeta) en el
    /// selector del panel izquierdo; `None` si no se puede abrir en el
    /// explorador.
    fn pane_host(&self, session: &Session, path: &str, recents: &[uuid::Uuid]) -> Option<PaneHost> {
        let protocol = pane_protocol(session)?;
        let detail = match path.rsplit_once(" / ") {
            Some((folder, _)) => format!("{folder} · {}", session.target()),
            None => session.target(),
        };
        Some(PaneHost {
            id: session.id,
            name: session.display_name(),
            detail,
            tags: session.tags.clone(),
            protocol,
            favorite: session.favorite,
            recent: recents.iter().position(|id| *id == session.id),
        })
    }

    /// Los equipos que se pueden abrir en el panel izquierdo.
    fn pane_hosts(&self) -> Vec<PaneHost> {
        let recents = self.org.recent_hosts();
        self.tree
            .session_paths()
            .into_iter()
            .filter_map(|(id, path)| {
                let session = self.tree.resolved_session(id)?;
                self.pane_host(&session, &path, &recents)
            })
            .collect()
    }

    /// Un selector del panel izquierdo se ha abierto: se le dan los equipos.
    fn answer_left_hosts(&mut self) {
        if !self
            .tabs
            .iter()
            .any(|tab| matches!(&tab.kind, TabKind::Sftp(view) if view.requests.left_hosts))
        {
            return;
        }
        let hosts = self.pane_hosts();
        for tab in &mut self.tabs {
            if let TabKind::Sftp(view) = &mut tab.kind
                && std::mem::take(&mut view.requests.left_hosts)
            {
                view.offer_hosts(hosts.clone());
            }
        }
    }

    /// Enseña a la izquierda de una pestaña SFTP un equipo guardado, en la
    /// carpeta en la que estaba (al reabrir las pestañas o un espacio de
    /// trabajo).
    pub(super) fn open_left_pane(&mut self, tab: u64, host: uuid::Uuid, folder: Option<&str>) {
        let Some(index) = self.tabs.iter().position(|t| t.id == tab) else {
            return;
        };
        self.connect_left(index, host);
        if let Some(folder) = folder
            && let TabKind::Sftp(view) = &mut self.tabs[index].kind
            && view.left_session() == Some(host)
        {
            view.return_to(Place::Left, folder);
        }
    }

    /// Pestañas que quieren otro servidor a la izquierda: se conecta.
    fn open_left_panes(&mut self) {
        for index in 0..self.tabs.len() {
            let request = match &mut self.tabs[index].kind {
                TabKind::Sftp(view) => view.requests.open_left.take(),
                _ => None,
            };
            if let Some(id) = request {
                self.connect_left(index, id);
            }
        }
    }

    /// Conecta el panel izquierdo de la pestaña `index` con el equipo `id`,
    /// por los mismos caminos que al abrir su pestaña (saltos, proxy, baúl,
    /// KeePass o Bitwarden, segundo factor…). Si es el que ya enseñaba y se
    /// había caído, sigue donde estaba.
    /// Cuenta como conectarse ahora (sale en los recientes), salvo al
    /// reabrir las pestañas de la última vez.
    fn connect_left(&mut self, index: usize, id: uuid::Uuid) {
        let opened = match self.tree.resolved_session(id) {
            Some(mut session) => {
                allow_as_in(&mut session, self.tabs[index].session.as_ref());
                let path = self
                    .tree
                    .session_paths()
                    .into_iter()
                    .find(|(other, _)| *other == id)
                    .map(|(_, path)| path)
                    .unwrap_or_default();
                let recents = self.org.recent_hosts();
                match self.pane_host(&session, &path, &recents) {
                    Some(host) => self
                        .explorer_client(&session, None, None)
                        .map(|client| (client, host, session)),
                    None => Err(tr("Ese equipo no se puede abrir en el explorador").to_string()),
                }
            }
            None => Err(tr("Ese equipo ya no está en el árbol").to_string()),
        };
        match opened {
            Ok((client, host, session)) => {
                self.note_recent(&session);
                if let TabKind::Sftp(view) = &mut self.tabs[index].kind {
                    if view.left_session() == Some(id) {
                        view.reconnect(Place::Left, client, None);
                        view.set_retry(Place::Left, None);
                    } else {
                        view.attach_left(client, host, None);
                    }
                }
            }
            Err(e) => {
                if let TabKind::Sftp(view) = &mut self.tabs[index].kind {
                    view.left_failed(e);
                }
            }
        }
    }

    /// Cada pestaña SFTP sabe cómo se llama su equipo, y su título dice los
    /// dos servidores cuando hay otro a la izquierda (salvo que el usuario
    /// le haya puesto nombre).
    fn name_sftp_tabs(&mut self) {
        for tab in &mut self.tabs {
            let TabKind::Sftp(view) = &mut tab.kind else {
                continue;
            };
            if let Some(session) = &tab.session {
                let name = session.display_name();
                if view.host != name {
                    view.host = name;
                    view.host_detail = session.target();
                }
                // Para que el explorador sepa si el panel izquierdo enseña
                // el mismo servidor que el de la pestaña.
                view.right_session = Some(session.id);
            }
            if !std::mem::take(&mut view.requests.title_changed) || tab.renamed {
                continue;
            }
            let right = tab
                .session
                .as_ref()
                .map_or_else(|| view.host.clone(), |s| s.display_name());
            let protocol = match tab.session.as_ref().map(|s| s.protocol) {
                Some(Protocol::Ftp) => "FTP",
                _ => "SFTP",
            };
            tab.title = match view.left_name() {
                Some(left) => format!("{left} 🔀 {right}"),
                None => format!("{right} ({protocol})"),
            };
        }
    }

    /// Cada pestaña SFTP recibe los marcadores de sus equipos y los
    /// locales, y sabe si puede cambiar los de sus equipos.
    fn hand_out_sftp_bookmarks(&mut self) {
        for tab in &mut self.tabs {
            let TabKind::Sftp(view) = &mut tab.kind else {
                continue;
            };
            let saved = tab.session.as_ref().and_then(|s| self.tree.session(s.id));
            let (remote, locked) = match saved {
                Some(s) if crate::share::is_shared(s.id) => (&s.bookmarks[..], Some(shared_note())),
                Some(s) => (&s.bookmarks[..], None),
                None => (
                    &[][..],
                    Some(
                        tr(
                            "Solo se guardan marcadores de los equipos del árbol, y esta conexión \
                             no está guardada",
                        )
                        .to_string(),
                    ),
                ),
            };
            if view.bookmarks.remote != remote {
                view.bookmarks.remote = remote.to_vec();
            }
            if view.bookmarks.remote_locked != locked {
                view.bookmarks.remote_locked = locked;
            }
            let left = view.left_session().and_then(|id| self.tree.session(id));
            let (marks, locked) = match left {
                Some(s) if crate::share::is_shared(s.id) => (&s.bookmarks[..], Some(shared_note())),
                Some(s) => (&s.bookmarks[..], None),
                None => (&[][..], None),
            };
            if view.bookmarks.left != marks {
                view.bookmarks.left = marks.to_vec();
            }
            if view.bookmarks.left_locked != locked {
                view.bookmarks.left_locked = locked;
            }
            if view.bookmarks.local != self.settings.local_bookmarks {
                view.bookmarks.local = self.settings.local_bookmarks.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Tree;

    /// Comparar, seguir o abrir una consola en el equipo del panel izquierdo
    /// es otra conexión con él: vale lo que se le permitió en la pestaña.
    #[test]
    fn what_the_tab_allows_is_also_for_what_it_opens() {
        let mut tree = Tree::default();
        let old = Session {
            name: "sw-1".into(),
            ..Session::default()
        };
        tree.upsert_session(None, old.clone());
        let mut tab = Session::default();
        let opened = |tab: Option<&Session>| {
            let mut session = tree.resolved_session(old.id).unwrap();
            allow_as_in(&mut session, tab);
            tree.old_algorithms(&session)
        };
        assert_eq!(opened(Some(&tab)), None);
        tab.old_algorithms_here = vec![old.id];
        assert_eq!(opened(Some(&tab)), Some(true));
        // (Si la pestaña ya no está, lo que diga su ficha.)
        assert_eq!(opened(None), None);
    }
}
