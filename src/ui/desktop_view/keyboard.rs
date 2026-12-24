//! Teclado de un escritorio remoto en la interfaz: la elección de la
//! distribución del RDP integrado (en ⚙ Ajustes y en la ficha de cada
//! equipo) y los botones de la cabecera que envían lo que el sistema local
//! no deja capturar (Ctrl+Alt+Supr, la tecla Windows), con el de teclear lo
//! que no se puede pegar (véase `typing`).

use super::{DesktopView, KeyRelay, KnownPassword};
use crate::desktop::KeyCode;
use crate::i18n::tr;
use crate::rdp::keyboard::{self, AUTO, LAYOUTS};
use crate::trf;

/// «La de este equipo», con la que se ha averiguado si ya se sabe.
fn this_computer(ui: &egui::Ui) -> String {
    let ctx = ui.ctx().clone();
    match keyboard::detected_lately(move || ctx.request_repaint()) {
        Some(Some((detected, _))) => {
            trf!("La de este equipo: {layout}", layout = detected.describe())
        }
        Some(None) => trf!(
            "La de este equipo (no se ha podido averiguar: {layout})",
            layout = keyboard::US.label()
        ),
        None => tr("La de este equipo").to_string(),
    }
}

/// La lista de distribuciones, tras las opciones de `first` (valor y
/// texto).
fn layout_combo(ui: &mut egui::Ui, id: &str, choice: &mut String, first: &[(&str, String)]) {
    let selected = first
        .iter()
        .find(|(value, _)| value == choice)
        .map(|(_, text)| text.clone())
        .or_else(|| keyboard::by_id(choice).map(|l| l.label().to_string()))
        .unwrap_or_else(|| first[0].1.clone());
    egui::ComboBox::from_id_salt(id)
        .selected_text(selected)
        .width(260.0)
        .height(400.0)
        .show_ui(ui, |ui| {
            for (value, text) in first {
                ui.selectable_value(choice, value.to_string(), text);
            }
            ui.separator();
            for layout in &LAYOUTS {
                ui.selectable_value(choice, layout.id.to_string(), layout.label());
            }
        });
}

/// El ajuste general (⚙ Ajustes): distribución que anuncia el cliente RDP
/// integrado. Vacío: la de este equipo.
pub fn keyboard_setting(ui: &mut egui::Ui, choice: &mut String, enabled: bool) {
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal(|ui| {
            ui.label(tr("Distribución de teclado para RDP:"));
            let first = [("", this_computer(ui))];
            layout_combo(ui, "rdp_keyboard_setting", choice, &first);
        })
        .response
        .on_hover_text(tr(
            "La que se anuncia al equipo remoto al conectar con el cliente integrado: con ella \
             se teclea el texto. De fábrica, la de este equipo. Cada equipo puede tener la suya \
             en su ficha («Teclado»).",
        ));
    });
}

/// Fila «Teclado» de la ficha de un equipo RDP (cliente integrado). Vacío:
/// la de los ajustes; [`AUTO`]: la de este equipo.
pub fn keyboard_row(ui: &mut egui::Ui, choice: &mut String) {
    ui.label(tr("Teclado"));
    ui.horizontal(|ui| {
        let first = [
            ("", tr("La de los ajustes").to_string()),
            (AUTO, this_computer(ui)),
        ];
        layout_combo(ui, "rdp_keyboard_host", choice, &first);
    })
    .response
    .on_hover_text(tr(
        "Distribución de teclado que se anuncia a este equipo, en lugar de la de ⚙ Ajustes. Si \
         en el equipo remoto sale otra cosa de lo que tecleas, elige aquí la que use su sesión.",
    ));
    ui.end_row();
}

impl DesktopView {
    /// Botones de la cabecera para lo que el sistema local no deja enviar:
    /// Ctrl+Alt+Supr y la tecla Windows. Y «Teclear» y la distribución de
    /// teclado anunciada, si la sesión la ha dicho. `password` dice si hay
    /// una contraseña de este equipo; devuelve si se ha pedido teclearla.
    pub fn key_buttons(
        &mut self,
        ui: &mut egui::Ui,
        password: impl FnOnce() -> KnownPassword,
    ) -> bool {
        let mut help = tr("Envía Ctrl+Alt+Supr al equipo remoto").to_string();
        if self.keys.ctrl_alt_end {
            help.push_str("\n\n");
            help.push_str(tr(
                "Dentro de la sesión, también con Ctrl+Alt+Fin (como en el cliente de Windows).",
            ));
        }
        // (Mientras se teclea un texto, nada más llega al equipo remoto.)
        let idle = !self.is_typing();
        if ui
            .add_enabled(idle, egui::Button::new(tr("Ctrl+Alt+Supr")))
            .on_hover_text(help)
            .clicked()
        {
            self.send_combo(&[KeyCode::Control, KeyCode::Alt, KeyCode::Delete]);
            self.request_focus();
        }
        if ui
            .add_enabled(idle, egui::Button::new("⊞ Win"))
            .on_hover_text(tr("Pulsa la tecla Windows en el equipo remoto"))
            .clicked()
        {
            self.send_combo(&[KeyCode::Meta]);
            self.request_focus();
        }
        let type_password = self.typing_buttons(ui, password);
        // (Mientras teclea, su sitio es para el progreso.)
        if let Some((short, name)) = &self.keyboard
            && idle
        {
            ui.weak(format!("⌨ {short}")).on_hover_text(trf!(
                "Distribución de teclado anunciada al equipo remoto: {name}. Se cambia en ⚙ \
                 Ajustes o en la ficha del equipo.",
                name
            ));
        }
        type_password
    }

    /// Ctrl+Alt+Fin envía Ctrl+Alt+Supr (en RDP, como el cliente de
    /// Windows).
    pub fn set_ctrl_alt_end(&mut self, on: bool) {
        self.keys.ctrl_alt_end = on;
    }
}

impl KeyRelay {
    /// Envía Ctrl+Alt+Supr: antes se sueltan en el remoto los modificadores
    /// (con Ctrl+Alt pulsados en local no lo están allí, pero por si acaso).
    pub(super) fn secure_attention(&mut self, send: &mut dyn FnMut(crate::desktop::DesktopInput)) {
        for key in [KeyCode::Shift, KeyCode::Control, KeyCode::Alt] {
            if self.pressed.contains(&key.keysym()) {
                self.key(key, false, send);
            }
        }
        Self::combo(&[KeyCode::Control, KeyCode::Alt, KeyCode::Delete], send);
    }
}
