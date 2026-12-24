//! Copias programadas de carpetas: su ventana y quien las ejecuta cuando
//! les toca (véase [`crate::sftp::schedule`]).
//!
//! Cada pasada abre su propia conexión y usa el plan de sincronización de
//! siempre ([`crate::sftp::plan_sync`]): primero recorre las dos carpetas y
//! luego copia lo que haga falta. Las preguntas de la conexión (una
//! contraseña que no está en el baúl, la clave de un servidor desconocido)
//! se contestan que no y se cuentan en el resultado: una copia que se
//! ejecuta sola nunca se queda esperando a nadie. Y una contraseña guardada
//! que el servidor rechaza no se vuelve a enviar sola (véase `refused`).

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::Local;
use egui::RichText;
use uuid::Uuid;

use super::host_combo::{self, HostCombo};
use super::refused::{Mark, REFUSED};
use super::sftp_link::pane_protocol;
use super::{App, util};
use crate::i18n::tr;
use crate::mask;
use crate::model::{Session, Tree};
use crate::sftp::schedule::{self, CopyTask, Direction, Outcome};
use crate::sftp::{SftpClient, SftpCmd, SftpEvent, SftpSource, SyncItem, SyncSummary, plan_sync};
use crate::ssh::{PromptRequest, Prompter};
use crate::trf;
use crate::ui::util::masked_field;

/// Fallos de ficheros sueltos que se guardan de una pasada.
const MAX_FAILURES: usize = 20;

/// En qué va una pasada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Connecting,
    Scanning,
    Copying,
}

/// Preguntas de la conexión que se han contestado que no.
#[derive(Default)]
struct Declined {
    secret: AtomicBool,
    host_key: AtomicBool,
}

/// Una pasada en marcha.
pub(super) struct CopyRun {
    task: Uuid,
    client: SftpClient,
    scan_id: u64,
    sync_id: Option<u64>,
    stage: Stage,
    status: String,
    done: u64,
    total: u64,
    current: String,
    local: PathBuf,
    remote: String,
    task_copy: CopyTask,
    failures: Vec<(String, String)>,
    declined: Arc<Declined>,
    /// Lo guardado con lo que se conecta.
    sent: Option<Mark>,
    cancelled: bool,
    /// Lo que se vio que había que copiar.
    planned: SyncSummary,
}

impl CopyRun {
    /// La tarea de la que es esta pasada.
    pub(super) fn task(&self) -> Uuid {
        self.task
    }

    /// Lo que lleva hecho esta pasada y en qué va, para el panel de
    /// actividad (véase [`crate::activity`]).
    pub(super) fn activity(&self) -> (u64, u64, String) {
        let what = if self.cancelled {
            tr("Cancelando…").to_string()
        } else {
            self.what()
        };
        (self.done, self.total, what)
    }

    /// Lo que se está haciendo, para enseñarlo.
    fn what(&self) -> String {
        match self.stage {
            Stage::Connecting => {
                if self.status.is_empty() {
                    tr("Conectando…").to_string()
                } else {
                    self.status.clone()
                }
            }
            Stage::Scanning => tr("Comparando las dos carpetas…").to_string(),
            Stage::Copying => tr("Copiando…").to_string(),
        }
    }
}

/// Lo que la ventana le pide a la aplicación.
enum Action {
    Save(Box<CopyTask>),
    Delete(Uuid),
    Toggle(Uuid, bool),
    RunNow(Uuid),
    Cancel(Uuid),
}

#[derive(Default)]
pub struct CopyTasksWindow {
    /// Tarea que se está escribiendo (una copia: se guarda al aceptar).
    editing: Option<Box<CopyTask>>,
    /// Es nueva (no estaba en la lista).
    fresh: bool,
}

/// Los equipos entre los que se puede copiar: los que se abren en el
/// explorador de ficheros.
fn has_files(session: &Session) -> bool {
    pane_protocol(session).is_some()
}

impl CopyTasksWindow {
    fn show(
        &mut self,
        ctx: &egui::Context,
        tasks: &[CopyTask],
        runs: &HashMap<Uuid, CopyRun>,
        tree: &Tree,
    ) -> (bool, Option<Action>) {
        let mut open = true;
        let mut action = None;
        egui::Window::new(tr("🕘 Copias programadas"))
            .id(egui::Id::unique("copy_tasks_window"))
            .open(&mut open)
            .default_size([620.0, 460.0])
            .show(ctx, |ui| {
                action = self.ui(ui, tasks, runs, tree);
            });
        (open, action)
    }

    fn ui(
        &mut self,
        ui: &mut egui::Ui,
        tasks: &[CopyTask],
        runs: &HashMap<Uuid, CopyRun>,
        tree: &Tree,
    ) -> Option<Action> {
        let mut action = None;
        ui.label(tr(
            "Copian una carpeta de un servidor a este equipo (o al revés) cada cierto tiempo, \
             solas, con GodRemote abierto.",
        ));
        ui.separator();
        if let Some(task) = self.editing.clone() {
            let (close, saved) = self.editor_ui(ui, *task, tree);
            if let Some(task) = saved {
                action = Some(Action::Save(Box::new(task)));
            }
            if close {
                self.editing = None;
            }
            return action;
        }
        if ui.button(tr("➕ Nueva copia programada…")).clicked() {
            self.editing = Some(Box::new(CopyTask::new()));
            self.fresh = true;
        }
        ui.add_space(4.0);
        if tasks.is_empty() {
            ui.weak(tr("Todavía no hay ninguna."));
            return action;
        }
        egui::ScrollArea::vertical()
            .id_salt("copy_tasks_list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for task in tasks {
                    let running = runs.values().find(|run| run.task == task.id);
                    if let Some(next) = self.task_ui(ui, task, running, tree) {
                        action = Some(next);
                    }
                    ui.separator();
                }
            });
        action
    }

    /// Una tarea de la lista.
    fn task_ui(
        &mut self,
        ui: &mut egui::Ui,
        task: &CopyTask,
        running: Option<&CopyRun>,
        tree: &Tree,
    ) -> Option<Action> {
        let mut action = None;
        ui.horizontal(|ui| {
            let mut enabled = task.enabled;
            if ui
                .checkbox(&mut enabled, "")
                .on_hover_text(tr("Ejecutarla cuando le toque"))
                .changed()
            {
                action = Some(Action::Toggle(task.id, enabled));
            }
            ui.strong(mask::names(&task.name));
            ui.weak(task.every_label());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("🗑").on_hover_text(tr("Eliminar")).clicked() {
                    action = Some(Action::Delete(task.id));
                }
                if ui.small_button("✏").on_hover_text(tr("Editar")).clicked() {
                    self.editing = Some(Box::new(task.clone()));
                    self.fresh = false;
                }
                if running.is_some() {
                    if ui.small_button(tr("⏹ Cancelar")).clicked() {
                        action = Some(Action::Cancel(task.id));
                    }
                } else if ui.small_button(tr("▶ Ejecutar ahora")).clicked() {
                    action = Some(Action::RunNow(task.id));
                }
            });
        });
        let host = host_combo::name(tree, task.host, has_files)
            .unwrap_or_else(|| tr("equipo que ya no está en el árbol").to_string());
        ui.weak(trf!(
            "{host}:{remote} · {local} · {sentido}",
            host,
            remote = mask::names(&task.remote),
            local = mask::names(&task.local),
            sentido = tr(task.direction.label())
        ));
        if task.delete {
            ui.weak(tr("Borra en el destino lo que ya no está en el origen."));
        }
        match running {
            Some(run) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(mask::foreign(&run.what()));
                    if run.total > 0 {
                        let frac = run.done as f32 / run.total as f32;
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .desired_width(160.0)
                                .text(format!(
                                    "{} / {}",
                                    util::format_size(run.done),
                                    util::format_size(run.total)
                                )),
                        );
                    }
                });
                let current = RichText::new(mask::names(&run.current)).weak();
                ui.add(egui::Label::new(current).truncate());
            }
            None => match (&task.last, &task.last_result) {
                (Some(when), Some(result)) => {
                    let color = if result.ok {
                        crate::theme::ok_color()
                    } else {
                        ui.visuals().error_fg_color
                    };
                    ui.colored_label(
                        color,
                        trf!(
                            "Última: {cuando} · {detalle}",
                            cuando = util::format_time(*when),
                            detalle = mask::foreign(&result.detail)
                        ),
                    );
                }
                _ => {
                    ui.weak(tr("Todavía no se ha ejecutado."));
                }
            },
        }
        action
    }

    /// El formulario de una tarea. Devuelve si se cierra y, si se guarda,
    /// la tarea.
    fn editor_ui(
        &mut self,
        ui: &mut egui::Ui,
        mut task: CopyTask,
        tree: &Tree,
    ) -> (bool, Option<CopyTask>) {
        let mut close = false;
        let mut saved = None;
        ui.heading(if self.fresh {
            tr("Nueva copia programada")
        } else {
            tr("Copia programada")
        });
        egui::Grid::new("copy_task_editor")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label(tr("Nombre"));
                masked_field(ui, &mut task.name, mask::names, |field| {
                    field
                        .desired_width(280.0)
                        .hint_text(tr("el de la carpeta del servidor"))
                });
                ui.end_row();

                ui.label(tr("Equipo"));
                let text = host_combo::name(tree, task.host, has_files)
                    .unwrap_or_else(|| tr("Elige un equipo…").to_string());
                let picked = HostCombo::new("copy_task_host", 280.0, text)
                    .current(task.host.as_ref())
                    .show(ui, || host_combo::hosts(tree, has_files));
                task.host = picked.or(task.host);
                ui.end_row();

                ui.label(tr("Carpeta del servidor"));
                masked_field(ui, &mut task.remote, mask::names, |field| {
                    field.desired_width(280.0).hint_text("/var/datos")
                });
                ui.end_row();

                ui.label(tr("Carpeta de este equipo"));
                ui.horizontal(|ui| {
                    masked_field(ui, &mut task.local, mask::names, |field| {
                        field.desired_width(240.0).hint_text("~/copias")
                    });
                    if ui.button("📂").on_hover_text(tr("Elegir…")).clicked()
                        && let Some(folder) = rfd::FileDialog::new().pick_folder()
                    {
                        task.local = folder.display().to_string();
                    }
                });
                ui.end_row();

                ui.label(tr("Sentido"));
                egui::ComboBox::from_id_salt("copy_task_direction")
                    .width(280.0)
                    .selected_text(tr(task.direction.label()))
                    .show_ui(ui, |ui| {
                        for direction in Direction::ALL {
                            ui.selectable_value(
                                &mut task.direction,
                                direction,
                                tr(direction.label()),
                            );
                        }
                    });
                ui.end_row();

                ui.label(tr("Cada"));
                ui.horizontal(|ui| {
                    ui.add(
                        super::number::Number::new(&mut task.every)
                            .range(schedule::MIN_EVERY..=schedule::MAX_EVERY)
                            .step(30.0)
                            .suffix(tr(" min")),
                    );
                    ui.weak(schedule::every_label(task.every));
                });
                ui.end_row();

                ui.label(tr("Lo que sobra"));
                ui.add_enabled(
                    task.direction.can_delete(),
                    egui::Checkbox::new(
                        &mut task.delete,
                        tr("Borrar en el destino lo que ya no está en el origen"),
                    ),
                )
                .on_disabled_hover_text(tr(
                    "En los dos sentidos no sobra nada: lo que falta en un lado se copia al otro",
                ));
                ui.end_row();
            });
        if !task.direction.can_delete() {
            task.delete = false;
        }
        let problem = task.problem();
        if let Some(problem) = problem {
            ui.colored_label(crate::theme::warn_color(), tr(problem));
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(problem.is_none(), egui::Button::new(tr("Guardar")))
                .clicked()
            {
                let mut clean = task.clone();
                clean.sanitize();
                saved = Some(clean);
                close = true;
            }
            if ui.button(tr("Cancelar")).clicked() {
                close = true;
            }
        });
        self.editing = Some(Box::new(task));
        (close, saved)
    }
}

/// Un `Prompter` que contesta que no a todo y lo anota: una copia que se
/// ejecuta sola no puede quedarse esperando a que alguien conteste.
fn quiet_prompter(declined: Arc<Declined>, waker: crate::ssh::Waker) -> Prompter {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(request) = rx.recv() {
            match request {
                PromptRequest::HostKey { reply, .. } => {
                    declined.host_key.store(true, Ordering::Relaxed);
                    let _ = reply.send(false);
                }
                PromptRequest::Secret { reply, .. } => {
                    declined.secret.store(true, Ordering::Relaxed);
                    let _ = reply.send(None);
                }
                // (No llega: véase `Prompter::attended`.)
                PromptRequest::ChangedKey { reply, .. } => {
                    let _ = reply.send(false);
                }
            }
        }
    });
    Prompter::new(tx, waker)
}

impl App {
    /// La ventana de las copias programadas, en cada fotograma.
    pub(super) fn copy_tasks_ui(&mut self, ctx: &egui::Context) {
        self.poll_copy_runs();
        self.start_due_copies(ctx);
        let Some(mut window) = self.copy_tasks_window.take() else {
            return;
        };
        let tasks = self.settings.copy_tasks.clone();
        let (open, action) = window.show(ctx, &tasks, &self.copy_runs, &self.tree);
        if open {
            self.copy_tasks_window = Some(window);
        } else {
            self.focus_active_terminal();
        }
        let Some(action) = action else {
            return;
        };
        match action {
            Action::Save(task) => {
                let tasks = &mut self.settings.copy_tasks;
                let room = tasks.len() < schedule::MAX_TASKS;
                match tasks.iter_mut().find(|other| other.id == task.id) {
                    Some(existing) => {
                        // Lo que se sabe de la última pasada no se pierde.
                        let (last, result) = (existing.last, existing.last_result.clone());
                        *existing = *task;
                        existing.last = last;
                        existing.last_result = result;
                    }
                    None if room => tasks.push(*task),
                    None => self.notify(
                        trf!(
                            "No caben más de {max} copias programadas",
                            max = schedule::MAX_TASKS
                        ),
                        true,
                    ),
                }
                self.save_copy_tasks();
            }
            Action::Delete(id) => {
                self.cancel_copy(id);
                self.settings.copy_tasks.retain(|task| task.id != id);
                self.save_copy_tasks();
            }
            Action::Toggle(id, enabled) => {
                if let Some(task) = self.settings.copy_tasks.iter_mut().find(|t| t.id == id) {
                    task.enabled = enabled;
                }
                self.save_copy_tasks();
            }
            Action::RunNow(id) => self.start_copy(id, true),
            Action::Cancel(id) => self.cancel_copy(id),
        }
    }

    fn save_copy_tasks(&mut self) {
        schedule::sanitize(&mut self.settings.copy_tasks);
        if let Err(e) = self.settings.save(&crate::paths::settings_file()) {
            self.notify(
                trf!(
                    "No se pudieron guardar las preferencias: {error}",
                    error = format!("{e:#}")
                ),
                true,
            );
        }
    }

    /// Lanza las copias a las que les toca. Nunca dos de la misma a la vez,
    /// ni al arrancar antes de que se conteste al baúl: las que usan una
    /// contraseña guardada fallarían, y ese fallo contaría como su pasada.
    fn start_due_copies(&mut self, ctx: &egui::Context) {
        if self.settings.copy_tasks.iter().all(|task| !task.enabled) {
            return;
        }
        // Sin actividad no habría otro fotograma en el que mirarlo.
        ctx.request_repaint_after(Duration::from_secs(30));
        if !self.startup_opened() {
            return;
        }
        let running: BTreeSet<Uuid> = self.copy_runs.values().map(|run| run.task).collect();
        let now = Local::now().timestamp();
        for id in schedule::due_now(&self.settings.copy_tasks, &running, now) {
            self.start_copy(id, false);
        }
    }

    /// Empieza una pasada de la tarea. `asked`: la ha pedido el usuario.
    fn start_copy(&mut self, id: Uuid, asked: bool) {
        if self.copy_runs.values().any(|run| run.task == id) {
            return;
        }
        let Some(task) = self
            .settings
            .copy_tasks
            .iter()
            .find(|task| task.id == id)
            .cloned()
        else {
            return;
        };
        let session = task.host.and_then(|host| self.tree.resolved_session(host));
        let Some(session) = session else {
            return self.finish_copy_now(
                &task,
                false,
                tr("el equipo ya no está en el árbol").to_string(),
            );
        };
        if !session.protocol.is_ssh() {
            return self.finish_copy_now(
                &task,
                false,
                tr("una copia programada necesita SFTP").to_string(),
            );
        }
        let endpoint = match self.endpoint_for(&session) {
            Ok(endpoint) => endpoint,
            Err(e) => return self.finish_copy_now(&task, false, e),
        };
        let sent = self.refused.mark(&endpoint);
        if !asked && self.refused.holds(sent) {
            return self.finish_copy_now(&task, false, tr(REFUSED).to_string());
        }
        let declined: Arc<Declined> = Arc::default();
        let prompter = quiet_prompter(declined.clone(), self.prompter.waker());
        let client = crate::sftp::spawn(
            self.rt.handle(),
            SftpSource::Connect(Box::new(endpoint)),
            prompter,
        );
        let local = crate::paths::expand_tilde(&task.local);
        let run = CopyRun {
            task: task.id,
            client,
            scan_id: 1,
            sync_id: None,
            stage: Stage::Connecting,
            status: String::new(),
            done: 0,
            total: 0,
            current: String::new(),
            local,
            remote: task.remote.clone(),
            task_copy: task,
            failures: vec![],
            declined,
            sent,
            cancelled: false,
            planned: SyncSummary::default(),
        };
        self.copy_runs.insert(Uuid::new_v4(), run);
    }

    /// Cancela la pasada de una tarea, si la hay.
    pub(super) fn cancel_copy(&mut self, task: Uuid) {
        for run in self.copy_runs.values_mut().filter(|run| run.task == task) {
            run.cancelled = true;
            let id = run.sync_id.unwrap_or(run.scan_id);
            let _ = run.client.cmd.send(SftpCmd::Cancel(id));
        }
    }

    /// Recoge lo que mandan las pasadas en marcha.
    fn poll_copy_runs(&mut self) {
        let keys: Vec<Uuid> = self.copy_runs.keys().copied().collect();
        // Lo que se va a copiar se cuenta en la barra de estado: una copia
        // grande nunca empieza sin que se vea, aunque su ventana esté
        // cerrada.
        let mut starting: Vec<String> = vec![];
        for key in keys {
            let mut finished: Option<(bool, String)> = None;
            let Some(run) = self.copy_runs.get_mut(&key) else {
                continue;
            };
            let mut events = vec![];
            while let Ok(event) = run.client.events.try_recv() {
                events.push(event);
            }
            for event in events {
                match event {
                    SftpEvent::Status(text) => run.status = text,
                    SftpEvent::Ready { .. } => {
                        run.stage = Stage::Scanning;
                        let _ = run.client.cmd.send(SftpCmd::SyncScan {
                            id: run.scan_id,
                            local: run.local.clone(),
                            remote: run.remote.clone(),
                        });
                    }
                    SftpEvent::SyncScanned { result, .. } => match result {
                        Ok(scan) => {
                            let task = &run.task_copy;
                            let items: Vec<SyncItem> =
                                plan_sync(&scan, task.direction.mode(), task.delete);
                            let summary = SyncSummary::of(&items);
                            if summary.nothing_to_do() {
                                finished = Some((true, tr("no había nada que copiar").to_string()));
                            } else {
                                run.planned = summary;
                                run.stage = Stage::Copying;
                                starting.push(trf!(
                                    "Copia programada «{nombre}»: copiando {n} ficheros ({tamano})…",
                                    nombre = run.task_copy.name.clone(),
                                    n = summary.upload + summary.download,
                                    tamano = util::format_size(
                                        summary.upload_bytes + summary.download_bytes
                                    )
                                ));
                                let id = run.scan_id + 1;
                                run.sync_id = Some(id);
                                let _ = run.client.cmd.send(SftpCmd::Sync {
                                    id,
                                    local: run.local.clone(),
                                    remote: run.remote.clone(),
                                    items,
                                });
                            }
                        }
                        Err(e) => finished = Some((false, e)),
                    },
                    SftpEvent::Progress {
                        done,
                        total,
                        current,
                        ..
                    } => {
                        run.done = done;
                        run.total = total;
                        run.current = current;
                    }
                    SftpEvent::FileFailed { path, error, .. } => {
                        if run.failures.len() < MAX_FAILURES {
                            run.failures.push((path, error));
                        }
                    }
                    SftpEvent::TransferFinished { error, stats, .. } => {
                        finished = Some(match error {
                            Some(error) => (false, error),
                            None => (
                                stats.failed == 0,
                                trf!(
                                    "{copiados} ficheros ({tamano}), {borrados} borrados, \
                                     {fallidos} con error",
                                    copiados = stats.copied + stats.resumed,
                                    tamano = util::format_size(stats.bytes),
                                    borrados = stats.deleted,
                                    fallidos = stats.failed
                                ),
                            ),
                        });
                    }
                    SftpEvent::Error(text) => run.status = text,
                    SftpEvent::Closed(error) if finished.is_none() => {
                        finished = Some((
                            false,
                            error.unwrap_or_else(|| tr("se cortó la conexión").to_string()),
                        ));
                    }
                    _ => {}
                }
            }
            let Some((ok, detail)) = finished else {
                continue;
            };
            let Some(run) = self.copy_runs.remove(&key) else {
                continue;
            };
            // Una pregunta sin contestar explica mejor el fallo que lo que
            // diga la conexión.
            let asked = run.declined.secret.load(Ordering::Relaxed);
            let entered = run.stage != Stage::Connecting;
            let detail = if self.refused.note(run.sent, asked, entered) {
                tr(REFUSED).to_string()
            } else if asked {
                tr("falta una contraseña (¿está bloqueado el baúl?): no se ha copiado nada")
                    .to_string()
            } else if run.declined.host_key.load(Ordering::Relaxed) {
                tr("hay que confirmar la clave del servidor: conéctate una vez a mano").to_string()
            } else if run.cancelled {
                tr("cancelada").to_string()
            } else {
                detail
            };
            let ok = ok && !run.cancelled;
            let task = run.task_copy.clone();
            self.finish_copy_now(&task, ok, detail);
        }
        for text in starting {
            self.notify(text, false);
        }
    }

    /// Anota cómo acabó una pasada, lo guarda y avisa si salió mal.
    fn finish_copy_now(&mut self, task: &CopyTask, ok: bool, detail: String) {
        let detail = crate::sftp::shown_text(&detail);
        if let Some(saved) = self
            .settings
            .copy_tasks
            .iter_mut()
            .find(|other| other.id == task.id)
        {
            saved.last = Some(Local::now().timestamp());
            saved.last_result = Some(Outcome {
                ok,
                detail: detail.clone(),
            });
        }
        self.save_copy_tasks();
        let text = trf!(
            "Copia programada «{nombre}»: {detalle}",
            nombre = task.name.clone(),
            detalle = detail
        );
        if !ok {
            // Por el mismo sitio que las comprobaciones programadas.
            crate::system_notice::post(
                crate::system_notice::Event::CheckFailed,
                tr("Copia programada"),
                &text,
                None,
            );
        }
        self.notify(text, !ok);
    }

    /// Abre la ventana de las copias programadas.
    pub(super) fn open_copy_tasks(&mut self) {
        self.copy_tasks_window = Some(CopyTasksWindow::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Protocol;
    use crate::ui::host_combo::tests::{Screen, host, id_of, rows, sample};

    struct Tasks {
        window: CopyTasksWindow,
        tasks: Vec<CopyTask>,
        tree: Tree,
    }

    impl Tasks {
        fn screen(tasks: Vec<CopyTask>, tree: &Tree) -> Screen<Self> {
            let state = Self {
                window: CopyTasksWindow::default(),
                tasks,
                tree: tree.clone(),
            };
            Screen::new(state, |state, ui| {
                let (tasks, tree) = (&state.tasks, &state.tree);
                state.window.ui(ui, tasks, &HashMap::new(), tree);
            })
        }
    }

    #[test]
    fn a_copy_is_between_hosts_with_files() {
        crate::mask::plain_mode(|| {
            let mut tree = sample();
            let mut ftp = host("descargas", "ana", "ftp.example.org", &["producción"]);
            ftp.protocol = Protocol::Ftp;
            ftp.port = 21;
            tree.upsert_session(None, ftp);
            let mut screen = Tasks::screen(vec![], &tree);
            screen.click("➕ Nueva copia programada…");
            screen.click("Elige un equipo…");
            // El de escritorio remoto no, y el de FTP según la edición.
            let all = [
                "tienda",
                "mostrador",
                "correo",
                "bastión",
                "ficheros",
                "descargas",
            ];
            let ftp = usize::from(crate::HAS_FTP);
            assert_eq!(rows(&screen, &tree), all[..5 + ftp]);
            screen.write("#produccion ana");
            assert_eq!(rows(&screen, &tree)[..2], ["mostrador", "correo"]);
            // Intro elige; el formulario sigue abierto.
            screen.key(egui::Key::ArrowDown);
            screen.key(egui::Key::Enter);
            let editing = screen.state.window.editing.as_ref().expect("sigue abierto");
            assert_eq!(editing.host, Some(id_of(&tree, "correo")));
            assert!(screen.sees("correo") && !screen.sees("Elige un equipo…"));
        });
    }

    #[test]
    fn a_copy_says_which_host_it_is_of() {
        let tree = sample();
        let tasks = |host| CopyTask {
            host: Some(host),
            remote: "/srv".into(),
            ..CopyTask::new()
        };
        let tasks = vec![tasks(id_of(&tree, "tienda")), tasks(Uuid::new_v4())];
        crate::mask::plain_mode(|| {
            let screen = Tasks::screen(tasks.clone(), &tree);
            assert!(screen.sees("tienda:/srv"));
            assert!(screen.sees("equipo que ya no está en el árbol:/srv"));
        });
        crate::mask::presenting(|| {
            crate::mask::learn_tree(&tree);
            let screen = Tasks::screen(tasks.clone(), &tree);
            assert!(!screen.sees("tienda") && screen.sees("equipo-"));
        });
    }
}
