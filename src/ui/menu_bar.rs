//! La barra superior, pintada según la disposición elegida en ⚙ Ajustes →
//! Menú ([`crate::menu_layout`]): los botones y menús de fábrica, las
//! acciones de la paleta que se hayan puesto, los grupos (menús con nombre;
//! dentro de otro grupo, submenús) y los separadores.
//!
//! Dentro de un menú, cada botón de fábrica sale como una entrada más: los
//! que en la barra llevan flecha («📁 Carpeta», «💻 Terminal local») y los
//! que ya son menús, como submenús. Las acciones enseñan ahí su atajo de
//! teclado (⚙ Ajustes → Teclado).
//!
//! Aquí está también el catálogo de las acciones que se pueden poner.

use egui::{Button, RichText, Ui};

use super::folder_editor::FolderEditor;
use super::keys_view::KeysWindow;
use super::macros_view::MacrosWindow;
use super::palette_view::{Command, Palette, PaletteAction, PaletteItem};
use super::settings_view::SettingsWindow;
use super::tunnels_view::TunnelsWindow;
use super::{App, VaultDialog, chrome};
use crate::i18n::tr;
use crate::keymap;
use crate::menu_layout::{Builtin, Entry, Group, Item};
use crate::theme::ok_color;
use crate::tunnel_manager::RunState;
use crate::vault::Vault;
use crate::{mark, trf};

/// Lo que hace una acción de la barra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuAction {
    /// Abrir la paleta de órdenes.
    Palette,
    Command(Command),
}

/// Una acción que se puede poner en la barra.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ActionInfo {
    /// Nombre con el que se guarda (no se traduce). Los de las acciones con
    /// atajo son los de [`keymap::Action::id`].
    pub id: &'static str,
    pub icon: &'static str,
    /// Su texto, sin traducir (`tr` al pintarlo).
    pub label: &'static str,
    pub action: MenuAction,
}

impl ActionInfo {
    /// El icono y el texto, en el idioma en uso.
    pub fn title(&self) -> String {
        format!("{} {}", self.icon, tr(self.label))
    }

    /// La acción del mapa de teclas con la que comparte atajo, si la hay.
    pub fn shortcut(&self) -> Option<keymap::Action> {
        let MenuAction::Command(command) = self.action else {
            return Some(keymap::Action::Palette);
        };
        Some(match command {
            Command::LocalTerminal => keymap::Action::NewTerminal,
            Command::CloseTab => keymap::Action::CloseTab,
            Command::ReopenTab => keymap::Action::ReopenTab,
            Command::NextTab => keymap::Action::NextTab,
            Command::PreviousTab => keymap::Action::PreviousTab,
            Command::SearchTerminal => keymap::Action::Search,
            Command::PreviousPrompt => keymap::Action::PreviousPrompt,
            Command::NextPrompt => keymap::Action::NextPrompt,
            Command::Browser => keymap::Action::Browser,
            Command::Console => keymap::Action::Console,
            Command::Presentation => keymap::Action::Presentation,
            Command::Activity => keymap::Action::Activity,
            _ => return None,
        })
    }
}

/// Las órdenes de la paleta que se pueden poner en la barra, en el orden en
/// que se ofrecen.
const COMMANDS: [Command; 54] = [
    Command::NewSession,
    Command::TempConnect,
    Command::NewFolder,
    Command::NewInventory,
    Command::RefreshInventories,
    Command::LocalTerminal,
    Command::Console,
    Command::CloseTab,
    Command::ReopenTab,
    Command::NextTab,
    Command::PreviousTab,
    Command::ToggleSplit,
    Command::ToggleBroadcast,
    Command::SearchTerminal,
    Command::PreviousPrompt,
    Command::NextPrompt,
    Command::CopyLastOutput,
    Command::EditRemoteFile,
    Command::ToggleCast,
    Command::PlayCast,
    Command::RunOnFolder,
    Command::Dashboard,
    Command::Triggers,
    Command::History,
    Command::Tunnels,
    Command::Snippets,
    Command::NewSnippet,
    Command::RecordSnippet,
    Command::Keys,
    Command::XServer,
    Command::LocalContainers,
    Command::Containers,
    Command::Browser,
    Command::RecordingsFolder,
    Command::SaveWorkspace,
    Command::Workspaces,
    Command::Themes,
    Command::Settings,
    Command::Transfer,
    Command::Sync,
    Command::Shares,
    Command::CopyTasks,
    Command::WatchedFiles,
    Command::Presentation,
    Command::Activity,
    Command::VaultLock,
    Command::VaultUnlock,
    Command::VaultContents,
    Command::VaultPassword,
    Command::VaultCreate,
    Command::DetachTab,
    Command::AttachTab,
    Command::About,
    Command::WhatsNew,
];

/// El nombre guardado, el icono y el texto de cada orden de la paleta.
/// (Una orden nueva de [`Command`] tiene que tener aquí los suyos —sin
/// ella, este `match` no compila— y estar en [`COMMANDS`] para ofrecerse.)
fn command_info(command: Command) -> (&'static str, &'static str, &'static str) {
    match command {
        Command::About => ("acerca_de", "ℹ", mark!("Acerca de")),
        Command::WhatsNew => ("novedades", "✨", mark!("Novedades")),
        Command::DetachTab => (
            "desacoplar_pestana",
            "🖥",
            mark!("Desacoplar la pestaña en una ventana"),
        ),
        Command::AttachTab => (
            "volver_a_la_principal",
            "⬅",
            mark!("Volver a la ventana principal"),
        ),
        Command::NewSession => ("nuevo_equipo", "➕", mark!("Nuevo equipo…")),
        Command::TempConnect => (
            "conexion_temporal",
            "⌛",
            mark!("Conexión temporal (no se guarda)…"),
        ),
        Command::NewFolder => ("nueva_carpeta", "📁", mark!("Nueva carpeta…")),
        Command::NewInventory => (
            "nueva_carpeta_inventario",
            "🗄",
            mark!("Nueva carpeta de inventario"),
        ),
        Command::RefreshInventories => (
            "actualizar_inventarios",
            "🔄",
            mark!("Actualizar las carpetas de inventario"),
        ),
        Command::LocalTerminal => ("terminal_local", "💻", mark!("Abrir un terminal local")),
        Command::CloseTab => ("cerrar_pestana", "🗙", mark!("Cerrar la pestaña")),
        Command::ReopenTab => ("reabrir_pestana", "🔄", mark!("Reabrir la pestaña cerrada")),
        Command::NextTab => ("pestana_siguiente", "➡", mark!("Pestaña siguiente")),
        Command::PreviousTab => ("pestana_anterior", "⬅", mark!("Pestaña anterior")),
        Command::ToggleSplit => (
            "vista_dividida",
            "⊞",
            mark!("Vista dividida: varios terminales a la vez"),
        ),
        Command::ToggleBroadcast => (
            "difusion",
            "📢",
            mark!("Activar la difusión: escribir en varios terminales"),
        ),
        Command::SearchTerminal => ("buscar_en_terminal", "🔍", mark!("Buscar en el terminal")),
        Command::PreviousPrompt => ("indicador_anterior", "⬆", mark!("Ir al indicador anterior")),
        Command::NextPrompt => (
            "indicador_siguiente",
            "⬇",
            mark!("Ir al indicador siguiente"),
        ),
        Command::CopyLastOutput => (
            "copiar_ultima_salida",
            "📋",
            mark!("Copiar la salida de la última orden"),
        ),
        Command::EditRemoteFile => (
            "editar_fichero_remoto",
            "📝",
            mark!("Editar un fichero remoto…"),
        ),
        Command::ToggleCast => ("grabar_sesion", "🎬", mark!("Grabar esta sesión")),
        Command::PlayCast => (
            "reproducir_grabacion",
            "▶",
            mark!("Reproducir una grabación…"),
        ),
        Command::RunOnFolder => (
            "ejecutar_en_carpeta",
            "⚡",
            mark!("Ejecutar una orden en los equipos de una carpeta…"),
        ),
        Command::Dashboard => (
            "panel_estado",
            "📊",
            mark!("Panel de estado de los equipos de una carpeta"),
        ),
        Command::Triggers => ("disparadores", "🔔", mark!("Disparadores")),
        Command::History => ("historial", "🕘", mark!("Historial de órdenes")),
        Command::Tunnels => ("tuneles", "🔀", mark!("Túneles")),
        Command::Snippets => ("snippets", "⚡", mark!("Snippets y atajos")),
        Command::Keys => ("claves", "🔑", mark!("Claves SSH")),
        Command::XServer => ("servidor_x", "🖥", mark!("Servidor X: abrir su pestaña")),
        Command::SaveWorkspace => (
            "guardar_espacio",
            "💾",
            mark!("Guardar lo abierto como espacio de trabajo…"),
        ),
        Command::Workspaces => ("espacios", "📑", mark!("Gestionar los espacios de trabajo")),
        Command::Themes => ("temas", "🎨", mark!("Temas")),
        Command::Settings => ("ajustes", "⚙", mark!("Ajustes")),
        Command::Transfer => (
            "importar_copias",
            "📦",
            mark!("Importar equipos o hacer una copia de seguridad"),
        ),
        Command::Sync => (
            "sincronizacion",
            "🔄",
            mark!("Sincronización entre mis equipos"),
        ),
        Command::Shares => (
            "carpetas_compartidas",
            "👥",
            mark!("Carpetas compartidas con compañeros"),
        ),
        Command::CopyTasks => (
            "copias_programadas",
            "🕘",
            mark!("Copias programadas de carpetas"),
        ),
        Command::WatchedFiles => (
            "ficheros_vigilados",
            "👁",
            mark!("Ficheros del servidor que se vigilan"),
        ),
        Command::Presentation => (
            keymap::Action::Presentation.id(),
            "🕶",
            mark!("Modo presentación: tapar nombres, usuarios y direcciones"),
        ),
        Command::Activity => (
            keymap::Action::Activity.id(),
            "⏱",
            mark!("Panel de actividad: lo que está pasando ahora"),
        ),
        // Solo está unos días al año: no se ofrece para la barra.
        Command::Greeting => (
            "felicitacion",
            "🎄",
            mark!("Ver la felicitación de estas fechas"),
        ),
        Command::VaultLock => ("bloquear_baul", "🔒", mark!("Bloquear el baúl")),
        Command::VaultUnlock => ("desbloquear_baul", "🔓", mark!("Desbloquear el baúl…")),
        Command::VaultContents => ("ver_baul", "🔐", mark!("Ver lo guardado en el baúl")),
        Command::NewSnippet => ("nuevo_snippet", "➕", mark!("Nuevo snippet…")),
        Command::RecordSnippet => (
            "grabar_snippet",
            "⏺",
            mark!("Grabar un snippet tecleando en el terminal activo"),
        ),
        Command::LocalContainers => (
            "contenedores_locales",
            "🐳",
            mark!("Contenedores de este equipo…"),
        ),
        Command::Containers => (
            "contenedores",
            "🐳",
            mark!("Contenedores del equipo de este terminal…"),
        ),
        Command::RecordingsFolder => (
            "carpeta_grabaciones",
            "📂",
            mark!("Abrir la carpeta de las grabaciones"),
        ),
        Command::VaultPassword => (
            "contrasena_baul",
            "🔑",
            mark!("Cambiar la contraseña maestra del baúl…"),
        ),
        Command::VaultCreate => ("crear_baul", "🔐", mark!("Crear baúl…")),
        Command::Browser => (
            keymap::Action::Browser.id(),
            "🌐",
            mark!("Navegador del equipo de este terminal"),
        ),
        Command::Console => (
            keymap::Action::Console.id(),
            "🗗",
            mark!("Otra consola aquí"),
        ),
    }
}

/// Todas las acciones que se pueden poner en la barra, en el orden en que
/// se ofrecen.
pub(super) fn actions() -> Vec<ActionInfo> {
    let palette = ActionInfo {
        id: keymap::Action::Palette.id(),
        icon: "🔍",
        label: mark!("Abrir la paleta de órdenes"),
        action: MenuAction::Palette,
    };
    let commands = COMMANDS.into_iter().map(|command| {
        let (id, icon, label) = command_info(command);
        ActionInfo {
            id,
            icon,
            label,
            action: MenuAction::Command(command),
        }
    });
    std::iter::once(palette).chain(commands).collect()
}

/// Una acción por su nombre guardado.
pub(super) fn action(id: &str) -> Option<ActionInfo> {
    actions().into_iter().find(|a| a.id == id)
}

/// El texto de un grupo en la barra (su nombre es del usuario: no se
/// traduce, y con el modo presentación se tapa lo que se conozca).
pub(super) fn group_title(group: &Group) -> String {
    if group.name.is_empty() {
        format!("{} {}", group.icon, tr("Grupo sin nombre"))
            .trim()
            .to_string()
    } else {
        crate::mask::names(&group.title()).into_owned()
    }
}

/// Un botón con el atajo de una acción a la derecha (en los menús).
fn with_shortcut<'a>(button: Button<'a>, action: Option<keymap::Action>) -> Button<'a> {
    let text = action
        .map(|a| keymap::current().first(a))
        .unwrap_or_default();
    if text.is_empty() {
        button
    } else {
        button.shortcut_text(text)
    }
}

/// Un botón de la barra o una entrada de menú: si se ha pulsado. (En un
/// menú, pulsarlo lo cierra.)
fn clicked(ui: &mut Ui, label: impl Into<egui::WidgetText>, hover: &str, in_menu: bool) -> bool {
    let clicked = ui.button(label).on_hover_text(hover).clicked();
    if clicked && in_menu {
        ui.close();
    }
    clicked
}

/// Las otras shells del equipo y los contenedores locales: el menú de la
/// flecha de «💻 Terminal local».
fn shell_entries(
    ui: &mut Ui,
    chosen: &mut Option<crate::shells::ShellProfile>,
    containers: &mut bool,
) {
    for shell in crate::shells::detect() {
        if ui
            .button(&shell.name)
            .on_hover_text(crate::mask::names(&shell.command))
            .clicked()
        {
            *chosen = Some(shell);
            ui.close();
        }
    }
    ui.separator();
    if ui.button(tr("🐳 Contenedores de este equipo…")).clicked() {
        *containers = true;
        ui.close();
    }
}

impl App {
    /// Los botones y menús de la barra superior, en el orden y con los
    /// grupos elegidos.
    pub(super) fn menu_bar(&mut self, ui: &mut Ui) {
        let bar = self.settings.top_bar.bar(|id| action(id).is_some());
        for entry in &bar {
            self.bar_entry(ui, entry, false);
        }
    }

    fn bar_entry(&mut self, ui: &mut Ui, entry: &Entry, in_menu: bool) {
        match &entry.item {
            Item::Builtin(id) => {
                if let Some(builtin) = Builtin::from_id(id) {
                    self.builtin_entry(ui, builtin, in_menu);
                }
            }
            Item::Action(id) => {
                if let Some(info) = action(id) {
                    self.action_entry(ui, &info, in_menu);
                }
            }
            Item::Group(group) => {
                ui.menu_button(group_title(group), |ui| {
                    ui.set_min_width(220.0);
                    if group.items.is_empty() {
                        ui.weak(tr("Grupo vacío"));
                    }
                    for child in &group.items {
                        self.bar_entry(ui, child, true);
                    }
                });
            }
            Item::Separator => {
                ui.separator();
            }
            Item::Unknown(_) => {}
        }
    }

    /// Uno de los botones o menús de fábrica, que hace lo mismo que siempre.
    fn builtin_entry(&mut self, ui: &mut Ui, builtin: Builtin, in_menu: bool) {
        let label = tr(builtin.label());
        match builtin {
            Builtin::Session => {
                if clicked(ui, label, tr("Nueva sesión SSH / SFTP / RDP"), in_menu) {
                    self.editor = Some(self.new_session(self.target_folder()));
                }
            }
            Builtin::Folder => self.folder_entry(ui, in_menu),
            Builtin::LocalTerminal => self.local_terminal_entry(ui, in_menu),
            Builtin::Keys => {
                if clicked(ui, label, tr("Gestionar claves SSH"), in_menu) {
                    self.keys_window = Some(KeysWindow::default());
                }
            }
            Builtin::Snippets => self.macros_menu(ui),
            Builtin::Tools => self.term_tools_menu(ui),
            Builtin::Tunnels => self.tunnels_entry(ui, in_menu),
            Builtin::Workspaces => self.workspaces_menu(ui),
            Builtin::Themes => {
                if clicked(ui, label, tr("Cambiar o personalizar el aspecto"), in_menu) {
                    self.open_themes_window();
                }
            }
            Builtin::Settings => {
                let hover =
                    tr("Todas las preferencias, por categorías y con buscador, y «Acerca de»");
                if clicked(ui, label, hover, in_menu) {
                    self.settings_window = Some(SettingsWindow::default());
                }
            }
            Builtin::Vault => self.vault_menu(ui),
        }
    }

    /// «📁 Carpeta»: en la barra, con su flecha (carpeta de inventario); en
    /// un menú, un submenú con las dos.
    fn folder_entry(&mut self, ui: &mut Ui, in_menu: bool) {
        let label = tr(Builtin::Folder.label());
        let hover = tr("Nueva carpeta de equipos");
        if !in_menu {
            if ui
                .add(chrome::split_main(ui, label))
                .on_hover_text(hover)
                .clicked()
            {
                self.folder_editor = Some(FolderEditor::new(self.target_folder()));
            }
            self.inventory_toolbar(ui);
            return;
        }
        let mut chosen = None;
        ui.menu_button(label, |ui| {
            if ui
                .button(tr("📁 Nueva carpeta"))
                .on_hover_text(hover)
                .clicked()
            {
                chosen = Some(Command::NewFolder);
            }
            if ui
                .button(tr("🗄 De inventario…"))
                .on_hover_text(tr(
                    "Una carpeta cuyos equipos salen de Ansible, AWS, Azure, Google Cloud o \
                     Proxmox y se actualizan solos",
                ))
                .clicked()
            {
                chosen = Some(Command::NewInventory);
            }
            if chosen.is_some() {
                ui.close();
            }
        });
        if let Some(command) = chosen {
            self.run_command(command);
        }
    }

    /// «💻 Terminal local»: en la barra, con la flecha de las demás shells;
    /// en un menú, un submenú con todo.
    fn local_terminal_entry(&mut self, ui: &mut Ui, in_menu: bool) {
        let label = tr(Builtin::LocalTerminal.label());
        let mut open = false;
        // Las demás shells del equipo, para una sola pestaña.
        let mut chosen = None;
        let mut containers = false;
        if in_menu {
            ui.menu_button(label, |ui| {
                let button = with_shortcut(Button::new(label), Some(keymap::Action::NewTerminal));
                if ui.add(button).clicked() {
                    open = true;
                    ui.close();
                }
                ui.separator();
                shell_entries(ui, &mut chosen, &mut containers);
            });
        } else {
            open = ui.add(chrome::split_main(ui, label)).clicked();
            let (menu, _) =
                chrome::split_arrow(ui, |ui| shell_entries(ui, &mut chosen, &mut containers));
            menu.on_hover_text(tr("Abrir un terminal local con otra shell"));
        }
        if open {
            self.open_local_terminal();
        }
        if let Some(shell) = chosen {
            self.open_local_shell(&shell.name, &shell.command);
        }
        if containers {
            self.open_local_containers();
        }
    }

    /// «🔀 Túneles», con los que están en marcha (en verde) o fallando (en
    /// rojo).
    fn tunnels_entry(&mut self, ui: &mut Ui, in_menu: bool) {
        let active = self
            .tunnel_runs
            .values()
            .filter(|run| run.running.state == RunState::Active)
            .count();
        let failed = self
            .tunnel_runs
            .values()
            .any(|run| matches!(run.running.state, RunState::Failed(_)));
        let mut label = RichText::new(match active {
            0 => tr("🔀 Túneles").to_string(),
            n => trf!("🔀 Túneles ({n})", n),
        });
        if failed {
            label = label.color(ui.visuals().error_fg_color);
        } else if active > 0 {
            label = label.color(ok_color());
        }
        let hover = tr("Túneles SSH que se inician y se detienen sin abrir un terminal");
        if clicked(ui, label, hover, in_menu) {
            self.tunnels_window = Some(TunnelsWindow::new(&self.tunnel_store));
        }
    }

    /// «🔐 Baúl»: bloquear, ver lo guardado y cambiar la contraseña; o
    /// desbloquearlo, o crearlo.
    fn vault_menu(&mut self, ui: &mut Ui) {
        let vault_exists = Vault::exists(&crate::paths::vault_file());
        ui.menu_button(tr(Builtin::Vault.label()), |ui| {
            if self.vault.is_some() {
                if ui.button(tr("Bloquear")).clicked() {
                    self.vault = None;
                    ui.close();
                }
                if ui.button(tr("Ver lo guardado…")).clicked() {
                    self.vault_window = Some(Default::default());
                    ui.close();
                }
                if ui.button(tr("Cambiar contraseña maestra…")).clicked() {
                    self.vault_dialog = Some(VaultDialog::Change {
                        password: String::new(),
                        confirm: String::new(),
                        error: None,
                    });
                    ui.close();
                }
            } else if vault_exists {
                if ui.button(tr("Desbloquear…")).clicked() {
                    self.vault_dialog = Some(VaultDialog::Unlock {
                        password: String::new(),
                        error: None,
                        focus: true,
                    });
                    ui.close();
                }
            } else if ui.button(tr("Crear baúl…")).clicked() {
                self.vault_dialog = Some(VaultDialog::Create {
                    password: String::new(),
                    confirm: String::new(),
                    error: None,
                });
                ui.close();
            }
        });
    }

    /// Una acción de la paleta: en la barra, un botón (su atajo, al pasar el
    /// ratón); en un menú, una entrada con su atajo a la derecha.
    fn action_entry(&mut self, ui: &mut Ui, info: &ActionInfo, in_menu: bool) {
        let mut button = Button::new(self.action_title(info));
        if in_menu {
            button = with_shortcut(button, info.shortcut());
        }
        let mut response = ui
            .add_enabled(self.action_enabled(info.action), button)
            .on_disabled_hover_text(tr("Ahora no se puede usar"));
        let shortcut = info
            .shortcut()
            .map(|a| keymap::current().label(a))
            .unwrap_or_default();
        if !in_menu && !shortcut.is_empty() {
            response = response.on_hover_text(shortcut);
        }
        if response.clicked() {
            if in_menu {
                ui.close();
            }
            match info.action {
                MenuAction::Palette => self.palette = Some(Palette::default()),
                MenuAction::Command(command) => self.run_command(command),
            }
        }
    }

    /// El texto de una acción: el de las que se encienden y se apagan dice
    /// lo que hará (como en la paleta).
    fn action_title(&self, info: &ActionInfo) -> String {
        let on = match info.action {
            MenuAction::Command(Command::ToggleSplit) if self.split.enabled => {
                tr("Quitar la vista dividida")
            }
            MenuAction::Command(Command::ToggleBroadcast) if self.broadcast.enabled => {
                tr("Desactivar la difusión")
            }
            MenuAction::Command(Command::ToggleCast) if self.active_cast() == Some(true) => {
                tr("Terminar la grabación de esta sesión")
            }
            MenuAction::Command(Command::RecordSnippet) if self.recording_snippet() => {
                tr("Detener la grabación y guardar el snippet…")
            }
            _ => return info.title(),
        };
        format!("{} {on}", info.icon)
    }

    /// Si una acción tiene sentido ahora (con un terminal, con el baúl
    /// abierto…); si no, sale apagada.
    fn action_enabled(&self, action: MenuAction) -> bool {
        let MenuAction::Command(command) = action else {
            return true;
        };
        let terminal = self.active_terminal_view().is_some();
        match command {
            Command::CloseTab => !self.tabs.is_empty(),
            Command::ReopenTab => self.last_closed_title().is_some(),
            Command::NextTab | Command::PreviousTab => self.tabs.len() > 1,
            Command::SearchTerminal
            | Command::PreviousPrompt
            | Command::NextPrompt
            | Command::CopyLastOutput
            | Command::ToggleBroadcast => terminal,
            Command::ToggleCast => self.active_cast().is_some(),
            Command::EditRemoteFile => self.can_edit_remote(),
            Command::VaultLock | Command::VaultContents => self.vault.is_some(),
            Command::VaultUnlock => {
                self.vault.is_none() && Vault::exists(&crate::paths::vault_file())
            }
            Command::XServer => self.settings.x_server.embedded,
            Command::RecordSnippet => self.connected_terminal(),
            Command::Containers => self.active_tab_has_containers(),
            Command::Console => self.active_tab_offers_console(),
            Command::VaultPassword => self.vault.is_some(),
            Command::VaultCreate => {
                self.vault.is_none() && !Vault::exists(&crate::paths::vault_file())
            }
            _ => true,
        }
    }

    /// La pestaña activa es un terminal conectado.
    fn connected_terminal(&self) -> bool {
        self.active_terminal_view()
            .is_some_and(|t| t.is_connected())
    }

    /// La pestaña activa puede abrir otra consola por su conexión.
    fn active_tab_offers_console(&self) -> bool {
        let tab = self.tabs.get(self.active);
        tab.is_some_and(super::tab_strip::offers_console)
    }

    /// Se está grabando un snippet en el terminal activo.
    fn recording_snippet(&self) -> bool {
        self.active_terminal_view()
            .is_some_and(|t| t.is_recording())
    }

    /// En la paleta, lo que antes solo estaba en los menús de la barra:
    /// así llega a todo aunque se oculten.
    pub(super) fn bar_palette_items(&self, items: &mut Vec<PaletteItem>) {
        let mut add = |command: Command, detail: &str| {
            let (_, _, label) = command_info(command);
            items.push(PaletteItem {
                kind: mark!("Acción"),
                label: tr(label).to_string(),
                detail: detail.to_string(),
                action: PaletteAction::Command(command),
            });
        };
        add(Command::NewSnippet, "");
        if self.connected_terminal() {
            if self.recording_snippet() {
                add(Command::RecordSnippet, tr("grabando"));
            } else {
                add(Command::RecordSnippet, "");
            }
        }
        add(Command::LocalContainers, "Docker, Podman, Kubernetes");
        if self.active_tab_has_containers() {
            add(Command::Containers, "Docker, Podman, Kubernetes");
        }
        if self.active_tab_has_browser() {
            add(Command::Browser, tr("todo su tráfico por el servidor"));
        }
        if self.active_tab_offers_console() {
            add(
                Command::Console,
                &keymap::current().label(keymap::Action::Console),
            );
        }
        add(Command::RecordingsFolder, "asciicast, .cast");
        if self.vault.is_some() {
            add(Command::VaultPassword, "");
        } else if !Vault::exists(&crate::paths::vault_file()) {
            add(Command::VaultCreate, tr("contraseñas guardadas"));
        }
    }

    /// Las órdenes que antes solo estaban en los menús de la barra.
    pub(super) fn run_bar_command(&mut self, command: Command) {
        match command {
            Command::NewSnippet => self.macros_window = Some(MacrosWindow::new_snippet()),
            Command::RecordSnippet => {
                let mut finished = None;
                if let Some(term) = self.active_terminal() {
                    if term.is_recording() {
                        finished = Some(term.stop_recording());
                    } else {
                        term.start_recording();
                        term.request_focus();
                    }
                }
                if let Some(bytes) = finished {
                    self.finish_recording(bytes);
                }
            }
            Command::Browser => self.open_browser_for_active_tab(),
            Command::Console => self.open_console_from_tab(self.active),
            Command::LocalContainers => self.open_local_containers(),
            Command::Containers => self.open_containers_for_active_tab(),
            Command::RecordingsFolder => {
                let dir = self.settings.log.dir();
                let _ = std::fs::create_dir_all(&dir);
                if let Err(e) = crate::paths::open_with_system(&dir) {
                    self.notify(
                        trf!(
                            "No se pudo abrir {ruta}: {error}",
                            ruta = dir.display(),
                            error = e
                        ),
                        true,
                    );
                }
            }
            Command::VaultPassword if self.vault.is_some() => {
                self.vault_dialog = Some(VaultDialog::Change {
                    password: String::new(),
                    confirm: String::new(),
                    error: None,
                });
            }
            Command::VaultCreate if !Vault::exists(&crate::paths::vault_file()) => {
                self.vault_dialog = Some(VaultDialog::Create {
                    password: String::new(),
                    confirm: String::new(),
                    error: None,
                });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
