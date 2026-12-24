//! Conexiones temporales: una ficha con todo lo que tiene un equipo
//! (protocolo, usuario, autenticación —también una clave pegada—, puerto,
//! saltos, proxy, tmux…) que conecta **sin añadir nada al árbol**.
//!
//! Se llega a ella desde la pantalla de inicio («⌛ Conexión temporal…»),
//! desde el menú de la barra y desde la paleta de órdenes; y «Nueva sesión»
//! tiene su propio botón para conectar así con lo que haya en la ficha (los
//! dos preparan la sesión con [`SessionEditor::temporary_session`]).
//! Mientras está abierta, su pestaña se usa como cualquier otra; al cerrarla
//! no queda ni en el árbol, ni en los recientes, ni en los espacios de
//! trabajo, ni en las pestañas que se reabren al arrancar. Lo que se escriba
//! como contraseña vale solo para esa sesión (véase [`crate::temporary`],
//! que dice también qué es lo que sí queda).
//!
//! «Guardar en el árbol…» convierte la conexión en un equipo normal: pide
//! carpeta y nombre y, desde ese momento, es un equipo como los demás (sus
//! secretos sí pasan al baúl).

use crate::i18n::tr;
use crate::mask;
use crate::model::{Session, Tree};
use crate::theme::warn_color;
use crate::trf;
use crate::vault::Vault;

use super::editor::SessionEditor;
use super::util::masked_field;

/// Lo que la ventana pide hacer.
pub(super) enum TempResult {
    Open,
    Cancelled,
    /// Conectar sin guardar nada.
    Connect(Box<Session>),
    /// Guardada en el árbol: ya es un equipo normal; `connect` si además
    /// hay que conectar.
    Saved {
        session: Box<Session>,
        connect: bool,
    },
}

/// La ventana de una conexión temporal.
pub(super) struct TempConnect {
    editor: SessionEditor,
    error: Option<String>,
    /// Se ha pulsado «Guardar en el árbol…»: el formulario del nombre y la
    /// carpeta está abierto.
    saving: bool,
}

impl TempConnect {
    pub(super) fn new() -> Self {
        Self {
            editor: SessionEditor::temporary(Session::default()),
            error: None,
            saving: false,
        }
    }

    /// Conexión temporal que empieza con lo que se escribió en la conexión
    /// rápida de la pantalla de inicio.
    pub(super) fn with(session: Session) -> Self {
        Self {
            editor: SessionEditor::temporary(session),
            error: None,
            saving: false,
        }
    }

    /// La ficha, tal como está, para «🩺 Probar conexión…»: con lo escrito,
    /// que no está en ningún otro sitio. A medias también se prueba (el
    /// informe dice qué le falta).
    pub(super) fn take_diagnose(&mut self, tree: &Tree) -> Option<Session> {
        if !std::mem::take(&mut self.editor.diagnose) {
            return None;
        }
        let session = self.editor.temporary_session(tree);
        Some(session.unwrap_or_else(|_| Session {
            temporary: true,
            temporary_folder: self.editor.parent,
            ..self.editor.session.clone()
        }))
    }

    pub(super) fn set_embedded_rdp(&mut self, enabled: bool) {
        self.editor.embedded_rdp = enabled;
    }

    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        tree: &mut Tree,
        vault: &mut Option<Vault>,
    ) -> TempResult {
        let mut result = TempResult::Open;
        let mut open = true;
        let max_height = (ctx.content_rect().height() - 180.0).max(240.0);
        egui::Window::new(tr("Conexión temporal"))
            .id(egui::Id::unique("temp_connect"))
            .frame(super::chrome::window_frame(ctx))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(warn_color(), tr("⏳ No se guarda"));
                    ui.weak(tr("(ni en el árbol, ni en los recientes)"))
                        .on_hover_text(tr(
                            "La conexión vale mientras su pestaña esté abierta: no se reabre al \
                             arrancar y la contraseña que escribas se olvida al cerrarla. Sí se \
                             guardan la clave del servidor que aceptes y, si los tienes \
                             activados, el registro y la grabación de la sesión",
                        ));
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(max_height)
                    .show(ui, |ui| self.editor.body(ui, tree, vault));
                ui.add_space(6.0);
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, mask::message(error));
                }
                ui.separator();
                if self.saving {
                    if let Some(outcome) = self.save_form_ui(ui, tree, vault) {
                        result = outcome;
                    }
                    return;
                }
                ui.horizontal(|ui| {
                    if ui
                        .button(tr("Conectar"))
                        .on_hover_text(tr("Abre la pestaña sin añadir el equipo al árbol"))
                        .clicked()
                    {
                        match self.editor.temporary_session(tree) {
                            Ok(session) => result = TempResult::Connect(Box::new(session)),
                            Err(e) => self.error = Some(e),
                        }
                    }
                    if ui
                        .button(tr("Guardar en el árbol…"))
                        .on_hover_text(tr(
                            "Si al final resulta útil: pide carpeta y nombre y pasa a ser un \
                             equipo como los demás",
                        ))
                        .clicked()
                    {
                        self.saving = true;
                        self.error = None;
                    }
                    if ui.button(tr("Cancelar")).clicked() {
                        result = TempResult::Cancelled;
                    }
                    if super::diagnostics_view::icon_button(ui, tr("🩺 Probar conexión…"))
                        .on_hover_text(tr(
                            "Prueba la conexión con lo que hay en la ficha, sin guardarla",
                        ))
                        .clicked()
                    {
                        self.editor.diagnose = true;
                    }
                });
            });
        if !open {
            result = TempResult::Cancelled;
        }
        result
    }

    /// El formulario de «Guardar en el árbol…»: nombre y carpeta.
    fn save_form_ui(
        &mut self,
        ui: &mut egui::Ui,
        tree: &mut Tree,
        vault: &mut Option<Vault>,
    ) -> Option<TempResult> {
        let mut outcome = None;
        ui.label(tr("Guardar esta conexión en el árbol"));
        egui::Grid::new("temp_connect_save")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label(tr("Nombre"));
                masked_field(ui, &mut self.editor.session.name, mask::host, |field| {
                    field
                        .hint_text(tr("p. ej. web-01 (opcional)"))
                        .desired_width(260.0)
                });
                ui.end_row();
                ui.label(tr("Carpeta"));
                let folders = tree.folder_paths();
                let current = self
                    .editor
                    .parent
                    .and_then(|id| folders.iter().find(|(fid, _)| *fid == id))
                    .map(|(_, path)| mask::names(path).into_owned())
                    .unwrap_or_else(|| tr("(raíz)").into());
                egui::ComboBox::from_id_salt("temp_connect_folder")
                    .selected_text(current)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.editor.parent, None, tr("(raíz)"));
                        for (id, path) in &folders {
                            let path = mask::names(path);
                            ui.selectable_value(&mut self.editor.parent, Some(*id), path);
                        }
                    });
                ui.end_row();
            });
        if vault.is_some() {
            ui.weak(tr(
                "Al guardarla, la contraseña o la clave pegada que hayas escrito pasan al baúl.",
            ));
        }
        ui.horizontal(|ui| {
            let mut save = None;
            if ui.button(tr("Guardar")).clicked() {
                save = Some(false);
            }
            if ui.button(tr("Guardar y conectar")).clicked() {
                save = Some(true);
            }
            if ui.button(tr("Volver")).clicked() {
                self.saving = false;
                self.error = None;
            }
            if let Some(connect) = save {
                match self.save_to_tree(tree, vault) {
                    Ok(session) => {
                        outcome = Some(TempResult::Saved {
                            session: Box::new(session),
                            connect,
                        });
                    }
                    Err(e) => self.error = Some(e),
                }
            }
        });
        outcome
    }

    /// Guarda la conexión en el árbol: a partir de ahora es un equipo normal
    /// (y sus secretos, si los hay, pasan al baúl).
    fn save_to_tree(
        &mut self,
        tree: &mut Tree,
        vault: &mut Option<Vault>,
    ) -> Result<Session, String> {
        self.editor.temporary = false;
        self.editor.session.temporary = false;
        self.editor.session.secrets = None;
        match self.editor.commit(tree, vault) {
            Ok(()) => Ok(self.editor.session.clone()),
            Err(e) => {
                // Sigue siendo temporal: no se ha guardado nada.
                self.editor.temporary = true;
                Err(e)
            }
        }
    }
}

/// Lo que se dice de la pestaña de una conexión temporal al pasar el ratón
/// (su marca es el ⌛ que le pone `Tab::mark`).
pub(super) fn tab_hover() -> &'static str {
    tr(
        "Conexión temporal: no está en el árbol ni en los recientes, y la contraseña que \
         escribiste se olvida al cerrar la pestaña",
    )
}

impl super::App {
    /// La ventana de la conexión temporal, si está abierta.
    pub(super) fn temp_connect_ui(&mut self, ctx: &egui::Context) {
        let Some(window) = &mut self.temp_connect else {
            return;
        };
        window.set_embedded_rdp(crate::HAS_EMBEDDED_RDP && self.settings.rdp_embedded);
        let result = window.show(ctx, &mut self.tree, &mut self.vault);
        // «🩺 Probar conexión…» con lo que haya en la ficha.
        let tree = &self.tree;
        if let Some(session) = self
            .temp_connect
            .as_mut()
            .and_then(|window| window.take_diagnose(tree))
        {
            let folder = session.temporary_folder;
            self.open_diagnostics(session, folder, None);
        }
        match result {
            TempResult::Open => {}
            TempResult::Cancelled => self.temp_connect = None,
            TempResult::Connect(session) => {
                self.temp_connect = None;
                self.connect(*session, None);
            }
            TempResult::Saved { session, connect } => {
                self.temp_connect = None;
                self.selected = Some(session.id);
                self.save_tree();
                let session = self
                    .tree
                    .resolved_session(session.id)
                    .unwrap_or(*session.clone());
                self.notify(
                    trf!(
                        "«{name}» guardado en el árbol",
                        name = session.display_name()
                    ),
                    false,
                );
                if connect {
                    self.connect(session, None);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AuthMethod, Protocol};

    #[test]
    fn a_temporary_connection_never_reaches_the_tree() {
        let mut tree = Tree::default();
        let mut window = TempConnect::with(Session {
            host: "equipo".into(),
            username: "ana".into(),
            protocol: Protocol::Ssh,
            port: 22,
            ..Default::default()
        });
        let session = window.editor.temporary_session(&tree).unwrap();
        assert!(session.temporary);
        assert!(tree.session(session.id).is_none());
        assert!(tree.nodes.is_empty());
        // Y no se puede volver a ella desde los recientes.
        assert!(crate::recents::QuickHost::of(&session).is_none());

        // Lo que no vale, no conecta (y tampoco se guarda).
        window.editor.session.host.clear();
        assert!(window.editor.temporary_session(&tree).is_err());

        // «Guardar en el árbol…» la convierte en un equipo normal.
        window.editor.session.host = "equipo".into();
        window.editor.session.name = "web-01".into();
        let mut vault = None;
        let saved = window.save_to_tree(&mut tree, &mut vault).unwrap();
        assert!(!saved.temporary && saved.secrets.is_none());
        assert_eq!(
            tree.session(saved.id).map(|s| s.name.as_str()),
            Some("web-01")
        );
        assert!(crate::recents::QuickHost::of(&saved).is_some());
    }

    #[test]
    fn a_temporary_connection_never_offers_to_save_its_password() {
        let tree = Tree::default();
        let window = TempConnect::with(Session {
            host: "equipo".into(),
            username: "ana".into(),
            auth: AuthMethod::Password,
            ..Default::default()
        });
        let session = window.editor.temporary_session(&tree).unwrap();
        // Lo que se teclee al conectar no se puede guardar en el baúl.
        assert!(!session.can_save_secrets());
    }

    #[test]
    fn this_window_and_the_new_session_form_prepare_the_same() {
        let session = Session {
            name: " prueba ".into(),
            host: " 10.0.0.9 ".into(),
            username: "ana".into(),
            auth: AuthMethod::Agent,
            ..Default::default()
        };
        let mut form = SessionEditor::new(None);
        form.session = session.clone();
        let window = TempConnect::with(session);
        let tree = Tree::default();
        let prepared = form.temporary_session(&tree).unwrap();
        assert_eq!(prepared, window.editor.temporary_session(&tree).unwrap());
        assert_eq!(prepared.host, "10.0.0.9");
        assert!(prepared.temporary && prepared.temporary_folder.is_none());
    }

    #[test]
    fn testing_the_connection_keeps_it_temporary() {
        let tree = Tree::default();
        let mut window = TempConnect::with(Session {
            host: "equipo".into(),
            username: "ana".into(),
            auth: AuthMethod::Password,
            ..Default::default()
        });
        assert!(window.take_diagnose(&tree).is_none(), "no se ha pedido");
        window.editor.diagnose = true;
        let session = window.take_diagnose(&tree).unwrap();
        // Lo que se teclee al probar tampoco se ofrece guardarlo.
        assert!(session.temporary && !session.can_save_secrets());
        // A medias también se prueba: el informe dice qué falta.
        window.editor.session.host.clear();
        window.editor.diagnose = true;
        let session = window.take_diagnose(&tree).unwrap();
        assert!(session.temporary && session.host.is_empty());
    }
}
