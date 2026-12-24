//! Ventana general de ajustes: a la izquierda, las categorías; a la derecha,
//! los apartados de la elegida, con su propio desplazamiento; y arriba un
//! buscador que, mientras tiene algo escrito, enseña en su lugar todos los
//! apartados que coinciden, agrupados por categoría (véase `catalog`). La
//! última categoría es «Acerca de».
//!
//! La categoría elegida se recuerda en los ajustes de este equipo
//! («categoria_ajustes», que no se sincroniza).

mod catalog;
// (`proxy_fields` lo usan también los perfiles de red.)
pub(in crate::ui) mod sections;
#[cfg(test)]
mod tests;

pub use catalog::Category;
use catalog::{Item, Search};
use egui::{Align2, FontId, Key, Modifiers, RichText, Sense, TextStyle, Ui, pos2, vec2};

use crate::i18n::tr;
use crate::theme::Settings;
use crate::trf;
use crate::ui::number::Number;

/// Tamaño de la ventana la primera vez que se abre (luego, el que se le
/// dé, mientras GodRemote siga abierto).
const DEFAULT_SIZE: egui::Vec2 = vec2(880.0, 620.0);
/// Lo más pequeña que se puede hacer: a la derecha de las categorías caben
/// todavía las filas más anchas (unos 500 puntos, lo que tenía la ventana
/// de antes).
const MIN_SIZE: egui::Vec2 = vec2(780.0, 400.0);

/// Lo que la ventana pide a la aplicación.
#[derive(Default)]
pub struct SettingsRequest {
    /// Abrir los ajustes de la barra de información del servidor.
    pub open_server_bar: bool,
    /// Abrir esta carpeta en el explorador de archivos.
    pub open_folder: Option<std::path::PathBuf>,
    /// Abrir la ventana de importación y copias de seguridad.
    pub open_transfer: bool,
    /// Abrir la ventana de sincronización entre equipos.
    pub open_sync: bool,
    /// Abrir la ventana de carpetas compartidas con compañeros.
    pub open_shares: bool,
    /// Abrir la ventana de las copias programadas de carpetas.
    pub open_copy_tasks: bool,
    /// Abrir la ventana de los informes de fallo.
    pub open_crashes: bool,
    /// Abrir la pestaña de las novedades.
    pub open_whats_new: bool,
    /// Abrir la ventana de temas (tema, tema automático y letra).
    pub open_themes: bool,
    /// Arrancar el servidor X integrado y mostrar su pestaña.
    pub open_x_server: bool,
    /// Guardar en el baúl esta contraseña del proxy (vacía: borrarla).
    pub proxy_password: Option<String>,
    /// Abrir la ventana de los perfiles de red.
    pub open_net_profiles: bool,
    /// Activar u olvidar el desbloqueo del baúl con el sistema.
    pub os_unlock: Option<super::os_unlock_view::Order>,
}

/// Lo que la ventana necesita saber del baúl para la contraseña del proxy.
#[derive(Clone, Copy)]
pub struct ProxyVault {
    /// El baúl está abierto.
    pub open: bool,
    /// Ya hay una contraseña del proxy guardada.
    pub stored: bool,
}

#[derive(Default)]
pub struct SettingsWindow {
    /// Contraseña del proxy que se está escribiendo.
    proxy_password: String,
    /// Desbloquear el baúl con el sistema.
    os_unlock: super::os_unlock_view::SettingsPart,
    /// Registro de los enlaces ssh://… en el sistema.
    links: super::launch_view::LinksState,
    /// Herramienta de Bitwarden: su comprobación.
    bitwarden: super::bitwarden_view::SettingsPart,
    /// Navegador tunelizado: su comprobación y el borrado de los perfiles.
    browser: super::browser_view::SettingsPart,
    /// Teclado: el editor de los atajos.
    keymap: super::keymap_view::KeymapEditor,
    /// Menú: el editor de la barra superior.
    menu: super::menu_editor::MenuEditor,
    /// Terminal: las reglas de resaltado.
    highlight: super::highlight_view::HighlightPart,
    /// Minutos del bloqueo del baúl mientras está elegido «solo al cerrar».
    vault_minutes: u32,
    /// «Acerca de».
    about: super::about_view::AboutPart,
    /// Lo escrito en el buscador.
    query: String,
    /// La categoría que se enseña, si no es la recordada en los ajustes (al
    /// abrir «Acerca de» desde la paleta o la barra).
    shown: Option<Category>,
    /// Llevar el teclado al buscador (Ctrl+F).
    focus_search: bool,
    /// Traer la ventana al frente.
    raise: bool,
}

impl SettingsWindow {
    /// Abierta en una categoría (sin cambiar la que se recuerda).
    pub fn at(category: Category) -> Self {
        Self {
            shown: Some(category),
            ..Self::default()
        }
    }

    /// Ya abierta: pasa a esa categoría (sin búsqueda) y se trae al frente.
    pub fn go_to(&mut self, category: Category) {
        self.shown = Some(category);
        self.query.clear();
        self.raise = true;
    }

    /// Está esperando la combinación de un atajo: los atajos no deben
    /// actuar mientras tanto.
    pub fn capturing(&self) -> bool {
        self.keymap.capturing()
    }

    /// La categoría que se enseña.
    fn current(&self, settings: &Settings) -> Category {
        self.shown
            .or_else(|| Category::from_id(&settings.settings_category))
            .unwrap_or(Category::General)
    }

    /// Se elige una categoría: se enseña, sin búsqueda, y se recuerda.
    fn choose(&mut self, category: Category, settings: &mut Settings) {
        self.shown = None;
        self.query.clear();
        settings.settings_category = category.id().to_string();
    }

    /// Devuelve (sigue abierta, han cambiado los ajustes, peticiones).
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        settings: &mut Settings,
        vault: ProxyVault,
        hosts: super::browser_view::ProfileHosts<'_>,
    ) -> (bool, bool, SettingsRequest) {
        let mut open = true;
        let before = settings.clone();
        let mut request = SettingsRequest::default();
        // (En una pantalla pequeña, lo que quepa.)
        let screen = ctx.content_rect().size();
        let size = DEFAULT_SIZE.min(screen - vec2(40.0, 90.0)).max(MIN_SIZE);
        egui::Window::new(tr("Ajustes"))
            .id(egui::Id::unique("settings_window"))
            .frame(super::chrome::window_frame(ctx))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_pos([240.0, 50.0])
            .default_size(size)
            .min_size(MIN_SIZE)
            .show(ctx, |ui| {
                if std::mem::take(&mut self.raise) {
                    ui.ctx().move_to_top(ui.layer_id());
                }
                self.search_shortcut(ui);
                self.search_bar(ui);
                ui.add_space(6.0);
                let search = Search::new(&self.query);
                let current = self.current(settings);
                egui::Panel::left("settings_categories")
                    .resizable(false)
                    .exact_size(sidebar_width(ui))
                    .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                        right: 8,
                        ..Default::default()
                    }))
                    .show(ui, |ui| {
                        self.categories_ui(ui, settings, current, search.as_ref());
                    });
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.inner_margin(egui::Margin {
                        left: 14,
                        ..Default::default()
                    }))
                    .show(ui, |ui| {
                        // Cada categoría (y la búsqueda) con su desplazamiento.
                        let salt = match &search {
                            Some(_) => "busqueda",
                            None => current.id(),
                        };
                        egui::ScrollArea::vertical()
                            .id_salt(("settings_content", salt))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                // (Un poco de margen para la barra de
                                // desplazamiento: que no tape el texto.)
                                ui.set_max_width(ui.available_width() - 12.0);
                                match &search {
                                    Some(search) => {
                                        self.results_ui(
                                            ui,
                                            search,
                                            settings,
                                            vault,
                                            hosts,
                                            &mut request,
                                        );
                                    }
                                    None => self.items_ui(
                                        ui,
                                        current.items(),
                                        settings,
                                        vault,
                                        hosts,
                                        &mut request,
                                    ),
                                }
                            });
                    });
            });
        (open, *settings != before, request)
    }

    /// Ctrl+F (⌘F) con la ventana delante y el teclado en ella (o en
    /// ninguna parte) lleva al buscador.
    fn search_shortcut(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let layer = ui.layer_id();
        let on_top = ctx.top_layer_id() == Some(layer);
        let keyboard_here = ctx
            .memory(|m| m.focused())
            .is_none_or(|id| ctx.read_response(id).is_none_or(|r| r.layer_id == layer));
        if !on_top || !keyboard_here {
            return;
        }
        let pressed = ui.input_mut(|i| {
            let exact = i.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key { key: Key::F, pressed: true, modifiers, .. }
                        if modifiers.command_only()
                )
            });
            exact && i.consume_key(Modifiers::COMMAND, Key::F)
        });
        if pressed {
            self.focus_search = true;
        }
    }

    /// El buscador, a todo lo ancho (con la cruz que lo borra a la derecha,
    /// si hay algo escrito).
    fn search_bar(&mut self, ui: &mut Ui) {
        let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            let mut clear = !self.query.is_empty()
                && super::chrome::close_button(ui)
                    .on_hover_text(tr("Borrar la búsqueda"))
                    .clicked();
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .id_salt("settings_search")
                    .hint_text(tr("🔍 Buscar en los ajustes (Ctrl+F)"))
                    .desired_width(ui.available_width()),
            );
            if std::mem::take(&mut self.focus_search) {
                edit.request_focus();
            }
            // Escape borra lo escrito (y vuelve a la categoría que había).
            clear |= edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape));
            if clear {
                self.query.clear();
            }
        });
    }

    /// La columna de las categorías. Mientras se busca, ninguna está
    /// elegida: cada una dice cuántos apartados coinciden (las que no
    /// tienen ninguno, apagadas), y pulsar una deja la búsqueda.
    fn categories_ui(
        &mut self,
        ui: &mut Ui,
        settings: &mut Settings,
        current: Category,
        search: Option<&Search>,
    ) {
        egui::ScrollArea::vertical()
            .id_salt("settings_categories_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for category in Category::ALL {
                    if category.items().next().is_none() {
                        continue;
                    }
                    let found = search.map(|s| s.found(category).len());
                    let selected = search.is_none() && category == current;
                    if category_button(ui, category, selected, found).clicked() {
                        self.choose(category, settings);
                    }
                }
            });
    }

    /// Lo que coincide con la búsqueda, por categorías.
    fn results_ui(
        &mut self,
        ui: &mut Ui,
        search: &Search,
        settings: &mut Settings,
        vault: ProxyVault,
        hosts: super::browser_view::ProfileHosts<'_>,
        request: &mut SettingsRequest,
    ) {
        let mut any = false;
        for category in Category::ALL {
            let found = search.found(category);
            if found.is_empty() {
                continue;
            }
            if any {
                ui.add_space(18.0);
            }
            any = true;
            let title = RichText::new(format!("{}  {}", category.icon(), tr(category.label())))
                .size(ui.text_style_height(&TextStyle::Body) + 3.0)
                .strong();
            let heading = ui
                .add(egui::Label::new(title).sense(Sense::click()))
                .on_hover_text(tr("Ir a esta categoría"));
            if heading.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if heading.clicked() {
                self.choose(category, settings);
            }
            ui.separator();
            self.items_ui(ui, found, settings, vault, hosts, request);
        }
        if !any {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(tr("Nada coincide")).strong());
                ui.weak(trf!(
                    "Ningún ajuste habla de «{busqueda}». Prueba con otra palabra.",
                    busqueda = self.query.trim()
                ));
            });
        }
    }

    /// Unos apartados, con una raya entre los que empiezan uno nuevo.
    fn items_ui(
        &mut self,
        ui: &mut Ui,
        items: impl IntoIterator<Item = Item>,
        settings: &mut Settings,
        vault: ProxyVault,
        hosts: super::browser_view::ProfileHosts<'_>,
        request: &mut SettingsRequest,
    ) {
        for (n, item) in items.into_iter().enumerate() {
            if n > 0 {
                if item.starts_section() {
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(2.0);
                } else {
                    ui.add_space(6.0);
                }
            }
            self.item_ui(ui, item, settings, vault, hosts, request);
        }
    }

    /// Un apartado.
    fn item_ui(
        &mut self,
        ui: &mut Ui,
        item: Item,
        settings: &mut Settings,
        vault: ProxyVault,
        hosts: super::browser_view::ProfileHosts<'_>,
        request: &mut SettingsRequest,
    ) {
        match item {
            // --- General --------------------------------------------------
            Item::Language => sections::language_ui(ui, &mut settings.language),
            Item::Startup => {
                ui.checkbox(
                    &mut settings.restore_tabs,
                    tr("Al arrancar, reabrir las pestañas que había al cerrar"),
                );
                super::workspaces_view::startup_note(ui, settings);
            }
            Item::Protections => {
                ui.strong(tr("Protecciones"));
                ui.checkbox(
                    &mut settings.confirm_paste,
                    tr("Preguntar antes de pegar varias líneas en un terminal"),
                )
                .on_hover_text(tr(
                    "En una shell cada línea se ejecuta según llega: el aviso enseña lo que hay \
                     en el portapapeles antes de enviarlo",
                ));
                ui.checkbox(
                    &mut settings.confirm_close,
                    tr("Preguntar antes de cerrar pestañas con sesiones conectadas"),
                )
                .on_hover_text(tr(
                    "También al salir de GodRemote con sesiones conectadas o túneles en marcha",
                ));
            }
            Item::Presentation => {
                if super::presentation_view::settings_section(ui, settings) {
                    crate::mask::set(settings.presentation);
                }
            }
            Item::Updates => {
                ui.strong(tr("Actualizaciones"));
                super::update_view::settings_part(ui, settings);
            }
            Item::SystemNotices => super::system_notice_view::settings_section(ui, settings),
            Item::CrashReports => super::crash_view::settings_section(ui, request),
            Item::Links => super::launch_view::links_section(ui, settings, &mut self.links),

            // --- Apariencia -----------------------------------------------
            Item::Themes => {
                ui.strong(tr("Temas y letra"));
                ui.weak(tr(
                    "El tema (o el automático, que sigue al modo claro u oscuro del sistema), \
                     sus colores y la letra y su tamaño se eligen en la ventana de temas.",
                ));
                if ui
                    .button(tr("🎨 Temas…"))
                    .on_hover_text(tr("Cambiar o personalizar el aspecto"))
                    .clicked()
                {
                    request.open_themes = true;
                }
            }
            Item::TitleBar => {
                ui.strong(tr("Ventana"));
                super::titlebar::settings_ui(ui, settings);
            }
            Item::Tabs => {
                ui.strong(tr("Pestañas"));
                ui.checkbox(
                    &mut settings.activity_notice,
                    tr("Destacar las pestañas con algo nuevo sin ver"),
                )
                .on_hover_text(tr(
                    "La pestaña se resalta cuando recibe algo mientras miras otra, y lleva una \
                     campana si su terminal la ha hecho sonar",
                ));
            }
            Item::Tree => super::tree_look_view::settings_section(ui, &mut settings.tree_marks),

            // --- Terminal -------------------------------------------------
            Item::LocalShell => sections::local_shell_section(ui, settings),
            Item::Integration => {
                super::term_integration_view::settings_section(ui, &mut settings.term_integration);
            }
            Item::Images => {
                super::term_integration_view::images_section(ui, &mut settings.term_images);
            }
            Item::Highlight => {
                sections::highlight_section(ui, &mut settings.highlight, &mut settings.link_click);
                self.highlight.ui(ui, &mut settings.highlight);
            }
            Item::Keyboard => {
                self.keymap.ui(ui, settings);
                super::option_key_view::option_key_ui(ui, settings);
            }

            // --- Conexiones -----------------------------------------------
            Item::Connection => {
                ui.strong(tr("Conexión"));
                ui.horizontal(|ui| {
                    ui.checkbox(
                        &mut settings.reconnect,
                        tr(
                            "Reconectar los terminales y las pestañas SFTP que pierdan la \
                             conexión, hasta",
                        ),
                    );
                    ui.add_enabled(
                        settings.reconnect,
                        Number::new(&mut settings.reconnect_attempts)
                            .range(1..=50)
                            .suffix(tr(" intentos")),
                    );
                })
                .response
                .on_hover_text(tr(
                    "Con esperas cada vez más largas. No se reintenta si lo que falla es la \
                     contraseña o la clave, ni si cierras tú la sesión",
                ));
                super::keepalive_view::settings_ui(ui, &mut settings.keepalive);
                super::auth_extras::agent_choice_ui(ui, &mut settings.agent);
                super::auth_extras::agent_path_ui(ui, &mut settings.ssh_agent_path);
            }
            Item::Proxy => {
                sections::proxy_section(ui, settings, vault, &mut self.proxy_password, request);
            }
            Item::NetProfiles => sections::net_profiles_section(ui, settings, request),
            Item::Browser => self.browser.ui(ui, settings, hosts),

            // --- Escritorio remoto y X11 ----------------------------------
            Item::Rdp => sections::rdp_section(ui, settings),
            Item::X11 => sections::x_server_section(ui, settings, request),

            // --- Ficheros y registros -------------------------------------
            Item::Editor => {
                ui.strong("SFTP");
                ui.horizontal(|ui| {
                    ui.label(tr("Editor de los ficheros remotos"));
                    let editor = &mut settings.editor;
                    crate::ui::util::masked_field(ui, editor, crate::mask::names, |field| {
                        field.desired_width(250.0).hint_text(tr("el del sistema"))
                    })
                    .on_hover_text(tr(
                        "Programa con el que se abren los ficheros remotos al pulsar «Editar» en \
                         SFTP: por ejemplo «notepad», «code -w» o la ruta de un programa. Vacío, \
                         se usa el que el sistema tenga asociado a cada tipo de fichero; los que \
                         se ejecutarían al abrirlos, como un guion en Windows, van a un editor de \
                         texto",
                    ));
                });
            }
            Item::Follow => {
                ui.strong(tr("Seguir ficheros"));
                ui.horizontal(|ui| {
                    ui.label(tr("Líneas que se guardan de cada fichero seguido"));
                    ui.add(
                        Number::new(&mut settings.follow_lines)
                            .range(crate::sftp::follow::MIN_LINES..=crate::sftp::follow::MAX_LINES)
                            .step(100.0),
                    );
                })
                .response
                .on_hover_text(tr(
                    "Con «📜 Seguir» en el menú del botón derecho de un fichero del explorador se \
                     va viendo lo que se le añade. Solo se guardan las últimas líneas: al pasar de \
                     este tope se olvidan las más viejas (y se dice cuántas)",
                ));
            }
            Item::CopyTasks => {
                ui.strong(tr("Copias programadas de carpetas"));
                if ui.button(tr("🕘 Copias programadas…")).clicked() {
                    request.open_copy_tasks = true;
                }
                ui.weak(tr(
                    "Copian una carpeta de un servidor a este equipo (o al revés) cada cierto \
                     tiempo, solas, con GodRemote abierto. Son de esta máquina: no se \
                     sincronizan con tus otros equipos.",
                ));
            }
            Item::Log => sections::log_section(ui, settings, request),

            // --- Baúl y seguridad -----------------------------------------
            Item::VaultLock => {
                ui.strong(tr("Bloqueo del baúl"));
                super::vault_lock_view::settings_ui(
                    ui,
                    &mut settings.vault_autolock,
                    &mut self.vault_minutes,
                );
            }
            Item::OsUnlock => {
                request.os_unlock = self.os_unlock.ui(ui, settings.vault_os_unlock, vault.open);
            }
            Item::Bitwarden => self.bitwarden.ui(ui, settings),

            // --- Barra del servidor ---------------------------------------
            Item::ServerBar => {
                ui.strong(tr("Barra de información del servidor"));
                ui.horizontal(|ui| {
                    ui.checkbox(
                        &mut settings.server_bar.enabled,
                        tr("Mostrarla bajo los terminales SSH"),
                    );
                    if ui.button(tr("Elegir qué muestra…")).clicked() {
                        request.open_server_bar = true;
                    }
                });
            }

            // --- Menú -----------------------------------------------------
            Item::Menu => self.menu.ui(ui, &mut settings.top_bar),

            // --- Sincronización y copias ----------------------------------
            Item::Transfer => {
                ui.strong(tr("Importar y copias de seguridad"));
                if ui
                    .button(tr("Importar equipos o hacer una copia…"))
                    .clicked()
                {
                    request.open_transfer = true;
                }
                ui.weak(tr(
                    "Importar de OpenSSH, PuTTY o MobaXterm, y guardar o restaurar toda la \
                     configuración en un solo fichero",
                ));
            }
            Item::Sync => {
                if ui.button(tr("Sincronización entre mis equipos…")).clicked() {
                    request.open_sync = true;
                }
                ui.weak(tr(
                    "Mantener la configuración al día en todos tus equipos a través de una \
                     carpeta que ya repliques (Dropbox, Syncthing…), cifrada",
                ));
            }
            Item::Shares => {
                if ui
                    .button(tr("Carpetas compartidas con compañeros…"))
                    .clicked()
                {
                    request.open_shares = true;
                }
                ui.weak(tr(
                    "Publicar una carpeta de equipos (sin secretos) para tus compañeros, o \
                     seguir las que publiquen ellos",
                ));
            }

            // --- Acerca de ------------------------------------------------
            Item::About => request.open_whats_new |= self.about.ui(ui),
        }
    }
}

/// Ancho de la columna de las categorías: el del nombre más largo en el
/// idioma en uso, con su icono y su cuenta.
fn sidebar_width(ui: &Ui) -> f32 {
    let font = TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let widest = Category::ALL
        .into_iter()
        .map(|category| {
            ui.painter()
                .layout_no_wrap(tr(category.label()).to_string(), font.clone(), color)
                .size()
                .x
        })
        .fold(0.0, f32::max);
    (widest + 2.0 * font.size + 46.0).clamp(170.0, 300.0)
}

/// Una categoría de la columna: su icono y su nombre, resaltada si es la
/// elegida. `found`: mientras se busca, cuántos apartados suyos coinciden.
fn category_button(
    ui: &mut Ui,
    category: Category,
    selected: bool,
    found: Option<usize>,
) -> egui::Response {
    let font = TextStyle::Body.resolve(ui.style());
    let height = (font.size + 14.0).max(28.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let response = response.on_hover_text(tr(category.hint()));
    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        let radius = visuals.widgets.inactive.corner_radius;
        let painter = ui.painter();
        let mut color = visuals.text_color();
        if selected {
            painter.rect_filled(rect, radius, visuals.selection.bg_fill);
            color = visuals.selection.stroke.color;
        } else if response.hovered() {
            let hover = ui.style().interact(&response).weak_bg_fill;
            painter.rect_filled(rect, radius, hover);
            color = visuals.strong_text_color();
        } else if found == Some(0) {
            color = visuals.weak_text_color();
        }
        let y = rect.center().y;
        painter.text(
            pos2(rect.left() + 10.0, y),
            Align2::LEFT_CENTER,
            category.icon(),
            font.clone(),
            color,
        );
        painter.text(
            pos2(rect.left() + 12.0 + 1.6 * font.size, y),
            Align2::LEFT_CENTER,
            tr(category.label()),
            font.clone(),
            color,
        );
        if let Some(count) = found.filter(|n| *n > 0) {
            painter.text(
                pos2(rect.right() - 8.0, y),
                Align2::RIGHT_CENTER,
                count.to_string(),
                FontId::proportional(font.size * 0.85),
                visuals.weak_text_color(),
            );
        }
    }
    response
}

/// Abre los ajustes en una categoría o, si ya están abiertos, pasa a ella.
fn open_at(window: &mut Option<SettingsWindow>, category: Category) {
    match window {
        Some(window) => window.go_to(category),
        None => *window = Some(SettingsWindow::at(category)),
    }
}

impl super::App {
    /// «ℹ Acerca de» (paleta, barra): la última categoría de los ajustes.
    pub(super) fn open_about(&mut self) {
        open_at(&mut self.settings_window, Category::About);
    }
}
