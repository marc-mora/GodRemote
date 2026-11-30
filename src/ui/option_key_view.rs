//! El ajuste «Tecla Opción (macOS)»: si Opción escribe los caracteres de
//! la distribución o funciona como Meta (véase `crate::keymap::OptionKey`).
//! Solo sale en macOS: en Windows y Linux esos caracteres van con AltGr y
//! Alt es siempre Meta.

use crate::i18n::tr;
use crate::keymap::{OptionKey, System};
use crate::theme::Settings;

/// Su fila en la ventana de ajustes (nada fuera de macOS).
pub fn option_key_ui(ui: &mut egui::Ui, settings: &mut Settings) {
    if System::current() == System::Mac {
        option_key_row(ui, &mut settings.option_key);
    }
}

fn option_key_row(ui: &mut egui::Ui, option: &mut OptionKey) {
    ui.horizontal(|ui| {
        ui.label(tr("Tecla Opción (macOS)"));
        egui::ComboBox::from_id_salt("option_key")
            .selected_text(tr(option.label()))
            .show_ui(ui, |ui| {
                for choice in OptionKey::ALL {
                    ui.selectable_value(option, choice, tr(choice.label()));
                }
            });
    })
    .response
    .on_hover_text(tr(
        "«Escribe caracteres»: Opción+tecla escribe lo que da la distribución del teclado (en \
         un Mac español, Opción+2 es @ y Opción+1 es |), como Terminal.app e iTerm2; los \
         atajos con Alt no actúan con esas teclas. «Funciona como Meta»: Opción+tecla envía \
         Esc y la tecla (Opción+b es Esc b), para los atajos de bash y emacs. Es de este \
         equipo: no se sincroniza.",
    ));
}
