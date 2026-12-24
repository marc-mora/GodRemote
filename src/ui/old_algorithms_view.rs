//! Los algoritmos SSH antiguos en la interfaz (véase [`crate::old_algorithms`]):
//! la casilla que los permite, en la ficha de un equipo o de una carpeta; lo
//! que ofrece una pestaña que no ha podido conectar por ellos, y la marca de la
//! que los está usando.

use egui::RichText;
use uuid::Uuid;

use super::desktop_view::DesktopState;
use super::{App, Tab, TabKind};
use crate::i18n::tr;
use crate::model::{Node, Tree};
use crate::old_algorithms::{self, Notes, Refused, Remedy, Used, What};
use crate::terminal::{ConnState, TerminalView};
use crate::theme::warn_color;
use crate::{HAS_OLD_ALGORITHMS, mask, trf};

/// Lo que supone usarlos. Se lee antes de permitirlos, se haga donde se haga.
fn risk() -> &'static str {
    tr(
        "Ya no son seguros: alguien con medios que esté en la red podría descifrar la conexión o \
         hacerse pasar por el equipo.",
    )
}

// ----------------------------------------------------------------------
// La casilla
// ----------------------------------------------------------------------

/// En la ficha de un equipo. `inherited` es lo que dice su carpeta, con el
/// nombre de la que lo dice.
pub(super) fn host_ui(
    ui: &mut egui::Ui,
    own: &mut Option<bool>,
    inherited: Option<&(String, bool)>,
) {
    permission_ui(
        ui,
        own,
        inherited,
        tr("Permitir algoritmos SSH antiguos"),
        None,
    );
}

/// En la de una carpeta, para sus equipos.
pub(super) fn folder_ui(
    ui: &mut egui::Ui,
    own: &mut Option<bool>,
    inherited: Option<&(String, bool)>,
) {
    permission_ui(
        ui,
        own,
        inherited,
        tr("Permitir algoritmos SSH antiguos con estos equipos"),
        Some(tr(
            "Vale para los equipos de la carpeta y de sus subcarpetas que no digan otra cosa.",
        )),
    );
}

/// Sin tocarla, la casilla dice lo que se hereda; solo se guarda si dice otra
/// cosa. La edición «SSH reforzada» no la enseña, y deja el valor como esté.
fn permission_ui(
    ui: &mut egui::Ui,
    own: &mut Option<bool>,
    inherited: Option<&(String, bool)>,
    label: &str,
    scope: Option<&str>,
) {
    if !HAS_OLD_ALGORITHMS {
        return;
    }
    let from = inherited
        .filter(|(_, allowed)| *allowed)
        .map(|(folder, _)| folder);
    let mut allowed = own.unwrap_or(from.is_some());
    let checkbox = ui.checkbox(&mut allowed, label).on_hover_ui(|ui| {
        ui.set_max_width(420.0);
        if let Some(scope) = scope {
            ui.label(scope);
        }
        ui.label(trf!(
            "Se añaden detrás de los de siempre: {list}. Un equipo que admita algo mejor lo \
             sigue usando.",
            list = old_algorithms::added()
        ));
    });
    if checkbox.changed() {
        *own = (allowed != from.is_some()).then_some(allowed);
    }
    ui.indent("old_algorithms", |ui| {
        ui.weak(format!(
            "{} {}",
            tr("Para equipos viejos que no admiten otra cosa."),
            risk()
        ));
        if let Some(folder) = from {
            ui.weak(if allowed {
                trf!("Los permite su carpeta «{folder}».", folder)
            } else {
                trf!("Su carpeta «{folder}» los permite, pero aquí no.", folder)
            });
        }
    });
}

// ----------------------------------------------------------------------
// La oferta de la pestaña que no ha podido conectar
// ----------------------------------------------------------------------

/// Dónde se queda el permiso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keep {
    /// En la ficha del equipo.
    Host,
    /// En la pestaña, porque el equipo no está guardado…
    Unsaved,
    /// …o porque su ficha es de quien publica la carpeta…
    Shared,
    /// …o del inventario que lo genera.
    Generated,
}

impl Keep {
    fn of(tree: &Tree, host: Uuid) -> Self {
        if tree.session(host).is_none() {
            Self::Unsaved
        } else if crate::share::is_shared(host) {
            Self::Shared
        } else if crate::inventory::origin(tree, host).is_some_and(|o| o.generated) {
            Self::Generated
        } else {
            Self::Host
        }
    }
}

/// Permitirlos con el equipo que no admite otra cosa y volver a conectar.
pub(super) struct Offer {
    refused: Refused,
    /// El equipo es un salto.
    hop: bool,
    /// Es la conexión del panel izquierdo de un explorador, con este equipo.
    left: Option<Uuid>,
    keep: Keep,
}

/// La de una pestaña, si es lo que le hace falta para conectar.
pub(super) fn offer(tab: &Tab, tree: &Tree) -> Option<Offer> {
    let session = tab.session.as_ref()?;
    let mut left = None;
    let refused = match &tab.kind {
        TabKind::Terminal(term) if matches!(term.state, ConnState::Closed(_)) => {
            term.algorithms.refused()
        }
        TabKind::Desktop(view) if matches!(view.state, DesktopState::Closed(_)) => {
            view.algorithms.refused()
        }
        TabKind::Follow(view) if !view.is_following() => view.algorithms.refused(),
        TabKind::Sftp(view) => view.refused().or_else(|| {
            left = view.left_session();
            view.left_refused()
        }),
        _ => None,
    }?;
    (refused.remedy == Remedy::Allow).then(|| Offer {
        hop: refused.host != left.unwrap_or(session.id),
        keep: Keep::of(tree, refused.host),
        left,
        refused,
    })
}

impl Offer {
    /// El nombre del equipo, tapado con el modo presentación.
    fn name(&self) -> String {
        mask::names(&self.refused.name).into_owned()
    }

    fn what(&self) -> String {
        if self.hop {
            trf!(
                "El salto «{name}» solo admite algoritmos SSH antiguos.",
                name = self.name()
            )
        } else if self.left.is_some() {
            trf!(
                "«{name}» solo admite algoritmos SSH antiguos.",
                name = self.name()
            )
        } else {
            tr("Este equipo solo admite algoritmos SSH antiguos.").to_string()
        }
    }

    fn action(&self) -> String {
        match self.keep {
            Keep::Host if self.hop || self.left.is_some() => {
                trf!("Permitirlos en «{name}» y reconectar", name = self.name())
            }
            Keep::Host => tr("Permitirlos en este equipo y reconectar").to_string(),
            _ => tr("Permitirlos solo en esta pestaña y reconectar").to_string(),
        }
    }

    fn scope(&self) -> String {
        match self.keep {
            Keep::Host => trf!(
                "Marca «Permitir algoritmos SSH antiguos» en la ficha de «{name}», donde se puede \
                 quitar",
                name = self.name()
            ),
            Keep::Unsaved => {
                tr("Este equipo no está guardado: el permiso se va con la pestaña").to_string()
            }
            Keep::Shared => tr(
                "Está en una carpeta compartida y su ficha no se puede cambiar: el permiso se va \
                 con la pestaña. Para que se quede, duplica el equipo y permítelos en la copia",
            )
            .to_string(),
            Keep::Generated => tr(
                "Lo genera un inventario y su ficha no se puede cambiar: el permiso se va con la \
                 pestaña. Para que se quede, permítelos en la carpeta del inventario",
            )
            .to_string(),
        }
    }

    /// La franja de la pestaña. `true` si se ha pulsado su botón.
    pub(super) fn banner(&self, ui: &mut egui::Ui) -> bool {
        egui::Frame::group(ui.style())
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(warn_color(), "🔓");
                    ui.label(format!("{} {}", self.what(), risk()))
                        .on_hover_text(self.refused.offers());
                    ui.button(self.action())
                        .on_hover_text(self.scope())
                        .clicked()
                })
                .inner
            })
            .inner
    }

    /// En la cabecera de un mosaico, donde no cabe la franja: el botón, y lo
    /// demás al pasar el ratón.
    pub(super) fn small_button(&self, ui: &mut egui::Ui) -> bool {
        ui.small_button(RichText::new("🔓").color(warn_color()))
            .on_hover_text(format!(
                "{}\n{} {}\n{}",
                self.action(),
                self.what(),
                risk(),
                self.scope()
            ))
            .clicked()
    }

    /// Deja puesto el permiso, de momento solo en la pestaña (véase [`keep`]).
    fn allow(&self, tab: &mut Tab) {
        let host = self.refused.host;
        if let Some(session) = &mut tab.session
            && !session.old_algorithms_here.contains(&host)
        {
            session.old_algorithms_here.push(host);
        }
    }
}

/// Lo que se ha permitido en la pestaña pasa a la ficha de cada equipo, si se
/// puede, cuando se ha conectado con él y ha hecho falta. `true`: hay que
/// guardar el árbol.
///
/// Hasta entonces no se sabe quién contesta. Si es otro que se hace pasar por
/// él, su clave no es la que se conocía y no se llega a conectar: lo que ha
/// pedido no puede quedarse apuntado en el equipo de verdad, que no lo necesita.
fn keep(tree: &mut Tree, tab: &mut Tab) -> bool {
    let Some(session) = tab.session.as_mut() else {
        return false;
    };
    if session.old_algorithms_here.is_empty() {
        return false;
    }
    let notes = match &tab.kind {
        TabKind::Terminal(term) => vec![&term.algorithms],
        TabKind::Desktop(view) => vec![&view.algorithms],
        TabKind::Follow(view) => vec![&view.algorithms],
        TabKind::Sftp(view) => view.algorithms(),
        _ => vec![],
    };
    let mut changed = false;
    session.old_algorithms_here.retain(|host| {
        let needed = notes.iter().any(|notes| notes.needed_by(*host));
        if !needed || Keep::of(tree, *host) != Keep::Host {
            return true;
        }
        if let Some(Node::Session(saved)) = tree.find_mut(*host) {
            saved.old_algorithms = Some(true);
            changed = true;
        }
        false
    });
    changed
}

impl App {
    /// Se ha aceptado lo que ofrecía la pestaña `tab`: se permiten y se vuelve
    /// a conectar.
    pub(super) fn allow_old_algorithms(&mut self, tab: u64, offer: Offer) {
        let Some(index) = self.tabs.iter().position(|t| t.id == tab) else {
            return;
        };
        offer.allow(&mut self.tabs[index]);
        match (offer.left, &mut self.tabs[index].kind) {
            (Some(left), TabKind::Sftp(view)) => view.requests.open_left = Some(left),
            _ => self.reconnect_tab_now(index),
        }
    }

    /// Guarda en las fichas lo que se ha permitido en las pestañas y ha servido
    /// para conectar. En cada fotograma.
    pub(super) fn keep_old_algorithms(&mut self) {
        let mut changed = false;
        for tab in &mut self.tabs {
            changed |= keep(&mut self.tree, tab);
        }
        if changed {
            self.save_tree();
        }
    }
}

// ----------------------------------------------------------------------
// La marca de la conexión que los usa
// ----------------------------------------------------------------------

/// Lo que le tiene que quedar libre a una cabecera para que la marca diga qué
/// es. Con menos va sin texto: en la de un terminal faltan por pintar sus
/// botones, y en las de un explorador y un mosaico empujaría los suyos.
const ROOM_FOR_TEXT: f32 = 900.0;

/// Para la cabecera de una pestaña conectada: no ocupa nada si no se usa
/// ninguno. Al pasar el ratón, con qué se ha conectado.
pub(super) fn badge(ui: &mut egui::Ui, algorithms: &Notes) {
    let used = algorithms.used();
    if used.is_empty() {
        return;
    }
    let text = if ui.available_width() < ROOM_FOR_TEXT {
        "🔓"
    } else {
        tr("🔓 SSH antiguo")
    };
    ui.colored_label(warn_color(), text)
        .on_hover_ui(|ui| used_ui(ui, &used));
}

/// La de un terminal.
pub(super) fn terminal_badge(ui: &mut egui::Ui, term: &TerminalView) {
    if term.is_connected() {
        // (Si va por la conexión de otra pestaña, lo que contó ella.)
        badge(
            ui,
            match &term.ssh {
                Some(connection) => &connection.algorithms,
                None => &term.algorithms,
            },
        );
    }
}

/// Con qué se ha conectado a cada equipo de la cadena que usa alguno.
fn used_ui(ui: &mut egui::Ui, used: &[Used]) {
    ui.set_max_width(420.0);
    ui.label(tr("La conexión usa algoritmos SSH antiguos."));
    ui.label(risk());
    for host in used {
        ui.add_space(4.0);
        ui.strong(mask::names(&host.name));
        for (what, name) in host.agreed.algorithms() {
            let name = old_algorithms::label(name);
            ui.label(match what {
                What::Exchange => trf!("Intercambio de claves: {name}", name),
                What::HostKey => trf!("Clave de host: {name}", name),
                What::Cipher => trf!("Cifrado: {name}", name),
                What::Mac => trf!("MAC: {name}", name),
            });
        }
    }
}

#[cfg(test)]
mod tests;
