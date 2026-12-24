//! Ventana «🐳 Contenedores…»: lo que corre en un equipo (Docker, Podman y
//! Kubernetes), con shell, registro y arrancar, parar o reiniciar. Y su
//! enganche con la aplicación: las pestañas de terminal que se abren dentro
//! de un contenedor (que se reconectan y se duplican como tales, no como
//! una shell del equipo).

use std::collections::{HashMap, HashSet};

use egui::{Color32, RichText};
use uuid::Uuid;

use super::{App, TabKind, modal};
use crate::containers::{
    self, Action, Container, EngineList, Event, Explorer, Inventory, Job, KubeList, KubeScope, Pod,
    Query, RunState, Source,
};
use crate::i18n::tr;
use crate::mask::{self, Kind};
use crate::model::{Node, Session};
use crate::old_algorithms::Notes;
use crate::ssh::SshHandle;
use crate::terminal::{INITIAL_COLS, INITIAL_ROWS, TermBackend, TerminalView};
use crate::theme::{ok_color, warn_color};
use crate::{mark, trf};

/// Lo que abre una pestaña dentro de un contenedor: lo justo para volver a
/// abrirla (al reconectar o al duplicarla).
#[derive(Clone)]
struct ShellSpec {
    /// Equipo del árbol; `None` es este equipo.
    host: Option<Session>,
    argv: Vec<String>,
    sudo: bool,
    title: String,
    /// Es su registro y no una shell.
    logs: bool,
}

/// Las ventanas de contenedores abiertas y las pestañas que salieron de
/// ellas.
#[derive(Default)]
pub(super) struct ContainersUi {
    windows: Vec<ContainersWindow>,
    /// Pestañas abiertas dentro de un contenedor, por identificador.
    shells: HashMap<u64, ShellSpec>,
    next_window: u64,
}

impl ContainersUi {
    /// La pestaña es una shell o un registro de un contenedor.
    pub(super) fn owns_tab(&self, tab: u64) -> bool {
        self.shells.contains_key(&tab)
    }
}

/// Lo que la ventana pide a la aplicación.
enum Request {
    /// Abrir una pestaña con esta orden.
    Open {
        argv: Vec<String>,
        title: String,
        logs: bool,
    },
    /// Abrir en un navegador un puerto que publica un contenedor.
    Link(String),
    /// Guardar en la ficha del equipo la opción de sudo.
    SaveSudo(bool),
}

/// Una acción a la espera de confirmación.
struct Pending {
    program: String,
    engine: &'static str,
    action: Action,
    id: String,
    name: String,
}

struct ContainersWindow {
    serial: u64,
    /// Equipo del árbol (con lo heredado de su carpeta); `None` es este
    /// equipo.
    session: Option<Session>,
    host_name: String,
    explorer: Explorer,
    /// Conexión con el equipo, para abrir las pestañas sobre ella.
    handle: Option<SshHandle>,
    query: Query,
    filter: String,
    inventory: Option<Inventory>,
    loading: bool,
    /// Progreso de la conexión.
    progress: Option<String>,
    /// Último resultado (texto y si es un error).
    message: Option<(String, bool)>,
    updated: Option<chrono::DateTime<chrono::Local>>,
    confirm: Option<Pending>,
    /// El botón «Cancelar» de la confirmación ya tiene el foco.
    confirm_focused: bool,
    /// Hay una acción en marcha.
    acting: bool,
    open: bool,
    /// Traerla delante en el siguiente fotograma.
    raise: bool,
}

impl ContainersWindow {
    fn new(
        serial: u64,
        session: Option<Session>,
        handle: Option<SshHandle>,
        explorer: Explorer,
    ) -> Self {
        let host_name = session
            .as_ref()
            .map(Session::display_name)
            .unwrap_or_else(|| tr("este equipo").to_string());
        let mut window = Self {
            serial,
            query: Query {
                sudo: session.as_ref().is_some_and(|s| s.containers_sudo),
                ..Default::default()
            },
            session,
            host_name,
            explorer,
            handle,
            filter: String::new(),
            inventory: None,
            loading: false,
            progress: None,
            message: None,
            updated: None,
            confirm: None,
            confirm_focused: false,
            acting: false,
            open: true,
            raise: false,
        };
        window.refresh();
        window
    }

    fn id(&self) -> egui::Id {
        egui::Id::unique(("containers_window", self.serial))
    }

    fn refresh(&mut self) {
        self.loading = true;
        self.explorer.send(Job::Refresh(self.query.clone()));
    }

    /// Lo pide el usuario: el último mensaje ya no viene a cuento.
    fn refresh_now(&mut self) {
        self.message = None;
        self.refresh();
    }

    /// Atiende al trabajo de fondo. Devuelve los secretos que haya que
    /// guardar en el baúl.
    fn poll(&mut self) -> Vec<(String, String)> {
        let mut secrets = vec![];
        for event in self.explorer.poll() {
            match event {
                Event::Status(text) => self.progress = Some(text),
                Event::Connected(handle) => self.handle = Some(handle),
                Event::SaveSecrets(mut found) => secrets.append(&mut found),
                Event::Listed(result) => {
                    self.loading = false;
                    self.progress = None;
                    match result {
                        Ok(inventory) => {
                            // El espacio de nombres elegido ya no existe.
                            if let (KubeScope::Namespace(chosen), Some(kube)) =
                                (&self.query.scope, &inventory.kube)
                                && kube.namespaces_error.is_none()
                                && !kube.namespaces.contains(chosen)
                            {
                                self.query.scope = KubeScope::Context;
                            }
                            self.inventory = Some(*inventory);
                            self.updated = Some(chrono::Local::now());
                            if self.message.as_ref().is_some_and(|(_, error)| *error) {
                                self.message = None;
                            }
                        }
                        Err(error) => self.message = Some((error, true)),
                    }
                }
                Event::Acted {
                    name,
                    action,
                    result,
                } => {
                    self.acting = false;
                    self.message = Some(match result {
                        Ok(()) => (
                            match action {
                                Action::Start => trf!("«{nombre}» arrancado", nombre = name),
                                Action::Stop => trf!("«{nombre}» parado", nombre = name),
                                Action::Restart => trf!("«{nombre}» reiniciado", nombre = name),
                            },
                            false,
                        ),
                        Err(error) => (trf!("«{nombre}»: {error}", nombre = name, error), true),
                    });
                    self.refresh();
                }
            }
        }
        secrets
    }

    fn show(&mut self, ctx: &egui::Context) -> Vec<Request> {
        let mut requests = vec![];
        let mut open = self.open;
        let id = self.id();
        if std::mem::take(&mut self.raise) {
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, id));
        }
        let title = trf!(
            "🐳 Contenedores · {equipo}",
            equipo = mask::names(&self.host_name)
        );
        egui::Window::new(title)
            .id(id)
            .open(&mut open)
            .default_size([1000.0, 560.0])
            .resizable(true)
            .show(ctx, |ui| self.contents(ui, &mut requests));
        self.open = open;
        self.confirm_ui(ctx);
        requests
    }

    fn contents(&mut self, ui: &mut egui::Ui, requests: &mut Vec<Request>) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!self.loading, egui::Button::new(tr("⟳ Actualizar")))
                .clicked()
            {
                self.refresh_now();
            }
            if ui
                .checkbox(&mut self.query.all, tr("Ver también los parados"))
                .changed()
            {
                self.refresh_now();
            }
            if self.session.is_some()
                && ui
                    .checkbox(&mut self.query.sudo, tr("Usar sudo para docker/podman"))
                    .on_hover_text(tr(
                        "Para equipos donde el usuario no está en el grupo docker. Se usa \
                         «sudo -n»: si sudo pide contraseña, se dice y no se espera. Se guarda \
                         en la ficha del equipo",
                    ))
                    .changed()
            {
                requests.push(Request::SaveSudo(self.query.sudo));
                self.refresh_now();
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text(tr("filtrar…"))
                    .desired_width(160.0),
            );
            if self.loading {
                ui.spinner();
                let progress = self.progress.as_deref();
                ui.weak(mask::foreign(
                    progress.unwrap_or(tr("Preguntando al equipo…")),
                ));
            }
        });
        match &self.message {
            Some((text, true)) => {
                ui.colored_label(ui.visuals().error_fg_color, mask::foreign(text));
            }
            Some((text, false)) => {
                ui.colored_label(ok_color(), mask::foreign(text));
            }
            None => {
                if let Some(at) = self.updated {
                    ui.weak(trf!(
                        "Actualizado a las {hora}",
                        hora = at.format("%H:%M:%S")
                    ));
                }
            }
        }
        ui.separator();
        let Some(inventory) = self.inventory.take() else {
            return;
        };
        let filter = self.filter.trim().to_lowercase();
        let now = chrono::Utc::now().timestamp();
        let mut chosen: Option<Chosen> = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if inventory.is_empty() {
                    ui.label(trf!(
                        "No se ha encontrado Docker, Podman ni kubectl en {equipo}.",
                        equipo = mask::names(&self.host_name)
                    ));
                    if self.session.is_some() {
                        ui.weak(tr(
                            "Se buscan en el PATH de una sesión SSH sin terminal y en \
                             /usr/local/bin, /snap/bin y /opt/homebrew/bin.",
                        ));
                    }
                }
                for list in &inventory.engines {
                    engine_section(ui, list, &filter, now, !self.acting, &mut chosen);
                }
                if let Some(kube) = &inventory.kube {
                    kube_section(ui, kube, &filter, now, &mut chosen);
                }
            });
        self.inventory = Some(inventory);
        match chosen {
            None => {}
            Some(Chosen::Open { argv, name, logs }) => {
                let title = if logs {
                    trf!(
                        "{contenedor} @ {equipo} (registro)",
                        contenedor = name,
                        equipo = self.host_name
                    )
                } else {
                    format!("{name} @ {}", self.host_name)
                };
                self.message = Some((trf!("Abierta la pestaña «{titulo}»", titulo = title), false));
                requests.push(Request::Open { argv, title, logs });
            }
            Some(Chosen::Link(url)) => requests.push(Request::Link(url)),
            Some(Chosen::Ask(pending)) => {
                self.confirm = Some(pending);
                self.confirm_focused = false;
            }
            Some(Chosen::Scope(scope)) => {
                self.query.scope = scope;
                self.refresh_now();
            }
        }
    }

    /// Pregunta antes de arrancar, parar o reiniciar.
    fn confirm_ui(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.confirm else {
            return;
        };
        let question = match pending.action {
            Action::Start => trf!(
                "¿Arrancar el contenedor «{nombre}» ({motor})?",
                nombre = pending.name,
                motor = pending.engine
            ),
            Action::Stop => trf!(
                "¿Parar el contenedor «{nombre}» ({motor})?",
                nombre = pending.name,
                motor = pending.engine
            ),
            Action::Restart => trf!(
                "¿Reiniciar el contenedor «{nombre}» ({motor})?",
                nombre = pending.name,
                motor = pending.engine
            ),
        };
        let mut decided = None;
        egui::Modal::new(egui::Id::unique(("containers_confirm", self.serial))).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(380.0);
            ui.label(RichText::new(mask::foreign(&question)).strong());
            ui.weak(trf!("en {equipo}", equipo = mask::names(&self.host_name)));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let label = format!("{} {}", pending.action.icon(), tr(pending.action.label()));
                if ui.button(label).clicked() {
                    decided = Some(true);
                }
                // El foco, en «Cancelar»: una tecla de más no para nada.
                let cancel = ui.button(tr("Cancelar"));
                if !self.confirm_focused {
                    cancel.request_focus();
                    self.confirm_focused = true;
                }
                if cancel.clicked() || modal::pressed(ui, egui::Key::Escape) {
                    decided = Some(false);
                }
            });
        });
        match decided {
            Some(true) => {
                let Some(pending) = self.confirm.take() else {
                    return;
                };
                self.acting = true;
                self.message = None;
                self.explorer.send(Job::Act {
                    program: pending.program,
                    action: pending.action,
                    id: pending.id,
                    name: pending.name,
                    sudo: self.query.sudo,
                });
            }
            Some(false) => self.confirm = None,
            None => {}
        }
    }
}

/// Lo que se ha pulsado en la lista.
enum Chosen {
    Open {
        argv: Vec<String>,
        name: String,
        logs: bool,
    },
    Link(String),
    Ask(Pending),
    Scope(KubeScope),
}

fn state_color(ui: &egui::Ui, state: &RunState) -> Color32 {
    match state {
        RunState::Running => ok_color(),
        RunState::Paused | RunState::Restarting | RunState::Created | RunState::Removing => {
            warn_color()
        }
        RunState::Dead => ui.visuals().error_fg_color,
        RunState::Exited | RunState::Other(_) => ui.visuals().weak_text_color(),
    }
}

fn container_matches(container: &Container, filter: &str) -> bool {
    filter.is_empty()
        || [
            container.name.as_str(),
            container.image.as_str(),
            container.status.as_str(),
            container.ports.as_str(),
            container.short_id(),
            &container.state.label(),
        ]
        .iter()
        .any(|text| text.to_lowercase().contains(filter))
}

fn pod_matches(pod: &Pod, filter: &str) -> bool {
    let hit = |text: &str| text.to_lowercase().contains(filter);
    filter.is_empty()
        || hit(&pod.name)
        || hit(&pod.namespace)
        || hit(&pod.status)
        || pod.containers.iter().any(|c| hit(&c.name))
}

/// Un texto del servidor en una celda: recortado si es largo (entero al
/// pasar el ratón). (Un contenedor o una imagen pueden llevar el nombre de un
/// equipo o de una carpeta del árbol: véase `crate::mask`.)
fn cell(ui: &mut egui::Ui, text: &str, max: usize, strong: bool) -> egui::Response {
    let text = &*mask::names(text);
    let shown = containers::shown(text, max);
    let label = if strong {
        RichText::new(&shown).strong()
    } else {
        RichText::new(&shown)
    };
    let response = ui.add(egui::Label::new(label).extend());
    if shown != text {
        response.on_hover_text(text)
    } else {
        response
    }
}

/// Los puertos de un contenedor. Los que publica en su equipo, si está en
/// marcha, se pueden pulsar.
fn ports_cell(ui: &mut egui::Ui, container: &Container, chosen: &mut Option<Chosen>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let mut room = 56;
        for port in container.ports.split(", ") {
            let width = port.chars().count();
            if width > room {
                ui.label("…").on_hover_text(mask::names(&container.ports));
                break;
            }
            room -= width;
            let url = crate::links::published(port).filter(|_| container.state.is_running());
            let port = mask::names(port);
            let Some(url) = url else {
                ui.add(egui::Label::new(&*port).extend());
                continue;
            };
            let link = ui.add(egui::Link::new(&*port));
            if link.on_hover_text(mask::names(&url)).clicked() {
                *chosen = Some(Chosen::Link(url));
            }
        }
    });
}

/// Los dos botones de abrir: shell y registro.
fn open_buttons(
    ui: &mut egui::Ui,
    shell: Option<Vec<String>>,
    logs: Option<Vec<String>>,
    running: bool,
    name: &str,
    chosen: &mut Option<Chosen>,
) {
    let shell_ok = running && shell.is_some();
    if ui
        .add_enabled(shell_ok, egui::Button::new("💻").small())
        .on_hover_text(tr("Abrir una shell (bash si lo tiene, si no sh)"))
        .on_disabled_hover_text(if shell.is_some() {
            tr("No está en marcha")
        } else {
            tr("Sin acciones: el servidor dio un nombre o un identificador no válido")
        })
        .clicked()
        && let Some(argv) = shell
    {
        *chosen = Some(Chosen::Open {
            argv,
            name: name.to_string(),
            logs: false,
        });
    }
    if ui
        .add_enabled(logs.is_some(), egui::Button::new("📄").small())
        .on_hover_text(trf!(
            "Ver el registro: las últimas {n} líneas y lo que vaya llegando",
            n = containers::LOG_TAIL
        ))
        .on_disabled_hover_text(tr(
            "Sin acciones: el servidor dio un nombre o un identificador no válido",
        ))
        .clicked()
        && let Some(argv) = logs
    {
        *chosen = Some(Chosen::Open {
            argv,
            name: name.to_string(),
            logs: true,
        });
    }
}

/// La lista de Docker o de Podman.
fn engine_section(
    ui: &mut egui::Ui,
    list: &EngineList,
    filter: &str,
    now: i64,
    can_act: bool,
    chosen: &mut Option<Chosen>,
) {
    let engine = list.engine.label();
    let title = match &list.error {
        Some(_) => format!("{engine} ⚠"),
        None => format!("{engine} ({})", list.containers.len()),
    };
    egui::CollapsingHeader::new(RichText::new(title).strong())
        .id_salt(("containers_engine", engine))
        .default_open(true)
        .show(ui, |ui| {
            if let Some(error) = &list.error {
                ui.colored_label(ui.visuals().error_fg_color, mask::foreign(error));
                return;
            }
            if list.containers.is_empty() {
                ui.weak(tr("No hay contenedores."));
                return;
            }
            if list.truncated {
                ui.colored_label(
                    warn_color(),
                    trf!("Se enseñan los {n} primeros.", n = list.containers.len()),
                );
            }
            let shown: Vec<&Container> = list
                .containers
                .iter()
                .filter(|c| container_matches(c, filter))
                .collect();
            if shown.is_empty() {
                ui.weak(tr("Ninguno coincide con el filtro."));
                return;
            }
            egui::Grid::new(("containers_grid", engine))
                .striped(true)
                .spacing([12.0, 4.0])
                .show(ui, |ui| {
                    for header in [
                        mark!("Nombre"),
                        mark!("Imagen"),
                        mark!("Estado"),
                        mark!("Puertos"),
                        mark!("Antigüedad"),
                        "",
                    ] {
                        ui.strong(tr(header));
                    }
                    ui.end_row();
                    for container in shown {
                        container_row(ui, list, container, now, can_act, chosen);
                        ui.end_row();
                    }
                });
        });
}

fn container_row(
    ui: &mut egui::Ui,
    list: &EngineList,
    container: &Container,
    now: i64,
    can_act: bool,
    chosen: &mut Option<Chosen>,
) {
    let name = cell(ui, &container.name, 40, true);
    if container.actionable() {
        name.on_hover_text(trf!("ID: {id}", id = container.short_id()));
    }
    cell(ui, &container.image, 48, false);
    ui.colored_label(state_color(ui, &container.state), container.state.label())
        .on_hover_text(&container.status);
    ports_cell(ui, container, chosen);
    ui.label(
        container
            .created
            .map(|created| containers::age(created, now))
            .unwrap_or_else(|| container.running_for.clone()),
    );
    ui.horizontal(|ui| {
        let Some(id) = &container.id else {
            ui.weak(tr("(sin acciones)")).on_hover_text(tr(
                "Sin acciones: el servidor dio un nombre o un identificador no válido",
            ));
            return;
        };
        open_buttons(
            ui,
            containers::shell_argv(&list.program, id),
            containers::logs_argv(&list.program, id),
            container.state.is_running(),
            &container.name,
            chosen,
        );
        for action in Action::ALL {
            let enabled = can_act && action.applies(&container.state);
            if ui
                .add_enabled(enabled, egui::Button::new(action.icon()).small())
                .on_hover_text(tr(action.label()))
                .clicked()
            {
                *chosen = Some(Chosen::Ask(Pending {
                    program: list.program.clone(),
                    engine: list.engine.label(),
                    action,
                    id: id.clone(),
                    name: container.name.clone(),
                }));
            }
        }
    });
}

/// Kubernetes: el contexto, el espacio de nombres y los pods.
fn kube_section(
    ui: &mut egui::Ui,
    kube: &KubeList,
    filter: &str,
    now: i64,
    chosen: &mut Option<Chosen>,
) {
    let title = match &kube.error {
        Some(_) => "Kubernetes ⚠".to_string(),
        None => trf!("Kubernetes ({n} pods)", n = kube.pods.len()),
    };
    egui::CollapsingHeader::new(RichText::new(title).strong())
        .id_salt("containers_kube")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("Contexto:"));
                // (Es el nombre del clúster, y a menudo el del cliente.)
                let context = kube.context.as_deref();
                ui.strong(match context {
                    Some(context) => mask::told(Kind::Host, context),
                    None => tr("(ninguno)").into(),
                });
                ui.separator();
                ui.label(tr("Espacio de nombres:"));
                let selected = match &kube.scope {
                    KubeScope::Context => {
                        trf!(
                            "{nombre} (el del contexto)",
                            nombre = mask::names(&kube.context_namespace)
                        )
                    }
                    KubeScope::All => tr("(todos)").to_string(),
                    KubeScope::Namespace(name) => mask::names(name).into_owned(),
                };
                egui::ComboBox::from_id_salt("containers_namespace")
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        let context = trf!(
                            "{nombre} (el del contexto)",
                            nombre = mask::names(&kube.context_namespace)
                        );
                        let options = [
                            (KubeScope::Context, context),
                            (KubeScope::All, tr("(todos)").to_string()),
                        ]
                        .into_iter()
                        .chain(kube.namespaces.iter().map(|name| {
                            let label = mask::names(name).into_owned();
                            (KubeScope::Namespace(name.clone()), label)
                        }));
                        for (scope, label) in options {
                            if ui.selectable_label(kube.scope == scope, label).clicked() {
                                *chosen = Some(Chosen::Scope(scope));
                            }
                        }
                    });
                if let Some(error) = &kube.namespaces_error {
                    ui.weak("⚠").on_hover_text(trf!(
                        "No se pudieron listar los espacios de nombres: {error}",
                        error = mask::foreign(error)
                    ));
                }
            });
            if let Some(error) = &kube.error {
                ui.colored_label(ui.visuals().error_fg_color, mask::foreign(error));
                return;
            }
            if kube.pods.is_empty() {
                ui.weak(tr("No hay pods."));
                return;
            }
            if kube.truncated {
                ui.colored_label(
                    warn_color(),
                    trf!("Se enseñan los {n} primeros.", n = kube.pods.len()),
                );
            }
            let pods: Vec<&Pod> = kube
                .pods
                .iter()
                .filter(|pod| pod_matches(pod, filter))
                .collect();
            if pods.is_empty() {
                ui.weak(tr("Ninguno coincide con el filtro."));
                return;
            }
            let all = kube.scope == KubeScope::All;
            egui::Grid::new("containers_pods")
                .striped(true)
                .spacing([12.0, 4.0])
                .show(ui, |ui| {
                    // («Pod» se dice igual en los dos idiomas.)
                    let mut headers = vec!["Pod"];
                    if all {
                        headers.push(mark!("Espacio de nombres"));
                    }
                    headers.extend([
                        mark!("Estado"),
                        mark!("Listos"),
                        mark!("Reinicios"),
                        mark!("Antigüedad"),
                        "",
                    ]);
                    for header in headers {
                        ui.strong(tr(header));
                    }
                    ui.end_row();
                    for pod in pods {
                        pod_rows(ui, kube, pod, all, now, chosen);
                    }
                });
        });
}

fn pod_rows(
    ui: &mut egui::Ui,
    kube: &KubeList,
    pod: &Pod,
    all: bool,
    now: i64,
    chosen: &mut Option<Chosen>,
) {
    let healthy = matches!(pod.status.as_str(), "Running" | "Completed" | "Succeeded");
    let color = if pod.status == "Running" && pod.ready == pod.containers.len() {
        ok_color()
    } else if healthy {
        ui.visuals().weak_text_color()
    } else {
        warn_color()
    };
    // Con un solo contenedor, sus botones van en la fila del pod.
    let single = pod.containers.len() == 1;
    let buttons =
        |ui: &mut egui::Ui, container: &containers::PodContainer, chosen: &mut Option<Chosen>| {
            let valid = pod.valid && container.valid;
            // El título de la pestaña: el pod, y el contenedor si tiene varios.
            let label = if single {
                pod.name.clone()
            } else {
                format!("{}/{}", pod.name, container.name)
            };
            open_buttons(
                ui,
                valid
                    .then(|| {
                        containers::kube_shell_argv(
                            &kube.program,
                            &pod.namespace,
                            &pod.name,
                            &container.name,
                        )
                    })
                    .flatten(),
                valid
                    .then(|| {
                        containers::kube_logs_argv(
                            &kube.program,
                            &pod.namespace,
                            &pod.name,
                            &container.name,
                        )
                    })
                    .flatten(),
                container.running,
                &label,
                chosen,
            );
        };
    cell(ui, &pod.name, 56, true);
    if all {
        ui.label(mask::names(&pod.namespace));
    }
    ui.colored_label(color, &pod.status);
    ui.label(format!("{}/{}", pod.ready, pod.containers.len()));
    ui.label(pod.restarts.to_string());
    ui.label(
        pod.created
            .map(|created| containers::age(created, now))
            .unwrap_or_default(),
    );
    ui.horizontal(|ui| match pod.containers.first() {
        Some(container) if single => buttons(ui, container, chosen),
        _ => {}
    });
    ui.end_row();
    if single {
        return;
    }
    for container in &pod.containers {
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            ui.label(mask::names(&container.name));
        });
        if all {
            ui.label("");
        }
        let color = if container.running {
            ok_color()
        } else {
            warn_color()
        };
        ui.colored_label(color, &container.state);
        ui.label(if container.ready { "✔" } else { "—" });
        ui.label(container.restarts.to_string());
        ui.label("");
        ui.horizontal(|ui| buttons(ui, container, chosen));
        ui.end_row();
    }
}

impl App {
    /// Abre los contenedores de un equipo del árbol (con una conexión
    /// propia).
    pub(super) fn open_containers(&mut self, id: Uuid) {
        if let Some(session) = self.tree.resolved_session(id) {
            self.open_containers_window(Some(session), None);
        }
    }

    /// Abre los contenedores de este equipo.
    pub(super) fn open_local_containers(&mut self) {
        self.open_containers_window(None, None);
    }

    /// Se puede abrir la ventana para la pestaña activa: es un terminal SSH
    /// o local.
    pub(super) fn active_tab_has_containers(&self) -> bool {
        match self.tabs.get(self.active) {
            Some(tab) => {
                matches!(tab.kind, TabKind::Terminal(_))
                    && tab.session.as_ref().is_none_or(|s| s.protocol.is_ssh())
            }
            None => false,
        }
    }

    /// Abre los contenedores del equipo del terminal activo, sobre su misma
    /// conexión si está conectado.
    pub(super) fn open_containers_for_active_tab(&mut self) {
        if !self.active_tab_has_containers() {
            self.notify(tr("Abre un terminal SSH o local"), true);
            return;
        }
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let handle = match &tab.kind {
            TabKind::Terminal(term) => term.ssh.clone(),
            _ => None,
        };
        let session = tab.session.clone();
        self.open_containers_window(session, handle);
    }

    fn open_containers_window(&mut self, session: Option<Session>, handle: Option<SshHandle>) {
        let key = session.as_ref().map(|s| s.id);
        // Ya hay una para ese equipo: se trae delante y se actualiza.
        if let Some(window) = self
            .containers
            .windows
            .iter_mut()
            .find(|w| w.session.as_ref().map(|s| s.id) == key)
        {
            if window.handle.is_none() {
                window.handle = handle;
            }
            window.raise = true;
            if !window.loading {
                window.refresh_now();
            }
            return;
        }
        let source = match &session {
            None => Source::Local,
            Some(session) => match self.endpoint_for(session) {
                Ok(endpoint) => Source::Remote {
                    shared: handle.clone(),
                    endpoint: Box::new(endpoint),
                },
                Err(e) => return self.notify(e, true),
            },
        };
        let explorer = Explorer::start(self.rt.handle(), source, self.asker());
        self.containers.next_window += 1;
        let serial = self.containers.next_window;
        self.containers
            .windows
            .push(ContainersWindow::new(serial, session, handle, explorer));
    }

    /// Las ventanas de contenedores: las pinta, atiende lo que piden y
    /// olvida las pestañas que ya se cerraron.
    pub(super) fn containers_ui(&mut self, ctx: &egui::Context) {
        let mut windows = std::mem::take(&mut self.containers.windows);
        let mut secrets = vec![];
        let mut opens = vec![];
        let mut links = vec![];
        for window in &mut windows {
            secrets.append(&mut window.poll());
            for request in window.show(ctx) {
                match request {
                    Request::Open { argv, title, logs } => opens.push((
                        ShellSpec {
                            host: window.session.clone(),
                            argv,
                            sudo: window.query.sudo,
                            title,
                            logs,
                        },
                        window.handle.clone(),
                    )),
                    Request::Link(url) => {
                        links.push((window.session.clone(), window.handle.clone(), url));
                    }
                    Request::SaveSudo(on) => {
                        if let Some(session) = &mut window.session {
                            session.containers_sudo = on;
                            self.save_containers_sudo(session.id, on);
                        }
                    }
                }
            }
        }
        windows.retain(|w| w.open);
        // (Mientras se pintaban no se ha podido abrir ninguna otra.)
        windows.append(&mut self.containers.windows);
        self.containers.windows = windows;
        secrets.retain(|(key, _)| {
            key.split('/')
                .next()
                .and_then(|id| Uuid::parse_str(id).ok())
                .is_some_and(|id| self.tree.find(id).is_some())
        });
        self.store_secrets(secrets);
        for (spec, handle) in opens {
            self.open_container_tab(spec, handle);
        }
        for (session, handle, url) in links {
            self.open_host_port(session, handle, url);
        }
        let open: HashSet<u64> = self.tabs.iter().map(|t| t.id).collect();
        self.containers.shells.retain(|id, _| open.contains(id));
    }

    /// Guarda en la ficha del equipo si se usa sudo (no en los de una
    /// carpeta compartida, que son de solo lectura: ahí vale para la
    /// ventana).
    fn save_containers_sudo(&mut self, id: Uuid, on: bool) {
        if crate::share::is_shared(id) {
            return;
        }
        let changed = match self.tree.find_mut(id) {
            Some(Node::Session(session)) if session.containers_sudo != on => {
                session.containers_sudo = on;
                true
            }
            _ => false,
        };
        if changed {
            self.save_tree();
        }
    }

    /// La conexión viva de una ventana de ese equipo, si la hay.
    fn live_container_handle(&self, host: Option<&Session>) -> Option<SshHandle> {
        let key = host?.id;
        self.containers
            .windows
            .iter()
            .filter(|w| w.session.as_ref().map(|s| s.id) == Some(key))
            .find_map(|w| w.handle.clone())
            .filter(|handle| !handle.is_closed())
    }

    /// La conexión del terminal de un contenedor y dónde cuenta sus
    /// algoritmos SSH.
    fn container_backend(
        &self,
        spec: &ShellSpec,
        shared: Option<SshHandle>,
    ) -> Result<(TermBackend, Notes), String> {
        let not_allowed = || tr("La orden lleva caracteres no admitidos").to_string();
        match &spec.host {
            None => {
                let line = containers::local_line(&spec.argv).ok_or_else(not_allowed)?;
                crate::terminal::spawn_local_command(
                    &line,
                    self.waker.clone(),
                    INITIAL_COLS,
                    INITIAL_ROWS,
                )
                .map(|backend| (backend, Notes::default()))
                .map_err(|e| format!("{e:#}"))
            }
            Some(session) => {
                let line =
                    containers::remote_line(&spec.argv, spec.sudo).ok_or_else(not_allowed)?;
                let algorithms = shared
                    .as_ref()
                    .map(|connection| connection.algorithms.clone())
                    .unwrap_or_default();
                let backend = containers::spawn_remote_terminal(
                    self.rt.handle(),
                    shared,
                    self.endpoint_for(session)?,
                    line,
                    self.asker().noting(&algorithms),
                    INITIAL_COLS,
                    INITIAL_ROWS,
                );
                Ok((backend, algorithms))
            }
        }
    }

    /// Abre una pestaña de terminal dentro de un contenedor: lleva el color,
    /// el fondo y las protecciones de su equipo, y es un terminal como los
    /// demás (búsqueda, registro, difusión, vista dividida).
    fn open_container_tab(&mut self, spec: ShellSpec, shared: Option<SshHandle>) {
        match self.container_backend(&spec, shared) {
            Ok((backend, algorithms)) => {
                let mut view = TerminalView::new(backend);
                view.algorithms = algorithms;
                if let Some(host) = &spec.host {
                    view.set_backdrop(host.backdrop.as_ref());
                }
                view.set_container(!spec.logs);
                let target = spec.host.as_ref().map(Session::target).unwrap_or_default();
                view.log = self.automatic_log(&spec.title, &target);
                self.push_tab(
                    spec.title.clone(),
                    spec.host.clone(),
                    TabKind::Terminal(Box::new(view)),
                );
                if let Some(tab) = self.tabs.last() {
                    self.containers.shells.insert(tab.id, spec);
                }
            }
            Err(e) => self.notify(e, true),
        }
    }

    /// Vuelve a abrir la orden de una pestaña de contenedor, conservando su
    /// historial. `None` si la pestaña no es de un contenedor.
    pub(super) fn restart_container_tab(
        &mut self,
        index: usize,
        message: &str,
    ) -> Option<Result<(), String>> {
        let id = self.tabs.get(index)?.id;
        let spec = self.containers.shells.get(&id)?.clone();
        let shared = self.live_container_handle(spec.host.as_ref());
        let started = self.container_backend(&spec, shared);
        Some(started.map(|(backend, algorithms)| {
            if let Some(TabKind::Terminal(term)) = self.tabs.get_mut(index).map(|t| &mut t.kind) {
                term.restart(backend, message);
                term.algorithms = algorithms;
            }
        }))
    }

    /// Duplica una pestaña de contenedor (otra shell en el mismo). `false`
    /// si la pestaña no es de un contenedor.
    pub(super) fn duplicate_container_tab(&mut self, index: usize) -> bool {
        let Some(spec) = self
            .tabs
            .get(index)
            .and_then(|tab| self.containers.shells.get(&tab.id))
            .cloned()
        else {
            return false;
        };
        let shared = self.live_container_handle(spec.host.as_ref());
        self.open_container_tab(spec, shared);
        true
    }

    /// «Otra consola aquí» en la shell de un contenedor: otra en el mismo,
    /// por la conexión de esa pestaña aunque su ventana ya no esté.
    pub(super) fn open_container_console(&mut self, tab: u64, handle: SshHandle) {
        if let Some(spec) = self.containers.shells.get(&tab).cloned() {
            self.open_container_tab(spec, Some(handle));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pinta la celda de los puertos y pulsa en `text`, si está. Devuelve la
    /// dirección que se ha pedido abrir.
    fn press(ports: &str, state: RunState, text: &str) -> Option<String> {
        let container = Container {
            engine: containers::Engine::Docker,
            id: None,
            name: "web".into(),
            image: "nginx".into(),
            state,
            status: String::new(),
            ports: ports.into(),
            created: None,
            running_for: String::new(),
        };
        let ctx = egui::Context::default();
        let mut chosen = None;
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| ports_cell(ui, &container, &mut chosen));
            output.textures_delta.clear();
            output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(shape) if shape.galley.text() == text => {
                        Some(shape.galley.rect.translate(shape.pos.to_vec2()).center())
                    }
                    _ => None,
                })
        };
        let pos = frame(vec![]).unwrap_or_else(|| panic!("no se ve {text:?}"));
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos)]);
        frame(vec![button(true)]);
        frame(vec![button(false)]);
        match chosen {
            Some(Chosen::Link(url)) => Some(url),
            _ => None,
        }
    }

    #[test]
    fn a_published_port_opens_in_the_browser() {
        const PORTS: &str = "0.0.0.0:8080->80/tcp, [::]:8443->443/tcp, 9000/tcp";
        let click = |text| press(PORTS, RunState::Running, text);
        assert_eq!(
            click("0.0.0.0:8080->80/tcp").as_deref(),
            Some("http://localhost:8080")
        );
        assert_eq!(
            click("[::]:8443->443/tcp").as_deref(),
            Some("https://localhost:8443")
        );
        // Lo que no se publica en el equipo no lleva a ningún sitio; y con
        // el contenedor parado, nada.
        assert_eq!(click("9000/tcp"), None);
        assert_eq!(press(PORTS, RunState::Exited, "0.0.0.0:8080->80/tcp"), None);
        // Una lista larga se corta.
        let many = ["0.0.0.0:8080->80/tcp"; 5].join(", ");
        assert_eq!(press(&many, RunState::Running, "…"), None);
    }
}
