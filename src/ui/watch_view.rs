//! La ventana de «👁 Ficheros vigilados» y quien mira cada fichero cuando
//! le toca (véase [`crate::sftp::watch`]).
//!
//! Cada mirada abre su propia conexión SFTP, pide la fecha y el tamaño del
//! fichero, lo lee si no es enorme para calcular su suma y cierra la
//! conexión. Las preguntas de la conexión (una contraseña que no está en el
//! baúl, la clave de un servidor desconocido) se contestan que no y se
//! cuentan en el resultado: algo que se hace solo nunca se queda esperando a
//! nadie, lo mismo que en `copy_tasks_view`. Y una contraseña guardada que el
//! servidor rechaza no se vuelve a enviar sola (véase `refused`), ni la envían a
//! la vez todos los ficheros del mismo equipo ([`WatchRuns::trying`]).
//!
//! El reloj es el de las comprobaciones programadas: aquí solo se pregunta
//! en cada fotograma a qué fichero le toca ([`watch::due_now`]).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use chrono::Local;
use uuid::Uuid;

use super::host_combo::{self, HostCombo, has_ssh};
use super::refused::Mark;
use super::sftp_view::FileRef;
use super::{App, TabKind, util};
use crate::i18n::tr;
use crate::mask;
use crate::model::Tree;
use crate::sftp::watch::{self, Alert, Look, Watched};
use crate::ssh::{PromptRequest, Prompter, Refusal};
use crate::trf;
use crate::ui::util::masked_field;

/// Preguntas de la conexión que se han contestado que no.
#[derive(Default)]
pub(super) struct Declined {
    pub(super) secret: AtomicBool,
    pub(super) host_key: AtomicBool,
}

/// Lo que manda una mirada al terminar.
struct Done {
    look: Look,
    /// Se ha podido entrar en el servidor.
    entered: bool,
    /// La copia no se pudo guardar, con el motivo.
    copy_failed: Option<String>,
}

/// Las miradas en marcha.
#[derive(Default)]
pub(super) struct WatchRuns {
    runs: HashMap<Uuid, WatchRun>,
    /// Cuándo acabó la última de cada equipo sin que se rechazara lo guardado.
    fine: HashMap<Uuid, Instant>,
}

/// Lo que vale haber visto que a un equipo se le manda bien lo guardado: menos
/// de lo que tardan en volver a tocarles a sus ficheros.
const FINE_FOR: Duration = Duration::from_secs(20);

/// Lo que se espera a la que está probando lo guardado: una que no acaba no
/// deja sin mirar los demás ficheros del equipo.
const TRYING_FOR: Duration = Duration::from_secs(60);

impl WatchRuns {
    /// Los ficheros que se están mirando.
    pub(super) fn files(&self) -> impl Iterator<Item = Uuid> {
        self.runs.values().map(|run| run.file)
    }

    /// Se está probando lo guardado con otro fichero de ese equipo: los demás
    /// esperan a ver si vale, que todos a la vez podrían bloquear la cuenta.
    fn trying(&self, host: Uuid) -> bool {
        let fine = self
            .fine
            .get(&host)
            .is_some_and(|at| at.elapsed() < FINE_FOR);
        let trying = |run: &WatchRun| {
            run.host == host && run.sent.is_some() && run.started.elapsed() < TRYING_FOR
        };
        !fine && self.runs.values().any(trying)
    }
}

/// Una mirada en marcha.
struct WatchRun {
    file: Uuid,
    host: Uuid,
    started: Instant,
    done: std::sync::mpsc::Receiver<Done>,
    declined: Arc<Declined>,
    /// Lo guardado con lo que se conecta, y con qué se sabe si ha valido.
    sent: Option<Mark>,
    prompter: Prompter,
}

/// Un `Prompter` que contesta que no a todo y lo anota.
pub(super) fn quiet_prompter(declined: Arc<Declined>, waker: crate::ssh::Waker) -> Prompter {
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

/// Lo que la ventana le pide a la aplicación.
enum Action {
    Save(Box<Watched>),
    Delete(Uuid),
    Toggle(Uuid, bool),
    LookNow(Uuid),
    /// Enseñar las diferencias con la última copia guardada.
    SeeChange(Uuid),
}

#[derive(Default)]
pub struct WatchWindow {
    /// Fichero que se está escribiendo (una copia: se guarda al aceptar).
    editing: Option<Box<Watched>>,
    /// Es nuevo (no estaba en la lista).
    fresh: bool,
}

impl WatchWindow {
    /// Abre la ventana con un fichero ya puesto en el formulario (lo que
    /// pide «👁 Vigilar los cambios» del explorador).
    pub fn editing(file: Watched, fresh: bool) -> Self {
        Self {
            editing: Some(Box::new(file)),
            fresh,
        }
    }

    fn show(
        &mut self,
        ctx: &egui::Context,
        files: &[Watched],
        running: &BTreeSet<Uuid>,
        tree: &Tree,
    ) -> (bool, Option<Action>) {
        let mut open = true;
        let mut action = None;
        egui::Window::new(tr("👁 Ficheros vigilados"))
            .id(egui::Id::unique("watched_files_window"))
            .open(&mut open)
            .default_size([640.0, 460.0])
            .show(ctx, |ui| {
                action = self.ui(ui, files, running, tree);
            });
        (open, action)
    }

    fn ui(
        &mut self,
        ui: &mut egui::Ui,
        files: &[Watched],
        running: &BTreeSet<Uuid>,
        tree: &Tree,
    ) -> Option<Action> {
        let mut action = None;
        ui.label(tr(
            "Miran cada cierto tiempo un fichero del servidor y avisan si cambia su fecha, su \
             tamaño o su contenido, con GodRemote abierto.",
        ));
        ui.separator();
        if let Some(file) = self.editing.clone() {
            let (close, saved) = self.editor_ui(ui, *file, tree);
            if let Some(file) = saved {
                action = Some(Action::Save(Box::new(file)));
            }
            if close {
                self.editing = None;
            }
            return action;
        }
        if ui.button(tr("➕ Vigilar otro fichero…")).clicked() {
            self.editing = Some(Box::new(Watched::new(None, String::new())));
            self.fresh = true;
        }
        ui.add_space(4.0);
        if files.is_empty() {
            ui.weak(tr("Todavía no hay ninguno."));
            return action;
        }
        egui::ScrollArea::vertical()
            .id_salt("watched_files_list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for file in files {
                    if let Some(next) = self.file_ui(ui, file, running.contains(&file.id), tree) {
                        action = Some(next);
                    }
                    ui.separator();
                }
            });
        action
    }

    /// Un fichero de la lista.
    fn file_ui(
        &mut self,
        ui: &mut egui::Ui,
        file: &Watched,
        looking: bool,
        tree: &Tree,
    ) -> Option<Action> {
        let mut action = None;
        ui.horizontal(|ui| {
            let mut enabled = file.enabled;
            if ui
                .checkbox(&mut enabled, "")
                .on_hover_text(tr("Mirarlo cuando le toque"))
                .changed()
            {
                action = Some(Action::Toggle(file.id, enabled));
            }
            ui.strong(mask::names(file.name()));
            ui.weak(file.every_label());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("🗑").on_hover_text(tr("Eliminar")).clicked() {
                    action = Some(Action::Delete(file.id));
                }
                if ui.small_button("✏").on_hover_text(tr("Editar")).clicked() {
                    self.editing = Some(Box::new(file.clone()));
                    self.fresh = false;
                }
                if looking {
                    ui.spinner();
                } else if ui.small_button(tr("▶ Mirar ahora")).clicked() {
                    action = Some(Action::LookNow(file.id));
                }
                if file.changed_at.is_some()
                    && ui
                        .small_button(tr("🔍 Ver qué cambió"))
                        .on_hover_text(tr(
                            "Compara la última copia guardada con el fichero tal como está ahora",
                        ))
                        .clicked()
                {
                    action = Some(Action::SeeChange(file.id));
                }
            });
        });
        let host = host_combo::name(tree, file.host, has_ssh)
            .unwrap_or_else(|| tr("equipo que ya no está en el árbol").to_string());
        ui.weak(trf!(
            "{equipo}:{ruta} · {aviso}",
            equipo = host,
            ruta = mask::names(&file.path),
            aviso = tr(file.alert.label())
        ));
        self.state_ui(ui, file);
        action
    }

    /// La línea que dice cómo está el fichero.
    fn state_ui(&self, ui: &mut egui::Ui, file: &Watched) {
        if let Some(trouble) = &file.trouble {
            ui.colored_label(
                ui.visuals().error_fg_color,
                trf!(
                    "No se pudo mirar: {motivo}",
                    motivo = mask::foreign(trouble)
                ),
            );
            return;
        }
        if file.gone {
            ui.colored_label(
                ui.visuals().error_fg_color,
                tr("Ya no está o no se puede leer."),
            );
            return;
        }
        let Some(seen) = &file.seen else {
            ui.weak(tr("Todavía no se ha mirado."));
            return;
        };
        ui.weak(trf!(
            "Visto {cuando}: {tamano}, del {fecha}",
            cuando = file.last.map(util::format_time).unwrap_or_default(),
            tamano = util::format_size(seen.size),
            fecha = seen
                .mtime
                .map(util::format_time)
                .unwrap_or_else(|| tr("fecha desconocida").to_string())
        ));
        if let Some(changed) = file.changed_at {
            ui.colored_label(
                crate::theme::warn_color(),
                trf!(
                    "Último cambio: {cuando}",
                    cuando = util::format_time(changed)
                ),
            );
        }
        if !seen.hashed() {
            ui.weak(tr(
                "Demasiado grande para comprobar el contenido: solo se miran la fecha y el tamaño.",
            ));
        }
    }

    /// El formulario de un fichero. Devuelve si se cierra y, si se guarda,
    /// el fichero.
    fn editor_ui(
        &mut self,
        ui: &mut egui::Ui,
        mut file: Watched,
        tree: &Tree,
    ) -> (bool, Option<Watched>) {
        let mut close = false;
        let mut saved = None;
        ui.heading(if self.fresh {
            tr("Nuevo fichero vigilado")
        } else {
            tr("Fichero vigilado")
        });
        egui::Grid::new("watched_file_editor")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label(tr("Equipo"));
                let text = host_combo::name(tree, file.host, has_ssh)
                    .unwrap_or_else(|| tr("Elige un equipo…").to_string());
                // Vigilar un fichero es SFTP: en FTP no se puede.
                let picked = HostCombo::new("watched_file_host", 300.0, text)
                    .current(file.host.as_ref())
                    .show(ui, || host_combo::hosts(tree, has_ssh));
                file.host = picked.or(file.host);
                ui.end_row();

                ui.label(tr("Fichero del servidor"));
                masked_field(ui, &mut file.path, mask::names, |field| {
                    field
                        .desired_width(300.0)
                        .hint_text("/etc/nginx/nginx.conf")
                });
                ui.end_row();

                ui.label(tr("Mirarlo cada"));
                ui.horizontal(|ui| {
                    ui.add(
                        super::number::Number::new(&mut file.every)
                            .range(watch::MIN_EVERY..=watch::MAX_EVERY)
                            .step(30.0)
                            .suffix(tr(" s")),
                    );
                    ui.weak(file.every_label());
                });
                ui.end_row();

                ui.label(tr("Avisar"));
                egui::ComboBox::from_id_salt("watched_file_alert")
                    .width(300.0)
                    .selected_text(tr(file.alert.label()))
                    .show_ui(ui, |ui| {
                        for alert in Alert::ALL {
                            ui.selectable_value(&mut file.alert, alert, tr(alert.label()));
                        }
                    });
                ui.end_row();
            });
        ui.add_space(4.0);
        ui.weak(trf!(
            "Se compara la fecha, el tamaño y la suma SHA-256 del contenido. Los ficheros de más \
             de {tamano} no se leen: de ellos solo se miran la fecha y el tamaño.",
            tamano = util::format_size(watch::MAX_CONTENT)
        ));
        let problem = file.problem();
        if let Some(problem) = problem {
            ui.colored_label(crate::theme::warn_color(), tr(problem));
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(problem.is_none(), egui::Button::new(tr("Guardar")))
                .clicked()
            {
                let mut clean = file.clone();
                clean.sanitize();
                saved = Some(clean);
                close = true;
            }
            if ui.button(tr("Cancelar")).clicked() {
                close = true;
            }
        });
        self.editing = Some(Box::new(file));
        (close, saved)
    }
}

impl App {
    /// Las miradas siguen su reloj aunque su ventana esté cerrada, o la de
    /// GodRemote minimizada.
    pub(super) fn watch_tick(&mut self, ctx: &egui::Context) {
        self.poll_watch_runs();
        self.start_due_looks(ctx);
    }

    /// La ventana de los ficheros vigilados, en cada fotograma.
    pub(super) fn watch_ui(&mut self, ctx: &egui::Context) {
        self.watch_tick(ctx);
        let Some(mut window) = self.watch_window.take() else {
            return;
        };
        let files = self.watched.files.clone();
        let running: BTreeSet<Uuid> = self.watch_runs.files().collect();
        let (open, action) = window.show(ctx, &files, &running, &self.tree);
        if open {
            self.watch_window = Some(window);
        } else {
            self.focus_active_terminal();
        }
        let Some(action) = action else {
            return;
        };
        match action {
            Action::Save(file) => {
                let files = &mut self.watched.files;
                let room = files.len() < watch::MAX_WATCHED;
                match files.iter_mut().find(|other| other.id == file.id) {
                    Some(existing) => {
                        // Lo que se sabía del fichero no se pierde al
                        // cambiarle el intervalo o el aviso; si se cambia de
                        // fichero, sí (lo de antes era de otro).
                        let same = existing.host == file.host && existing.path == file.path;
                        let known = std::mem::take(&mut existing.seen);
                        *existing = *file;
                        if same {
                            existing.seen = known;
                        } else {
                            existing.last = None;
                            existing.changed_at = None;
                            existing.gone = false;
                            existing.trouble = None;
                        }
                    }
                    None if room => files.push(*file),
                    None => self.notify(
                        trf!(
                            "No se pueden vigilar más de {max} ficheros",
                            max = watch::MAX_WATCHED
                        ),
                        true,
                    ),
                }
                self.save_watched();
            }
            Action::Delete(id) => {
                self.watched.files.retain(|file| file.id != id);
                watch::forget_copies(&crate::paths::watched_dir(), id);
                self.save_watched();
            }
            Action::Toggle(id, enabled) => {
                if let Some(file) = self.watched.get_mut(id) {
                    file.enabled = enabled;
                }
                self.save_watched();
            }
            Action::LookNow(id) => self.start_look(id, true),
            Action::SeeChange(id) => self.see_what_changed(id),
        }
    }

    fn save_watched(&mut self) {
        watch::sanitize(&mut self.watched.files);
        if let Err(e) = self.watched.save(&crate::paths::watched_file()) {
            self.notify(
                trf!(
                    "No se pudieron guardar los ficheros vigilados: {error}",
                    error = format!("{e:#}")
                ),
                true,
            );
        }
    }

    /// Abre la ventana de los ficheros vigilados.
    pub(super) fn open_watched(&mut self) {
        self.watch_window = Some(WatchWindow::default());
    }

    /// Mira los ficheros a los que les toca. Nunca dos miradas del mismo a
    /// la vez, ni al arrancar antes de que se conteste al baúl: las que usan
    /// una contraseña guardada fallarían, y ese fallo contaría como mirada.
    fn start_due_looks(&mut self, ctx: &egui::Context) {
        if self.watched.files.iter().all(|file| !file.enabled) {
            return;
        }
        // Sin actividad no habría otro fotograma en el que mirarlo.
        ctx.request_repaint_after(Duration::from_secs(30));
        if !self.clocks_started() {
            return;
        }
        let running: BTreeSet<Uuid> = self.watch_runs.files().collect();
        let now = Local::now().timestamp();
        for id in watch::due_now(&self.watched.files, &running, now) {
            self.start_look(id, false);
        }
    }

    /// Mira un fichero vigilado (por su propia conexión). `asked`: lo ha
    /// pedido el usuario.
    fn start_look(&mut self, id: Uuid, asked: bool) {
        if self.watch_runs.files().any(|file| file == id) {
            return;
        }
        let Some(file) = self.watched.get(id).cloned() else {
            return;
        };
        if !asked && file.host.is_some_and(|host| self.watch_runs.trying(host)) {
            return;
        }
        let session = file.host.and_then(|host| self.tree.resolved_session(host));
        let Some(session) = session else {
            return self.finish_look(
                id,
                Look::Failed(tr("su equipo ya no está en el árbol").to_string()),
                None,
            );
        };
        if !session.protocol.is_ssh() {
            return self.finish_look(
                id,
                Look::Failed(tr("vigilar un fichero necesita SFTP").to_string()),
                None,
            );
        }
        let endpoint = match self.endpoint_for(&session) {
            Ok(endpoint) => endpoint,
            Err(e) => return self.finish_look(id, Look::Failed(e), None),
        };
        let sent = self.refused.mark(&endpoint);
        if !asked && let Some(why) = self.refused.holds(sent) {
            return self.finish_look(id, Look::Failed(tr(why).to_string()), None);
        }
        let declined: Arc<Declined> = Arc::default();
        let prompter = quiet_prompter(declined.clone(), self.prompter.waker());
        let (tx, done) = std::sync::mpsc::channel();
        let waker = self.prompter.waker();
        let dir = crate::paths::watched_dir();
        let path = file.path.clone();
        let connect = prompter.clone();
        self.rt.handle().spawn(async move {
            let mut peek = watch::RemotePeek::new(path, Box::new(endpoint), connect);
            let (look, bytes) = watch::inspect(&mut peek, watch::MAX_CONTENT).await;
            let entered = peek.entered();
            peek.hang_up().await;
            // La copia se guarda aquí, no en la interfaz: son hasta unos
            // megas. Lo que había pasa a ser «la copia anterior» solo si el
            // fichero ha cambiado, que es con lo que se enseñan las
            // diferencias.
            let copy_failed = bytes.and_then(|bytes| {
                let changed = file.judge(&look).is_change();
                watch::keep_copy(&dir, file.id, &bytes, changed)
                    .err()
                    .map(|e| e.to_string())
            });
            let _ = tx.send(Done {
                look,
                entered,
                copy_failed,
            });
            waker();
        });
        self.watch_runs.runs.insert(
            Uuid::new_v4(),
            WatchRun {
                file: id,
                host: session.id,
                started: Instant::now(),
                done,
                declined,
                sent,
                prompter,
            },
        );
    }

    /// Recoge lo que mandan las miradas en marcha.
    fn poll_watch_runs(&mut self) {
        let keys: Vec<Uuid> = self.watch_runs.runs.keys().copied().collect();
        for key in keys {
            let Some(run) = self.watch_runs.runs.get(&key) else {
                continue;
            };
            let done = match run.done.try_recv() {
                Ok(done) => done,
                Err(TryRecvError::Empty) => continue,
                // (Se ha parado sin decir nada: no se queda en marcha.)
                Err(TryRecvError::Disconnected) => Done {
                    look: Look::Failed(tr("la conexión se ha cerrado").to_string()),
                    copy_failed: None,
                    entered: false,
                },
            };
            let Some(run) = self.watch_runs.runs.remove(&key) else {
                continue;
            };
            let refusal = run.prompter.refusal();
            if refusal == Refusal::No {
                self.watch_runs.fine.insert(run.host, Instant::now());
            }
            let refused = self.refused.note(run.sent, refusal, done.entered);
            // Una contraseña que no vale, o una pregunta sin contestar, explican
            // mejor el fallo que lo que diga la conexión.
            let look = match (done.look, refused) {
                (Look::Failed(_), Some(why)) => Look::Failed(tr(why).to_string()),
                (Look::Failed(_), None) if run.declined.secret.load(Ordering::Relaxed) => {
                    Look::Failed(
                        tr("falta una contraseña (¿está bloqueado el baúl?): no se ha podido mirar")
                            .to_string(),
                    )
                }
                (Look::Failed(_), None) if run.declined.host_key.load(Ordering::Relaxed) => {
                    Look::Failed(
                        tr("hay que confirmar la clave del servidor: conéctate una vez a mano")
                            .to_string(),
                    )
                }
                (look, _) => look,
            };
            self.finish_look(run.file, look, done.copy_failed);
        }
    }

    /// Anota lo que se ha visto, lo guarda y avisa si hay novedad.
    fn finish_look(&mut self, id: Uuid, look: Look, copy_failed: Option<String>) {
        let now = Local::now().timestamp();
        let host = self
            .watched
            .get(id)
            .and_then(|file| file.host)
            .and_then(|host| self.tree.resolved_session(host))
            // (Tapado con el modo presentación: el aviso sale en la barra
            // de estado y en el escritorio; véase `crate::mask`.)
            .map(|session| mask::names(&session.display_name()).into_owned())
            .unwrap_or_else(|| tr("un equipo desconocido").to_string());
        let Some(file) = self.watched.get_mut(id) else {
            return;
        };
        let news = file.record(look, now);
        let (name, alert) = (file.name().to_string(), file.alert);
        let hashed = file.seen.as_ref().is_some_and(|seen| seen.hashed());
        self.save_watched();
        if let Some(error) = copy_failed {
            self.notify(
                trf!(
                    "No se pudo guardar la copia de «{fichero}»: {error}",
                    fichero = name.clone(),
                    error = error
                ),
                true,
            );
        }
        let Some(text) = watch::news_text(&news, &name, &host, hashed) else {
            return;
        };
        if alert.in_bar() {
            self.notify(text.clone(), news.is_trouble());
        }
        if alert.in_system() {
            // Por el mismo sitio que las comprobaciones programadas.
            crate::system_notice::post(
                crate::system_notice::Event::CheckFailed,
                tr("Fichero vigilado"),
                &text,
                None,
            );
        }
    }

    /// «🔍 Ver qué cambió»: compara la última copia guardada con el fichero
    /// tal como está ahora en el servidor.
    fn see_what_changed(&mut self, id: Uuid) {
        let Some(file) = self.watched.get(id).cloned() else {
            return;
        };
        let (_, previous) = watch::copy_paths(&crate::paths::watched_dir(), file.id);
        if !previous.exists() {
            return self.notify(
                tr(
                    "No hay ninguna copia anterior de este fichero: o no se ha visto ningún \
                    cambio todavía, o era demasiado grande para guardarla",
                ),
                true,
            );
        }
        let Some(host) = file.host else {
            return;
        };
        // (El número de pestaña solo hace falta para un fichero «de la
        // pestaña», y aquí los dos lados son otra cosa.)
        self.open_file_diff(
            0,
            FileRef::Local(previous),
            FileRef::Host {
                id: host,
                path: file.path.clone(),
            },
        );
    }

    /// Ficheros que las pestañas del explorador han pedido vigilar.
    pub(super) fn serve_watch_requests(&mut self) {
        let mut asked = vec![];
        for tab in &mut self.tabs {
            if let TabKind::Sftp(view) = &mut tab.kind
                && let Some(file) = view.requests.watch.take()
            {
                asked.push((tab.id, file));
            }
        }
        for (tab, file) in asked {
            self.watch_that_file(tab, file);
        }
    }

    /// «👁 Vigilar los cambios»: deja el fichero preparado en la ventana de
    /// los vigilados, para elegir cada cuánto se mira y cómo avisa.
    fn watch_that_file(&mut self, tab: u64, file: FileRef) {
        let host = match &file {
            FileRef::Local(_) => None,
            FileRef::Tab(_) => match self.tabs.iter().find(|other| other.id == tab) {
                Some(tab) => tab.session.as_ref().map(|session| session.id),
                None => return,
            },
            FileRef::Host { id, .. } => Some(*id),
        };
        // (El de una conexión rápida o temporal no está en el árbol: no habría
        // con qué volver a conectar para mirarlo.)
        let Some(host) = host.filter(|id| self.tree.session(*id).is_some()) else {
            return self.notify(
                tr("Solo se pueden vigilar ficheros de un equipo guardado"),
                true,
            );
        };
        let path = file.path();
        // Si ya se vigila, se abre el que ya hay en vez de repetirlo.
        if let Some(already) = self.watched.find(Some(host), &path) {
            let already = already.clone();
            self.notify(
                trf!(
                    "«{fichero}» ya estaba vigilado",
                    fichero = already.name().to_string()
                ),
                false,
            );
            self.watch_window = Some(WatchWindow::editing(already, false));
            return;
        }
        if self.watched.files.len() >= watch::MAX_WATCHED {
            return self.notify(
                trf!(
                    "No se pueden vigilar más de {max} ficheros",
                    max = watch::MAX_WATCHED
                ),
                true,
            );
        }
        let new = Watched::new(Some(host), path);
        self.watch_window = Some(WatchWindow::editing(new, true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Protocol;
    use crate::ui::host_combo::tests::{Screen, host, id_of, rows, sample};

    /// Con lo guardado va primero un fichero y, si le vale, los demás de su
    /// equipo. Hasta la vuelta siguiente, que puede haber cambiado.
    #[test]
    fn the_files_of_a_host_do_not_all_send_the_password_at_once() {
        let (host, other) = (Uuid::new_v4(), Uuid::new_v4());
        let run = |sent| WatchRun {
            file: Uuid::new_v4(),
            host,
            started: Instant::now(),
            done: std::sync::mpsc::channel().1,
            declined: Arc::default(),
            sent,
            prompter: quiet_prompter(Arc::default(), Arc::new(|| {})),
        };
        let mut looks = WatchRuns::default();
        looks.runs.insert(Uuid::new_v4(), run(None));
        assert!(!looks.trying(host), "no se manda nada guardado");
        looks.runs.insert(Uuid::new_v4(), run(Some(7)));
        assert!(looks.trying(host));
        assert!(!looks.trying(other));
        looks.fine.insert(host, Instant::now());
        assert!(!looks.trying(host));
        if let Some(before) = Instant::now().checked_sub(FINE_FOR) {
            looks.fine.insert(host, before);
            assert!(looks.trying(host));
        }
        // Una que no acaba no deja esperando a los demás.
        looks.fine.clear();
        if let Some(before) = Instant::now().checked_sub(TRYING_FOR) {
            for run in looks.runs.values_mut() {
                run.started = before;
            }
            assert!(!looks.trying(host));
        }
    }

    #[test]
    fn a_file_is_watched_on_an_ssh_host() {
        crate::mask::plain_mode(|| {
            let mut tree = sample();
            // Vigilar un fichero es SFTP: por FTP no se puede.
            let mut ftp = host("descargas", "ana", "ftp.example.org", &[]);
            ftp.protocol = Protocol::Ftp;
            tree.upsert_session(None, ftp);
            let file = Watched::new(Some(Uuid::new_v4()), "/etc/hosts".into());
            let window = WatchWindow::default();
            let state = (window, vec![file], tree.clone());
            let mut screen = Screen::new(state, |(window, files, tree), ui| {
                window.ui(ui, files, &BTreeSet::new(), tree);
            });
            assert!(screen.sees("equipo que ya no está en el árbol:/etc/hosts"));
            screen.click("➕ Vigilar otro fichero…");
            screen.click("Elige un equipo…");
            let all = ["tienda", "mostrador", "correo", "bastión", "ficheros"];
            assert_eq!(rows(&screen, &tree), all);
            screen.write("#salto");
            screen.key(egui::Key::Enter);
            let editing = screen.state.0.editing.as_ref().expect("sigue abierto");
            assert_eq!(editing.host, Some(id_of(&tree, "bastión")));
            assert!(screen.sees("bastión"));
        });
    }
}
