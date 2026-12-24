//! Ventana de los perfiles de red y el trocito de la barra de estado que
//! enseña el que está activo y deja cambiarlo en un clic (véase
//! [`crate::net_profile`]).

use egui::RichText;
use uuid::Uuid;

use super::App;
use crate::i18n::tr;
use crate::mask;
use crate::net_profile::{self, Detect, NetProfile, Signals};
use crate::tags::Scope;
use crate::theme::Settings;
use crate::trf;
use crate::ui::util::masked_field;
use crate::views::ViewStore;

/// Dónde se buscan las palabras del buscador del árbol (`filter`): las que
/// puso un perfil con su vista (`put`), donde las busque ella, para que
/// salgan sus equipos y ni uno más; las que escribe el usuario, en todo.
pub(super) fn filter_scope(filter: &str, put: Option<&(String, Scope)>) -> Scope {
    match put {
        Some((put, scope)) if filter == put => *scope,
        _ => Scope::Everything,
    }
}

/// Lo que la ventana necesita saber del baúl para las contraseñas de los
/// proxies de los perfiles.
pub(super) struct VaultInfo<'a> {
    /// El baúl está abierto.
    pub open: bool,
    /// Ya hay una contraseña guardada con esa clave.
    pub has: &'a dyn Fn(&str) -> bool,
}

/// Lo que la ventana pide a la aplicación.
pub(super) enum Action {
    /// Guardar en el baúl la contraseña del proxy de un perfil (vacía:
    /// borrarla).
    Password(Uuid, String),
    /// Este perfil se ha borrado: su secreto del baúl se va con él.
    Removed(Uuid),
    /// Reconocer la red ahora mismo.
    Detect,
}

/// El nombre de un perfil, como se enseña. Con el modo presentación se queda
/// (es el sitio desde el que se conecta, y se quiere saber cuál es), sin los
/// nombres conocidos que lleve dentro.
fn title(profile: &NetProfile) -> String {
    mask::names(&profile.title()).into_owned()
}

/// Con el modo presentación, apunta los nombres del proxy y de los perfiles
/// (véase [`crate::mask`]).
///
/// Cambian según se teclea en sus ventanas, así que mientras no se sale de un
/// campo de texto no se vuelven a apuntar: cada trozo («p», «po», «por»…) se
/// quedaría como un nombre, y taparía las palabras de la interfaz. `writing` es
/// el campo en el que se estaba la última vez.
pub(super) fn learn_names(
    ctx: &egui::Context,
    settings: &Settings,
    writing: &mut Option<egui::Id>,
) {
    let field = ctx.memory(|m| m.focused());
    let field = field.filter(|_| ctx.text_edit_focused());
    if field.is_some() && field == *writing {
        return;
    }
    *writing = field;
    let profiles = &settings.net_profiles;
    let proxies = profiles.iter().map(|profile| &profile.proxy);
    for proxy in proxies.chain([&settings.proxy]) {
        mask::learn_name(mask::Kind::Host, &proxy.host);
        mask::learn_name(mask::Kind::User, &proxy.username);
        for name in proxy.exception_names() {
            mask::learn_name(mask::Kind::Host, name);
        }
    }
    for name in profiles.iter().flat_map(|profile| profile.detect.names()) {
        mask::learn_name(mask::Kind::Host, &name);
    }
}

/// El desplegable del perfil activo. Lo usan la ventana y ⚙ Ajustes →
/// Conexiones.
pub(in crate::ui) fn chooser_ui(ui: &mut egui::Ui, settings: &mut Settings, salt: &str) {
    let none = tr("Ninguno (los ajustes generales)");
    let current = net_profile::active_of(settings)
        .map(title)
        .unwrap_or_else(|| none.to_string());
    ui.horizontal(|ui| {
        ui.label(tr("Perfil activo"));
        egui::ComboBox::from_id_salt((salt, "net_profile_active"))
            .selected_text(current)
            .width(280.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut settings.net_profile, None, none);
                // (Los perfiles se nombran aparte para no prestar dos veces
                // los ajustes.)
                let profiles: Vec<(Uuid, String)> = settings
                    .net_profiles
                    .iter()
                    .map(|profile| (profile.id, title(profile)))
                    .collect();
                for (id, title) in profiles {
                    ui.selectable_value(&mut settings.net_profile, Some(id), title);
                }
            });
    })
    .response
    .on_hover_text(tr(
        "Mientras hay un perfil activo manda su proxy de salida (aunque sea «sin proxy»). Las \
         conexiones abiertas no se tocan: el cambio vale para las siguientes",
    ));
}

#[derive(Default)]
pub(super) struct ProfilesWindow {
    /// Vistas guardadas (id y nombre), leídas al abrir la ventana.
    views: Vec<(Uuid, String)>,
    /// Contraseña del proxy que se está escribiendo, por perfil.
    passwords: std::collections::HashMap<Uuid, String>,
}

impl ProfilesWindow {
    pub(super) fn new() -> Self {
        let views = ViewStore::load(&ViewStore::file(&crate::paths::data_dir()))
            .map(|store| {
                store
                    .views
                    .iter()
                    .map(|view| (view.id, view.title().to_string()))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            views,
            passwords: Default::default(),
        }
    }

    /// Devuelve (sigue abierta, han cambiado los perfiles, lo que pide).
    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        settings: &mut Settings,
        tree: &crate::model::Tree,
        vault: VaultInfo<'_>,
        signals: Option<&Signals>,
        looking: bool,
    ) -> (bool, bool, Vec<Action>) {
        let mut open = true;
        let before = (settings.net_profiles.clone(), settings.net_profile);
        let mut actions = vec![];
        egui::Window::new(tr("🌐 Perfiles de red"))
            .id(egui::Id::unique("net_profiles_window"))
            .frame(super::chrome::window_frame(ctx))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(620.0)
            .default_height(520.0)
            .show(ctx, |ui| {
                self.top_ui(ui, settings, signals, looking, &mut actions);
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("net_profiles_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.list_ui(ui, settings, tree, &vault, &mut actions);
                    });
            });
        let changed = (settings.net_profiles.clone(), settings.net_profile) != before;
        (open, changed, actions)
    }

    /// El perfil activo, la detección y lo que se ha reconocido de la red.
    fn top_ui(
        &mut self,
        ui: &mut egui::Ui,
        settings: &mut Settings,
        signals: Option<&Signals>,
        looking: bool,
        actions: &mut Vec<Action>,
    ) {
        chooser_ui(ui, settings, "ventana");
        ui.horizontal(|ui| {
            ui.checkbox(
                &mut settings.net_detect,
                tr("Elegir el perfil solo, según lo que se vea de este equipo"),
            );
            if ui
                .add_enabled(!looking, egui::Button::new(tr("🔄 Reconocer la red")))
                .on_hover_text(tr(
                    "Mira otra vez los sufijos DNS y la red inalámbrica de esta máquina, y si \
                     resuelven los nombres de los perfiles",
                ))
                .clicked()
            {
                actions.push(Action::Detect);
            }
        });
        if looking {
            ui.weak(tr("Mirando la red…"));
        } else if let Some(signals) = signals {
            ui.weak(trf!(
                "De esta red se ve: {senales}",
                senales = mask::names(&signals.describe())
            ));
        }
    }

    /// Los perfiles, uno por sección plegable.
    fn list_ui(
        &mut self,
        ui: &mut egui::Ui,
        settings: &mut Settings,
        tree: &crate::model::Tree,
        vault: &VaultInfo<'_>,
        actions: &mut Vec<Action>,
    ) {
        let active = settings.net_profile;
        let mut remove = None;
        let mut activate = None;
        for profile in &mut settings.net_profiles {
            let id = profile.id;
            let is_active = active == Some(id);
            let title = if is_active {
                trf!("{nombre}  (activo)", nombre = title(profile))
            } else {
                title(profile)
            };
            egui::CollapsingHeader::new(RichText::new(title).strong())
                .id_salt(("net_profile", id))
                .default_open(is_active || active.is_none())
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(tr("Nombre"));
                        masked_field(ui, &mut profile.name, mask::names, |field| {
                            field
                                .desired_width(220.0)
                                .hint_text(tr("por ejemplo: Oficina"))
                        });
                        if ui
                            .add_enabled(!is_active, egui::Button::new(tr("✔ Activar")))
                            .clicked()
                        {
                            activate = Some(id);
                        }
                        if ui
                            .button(tr("🗑 Borrar"))
                            .on_hover_text(tr("Borra el perfil y la contraseña de su proxy"))
                            .clicked()
                        {
                            remove = Some(id);
                        }
                    });
                    let password = self.passwords.entry(id).or_default();
                    profile_ui(ui, profile, tree, vault, password, &self.views, actions);
                });
            ui.add_space(4.0);
        }
        if settings.net_profiles.is_empty() {
            ui.weak(tr("Aún no hay perfiles de red."));
        }
        if let Some(id) = activate {
            settings.net_profile = Some(id);
        }
        if let Some(id) = remove {
            settings.net_profiles.retain(|profile| profile.id != id);
            if settings.net_profile == Some(id) {
                settings.net_profile = None;
            }
            self.passwords.remove(&id);
            actions.push(Action::Removed(id));
        }
        ui.add_space(4.0);
        let room = settings.net_profiles.len() < net_profile::MAX_PROFILES;
        if ui
            .add_enabled(room, egui::Button::new(tr("➕ Nuevo perfil")))
            .on_disabled_hover_text(trf!(
                "No se pueden tener más de {max} perfiles",
                max = net_profile::MAX_PROFILES
            ))
            .clicked()
        {
            // El primero nace con el proxy que ya hubiera en los ajustes:
            // así quien lo tenía puesto no tiene que copiarlo a mano.
            let mut profile =
                NetProfile::new(&trf!("Perfil {n}", n = settings.net_profiles.len() + 1));
            if settings.net_profiles.is_empty() {
                profile.proxy = settings.proxy.clone();
            }
            settings.net_profiles.push(profile);
        }
    }
}

/// Un nombre recortado para la barra de estado.
fn short(name: &str) -> String {
    const MAX: usize = 18;
    if name.chars().count() <= MAX {
        return name.to_string();
    }
    let kept: String = name.chars().take(MAX - 1).collect();
    format!("{kept}…")
}

/// Los campos de un perfil.
fn profile_ui(
    ui: &mut egui::Ui,
    profile: &mut NetProfile,
    tree: &crate::model::Tree,
    vault: &VaultInfo<'_>,
    password: &mut String,
    views: &[(Uuid, String)],
    actions: &mut Vec<Action>,
) {
    let id = profile.id;
    let salt = format!("perfil_{id}");
    ui.add_space(6.0);
    ui.strong(tr("Proxy de salida"));
    let key = profile.password_key();
    let info = super::settings_view::ProxyVault {
        open: vault.open,
        stored: (vault.has)(&key),
    };
    let mut save = None;
    super::settings_view::sections::proxy_fields(
        ui,
        &mut profile.proxy,
        info,
        password,
        &mut save,
        &salt,
    );
    if let Some(text) = save {
        actions.push(Action::Password(id, text));
    }

    ui.add_space(6.0);
    ui.strong(tr("Saltos por defecto"));
    ui.weak(tr(
        "Los usan los equipos que no indiquen los suyos en su ficha ni los hereden de su \
         carpeta.",
    ));
    super::editor::jump_list_ui(ui, tree, &mut profile.jumps, None, &salt);

    ui.add_space(6.0);
    let mut own_agent = profile.agent.is_some();
    if ui
        .checkbox(&mut own_agent, tr("Este perfil elige el agente SSH"))
        .changed()
    {
        profile.agent = own_agent.then(Default::default);
    }
    if let Some(agent) = &mut profile.agent {
        if cfg!(windows) {
            ui.horizontal(|ui| {
                ui.label(tr("Agente SSH"));
                egui::ComboBox::from_id_salt((salt.as_str(), "agent"))
                    .selected_text(tr(agent.choice.label()))
                    .width(280.0)
                    .show_ui(ui, |ui| {
                        for option in crate::agent::AgentChoice::ALL {
                            ui.selectable_value(&mut agent.choice, option, tr(option.label()));
                        }
                    });
            });
        }
        ui.horizontal(|ui| {
            ui.label(tr("Ruta del agente SSH"));
            masked_field(ui, &mut agent.path, mask::names, |field| {
                field.desired_width(250.0).hint_text(if cfg!(windows) {
                    tr("la tubería de OpenSSH")
                } else {
                    tr("la de SSH_AUTH_SOCK")
                })
            })
            .on_hover_text(tr(
                "El socket (en Windows, la tubería) del agente SSH que se usa en esta red. Si \
                 el perfil viaja a otro equipo tuyo, la ruta tiene que valer también allí",
            ));
        });
    }

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(tr("Al activarlo, buscar en el árbol"));
        let chosen = profile
            .view
            .and_then(|id| views.iter().find(|(vid, _)| *vid == id))
            .map(|(_, name)| mask::view(name).into_owned());
        let none = tr("Todos los equipos");
        egui::ComboBox::from_id_salt((salt.as_str(), "view"))
            .selected_text(chosen.unwrap_or_else(|| none.to_string()))
            .width(250.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut profile.view, None, none);
                for (vid, name) in views {
                    ui.selectable_value(&mut profile.view, Some(*vid), mask::view(name));
                }
            });
    })
    .response
    .on_hover_text(tr(
        "Al cambiar a este perfil, el buscador del árbol se rellena con una vista guardada, \
         para ver solo los equipos que hacen falta aquí. Se puede vaciar en cualquier momento",
    ));
    if views.is_empty() {
        ui.weak(tr(
            "No hay vistas guardadas: se crean en el árbol de equipos, con «🔎 Nueva vista…».",
        ));
    }

    ui.add_space(6.0);
    ui.strong(tr("Reconocer esta red"));
    ui.weak(tr(
        "Con la detección puesta, se activa este perfil si cuadra alguna de estas señales de \
         este equipo. Déjalo vacío para elegirlo solo a mano.",
    ));
    let Detect {
        domains,
        wifi,
        resolves,
    } = &mut profile.detect;
    let row = |ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str, hover: &str| {
        ui.horizontal(|ui| {
            ui.label(label);
            masked_field(ui, value, mask::names, |field| {
                field.desired_width(300.0).hint_text(hint)
            })
            .on_hover_text(hover);
        });
    };
    row(
        ui,
        tr("Sufijos DNS"),
        domains,
        tr("por ejemplo: corp.empresa.com"),
        tr("Separados por comas. Valen los de este equipo y los que acaben en ellos"),
    );
    row(
        ui,
        tr("Redes inalámbricas"),
        wifi,
        tr("por ejemplo: Empresa-WiFi"),
        tr("Nombres de red (SSID) separados por comas, sin distinguir mayúsculas"),
    );
    row(
        ui,
        tr("Nombres que resuelven"),
        resolves,
        tr("por ejemplo: intranet.empresa.com"),
        tr(
            "Nombres que solo resuelven en esta red, separados por comas. Solo se pregunta por \
             ellos al DNS del sistema: no se conecta a nada",
        ),
    );
}

impl App {
    /// Abre la ventana de los perfiles de red (si ya está abierta, no pierde
    /// lo que se esté escribiendo en ella).
    pub(super) fn open_net_profiles(&mut self) {
        if self.net_profiles_window.is_none() {
            self.net_profiles_window = Some(ProfilesWindow::new());
        }
    }

    /// La ventana de los perfiles de red, en cada fotograma.
    pub(super) fn net_profiles_ui(&mut self, ctx: &egui::Context) {
        self.net_detect_tick(ctx);
        let Some(mut window) = self.net_profiles_window.take() else {
            return;
        };
        let (open, changed, actions) = {
            let vault = self.vault.as_ref();
            let info = VaultInfo {
                open: vault.is_some(),
                has: &|key: &str| vault.is_some_and(|v| v.contains(key)),
            };
            window.show(
                ctx,
                &mut self.settings,
                &self.tree,
                info,
                self.net_signals.as_ref(),
                self.net_detector.busy(),
            )
        };
        if open {
            self.net_profiles_window = Some(window);
        } else {
            self.focus_active_terminal();
        }
        for action in actions {
            match action {
                Action::Detect => {
                    self.net_detector.ask();
                    self.notify(tr("Mirando la red…"), false);
                }
                Action::Password(id, text) => self.save_net_password(id, &text),
                Action::Removed(id) => {
                    // El secreto del perfil se va con él.
                    let key = format!("perfil_red/{id}/proxy");
                    if let Some(vault) = &mut self.vault
                        && let Err(e) = vault.remove(&key)
                    {
                        self.notify(
                            trf!("No se pudo guardar: {error}", error = format!("{e:#}")),
                            true,
                        );
                    }
                }
            }
        }
        if !open {
            // Al cerrar se dejan los textos en condiciones; mientras se
            // escribe no, que recortarlos se comería los espacios.
            crate::net_profile::sanitize(&mut self.settings.net_profiles);
        }
        if changed || !open {
            self.settings_changed();
        }
    }

    /// Guarda en el baúl la contraseña del proxy de un perfil (vacía: la
    /// borra).
    fn save_net_password(&mut self, id: Uuid, password: &str) {
        let Some(profile) = self.settings.net_profiles.iter().find(|p| p.id == id) else {
            return;
        };
        let key = profile.password_key();
        let Some(vault) = &mut self.vault else {
            return;
        };
        let result = if password.is_empty() {
            vault.remove(&key)
        } else {
            vault.set(&key, password)
        };
        match result {
            Ok(()) if password.is_empty() => {
                self.notify(tr("Contraseña del proxy borrada del baúl"), false)
            }
            Ok(()) => self.notify(tr("Contraseña del proxy guardada en el baúl"), false),
            Err(e) => self.notify(
                trf!("No se pudo guardar: {error}", error = format!("{e:#}")),
                true,
            ),
        }
    }

    /// Mira la red cada cierto tiempo (con la detección puesta) o cuando se
    /// pide, y activa el perfil que la reconozca.
    pub(super) fn net_detect_tick(&mut self, ctx: &egui::Context) {
        let names = crate::net_profile::watched_hosts(&self.settings.net_profiles);
        let wanted = self.settings.net_detect && !self.settings.net_profiles.is_empty();
        let ctx = ctx.clone();
        let signals = self
            .net_detector
            .tick(std::time::Instant::now(), wanted, move || {
                let signals = crate::net_profile::gather(&names);
                // Las señales llegan de otro hilo: hay que volver a pintar.
                ctx.request_repaint();
                signals
            });
        let Some(signals) = signals else {
            return;
        };
        let chosen = crate::net_profile::choose(&self.settings.net_profiles, &signals);
        let seen = signals.describe();
        self.net_signals = Some(signals);
        // Sin detección solo se enseña lo que se ha visto: no se cambia nada.
        let detect = self.settings.net_detect;
        match chosen.filter(|_| detect) {
            Some(id) if self.settings.net_profile != Some(id) => {
                self.settings.net_profile = Some(id);
                self.settings_changed();
            }
            Some(_) => {}
            // (Solo se contesta a quien ha preguntado: así la detección de
            // cada rato no llena la barra de avisos.)
            None if self.net_detector.on_demand() => self.notify(
                trf!(
                    "De esta red se ve: {senales}. Ningún perfil la reconoce: sigue el elegido a \
                     mano",
                    senales = seen
                ),
                false,
            ),
            None => {}
        }
    }

    /// Pone en vigor el perfil activo. Se llama en cada fotograma: solo
    /// actúa si ha cambiado (lo puede cambiar la barra, los ajustes, su
    /// ventana o la detección).
    pub(super) fn sync_net_profile(&mut self) {
        let active = crate::net_profile::active_of(&self.settings);
        let wanted = active.map(|profile| {
            (
                profile.id,
                crate::net_profile::Active {
                    name: profile.title(),
                    jumps: profile.jumps.clone(),
                },
                profile.view,
            )
        });
        let id = wanted.as_ref().map(|(id, ..)| *id);
        // (`None` solo la primera vez: al arrancar no se avisa de nada.)
        let first = self.applied_net_profile.is_none();
        if self.applied_net_profile == Some(id) {
            return;
        }
        self.applied_net_profile = Some(id);
        crate::net_profile::set(wanted.as_ref().map(|(_, active, _)| active.clone()));
        if first {
            return;
        }
        match &wanted {
            Some((_, active, view)) => {
                self.notify(
                    trf!(
                        "Perfil de red «{nombre}»: vale para las conexiones nuevas; las \
                         abiertas siguen como están",
                        nombre = active.name.clone()
                    ),
                    false,
                );
                // La vista del perfil se lleva al buscador del árbol.
                let query = view
                    .and_then(|id| {
                        let store =
                            ViewStore::load(&ViewStore::file(&crate::paths::data_dir())).ok()?;
                        store.get(id).map(|view| (view.query.clone(), view.scope()))
                    })
                    .filter(|(query, _)| !query.is_empty());
                match query {
                    Some((query, scope)) => {
                        self.filter = query.clone();
                        self.net_filter = Some((query, scope));
                    }
                    None => self.clear_net_filter(),
                }
            }
            None => {
                self.clear_net_filter();
                self.notify(
                    tr("Sin perfil de red: valen los ajustes generales para las conexiones nuevas"),
                    false,
                );
            }
        }
    }

    /// Quita del buscador del árbol lo que puso un perfil, si sigue tal cual
    /// (lo que haya escrito el usuario no se toca).
    fn clear_net_filter(&mut self) {
        if let Some((put, _)) = self.net_filter.take()
            && self.filter == put
        {
            self.filter.clear();
        }
    }

    /// El perfil de red en la barra de estado: un clic y se cambia.
    pub(super) fn net_profile_status(&mut self, ui: &mut egui::Ui) {
        if self.settings.net_profiles.is_empty() {
            return;
        }
        ui.separator();
        let active = crate::net_profile::active_of(&self.settings);
        let (text, hover) = match active {
            Some(profile) => (
                // En la barra hay poco sitio: un nombre largo se recorta
                // (entero sale al pasar el ratón).
                format!("🌐 {}", short(&title(profile))),
                trf!(
                    "Perfil de red «{nombre}». Pulsa para cambiar de perfil",
                    nombre = title(profile)
                ),
            ),
            None => (
                format!("🌐 {}", tr("Sin perfil")),
                tr("Sin perfil de red: valen los ajustes generales. Pulsa para elegir uno")
                    .to_string(),
            ),
        };
        let color = match active {
            Some(_) => ui.visuals().text_color(),
            None => ui.visuals().weak_text_color(),
        };
        let button = egui::Button::new(RichText::new(text).color(color)).frame(false);
        let mut chosen = None;
        let mut open = false;
        let mut detect = false;
        // El activo lleva su marca; los demás, el hueco de la marca.
        let tick = |on: bool, text: &str| {
            if on {
                format!("✔ {text}")
            } else {
                format!("    {text}")
            }
        };
        let (response, _) = egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
            let current = self.settings.net_profile;
            for profile in &self.settings.net_profiles {
                let label = tick(current == Some(profile.id), &title(profile));
                if ui.button(label).clicked() {
                    chosen = Some(Some(profile.id));
                    ui.close();
                }
            }
            let label = tick(current.is_none(), tr("Sin perfil (los ajustes generales)"));
            if ui.button(label).clicked() {
                chosen = Some(None);
                ui.close();
            }
            ui.separator();
            if ui.button(tr("🔄 Reconocer la red")).clicked() {
                detect = true;
                ui.close();
            }
            if ui.button(tr("🌐 Perfiles de red…")).clicked() {
                open = true;
                ui.close();
            }
        });
        response.on_hover_text(hover);
        if let Some(id) = chosen {
            self.settings.net_profile = id;
            self.settings_changed();
        }
        if detect {
            self.net_detector.ask();
            self.notify(tr("Mirando la red…"), false);
        }
        if open {
            self.open_net_profiles();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::host_combo::tests::Screen;
    use crate::ui::settings_view::{ProxyVault, sections::proxy_fields};

    /// Mientras se escribe no se apunta cada trozo, que taparía las palabras de
    /// la interfaz; al salir del campo, el nombre entero.
    #[test]
    fn a_network_is_learned_whole_and_not_as_it_is_typed() {
        const PLAIN: &str = "Se sale por aquí, con el zzproxy de siempre";
        mask::presenting(|| {
            let mut settings = Settings::default();
            settings.proxy.kind = crate::proxy::ProxyKind::Http;
            settings.proxy.username = "zzviejo".into();
            let mut screen = Screen::new((settings, None), |(settings, writing), ui| {
                learn_names(ui.ctx(), settings, writing);
                let vault = ProxyVault {
                    open: false,
                    stored: false,
                };
                let (password, save) = (&mut String::new(), &mut None);
                proxy_fields(ui, &mut settings.proxy, vault, password, save, "prueba");
                for text in [PLAIN, "De zzviejo a portal.zz", "A contar.zz"] {
                    ui.label(mask::message(text));
                }
            });
            screen.click("por ejemplo: .interno, 10., 192.168.");
            for piece in ["por", "tal.zz", ", con", "tar.zz"] {
                screen.write(piece);
                assert!(screen.sees(PLAIN), "{:?}", screen.texts());
                // Lo que ya se sabía sigue tapado.
                assert!(!screen.sees("zzviejo"), "{:?}", screen.texts());
            }
            // Al pasar a otro campo, también de texto.
            screen.click("servidor del proxy");
            assert!(!screen.sees("portal.zz") && !screen.sees("contar.zz"));
            for piece in ["zzproxy", ".example.net"] {
                screen.write(piece);
                assert!(screen.sees(PLAIN), "{:?}", screen.texts());
            }
            assert_eq!(screen.state.0.proxy.exceptions, "portal.zz, contar.zz");
            assert_eq!(screen.state.0.proxy.host, "zzproxy.example.net");
        });
    }
}
