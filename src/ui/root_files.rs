//! Los ficheros abiertos **como root** fuera del explorador: en el editor, en
//! «Seguir» y en «Comparar». Aquí está lo común a los tres: la marca que llevan
//! siempre a la vista y de dónde les viene el permiso, que es del panel con el
//! modo sudo encendido desde el que se abren (véase [`crate::sftp::root`]).

use egui::{Color32, RichText, Sense, TextStyle, TextWrapMode, WidgetText, vec2};

use super::sftp_view::FileRef;
use super::{App, TabKind};
use crate::i18n::tr;
use crate::model::Session;
use crate::sftp::root::{PaneLink, RootAccess};
use crate::trf;

/// La marca: con fondo, para que no se confunda con un texto cualquiera ni con
/// el aviso de un terminal que está en una shell de root. Devuelve su ancho.
/// (Pintada a su medida: un marco ocuparía todo el ancho en una columna
/// centrada.)
pub(super) fn badge(ui: &mut egui::Ui) -> f32 {
    let (fill, padding) = (crate::theme::warn_color(), vec2(6.0, 1.0));
    let text = WidgetText::from(RichText::new(tr("⚠ como root")).strong());
    let wrap = Some(TextWrapMode::Extend);
    let text = text.into_galley(ui, wrap, f32::INFINITY, TextStyle::Body);
    let (rect, response) = ui.allocate_exact_size(text.size() + 2.0 * padding, Sense::hover());
    ui.painter().rect_filled(rect, 4.0, fill);
    ui.painter()
        .galley_with_override_text_color(rect.min + padding, text, ink(fill));
    response.on_hover_text(tr(
        "Este fichero está abierto con permisos de root, porque se abrió desde un explorador \
         con el modo sudo encendido.",
    ));
    rect.width()
}

/// Negro o blanco, lo que mejor se lea sobre ese color.
fn ink(fill: Color32) -> Color32 {
    let [r, g, b, _] = fill.to_array().map(f32::from);
    if 0.299 * r + 0.587 * g + 0.114 * b > 140.0 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

/// El texto emergente de una pestaña, que también dice que es de root.
pub(super) fn tab_hint(as_root: bool, detail: &str) -> String {
    if as_root {
        trf!("Como root: {fichero}", fichero = detail)
    } else {
        detail.to_string()
    }
}

/// Qué se dice cuando se acaba la sesión de root de un fichero que se estaba
/// editando.
pub(super) fn lost_text(why: &str) -> String {
    trf!(
        "{why}, y este fichero estaba abierto como root. Lo que hayas escrito sigue aquí: al \
         guardar se vuelve a pedir permiso a sudo.",
        why
    )
}

impl App {
    /// El enlace con el panel de ese fichero, si lo está viendo como root: lo
    /// que se abra desde él va también como root.
    pub(super) fn root_link(&self, tab: u64, file: &FileRef) -> Option<PaneLink> {
        let tab = self.tabs.iter().find(|t| t.id == tab)?;
        match &tab.kind {
            TabKind::Sftp(view) => view.root_link(file),
            _ => None,
        }
    }

    /// El enlace con algún explorador que esté viendo ese equipo como root.
    pub(super) fn elevated_pane(&self, host: uuid::Uuid) -> Option<PaneLink> {
        self.tabs.iter().find_map(|tab| {
            let TabKind::Sftp(view) = &tab.kind else {
                return None;
            };
            let own = tab.session.as_ref().is_some_and(|s| s.id == host);
            let path = String::new();
            let right = own.then(|| FileRef::Tab(path.clone()));
            let left = FileRef::Host { id: host, path };
            let mut panes = right.into_iter().chain([left]);
            panes.find_map(|file| view.root_link(&file))
        })
    }

    /// Cómo abrir `path` como root en ese equipo.
    pub(super) fn root_access(&self, pane: PaneLink, session: &Session, path: &str) -> RootAccess {
        let endpoint = self.endpoint_for(session).ok().map(Box::new);
        let (name, target) = (session.display_name(), session.target());
        let host = if name == target {
            name
        } else {
            format!("{name} ({target})")
        };
        RootAccess::new(pane, endpoint, path.to_string(), host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Se lee con cualquier tema: el color de aviso puede ser claro u oscuro.
    #[test]
    fn the_mark_is_readable_on_any_theme() {
        assert_eq!(ink(Color32::from_rgb(0xff, 0xb8, 0x3d)), Color32::BLACK);
        assert_eq!(ink(Color32::from_rgb(0x8a, 0x4b, 0x00)), Color32::WHITE);
    }

    #[test]
    fn the_tab_says_when_it_is_root() {
        assert_eq!(
            tab_hint(false, "web-01 · /etc/hosts"),
            "web-01 · /etc/hosts"
        );
        assert_eq!(
            tab_hint(true, "web-01 · /etc/shadow"),
            "Como root: web-01 · /etc/shadow"
        );
    }
}
