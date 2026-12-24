//! Lo que se ve del portapapeles desde el servidor (OSC 52) y de la
//! navegación por órdenes (OSC 133) fuera del propio terminal: la pregunta
//! de «Preguntar», la sección de los ajustes y las entradas de la paleta.
//! (La lógica está en `crate::terminal`.)

use egui::{Pos2, Rect};

use super::palette_view::Command;
use super::{App, TabKind};
use crate::i18n::tr;
use crate::terminal::osc::ClipboardPolicy;
use crate::terminal::{Integration, TerminalView};
use crate::trf;

/// La pregunta cuando el servidor quiere copiar algo al portapapeles y los
/// ajustes dicen «Preguntar». No se queda con el teclado: se contesta con
/// el ratón, y mientras tanto el terminal sigue funcionando. Devuelve la
/// respuesta, si la hay.
pub fn clipboard_question(ui: &mut egui::Ui, rect: Rect, text: &str) -> Option<bool> {
    let mut answer = None;
    let width = 460.0_f32.min(rect.width() - 24.0).max(200.0);
    egui::Area::new(ui.scope_id().with("osc52_question"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(rect.center().x - width / 2.0, rect.top() + 8.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(width);
                ui.label(trf!(
                    "📋 El servidor quiere copiar {n} caracteres al portapapeles",
                    n = text.chars().count()
                ));
                // Un vistazo a lo que es: la primera línea, recortada.
                let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
                let mut preview: String = first.chars().take(120).collect();
                if preview.chars().count() < text.chars().count() {
                    preview.push('…');
                }
                let preview: String = preview
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect();
                let preview = egui::RichText::new(crate::mask::foreign(&preview));
                ui.add(egui::Label::new(preview.monospace().weak()).truncate());
                ui.horizontal(|ui| {
                    if ui.button(tr("Permitir")).clicked() {
                        answer = Some(true);
                    }
                    if ui.button(tr("No permitir")).clicked() {
                        answer = Some(false);
                    }
                    ui.weak(tr("(se puede cambiar en ⚙ Ajustes)"));
                });
            });
        });
    answer
}

/// Sección de la ventana de ajustes.
pub fn settings_section(ui: &mut egui::Ui, settings: &mut Integration) {
    ui.strong(tr("Terminal: portapapeles del servidor y órdenes"));
    ui.horizontal(|ui| {
        ui.label(tr("Portapapeles desde el servidor (OSC 52)"));
        egui::ComboBox::from_id_salt("osc52_policy")
            .selected_text(settings.clipboard.label())
            .show_ui(ui, |ui| {
                for policy in ClipboardPolicy::ALL {
                    ui.selectable_value(&mut settings.clipboard, policy, policy.label());
                }
            });
    })
    .response
    .on_hover_text(tr(
        "Los programas del servidor (vim, tmux…) pueden poner texto en el portapapeles de \
         este equipo, nunca leerlo. Dentro de tmux hace falta «set -g set-clipboard on» en \
         ~/.tmux.conf",
    ));
    ui.checkbox(
        &mut settings.result_marks,
        tr("Marcar en el margen cómo terminó cada orden"),
    )
    .on_hover_text(tr(
        "Verde si terminó bien (código 0) y roja si no. Hace falta que la shell marque sus \
         órdenes (OSC 133)",
    ));
    // Con los atajos que tengan asignados (⚙ Ajustes → Teclado).
    let keymap = crate::keymap::current();
    let keys = |action| match keymap.first(action) {
        none if none.is_empty() => tr("(sin atajo)").to_string(),
        shortcut => shortcut,
    };
    ui.weak(trf!(
        "{previous} y {next} saltan al indicador anterior y al siguiente, y el menú del botón \
         derecho copia la salida de una orden. Las dos cosas necesitan que la shell marque sus \
         órdenes (OSC 133): fish 4 y PowerShell lo hacen solas; bash y zsh, con un fragmento \
         en su fichero de arranque.",
        previous = keys(crate::keymap::Action::PreviousPrompt),
        next = keys(crate::keymap::Action::NextPrompt)
    ));
}

/// Sección de los ajustes para las imágenes en el terminal (sixel, kitty e
/// iTerm2), junto a la de arriba.
pub fn images_section(ui: &mut egui::Ui, enabled: &mut bool) {
    ui.strong(tr("Terminal: imágenes"));
    ui.checkbox(
        enabled,
        tr("Mostrar imágenes en el terminal (sixel, kitty, iTerm2)"),
    )
    .on_hover_text(tr(
        "Los programas del servidor o de la shell local (chafa, img2sixel, timg, kitten \
         icat, imgcat…) pueden mostrar imágenes dentro del terminal. Desactivado, se \
         descartan y el terminal no anuncia que entiende sixel",
    ));
    ui.weak(tr(
        "Con el botón derecho sobre una imagen se puede copiar o guardar. Dentro de tmux, \
         sixel funciona solo (tmux 3.4 o posterior); kitty e iTerm2 necesitan \
         «set -g allow-passthrough on» en ~/.tmux.conf.",
    ));
}

/// Entradas de la paleta para el terminal activo: (texto, detalle, acción).
pub(super) fn palette_entries(term: &TerminalView) -> Vec<(&'static str, String, Command)> {
    let needs = (!term.shell_marks_known())
        .then(|| tr("necesita que la shell marque sus órdenes (OSC 133)").to_string());
    let keymap = crate::keymap::current();
    vec![
        (
            tr("Ir al indicador anterior"),
            needs
                .clone()
                .unwrap_or_else(|| keymap.label(crate::keymap::Action::PreviousPrompt)),
            Command::PreviousPrompt,
        ),
        (
            tr("Ir al indicador siguiente"),
            needs
                .clone()
                .unwrap_or_else(|| keymap.label(crate::keymap::Action::NextPrompt)),
            Command::NextPrompt,
        ),
        (
            tr("Copiar la salida de la última orden"),
            needs.unwrap_or_default(),
            Command::CopyLastOutput,
        ),
    ]
}

impl App {
    /// El terminal de la pestaña activa, si lo es.
    pub(super) fn active_terminal_view(&self) -> Option<&TerminalView> {
        match self.tabs.get(self.active).map(|t| &t.kind) {
            Some(TabKind::Terminal(term)) => Some(term),
            _ => None,
        }
    }

    /// Las acciones de la paleta sobre las órdenes del terminal activo.
    pub(super) fn term_integration_command(&mut self, command: Command) {
        let Some(TabKind::Terminal(term)) = self.tabs.get_mut(self.active).map(|t| &mut t.kind)
        else {
            return;
        };
        match command {
            Command::PreviousPrompt => term.prompt_shortcut(true),
            Command::NextPrompt => term.prompt_shortcut(false),
            Command::CopyLastOutput => {
                term.copy_last_output();
            }
            _ => {}
        }
    }
}
