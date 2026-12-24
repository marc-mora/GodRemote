//! El interruptor del modo presentación en la ventana de ajustes (véase
//! [`crate::mask`]). El atajo y el botón de la barra superior son la orden
//! «🕶 Modo presentación» de la paleta; el aviso de que está puesto sale en
//! la barra de estado (véase `super::status_bar`).

use crate::i18n::tr;
use crate::keymap;
use crate::theme::Settings;

/// Apartado «Modo presentación» de ⚙ Ajustes → General. Devuelve `true` si
/// se ha cambiado (hay que avisar a [`crate::mask`]).
pub(super) fn settings_section(ui: &mut egui::Ui, settings: &mut Settings) -> bool {
    ui.strong(tr("Modo presentación"));
    let changed = ui
        .checkbox(
            &mut settings.presentation,
            tr("Tapar los nombres de los equipos, los usuarios y las direcciones"),
        )
        .on_hover_text(tr(
            "Para compartir la pantalla en una reunión, grabar un vídeo o pedir ayuda: en toda la \
             aplicación salen «equipo-1», «usuario-1» y direcciones como 10.0.0.1, siempre las \
             mismas para el mismo equipo. Las notas de los equipos no se enseñan.",
        ))
        .changed();
    ui.weak(tr(
        "Solo cambia lo que se ve. Se conecta siempre con los datos de verdad, y tampoco cambian \
         lo que se copia al portapapeles, el registro de las sesiones, el informe de diagnóstico \
         ni lo que escribe el terminal: lo que el servidor saca por pantalla lo escribe él.",
    ));
    let shortcut = keymap::current().label(keymap::Action::Presentation);
    if shortcut.is_empty() {
        ui.weak(tr(
            "Se pone y se quita desde la paleta de órdenes («🕶 Modo presentación»); en ⚙ Ajustes \
             → Teclado se le puede poner un atajo.",
        ));
    } else {
        ui.weak(crate::trf!(
            "Se pone y se quita con {atajo}, desde la paleta de órdenes y pulsando su aviso en la \
             barra de estado.",
            atajo = shortcut
        ));
    }
    changed
}
