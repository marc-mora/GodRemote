//! Lo que llega de fuera: los destinos de la línea de órdenes y los enlaces
//! (`ssh://…`), al arrancar y con la ventana ya abierta (véase
//! `crate::launch`). Se abren por el mismo camino que la conexión rápida y
//! el doble clic del árbol, así que cuentan como recientes igual que ellos.
//! Un enlace se confirma antes de conectar.

use std::collections::VecDeque;
use std::sync::mpsc::Receiver;

use egui::RichText;
use uuid::Uuid;

use super::util::masked_field;
use super::{App, TabKind, modal};
use crate::i18n::tr;
use crate::launch::{Address, Notice, Origin, Request, Startup, Target};
use crate::mask;
use crate::theme::{Settings, ok_color, warn_color};
use crate::trf;

/// Peticiones pendientes y la que se está confirmando.
#[derive(Default)]
pub(super) struct LaunchUi {
    /// Canal por el que llegan las de las siguientes invocaciones.
    listener: Option<crate::launch::instance::Listener>,
    queue: VecDeque<Request>,
    asking: Option<Confirm>,
}

impl LaunchUi {
    /// Hay una pregunta en pantalla.
    pub(super) fn asking(&self) -> bool {
        self.asking.is_some()
    }

    /// No queda ningún destino de fuera por abrir ni por confirmar.
    pub(super) fn idle(&self) -> bool {
        self.asking.is_none() && self.queue.is_empty()
    }
}

/// Lo que se pregunta antes de abrir una dirección.
struct Confirm {
    /// La dirección, ya completada con lo del equipo guardado (si hay uno).
    address: Address,
    origin: Origin,
    notices: Vec<Notice>,
    /// Equipo guardado que coincide, con su ruta en el árbol.
    saved: Option<(Uuid, String)>,
    /// Usuario que falta: se escribe aquí.
    user: Option<String>,
    focused: bool,
}

/// El usuario de este equipo, para proponerlo cuando falta (como hace
/// OpenSSH).
fn local_user() -> String {
    ["USER", "USERNAME", "LOGNAME"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .map(|user| user.trim().to_string())
        .find(|user| valid_user(user))
        .unwrap_or_default()
}

fn valid_user(user: &str) -> bool {
    !user.is_empty()
        && user.chars().count() <= 128
        && !user.starts_with('-')
        && user.trim() == user
        && !user.chars().any(|c| c.is_control())
}

impl App {
    /// Engancha lo que llega de fuera: los destinos de la línea de órdenes
    /// y el canal de las siguientes invocaciones (véase `main.rs`).
    pub fn with_launch(mut self, startup: Startup) -> Self {
        if let Some(listener) = &startup.listener {
            listener.set_waker(self.waker.clone());
        }
        self.launch.listener = startup.listener;
        // Un espacio de trabajo pedido al arrancar es lo que se abre.
        self.workspaces_requested_at_launch(&startup.requests);
        if !startup.requests.is_empty() {
            self.greeting.step_aside();
        }
        self.launch.queue.extend(startup.requests);
        self
    }

    /// En cada vuelta, también con la ventana minimizada: recoge lo que
    /// llega de otras invocaciones y pide atención al sistema.
    pub(super) fn launch_poll(&mut self, ctx: &egui::Context) {
        let Some(listener) = &self.launch.listener else {
            return;
        };
        let arrived = listener.try_recv();
        if arrived.is_empty() {
            return;
        }
        self.greeting.step_aside();
        self.launch.queue.extend(arrived);
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
            egui::UserAttentionType::Informational,
        ));
        ctx.request_repaint();
    }

    /// Abre las peticiones pendientes, de una en una, y pregunta por las
    /// que hay que confirmar.
    pub(super) fn launch_ui(&mut self, ctx: &egui::Context) {
        // La ventana se cierra (se ha pedido y nadie lo ha impedido en este
        // fotograma: ni la pregunta de salir ni la de los ficheros sin
        // guardar, que van antes): deja ya de escuchar, para que la próxima
        // invocación abra su propia ventana en vez de dejarle sus destinos a
        // esta.
        if self.launch.listener.is_some()
            && ctx.input(|i| i.viewport().close_requested())
            && !ctx.viewport(|v| {
                v.commands
                    .iter()
                    .any(|c| matches!(c, egui::ViewportCommand::CancelClose))
            })
        {
            self.launch.listener = None;
        }
        // Antes, el baúl (los equipos guardados usan sus secretos), las
        // pestañas de la última vez y la pregunta de salir.
        if !self.startup_opened() {
            // Cuando vuelva a enseñarse, el foco irá otra vez a su sitio (al
            // cerrarse esas preguntas se lo queda el terminal).
            if let Some(confirm) = &mut self.launch.asking {
                confirm.focused = false;
            }
            return;
        }
        while self.launch.asking.is_none()
            && !self.workspaces_busy()
            && let Some(request) = self.launch.queue.pop_front()
        {
            self.launch.asking = self.open_request(request);
        }
        self.launch_confirm_ui(ctx);
    }

    /// Ruta de un equipo del árbol, para enseñarla.
    fn saved_label(&self, id: Uuid) -> String {
        let path = self
            .tree
            .session_paths()
            .into_iter()
            .find(|(known, _)| *known == id)
            .map(|(_, path)| path)
            .unwrap_or_default();
        crate::launch::shown(&path)
    }

    /// Abre una petición, o devuelve lo que hay que preguntar antes.
    fn open_request(&mut self, request: Request) -> Option<Confirm> {
        let Request {
            target,
            origin,
            notices,
        } = request;
        let mut address = match target {
            Target::Saved(name) => {
                match crate::launch::find_saved(&self.tree, &name) {
                    Ok(id) => {
                        if let Some(session) = self.tree.resolved_session(id) {
                            self.connect(session, None);
                        }
                    }
                    Err(e) => self.notify(e, true),
                }
                return None;
            }
            Target::Workspace(name) => {
                self.request_workspace_by_name(&name);
                return None;
            }
            Target::Address(address) => address,
        };
        let saved =
            crate::launch::find_match(&self.tree, &address).map(|id| (id, self.saved_label(id)));
        // Con un equipo guardado, lo que no dice el enlace sale de su ficha
        // (y así se enseña lo que de verdad se va a usar).
        if let Some(session) = saved
            .as_ref()
            .and_then(|(id, _)| self.tree.resolved_session(*id))
        {
            address.port.get_or_insert(session.port);
            if address.user.is_empty() {
                address.user = session.username.trim().to_string();
            }
        }
        let missing_user = saved.is_none() && address.user.is_empty() && address.protocol.is_ssh();
        if origin == Origin::Link || missing_user {
            return Some(Confirm {
                address,
                origin,
                notices,
                saved,
                user: missing_user.then(local_user),
                focused: false,
            });
        }
        if !notices.is_empty() {
            let text: Vec<&str> = notices.iter().map(|n| n.text()).collect();
            self.notify(text.join(" "), false);
        }
        self.open_address(&address, saved.map(|(id, _)| id));
        None
    }

    /// Conecta a una dirección: con la ficha del equipo guardado si lo hay
    /// o, si no, como la conexión rápida.
    fn open_address(&mut self, address: &Address, saved: Option<Uuid>) {
        let before = self.tabs.len();
        match saved.and_then(|id| self.tree.resolved_session(id)) {
            Some(session) => self.connect(session, Some(address.protocol)),
            None => self.connect(address.session(), None),
        }
        // SFTP en la carpeta que dice el enlace.
        if let Some(path) = &address.path
            && self.tabs.len() > before
            && let Some(TabKind::Sftp(view)) = self.tabs.last_mut().map(|t| &mut t.kind)
        {
            view.open_at(path.clone());
        }
    }

    fn launch_confirm_ui(&mut self, ctx: &egui::Context) {
        let pending = self.launch.queue.len();
        let Some(confirm) = &mut self.launch.asking else {
            return;
        };
        let id = egui::Id::unique("launch_confirm");
        if !modal::turn(ctx, id) {
            return;
        }
        let mut decision = None;
        egui::Modal::new(id).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(480.0);
            let link = confirm.origin == Origin::Link;
            if link {
                ui.heading(tr("Se ha pedido abrir un enlace: ¿conectar?"));
                ui.label(tr(
                    "Otro programa (el navegador, por ejemplo) ha pedido abrir esta dirección:",
                ));
            } else {
                ui.heading(tr("¿Con qué usuario?"));
            }
            // La dirección, rehecha a partir de lo comprobado y entera: un
            // nombre largo pasa a la línea siguiente, no se recorta.
            let mut shown = confirm.address.clone();
            if let Some(user) = &confirm.user {
                shown.user = user.trim().to_string();
            }
            // (Con el modo presentación, tapada: véase `crate::mask`. Lo que se
            // abre es `confirm.address`. Mientras se escribe el usuario no se
            // apunta, que sería cada trozo: lo apunta su campo al dejarlo.)
            let writing = confirm.focused && confirm.user.is_some() && ui.ctx().text_edit_focused();
            shown.user = if writing {
                mask::names(&shown.user)
            } else {
                mask::user(&shown.user)
            }
            .into_owned();
            shown.host = mask::host(&shown.host).into_owned();
            shown.path = shown.path.map(|path| mask::names(&path).into_owned());
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::Label::new(RichText::new(shown.url()).monospace().strong().size(15.0))
                        .wrap(),
                );
            });
            ui.add_space(4.0);
            egui::Grid::new("launch_confirm_grid")
                .num_columns(2)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    ui.label(tr("Protocolo"));
                    ui.label(shown.protocol.label());
                    ui.end_row();
                    ui.label(tr("Equipo"));
                    ui.add(
                        egui::Label::new(RichText::new(&shown.host).monospace().strong()).wrap(),
                    );
                    ui.end_row();
                    ui.label(tr("Puerto"));
                    ui.monospace(shown.port().to_string());
                    ui.end_row();
                    ui.label(tr("Usuario"));
                    match &mut confirm.user {
                        Some(user) => {
                            let field = masked_field(ui, user, mask::user, |field| {
                                field.desired_width(220.0).hint_text(tr("usuario"))
                            });
                            // Tecleado, falta solo el usuario: se escribe y
                            // con Intro se conecta. Un enlace no: el foco va
                            // a «Cancelar».
                            if !link && !confirm.focused {
                                field.request_focus();
                                confirm.focused = true;
                            }
                            if !link
                                && field.lost_focus()
                                && modal::pressed(ui, egui::Key::Enter)
                                && valid_user(user.trim())
                            {
                                decision = Some(true);
                            }
                        }
                        None if shown.user.is_empty() => {
                            ui.weak(tr("ninguno"));
                        }
                        None => {
                            ui.add(egui::Label::new(RichText::new(&shown.user).monospace()).wrap());
                        }
                    }
                    ui.end_row();
                    if let Some(path) = &shown.path {
                        ui.label(tr("Carpeta"));
                        ui.add(egui::Label::new(RichText::new(path).monospace()).wrap());
                        ui.end_row();
                    }
                });
            ui.add_space(4.0);
            match &confirm.saved {
                Some((_, label)) => {
                    ui.label(trf!(
                        "Es el equipo guardado «{equipo}»: se usará su ficha (usuario, \
                         autenticación y saltos).",
                        equipo = mask::names(label)
                    ));
                }
                None => {
                    ui.weak(tr(
                        "No coincide con ningún equipo guardado: será una conexión rápida, sin \
                         nada guardado.",
                    ));
                }
            }
            for notice in &confirm.notices {
                ui.colored_label(warn_color(), format!("⚠ {}", notice.text()));
            }
            match pending {
                0 => {}
                1 => {
                    ui.weak(tr("Después queda otra petición."));
                }
                n => {
                    ui.weak(trf!("Después quedan {n} peticiones más.", n));
                }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let ready = confirm.user.as_ref().is_none_or(|u| valid_user(u.trim()));
                if ui
                    .add_enabled(ready, egui::Button::new(tr("Conectar")))
                    .clicked()
                {
                    decision = Some(true);
                }
                let cancel = ui.button(tr("Cancelar"));
                // El foco, en «Cancelar»: una tecla de más no conecta.
                if !confirm.focused {
                    cancel.request_focus();
                    confirm.focused = true;
                }
                if cancel.clicked() || modal::pressed(ui, egui::Key::Escape) {
                    decision = Some(false);
                }
            });
        });
        let Some(connect) = decision else {
            return;
        };
        let confirm = self.launch.asking.take().filter(|_| connect);
        let Some(confirm) = confirm else {
            return self.refocus_after_question(ctx);
        };
        let mut address = confirm.address;
        if let Some(user) = confirm.user {
            address.user = user.trim().to_string();
        }
        self.open_address(&address, confirm.saved.map(|(id, _)| id));
        self.focus_active_terminal();
    }
}

// --- Ajustes: enlaces del sistema --------------------------------------------

/// Lo que guarda la sección de los enlaces en la ventana de ajustes.
#[derive(Default)]
pub(super) struct LinksState {
    /// Trabajo en marcha (registrar, deshacer o mirar quién los abre).
    job: Option<Receiver<LinksOutcome>>,
    /// Ya se ha preguntado al sistema quién abre los enlaces.
    asked: bool,
    /// Quién los abre ahora.
    status: Option<String>,
    /// Resultado de lo último que se ha hecho.
    message: Option<(String, bool)>,
}

struct LinksOutcome {
    message: Option<Result<String, String>>,
    status: String,
}

impl LinksState {
    fn start(&mut self, ctx: &egui::Context, action: Option<fn() -> Result<String, String>>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let message = action.map(|action| action());
            let status = crate::launch::register::status().summary();
            let _ = tx.send(LinksOutcome { message, status });
            ctx.request_repaint();
        });
        self.job = Some(rx);
        self.asked = true;
    }

    fn poll(&mut self) {
        let Some(outcome) = self.job.as_ref().and_then(|job| job.try_recv().ok()) else {
            return;
        };
        self.job = None;
        self.status = Some(outcome.status);
        if let Some(result) = outcome.message {
            self.message = Some(match result {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            });
        }
    }
}

/// Sección de los ajustes: una sola ventana y los enlaces del sistema.
pub(super) fn links_section(ui: &mut egui::Ui, settings: &mut Settings, state: &mut LinksState) {
    use crate::launch::register;
    ui.strong(tr("Enlaces ssh://, sftp://… y línea de órdenes"));
    ui.checkbox(
        &mut settings.single_window,
        tr("Abrir los enlaces en la ventana que ya esté abierta"),
    )
    .on_hover_text(tr(
        "Si GodRemote ya está abierto, los enlaces y los destinos de la línea de órdenes \
         (godremote ssh://…) abren una pestaña en esa ventana en lugar de otra nueva. Vale \
         para las próximas veces que se abra GodRemote",
    ));
    if register::AVAILABLE {
        state.poll();
        if !state.asked {
            state.start(ui.ctx(), None);
        }
        let busy = state.job.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !busy,
                    egui::Button::new(tr("Usar GodRemote para los enlaces ssh://, sftp://…")),
                )
                .on_hover_text(tr(
                    "Solo para tu usuario y sin permisos de administrador: el sistema abrirá con \
                     GodRemote los enlaces ssh://, sftp://, rdp://, vnc:// y telnet://",
                ))
                .clicked()
            {
                state.start(ui.ctx(), Some(register::register));
            }
            if ui
                .add_enabled(!busy, egui::Button::new(tr("Dejar de usarlo")))
                .on_hover_text(tr(
                    "Quita lo que registró GodRemote; lo de otros programas no se toca",
                ))
                .clicked()
            {
                state.start(ui.ctx(), Some(register::unregister));
            }
            if busy {
                ui.spinner();
            }
        });
        if let Some((message, error)) = &state.message {
            let color = if *error { warn_color() } else { ok_color() };
            ui.colored_label(color, mask::names(message));
        }
        if let Some(status) = &state.status {
            ui.weak(mask::names(status));
        }
    } else {
        ui.weak(tr(
            "En macOS los enlaces no llegan a GodRemote (la librería de ventanas no los \
             entrega); la línea de órdenes sí funciona: godremote ssh://usuario@equipo.",
        ));
    }
    ui.weak(tr(
        "Antes de conectar por un enlace se pide confirmación, y la contraseña que traiga se \
         ignora.",
    ));
}
