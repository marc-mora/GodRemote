//! Carpetas de inventario en la interfaz (véase [`crate::inventory`]): la
//! ventana donde se crean y se elige su fuente, el trabajo de fondo que les
//! pregunta y lo que se enseña de ellas en el árbol.
//!
//! Las preguntas a la fuente van en un hilo aparte (las herramientas de las
//! nubes tardan) o, para Proxmox, en el motor de conexiones. Lo que traen
//! se pone en el árbol en el hilo de la interfaz, y nunca mientras haya un
//! editor abierto. Igual que las carpetas compartidas, lo generado es de
//! solo lectura: lo protege [`App::inventory_guard`], que se llama desde
//! el mismo sitio que el de aquellas.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use egui::RichText;
use uuid::Uuid;

use super::refused::Mark;
use super::{App, TreeAction};
use crate::damaged;
use crate::i18n::tr;
use crate::inventory::{
    self, AddressChoice, Failure, FailureKind, FolderState, Harvest, Inventory, LocalState,
    SourceKind, StoppedChoice, Tools,
};
use crate::mask;
use crate::model::{Folder, Node, Protocol, Session, Tree};
use crate::ssh::{Prompter, Refusal, Waker};
use crate::sync::Stamp;
use crate::theme::{error_color, warn_color};
use crate::ui::host_combo::{self, HostCombo, has_ssh};
use crate::ui::number::Number;
use crate::{mark, trf};

/// Cada cuánto se mira si el árbol ha cambiado.
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// Carpetas que se actualizan a la vez.
const MAX_JOBS: usize = 3;

const READ_ONLY: &str = mark!(
    "Es de una carpeta de inventario: lo manda su fuente. Duplícalo para tener una copia tuya \
     que puedas cambiar."
);

/// Lo que se pide desde el árbol, la barra o la paleta.
pub(super) enum Action {
    /// Crear una carpeta de inventario dentro de esta (o en la raíz).
    New(Option<Uuid>),
    /// Cambiar su fuente y cada cuánto se actualiza.
    Edit(Uuid),
    Refresh(Uuid),
    RefreshAll,
}

// ----------------------------------------------------------------------
// Lo que el árbol necesita saber
// ----------------------------------------------------------------------

/// Una carpeta de inventario, para pintarla.
#[derive(Clone)]
struct RootView {
    name: String,
    kind: SourceKind,
    command: String,
    every_minutes: u32,
    refreshing: bool,
    state: FolderState,
}

/// Lo que se enseña en el árbol de las carpetas de inventario. Se publica
/// en los datos del contexto de egui en cada fotograma, como las etiquetas
/// (las filas del árbol se pintan con funciones sueltas).
#[derive(Default)]
struct Overview {
    roots: HashMap<Uuid, RootView>,
    /// Nodos generados → su carpeta de inventario.
    generated: HashMap<Uuid, Uuid>,
    stopped: HashSet<Uuid>,
}

fn overview_id() -> egui::Id {
    egui::Id::unique("inventory_overview")
}

fn overview(ui: &egui::Ui) -> Option<Arc<Overview>> {
    overview_in(ui.ctx())
}

fn overview_in(ctx: &egui::Context) -> Option<Arc<Overview>> {
    ctx.data(|data| data.get_temp::<Arc<Overview>>(overview_id()))
}

// ----------------------------------------------------------------------
// Estado
// ----------------------------------------------------------------------

/// Lo que trae una pregunta a la fuente.
struct Outcome {
    /// Huella de la definición con la que se preguntó.
    source: String,
    result: Result<Harvest, Failure>,
    /// Secretos validados que el usuario pidió guardar (Proxmox).
    secrets: Vec<(String, String)>,
}

struct Job {
    rx: Receiver<Outcome>,
    /// La pidió el usuario: se le cuenta cómo ha ido.
    interactive: bool,
    /// Lo guardado con lo que entra en el nodo Proxmox, y con qué se sabe si ha
    /// valido.
    sent: Option<(Mark, Prompter)>,
}

/// Carpetas de inventario en la aplicación.
pub(super) struct InventoryUi {
    state: LocalState,
    window: Option<InventoryWindow>,
    jobs: HashMap<Uuid, Job>,
    /// Lo traído que espera a que se pueda tocar el árbol.
    held: Vec<(Uuid, Outcome, bool)>,
    /// Próxima actualización automática de cada carpeta.
    next_due: HashMap<Uuid, Instant>,
    /// Última definición con la que se ha intentado (para no reintentar en
    /// cada fotograma una que falla).
    tried: HashMap<Uuid, String>,
    tree_seen: Stamp,
    next_look: Instant,
    /// Hay que volver a mirar el árbol.
    stale: bool,
    overview: Arc<Overview>,
    /// Hay carpetas de inventario en el árbol.
    any: bool,
    /// Hay que sacar lo que el usuario haya metido en una carpeta de
    /// inventario en cuanto no haya un editor abierto.
    rescue_pending: bool,
    /// Cuándo volver a mirar qué carpetas toca actualizar.
    next_schedule: Instant,
}

impl InventoryUi {
    pub(super) fn new() -> Self {
        Self {
            state: damaged::open(
                &LocalState::file(&crate::paths::data_dir()),
                LocalState::read,
            ),
            window: None,
            jobs: HashMap::new(),
            held: vec![],
            next_due: HashMap::new(),
            tried: HashMap::new(),
            tree_seen: None,
            next_look: Instant::now(),
            stale: true,
            overview: Arc::default(),
            any: false,
            rescue_pending: false,
            next_schedule: Instant::now(),
        }
    }

    fn save_state(&self) -> Option<String> {
        self.state.save(&crate::paths::data_dir()).err().map(|e| {
            trf!(
                "No se pudo guardar {file}: {e}",
                file = inventory::STATE_FILE,
                e
            )
        })
    }
}

/// Un `Prompter` que no pregunta nada: las actualizaciones automáticas no
/// sacan ventanas (sin la contraseña guardada, o con una clave de servidor
/// nueva, fallan y se dice por qué).
fn silent_prompter(waker: Waker) -> Prompter {
    let (tx, _) = channel();
    Prompter::new(tx, waker)
}

/// Hora de la última actualización, para enseñarla.
fn when(seconds: i64) -> String {
    let Some(at) = chrono::DateTime::from_timestamp(seconds, 0) else {
        return String::new();
    };
    let at = at.with_timezone(&chrono::Local);
    let time = at.format("%H:%M").to_string();
    if at.date_naive() == chrono::Local::now().date_naive() {
        trf!("hoy a las {time}", time)
    } else {
        trf!(
            "el {date} a las {time}",
            date = at.format("%Y-%m-%d").to_string(),
            time
        )
    }
}

impl App {
    // ------------------------------------------------------------------
    // Trabajo de fondo
    // ------------------------------------------------------------------

    /// Lo que hay que hacer en cada fotograma (también con la ventana
    /// minimizada).
    pub(super) fn inventory_tick(&mut self, ctx: &egui::Context) {
        // --- Preguntas que han terminado ----------------------------------
        let mut finished = vec![];
        for (id, job) in &self.inventory.jobs {
            match job.rx.try_recv() {
                Ok(outcome) => finished.push((*id, outcome, job.interactive)),
                Err(TryRecvError::Disconnected) => finished.push((
                    *id,
                    Outcome {
                        source: String::new(),
                        result: Err(Failure::source(tr("La actualización se ha interrumpido"))),
                        secrets: vec![],
                    },
                    job.interactive,
                )),
                Err(TryRecvError::Empty) => {}
            }
        }
        for (id, mut outcome, interactive) in finished {
            let job = self.inventory.jobs.remove(&id);
            if let Some((sent, prompter)) = job.and_then(|job| job.sent) {
                // (A mano se pregunta por el mismo canal que lo demás: solo
                // cuenta si se ha entrado.)
                let refusal = if interactive {
                    Refusal::No
                } else {
                    prompter.refusal()
                };
                let entered = !matches!(&outcome.result, Err(failure) if failure.tool == "ssh");
                let refused = self.refused.note(Some(sent), refusal, entered);
                if let (Err(failure), Some(why)) = (&mut outcome.result, refused) {
                    failure.detail = tr(why).to_string();
                }
            }
            self.inventory.stale = true;
            self.inventory.held.retain(|(held, ..)| *held != id);
            self.inventory.held.push((id, outcome, interactive));
        }
        if !self.inventory.held.is_empty() && !self.tree_held() {
            for (id, outcome, interactive) in std::mem::take(&mut self.inventory.held) {
                self.inventory_apply(id, outcome, interactive);
            }
        }
        // --- El árbol -------------------------------------------------------
        if self.inventory.rescue_pending && !self.tree_held() {
            self.inventory.rescue_pending = false;
            self.inventory.stale = true;
        }
        let now = Instant::now();
        if now >= self.inventory.next_look || self.inventory.stale {
            self.inventory.next_look = now + LOOK_EVERY;
            let seen = crate::sync::stamp(&crate::paths::sessions_file());
            if seen != self.inventory.tree_seen || self.inventory.stale {
                self.inventory.tree_seen = seen;
                self.inventory.stale = false;
                self.inventory_rescan();
            }
        }
        // --- Las que toca actualizar ---------------------------------------
        // (Con el baúl aún por abrir al arrancar, Proxmox no tendría la
        // contraseña guardada del nodo.)
        // (Se mira de vez en cuando, no en cada fotograma.)
        if self.inventory.any && self.vault_dialog.is_none() && now >= self.inventory.next_schedule
        {
            self.inventory.next_schedule = now + LOOK_EVERY;
            let mut due = vec![];
            for (id, _, definition) in inventory::folders(&self.tree) {
                if self.inventory.jobs.contains_key(&id) {
                    continue;
                }
                let digest = definition.source_digest();
                let known = self.inventory.state.folders.get(&id);
                let changed = known.is_none_or(|s| s.source != digest)
                    && self.inventory.tried.get(&id) != Some(&digest);
                let scheduled = definition.every_minutes > 0
                    && self
                        .inventory
                        .next_due
                        .get(&id)
                        .is_some_and(|at| now >= *at);
                if changed || scheduled {
                    due.push(id);
                }
            }
            for id in due {
                if self.inventory.jobs.len() >= MAX_JOBS {
                    break;
                }
                self.inventory_start(id, false);
            }
        }
        ctx.data_mut(|data| data.insert_temp(overview_id(), self.inventory.overview.clone()));
        if !self.inventory.jobs.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        } else if self.inventory.any {
            ctx.request_repaint_after(Duration::from_secs(5));
        }
    }

    /// Vuelve a mirar las carpetas de inventario del árbol: lo que se
    /// enseña de ellas, cuándo toca actualizarlas y lo que el usuario haya
    /// metido dentro (que sale).
    fn inventory_rescan(&mut self) {
        if self.tree_held() {
            // (Ahora no se toca el árbol: se hace luego.)
            self.inventory.rescue_pending = true;
        } else {
            let rescued = inventory::rescue(&mut self.tree);
            if rescued > 0 {
                self.save_tree();
                self.inventory.tree_seen = crate::sync::stamp(&crate::paths::sessions_file());
                self.notify(
                    trf!(
                        "{rescued} elemento(s) que estaban dentro de una carpeta de inventario \
                         han pasado a la carpeta de arriba: sus equipos los manda la fuente",
                        rescued
                    ),
                    false,
                );
            }
        }
        let folders = inventory::folders(&self.tree);
        self.inventory.any = !folders.is_empty();
        // Lo de las carpetas que ya no están se olvida (salvo que el árbol
        // haya llegado vacío, quizá porque no se pudo leer, o pueda volver).
        let ids: HashSet<Uuid> = folders.iter().map(|(id, ..)| *id).collect();
        let before = self.inventory.state.folders.len();
        if !self.tree.nodes.is_empty()
            && !crate::damaged::may_come_back(&crate::paths::sessions_file())
        {
            self.inventory
                .state
                .folders
                .retain(|id, _| ids.contains(id));
        }
        if self.inventory.state.folders.len() != before
            && let Some(e) = self.inventory.save_state()
        {
            self.notify(e, true);
        }
        let now = Instant::now();
        let unix = chrono::Utc::now().timestamp();
        let mut overview = Overview::default();
        for (id, name, definition) in folders {
            let state = self
                .inventory
                .state
                .folders
                .get(&id)
                .cloned()
                .unwrap_or_default();
            // La primera vez, si toca actualizarla sola: según lo que haga
            // de la última.
            if definition.every_minutes > 0 {
                let every = i64::from(definition.every_minutes) * 60;
                let next = self.inventory.next_due.entry(id).or_insert_with(|| {
                    let left = state
                        .refreshed
                        .map_or(0, |at| (at + every - unix).clamp(0, every));
                    now + Duration::from_secs(left as u64)
                });
                // Si se acorta el plazo, vale el nuevo.
                *next = (*next).min(now + Duration::from_secs(every as u64));
            }
            if let Some(Node::Folder(folder)) = self.tree.find(id) {
                fn walk(nodes: &[Node], root: Uuid, out: &mut HashMap<Uuid, Uuid>) {
                    for node in nodes {
                        if inventory::is_generated(root, node.id()) {
                            out.insert(node.id(), root);
                            if let Node::Folder(child) = node {
                                walk(&child.children, root, out);
                            }
                        }
                    }
                }
                walk(&folder.children, id, &mut overview.generated);
            }
            if definition.stopped == StoppedChoice::Dimmed {
                overview.stopped.extend(state.stopped.iter().copied());
            }
            overview.roots.insert(
                id,
                RootView {
                    name,
                    kind: definition.kind,
                    command: inventory::describe_command(&definition),
                    every_minutes: definition.every_minutes,
                    refreshing: self.inventory.jobs.contains_key(&id),
                    state,
                },
            );
        }
        self.inventory.overview = Arc::new(overview);
    }

    /// Pregunta a la fuente de una carpeta. `interactive`: lo ha pedido el
    /// usuario (se puede preguntar por una contraseña y se le cuenta cómo
    /// ha ido).
    fn inventory_start(&mut self, id: Uuid, interactive: bool) {
        if self.inventory.jobs.contains_key(&id) {
            return;
        }
        let Some(definition) = inventory::folders(&self.tree)
            .into_iter()
            .find(|(folder, ..)| *folder == id)
            .map(|(.., definition)| definition)
        else {
            return;
        };
        let source = definition.source_digest();
        self.inventory.tried.insert(id, source.clone());
        if definition.every_minutes > 0 {
            self.inventory.next_due.insert(
                id,
                Instant::now() + Duration::from_secs(u64::from(definition.every_minutes) * 60),
            );
        }
        let (tx, rx) = channel();
        let waker = self.waker.clone();
        let send = move |result: Result<Harvest, Failure>, secrets| {
            let _ = tx.send(Outcome {
                source,
                result,
                secrets,
            });
            waker();
        };
        let mut sent = None;
        if definition.kind == SourceKind::Proxmox {
            let node = definition
                .node
                .and_then(|node| self.tree.resolved_session(node))
                .filter(|node| node.protocol.is_ssh());
            let endpoint = match node {
                Some(node) => self.endpoint_for(&node).map_err(Failure::source),
                None => Err(Failure::source(tr(
                    "Elige el nodo Proxmox: un equipo SSH del árbol",
                ))),
            };
            match endpoint {
                Ok(endpoint) => {
                    let mark = self.refused.mark(&endpoint);
                    if !interactive && let Some(why) = self.refused.holds(mark) {
                        // (Puede haberlo visto otro: una copia, un vigilado.)
                        let failure = Failure {
                            kind: FailureKind::Connection,
                            tool: "ssh".into(),
                            command: endpoint.session.display_name(),
                            code: None,
                            detail: tr(why).into(),
                        };
                        send(Err(failure), vec![]);
                    } else {
                        let prompter = if interactive {
                            self.prompter.clone()
                        } else {
                            silent_prompter(self.waker.clone())
                        };
                        sent = mark.map(|mark| (mark, prompter.clone()));
                        self.rt.spawn(async move {
                            let (result, secrets) =
                                inventory::proxmox::harvest(endpoint, prompter, definition).await;
                            send(result, secrets);
                        });
                    }
                }
                Err(failure) => send(Err(failure), vec![]),
            }
        } else {
            std::thread::spawn(move || {
                let result = inventory::harvest_local(&definition, &Tools::system());
                send(result, vec![]);
            });
        }
        self.inventory.jobs.insert(
            id,
            Job {
                rx,
                interactive,
                sent,
            },
        );
        self.inventory.stale = true;
    }

    /// Pone en el árbol lo que ha traído una pregunta.
    fn inventory_apply(&mut self, id: Uuid, outcome: Outcome, interactive: bool) {
        // Solo se guardan secretos de equipos del árbol (el nodo).
        let secrets: Vec<(String, String)> = outcome
            .secrets
            .into_iter()
            .filter(|(key, _)| {
                key.split('/')
                    .next()
                    .and_then(|id| Uuid::parse_str(id).ok())
                    .is_some_and(|id| self.tree.find(id).is_some())
            })
            .collect();
        self.store_secrets(secrets);
        let Some(Node::Folder(folder)) = self.tree.find(id) else {
            return;
        };
        let name = folder.name.clone();
        let now = chrono::Utc::now().timestamp();
        let previous = self
            .inventory
            .state
            .folders
            .get(&id)
            .cloned()
            .unwrap_or_default();
        let mut state = previous.clone();
        state.attempted = Some(now);
        match outcome.result {
            Ok(harvest) => {
                let Some(applied) = inventory::apply(&mut self.tree, id, &harvest) else {
                    return;
                };
                if applied.changed {
                    self.save_tree();
                    self.inventory.tree_seen = crate::sync::stamp(&crate::paths::sessions_file());
                }
                state.refreshed = Some(now);
                state.failure = None;
                state.hosts = applied.hosts;
                state.dropped = applied.dropped;
                state.unresolved_jumps = harvest.unresolved_jumps;
                state.stopped = applied.stopped.clone();
                state.source = outcome.source;
                // Las pestañas de un equipo que ya no está siguen como
                // estaban, pero no se reabrirán al arrancar.
                let orphans: Vec<&str> = applied
                    .removed
                    .iter()
                    .filter(|(gone, _)| {
                        self.tabs
                            .iter()
                            .any(|t| t.session.as_ref().is_some_and(|s| s.id == *gone))
                    })
                    .map(|(_, name)| name.as_str())
                    .collect();
                if !orphans.is_empty() {
                    self.notify(
                        trf!(
                            "{equipos} ya no está(n) en la carpeta de inventario «{name}»: sus \
                             pestañas siguen abiertas, pero no se volverán a abrir solas",
                            equipos = orphans.join(", "),
                            name
                        ),
                        true,
                    );
                } else if applied.rescued > 0 {
                    self.notify(
                        trf!(
                            "{n} elemento(s) que estaban dentro de «{name}» han pasado a la \
                             carpeta de arriba: sus equipos los manda la fuente",
                            n = applied.rescued,
                            name
                        ),
                        false,
                    );
                } else if interactive || (previous.refreshed.is_some() && applied.changed) {
                    let mut text = trf!(
                        "Carpeta de inventario «{name}»: {n} equipo(s)",
                        name,
                        n = applied.hosts
                    );
                    if !applied.added.is_empty() || !applied.removed.is_empty() {
                        text.push_str(&trf!(
                            " ({nuevos} nuevos, {quitados} quitados)",
                            nuevos = applied.added.len(),
                            quitados = applied.removed.len()
                        ));
                    }
                    self.notify(text, false);
                }
            }
            Err(failure) => {
                if interactive {
                    self.notify(
                        trf!(
                            "Carpeta de inventario «{name}»: {error}",
                            name,
                            error = failure.summary()
                        ),
                        true,
                    );
                }
                state.failure = Some(failure);
            }
        }
        self.inventory.state.folders.insert(id, state);
        if let Some(e) = self.inventory.save_state() {
            self.notify(e, true);
        }
        self.inventory.stale = true;
    }

    // ------------------------------------------------------------------
    // Solo lectura
    // ------------------------------------------------------------------

    /// Lo generado por una carpeta de inventario es de solo lectura, como
    /// lo de una carpeta compartida: lo que lo cambiaría no se hace (y se
    /// explica). La carpeta en sí es del usuario: se renombra, se mueve, se
    /// borra y da sus valores a sus equipos. Devuelve la acción si puede
    /// seguir.
    pub(super) fn inventory_guard(&mut self, action: TreeAction) -> Option<TreeAction> {
        let generated =
            |app: &App, id: Uuid| inventory::origin(&app.tree, id).is_some_and(|o| o.generated);
        match action {
            TreeAction::Edit(id) | TreeAction::Delete(id) | TreeAction::RenameFolder(id)
                if generated(self, id) =>
            {
                self.notify(tr(READ_ONLY), true);
            }
            TreeAction::Move(id, parent)
                if generated(self, id)
                    || parent.is_some_and(|p| inventory::is_closed(&self.tree, p)) =>
            {
                self.notify(
                    tr("Las carpetas de inventario no se reorganizan: sus equipos los manda la fuente"),
                    true,
                );
            }
            TreeAction::NewSession(Some(parent))
            | TreeAction::NewFromList(Some(parent))
            | TreeAction::NewFolder(Some(parent))
                if inventory::is_closed(&self.tree, parent) =>
            {
                self.notify(
                    tr("No se puede crear nada dentro de una carpeta de inventario"),
                    true,
                );
            }
            TreeAction::Duplicate(id) if generated(self, id) => {
                // La copia va junto a la carpeta de inventario.
                let root = inventory::origin(&self.tree, id).map(|o| o.root);
                let parent = root.and_then(|root| self.tree.parent_of(root));
                self.share_duplicate(
                    id,
                    parent,
                    tr(
                        "Copia creada fuera de la carpeta de inventario: ya es tuya y la puedes \
                        cambiar",
                    ),
                );
            }
            other => return Some(other),
        }
        None
    }

    /// Lo que se pide desde el árbol, la barra o la paleta.
    pub(super) fn inventory_action(&mut self, action: Action) {
        match action {
            Action::New(parent) => {
                let parent = parent.filter(|p| !inventory::is_closed(&self.tree, *p));
                self.inventory.window = Some(InventoryWindow::new(parent));
            }
            Action::Edit(id) => {
                if let Some(Node::Folder(folder)) = self.tree.find(id)
                    && let Some(window) = InventoryWindow::edit(folder)
                {
                    self.inventory.window = Some(window);
                }
            }
            Action::Refresh(id) => self.inventory_start(id, true),
            Action::RefreshAll => {
                let ids: Vec<Uuid> = inventory::folders(&self.tree)
                    .into_iter()
                    .map(|(id, ..)| id)
                    .collect();
                if ids.is_empty() {
                    self.notify(tr("No hay carpetas de inventario"), false);
                }
                for id in ids {
                    self.inventory_start(id, true);
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Ventana
    // ------------------------------------------------------------------

    /// Ventana «Carpeta de inventario».
    pub(super) fn inventory_window_ui(&mut self, ctx: &egui::Context) {
        let Some(mut window) = self.inventory.window.take() else {
            return;
        };
        let view = window
            .id
            .and_then(|id| self.inventory.overview.roots.get(&id).cloned());
        let result = window.show(ctx, &self.tree, view.as_ref());
        match result {
            WindowResult::Open => self.inventory.window = Some(window),
            WindowResult::Close => {}
            WindowResult::Refresh => {
                if let Some(id) = window.id {
                    self.inventory_start(id, true);
                }
                self.inventory.window = Some(window);
            }
            WindowResult::FolderValues => {
                // (La ventana se cierra: el editor de la carpeta también
                // cambia su nombre, y no deben pisarse.)
                if let Some(id) = window.id
                    && let Some(Node::Folder(folder)) = self.tree.find(id)
                {
                    self.folder_editor =
                        Some(super::FolderEditor::edit(folder, self.tree.parent_of(id)));
                }
            }
            WindowResult::Save => match window.commit(&mut self.tree) {
                Ok((id, changed)) => {
                    self.save_tree();
                    self.selected = Some(id);
                    self.inventory.stale = true;
                    if changed {
                        self.inventory_start(id, true);
                    }
                    window.id = Some(id);
                    window.error = None;
                    window.saved = true;
                    self.inventory.window = Some(window);
                }
                Err(e) => {
                    window.error = Some(e);
                    self.inventory.window = Some(window);
                }
            },
        }
    }

    /// Junto a «📁 Carpeta» de la barra: el menú para crear una de
    /// inventario.
    pub(super) fn inventory_toolbar(&mut self, ui: &mut egui::Ui) {
        let mut create = false;
        {
            let (menu, _) = super::chrome::split_arrow(ui, |ui| {
                if ui
                    .button(tr("🗄 De inventario…"))
                    .on_hover_text(tr(
                        "Una carpeta cuyos equipos salen de Ansible, AWS, Azure, Google Cloud o \
                         Proxmox y se actualizan solos",
                    ))
                    .clicked()
                {
                    create = true;
                    ui.close();
                }
            });
            menu.on_hover_text(tr("Más tipos de carpeta"));
        }
        if create {
            self.inventory_action(Action::New(self.target_folder()));
        }
    }
}

// ----------------------------------------------------------------------
// En el árbol
// ----------------------------------------------------------------------

/// Texto de una carpeta del árbol: las de inventario se distinguen (y
/// avisan si su última actualización falló); las demás, como siempre.
pub(super) fn folder_label(ui: &egui::Ui, folder: &Folder) -> String {
    if folder.inventory.is_none() {
        return crate::share::folder_label(folder.id, &folder.name);
    }
    let failed = overview(ui)
        .and_then(|o| o.roots.get(&folder.id).map(|r| r.state.failure.is_some()))
        .unwrap_or(false);
    if failed {
        format!("🗄 {} ⚠", folder.name)
    } else {
        format!("🗄 {}", folder.name)
    }
}

/// Primera línea dentro de una carpeta de inventario: cuándo se actualizó
/// o por qué falló, y un botón para actualizarla.
pub(super) fn folder_status(ui: &mut egui::Ui, folder: &Folder, actions: &mut Vec<TreeAction>) {
    if folder.inventory.is_none() {
        return;
    }
    let Some(view) = overview(ui).and_then(|o| o.roots.get(&folder.id).cloned()) else {
        return;
    };
    ui.horizontal(|ui| {
        if ui
            .small_button("🔄")
            .on_hover_text(tr("Actualizar ahora"))
            .clicked()
        {
            actions.push(TreeAction::Inventory(Action::Refresh(folder.id)));
        }
        if view.refreshing {
            ui.add(egui::Spinner::new().size(12.0));
            ui.weak(tr("Actualizando…"));
        } else if let Some(failure) = &view.state.failure {
            ui.add(
                egui::Label::new(
                    RichText::new(format!("⚠ {}", failure.summary())).color(error_color()),
                )
                .truncate()
                // (Lo dice todo el texto de abajo.)
                .show_tooltip_when_elided(false),
            )
            .on_hover_text(failure_text(failure));
        } else if let Some(at) = view.state.refreshed {
            ui.add(
                egui::Label::new(
                    RichText::new(trf!(
                        "Actualizada {when} · {n} equipo(s)",
                        when = when(at),
                        n = view.state.hosts
                    ))
                    .weak(),
                )
                .truncate(),
            );
        } else {
            ui.weak(tr("Sin actualizar todavía"));
        }
    });
}

/// Al pasar el ratón por una carpeta de inventario: su fuente, la orden y
/// cada cuánto se actualiza.
pub(super) fn folder_hover(header: &egui::Response, folder: &Folder) {
    if folder.inventory.is_none() {
        return;
    }
    let Some(view) = overview_in(&header.ctx).and_then(|o| o.roots.get(&folder.id).cloned()) else {
        return;
    };
    header.clone().on_hover_text(describe(&view));
}

/// Todo lo que se sabe de un fallo. Con el modo presentación, sin la orden
/// ni lo que ha contestado: llevan la cuenta de la nube, el proyecto o el
/// nombre de las máquinas.
fn failure_text(failure: &Failure) -> String {
    if !mask::on() {
        return failure.full();
    }
    let mut lines = vec![failure.summary()];
    lines.extend(failure.hint());
    lines.join("\n")
}

fn describe(view: &RootView) -> String {
    let mut lines = vec![trf!(
        "Carpeta de inventario · {source}",
        source = tr(view.kind.label())
    )];
    if !view.command.is_empty() && !mask::on() {
        lines.push(trf!("Orden: {command}", command = view.command));
    }
    lines.push(if view.every_minutes == 0 {
        tr("Se actualiza a mano").to_string()
    } else {
        trf!(
            "Se actualiza sola cada {n} minuto(s)",
            n = view.every_minutes
        )
    });
    if let Some(at) = view.state.refreshed {
        lines.push(trf!(
            "Actualizada {when} · {n} equipo(s)",
            when = when(at),
            n = view.state.hosts
        ));
    }
    if let Some(failure) = &view.state.failure {
        lines.push(failure_text(failure));
    }
    lines.join("\n")
}

/// Para una carpeta de inventario o una que ha generado: su menú. Devuelve
/// `false` si es una carpeta normal (y lleva el de siempre).
pub(super) fn folder_menu(
    ui: &mut egui::Ui,
    folder: &Folder,
    folders: &[(Uuid, String)],
    actions: &mut Vec<TreeAction>,
) -> bool {
    let generated = overview(ui).and_then(|o| o.generated.get(&folder.id).copied());
    if folder.inventory.is_none() && generated.is_none() {
        return false;
    }
    if folder.inventory.is_some() {
        if ui.button(tr("🔄 Actualizar ahora")).clicked() {
            actions.push(TreeAction::Inventory(Action::Refresh(folder.id)));
            ui.close();
        }
        if ui
            .button(tr("🗄 Fuente y actualización…"))
            .on_hover_text(tr("De dónde salen sus equipos y cada cuánto se actualiza"))
            .clicked()
        {
            actions.push(TreeAction::Inventory(Action::Edit(folder.id)));
            ui.close();
        }
        if ui
            .button(tr("✏ Editar carpeta…"))
            .on_hover_text(tr(
                "Su nombre y los valores para sus equipos: usuario, autenticación, saltos, color…",
            ))
            .clicked()
        {
            actions.push(TreeAction::RenameFolder(folder.id));
            ui.close();
        }
        ui.separator();
    } else if let Some(root) = generated {
        let name = overview(ui)
            .and_then(|o| o.roots.get(&root).map(|r| r.name.clone()))
            .unwrap_or_default();
        let name = mask::folder(&name);
        ui.weak(trf!("Grupo de la carpeta de inventario «{name}»", name));
        ui.separator();
    }
    super::connect_all_view::folder_entry(ui, folder, actions);
    if ui
        .button(tr("▶ Ejecutar una orden en sus equipos…"))
        .on_hover_text(tr(
            "Lanza la misma orden en todos sus equipos SSH y recoge lo que contesta cada uno",
        ))
        .clicked()
    {
        actions.push(TreeAction::RunOnFolder(folder.id));
        ui.close();
    }
    if ui
        .button(tr("📊 Panel de estado"))
        .on_hover_text(tr(
            "Vigila a la vez todos sus equipos SSH: conexión, CPU, memoria, disco y alertas",
        ))
        .clicked()
    {
        actions.push(TreeAction::Dashboard(folder.id));
        ui.close();
    }
    if folder.inventory.is_some() {
        super::move_menu(ui, folder.id, folders, actions);
        ui.separator();
        if ui.button(tr("🗑 Eliminar…")).clicked() {
            actions.push(TreeAction::Delete(folder.id));
            ui.close();
        }
    }
    true
}

/// En el menú de una carpeta normal (o del hueco libre del árbol): crear
/// dentro una de inventario.
pub(super) fn new_entry(ui: &mut egui::Ui, parent: Option<Uuid>, actions: &mut Vec<TreeAction>) {
    let label = if parent.is_some() {
        tr("🗄 Nueva subcarpeta de inventario…")
    } else {
        tr("🗄 Nueva carpeta de inventario…")
    };
    if ui
        .button(label)
        .on_hover_text(tr(
            "Sus equipos salen de Ansible, AWS, Azure, Google Cloud o Proxmox y se actualizan solos",
        ))
        .clicked()
    {
        actions.push(TreeAction::Inventory(Action::New(parent)));
        ui.close();
    }
}

/// El menú de un equipo generado: conectar, leer sus notas, duplicar y
/// favorito, pero no editar, mover ni borrar. Devuelve `false` si no es
/// generado.
pub(super) fn session_menu(ui: &mut egui::Ui, s: &Session, actions: &mut Vec<TreeAction>) -> bool {
    let Some(o) = overview(ui) else {
        return false;
    };
    let Some(root) = o.generated.get(&s.id) else {
        return false;
    };
    let name = o
        .roots
        .get(root)
        .map(|r| r.name.clone())
        .unwrap_or_default();
    let name = mask::folder(&name);
    ui.weak(trf!("🗄 De la carpeta de inventario «{name}»", name));
    ui.separator();
    if ui.button(tr("Conectar")).clicked() {
        actions.push(TreeAction::Connect(s.id));
        ui.close();
    }
    match s.protocol {
        Protocol::Ssh => {
            if ui.button(tr("📂 Abrir SFTP")).clicked() {
                actions.push(TreeAction::OpenAs(s.id, Protocol::Sftp));
                ui.close();
            }
        }
        Protocol::Rdp => {
            let (label, embedded) = if s.rdp.embedded {
                (tr("🖥 Abrir con el cliente externo"), false)
            } else {
                (tr("🖥 Abrir integrado en una pestaña"), true)
            };
            if ui.button(label).clicked() {
                actions.push(TreeAction::OpenRdp(s.id, embedded));
                ui.close();
            }
        }
        _ => {}
    }
    super::diagnostics_view::menu_entry(ui, s, actions);
    ui.separator();
    super::notes_view::menu_entry(ui, s, actions);
    if ui
        .button(tr("Duplicar"))
        .on_hover_text(tr(
            "La copia es tuya: va fuera de la carpeta de inventario y la puedes cambiar",
        ))
        .clicked()
    {
        actions.push(TreeAction::Duplicate(s.id));
        ui.close();
    }
    super::tags_view::favorite_entry(ui, s, actions);
    ui.separator();
    if ui
        .button(tr("🔄 Actualizar la carpeta de inventario"))
        .clicked()
    {
        actions.push(TreeAction::Inventory(Action::Refresh(*root)));
        ui.close();
    }
    ui.weak(tr("No se edita, mueve ni borra: lo manda la fuente."));
    true
}

/// El nombre de un equipo en el árbol: tenue si su máquina está parada.
pub(super) fn row_label(ui: &egui::Ui, id: Uuid, text: String) -> RichText {
    if overview(ui).is_some_and(|o| o.stopped.contains(&id)) {
        RichText::new(text).weak().italics()
    } else {
        RichText::new(text)
    }
}

/// Línea de más para lo que sale al pasar el ratón por un equipo generado.
pub(super) fn hover_state(ui: &egui::Ui, id: Uuid) -> String {
    let Some(o) = overview(ui) else {
        return String::new();
    };
    let Some(root) = o.generated.get(&id) else {
        return String::new();
    };
    let name = o
        .roots
        .get(root)
        .map(|r| r.name.as_str())
        .unwrap_or_default();
    let name = mask::folder(name);
    let mut out = format!("\n{}", trf!("De la carpeta de inventario «{name}»", name));
    if o.stopped.contains(&id) {
        out.push_str(&format!("\n{}", tr("Parada, según la fuente")));
    }
    out
}

// ----------------------------------------------------------------------
// Ventana de la definición
// ----------------------------------------------------------------------

enum WindowResult {
    Open,
    Close,
    Save,
    Refresh,
    FolderValues,
}

/// Lo que se escribe en la ventana, antes de guardarlo.
pub(super) struct InventoryWindow {
    /// Carpeta que se edita; `None` si es nueva.
    id: Option<Uuid>,
    parent: Option<Uuid>,
    name: String,
    /// El usuario de sus equipos: el de los valores de la carpeta.
    username: String,
    definition: Inventory,
    auto: bool,
    minutes: u32,
    error: Option<String>,
    focused: bool,
    /// Se acaba de guardar (se dice).
    saved: bool,
}

impl InventoryWindow {
    fn new(parent: Option<Uuid>) -> Self {
        Self {
            id: None,
            parent,
            name: String::new(),
            username: String::new(),
            definition: Inventory::default(),
            auto: true,
            minutes: 30,
            error: None,
            focused: false,
            saved: false,
        }
    }

    fn edit(folder: &Folder) -> Option<Self> {
        let definition = (**folder.inventory.as_ref()?).clone();
        Some(Self {
            id: Some(folder.id),
            parent: None,
            name: folder.name.clone(),
            username: folder.defaults.username.clone(),
            auto: definition.every_minutes > 0,
            minutes: if definition.every_minutes > 0 {
                definition.every_minutes
            } else {
                30
            },
            definition,
            error: None,
            focused: true,
            saved: false,
        })
    }

    /// La definición tal como queda con lo escrito.
    fn current(&self) -> Inventory {
        let mut definition = self.definition.clone();
        definition.every_minutes = if self.auto {
            self.minutes.clamp(1, inventory::MAX_MINUTES)
        } else {
            0
        };
        definition.sanitize();
        definition
    }

    /// Guarda la carpeta. Devuelve su identificador y si hay que volver a
    /// preguntar a la fuente.
    fn commit(&mut self, tree: &mut crate::model::Tree) -> Result<(Uuid, bool), String> {
        let name = inventory::line(&self.name, 120);
        if name.is_empty() {
            return Err(tr("La carpeta necesita un nombre").into());
        }
        let definition = self.current();
        match definition.kind {
            SourceKind::Ansible if definition.path.trim().is_empty() => {
                return Err(tr("Indica el fichero o el directorio del inventario").into());
            }
            SourceKind::Proxmox => match definition.node.and_then(|n| tree.session(n)) {
                Some(node) if node.protocol.is_ssh() => {}
                _ => return Err(tr("Elige el nodo Proxmox: un equipo SSH del árbol").into()),
            },
            SourceKind::Aws | SourceKind::Azure | SourceKind::Gcloud => {
                inventory::cloud::command(&definition)?;
            }
            _ => {}
        }
        let id = match self.id {
            Some(id) => id,
            None => tree.add_folder(self.parent, &name),
        };
        let Some(Node::Folder(folder)) = tree.find_mut(id) else {
            return Err(tr("La carpeta ya no existe").into());
        };
        let changed = folder
            .inventory
            .as_ref()
            .is_none_or(|old| old.source_digest() != definition.source_digest());
        folder.name = name;
        folder.defaults.username = inventory::line(&self.username, 120);
        folder.inventory = Some(Box::new(definition));
        Ok((id, changed))
    }

    fn show(&mut self, ctx: &egui::Context, tree: &Tree, view: Option<&RootView>) -> WindowResult {
        let mut result = WindowResult::Open;
        let mut open = true;
        let title = if self.id.is_some() {
            tr("Carpeta de inventario")
        } else {
            tr("Nueva carpeta de inventario")
        };
        egui::Window::new(title)
            .id(egui::Id::unique("inventory_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([260.0, 70.0])
            .show(ctx, |ui| {
                ui.set_width(560.0);
                let max = (ctx.content_rect().height() - 220.0).max(200.0);
                egui::ScrollArea::vertical()
                    .id_salt("inventory_scroll")
                    .max_height(max)
                    .show(ui, |ui| self.form(ui, tree, view));
                if let Some(error) = &self.error {
                    ui.colored_label(error_color(), mask::message(error));
                } else if self.saved {
                    ui.weak(tr("Guardada."));
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    let label = if self.id.is_some() {
                        tr("Guardar")
                    } else {
                        tr("Crear y actualizar")
                    };
                    if ui.button(label).clicked() {
                        result = WindowResult::Save;
                    }
                    if self.id.is_some() {
                        let busy = view.is_some_and(|v| v.refreshing);
                        if ui
                            .add_enabled(!busy, egui::Button::new(tr("🔄 Actualizar ahora")))
                            .clicked()
                        {
                            result = WindowResult::Refresh;
                        }
                        if ui
                            .button(tr("Valores para sus equipos…"))
                            .on_hover_text(tr(
                                "Usuario, autenticación, saltos, color… que se aplican a sus \
                                 equipos, como en cualquier carpeta",
                            ))
                            .clicked()
                        {
                            result = WindowResult::FolderValues;
                        }
                    }
                    if ui.button(tr("Cerrar")).clicked() {
                        result = WindowResult::Close;
                    }
                });
            });
        if !open {
            result = WindowResult::Close;
        }
        if !matches!(result, WindowResult::Open | WindowResult::Save) {
            self.saved = false;
        }
        result
    }

    fn form(&mut self, ui: &mut egui::Ui, tree: &Tree, view: Option<&RootView>) {
        const WIDTH: f32 = 360.0;
        egui::Grid::new("inventory_grid")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                ui.label(tr("Nombre"));
                let name = ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .hint_text(tr("p. ej. AWS producción"))
                        .desired_width(WIDTH),
                );
                if !self.focused {
                    name.request_focus();
                    self.focused = true;
                }
                ui.end_row();

                ui.label(tr("Fuente"));
                egui::ComboBox::from_id_salt("inventory_kind")
                    .selected_text(tr(self.definition.kind.label()))
                    .width(WIDTH)
                    .show_ui(ui, |ui| {
                        for kind in SourceKind::ALL {
                            ui.selectable_value(&mut self.definition.kind, kind, tr(kind.label()));
                        }
                    });
                ui.end_row();

                let d = &mut self.definition;
                match d.kind {
                    SourceKind::Ansible => {
                        ui.label(tr("Inventario"));
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut d.path)
                                    .hint_text(tr("fichero INI o YAML, o un directorio"))
                                    .desired_width(WIDTH - 64.0),
                            );
                            if ui
                                .button("📄")
                                .on_hover_text(tr("Elegir un fichero"))
                                .clicked()
                                && let Some(path) = rfd::FileDialog::new()
                                    .set_title(tr("Inventario de Ansible"))
                                    .pick_file()
                            {
                                d.path = path.display().to_string();
                            }
                            if ui
                                .button("📁")
                                .on_hover_text(tr("Elegir un directorio"))
                                .clicked()
                                && let Some(path) = rfd::FileDialog::new()
                                    .set_title(tr("Inventario de Ansible"))
                                    .pick_folder()
                            {
                                d.path = path.display().to_string();
                            }
                        });
                        ui.end_row();
                        ui.label("");
                        ui.checkbox(
                            &mut d.use_ansible,
                            tr("Leerlo con ansible-inventory (también group_vars y host_vars)"),
                        );
                        ui.end_row();
                    }
                    SourceKind::Aws => {
                        ui.label(tr("Perfil"));
                        ui.add(
                            egui::TextEdit::singleline(&mut d.profile)
                                .hint_text(tr("el de siempre"))
                                .desired_width(WIDTH),
                        );
                        ui.end_row();
                        ui.label(tr("Región"));
                        ui.add(
                            egui::TextEdit::singleline(&mut d.region)
                                .hint_text(tr("la del perfil (p. ej. eu-west-1)"))
                                .desired_width(WIDTH),
                        );
                        ui.end_row();
                    }
                    SourceKind::Azure => {
                        ui.label(tr("Suscripción"));
                        ui.add(
                            egui::TextEdit::singleline(&mut d.subscription)
                                .hint_text(tr("la activa"))
                                .desired_width(WIDTH),
                        );
                        ui.end_row();
                        ui.label(tr("Grupo de recursos"));
                        ui.add(
                            egui::TextEdit::singleline(&mut d.resource_group)
                                .hint_text(tr("todos"))
                                .desired_width(WIDTH),
                        );
                        ui.end_row();
                    }
                    SourceKind::Gcloud => {
                        ui.label(tr("Proyecto"));
                        ui.add(
                            egui::TextEdit::singleline(&mut d.project)
                                .hint_text(tr("el configurado"))
                                .desired_width(WIDTH),
                        );
                        ui.end_row();
                    }
                    SourceKind::Proxmox => {
                        ui.label(tr("Nodo Proxmox"));
                        let text = host_combo::label(tree, d.node, has_ssh)
                            .unwrap_or_else(|| tr("(elige un equipo SSH del árbol)").to_string());
                        let picked = HostCombo::new("inventory_node", WIDTH, text)
                            .current(d.node.as_ref())
                            .empty(tr("No hay equipos SSH en el árbol"))
                            .show(ui, || host_combo::hosts(tree, has_ssh));
                        d.node = picked.or(d.node);
                        ui.end_row();
                        ui.label("");
                        ui.checkbox(
                            &mut d.guest_agent,
                            tr("Pedir su dirección al agente invitado de cada máquina"),
                        )
                        .on_hover_text(tr(
                            "Si no lo tiene (o está apagada), su nombre hace de dirección",
                        ));
                        ui.end_row();
                    }
                }
                if d.kind.is_cloud() {
                    ui.label(tr("Dirección"));
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut d.address, AddressChoice::Public, tr("pública"));
                        ui.radio_value(&mut d.address, AddressChoice::Private, tr("privada"));
                    })
                    .response
                    .on_hover_text(tr("Si una máquina no tiene esa, se usa la otra"));
                    ui.end_row();
                }
                if d.kind.has_state() {
                    ui.label(tr("Las paradas"));
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut d.stopped, StoppedChoice::Dimmed, tr("se ven tenues"));
                        ui.radio_value(&mut d.stopped, StoppedChoice::Hidden, tr("no se enseñan"));
                    });
                    ui.end_row();
                }

                ui.label(tr("Usuario"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.username)
                        .hint_text(if d.kind == SourceKind::Ansible {
                            tr("el de cada equipo (ansible_user)")
                        } else {
                            tr("p. ej. ec2-user, ubuntu, azureuser")
                        })
                        .desired_width(WIDTH),
                )
                .on_hover_text(tr(
                    "Para sus equipos que no traigan el suyo. Es el de «Valores para sus \
                     equipos…», donde también se eligen la clave y los saltos.",
                ));
                ui.end_row();

                ui.label(tr("Actualizar"));
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.auto, false, tr("a mano"));
                    ui.radio_value(&mut self.auto, true, tr("cada"));
                    ui.add_enabled(
                        self.auto,
                        Number::new(&mut self.minutes).range(1..=inventory::MAX_MINUTES),
                    );
                    ui.label(tr("minutos, mientras la aplicación esté abierta"));
                });
                ui.end_row();
            });
        ui.add_space(4.0);
        let definition = self.current();
        let command = inventory::describe_command(&definition);
        if command.is_empty() {
            ui.weak(tr(
                "El fichero se lee directamente: no hace falta Ansible y no se ejecuta nada.",
            ));
        } else {
            ui.weak(tr("Orden que se lanza:"));
            let command = RichText::new(mask::foreign(&command)).monospace();
            ui.add(egui::Label::new(command).wrap());
        }
        ui.add(
            egui::Label::new(
                RichText::new(match definition.kind {
                    SourceKind::Ansible => tr(
                        "Los grupos pasan a ser subcarpetas y etiquetas; de sus variables se \
                         usan ansible_host, ansible_port, ansible_user y \
                         ansible_ssh_private_key_file. Nada del inventario se ejecuta.",
                    ),
                    SourceKind::Proxmox => {
                        tr("Se pregunta por SSH al nodo elegido, con su usuario y su \
                         autenticación. Hace falta un usuario que pueda leer el clúster.")
                    }
                    _ => tr(
                        "Usa la herramienta oficial, ya instalada y con la sesión iniciada en \
                         este equipo: GodRemote no guarda credenciales de la nube. Sus \
                         etiquetas pasan a ser etiquetas de los equipos.",
                    ),
                })
                .weak(),
            )
            .wrap(),
        );
        ui.weak(tr(
            "Sus equipos son de solo lectura (se pueden duplicar). El usuario, la clave, los \
             saltos o el color de todos ellos se ponen en «Valores para sus equipos…».",
        ));
        let Some(view) = view else {
            return;
        };
        ui.separator();
        ui.strong(tr("Última actualización"));
        if view.refreshing {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(12.0));
                ui.label(tr("Actualizando…"));
            });
        }
        match view.state.refreshed {
            Some(at) => {
                ui.label(trf!(
                    "Actualizada {when} · {n} equipo(s)",
                    when = when(at),
                    n = view.state.hosts
                ));
            }
            None => {
                ui.weak(tr("Sin actualizar todavía"));
            }
        }
        if view.state.dropped > 0 {
            ui.colored_label(
                warn_color(),
                trf!(
                    "{n} equipo(s) se han dejado fuera: sin una dirección válida, repetidos o de más",
                    n = view.state.dropped
                ),
            );
        }
        if view.state.unresolved_jumps > 0 {
            ui.colored_label(
                warn_color(),
                trf!(
                    "{n} salto(s) del inventario no se han podido usar (solo se entienden \
                     «-o ProxyJump=equipo» y «-J equipo», con ese equipo en el inventario): \
                     ponlos en los valores de la carpeta",
                    n = view.state.unresolved_jumps
                ),
            );
        }
        if let Some(failure) = &view.state.failure {
            ui.colored_label(error_color(), format!("⚠ {}", failure.summary()));
            if let Some(hint) = failure.hint() {
                ui.label(hint);
            }
            // (Véase `failure_text`.)
            if !failure.command.is_empty() && !mask::on() {
                ui.label(trf!("Orden: {command}", command = failure.command));
            }
            if !failure.detail.is_empty() && !mask::on() {
                egui::ScrollArea::vertical()
                    .id_salt("inventory_failure")
                    .max_height(140.0)
                    .show(ui, |ui| {
                        let mut detail = failure.detail.clone();
                        ui.add(
                            egui::TextEdit::multiline(&mut detail)
                                .font(egui::TextStyle::Monospace)
                                .desired_width(f32::INFINITY)
                                .interactive(true),
                        );
                    });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::host_combo::tests::{Screen, id_of, rows, sample};

    #[test]
    fn the_proxmox_node_is_an_ssh_host_of_the_tree() {
        crate::mask::plain_mode(|| {
            let mut window = InventoryWindow::new(None);
            window.definition.kind = SourceKind::Proxmox;
            window.definition.node = Some(Uuid::new_v4());
            let mut screen = Screen::new((window, Tree::default()), |(window, tree), ui| {
                window.show(ui.ctx(), tree, None);
            });
            let nobody = "(elige un equipo SSH del árbol)";
            screen.click(nobody);
            assert!(screen.sees("No hay equipos SSH en el árbol"));
            screen.key(egui::Key::Escape);

            let tree = sample();
            screen.state.1 = tree.clone();
            screen.click(nobody);
            let all = ["tienda", "mostrador", "correo", "bastión", "ficheros"];
            assert_eq!(rows(&screen, &tree), all);
            screen.write("acme #bbdd");
            screen.key(egui::Key::Enter);
            let chosen = screen.state.0.definition.node;
            assert_eq!(chosen, Some(id_of(&tree, "tienda")));
            assert!(screen.sees("tienda (despliegue@192.168.7.5:22)"));
        });
    }

    /// No se editan, y lo que la fuente apunta en sus notas (el grupo de
    /// recursos, la zona…) no había dónde leerlo.
    #[test]
    fn the_notes_of_a_generated_host_can_be_read() {
        crate::mask::plain_mode(|| {
            let folder = Uuid::new_v4();
            let mut host = Session {
                id: crate::inventory::session_id(folder, "i-1"),
                name: "web-1".into(),
                notes: "AWS EC2 · i-1".into(),
                ..Default::default()
            };
            let overview = Overview {
                generated: HashMap::from([(host.id, folder)]),
                ..Default::default()
            };
            let overview = Arc::new(overview);
            let menu = |host: Session| {
                let overview = overview.clone();
                Screen::new((host, vec![]), move |(host, actions), ui| {
                    ui.data_mut(|data| data.insert_temp(overview_id(), overview.clone()));
                    assert!(session_menu(ui, host, actions));
                })
            };
            let mut screen = menu(host.clone());
            assert!(screen.sees("De la carpeta de inventario") && !screen.sees("Editar"));
            screen.click("📃 Ver notas");
            let asked = &screen.state.1[..];
            assert!(matches!(asked, [TreeAction::Notes(id)] if *id == host.id));

            host.notes.clear();
            assert!(!menu(host).sees("Ver notas"));
        });
    }
}
