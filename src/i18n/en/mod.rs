//! Traducciones al inglés: pares (texto en español, texto en inglés),
//! repartidos por zonas del programa para que cada fichero sea manejable.
//! La prueba `every_text_has_its_translation` vigila que no falte ni sobre
//! ninguno y que los huecos `{nombre}` coincidan. Un mismo texto puede estar
//! en dos tablas (lo usan dos zonas), siempre que se traduzca igual.

mod backend;
mod base;
mod checks;
mod containers;
mod inventory;
mod launch;
mod rdp;
mod remote_editor;
mod sftp_extra;
mod sync;
mod tags;
mod tmux;
mod ui_main;
mod ui_tools;
mod ui_views;
mod unlock;

/// Una tabla de traducciones.
pub(super) type Table = &'static [(&'static str, &'static str)];

pub(super) fn tables() -> &'static [Table] {
    &[
        base::T,
        backend::T,
        checks::T,
        containers::T,
        inventory::T,
        launch::T,
        rdp::T,
        remote_editor::T,
        sftp_extra::T,
        sync::T,
        tags::T,
        tmux::T,
        ui_main::T,
        ui_tools::T,
        ui_views::T,
        unlock::T,
    ]
}
