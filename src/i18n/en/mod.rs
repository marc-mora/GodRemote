//! Traducciones al inglés: pares (texto en español, texto en inglés),
//! repartidos por zonas del programa para que cada fichero sea manejable.
//! La prueba `every_text_has_its_translation` vigila que no falte ni sobre
//! ninguno y que los huecos `{nombre}` coincidan. Un mismo texto puede estar
//! en dos tablas (lo usan dos zonas), siempre que se traduzca igual.

mod activity;
mod activity_panel;
mod backend;
mod base;
mod bitwarden;
mod browser;
mod changed_key;
mod checks;
mod conexiones;
mod connect_all;
mod console;
mod containers;
mod credentials;
mod datos;
mod detach;
mod diagnostics;
mod ftp;
mod greeting;
mod hosts_bulk;
mod images;
mod inventory;
mod launch;
mod links;
mod masked;
mod menu_editor;
mod net_profiles;
mod notes;
mod old_algorithms;
mod presentation;
mod private_keys;
mod rdp;
mod rdp_cursor;
mod rdp_extra;
mod reconectar;
mod remote_editor;
mod resaltado;
mod root;
mod search_boxes;
mod server_bar_hosts;
mod server_details;
mod settings_window;
mod sftp_cortes;
mod sftp_drop;
mod sftp_extra;
mod sftp_follow;
mod sftp_panes;
mod sftp_select;
mod shortcuts;
mod small_fixes;
mod status_bar;
mod sync;
mod system_notices;
mod tabs_follow;
mod tags;
mod temporary;
mod terminal_extra;
mod terminal_more;
mod terminal_paint;
mod terminal_select;
mod terminal_zoom;
mod tmux;
mod tree_look;
mod typing;
mod ui_main;
mod ui_tools;
mod ui_views;
mod unlock;
mod update_notice;
mod updater;
mod vault_reuse;
mod watch_file;
mod whats_new;
mod window_look;
mod workspaces;

/// Una tabla de traducciones.
pub(super) type Table = &'static [(&'static str, &'static str)];

pub(super) fn tables() -> &'static [Table] {
    &[
        activity::T,
        activity_panel::T,
        backend::T,
        base::T,
        bitwarden::T,
        browser::T,
        changed_key::T,
        checks::T,
        conexiones::T,
        connect_all::T,
        console::T,
        containers::T,
        credentials::T,
        datos::T,
        detach::T,
        diagnostics::T,
        ftp::T,
        greeting::T,
        hosts_bulk::T,
        images::T,
        inventory::T,
        launch::T,
        links::T,
        masked::T,
        menu_editor::T,
        net_profiles::T,
        old_algorithms::T,
        notes::T,
        presentation::T,
        private_keys::T,
        rdp::T,
        rdp_cursor::T,
        rdp_extra::T,
        reconectar::T,
        remote_editor::T,
        search_boxes::T,
        resaltado::T,
        root::T,
        server_bar_hosts::T,
        server_details::T,
        settings_window::T,
        sftp_cortes::T,
        sftp_drop::T,
        sftp_extra::T,
        sftp_follow::T,
        sftp_panes::T,
        sftp_select::T,
        shortcuts::T,
        small_fixes::T,
        status_bar::T,
        sync::T,
        system_notices::T,
        tabs_follow::T,
        tags::T,
        temporary::T,
        terminal_extra::T,
        terminal_more::T,
        terminal_paint::T,
        terminal_select::T,
        terminal_zoom::T,
        tmux::T,
        tree_look::T,
        typing::T,
        ui_main::T,
        ui_tools::T,
        ui_views::T,
        unlock::T,
        update_notice::T,
        updater::T,
        vault_reuse::T,
        watch_file::T,
        whats_new::T,
        window_look::T,
        workspaces::T,
    ]
}
