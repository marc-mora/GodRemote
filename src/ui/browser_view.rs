//! El navegador tunelizado en la interfaz ([`crate::browser`]): la acción
//! «🌐 Navegador» de un equipo SSH, lo que se ve mientras está abierto (en
//! la cabecera de su terminal y en el gestor de túneles), su cierre y su
//! apartado de ⚙ Ajustes → Conexiones.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use egui::Ui;
use uuid::Uuid;

use super::{App, TabKind};
use crate::browser::{self, BrowserState, RunningBrowser};
use crate::i18n::tr;
use crate::model::Session;
use crate::ssh::SshHandle;
use crate::theme::{Settings, error_color, ok_color, warn_color};
use crate::trf;

/// Un navegador tunelizado abierto por GodRemote.
pub(super) struct BrowserRun {
    pub running: RunningBrowser,
    /// Nombre del equipo, para los avisos y las listas.
    pub name: String,
    /// Pestaña de la que salió, si salió de una: al cerrarla se cierra él.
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
            TabKind::Terminal(term) => term.ssh.clone().filter(|_| term.is_connected()),
            _ => None,
        };
        let tab = tab.id;
        self.start_browser(session, handle, Some(tab));
    }

    /// «🌐 Navegador» en el menú del árbol: con la conexión de un terminal
    /// suyo que siga vivo o, si no hay, con una propia.
    pub(super) fn open_browser_for_session(&mut self, id: Uuid) {
        let Some(session) = self.tree.resolved_session(id) else {
            return;
        };
        let live = self.tabs.iter().find_map(|tab| match &tab.kind {
            TabKind::Terminal(term)
                if tab.session.as_ref().is_some_and(|s| s.id == id) && term.is_connected() =>
            {
                term.ssh.clone().map(|handle| (handle, tab.id))
            }
            _ => None,
        });
        match live {
            Some((handle, tab)) => self.start_browser(session, Some(handle), Some(tab)),
            None => self.start_browser(session, None, None),
        }
    }

    /// Abre el navegador de un equipo: su proxy SOCKS5 sobre la conexión
    /// SSH y la ventana del navegador que haya en esta máquina.
    fn start_browser(&mut self, session: Session, handle: Option<SshHandle>, tab: Option<u64>) {
        let name = session.display_name();
        if !session.protocol.is_ssh() {
            return self.notify(tr("El navegador tunelizado solo vale en equipos SSH"), true);
        }
        if self
            .browsers
            .get(&session.id)
            .is_some_and(|run| run.running.is_running())
        {
            return self.notify(
                trf!("El navegador de «{nombre}» ya está abierto", nombre = name),
                false,
            );
        }
        // El navegador de esta máquina: sin ninguno no se abre el túnel.
        let program = match browser::resolve(&self.settings.browser) {
            Ok(program) => program,
            Err(e) => return self.notify(e, true),
        };
        let profile = match browser::create_profile(session.id) {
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
        // La página de inicio se validó al guardar la ficha; se vuelve a
        // validar porque el fichero se puede haber editado a mano.
        let url = browser::check_url(&session.browser_url).unwrap_or_default();
        let source = match handle {
            Some(handle) => browser::Source::Existing(handle),
            None => match self.endpoint_for(&session) {
                Ok(endpoint) => browser::Source::Connect(Box::new(endpoint)),
                Err(e) => return self.notify(e, true),
            },
        };
        let launch = browser::Launch {
            profile,
            url,
            no_address_bar: self.settings.browser.no_address_bar,
        };
        let running = browser::spawn(
            self.rt.handle(),
            source,
            program,
            launch,
            self.prompter.clone(),
        );
        self.browsers
            .insert(session.id, BrowserRun { running, name, tab });
    }

    /// Cierra el navegador de un equipo y su túnel.
    pub(super) fn stop_browser(&mut self, session: Uuid) {
        // Al soltarlo se cierran la ventana y el túnel (véase
        // `RunningBrowser::drop`).
        self.browsers.remove(&session);
    }

    /// Los navegadores que salieron de una pestaña se van con ella.
    pub(super) fn close_browsers_of_tab(&mut self, tab: u64) {
        self.browsers.retain(|_, run| run.tab != Some(tab));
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
        for (id, run) in &mut self.browsers {
            run.running.poll();
            secrets.append(&mut run.running.secrets_to_save);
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
                self.notify(
                    trf!("Navegador de «{nombre}»: {error}", nombre = run.name, error),
                    true,
                );
            }
        }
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
            match port {
                Some(port) => {
                    ui.colored_label(ok_color(), name);
                    ui.weak(trf!("SOCKS5 en 127.0.0.1:{puerto}", puerto = port));
                }
                None => {
                    ui.colored_label(warn_color(), name);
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

/// El apartado «Navegador tunelizado» de los ajustes.
#[derive(Default)]
pub struct SettingsPart {
    checking: Option<Receiver<Checked>>,
    checked: Option<Checked>,
    /// Resultado de borrar los perfiles.
    message: Option<(String, bool)>,
}

impl SettingsPart {
    pub fn ui(&mut self, ui: &mut Ui, settings: &mut Settings) {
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
        let profiles = browser::profile_count();
        ui.weak(tr(
            "Cada equipo tiene su propio perfil del navegador en la carpeta de datos de \
             GodRemote, solo para tu usuario: sus cookies y sus sesiones no se mezclan con las \
             de tu navegador ni con las de otros servidores.",
        ));
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    profiles > 0,
                    egui::Button::new(tr("🗑 Borrar los perfiles guardados")),
                )
                .on_disabled_hover_text(tr("No hay ningún perfil guardado"))
                .clicked()
            {
                self.message = Some(match browser::remove_all_profiles() {
                    Ok(n) => (trf!("Perfiles borrados: {n}", n), false),
                    Err(e) => (trf!("No se pudieron borrar: {error}", error = e), true),
                });
            }
            if profiles > 0 {
                ui.weak(trf!("{n} equipo(s) con perfil", n = profiles));
            }
        });
        if let Some((message, is_error)) = &self.message {
            let color = if *is_error { error_color() } else { ok_color() };
            ui.colored_label(color, message);
        }
    }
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
        ui.add(
            egui::TextEdit::singleline(url)
                .desired_width(300.0)
                .hint_text(tr("vacío: la página en blanco del navegador")),
        )
        .on_hover_text(tr(
            "Dirección que abre «🌐 Navegador» en este equipo, por ejemplo \
             https://localhost:8006. Solo http:// y https://. Vacía, se abre la ventana en \
             blanco y escribes la dirección que quieras en su barra",
        ));
    });
    if browser::has_profile(session) {
        ui.horizontal(|ui| {
            if ui
                .small_button(tr("🗑 Borrar el perfil del navegador"))
                .on_hover_text(tr(
                    "Olvida las cookies y las sesiones que el navegador tunelizado haya \
                     guardado de este equipo",
                ))
                .clicked()
            {
                message = Some(match browser::remove_profile(session) {
                    Ok(()) => tr("Perfil del navegador borrado").to_string(),
                    Err(e) => trf!("No se pudo borrar el perfil: {error}", error = e),
                });
            }
        });
    }
    message
}
