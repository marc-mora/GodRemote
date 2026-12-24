//! «Otra consola aquí»: otra pestaña en el mismo equipo por la conexión que
//! ya está abierta (véase [`crate::console`]). Se pide en el menú de la
//! pestaña, en el del terminal, con su atajo, en la paleta o, como «Abrir
//! terminal aquí», sobre una carpeta del explorador.
//!
//! Qué lleva la consola nueva:
//! - Es del mismo equipo (nombre, color, fondo, protecciones, registro), pero
//!   no repite lo que ya hizo la primera: ni los túneles, que son de la
//!   conexión, ni las órdenes al conectar, que podrían sacarla de su carpeta.
//! - Si la primera está en tmux, es una shell normal en la carpeta de su
//!   panel: dentro de tmux, «otra» la abre el propio tmux. En la shell de un
//!   contenedor es otra en el mismo contenedor. Y si la primera se elevó a
//!   root, la nueva entra con el usuario de siempre.
//! - Se corta con ella si cae la conexión, y entonces cada una vuelve por su
//!   cuenta, con la suya. Los túneles los abre la primera que vuelva.

use std::collections::HashMap;

use tokio::sync::oneshot;

use super::sftp_view::FileRef;
use super::{App, Tab, TabKind};
use crate::console::{Guest, Link, Place};
use crate::i18n::tr;
use crate::model::Session;
use crate::old_algorithms::Notes;
use crate::ssh::{Endpoint, SshHandle};
use crate::terminal::{ConnState, INITIAL_COLS, INITIAL_ROWS, TerminalView};
use crate::tmux::Mode;

/// Las consolas que han salido unas de otras, por pestaña: los túneles del
/// equipo los lleva una sola de cada familia.
#[derive(Default)]
pub(super) struct Families(HashMap<u64, Member>);

struct Member {
    /// La pestaña de la que salió la primera (aunque ya no esté).
    family: u64,
    /// La conexión que está abriendo va a abrir los túneles.
    opening: bool,
}

impl Families {
    /// Apunta una consola recién abierta desde la pestaña `from`.
    fn add(&mut self, from: u64, new: u64, opening: bool) {
        let first = Member {
            family: from,
            opening: false,
        };
        let family = self.0.entry(from).or_insert(first).family;
        self.0.insert(new, Member { family, opening });
    }

    /// Otra consola de la familia de `tab` lleva ya los túneles, o los está
    /// abriendo.
    fn carried<'a>(
        &self,
        tab: u64,
        terminals: impl Iterator<Item = (u64, &'a TerminalView)>,
    ) -> bool {
        let Some(member) = self.0.get(&tab) else {
            return false;
        };
        let mut others = terminals.filter_map(|(id, term)| {
            let other = self.0.get(&id).filter(|_| id != tab)?;
            (other.family == member.family).then_some((other, term))
        });
        others.any(|(other, term)| match term.state {
            ConnState::Connecting => other.opening,
            ConnState::Connected => !term.tunnels.is_empty(),
            ConnState::Closed(_) => false,
        })
    }
}

impl App {
    /// «Otra consola aquí» en la pestaña `index`.
    pub(super) fn open_console_from_tab(&mut self, index: usize) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let TabKind::Terminal(term) = &tab.kind else {
            return;
        };
        let (from, Some(handle)) = (tab.id, term.console_link()) else {
            return;
        };
        if self.containers.owns_tab(from) {
            let before = self.tabs.len();
            self.open_container_console(from, handle);
            if self.tabs.len() > before {
                self.settle_beside(from);
            }
            return;
        }
        let Some(session) = tab.session.clone() else {
            return;
        };
        let mut endpoint = match self.endpoint_for(&session) {
            Ok(endpoint) => endpoint,
            Err(e) => return self.notify(e, true),
        };
        let guest = Guest {
            link: Link::Open(handle),
            place: term.console_place(&endpoint.session.username),
            chosen: false,
        };
        // Los lleva ya la primera: tampoco si hay que conectar de nuevo.
        endpoint.session.tunnels.clear();
        self.open_console(from, session, endpoint, guest);
    }

    /// «Abrir terminal aquí» en los exploradores.
    pub(super) fn serve_console_requests(&mut self) {
        let mut asked = vec![];
        for tab in &mut self.tabs {
            if let TabKind::Sftp(view) = &mut tab.kind
                && let Some(console) = view.requests.console.take()
            {
                asked.push((tab.id, tab.session.clone(), console));
            }
        }
        for (from, session, console) in asked {
            let folder = console.folder.path();
            let session = match console.folder {
                // El servidor del panel izquierdo.
                FileRef::Host { id, .. } => self.tree.resolved_session(id).map(|mut session| {
                    crate::net_profile::fill(&mut session);
                    session
                }),
                _ => session,
            };
            match session {
                Some(session) => {
                    self.open_console_in_folder(from, session, console.connection, folder);
                }
                None => self.notify(tr("Ese equipo ya no está en el árbol").to_string(), true),
            }
        }
    }

    /// Una consola en una carpeta de la pestaña `from`, un explorador que
    /// presta su conexión.
    fn open_console_in_folder(
        &mut self,
        from: u64,
        session: Session,
        lent: oneshot::Receiver<SshHandle>,
        folder: String,
    ) {
        let mut endpoint = match self.endpoint_for(&session) {
            Ok(endpoint) => endpoint,
            Err(e) => return self.notify(e, true),
        };
        // Los túneles del equipo, como en cualquiera de sus terminales,
        // salvo que otro los tenga ya abiertos.
        let same_host = |tab: &Tab| tab.session.as_ref().is_some_and(|s| s.id == session.id);
        let carried = self.tabs.iter().any(|tab| {
            matches!(&tab.kind, TabKind::Terminal(term) if !term.tunnels.is_empty())
                && same_host(tab)
        });
        if carried {
            endpoint.session.tunnels.clear();
        }
        let guest = Guest {
            link: Link::Lent(lent),
            place: Some(Place::Folder(folder)),
            chosen: true,
        };
        self.open_console(from, session, endpoint, guest);
    }

    /// Abre la consola junto a la pestaña `from`. `endpoint` es para cuando
    /// no pueda ir por la conexión que hay.
    fn open_console(&mut self, from: u64, session: Session, mut endpoint: Endpoint, guest: Guest) {
        let opening = !endpoint.session.tunnels.is_empty();
        let uses_tmux = crate::tmux::mode_of(&session) != Mode::Off;
        endpoint.session.tmux = Some(Mode::Off);
        let algorithms = Notes::default();
        let backend = crate::ssh::spawn_console(
            self.rt.handle(),
            guest,
            endpoint,
            self.asker().noting(&algorithms),
            INITIAL_COLS,
            INITIAL_ROWS,
        );
        let mut view = self.terminal_view(&session, backend);
        view.algorithms = algorithms;
        view.stay_in_place();
        // Al reconectar, igual: sin tmux y sin preguntar.
        view.tmux.declined = uses_tmux;
        let title = session.display_name();
        self.push_tab(title, Some(session), TabKind::Terminal(Box::new(view)));
        if let Some(new) = self.tabs.last().map(|tab| tab.id) {
            // (Un explorador abierto desde un terminal va por su conexión.)
            let origin = self.tabs.iter().find(|tab| tab.id == from);
            let origin = origin.and_then(|tab| tab.follows).unwrap_or(from);
            self.families.add(origin, new, opening);
        }
        self.settle_beside(from);
    }

    /// Pone la pestaña que se acaba de abrir al lado de `from`, a la vista y
    /// con el teclado.
    fn settle_beside(&mut self, from: u64) {
        let Some(new) = self.tabs.last().map(|tab| tab.id) else {
            return;
        };
        let last = self.tabs.len() - 1;
        if let Some(index) = self.tab_index(from) {
            self.move_tab(last, (index + 1).min(last));
        }
        // En un mosaico de terminales elegidos, junto al suyo.
        if self.split.chosen.contains(&from) {
            self.split.chosen.insert(new);
        }
        if self.detach.has(from) {
            self.detach.raise_main();
        }
        self.focus_active_terminal();
    }

    /// Al volver a conectar una consola: si los túneles los lleva otra de su
    /// familia, esta no los abre.
    pub(super) fn share_tunnels(&mut self, index: usize, session: &mut Session) {
        let Some(tab) = self.tabs.get(index).map(|tab| tab.id) else {
            return;
        };
        let terminals = self.tabs.iter().filter_map(|tab| match &tab.kind {
            TabKind::Terminal(term) => Some((tab.id, &**term)),
            _ => None,
        });
        let carried = self.families.carried(tab, terminals);
        if carried {
            session.tunnels.clear();
        }
        if let Some(member) = self.families.0.get_mut(&tab) {
            member.opening = !carried;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::{TermBackend, TermEvent};
    use crate::tunnels::TunnelStatus;

    /// Un terminal en ese estado y con los túneles puestos o no.
    fn terminal(state: ConnState, tunnels: bool) -> TerminalView {
        let (cmd, _) = tokio::sync::mpsc::unbounded_channel();
        let (sender, events) = std::sync::mpsc::channel();
        let mut view = TerminalView::new(TermBackend { cmd, events });
        if tunnels {
            let status = TunnelStatus::Active;
            let _ = sender.send(TermEvent::Tunnel { index: 0, status });
        }
        view.poll();
        view.state = state;
        view
    }

    fn cut() -> ConnState {
        ConnState::Closed(Some("Se perdió la conexión".into()))
    }

    /// Cae la conexión de dos consolas y vuelven, cada una con la suya: los
    /// túneles los abre la primera que lo intenta, y la otra no los pide.
    #[test]
    fn only_one_console_of_a_family_brings_the_tunnels_back() {
        let mut families = Families::default();
        families.add(1, 2, false);
        // Otra que sale de la segunda es de la misma familia.
        families.add(2, 3, false);
        families.add(8, 9, false);
        let carried = |families: &Families, tab, terminals: &[(u64, TerminalView)]| {
            families.carried(tab, terminals.iter().map(|(id, view)| (*id, view)))
        };

        // Todas cortadas: la primera que vuelva los abre.
        let mut terminals = [
            (1, terminal(cut(), false)),
            (2, terminal(cut(), false)),
            (3, terminal(cut(), false)),
            // De otra familia, y una suelta con sus túneles.
            (9, terminal(ConnState::Connected, true)),
            (5, terminal(ConnState::Connected, true)),
        ];
        assert!(!carried(&families, 1, &terminals));
        families.0.get_mut(&1).unwrap().opening = true;
        terminals[0].1 = terminal(ConnState::Connecting, false);
        for tab in [2, 3] {
            assert!(carried(&families, tab, &terminals), "{tab}");
        }
        // Y la que los está abriendo no cuenta consigo misma.
        assert!(!carried(&families, 1, &terminals));

        // Conectada y con ellos puestos, siguen siendo suyos.
        terminals[0].1 = terminal(ConnState::Connected, true);
        assert!(carried(&families, 2, &terminals));
        // Si no llegó a volver, los abre la siguiente.
        terminals[0].1 = terminal(cut(), false);
        assert!(!carried(&families, 2, &terminals));
        // Una que vuelve sin ellos no se los quita a la que falta.
        terminals[1].1 = terminal(ConnState::Connecting, false);
        assert!(!carried(&families, 1, &terminals));

        // Cada familia va a lo suyo, y un terminal sin otras consolas, como
        // siempre.
        assert!(carried(&families, 8, &terminals));
        assert!(!carried(&families, 9, &terminals));
        assert!(!carried(&families, 5, &terminals));
    }
}
