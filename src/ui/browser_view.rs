//! El navegador tunelizado en la interfaz ([`crate::browser`]): la acción
//! «🌐 Navegador» de un equipo SSH, lo que se ve mientras está abierto (en
//! la cabecera de su terminal y en el gestor de túneles), su cierre y su
//! apartado de ⚙ Ajustes → Conexiones.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use egui::Ui;
use uuid::Uuid;

use super::{App, Tab, TabKind};
use crate::browser::{self, BrowserState, RunningBrowser};
use crate::i18n::tr;
use crate::model::Session;
use crate::ssh::SshHandle;
use crate::theme::{Settings, error_color, ok_color, warn_color};
use crate::trf;
use crate::ui::util::masked_field;

/// Un navegador tunelizado abierto por GodRemote.
pub(super) struct BrowserRun {
    pub running: RunningBrowser,
    /// Nombre del equipo, para los avisos y las listas.
    pub name: String,
    /// Pestaña de la que salió, si salió de una: al cerrarla se cierra él, o
    /// pasa a ser de otra de ese equipo.
    pub tab: Option<u64>,
}

/// Lo que se pide desde el botón del navegador de una cabecera.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BrowserRequest {
    Open,
    Stop,
}

/// Botón del navegador tunelizado en la cabecera de un terminal SSH: abre
/// el navegador de ese equipo o, si ya está abierto, lo cierra.
pub(super) fn header_button(ui: &mut Ui, run: Option<&BrowserRun>) -> Option<BrowserRequest> {
    match run.map(|run| &run.running.state) {
        Some(BrowserState::Starting(_)) => {
            ui.spinner();
            ui.weak(tr("Abriendo el navegador…"));
            None
        }
        Some(BrowserState::Open(port)) => {
            let label = egui::RichText::new(tr("🌐 Navegador ⏹")).color(ok_color());
            ui.button(label)
                .on_hover_text(trf!(
                    "El navegador de este equipo está abierto: su tráfico sale por esta \
                     conexión (SOCKS5 en 127.0.0.1:{puerto}). Pulsa para cerrarlo.",
                    puerto = port
                ))
                .clicked()
                .then_some(BrowserRequest::Stop)
        }
        _ => ui
            .button(tr("🌐 Navegador"))
            .on_hover_text(tr(
                "Abre el navegador de esta máquina con todo su tráfico por este servidor: en \
                 él, localhost es el del servidor",
            ))
            .clicked()
            .then_some(BrowserRequest::Open),
    }
}

/// Un terminal de ese equipo que siga conectado: su conexión y su pestaña.
fn live_terminal(tabs: &[Tab], session: Uuid) -> Option<(SshHandle, u64)> {
    tabs.iter().find_map(|tab| match &tab.kind {
        TabKind::Terminal(term) if tab.session.as_ref().is_some_and(|s| s.id == session) => {
            term.carrier().map(|handle| (handle, tab.id))
        }
        _ => None,
    })
}

/// Lo que se dice al pulsar un enlace que se abre en ese navegador: puede
/// tardar en salir, o hacerlo en una ventana que ya estaba detrás.
fn opening_link(name: &str) -> String {
    trf!(
        "Abriendo el enlace en el navegador de «{nombre}»…",
        nombre = crate::mask::names(name)
    )
}

impl App {
    /// La pestaña activa es un terminal de un equipo SSH: se le puede abrir
    /// el navegador.
    pub(super) fn active_tab_has_browser(&self) -> bool {
        match self.tabs.get(self.active) {
            Some(tab) => {
                matches!(tab.kind, TabKind::Terminal(_))
                    && tab.session.as_ref().is_some_and(|s| s.protocol.is_ssh())
            }
            None => false,
        }
    }

    /// «🌐 Navegador» de la paleta o de su atajo: el equipo del terminal
    /// activo, sobre su misma conexión si sigue viva.
    pub(super) fn open_browser_for_active_tab(&mut self) {
        if !self.active_tab_has_browser() {
            return self.notify(tr("Abre un terminal SSH"), true);
        }
        self.open_browser_from_tab(self.active);
    }

    /// «🌐 Navegador» en el menú de una pestaña (o en el del terminal):
    /// sobre su misma conexión si está conectado y, si no, con una nueva.
    pub(super) fn open_browser_from_tab(&mut self, index: usize) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let Some(session) = tab.session.clone().filter(|s| s.protocol.is_ssh()) else {
            return;
        };
        let handle = match &tab.kind {
            TabKind::Terminal(term) => term.carrier(),
            _ => None,
        };
        let tab = tab.id;
        self.start_browser(session, handle, Some(tab), None);
    }

    /// «🌐 Navegador» en el menú del árbol: con la conexión de un terminal
    /// suyo que siga vivo o, si no hay, con una propia.
    pub(super) fn open_browser_for_session(&mut self, id: Uuid) {
        let Some(session) = self.tree.resolved_session(id) else {
            return;
        };
        match live_terminal(&self.tabs, id) {
            Some((handle, tab)) => self.start_browser(session, Some(handle), Some(tab), None),
            None => self.start_browser(session, None, None, None),
        }
    }

    /// Abre el navegador de un equipo: su proxy SOCKS5 sobre la conexión
    /// SSH y la ventana del navegador que haya en esta máquina. Con `link`
    /// (un enlace pulsado en un terminal), en esa dirección; y si ya está
    /// abierto, se la pasa.
    pub(super) fn start_browser(
        &mut self,
        session: Session,
        handle: Option<SshHandle>,
        tab: Option<u64>,
        link: Option<String>,
    ) {
        let name = session.display_name();
        if !session.protocol.is_ssh() {
            return self.notify(tr("El navegador tunelizado solo vale en equipos SSH"), true);
        }
        let running = self.browsers.get(&session.id);
        if let Some(run) = running.filter(|run| run.running.is_running()) {
            match &link {
                None => {
                    return self.notify(
                        trf!("El navegador de «{nombre}» ya está abierto", nombre = name),
                        false,
                    );
                }
                Some(url) if run.running.open(url) => {
                    return self.notify(opening_link(&name), false);
                }
                // Se acaba de cerrar: se abre otro.
                Some(_) => {}
            }
        }
        // El navegador de esta máquina: sin ninguno no se abre el túnel.
        let program = match (browser::resolve(&self.settings.browser), &link) {
            (Ok(program), _) => program,
            (Err(e), None) => return self.notify(e, true),
            // El enlace se abre como los demás, diciéndolo: esa página la
            // pedirá esta máquina, no el equipo.
            (Err(e), Some(url)) => {
                if self.open_with_system(url) {
                    self.notify(
                        trf!(
                            "Abierto con el navegador de tu sistema, sin pasar por «{nombre}»: \
                             {error}",
                            nombre = crate::mask::names(&name),
                            error = e
                        ),
                        true,
                    );
                }
                return;
            }
        };
        let created = if session.temporary {
            // (Si se está borrando el que tenía, primero se acaba.)
            self.wait_for_discarded();
            browser::create_temporary_profile(session.id)
        } else {
            browser::create_profile(session.id)
        };
        let profile = match created {
            Ok(dir) => dir,
            Err(e) => {
                return self.notify(
                    trf!(
                        "No se pudo crear el perfil del navegador: {error}",
                        error = e
                    ),
                    true,
                );
            }
        };
        let source = match handle {
            Some(handle) => browser::Source::Existing(handle),
            None => match self.endpoint_for(&session) {
                Ok(endpoint) => browser::Source::Connect(Box::new(endpoint)),
                Err(e) => return self.notify(e, true),
            },
        };
        let launch = match link {
            // (De un enlace se sigue a otro sitio: siempre con su barra.)
            Some(url) => {
                self.notify(opening_link(&name), false);
                browser::Launch {
                    profile,
                    url,
                    no_address_bar: false,
                }
            }
            // La página de inicio se validó al guardar la ficha; se vuelve a
            // validar porque el fichero se puede haber editado a mano.
            None => browser::Launch {
                profile,
                url: browser::check_url(&session.browser_url).unwrap_or_default(),
                no_address_bar: self.settings.browser.no_address_bar,
            },
        };
        let running = browser::spawn(self.rt.handle(), source, program, launch, self.asker());
        self.browsers
            .insert(session.id, BrowserRun { running, name, tab });
    }

    /// Cierra el navegador de un equipo y su túnel.
    pub(super) fn stop_browser(&mut self, session: Uuid) {
        if self.is_left_over(session) {
            return self.discard_browser(session);
        }
        // Al soltarlo se cierran la ventana y el túnel (véase
        // `RunningBrowser::drop`).
        self.browsers.remove(&session);
    }

    /// El navegador que salió de una pestaña se va con ella. Pero un equipo
    /// tiene uno solo, y ahí salen también los enlaces de sus otros
    /// terminales: si queda alguno conectado, pasa a ser de ese.
    pub(super) fn close_browsers_of_tab(&mut self, closed: u64) {
        let tabs = &self.tabs;
        self.browsers.retain(|session, run| {
            if run.tab == Some(closed) {
                run.tab = live_terminal(tabs, *session).map(|(_, tab)| tab);
                return run.tab.is_some();
            }
            true
        });
    }

    /// Al cerrar la última pestaña de una conexión temporal se borra el
    /// perfil de su navegador (véase [`browser::discard`]). Mientras quede
    /// otra suya (duplicada, o su explorador de ficheros) se conserva: desde
    /// ella se puede volver a abrir.
    pub(super) fn discard_browser_of(&mut self, closed: &Tab) {
        if let Some(session) = &closed.session
            && self.is_left_over(session.id)
        {
            self.discard_browser(session.id);
        }
    }

    /// Es de una conexión temporal que ya no tiene ninguna pestaña: su
    /// perfil no lo va a borrar nadie más. (La ventana de sus contenedores
    /// sigue abierta sin ellas, y desde ahí también se abre el navegador.)
    fn is_left_over(&self, session: Uuid) -> bool {
        let same = |tab: &Tab| tab.session.as_ref().is_some_and(|s| s.id == session);
        browser::temporary_profiles().contains(&session) && !self.tabs.iter().any(same)
    }

    /// Al salir, lo mismo con los de todas las conexiones temporales. Se
    /// espera a que termine (suele ser un momento): si no, el proceso se iría
    /// antes de haber borrado nada.
    pub(super) fn discard_temporary_browsers(&mut self) {
        for session in browser::temporary_profiles() {
            self.discard_browser(session);
        }
        self.wait_for_discarded();
    }

    fn wait_for_discarded(&mut self) {
        for task in self.discarding.drain(..) {
            let _ = task.join();
        }
    }

    fn discard_browser(&mut self, session: Uuid) {
        self.discarding.retain(|task| !task.is_finished());
        let running = self.browsers.remove(&session).map(|run| run.running);
        self.discarding.push(browser::discard(session, running));
    }

    /// Atiende a los navegadores abiertos: su estado y los secretos que
    /// haya que guardar. Los que se han cerrado (en su ventana, al caerse
    /// la conexión o por un fallo) se quitan.
    pub(super) fn poll_browsers(
        &mut self,
        ctx: &egui::Context,
        secrets: &mut Vec<(String, String)>,
    ) {
        let mut finished: Vec<(Uuid, Option<String>)> = vec![];
        let mut troubles: Vec<(String, String)> = vec![];
        for (id, run) in &mut self.browsers {
            run.running.poll();
            secrets.append(&mut run.running.secrets_to_save);
            for error in run.running.troubles.drain(..) {
                troubles.push((run.name.clone(), error));
            }
            match &run.running.state {
                // Mientras está abierto se mira de vez en cuando: así se
                // nota enseguida que el usuario ha cerrado su ventana.
                BrowserState::Starting(_) => {
                    ctx.request_repaint_after(Duration::from_millis(300));
                }
                BrowserState::Open(_) => ctx.request_repaint_after(Duration::from_millis(700)),
                BrowserState::Closed => finished.push((*id, None)),
                BrowserState::Failed(error) => finished.push((*id, Some(error.clone()))),
            }
        }
        for (id, error) in finished {
            let run = self.browsers.remove(&id);
            if let (Some(run), Some(error)) = (run, error) {
                troubles.push((run.name, error));
            }
            if self.is_left_over(id) {
                self.discard_browser(id);
            }
        }
        for (nombre, error) in troubles {
            self.notify(
                trf!("Navegador de «{nombre}»: {error}", nombre, error),
                true,
            );
        }
        // Qué perfiles están en uso, para que no se borren desde los
        // ajustes ni desde la ficha del equipo (véase `browser::set_open`).
        browser::set_open(
            self.browsers
                .iter()
                .filter(|(_, run)| run.running.is_running())
                .map(|(id, _)| *id)
                .collect(),
        );
    }

    /// Los navegadores abiertos, para el gestor de túneles: equipo, nombre
    /// y puerto de su SOCKS5.
    pub(super) fn open_browsers(&self) -> Vec<(Uuid, String, Option<u16>)> {
        let mut list: Vec<(Uuid, String, Option<u16>)> = self
            .browsers
            .iter()
            .map(|(id, run)| (*id, run.name.clone(), run.running.port()))
            .collect();
        list.sort_by(|a, b| a.1.cmp(&b.1));
        list
    }
}

/// Los navegadores abiertos en el gestor de túneles, para verlos y
/// cerrarlos. Devuelve el equipo cuyo navegador se ha pedido cerrar.
pub(super) fn open_list(ui: &mut Ui, browsers: &[(Uuid, String, Option<u16>)]) -> Option<Uuid> {
    let mut stop = None;
    ui.add_space(4.0);
    ui.strong(tr("🌐 Navegadores abiertos"));
    if browsers.is_empty() {
        ui.weak(tr(
            "Ninguno. «🌐 Navegador» en el menú de un equipo SSH abre el navegador de esta \
             máquina con todo su tráfico por ese servidor.",
        ));
        return None;
    }
    for (id, name, port) in browsers {
        ui.horizontal(|ui| {
            if ui
                .small_button("⏹")
                .on_hover_text(tr("Cerrar el navegador y su túnel"))
                .clicked()
            {
                stop = Some(*id);
            }
            let shown = crate::mask::names(name);
            match port {
                Some(port) => {
                    ui.colored_label(ok_color(), shown);
                    ui.weak(trf!("SOCKS5 en 127.0.0.1:{puerto}", puerto = port));
                }
                None => {
                    ui.colored_label(warn_color(), shown);
                    ui.weak(tr("abriéndose…"));
                }
            }
        });
    }
    stop
}

// ---------------------------------------------------------------------------
// ⚙ Ajustes → Conexiones → Navegador tunelizado
// ---------------------------------------------------------------------------

/// Lo que ha contestado la comprobación del navegador.
struct Checked {
    program: Result<std::path::PathBuf, String>,
    version: Option<String>,
}

/// Lo que la ventana de ajustes le dice al apartado del navegador para que
/// pueda enseñar la lista de perfiles: de quién es cada uno (la carpeta se
/// llama por el identificador del equipo, que hay que cruzar con el árbol).
#[derive(Clone, Copy)]
pub struct ProfileHosts<'a> {
    /// Nombre del equipo de un perfil; `None`: ya no está en el árbol.
    pub name: &'a dyn Fn(Uuid) -> Option<String>,
}

/// El apartado «Navegador tunelizado» de los ajustes.
#[derive(Default)]
pub struct SettingsPart {
    checking: Option<Receiver<Checked>>,
    checked: Option<Checked>,
    /// Resultado de borrar los perfiles.
    message: Option<(String, bool)>,
    /// Los perfiles guardados, midiéndose y ya medidos (véase
    /// `browser::profiles`).
    listing: Option<Receiver<Vec<browser::Profile>>>,
    profiles: Option<Vec<browser::Profile>>,
}

impl SettingsPart {
    pub fn ui(&mut self, ui: &mut Ui, settings: &mut Settings, hosts: ProfileHosts<'_>) {
        if let Some(rx) = &self.checking
            && let Ok(checked) = rx.try_recv()
        {
            self.checked = Some(checked);
            self.checking = None;
        }
        ui.strong(tr("Navegador tunelizado"));
        ui.weak(tr(
            "«🌐 Navegador» en un equipo SSH abre el navegador que ya tengas instalado \
             (Chromium, Chrome, Edge, Brave) con todo su tráfico por ese servidor: en esa \
             ventana, localhost es el del servidor. GodRemote no instala ningún navegador.",
        ));
        ui.horizontal(|ui| {
            ui.label(tr("Navegador"));
            ui.add(
                egui::TextEdit::singleline(&mut settings.browser.program)
                    .desired_width(250.0)
                    .hint_text(tr("el que se encuentre")),
            )
            .on_hover_text(tr(
                "Ruta del navegador (o su nombre, si está en el PATH). Vacío, se usa el primero \
                 que se encuentre en este equipo. Es de este equipo: no se sincroniza",
            ));
            if ui
                .button("📂")
                .on_hover_text(tr("Elegir el navegador"))
                .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .set_title(tr("Navegador tunelizado"))
                    .pick_file()
            {
                settings.browser.program = path.display().to_string();
            }
            if ui
                .add_enabled(self.checking.is_none(), egui::Button::new(tr("Comprobar")))
                .on_hover_text(tr("Ver qué navegador se usará y su versión"))
                .clicked()
            {
                let chosen = settings.browser.clone();
                self.checking = Some(check(ui.ctx(), chosen));
            }
        });
        if self.checking.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr("Buscando el navegador…"));
            });
        }
        if let Some(checked) = &self.checked {
            match &checked.program {
                Err(problem) => {
                    ui.colored_label(error_color(), problem);
                    if ui.button(tr("Descargar Chromium")).clicked() {
                        let _ = crate::paths::open_url(browser::DOWNLOAD_URL);
                    }
                }
                Ok(program) => {
                    let version = checked
                        .version
                        .clone()
                        .unwrap_or_else(|| tr("no dice su versión").to_string());
                    ui.colored_label(
                        ok_color(),
                        trf!(
                            "Se usará {ruta} ({version})",
                            ruta = program.display(),
                            version
                        ),
                    );
                }
            }
        }
        ui.checkbox(
            &mut settings.browser.no_address_bar,
            tr("Ventana limpia, sin barra de direcciones"),
        )
        .on_hover_text(tr(
            "Solo tiene efecto en los equipos con «Navegador: página de inicio» puesta en su \
             ficha: sin barra y sin página de inicio no habría a dónde ir",
        ));
        ui.add_space(4.0);
        let count = browser::profile_count();
        ui.weak(tr(
            "Cada equipo tiene su propio perfil del navegador en la carpeta de datos de \
             GodRemote, solo para tu usuario: sus cookies y sus sesiones no se mezclan con las \
             de tu navegador ni con las de otros servidores.",
        ));
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    count > 0,
                    egui::Button::new(tr("🗑 Borrar los perfiles guardados")),
                )
                .on_hover_text(tr(
                    "Borra los de todos los equipos, menos los de los navegadores que estén \
                     abiertos",
                ))
                .on_disabled_hover_text(tr("No hay ningún perfil guardado"))
                .clicked()
            {
                self.remove_all();
            }
            if count > 0 {
                ui.weak(trf!("{n} equipo(s) con perfil", n = count));
            }
        });
        if count > 0 {
            self.profiles_ui(ui, hosts);
        }
        if let Some((message, is_error)) = &self.message {
            let color = if *is_error { error_color() } else { ok_color() };
            ui.colored_label(color, crate::mask::message(message));
        }
    }

    /// La lista de los perfiles guardados, para elegir cuál se borra: de
    /// quién es cada uno, lo que ocupa, cuándo se usó y su propio 🗑. Se
    /// mide al abrirla (recorre carpetas) y no en cuanto se abren los
    /// ajustes.
    fn profiles_ui(&mut self, ui: &mut Ui, hosts: ProfileHosts<'_>) {
        let open = egui::CollapsingHeader::new(tr("Ver y elegir los perfiles"))
            .id_salt("browser_profiles")
            .show(ui, |ui| {
                self.poll_listing();
                let Some(profiles) = self.profiles.clone() else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(tr("Midiendo los perfiles…"));
                    });
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                    return;
                };
                if profiles.is_empty() {
                    ui.weak(tr("No hay ningún perfil guardado"));
                    return;
                }
                let total: u64 = profiles.iter().map(|p| p.size).sum();
                ui.horizontal(|ui| {
                    ui.weak(trf!(
                        "En total ocupan {tamano}",
                        tamano = crate::remote_edit::human_size(total)
                    ));
                    if ui
                        .small_button("🔄")
                        .on_hover_text(tr("Volver a medirlos"))
                        .clicked()
                    {
                        self.profiles = None;
                    }
                });
                let mut remove = None;
                egui::Grid::new("browser_profiles_grid")
                    .num_columns(4)
                    .spacing([10.0, 4.0])
                    .show(ui, |ui| {
                        for profile in &profiles {
                            let busy = browser::is_open(profile.session);
                            let button = ui
                                .add_enabled(!busy, egui::Button::new("🗑").small())
                                .on_hover_text(tr("Borrar este perfil"));
                            if match busy {
                                true => button.on_disabled_hover_text(browser::in_use()),
                                false => button,
                            }
                            .clicked()
                            {
                                remove = Some(profile.session);
                            }
                            match (hosts.name)(profile.session) {
                                Some(name) => {
                                    ui.label(crate::mask::names(&name));
                                }
                                // El equipo ya no está en el árbol: es justo
                                // el perfil que interesa limpiar.
                                None => {
                                    ui.colored_label(warn_color(), tr("huérfano"))
                                        .on_hover_text(trf!(
                                            "Su equipo ya no está en el árbol (perfil {id})",
                                            id = profile.session
                                        ));
                                }
                            }
                            let size = crate::remote_edit::human_size(profile.size);
                            ui.label(match profile.partial {
                                true => trf!("más de {tamano}", tamano = size),
                                false => size,
                            });
                            match profile.used {
                                Some(secs) => {
                                    ui.weak(trf!("usado el {fecha}", fecha = local_time(secs)));
                                }
                                None => {
                                    ui.weak("");
                                }
                            }
                            ui.end_row();
                        }
                    });
                if let Some(session) = remove {
                    self.remove_one(session);
                }
            })
            .openness
            > 0.0;
        // Cerrada la lista, la siguiente vez se vuelve a medir.
        if !open && self.profiles.is_some() {
            self.profiles = None;
        }
    }

    /// Recoge la medición de los perfiles, o la empieza si no hay ninguna.
    fn poll_listing(&mut self) {
        if let Some(rx) = &self.listing {
            match rx.try_recv() {
                Ok(list) => {
                    self.profiles = Some(list);
                    self.listing = None;
                }
                // El hilo se fue sin contestar: mejor una lista vacía que un
                // «midiendo…» para siempre.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.profiles = Some(vec![]);
                    self.listing = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.profiles.is_none() && self.listing.is_none() {
            self.listing = Some(list_profiles());
        }
    }

    /// 🗑 de una fila: el perfil de un equipo.
    fn remove_one(&mut self, session: Uuid) {
        if browser::is_open(session) {
            self.message = Some((browser::in_use(), true));
            return;
        }
        self.message = Some(match browser::remove_profile(session) {
            Ok(()) => (tr("Perfil del navegador borrado").to_string(), false),
            Err(e) => (
                trf!("No se pudo borrar el perfil: {error}", error = e),
                true,
            ),
        });
        // Vuelve a medirse: ya no está.
        self.profiles = None;
    }

    /// «🗑 Borrar los perfiles guardados»: todos menos los de los
    /// navegadores abiertos, que se dicen en vez de fallar.
    fn remove_all(&mut self) {
        let mut removed = 0usize;
        let mut busy = 0usize;
        let mut failed = None;
        for profile in browser::profiles() {
            if browser::is_open(profile.session) {
                busy += 1;
                continue;
            }
            match browser::remove_profile(profile.session) {
                Ok(()) => removed += 1,
                Err(e) => failed = Some(e.to_string()),
            }
        }
        self.message = Some(match (failed, busy) {
            (Some(error), _) => (trf!("No se pudieron borrar: {error}", error), true),
            (None, 0) => (trf!("Perfiles borrados: {n}", n = removed), false),
            (None, busy) => (
                trf!(
                    "Perfiles borrados: {n}. Quedan {abiertos} de navegadores abiertos",
                    n = removed,
                    abiertos = busy
                ),
                false,
            ),
        });
        self.profiles = None;
    }
}

/// Mide los perfiles en otro hilo: recorrer carpetas no debe parar la
/// ventana.
fn list_profiles() -> Receiver<Vec<browser::Profile>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(browser::profiles());
    });
    rx
}

/// Fecha y hora locales de un instante en segundos desde 1970.
fn local_time(secs: u64) -> String {
    i64::try_from(secs)
        .ok()
        .and_then(|secs| chrono::DateTime::from_timestamp(secs, 0))
        .map(|utc| {
            utc.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// Busca el navegador y su versión en otro hilo (lanzar un programa y leer
/// su salida no debe parar la ventana).
fn check(ctx: &egui::Context, settings: browser::BrowserSettings) -> Receiver<Checked> {
    let (tx, rx) = std::sync::mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let program = browser::resolve(&settings);
        let version = program.as_ref().ok().and_then(|p| browser::version(p));
        let _ = tx.send(Checked { program, version });
        ctx.request_repaint();
    });
    rx
}

/// La ficha de un equipo SSH: su página de inicio y el borrado de su
/// perfil.
pub fn host_section(ui: &mut Ui, session: Uuid, url: &mut String) -> Option<String> {
    let mut message = None;
    ui.horizontal(|ui| {
        ui.label(tr("Navegador: página de inicio"));
        masked_field(ui, url, crate::mask::foreign, |field| {
            field
                .desired_width(300.0)
                .hint_text(tr("vacío: la página en blanco del navegador"))
        })
        .on_hover_text(tr(
            "Dirección que abre «🌐 Navegador» en este equipo, por ejemplo \
             https://localhost:8006. Solo http:// y https://. Vacía, se abre la ventana en \
             blanco y escribes la dirección que quieras en su barra",
        ));
    });
    if browser::has_profile(session) {
        ui.horizontal(|ui| {
            // Con su navegador abierto no se borra: se dice.
            let busy = browser::is_open(session);
            let button = ui
                .add_enabled(
                    !busy,
                    egui::Button::new(tr("🗑 Borrar el perfil del navegador")).small(),
                )
                .on_hover_text(tr(
                    "Olvida las cookies y las sesiones que el navegador tunelizado haya \
                     guardado de este equipo",
                ));
            let button = match busy {
                true => button.on_disabled_hover_text(browser::in_use()),
                false => button,
            };
            if button.clicked() {
                message = Some(match browser::remove_profile(session) {
                    Ok(()) => tr("Perfil del navegador borrado").to_string(),
                    Err(e) => trf!("No se pudo borrar el perfil: {error}", error = e),
                });
            }
        });
    }
    message
}
