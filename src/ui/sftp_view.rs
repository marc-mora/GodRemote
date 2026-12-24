//! Explorador SFTP de dos paneles con cola de transferencias. A la derecha,
//! el servidor de la pestaña; a la izquierda, este equipo u otro servidor
//! (véase [`panes`]).

mod bookmarks;
mod compare;
mod drop;
mod edited;
mod files;
mod ftp;
mod here;
mod issues;
mod outage;
mod panes;
mod select;
mod sudo;

use drop::DropSpot;
use edited::Edited;
pub use edited::Unsent;
pub use files::FileRef;
use here::Here;
use issues::Issues;
pub use panes::PaneHost;
pub(in crate::ui) use panes::Place;
use panes::{HostPicker, LeftHost, PaneDrag, RemotePane};
use select::{Mods, Selection};

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};

use egui::RichText;

use super::util::{format_size, format_time, path_field};
use super::{chrome, modal};
use crate::i18n::tr;
use crate::mask;
use crate::sftp::bookmarks::Bookmark;
use crate::sftp::{
    Conflict, ConflictAnswer, ConflictChoice, ConflictMemory, Features, OnConflict, SftpClient,
    SftpCmd, SftpEvent, SyncItem, SyncMode, SyncOp, SyncScan, SyncState, SyncSummary,
    TransferStats, join_remote, mode_octal, mode_text, parent_remote, parse_mode, plan_sync,
};
use crate::{mark, trf};

#[derive(Debug, Clone, PartialEq)]
pub enum SftpState {
    Connecting(String),
    Ready,
    Closed(Option<String>),
}

#[derive(Clone)]
struct LocalEntry {
    name: String,
    is_dir: bool,
    size: u64,
    mtime: Option<i64>,
}

enum TransferState {
    Running,
    Done(TransferStats),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
enum TransferKind {
    Upload,
    Download,
    Sync,
    /// Del servidor de la derecha al de la izquierda.
    ToLeft,
    /// Del servidor de la izquierda al de la derecha.
    ToRight,
}

struct TransferRow {
    id: u64,
    kind: TransferKind,
    label: String,
    done: u64,
    total: u64,
    current: String,
    state: TransferState,
    /// Lote al que pertenece (véase [`Batch`]).
    batch: u64,
    /// Ficheros que no se han podido copiar, con el motivo.
    issues: Vec<(String, String)>,
    /// Panel cuya conexión la hace (y a la que se pide cancelarla).
    runner: Place,
    /// Las dos rutas de una subida o una descarga, para poder repetirla.
    item: Option<(PathBuf, String)>,
}

impl TransferRow {
    /// Los fallos de esta transferencia, para enseñarlos.
    fn failures(&self, stats: &TransferStats) -> Issues {
        if stats.failed == 0 {
            return Issues::default();
        }
        Issues::new(
            tr("No se han podido copiar:").to_string(),
            self.issues.clone(),
            stats.failed,
        )
    }

    fn new(id: u64, kind: TransferKind, label: String, batch: u64) -> Self {
        Self {
            id,
            kind,
            label,
            done: 0,
            total: 0,
            current: String::new(),
            state: TransferState::Running,
            batch,
            issues: vec![],
            runner: Place::Right,
            item: None,
        }
    }
}

/// Lotes que se le cuentan al panel de actividad, como mucho (véase
/// [`SftpView::transfer_groups`]).
const MAX_ACTIVITY_GROUPS: usize = 60;

/// Con menos sitio, la ruta de una carpeta no se puede leer: va en su propia
/// fila, debajo de los botones.
const PATH_WIDTH: f32 = 200.0;

/// El emoji de la dirección de una transferencia (el mismo de su cola).
fn kind_icon(kind: TransferKind) -> &'static str {
    match kind {
        TransferKind::Upload => "⬆",
        TransferKind::Download => "⬇",
        TransferKind::Sync => "⟳",
        TransferKind::ToLeft => "⬅",
        TransferKind::ToRight => "➡",
    }
}

/// Las transferencias de un lote, juntas: lo que el panel de actividad
/// enseña en una fila (véase [`SftpView::transfer_groups`]).
pub struct TransferGroup {
    /// El lote: identifica la fila de un fotograma al siguiente.
    pub batch: u64,
    /// Emoji de la dirección.
    pub icon: &'static str,
    /// Nombre de la primera (si el lote es de una sola, es el suyo).
    pub label: String,
    /// Cuántas transferencias agrupa.
    pub files: usize,
    pub done: u64,
    pub total: u64,
    /// Fichero por el que va la primera que sigue en marcha.
    pub current: String,
    /// Las que siguen en marcha, para poder pararlas.
    pub running: Vec<u64>,
    /// Si alguna falló del todo, su motivo.
    pub error: Option<String>,
    /// Ficheros sueltos que no se pudieron copiar (la copia siguió).
    pub failed_files: u32,
}

/// Transferencias lanzadas de una vez (una selección, varios ficheros
/// soltados…): para el usuario son una sola, así que comparten las
/// respuestas «aplicar a todos».
#[derive(Default)]
struct Batch {
    size: usize,
    memory: ConflictMemory,
}

/// Lo que se va a transferir: ruta local, ruta remota y nombre a mostrar.
type TransferItem = (PathBuf, String, String);

/// Comparación de las dos carpetas y plan para sincronizarlas.
struct SyncDialog {
    /// Identificador de la comparación: para cancelarla y reconocer su
    /// resultado.
    id: u64,
    local: PathBuf,
    remote: String,
    /// Carpeta que se está recorriendo.
    current: String,
    scan: Option<SyncScan>,
    error: Option<String>,
    mode: SyncMode,
    delete: bool,
    plan: Vec<SyncItem>,
    summary: SyncSummary,
    /// Ficheros y carpetas que sobran en el destino: lo que borraría la
    /// casilla.
    extra: (u32, u32),
    /// Elementos del plan que se enseñan en la lista (los iguales no).
    listed: Vec<usize>,
}

impl SyncDialog {
    fn replan(&mut self) {
        let Some(scan) = &self.scan else {
            return;
        };
        self.delete &= self.mode != SyncMode::Both;
        self.plan = plan_sync(scan, self.mode, self.delete);
        self.summary = SyncSummary::of(&self.plan);
        let with_delete = SyncSummary::of(&plan_sync(scan, self.mode, true));
        self.extra = (with_delete.delete_files, with_delete.delete_dirs);
        self.listed = (0..self.plan.len())
            .filter(|&i| {
                let item = &self.plan[i];
                match item.state {
                    SyncState::Equal => false,
                    // Las carpetas, solo si se hace algo con ellas o hay
                    // que explicar por qué no.
                    _ if item.is_dir => item.op != SyncOp::None || item.state == SyncState::Ignored,
                    _ => true,
                }
            })
            .collect();
    }
}

enum Dialog {
    Mkdir {
        place: Place,
        name: String,
        focused: bool,
    },
    Rename {
        place: Place,
        old: String,
        name: String,
        focused: bool,
    },
    ConfirmDelete {
        place: Place,
        names: Vec<(String, bool)>,
    },
    Permissions {
        place: Place,
        name: String,
        /// Carpeta de verdad (no un enlace): se puede aplicar al contenido.
        is_dir: bool,
        /// Se conocen los permisos actuales.
        known: bool,
        mode: u32,
        /// El valor tal como está escrito (puede no ser válido aún).
        text: String,
        recursive: bool,
    },
    Sync(Box<SyncDialog>),
    /// Qué enseña el panel izquierdo: este equipo u otro servidor.
    Hosts(Box<HostPicker>),
    /// Marcar la carpeta que se está viendo, o cambiar el nombre de un
    /// marcador.
    Bookmark {
        place: Place,
        path: String,
        name: String,
        /// Ya estaba marcada: se puede quitar.
        existing: bool,
        focused: bool,
    },
}

impl Dialog {
    /// El panel cuya conexión hace falta para lo que pide.
    fn place(&self) -> Option<Place> {
        match self {
            Dialog::Mkdir { place, .. }
            | Dialog::Rename { place, .. }
            | Dialog::ConfirmDelete { place, .. }
            | Dialog::Permissions { place, .. } => Some(*place),
            Dialog::Sync(_) => Some(Place::Right),
            Dialog::Hosts(_) | Dialog::Bookmark { .. } => None,
        }
    }

    /// Es sobre lo que hay en la carpeta que ve ese panel (de la que solo
    /// sabe los nombres).
    fn is_about_folder(&self, place: Place) -> bool {
        !matches!(self, Dialog::Sync(_)) && self.place() == Some(place)
    }
}

/// Marcadores de las carpetas de los paneles. Los pone y los recoge la
/// aplicación: los de un servidor son de su equipo (van en el árbol) y los
/// locales, de esta máquina (van en sus ajustes).
#[derive(Debug, Default)]
pub struct Bookmarks {
    pub remote: Vec<Bookmark>,
    pub local: Vec<Bookmark>,
    /// Los del servidor del panel izquierdo, si enseña uno.
    pub left: Vec<Bookmark>,
    /// Por qué no se pueden cambiar los del servidor (no es un equipo del
    /// árbol, es de una carpeta compartida…); `None` si se puede.
    pub remote_locked: Option<String>,
    pub left_locked: Option<String>,
    /// La vista los ha cambiado: la aplicación los guarda.
    pub remote_changed: bool,
    pub local_changed: bool,
    pub left_changed: bool,
}

/// Lo que la vista pide a la aplicación (que es quien conoce el árbol de
/// equipos y sabe conectar).
#[derive(Debug, Default)]
pub struct Requests {
    /// Se ha abierto el selector del panel izquierdo: la aplicación le da
    /// los equipos con [`SftpView::offer_hosts`].
    pub left_hosts: bool,
    /// Enseñar a la izquierda este equipo guardado: la aplicación abre la
    /// conexión y la pone con [`SftpView::attach_left`].
    pub open_left: Option<uuid::Uuid>,
    /// Ha cambiado lo que enseña el panel izquierdo (el título de la
    /// pestaña también).
    pub title_changed: bool,
    /// FTP sin cifrar: se ha pedido no volver a avisar para este equipo (el
    /// de la pestaña, o el del panel izquierdo).
    pub plain_ok: bool,
    pub left_plain_ok: bool,
    /// Fichero que se ha pedido seguir («📜 Seguir»): la aplicación abre su
    /// ventana (véase [`files`]).
    pub follow: Option<FileRef>,
    /// Fichero que se ha pedido vigilar («👁 Vigilar los cambios»): la
    /// aplicación lo añade a los vigilados (véase [`files`]).
    pub watch: Option<FileRef>,
    /// Dos ficheros que se han pedido comparar, el del panel izquierdo y el
    /// del derecho.
    pub compare: Option<(FileRef, FileRef)>,
    /// Volver a conectar la pestaña, que se ha quedado sin conexión (la del
    /// panel izquierdo se pide con `open_left`).
    pub reconnect: bool,
    /// Buscar por qué no conecta, a partir de este error.
    pub diagnose: Option<String>,
    /// Carpeta de un servidor en la que se ha pedido una consola («💻 Abrir
    /// terminal aquí»), con la conexión de su panel (véase [`here`]).
    pub console: Option<here::ConsoleHere>,
}

/// Acción diferida al cerrar un diálogo.
type AfterDialog = Box<dyn FnOnce(&mut SftpView)>;

/// El aviso de la barra de abajo: su texto y, si algo ha fallado, el motivo
/// de cada fichero (véase [`issues`]).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Notice {
    text: String,
    is_error: bool,
    issues: Issues,
}

impl Notice {
    fn new(text: String, is_error: bool) -> Self {
        Self {
            text,
            is_error,
            issues: Issues::default(),
        }
    }
}

pub struct SftpView {
    /// El panel de la derecha: el servidor de la pestaña.
    remote: RemotePane,
    /// Estado de la conexión de la pestaña.
    pub state: SftpState,
    /// El panel de la izquierda, si enseña otro servidor (si no, este
    /// equipo).
    left: Option<Box<LeftHost>>,
    /// Equipos para elegir en el panel izquierdo (los da la aplicación).
    hosts: Option<Vec<PaneHost>>,
    /// Cómo se llama el servidor de la pestaña y su destino (los pone la
    /// aplicación).
    pub host: String,
    pub host_detail: String,
    /// Equipo guardado de la pestaña (lo pone la aplicación). Sirve para
    /// saber si el panel izquierdo enseña el mismo servidor, y entonces no
    /// dejar copiar una carpeta dentro de sí misma.
    pub right_session: Option<uuid::Uuid>,
    local_path: PathBuf,
    local_edit: String,
    local_entries: Vec<LocalEntry>,
    local_sel: Selection,
    local_error: Option<String>,
    transfers: Vec<TransferRow>,
    batches: HashMap<u64, Batch>,
    next_id: u64,
    dialog: Option<Dialog>,
    /// Transferencias que esperan a saber qué hacer con un destino que ya
    /// existe; se pregunta por la primera.
    conflicts: VecDeque<Conflict>,
    /// Casilla «hacer lo mismo con los demás» de esa pregunta.
    conflict_all: bool,
    message: Option<Notice>,
    /// Fallos de una operación a la vista en su ventana.
    issues: Option<Issues>,
    /// Eliminaciones de varios elementos en marcha, con los fallos que van
    /// llegando.
    removals: HashMap<u64, Vec<(String, String)>>,
    show_hidden: bool,
    pub secrets_to_save: Vec<(String, String)>,
    /// Ficheros remotos abiertos en un editor local.
    edited: Vec<Edited>,
    last_edit_check: std::time::Instant,
    /// Cómo se recuerda la carpeta de este equipo que se ve (`None` si es la
    /// personal), y a cuál se está volviendo.
    local_kept: Option<String>,
    local_return: Option<outage::LocalReturn>,
    /// Intentos de reconexión que se hacen, como mucho (los de los ajustes).
    pub(in crate::ui) max_attempts: u32,
    /// Ha pasado algo que conviene mirar.
    activity: bool,
    /// Orden del editor (vacía = el programa asociado en el sistema). La
    /// fija la aplicación a partir de los ajustes.
    pub editor: String,
    /// La vista se abrió desde un terminal y puede seguir su carpeta.
    pub linked: bool,
    /// Ir a la carpeta en la que esté el terminal.
    pub follow: bool,
    /// Última carpeta del terminal a la que se ha ido, y de qué shell suya.
    followed: Option<String>,
    followed_shell: u32,
    /// La shell que tiene ahora ese terminal (véase
    /// `TerminalView::shell_number`).
    pub(in crate::ui) terminal_shell: u32,
    /// Fichero remoto que se ha pedido abrir en el editor integrado («📝
    /// Editar aquí»): lo recoge la aplicación, que es quien abre la pestaña.
    pub edit_here: Option<String>,
    pub bookmarks: Bookmarks,
    pub requests: Requests,
    /// Comparación de carpetas a la vista, en lugar de los dos paneles.
    compare: Option<Box<compare::CompareView>>,
    /// Orden y filtro de cada lista (este equipo, el servidor de la
    /// izquierda y el de la derecha).
    views: [ListView; 3],
    /// Panel en el que se está trabajando: el último que se pulsó. `Ctrl+A`
    /// y Escape van a su lista.
    focus: Place,
    /// Teclas de este fotograma para la lista con el foco.
    keys: Keys,
    /// Carpeta a la que iría lo que se está arrastrando de un panel al
    /// otro: el nombre de la carpeta que hay bajo el puntero o, si no hay
    /// ninguna, la ruta que ve el panel. Se calcula cada fotograma y se
    /// enseña junto al puntero.
    drop_dest: Option<String>,
}

fn read_local(path: &Path) -> std::io::Result<Vec<LocalEntry>> {
    let mut out = vec![];
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        // `metadata` sigue enlaces: un enlace a carpeta se navega como carpeta.
        let meta = std::fs::metadata(entry.path()).or_else(|_| entry.metadata());
        let (is_dir, size, mtime) = match meta {
            Ok(m) => (
                m.is_dir(),
                m.len(),
                m.modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64),
            ),
            Err(_) => (false, 0, None),
        };
        out.push(LocalEntry {
            name: entry.file_name().to_string_lossy().to_string(),
            is_dir,
            size,
            mtime,
        });
    }
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

/// Orden elegida en el menú contextual de una entrada.
#[derive(Clone, Copy, PartialEq)]
enum MenuCmd {
    /// Pasar la selección al otro panel (subir, descargar o copiar).
    Transfer,
    /// Seguir el fichero en la ventana de «📜 Seguir».
    Follow,
    /// Vigilar los cambios del fichero (véase `crate::sftp::watch`).
    Watch,
    /// Comparar el fichero con el del otro panel.
    CompareFile,
    Edit,
    /// Abrir en el editor integrado, en una pestaña.
    EditHere,
    /// Copiar la selección a otro servidor: abre el selector del panel
    /// izquierdo.
    CopyToServer,
    Rename,
    Permissions,
    Delete,
}

/// Resultado de pintar una lista de ficheros.
#[derive(Default)]
struct ListAction {
    /// Doble clic sobre (nombre, es_carpeta).
    activated: Option<(String, bool)>,
    /// Orden del menú contextual sobre la entrada con ese nombre.
    menu: Option<(String, MenuCmd)>,
    /// «Abrir terminal aquí» o «Copiar la ruta», en ese menú o en el del
    /// hueco (véase [`here`]).
    here: Option<Here>,
    /// Se ha pulsado o arrastrado en la lista: es la que manda ahora para
    /// `Ctrl+A` y Escape.
    touched: bool,
    /// Entrada de la lista sobre la que se está arrastrando algo del otro
    /// panel, si es una carpeta: lo que se suelte irá dentro de ella.
    drop: DropSpot,
}

/// Teclas que llegan a la lista del panel en el que se está trabajando.
#[derive(Default, Clone, Copy)]
struct Keys {
    /// `Ctrl+A`: marcar todo lo que se ve.
    all: bool,
    /// Escape: desmarcar.
    none: bool,
}

/// Lo que ofrece el menú contextual de una lista.
struct ListMenu {
    /// Pasar la selección al otro panel, con su texto («Subir ➡»…).
    transfer: Option<String>,
    /// Lo que admite el servidor; `None` en la lista de este equipo.
    remote: Option<Features>,
    /// Editar los ficheros (solo en el servidor de la pestaña).
    edit: bool,
    /// «🔀 Copiar a otro servidor…».
    other_server: bool,
    /// «📜 Seguir» y «🔍 Comparar con el otro panel…»: hace falta SSH (en
    /// FTP no se puede) o ser este equipo.
    follow: bool,
    /// Sin conexión: se enseña lo último que se vio, en gris y sin que se
    /// pueda tocar.
    frozen: bool,
}

/// Por qué columna se ordena una lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SortBy {
    #[default]
    Name,
    Size,
    Date,
}

/// Orden y filtro de la lista de un panel.
#[derive(Debug, Clone, Default)]
struct ListView {
    filter: String,
    sort: SortBy,
    descending: bool,
}

/// Cabecera de una lista: la columna por la que se ordena (pulsarla otra
/// vez da la vuelta al orden) y el filtro por nombre.
fn list_header(ui: &mut egui::Ui, view: &mut ListView) {
    ui.horizontal(|ui| {
        for (by, label) in [
            (SortBy::Name, tr("Nombre")),
            (SortBy::Size, tr("Tamaño")),
            (SortBy::Date, tr("Fecha")),
        ] {
            let active = view.sort == by;
            let text = match (active, view.descending) {
                (false, _) => label.to_string(),
                (true, false) => format!("{label} ⬆"),
                (true, true) => format!("{label} ⬇"),
            };
            if ui
                .selectable_label(active, text)
                .on_hover_text(tr("Ordenar por esta columna; otra vez, al revés"))
                .clicked()
            {
                if active {
                    view.descending = !view.descending;
                } else {
                    view.sort = by;
                    view.descending = false;
                }
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !view.filter.is_empty()
                && ui
                    .small_button("×")
                    .on_hover_text(tr("Quitar el filtro"))
                    .clicked()
            {
                view.filter.clear();
            }
            ui.add(
                egui::TextEdit::singleline(&mut view.filter)
                    .hint_text(tr("Filtrar por nombre…"))
                    .desired_width(ui.available_width().min(160.0)),
            );
        });
    });
}

/// Deja en la lista lo que pasa el filtro, en su orden (las carpetas,
/// siempre primero). Lo seleccionado que no se ve deja de estarlo: una
/// transferencia no debe llevarse lo que no está a la vista.
fn arrange(rows: &mut Vec<Row<'_>>, view: &ListView, selection: &mut Selection) {
    let needle = crate::palette::normalize(view.filter.trim());
    if !needle.is_empty() {
        rows.retain(|row| crate::palette::normalize(row.name).contains(&needle));
        let shown: BTreeSet<&str> = rows.iter().map(|row| row.name).collect();
        selection.retain(|name| shown.contains(name));
    }
    let by_name = |a: &Row<'_>, b: &Row<'_>| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(b.name))
    };
    rows.sort_by(|a, b| {
        let order = match view.sort {
            SortBy::Name => by_name(a, b),
            SortBy::Size => a.size.cmp(&b.size).then_with(|| by_name(a, b)),
            SortBy::Date => a.mtime.cmp(&b.mtime).then_with(|| by_name(a, b)),
        };
        let order = if view.descending {
            order.reverse()
        } else {
            order
        };
        b.is_dir.cmp(&a.is_dir).then(order)
    });
}

struct Row<'a> {
    name: &'a str,
    is_dir: bool,
    is_link: bool,
    size: u64,
    mtime: Option<i64>,
    /// Permisos (solo se conocen en los paneles con servidor).
    mode: Option<u32>,
}

/// La lista de ficheros de un panel. Las entradas se pueden arrastrar al
/// otro panel (lo seleccionado, o la entrada si no lo estaba); arrastrar por
/// el hueco, en cambio, dibuja un rectángulo y marca lo que toca (véase
/// [`select`]).
fn file_list(
    ui: &mut egui::Ui,
    id: &str,
    rows: &[Row<'_>],
    selection: &mut Selection,
    menu: &ListMenu,
    place: Place,
    keys: Keys,
) -> ListAction {
    let mut action = ListAction::default();
    let row_height = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
    let list_id = ui.scope_id().with(id);
    // Se está arrastrando algo del otro panel: la carpeta que quede bajo el
    // puntero se resalta, porque lo que se suelte irá dentro de ella.
    let dropping =
        egui::DragAndDrop::payload::<PaneDrag>(ui.ctx()).is_some_and(|drag| drag.from != place);
    let shown: Vec<&str> = rows.iter().map(|row| row.name).collect();
    if keys.all {
        selection.all(&shown);
    } else if keys.none {
        selection.clear();
    }
    // El hueco de la lista: arrastrar por él dibuja el rectángulo de
    // selección y un clic desmarca. Se registra antes que las filas, así
    // que ellas quedan por encima y conservan su arrastre (soltarlas en el
    // otro panel sigue transfiriéndolas).
    let area = ui.available_rect_before_wrap();
    // (El identificador va con un número: los de las filas son su nombre,
    // y un fichero podría llamarse como esto.)
    let sense = if menu.frozen {
        egui::Sense::hover()
    } else {
        egui::Sense::click_and_drag()
    };
    let gap = ui.interact(area, list_id.with(0u8), sense);
    let mods = ui.input(Mods::of);
    if gap.drag_started()
        && let Some(pos) = ui.ctx().pointer_interact_pos()
    {
        selection.band_start(pos, mods);
    }
    // (El menú del hueco es de la carpeta que se ve, no de lo seleccionado.)
    if gap.clicked() || gap.secondary_clicked() {
        selection.clear();
    }
    action.touched |= gap.clicked() || gap.secondary_clicked() || gap.drag_started();
    gap.context_menu(|ui| action.here = here::entries(ui, menu, None, 0));
    // El rectángulo de este fotograma (acotado a la lista: lo que no se ve
    // no se marca).
    let band = match (selection.banding(), ui.ctx().pointer_latest_pos()) {
        (true, Some(pos)) if gap.dragged() => selection.band_rect(pos).map(|r| r.intersect(area)),
        _ => None,
    };
    if band.is_some() {
        ui.ctx().request_repaint();
    }
    // Lo que toca el rectángulo, en el orden en que se ve.
    let mut touched: Vec<&str> = vec![];
    egui::ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
        .show_rows(ui, row_height, rows.len(), |ui, range| {
            // (Las filas y no la lista: así se puede seguir desplazando.)
            if menu.frozen {
                ui.disable();
            }
            for row in &rows[range] {
                let selected = selection.contains(row.name);
                let width = ui.available_width();
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(width, row_height), egui::Sense::hover());
                // Identificador por nombre: el menú contextual sigue a su
                // entrada aunque la lista se desplace o se actualice.
                let response =
                    ui.interact(rect, list_id.with(row.name), egui::Sense::click_and_drag());
                if band.is_some_and(|band| band.intersects(rect)) {
                    touched.push(row.name);
                }
                // La carpeta bajo el puntero mientras se arrastra: será el
                // destino. (`hovered` no sirve: con algo arrastrándose es
                // siempre falso.)
                let spot = (dropping && response.contains_pointer())
                    .then(|| DropSpot::at(row.name, row.is_dir))
                    .filter(DropSpot::is_entry);
                let into = spot.is_some();
                if let Some(spot) = spot {
                    action.drop = spot;
                    // Recuadro bien visible: se suelta DENTRO de esta
                    // carpeta, no en la que ve el panel.
                    ui.painter()
                        .rect_filled(rect, 3.0, ui.visuals().selection.bg_fill);
                    ui.painter().rect_stroke(
                        rect,
                        3.0,
                        egui::Stroke::new(2.0, ui.visuals().strong_text_color()),
                        egui::StrokeKind::Inside,
                    );
                } else if selected {
                    ui.painter()
                        .rect_filled(rect, 3.0, ui.visuals().selection.bg_fill);
                } else if response.hovered() {
                    ui.painter()
                        .rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
                }
                let icon = match (into, row.is_dir, row.is_link) {
                    // Abierta: lo que se suelte entra aquí.
                    (true, _, _) => "📂",
                    (false, true, _) => "📁",
                    (false, false, true) => "🔗",
                    (false, false, false) => "📄",
                };
                let text_color = if selected || into {
                    ui.visuals().strong_text_color()
                } else {
                    ui.visuals().text_color()
                };
                let font = egui::TextStyle::Body.resolve(ui.style());
                let meta_w = 190.0_f32.min(width * 0.45);
                // La columna de permisos solo cabe si el panel es ancho; si
                // no, quedan en el texto de ayuda.
                let mode = row.mode.filter(|_| width >= 430.0);
                let mode_w = if mode.is_some() { 80.0 } else { 0.0 };
                // Nombre (recortado al ancho disponible).
                let name_rect = egui::Rect::from_min_max(
                    rect.min + egui::vec2(6.0, 0.0),
                    egui::pos2(rect.max.x - meta_w - mode_w, rect.max.y),
                );
                ui.painter().with_clip_rect(name_rect).text(
                    egui::pos2(name_rect.min.x, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("{icon} {}", mask::names(row.name)),
                    font.clone(),
                    text_color,
                );
                if let Some(mode) = mode {
                    ui.painter().text(
                        egui::pos2(rect.max.x - meta_w - 8.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        mode_text(mode),
                        egui::FontId::monospace(font.size - 2.5),
                        ui.visuals().weak_text_color(),
                    );
                }
                // Tamaño y fecha, alineados a la derecha.
                let meta = format!(
                    "{}   {}",
                    if row.is_dir {
                        String::new()
                    } else {
                        format_size(row.size)
                    },
                    row.mtime.map(format_time).unwrap_or_default()
                );
                ui.painter().text(
                    egui::pos2(rect.max.x - 6.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    meta,
                    egui::FontId::proportional(font.size - 1.5),
                    ui.visuals().weak_text_color(),
                );

                if response.drag_started() {
                    // Se arrastra lo seleccionado; si la entrada no lo
                    // estaba, pasa a serlo ella sola.
                    if !selected {
                        selection.only(row.name);
                    }
                    action.touched = true;
                    response.dnd_set_drag_payload(PaneDrag {
                        from: place,
                        names: selection.names(),
                    });
                }
                if response.double_clicked() {
                    action.activated = Some((row.name.to_string(), row.is_dir));
                    action.touched = true;
                } else if response.clicked() {
                    selection.clicked(&shown, row.name, mods);
                    action.touched = true;
                } else if response.secondary_clicked() {
                    // El menú actúa sobre la selección: la entrada pulsada
                    // pasa a serlo si no formaba parte de ella.
                    selection.right_clicked(row.name);
                    action.touched = true;
                }
                response.context_menu(|ui| {
                    let mut item = |ui: &mut egui::Ui, text: &str, cmd: MenuCmd| {
                        if ui.button(text).clicked() {
                            action.menu = Some((row.name.to_string(), cmd));
                            ui.close();
                        }
                    };
                    if let Some(transfer) = &menu.transfer {
                        item(ui, transfer, MenuCmd::Transfer);
                    }
                    // Los ficheros se pueden seguir y comparar en los dos
                    // paneles (también en el de este equipo).
                    if !row.is_dir && menu.follow {
                        item(ui, tr("📜 Seguir"), MenuCmd::Follow);
                        item(
                            ui,
                            tr("🔍 Comparar con el otro panel…"),
                            MenuCmd::CompareFile,
                        );
                        // Vigilar los cambios es de los ficheros de un
                        // servidor por SFTP, no de los de este equipo.
                        if menu.remote.is_some_and(|features| features.ssh) {
                            item(ui, tr("👁 Vigilar los cambios…"), MenuCmd::Watch);
                        }
                    }
                    let entry = Some((row.name, row.is_dir));
                    let Some(features) = menu.remote else {
                        action.here = here::entries(ui, menu, entry, selection.len());
                        return;
                    };
                    if menu.other_server {
                        item(ui, tr("🔀 Copiar a otro servidor…"), MenuCmd::CopyToServer);
                    }
                    if !row.is_dir && menu.edit {
                        item(ui, tr("📝 Editar"), MenuCmd::Edit);
                        // Lo que va por SSH no está en FTP.
                        if features.ssh {
                            item(ui, tr("📝 Editar aquí"), MenuCmd::EditHere);
                        }
                    }
                    action.here = here::entries(ui, menu, entry, selection.len());
                    item(ui, tr("✏ Renombrar…"), MenuCmd::Rename);
                    if features.chmod {
                        item(ui, tr("🔒 Permisos…"), MenuCmd::Permissions);
                    }
                    ui.separator();
                    item(ui, tr("🗑 Eliminar…"), MenuCmd::Delete);
                });
                if let Some(mode) = row.mode {
                    response.on_hover_text(trf!(
                        "Permisos: {text} ({octal})",
                        text = mode_text(mode),
                        octal = mode_octal(mode)
                    ));
                }
            }
        });
    match band {
        Some(band) => {
            selection.band_touches(&touched);
            select::paint_band(ui, band);
        }
        // Se ha soltado el ratón (o se ha ido): lo marcado se queda.
        None if selection.banding() => selection.band_end(),
        None => {}
    }
    action
}

impl SftpView {
    pub fn new(client: SftpClient) -> Self {
        let local_path = crate::paths::home_dir();
        let mut view = Self {
            remote: RemotePane::new(client),
            state: SftpState::Connecting(tr("Conectando…").into()),
            left: None,
            hosts: None,
            host: String::new(),
            host_detail: String::new(),
            right_session: None,
            local_edit: local_path.display().to_string(),
            local_path,
            local_entries: vec![],
            local_sel: Selection::default(),
            local_error: None,
            transfers: vec![],
            batches: HashMap::new(),
            next_id: 1,
            dialog: None,
            conflicts: VecDeque::new(),
            conflict_all: false,
            message: None,
            issues: None,
            removals: HashMap::new(),
            show_hidden: false,
            secrets_to_save: vec![],
            edited: vec![],
            last_edit_check: std::time::Instant::now(),
            local_kept: None,
            local_return: None,
            max_attempts: 0,
            activity: false,
            editor: String::new(),
            linked: false,
            follow: true,
            followed: None,
            followed_shell: 0,
            terminal_shell: 0,
            edit_here: None,
            bookmarks: Bookmarks::default(),
            requests: Requests::default(),
            compare: None,
            views: Default::default(),
            focus: Place::Right,
            keys: Keys::default(),
            drop_dest: None,
        };
        view.refresh_local();
        view
    }

    /// Carpeta remota que se está viendo (vacía mientras conecta).
    pub fn remote_folder(&self) -> &str {
        &self.remote.path
    }

    /// Lo que admite la conexión de la pestaña (en FTP, menos que en SFTP).
    pub fn features(&self) -> Features {
        self.remote.features
    }

    /// Un aviso en la barra de mensajes de la vista.
    pub fn notify(&mut self, message: String, is_error: bool) {
        self.message = Some(Notice::new(message, is_error));
    }

    /// Pide a la tarea SFTP su conexión SSH, para que el editor integrado
    /// abra otro canal sobre ella en vez de conectar de nuevo.
    pub fn share_connection(
        &self,
    ) -> Option<tokio::sync::oneshot::Receiver<crate::ssh::SshHandle>> {
        let (reply, handle) = tokio::sync::oneshot::channel();
        self.remote.client.cmd.send(SftpCmd::Share(reply)).ok()?;
        Some(handle)
    }

    /// Ha pasado algo que conviene mirar desde la última vez que se preguntó.
    pub(in crate::ui) fn take_activity(&mut self) -> bool {
        std::mem::take(&mut self.activity)
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id - 1
    }

    /// Hay transferencias (o una sincronización) en marcha: cerrar la
    /// pestaña las dejaría a medias.
    pub fn is_transferring(&self) -> bool {
        self.transfers
            .iter()
            .any(|t| matches!(t.state, TransferState::Running))
    }

    /// Lo que esta vista está transfiriendo (o ha transferido), agrupado por
    /// lote, para el panel de actividad (véase [`crate::activity`]). Las que
    /// se lanzaron de una vez —una selección, cien ficheros de una
    /// sincronización— son una sola fila con su contador.
    pub fn transfer_groups(&self) -> Vec<TransferGroup> {
        // (Por el lote, no buscando en la lista: esto se pregunta en cada
        // fotograma y la cola puede tener miles de transferencias.)
        let mut by_batch: HashMap<u64, usize> = HashMap::new();
        let mut groups: Vec<TransferGroup> = vec![];
        for t in &self.transfers {
            let index = *by_batch.entry(t.batch).or_insert_with(|| {
                groups.push(TransferGroup {
                    batch: t.batch,
                    icon: kind_icon(t.kind),
                    label: t.label.clone(),
                    files: 0,
                    done: 0,
                    total: 0,
                    current: String::new(),
                    running: vec![],
                    error: None,
                    failed_files: 0,
                });
                groups.len() - 1
            });
            let group = &mut groups[index];
            group.files += 1;
            group.done += t.done;
            group.total += t.total;
            match &t.state {
                TransferState::Running => {
                    group.running.push(t.id);
                    if group.current.is_empty() {
                        group.current = t.current.clone();
                    }
                }
                TransferState::Done(stats) => group.failed_files += stats.failed,
                TransferState::Failed(error) => {
                    if group.error.is_none() {
                        group.error = Some(error.clone());
                    }
                }
            }
        }
        // El panel no necesita la cola entera: con muchos lotes terminados
        // se quedan los últimos (lo que está en marcha nunca se descarta).
        let extra = groups.len().saturating_sub(MAX_ACTIVITY_GROUPS);
        if extra > 0 {
            let mut dropped = 0;
            groups.retain(|group| {
                let drop = dropped < extra && group.running.is_empty();
                dropped += usize::from(drop);
                !drop
            });
        }
        groups
    }

    /// Pide cancelar una transferencia desde fuera de la vista (el panel de
    /// actividad), por el mismo camino que su botón «Cancelar».
    pub fn cancel_transfer(&self, id: u64) {
        self.cancel(id);
    }

    /// Al conectar, ir a esta carpeta remota (`~/…`: en la personal).
    pub fn open_at(&mut self, dir: String) {
        self.remote.start_dir = Some(dir);
    }

    /// Lleva el panel remoto a la carpeta del terminal del que procede,
    /// si se le ha pedido seguirlo. `dir` puede empezar por `~`.
    pub fn follow_dir(&mut self, dir: &str) {
        if !self.linked
            || !self.follow
            || self.state != SftpState::Ready
            || self.remote.home.is_empty()
        {
            return;
        }
        let path = match dir.strip_prefix('~') {
            Some(rest) => format!("{}{rest}", self.remote.home.trim_end_matches('/')),
            None => dir.to_string(),
        };
        // Solo cuando el terminal cambia de carpeta: si el usuario navega a
        // mano por el panel, no se le devuelve a la fuerza. Que se haya
        // reconectado no es cambiar: su shell nueva empieza en la carpeta
        // personal, y el panel se queda donde estaba.
        let restarted = self.followed.is_some() && self.followed_shell != self.terminal_shell;
        self.followed_shell = self.terminal_shell;
        if self.followed.as_deref() == Some(path.as_str()) {
            return;
        }
        self.followed = Some(path.clone());
        if path != self.remote.path && !restarted {
            self.list_remote(path);
        }
    }

    fn refresh_local(&mut self) {
        match read_local(&self.local_path) {
            Ok(entries) => {
                self.local_entries = entries;
                self.local_error = None;
            }
            Err(e) => {
                self.local_entries.clear();
                self.local_error = Some(e.to_string());
            }
        }
        let names: BTreeSet<&str> = self.local_entries.iter().map(|e| e.name.as_str()).collect();
        self.local_sel.retain(|n| names.contains(n));
    }

    fn show_local(&mut self, path: PathBuf, entries: Vec<LocalEntry>) {
        self.local_kept = outage::kept_local(&path, &crate::paths::home_dir());
        self.local_path = path;
        self.local_edit = self.local_path.display().to_string();
        self.local_entries = entries;
        self.local_sel.clear();
        self.local_error = None;
    }

    fn go_local(&mut self, path: PathBuf) {
        // (Si se estaba volviendo a otra, ya no.)
        self.local_return = None;
        match read_local(&path) {
            Ok(entries) => self.show_local(path.canonicalize().unwrap_or(path), entries),
            Err(e) => {
                self.local_edit = self.local_path.display().to_string();
                let msg = trf!(
                    "No se puede abrir {path}: {error}",
                    path = path.display(),
                    error = e
                );
                self.message = Some(Notice::new(msg, true));
            }
        }
    }

    fn list_remote(&mut self, path: String) {
        self.remote.list(path);
    }

    /// Vuelve a leer la carpeta remota que se está viendo.
    pub fn refresh_remote(&mut self) {
        if self.state == SftpState::Ready {
            self.list_remote(self.remote.path.clone());
        }
    }

    /// Vuelve a leer lo que se ve en un panel.
    fn refresh_place(&mut self, place: Place) {
        match place {
            Place::Local => self.refresh_local(),
            Place::Right => self.refresh_remote(),
            Place::Left => {
                if self.place_ready(Place::Left)
                    && let Some(pane) = self.pane_mut(Place::Left)
                {
                    pane.list(pane.path.clone());
                }
            }
        }
    }

    pub fn poll(&mut self) {
        let mut refresh = BTreeSet::new();
        while let Ok(ev) = self.remote.client.events.try_recv() {
            self.event(Place::Right, ev, &mut refresh);
        }
        let left: Vec<SftpEvent> = match &self.left {
            Some(left) => std::iter::from_fn(|| left.pane.client.events.try_recv().ok()).collect(),
            None => vec![],
        };
        for ev in left {
            self.event(Place::Left, ev, &mut refresh);
        }
        for place in [Place::Local, Place::Left, Place::Right] {
            if refresh.contains(&place) {
                self.refresh_place(place);
            }
        }
        self.poll_local_return();
        self.check_edited();
    }

    /// Un aviso de la conexión de un panel (el de la derecha o el de la
    /// izquierda). Anota en `refresh` los paneles que hay que volver a leer.
    fn event(&mut self, from: Place, ev: SftpEvent, refresh: &mut BTreeSet<Place>) {
        match ev {
            SftpEvent::Status(s) => match from {
                Place::Left => {
                    if let Some(left) = &mut self.left
                        && matches!(left.state, SftpState::Connecting(_))
                    {
                        left.state = SftpState::Connecting(s);
                    }
                }
                _ => {
                    if matches!(self.state, SftpState::Connecting(_)) {
                        self.state = SftpState::Connecting(s);
                    }
                }
            },
            SftpEvent::Ready { home } => self.connected(from, home),
            SftpEvent::Listing { path, entries } => {
                // Un diálogo abierto sobre la carpeta de antes (borrar,
                // renombrar…) no puede acabar haciéndose en esta.
                if self.pane(from).is_some_and(|pane| pane.path != path)
                    && self
                        .dialog
                        .as_ref()
                        .is_some_and(|d| d.is_about_folder(from))
                {
                    self.dialog = None;
                }
                // Si lo último que se dijo es que no se podía abrir, ya no es
                // verdad.
                let failed = trf!("No se pudo listar {path}: {error}", path, error = "");
                if matches!(&self.message, Some(told) if told.text.starts_with(&failed)) {
                    self.message = None;
                }
                if let Some(pane) = self.pane_mut(from) {
                    pane.listing(path, entries);
                }
                if from == Place::Left {
                    self.left_listed();
                }
            }
            SftpEvent::Moved {
                wanted,
                shown,
                error,
            } => self.moved(from, &wanted, &shown, &error),
            SftpEvent::EditFetched { id, result } => self.edit_fetched(id, result),
            SftpEvent::EditSaved { id, result } => {
                if self.edit_saved(id, result) {
                    refresh.insert(Place::Right);
                }
            }
            SftpEvent::Done(msg) => {
                self.message = Some(Notice::new(msg, false));
                refresh.insert(from);
            }
            SftpEvent::Progress {
                id,
                done,
                total,
                current,
            } => {
                if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
                    t.done = done;
                    t.total = total;
                    t.current = current;
                } else if let Some(Dialog::Sync(sync)) = &mut self.dialog
                    && sync.id == id
                {
                    sync.current = current;
                } else if let Some(compare) = &mut self.compare {
                    compare.progress(id, done, total, current);
                }
            }
            SftpEvent::Conflict(conflict) => self.conflict_arrived(conflict),
            SftpEvent::TransferFinished { id, error, stats } => {
                // Si quedaba alguna pregunta suya, ya no hace falta.
                self.conflicts.retain(|c| c.id != id);
                if let Some(compare) = &mut self.compare {
                    compare.transfer_finished(id, error.is_none());
                }
                // (Lo que ya se dio por cortado al caerse la conexión solo
                // cambia si, al final, le dio tiempo a acabar.)
                if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id)
                    && (matches!(t.state, TransferState::Running) || error.is_none())
                {
                    // Se vuelve a leer lo que ha cambiado: el destino.
                    let changed: &[Place] = match t.kind {
                        TransferKind::Upload | TransferKind::ToRight => &[Place::Right],
                        TransferKind::Download => &[Place::Local],
                        TransferKind::Sync => &[Place::Local, Place::Right],
                        TransferKind::ToLeft => &[Place::Left],
                    };
                    refresh.extend(changed.iter().copied());
                    t.state = match error {
                        None => TransferState::Done(stats),
                        Some(e) => TransferState::Failed(e),
                    };
                    let batch = t.batch;
                    let running = |t: &TransferRow| {
                        t.batch == batch && matches!(t.state, TransferState::Running)
                    };
                    if !self.transfers.iter().any(running) {
                        self.batches.remove(&batch);
                    }
                }
            }
            SftpEvent::SyncScanned { id, result } => {
                if let Some(Dialog::Sync(sync)) = &mut self.dialog
                    && sync.id == id
                {
                    match result {
                        Ok(scan) => {
                            sync.scan = Some(scan);
                            sync.replan();
                        }
                        Err(e) => sync.error = Some(e),
                    }
                } else if let Some(compare) = &mut self.compare
                    && compare.scan_id == id
                {
                    compare.scanned(result);
                }
            }
            SftpEvent::FileFailed { id, path, error } => {
                if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
                    t.issues.push((path, error));
                } else if let Some(failures) = self.removals.get_mut(&id) {
                    failures.push((path, error));
                }
            }
            SftpEvent::BatchFinished { id, done, failed } => {
                if let Some(failures) = self.removals.remove(&id) {
                    let issues = Issues::new(
                        tr("No se han podido eliminar:").to_string(),
                        failures,
                        failed,
                    );
                    self.message = Some(Notice {
                        text: removed_text(done, failed, issues.only_reason()),
                        is_error: failed > 0 && done == 0,
                        issues,
                    });
                    refresh.insert(from);
                }
            }
            SftpEvent::Checksummed { id, result } => {
                if let Some(compare) = &mut self.compare {
                    compare.checksummed(id, result);
                }
            }
            SftpEvent::Error(e) => {
                if let Some(pane) = self.pane_mut(from) {
                    pane.failed();
                }
                self.message = Some(Notice::new(e, true));
            }
            SftpEvent::Sudo { on, error } => self.sudo_answered(from, on, error),
            SftpEvent::SaveSecrets(s) => self.secrets_to_save.extend(s),
            SftpEvent::Closed(err) => self.closed(from, err),
            SftpEvent::Features(features) => {
                if let Some(pane) = self.pane_mut(from) {
                    pane.features = features;
                }
            }
            SftpEvent::PlainWarning { host, reply } => {
                if let Some(pane) = self.pane_mut(from) {
                    pane.plain_warning = Some(ftp::PlainPrompt {
                        host,
                        reply,
                        dont_warn: false,
                    });
                }
            }
        }
    }

    /// Lanza las transferencias de un lote. Si algún destino ya existe, el
    /// cliente lo pregunta fichero a fichero (véase [`Self::conflict_ui`]).
    fn start_transfers(&mut self, upload: bool, items: Vec<TransferItem>) {
        if items.is_empty() {
            return;
        }
        if self.state != SftpState::Ready {
            return self.offline_notice();
        }
        let batch = self.new_id();
        self.batches.insert(
            batch,
            Batch {
                size: items.len(),
                memory: ConflictMemory::default(),
            },
        );
        for (local, remote, label) in items {
            let id = self.new_id();
            let on_conflict = OnConflict::Ask;
            let item = Some((local.clone(), remote.clone()));
            let (kind, cmd) = if upload {
                let cmd = SftpCmd::Upload {
                    id,
                    local,
                    remote,
                    on_conflict,
                };
                (TransferKind::Upload, cmd)
            } else {
                let cmd = SftpCmd::Download {
                    id,
                    remote,
                    local,
                    on_conflict,
                };
                (TransferKind::Download, cmd)
            };
            self.transfers.push(TransferRow {
                item,
                ..TransferRow::new(id, kind, label, batch)
            });
            let _ = self.remote.client.cmd.send(cmd);
        }
    }

    /// Transfiere entradas de las carpetas que se están viendo.
    fn request_transfer(&mut self, upload: bool, names: Vec<String>) {
        let (local_dir, remote_dir) = (self.local_path.clone(), self.remote.path.clone());
        self.request_transfer_in(upload, names, local_dir, remote_dir);
    }

    /// Lo mismo, con las carpetas dichas a mano: la de origen es siempre la
    /// que se ve, pero la de destino cambia al soltar algo dentro de una
    /// carpeta de la lista del otro panel.
    fn request_transfer_in(
        &mut self,
        upload: bool,
        names: Vec<String>,
        local_dir: PathBuf,
        remote_dir: String,
    ) {
        let items = names
            .into_iter()
            .map(|name| {
                let local = local_dir.join(&name);
                (local, join_remote(&remote_dir, &name), name)
            })
            .collect();
        self.start_transfers(upload, items);
    }

    /// Sube a la carpeta remota visible ficheros o carpetas de cualquier
    /// sitio del equipo (los que se sueltan sobre la pestaña).
    fn upload_paths(&mut self, paths: Vec<PathBuf>) {
        let mut items = vec![];
        for path in paths {
            match path.file_name() {
                Some(name) => {
                    let name = name.to_string_lossy().to_string();
                    items.push((path, join_remote(&self.remote.path, &name), name));
                }
                None => {
                    let msg = trf!(
                        "No se puede subir {path}: no tiene nombre",
                        path = path.display()
                    );
                    self.message = Some(Notice::new(msg, true));
                }
            }
        }
        self.start_transfers(true, items);
    }

    /// Atiende lo que se arrastra desde el sistema: sube lo que se suelte y
    /// devuelve `true` mientras haya algo encima, para indicarlo.
    fn accept_drops(&mut self, ui: &egui::Ui) -> bool {
        let (hovering, dropped) =
            ui.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
        if !hovering && dropped.is_empty() {
            return false;
        }
        if self.state != SftpState::Ready {
            if !dropped.is_empty() {
                self.offline_notice();
            }
            return false;
        }
        // Con una ventana o un diálogo encima, lo que se suelta es para
        // ellos (la de temas, por ejemplo, importa lo que recibe).
        let covered = self.dialog.is_some()
            || !self.conflicts.is_empty()
            || ui.ctx().memory(|m| {
                m.top_modal_layer().is_some()
                    || m.areas()
                        .visible_layer_ids()
                        .iter()
                        .any(|layer| layer.order == egui::Order::Middle)
            });
        if covered {
            return false;
        }
        let paths: Vec<PathBuf> = dropped
            .iter()
            .map(|f| f.path().to_path_buf())
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
        self.upload_paths(paths);
        hovering
    }

    /// Indicación de que lo que se arrastra se subirá al soltarlo.
    fn drop_hint(&self, ui: &egui::Ui, rect: egui::Rect) {
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("sftp_drop_hint"),
        ));
        let visuals = ui.visuals();
        painter.rect_filled(rect, 0.0, visuals.extreme_bg_color.gamma_multiply(0.85));
        painter.rect_stroke(
            rect.shrink(10.0),
            8.0,
            egui::Stroke::new(2.0, visuals.selection.bg_fill),
            egui::StrokeKind::Inside,
        );
        // Una ruta larga se parte en varias líneas en vez de salirse.
        let color = visuals.strong_text_color();
        let galley = painter.layout(
            trf!(
                "⬆ Suelta para subir a {path}",
                path = mask::names(&self.remote.path)
            ),
            egui::FontId::proportional(20.0),
            color,
            rect.width() - 60.0,
        );
        painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    }

    /// Una transferencia pregunta qué hacer con un destino que ya existe.
    fn conflict_arrived(&mut self, conflict: Conflict) {
        let remembered = self
            .transfers
            .iter()
            .find(|t| t.id == conflict.id)
            .and_then(|t| self.batches.get(&t.batch))
            .and_then(|b| b.memory.get(conflict.can_resume()));
        match remembered {
            // Ya se contestó «para todos» en otra transferencia del lote.
            Some(choice) => {
                let _ = conflict.reply.send(ConflictAnswer { choice, all: true });
            }
            None => self.conflicts.push_back(conflict),
        }
    }

    /// Pide cancelar una transferencia a la conexión que la hace.
    fn cancel(&self, id: u64) {
        let runner = self
            .transfers
            .iter()
            .find(|t| t.id == id)
            .map_or(Place::Right, |t| t.runner);
        let client = self
            .pane(runner)
            .map_or(&self.remote.client, |pane| &pane.client);
        let _ = client.cmd.send(SftpCmd::Cancel(id));
    }

    /// Contesta a la pregunta en curso. `None` cancela todo el lote.
    fn answer_conflict(&mut self, choice: Option<ConflictChoice>, all: bool) {
        let Some(conflict) = self.conflicts.pop_front() else {
            return;
        };
        self.conflict_all = false;
        let batch = self
            .transfers
            .iter()
            .find(|t| t.id == conflict.id)
            .map(|t| t.batch);
        let Some(choice) = choice else {
            // Al soltar `reply` sin contestar, la transferencia se cancela;
            // a las demás del lote hay que pedírselo.
            self.cancel(conflict.id);
            let others: Vec<u64> = self
                .transfers
                .iter()
                .filter(|t| Some(t.batch) == batch && matches!(t.state, TransferState::Running))
                .map(|t| t.id)
                .collect();
            for id in others {
                self.cancel(id);
            }
            return;
        };
        if all && let Some(batch) = batch.and_then(|b| self.batches.get_mut(&b)) {
            batch.memory.remember(conflict.can_resume(), choice);
        }
        let _ = conflict.reply.send(ConflictAnswer { choice, all });
        if all {
            // Las que ya estaban en cola y ahora tienen respuesta.
            for pending in std::mem::take(&mut self.conflicts) {
                self.conflict_arrived(pending);
            }
        }
    }

    /// Compara la carpeta local con la remota para sincronizarlas.
    fn open_sync(&mut self) {
        if self.state != SftpState::Ready {
            return;
        }
        let id = self.new_id();
        let _ = self.remote.client.cmd.send(SftpCmd::SyncScan {
            id,
            local: self.local_path.clone(),
            remote: self.remote.path.clone(),
        });
        self.dialog = Some(Dialog::Sync(Box::new(SyncDialog {
            id,
            local: self.local_path.clone(),
            remote: self.remote.path.clone(),
            current: String::new(),
            scan: None,
            error: None,
            mode: SyncMode::Upload,
            delete: false,
            plan: vec![],
            summary: SyncSummary::default(),
            extra: (0, 0),
            listed: vec![],
        })));
    }

    /// Ejecuta un plan de sincronización ya confirmado.
    fn start_sync(&mut self, local: PathBuf, remote: String, items: Vec<SyncItem>) {
        let label = trf!("Sincronizar {remote}", remote);
        self.run_sync(label, local, remote, items);
    }

    /// Lanza las acciones de un plan (de la sincronización o de una
    /// comparación) y devuelve el identificador de la transferencia.
    fn run_sync(
        &mut self,
        label: String,
        local: PathBuf,
        remote: String,
        items: Vec<SyncItem>,
    ) -> u64 {
        let id = self.new_id();
        self.transfers
            .push(TransferRow::new(id, TransferKind::Sync, label, id));
        let _ = self.remote.client.cmd.send(SftpCmd::Sync {
            id,
            local,
            remote,
            items,
        });
        id
    }

    fn open_permissions(&mut self, place: Place, name: &str) {
        let Some(entry) = self
            .pane(place)
            .and_then(|pane| pane.entries.iter().find(|e| e.name == name))
        else {
            return;
        };
        // Los de un enlace son los suyos, no los del destino que se cambia.
        let known = entry.permissions.filter(|_| !entry.is_symlink);
        let mode = known.map_or(if entry.is_dir { 0o755 } else { 0o644 }, |p| p & 0o7777);
        self.dialog = Some(Dialog::Permissions {
            place,
            name: name.to_string(),
            is_dir: entry.is_dir && !entry.is_symlink,
            known: known.is_some(),
            mode,
            text: mode_octal(mode),
            recursive: false,
        });
    }

    /// Elimina la selección de un panel. Con un solo elemento se manda la
    /// orden de siempre (el aviso dice su nombre); con varios, una sola
    /// orden que no se detiene en el primer fallo y guarda cada motivo.
    fn remove(&mut self, place: Place, names: Vec<(String, bool)>) {
        let id = self.new_id();
        let Some(pane) = self.pane_mut(place) else {
            return;
        };
        let paths: Vec<(String, bool)> = names
            .into_iter()
            .map(|(name, is_dir)| (join_remote(&pane.path, &name), is_dir))
            .collect();
        let cmd = match &paths[..] {
            [] => return,
            [(path, is_dir)] => SftpCmd::Remove {
                path: path.clone(),
                is_dir: *is_dir,
            },
            _ => SftpCmd::RemoveMany { id, paths },
        };
        let many = matches!(cmd, SftpCmd::RemoveMany { .. });
        let _ = pane.client.cmd.send(cmd);
        pane.sel.clear();
        if many {
            self.removals.insert(id, vec![]);
        }
    }

    fn confirm_delete(&mut self, place: Place) {
        let Some(pane) = self.pane(place) else {
            return;
        };
        let names = pane
            .entries
            .iter()
            .filter(|e| pane.sel.contains(&e.name))
            // Un enlace a carpeta se borra como fichero (no se sigue).
            .map(|e| (e.name.clone(), e.is_dir && !e.is_symlink))
            .collect();
        self.dialog = Some(Dialog::ConfirmDelete { place, names });
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.poll();

        let ready = self.state == SftpState::Ready;
        if !ready && !self.remote.known() {
            return self.first_connection_ui(ui);
        }

        let area = ui.max_rect();
        let dragging = self.accept_drops(ui);
        self.keys = self.read_keys(ui);

        // (Con otro servidor a la izquierda, cada uno lleva la suya encima.)
        if !ready && (self.left.is_none() || self.compare.is_some()) {
            self.outage_ui(ui, Place::Right);
        }
        // --- Ficheros en edición y cola de transferencias (abajo) ----------
        if !self.edited.is_empty() {
            egui::Panel::bottom("sftp_edited").show(ui, |ui| self.edited_ui(ui));
        }
        if !self.transfers.is_empty() {
            egui::Panel::bottom("sftp_transfers")
                .resizable(true)
                .default_size(110.0)
                .show(ui, |ui| self.transfers_ui(ui));
        }
        if let Some(notice) = self.message.clone() {
            egui::Panel::bottom("sftp_message").show(ui, |ui| {
                ui.horizontal(|ui| {
                    let color = if notice.is_error {
                        ui.visuals().error_fg_color
                    } else {
                        ui.visuals().weak_text_color()
                    };
                    let text = mask::message(&notice.text);
                    let text = RichText::new(text).color(color);
                    if notice.issues.is_empty() {
                        ui.label(text);
                    } else if clickable_issues(ui, text, &notice.issues) {
                        self.issues = Some(notice.issues.clone());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").clicked() {
                            self.message = None;
                        }
                    });
                });
            });
        }
        if let Some(issues) = &self.issues
            && !issues::window(ui.ctx(), issues)
        {
            self.issues = None;
        }

        // --- Paneles ------------------------------------------------------
        // Lo calculan los paneles mientras se arrastra por encima de ellos.
        self.drop_dest = None;
        egui::CentralPanel::no_frame().show(ui, |ui| {
            if self.compare.is_some() {
                self.compare_ui(ui);
            } else {
                ui.columns(2, |cols| {
                    cols[0].push_id("local", |ui| self.left_pane(ui));
                    cols[1].push_id("remote", |ui| self.remote_pane(ui, Place::Right));
                });
            }
        });
        self.drag_ghost(ui);

        if self.dialog.is_some() && !self.dialog_waits() {
            self.dialog_ui(ui.ctx());
        } else if !self.conflicts.is_empty() {
            self.conflict_ui(ui.ctx());
        } else {
            self.clash_ui(ui.ctx());
        }
        for place in [Place::Left, Place::Right] {
            self.plain_warning_ui(ui.ctx(), place);
        }
        if dragging {
            self.drop_hint(ui, area);
        }
    }

    /// `Ctrl+A` (marcar todo) y Escape (desmarcar) para la lista del panel
    /// en el que se esté trabajando. No se tocan si hay un diálogo delante
    /// (también si es de otro: a su campo, Escape ya le ha quitado el foco),
    /// si se está comparando o si lo que se está escribiendo es texto (el
    /// filtro, la ruta): allí significan otra cosa.
    fn read_keys(&self, ui: &egui::Ui) -> Keys {
        let busy = self.dialog.is_some()
            || !self.conflicts.is_empty()
            || self.compare.is_some()
            || modal::covered(ui)
            || ui.ctx().memory(|m| m.focused().is_some());
        if busy {
            return Keys::default();
        }
        Keys {
            all: ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)),
            none: ui.input(|i| i.key_pressed(egui::Key::Escape)),
        }
    }

    /// Las teclas van a la lista de ese panel solo si es la que manda. Si
    /// el panel izquierdo ha cambiado de lo que enseña, las recoge el que
    /// esté ahora.
    fn keys_for(&self, place: Place) -> Keys {
        let focus = match self.focus {
            Place::Right => Place::Right,
            _ => self.left_place(),
        };
        if focus == place && self.place_ready(place) {
            self.keys
        } else {
            Keys::default()
        }
    }

    /// El panel izquierdo: este equipo u otro servidor.
    fn left_pane(&mut self, ui: &mut egui::Ui) {
        if self.left.is_none() {
            self.local_pane(ui);
        } else if !self.left_status_ui(ui) {
            self.remote_pane(ui, Place::Left);
        }
    }

    /// Recibe lo que se suelta en un panel desde el otro y lo indica
    /// mientras se arrastra por encima. `zone` cubre el panel; `spot` dice
    /// si hay una carpeta de la lista bajo el puntero (la ha mirado
    /// [`file_list`], que es la que conoce las filas).
    fn drop_zone(&mut self, ui: &egui::Ui, zone: &egui::Response, place: Place, spot: DropSpot) {
        // (Sin conexión no hay dónde soltar nada.)
        if !self.place_ready(place) {
            return;
        }
        let from_other = |drag: &PaneDrag| drag.from != place;
        if let Some(drag) = zone.dnd_release_payload::<PaneDrag>()
            && from_other(&drag)
        {
            self.transfer_into(drag.from, &spot, drag.names.clone());
        } else if zone
            .dnd_hover_payload::<PaneDrag>()
            .is_some_and(|drag| from_other(&drag))
        {
            // Adónde iría, para enseñarlo junto al puntero.
            self.drop_dest = Some(self.dest_label(place, &spot));
            // Sobre una carpeta, el resaltado es el de su fila; si no, se
            // resalta el panel entero: va a la carpeta que está viendo.
            if !spot.is_entry() {
                ui.painter().rect_stroke(
                    zone.rect.shrink(2.0),
                    4.0,
                    egui::Stroke::new(2.0, ui.visuals().selection.bg_fill),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }

    /// Cómo se llama la carpeta a la que iría lo que se suelta: el nombre
    /// de la entrada si es una carpeta de la lista, y si no, la ruta que ve
    /// el panel.
    fn dest_label(&self, place: Place, spot: &DropSpot) -> String {
        match spot {
            DropSpot::Into(name) => name.clone(),
            _ if place == Place::Local => spot.local(&self.local_path).display().to_string(),
            _ => self
                .pane(place)
                .map(|pane| spot.remote(&pane.path))
                .unwrap_or_default(),
        }
    }

    /// Lo que se arrastra de un panel a otro, junto al puntero, y adónde
    /// iría si se soltase ahí.
    fn drag_ghost(&self, ui: &egui::Ui) {
        let Some(drag) = egui::DragAndDrop::payload::<PaneDrag>(ui.ctx()) else {
            return;
        };
        let Some(pos) = ui.ctx().pointer_latest_pos() else {
            return;
        };
        let text = match &drag.names[..] {
            [one] => mask::names(one).into_owned(),
            many => trf!("{n} elementos", n = many.len()),
        };
        let text = match &self.drop_dest {
            Some(dest) => format!("📄 {text} ➡ 📂 {}", mask::names(dest)),
            None => format!("📄 {text}"),
        };
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("sftp_drag_ghost"),
        ));
        let galley = painter.layout_no_wrap(
            text,
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().strong_text_color(),
        );
        let rect =
            egui::Rect::from_min_size(pos + egui::vec2(14.0, 10.0), galley.size()).expand(4.0);
        // Con una ruta larga y el puntero cerca del borde, el cartel se
        // saldría de la ventana: se mete dentro.
        let screen = ui.ctx().content_rect();
        let rect = rect.translate(egui::vec2(
            (screen.right() - 4.0 - rect.right()).min(0.0),
            (screen.bottom() - 4.0 - rect.bottom()).min(0.0),
        ));
        painter.rect_filled(rect, 4.0, ui.visuals().extreme_bg_color);
        painter.galley(
            rect.min + egui::vec2(4.0, 4.0),
            galley,
            egui::Color32::WHITE,
        );
    }

    fn local_pane(&mut self, ui: &mut egui::Ui) {
        let zone = ui.interact(
            ui.max_rect(),
            ui.scope_id().with("drop_zone"),
            egui::Sense::hover(),
        );
        let header = panes::header_id(ui, Place::Left);
        let shown = |ui: &mut egui::Ui, view: &mut Self| view.left_selector(ui, header);
        let actions = |ui: &mut egui::Ui, view: &mut Self| {
            // Las tres cosas son con el servidor.
            if view.state != SftpState::Ready {
                ui.disable();
            }
            let names: Vec<String> = view.local_sel.names();
            if ui
                .add_enabled(!names.is_empty(), egui::Button::new(tr("Subir ➡")))
                .on_hover_text(tr("Subir la selección a la carpeta remota"))
                .clicked()
            {
                view.request_transfer(true, names);
            }
            if ui
                .button(tr("Sincronizar…"))
                .on_hover_text(tr(
                    "Comparar esta carpeta con la del servidor y ver qué habría que \
                         copiar en cada sentido; no se toca nada hasta confirmarlo",
                ))
                .clicked()
            {
                view.open_sync();
            }
            if ui
                .button(tr("Comparar…"))
                .on_hover_text(tr(
                    "Solo comparar esta carpeta con la del servidor, con sus subcarpetas: \
                         qué está en un solo lado, qué es distinto y qué es igual",
                ))
                .clicked()
            {
                view.open_compare();
            }
        };
        chrome::two_sides(ui, header, self, shown, actions);
        let buttons = |ui: &mut egui::Ui, view: &mut Self| {
            if ui
                .button("⬆")
                .on_hover_text(tr("Carpeta superior"))
                .clicked()
                && let Some(parent) = view.local_path.parent()
            {
                view.go_local(parent.to_path_buf());
            }
            if ui.button("⟳").on_hover_text(tr("Actualizar")).clicked() {
                view.refresh_local();
            }
            if ui
                .button("➕📁")
                .on_hover_text(tr("Nueva carpeta"))
                .clicked()
            {
                view.dialog = Some(Dialog::Mkdir {
                    place: Place::Local,
                    name: String::new(),
                    focused: false,
                });
            }
        };
        // La ruta ocupa lo que dejan la estrella y el menú de marcadores.
        let folder = |ui: &mut egui::Ui, view: &mut Self| {
            if let Some(path) = view.bookmark_buttons(ui, Place::Local) {
                view.go_local(crate::paths::expand_tilde(&path));
            }
            let resp = path_field(ui, &mut view.local_edit);
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                view.go_local(crate::paths::expand_tilde(&view.local_edit));
            }
        };
        let row = ui.make_persistent_id("local_bar");
        chrome::buttons_and_field(ui, row, PATH_WIDTH, self, buttons, folder);
        ui.separator();
        if let Some(err) = &self.local_error {
            ui.colored_label(ui.visuals().error_fg_color, mask::message(err));
        }
        list_header(ui, &mut self.views[Place::Local as usize]);
        let view = self.views[Place::Local as usize].clone();
        let show_hidden = self.show_hidden;
        let mut rows: Vec<Row<'_>> = self
            .local_entries
            .iter()
            .filter(|e| show_hidden || !e.name.starts_with('.'))
            .map(|e| Row {
                name: &e.name,
                is_dir: e.is_dir,
                is_link: false,
                size: e.size,
                mtime: e.mtime,
                mode: None,
            })
            .collect();
        arrange(&mut rows, &view, &mut self.local_sel);
        let menu = ListMenu {
            transfer: Some(tr("Subir ➡").to_string()),
            remote: None,
            edit: false,
            other_server: false,
            follow: true,
            frozen: false,
        };
        let keys = self.keys_for(Place::Local);
        let action = file_list(
            ui,
            "local_list",
            &rows,
            &mut self.local_sel,
            &menu,
            Place::Local,
            keys,
        );
        if action.touched {
            self.focus = Place::Local;
        }
        if let Some((name, is_dir)) = action.activated {
            if is_dir {
                self.go_local(self.local_path.join(name));
            } else {
                self.request_transfer(true, vec![name]);
            }
        }
        match action.menu {
            Some((_, MenuCmd::Transfer)) => {
                self.request_transfer(true, self.local_sel.names());
            }
            Some((name, MenuCmd::Follow)) => self.follow_file(Place::Local, &name),
            Some((name, MenuCmd::CompareFile)) => self.compare_file(Place::Local, &name),
            // El menú de este equipo no tiene más.
            Some(_) | None => {}
        }
        if let Some(asked) = action.here {
            self.do_here(ui.ctx(), Place::Local, asked);
        }
        self.drop_zone(ui, &zone, Place::Local, action.drop);
    }

    /// Un panel con un servidor: el de la pestaña (a la derecha) o el que
    /// se haya elegido a la izquierda.
    fn remote_pane(&mut self, ui: &mut egui::Ui, place: Place) {
        let zone = ui.interact(
            ui.max_rect(),
            ui.scope_id().with("drop_zone"),
            egui::Sense::hover(),
        );
        let right = place == Place::Right;
        // Sin conexión se ve lo último que se vio, pero no se puede tocar.
        // (Si no hay más servidor que este, la franja va arriba del todo.)
        let frozen = !self.place_ready(place);
        if frozen && self.left.is_some() {
            self.outage_ui(ui, place);
        }
        // Adónde va lo que se pasa al otro panel, y cómo se dice.
        let other = if right {
            self.left_place()
        } else {
            Place::Right
        };
        let (transfer, transfer_hint) = match (place, other) {
            (Place::Right, Place::Local) => (
                tr("⬅ Descargar").to_string(),
                tr("Descargar la selección a la carpeta local").to_string(),
            ),
            (Place::Right, _) => (
                tr("⬅ Copiar").to_string(),
                trf!(
                    "Copiar la selección a la carpeta que se ve en {host}, a la izquierda: \
                     los datos pasan por este equipo sin guardarse en el disco",
                    host = mask::names(&self.place_name(Place::Left))
                ),
            ),
            _ => (
                tr("Copiar ➡").to_string(),
                trf!(
                    "Copiar la selección a la carpeta que se ve en {host}, a la derecha: los \
                     datos pasan por este equipo sin guardarse en el disco",
                    host = mask::names(&self.place_name(Place::Right))
                ),
            ),
        };
        let Some(pane) = self.pane(place) else {
            return;
        };
        let features = pane.features;
        let loading = pane.loading;
        let sudo_state = pane.sudo;
        let algorithms = pane.client.algorithms.clone();
        let names: Vec<String> = pane.sel.names();
        let one = (names.len() == 1).then(|| names[0].clone());
        let one_file = one
            .as_ref()
            .filter(|name| pane.entries.iter().any(|e| e.name == **name && !e.is_dir))
            .cloned();

        let header = panes::header_id(ui, place);
        let shown = |ui: &mut egui::Ui, view: &mut Self| {
            if right {
                if view.host.is_empty() {
                    ui.strong(tr("Servidor remoto"));
                } else {
                    // (El nombre del servidor y su destino, tapados con el
                    // modo presentación; los ficheros, no: véase
                    // `crate::mask`.)
                    let host = RichText::new(format!("🖧 {}", mask::names(&view.host)));
                    let host = egui::Label::new(host.strong()).truncate();
                    chrome::header_name(ui, header, |ui| ui.add(host))
                        .on_hover_text(mask::target(&view.host_detail).into_owned());
                    crate::ui::notes_view::tab_button(ui, view.right_session);
                }
            } else {
                view.left_selector(ui, header);
            }
            if loading {
                ui.spinner();
            }
            sudo::badge(ui, sudo_state);
            super::old_algorithms_view::badge(ui, &algorithms);
        };
        let actions = |ui: &mut egui::Ui, view: &mut Self| {
            if frozen {
                ui.disable();
            }
            if ui
                .add_enabled(!names.is_empty(), egui::Button::new(&transfer))
                .on_hover_text(&transfer_hint)
                .clicked()
            {
                view.transfer_from(place, names.clone());
            }
            if right {
                ui.checkbox(&mut view.show_hidden, tr("Ocultos"));
                if view.linked {
                    ui.checkbox(&mut view.follow, tr("Seguir al terminal"))
                        .on_hover_text(tr(
                            "Al cambiar de carpeta en el terminal del que procede esta \
                                 pestaña, el panel va a esa carpeta",
                        ));
                }
            } else {
                // Comparar y sincronizar son entre este equipo y el
                // servidor.
                let why = tr(
                    "Comparar y sincronizar son entre este equipo y el servidor de la \
                         derecha: vuelve a «Este equipo» para usarlos. Entre dos servidores, \
                         copia con los botones, el menú o arrastrando.",
                );
                ui.add_enabled(false, egui::Button::new(tr("Sincronizar…")))
                    .on_disabled_hover_text(why);
                ui.add_enabled(false, egui::Button::new(tr("Comparar…")))
                    .on_disabled_hover_text(why);
            }
        };
        chrome::two_sides(ui, header, self, shown, actions);
        let buttons = |ui: &mut egui::Ui, view: &mut Self| {
            if frozen {
                ui.disable();
            }
            if ui
                .button("⬆")
                .on_hover_text(tr("Carpeta superior"))
                .clicked()
                && let Some(pane) = view.pane_mut(place)
            {
                pane.list(parent_remote(&pane.path));
            }
            if ui.button("⟳").on_hover_text(tr("Actualizar")).clicked() {
                view.refresh_place(place);
            }
            if ui
                .button("➕📁")
                .on_hover_text(tr("Nueva carpeta"))
                .clicked()
            {
                view.dialog = Some(Dialog::Mkdir {
                    place,
                    name: String::new(),
                    focused: false,
                });
            }
            if ui
                .add_enabled(one.is_some(), egui::Button::new("✏"))
                .on_hover_text(tr("Renombrar"))
                .clicked()
                && let Some(old) = one.clone()
            {
                view.dialog = Some(Dialog::Rename {
                    place,
                    name: old.clone(),
                    old,
                    focused: false,
                });
            }
            if right
                && ui
                    .add_enabled(one_file.is_some(), egui::Button::new("📝"))
                    .on_hover_text(tr(
                        "Editar con el editor de este equipo: se descarga, se abre y se sube \
                         solo cada vez que lo guardes",
                    ))
                    .clicked()
                && let Some(name) = one_file.clone()
            {
                view.edit_remote(&name);
            }
            let chmod = features.chmod;
            if ui
                .add_enabled(one.is_some() && chmod, egui::Button::new("🔒"))
                .on_hover_text(tr("Permisos"))
                .on_disabled_hover_text(if chmod {
                    tr("Permisos")
                } else {
                    tr("El servidor no deja cambiar permisos (SITE CHMOD)")
                })
                .clicked()
                && let Some(name) = one.clone()
            {
                view.open_permissions(place, &name);
            }
            if ui
                .add_enabled(!names.is_empty(), egui::Button::new("🗑"))
                .on_hover_text(tr("Eliminar"))
                .clicked()
            {
                view.confirm_delete(place);
            }
            view.sudo_button(ui, place);
        };
        let folder = |ui: &mut egui::Ui, view: &mut Self| {
            if frozen {
                ui.disable();
            }
            if let Some(path) = view.bookmark_buttons(ui, place)
                && let Some(pane) = view.pane_mut(place)
            {
                pane.list(pane.expand_home(&path));
            }
            if let Some(pane) = view.pane_mut(place) {
                let resp = path_field(ui, &mut pane.edit);
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    pane.list(pane.edit.trim().to_string());
                }
            }
        };
        let row = ui.make_persistent_id(("bar", place as usize));
        chrome::buttons_and_field(ui, row, PATH_WIDTH, self, buttons, folder);
        ui.separator();
        list_header(ui, &mut self.views[place as usize]);
        let view = self.views[place as usize].clone();
        let show_hidden = self.show_hidden;
        let menu = ListMenu {
            transfer: Some(transfer),
            remote: Some(features),
            edit: right,
            // Con este equipo a la izquierda, abre el selector para elegir
            // el otro servidor.
            other_server: right && other == Place::Local,
            // Las dos leen el fichero por SFTP: en FTP no se ofrecen.
            follow: features.ssh,
            frozen,
        };
        let keys = self.keys_for(place);
        let Some(pane) = self.pane_mut(place) else {
            return;
        };
        let mut rows: Vec<Row<'_>> = pane
            .entries
            .iter()
            .filter(|e| show_hidden || !e.name.starts_with('.'))
            .map(|e| Row {
                name: &e.name,
                is_dir: e.is_dir,
                is_link: e.is_symlink,
                size: e.size,
                mtime: e.mtime.map(i64::from),
                mode: e.permissions,
            })
            .collect();
        arrange(&mut rows, &view, &mut pane.sel);
        let list_id = if right { "remote_list" } else { "left_list" };
        let mut action = file_list(ui, list_id, &rows, &mut pane.sel, &menu, place, keys);
        let drop = std::mem::take(&mut action.drop);
        let selection: Vec<String> = pane.sel.names();
        if let Some((name, is_dir)) = action.activated {
            if is_dir {
                pane.list(join_remote(&pane.path, &name));
            } else {
                self.transfer_from(place, vec![name]);
            }
        }
        match action.menu {
            Some((_, MenuCmd::Transfer)) => self.transfer_from(place, selection),
            Some((name, MenuCmd::Follow)) => self.follow_file(place, &name),
            Some((name, MenuCmd::CompareFile)) => self.compare_file(place, &name),
            Some((name, MenuCmd::Watch)) => self.watch_file(place, &name),
            Some((name, MenuCmd::Edit)) => self.edit_remote(&name),
            Some((name, MenuCmd::EditHere)) => {
                self.edit_here = Some(join_remote(&self.remote.path, &name));
            }
            Some((_, MenuCmd::CopyToServer)) => self.open_host_picker(Some(
                tr(
                    "Elige el servidor de destino. Se abrirá a la izquierda: ve a la carpeta \
                     de destino y pulsa «⬅ Copiar» (o arrastra los ficheros).",
                )
                .to_string(),
            )),
            Some((old, MenuCmd::Rename)) => {
                self.dialog = Some(Dialog::Rename {
                    place,
                    name: old.clone(),
                    old,
                    focused: false,
                });
            }
            Some((name, MenuCmd::Permissions)) => self.open_permissions(place, &name),
            Some((_, MenuCmd::Delete)) => self.confirm_delete(place),
            None => {}
        }
        if let Some(asked) = action.here {
            self.do_here(ui.ctx(), place, asked);
        }
        if action.touched {
            self.focus = place;
        }
        self.drop_zone(ui, &zone, place, drop);
    }

    fn transfers_ui(&mut self, ui: &mut egui::Ui) {
        let ready = self.state == SftpState::Ready;
        let hint = tr("Si en el destino se quedó un trozo, se puede reanudar donde se cortó");
        let mut repeat = vec![];
        ui.horizontal(|ui| {
            ui.strong(tr("Transferencias"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(tr("Limpiar terminadas")).clicked() {
                    self.transfers
                        .retain(|t| matches!(t.state, TransferState::Running));
                }
                let failed = self.transfers.iter().filter(|t| t.repeatable().is_some());
                if failed.count() > 1
                    && ui
                        .add_enabled(
                            ready,
                            egui::Button::new(tr("Repetir las que fallaron")).small(),
                        )
                        .on_hover_text(hint)
                        .clicked()
                {
                    repeat.extend(self.transfers.iter().map(|t| t.id));
                }
            });
        });
        let mut cancel = None;
        let mut show = None;
        egui::ScrollArea::vertical()
            .id_salt("transfer_list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for t in self.transfers.iter().rev() {
                    ui.horizontal(|ui| {
                        ui.label(kind_icon(t.kind));
                        ui.allocate_ui_with_layout(
                            egui::vec2(200.0, 18.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_min_width(200.0);
                                // (Lleva el nombre del otro servidor o una ruta:
                                // con el modo presentación, tapado.)
                                ui.add(egui::Label::new(mask::names(&t.label)).truncate());
                            },
                        );
                        match &t.state {
                            TransferState::Running => {
                                let frac = if t.total > 0 {
                                    t.done as f32 / t.total as f32
                                } else {
                                    0.0
                                };
                                ui.add(egui::ProgressBar::new(frac).desired_width(220.0).text(
                                    format!("{} / {}", format_size(t.done), format_size(t.total)),
                                ));
                                if ui.small_button(tr("Cancelar")).clicked() {
                                    cancel = Some(t.id);
                                }
                                let current = RichText::new(mask::names(&t.current)).weak();
                                ui.add(egui::Label::new(current).truncate());
                            }
                            TransferState::Done(stats) => {
                                let color = if stats.failed > 0 {
                                    crate::theme::warn_color()
                                } else {
                                    crate::theme::ok_color()
                                };
                                let issues = t.failures(stats);
                                let text =
                                    finished_text(t.kind, t.done, stats, issues.only_reason());
                                let text = RichText::new(mask::message(&text)).color(color);
                                // Con fallos, el resultado se puede pulsar
                                // para ver cada fichero y su motivo.
                                if issues.is_empty() {
                                    ui.label(text);
                                } else if clickable_issues(ui, text, &issues) {
                                    show = Some(issues);
                                }
                            }
                            TransferState::Failed(e) => {
                                ui.colored_label(
                                    ui.visuals().error_fg_color,
                                    trf!("Error: {error}", error = mask::message(e)),
                                );
                                if t.repeatable().is_some()
                                    && ui
                                        .add_enabled(
                                            ready,
                                            egui::Button::new(tr("Repetir")).small(),
                                        )
                                        .on_hover_text(hint)
                                        .clicked()
                                {
                                    repeat.push(t.id);
                                }
                            }
                        }
                    });
                }
            });
        if let Some(id) = cancel {
            self.cancel(id);
        }
        if !repeat.is_empty() {
            self.repeat_transfers(&repeat);
        }
        if show.is_some() {
            self.issues = show;
        }
    }

    /// Pregunta qué hacer con el destino que ya existe de la primera
    /// transferencia que espera.
    fn conflict_ui(&mut self, ctx: &egui::Context) {
        let Some(conflict) = self.conflicts.front() else {
            return;
        };
        let id = egui::Id::unique("sftp_conflict");
        if !modal::turn(ctx, id) {
            return;
        }
        let batch_size = self
            .transfers
            .iter()
            .find(|t| t.id == conflict.id)
            .and_then(|t| self.batches.get(&t.batch))
            .map_or(1, |b| b.size);
        // Con un solo fichero no hay «demás» a los que aplicarlo.
        let multiple = conflict.multiple || batch_size > 1;
        let mut all = self.conflict_all;
        // `Some(None)` es cancelar.
        let mut answer: Option<Option<ConflictChoice>> = None;
        egui::Modal::new(id).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(430.0);
            ui.heading(tr("El fichero ya existe"));
            ui.label(if conflict.upload {
                tr("En el servidor:")
            } else {
                tr("En el equipo local:")
            });
            let path = RichText::new(mask::names(&conflict.path)).monospace();
            ui.add(egui::Label::new(path).wrap());
            ui.label(trf!(
                "Origen: {source}   ·   Destino: {dest}",
                source = format_size(conflict.source_size),
                dest = format_size(conflict.dest_size)
            ));
            if conflict.can_resume() {
                ui.label(
                    RichText::new(tr(
                        "El destino es más pequeño: puede ser una transferencia que se quedó a \
                         medias. «Reanudar» da por bueno lo que ya hay y envía solo lo que falta.",
                    ))
                    .weak(),
                );
            }
            if multiple {
                ui.checkbox(
                    &mut all,
                    tr("Hacer lo mismo con los demás de esta transferencia"),
                );
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if conflict.can_resume() && ui.button(tr("Reanudar")).clicked() {
                    answer = Some(Some(ConflictChoice::Resume));
                }
                if ui.button(tr("Sustituir")).clicked() {
                    answer = Some(Some(ConflictChoice::Replace));
                }
                if ui.button(tr("Omitir")).clicked() {
                    answer = Some(Some(ConflictChoice::Skip));
                }
                if ui
                    .button(tr("Cancelar"))
                    .on_hover_text(tr("Cancela la transferencia"))
                    .clicked()
                {
                    answer = Some(None);
                }
            });
            // Escape deja este fichero como está y sigue con el resto.
            if answer.is_none() && modal::pressed(ui, egui::Key::Escape) {
                answer = Some(Some(ConflictChoice::Skip));
                all = false;
            }
        });
        self.conflict_all = all;
        if let Some(choice) = answer {
            self.answer_conflict(choice, all && multiple);
        }
    }

    fn dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut close = false;
        let mut after: Option<AfterDialog> = None;
        let host = |place: Place| mask::names(&self.place_name(place)).into_owned();
        egui::Modal::new(egui::Id::unique("sftp_dialog")).show(ctx, |ui| {
            // (Las que se quedan esperando al servidor no hacen esperar a sus
            // preguntas.)
            if !matches!(dialog, Dialog::Sync(_) | Dialog::Hosts(_)) {
                modal::hold(ui);
            }
            ui.set_width(match &dialog {
                Dialog::Sync(_) => 600.0,
                Dialog::Hosts(_) => 540.0,
                _ => 380.0,
            });
            match &mut dialog {
                Dialog::Mkdir {
                    place,
                    name,
                    focused,
                } => {
                    ui.heading(tr("Nueva carpeta"));
                    ui.label(match *place {
                        Place::Local => tr("En el equipo local:").to_string(),
                        Place::Right if self.left.is_none() => {
                            tr("En el servidor remoto:").to_string()
                        }
                        other => trf!("En {host}:", host = host(other)),
                    });
                    let resp = ui.text_edit_singleline(name);
                    if !*focused {
                        resp.request_focus();
                        *focused = true;
                    }
                    let enter = modal::pressed(ui, egui::Key::Enter);
                    ui.horizontal(|ui| {
                        let valid = !name.trim().is_empty() && !name.contains(['/', '\\']);
                        if ui
                            .add_enabled(valid, egui::Button::new(tr("Crear")))
                            .clicked()
                            || (enter && valid)
                        {
                            let (place, name) = (*place, name.trim().to_string());
                            after = Some(Box::new(move |this| {
                                if let Some(pane) = this.pane(place) {
                                    let path = join_remote(&pane.path, &name);
                                    let _ = pane.client.cmd.send(SftpCmd::Mkdir(path));
                                } else {
                                    match std::fs::create_dir(this.local_path.join(&name)) {
                                        Ok(()) => this.refresh_local(),
                                        Err(e) => {
                                            let msg = trf!("No se pudo crear: {error}", error = e);
                                            this.message = Some(Notice::new(msg, true))
                                        }
                                    }
                                }
                            }));
                            close = true;
                        }
                        if ui.button(tr("Cancelar")).clicked() {
                            close = true;
                        }
                    });
                }
                Dialog::Rename {
                    place,
                    old,
                    name,
                    focused,
                } => {
                    ui.heading(tr("Renombrar"));
                    ui.label(trf!("Nuevo nombre para «{old}»:", old = mask::names(old)));
                    let resp = super::util::masked_field(ui, name, mask::names, |field| field);
                    if !*focused {
                        // (Tapado, espera a que se pulse: así no enseña el
                        // nombre de verdad nada más abrirse.)
                        if !mask::on() {
                            resp.request_focus();
                        }
                        *focused = true;
                    }
                    let enter = modal::pressed(ui, egui::Key::Enter);
                    ui.horizontal(|ui| {
                        let valid = !name.trim().is_empty()
                            && !name.contains('/')
                            && name.trim() != old.as_str();
                        if ui
                            .add_enabled(valid, egui::Button::new(tr("Renombrar")))
                            .clicked()
                            || (enter && valid)
                        {
                            let (place, old, new) = (*place, old.clone(), name.trim().to_string());
                            after = Some(Box::new(move |this| {
                                if let Some(pane) = this.pane(place) {
                                    let _ = pane.client.cmd.send(SftpCmd::Rename {
                                        from: join_remote(&pane.path, &old),
                                        to: join_remote(&pane.path, &new),
                                    });
                                }
                            }));
                            close = true;
                        }
                        if ui.button(tr("Cancelar")).clicked() {
                            close = true;
                        }
                    });
                }
                Dialog::ConfirmDelete { place, names } => {
                    ui.heading(tr("Eliminar del servidor"));
                    if self.left.is_some() {
                        ui.label(trf!(
                            "Se eliminarán definitivamente {count} elemento(s) de {host}:",
                            count = names.len(),
                            host = host(*place)
                        ));
                    } else {
                        ui.label(trf!(
                            "Se eliminarán definitivamente {count} elemento(s) del servidor \
                             remoto:",
                            count = names.len()
                        ));
                    }
                    egui::ScrollArea::vertical()
                        .max_height(140.0)
                        .show(ui, |ui| {
                            for (name, is_dir) in names.iter() {
                                let name = mask::names(name);
                                ui.label(if *is_dir {
                                    trf!("📁 {name}  (con todo su contenido)", name)
                                } else {
                                    format!("📄 {name}")
                                });
                            }
                        });
                    ui.horizontal(|ui| {
                        if ui
                            .button(
                                RichText::new(tr("Eliminar")).color(ui.visuals().error_fg_color),
                            )
                            .clicked()
                        {
                            let (place, names) = (*place, names.clone());
                            after = Some(Box::new(move |this| this.remove(place, names)));
                            close = true;
                        }
                        if ui.button(tr("Cancelar")).clicked() {
                            close = true;
                        }
                    });
                }
                Dialog::Permissions {
                    place,
                    name,
                    is_dir,
                    known,
                    mode,
                    text,
                    recursive,
                } => {
                    ui.heading(tr("Permisos"));
                    ui.label(trf!("«{name}»", name = mask::names(name)));
                    if !*known {
                        ui.label(
                            RichText::new(tr(
                                "No se conocen sus permisos actuales (si es un enlace, se \
                                 cambian los de su destino).",
                            ))
                            .weak(),
                        );
                    }
                    egui::Grid::new("sftp_permissions")
                        .num_columns(4)
                        .spacing([18.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("");
                            ui.label(tr("Lectura"));
                            ui.label(tr("Escritura"));
                            ui.label(tr("Ejecución"));
                            ui.end_row();
                            for (who, shift) in
                                [(tr("Dueño"), 6), (tr("Grupo"), 3), (tr("Otros"), 0)]
                            {
                                ui.label(who);
                                for bit in [4, 2, 1] {
                                    let mask = bit << shift;
                                    let mut on = *mode & mask != 0;
                                    if ui.checkbox(&mut on, "").changed() {
                                        *mode ^= mask;
                                        *text = mode_octal(*mode);
                                    }
                                }
                                ui.end_row();
                            }
                        });
                    let mut valid = true;
                    ui.horizontal(|ui| {
                        ui.label(tr("Octal:"));
                        let resp = ui.add(egui::TextEdit::singleline(text).desired_width(70.0));
                        match parse_mode(text) {
                            Some(parsed) => {
                                if resp.changed() {
                                    *mode = parsed;
                                }
                                ui.label(RichText::new(mode_text(parsed)).monospace());
                            }
                            None => {
                                valid = false;
                                ui.colored_label(ui.visuals().error_fg_color, tr("no es válido"));
                            }
                        }
                    });
                    if *is_dir {
                        ui.checkbox(recursive, tr("Aplicar también a todo su contenido"));
                    }
                    let enter = modal::pressed(ui, egui::Key::Enter);
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(valid, egui::Button::new(tr("Aplicar")))
                            .clicked()
                            || (enter && valid)
                        {
                            let (place, name, mode) = (*place, name.clone(), *mode);
                            let recursive = *recursive && *is_dir;
                            after = Some(Box::new(move |this| {
                                if let Some(pane) = this.pane(place) {
                                    let _ = pane.client.cmd.send(SftpCmd::Chmod {
                                        path: join_remote(&pane.path, &name),
                                        mode,
                                        recursive,
                                    });
                                }
                            }));
                            close = true;
                        }
                        if ui.button(tr("Cancelar")).clicked() {
                            close = true;
                        }
                    });
                }
                Dialog::Sync(sync) => {
                    ui.heading(tr("Sincronizar carpetas"));
                    egui::Grid::new("sftp_sync_roots")
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label(tr("Local:"));
                            let local = sync.local.display().to_string();
                            let path = |path: &str| {
                                let shown = RichText::new(mask::names(path)).monospace();
                                egui::Label::new(shown).truncate()
                            };
                            ui.add(path(&local));
                            ui.end_row();
                            ui.label(tr("Remoto:"));
                            ui.add(path(&sync.remote));
                            ui.end_row();
                        });
                    ui.separator();
                    if let Some(error) = &sync.error {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            trf!(
                                "No se pudieron comparar las carpetas: {error}",
                                error = mask::message(error)
                            ),
                        );
                        if ui.button(tr("Cerrar")).clicked() {
                            close = true;
                        }
                    } else if sync.scan.is_none() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr("Comparando las dos carpetas…"));
                        });
                        let current = RichText::new(mask::names(&sync.current)).weak();
                        ui.add(egui::Label::new(current).truncate());
                        if ui.button(tr("Cancelar")).clicked() {
                            close = true;
                        }
                    } else if let Some(confirmed) = sync_plan_ui(ui, sync) {
                        if confirmed {
                            let items: Vec<SyncItem> = sync
                                .plan
                                .iter()
                                .filter(|item| item.op != SyncOp::None)
                                .cloned()
                                .collect();
                            let (local, remote) = (sync.local.clone(), sync.remote.clone());
                            after =
                                Some(Box::new(move |this| this.start_sync(local, remote, items)));
                        }
                        close = true;
                    }
                }
                Dialog::Hosts(picker) => match self.host_picker_ui(ui, picker) {
                    Some(Some(choice)) => {
                        after = Some(Box::new(move |this| this.choose_left(choice)));
                        close = true;
                    }
                    Some(None) => close = true,
                    None => {}
                },
                Dialog::Bookmark {
                    place,
                    path,
                    name,
                    existing,
                    focused,
                } => {
                    let remote = *place != Place::Local;
                    if let Some(outcome) =
                        bookmarks::dialog_ui(ui, remote, path, name, *existing, focused)
                    {
                        let (place, path) = (*place, path.clone());
                        after = Some(Box::new(move |this| {
                            this.bookmark_outcome(place, &path, outcome)
                        }));
                        close = true;
                    }
                }
            }
            if modal::pressed(ui, egui::Key::Escape) {
                close = true;
            }
        });
        if close {
            // Una comparación a medias no tiene a quién entregar el resultado.
            if let Dialog::Sync(sync) = &dialog
                && sync.scan.is_none()
                && sync.error.is_none()
            {
                let _ = self.remote.client.cmd.send(SftpCmd::Cancel(sync.id));
            }
        } else {
            self.dialog = Some(dialog);
        }
        if let Some(f) = after {
            f(self);
        }
    }
}

/// Texto de una transferencia terminada: lo principal y, separado por
/// comas, lo que haya que añadir.
fn finished_text(
    kind: TransferKind,
    done: u64,
    stats: &TransferStats,
    reason: Option<&str>,
) -> String {
    let mut parts = vec![match kind {
        TransferKind::ToLeft | TransferKind::ToRight
            if stats.copied == 0 && stats.skipped == 0 && stats.failed > 0 =>
        {
            tr("No se ha copiado nada").to_string()
        }
        TransferKind::Sync | TransferKind::ToLeft | TransferKind::ToRight => trf!(
            "Completada: {copied} ({size})",
            copied = counted(stats.copied, mark!("{n} copiado"), mark!("{n} copiados")),
            size = format_size(stats.bytes)
        ),
        _ if stats.copied == 0 && stats.skipped > 0 => tr("Omitida").to_string(),
        _ => trf!("Completada ({size})", size = format_size(done)),
    }];
    if stats.resumed > 0 {
        // Al reanudar solo viaja lo que faltaba.
        parts.push(trf!(
            "reanudada: faltaban {size}",
            size = format_size(stats.bytes)
        ));
    }
    if stats.skipped > 0 && stats.copied > 0 {
        parts.push(counted(
            stats.skipped,
            mark!("{n} omitido"),
            mark!("{n} omitidos"),
        ));
    }
    if stats.deleted > 0 {
        parts.push(counted(
            stats.deleted,
            mark!("{n} borrado"),
            mark!("{n} borrados"),
        ));
    }
    if stats.failed > 0 {
        parts.push(failures_text(stats.failed, reason));
    }
    parts.join(", ")
}

/// «Eliminados 3 elementos» y, si algo ha fallado, cuántos y por qué.
fn removed_text(done: u32, failed: u32, reason: Option<&str>) -> String {
    let mut parts = vec![if done == 0 && failed > 0 {
        tr("No se ha eliminado nada").to_string()
    } else {
        counted(
            done,
            mark!("Eliminado {n} elemento"),
            mark!("Eliminados {n} elementos"),
        )
    }];
    if failed > 0 {
        parts.push(failures_text(failed, reason));
    }
    parts.join(", ")
}

/// Un aviso con fallos: subrayado para que se vea que se puede pulsar, con
/// los primeros motivos al pasar el ratón. `true` si se ha pulsado.
fn clickable_issues(ui: &mut egui::Ui, text: RichText, issues: &Issues) -> bool {
    let label = egui::Label::new(text.underline()).sense(egui::Sense::click());
    ui.add(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_ui(|ui| {
            ui.set_max_width(560.0);
            issues.list_ui(ui, 6);
            ui.label(RichText::new(tr("Púlsalo para ver la lista entera")).weak());
        })
        .clicked()
}

/// «1 con error: no se puede escribir» o «4 con errores».
fn failures_text(failed: u32, reason: Option<&str>) -> String {
    match reason {
        Some(reason) if failed == 1 => trf!("1 con error: {motivo}", motivo = reason),
        _ => counted(failed, mark!("{n} con error"), mark!("{n} con errores")),
    }
}

/// «1 fichero», «3 ficheros»: la frase del singular o la del plural (sin
/// traducir), con el número en su hueco `{n}`.
fn counted(n: u32, one: &str, many: &str) -> String {
    crate::i18n::render(tr(if n == 1 { one } else { many }), &[("n", &n)])
}

fn files_text(n: u32) -> String {
    counted(n, mark!("{n} fichero"), mark!("{n} ficheros"))
}

fn dirs_text(n: u32) -> String {
    counted(n, mark!("{n} carpeta"), mark!("{n} carpetas"))
}

/// «3 ficheros y 1 carpeta».
fn count_text(files: u32, dirs: u32) -> String {
    let files = files_text(files);
    match dirs {
        0 => files,
        _ => trf!("{files} y {dirs}", files, dirs = dirs_text(dirs)),
    }
}

/// Por qué un elemento del plan se copia, se borra o se deja como está.
fn sync_reason(item: &SyncItem) -> &'static str {
    use SyncOp::*;
    use SyncState::*;
    match (item.state, item.op) {
        (OnlyLocal, Upload) | (OnlyRemote, Download) => tr("nuevo"),
        (OnlyLocal, DeleteLocal) | (OnlyRemote, DeleteRemote) => tr("sobra: se borra"),
        (OnlyLocal, _) => tr("solo en local"),
        (OnlyRemote, _) => tr("solo en el servidor"),
        (LocalNewer, Upload) => tr("más reciente en local"),
        (LocalNewer, _) => tr("más reciente en local: no se toca"),
        (RemoteNewer, Download) => tr("más reciente en el servidor"),
        (RemoteNewer, _) => tr("más reciente en el servidor: no se toca"),
        (Differ, None) => tr("misma fecha y distinto tamaño: no se toca"),
        (Differ, _) => tr("distinto tamaño"),
        (TypeConflict, _) => tr("fichero en un lado y carpeta en el otro: no se toca"),
        (Ignored, _) if item.is_dir => tr("contiene algo que no se sincroniza: no se borra"),
        (Ignored, _) => tr("enlace o fichero especial: no se sincroniza"),
        (Equal, _) => tr("igual"),
    }
}

/// Plan de sincronización: modo, resumen y lista de lo que se haría.
/// Devuelve `Some(true)` cuando el usuario lo confirma y `Some(false)`
/// cuando lo descarta.
fn sync_plan_ui(ui: &mut egui::Ui, sync: &mut SyncDialog) -> Option<bool> {
    let error_color = ui.visuals().error_fg_color;
    let mut mode_changed = false;
    ui.horizontal(|ui| {
        for (mode, label) in [
            (SyncMode::Upload, tr("Local ➡ remoto")),
            (SyncMode::Download, tr("Remoto ➡ local")),
            (SyncMode::Both, tr("En los dos sentidos")),
        ] {
            mode_changed |= ui.radio_value(&mut sync.mode, mode, label).changed();
        }
    });
    if mode_changed {
        // Al cambiar de sentido cambia lo que se borraría: hay que volver
        // a pedirlo a propósito.
        sync.delete = false;
        sync.replan();
    }
    ui.label(
        RichText::new(match sync.mode {
            SyncMode::Upload => {
                tr("Sube lo que solo está en local y lo que en local es más reciente.")
            }
            SyncMode::Download => {
                tr("Descarga lo que solo está en el servidor y lo que allí es más reciente.")
            }
            SyncMode::Both => tr("Copia cada fichero hacia el lado donde falta o es más antiguo."),
        })
        .weak(),
    );

    let (files, dirs) = sync.extra;
    // De dónde se borra lo que sobra: del lado que recibe.
    let from_server = sync.mode == SyncMode::Upload;
    if sync.mode == SyncMode::Both {
        ui.add_enabled(
            false,
            egui::Checkbox::new(&mut false, tr("Borrar lo que sobra en el destino")),
        )
        .on_disabled_hover_text(tr(
            "Solo en los modos de un sentido: en los dos no sobra nada",
        ));
    } else {
        let count = count_text(files, dirs);
        let label = if from_server {
            trf!(
                "Borrar del servidor lo que no está en el origen: {count}",
                count
            )
        } else {
            trf!(
                "Borrar del equipo local lo que no está en el origen: {count}",
                count
            )
        };
        let checkbox = egui::Checkbox::new(&mut sync.delete, label);
        if ui.add_enabled(files + dirs > 0, checkbox).changed() {
            sync.replan();
        }
    }
    let summary = sync.summary;
    if sync.delete {
        let count = count_text(summary.delete_files, summary.delete_dirs);
        let warning = if from_server {
            trf!(
                "Se BORRARÁN del servidor {count}. No se puede deshacer.",
                count
            )
        } else {
            trf!(
                "Se BORRARÁN del equipo local {count}. No se puede deshacer.",
                count
            )
        };
        ui.label(RichText::new(warning).color(error_color).strong());
    }
    ui.separator();

    egui::Grid::new("sftp_sync_summary")
        .num_columns(2)
        .spacing([18.0, 4.0])
        .show(ui, |ui| {
            let files = |n: u32, bytes: u64| match n {
                0 => tr("nada").to_string(),
                _ => format!("{} ({})", count_text(n, 0), format_size(bytes)),
            };
            ui.label(tr("⬆ Subir"));
            ui.label(files(summary.upload, summary.upload_bytes));
            ui.end_row();
            ui.label(tr("⬇ Descargar"));
            ui.label(files(summary.download, summary.download_bytes));
            ui.end_row();
            if summary.make_dirs > 0 {
                ui.label(tr("📁 Crear"));
                ui.label(dirs_text(summary.make_dirs));
                ui.end_row();
            }
            ui.label(tr("🗑 Borrar"));
            if sync.delete {
                let text = count_text(summary.delete_files, summary.delete_dirs);
                ui.label(RichText::new(text).color(error_color).strong());
            } else {
                ui.label(tr("nada"));
            }
            ui.end_row();
            ui.label(tr("Iguales"));
            ui.label(count_text(summary.equal, 0));
            ui.end_row();
            ui.label(tr("Solo en un lado"));
            ui.label(trf!(
                "{local} en local, {remote} en el servidor",
                local = summary.only_local,
                remote = summary.only_remote
            ));
            ui.end_row();
            if summary.untouched > 0 {
                ui.label(tr("Distintos sin tocar"));
                ui.label(count_text(summary.untouched, 0))
                    .on_hover_text(tr("Más abajo se indica el motivo de cada uno"));
                ui.end_row();
            }
            if summary.ignored > 0 {
                ui.label(tr("No se sincronizan"));
                ui.label(trf!(
                    "{count} (enlaces, ficheros especiales o lo que cuelga de ellos)",
                    count = summary.ignored
                ));
                ui.end_row();
            }
        });
    ui.separator();

    let row_height = ui.text_style_height(&egui::TextStyle::Body) + 2.0;
    egui::ScrollArea::vertical()
        .id_salt("sftp_sync_plan")
        .max_height(220.0)
        .auto_shrink([false, true])
        .show_rows(ui, row_height, sync.listed.len(), |ui, range| {
            for &index in &sync.listed[range] {
                let item = &sync.plan[index];
                let (icon, color) = match item.op {
                    SyncOp::Upload => ("⬆", ui.visuals().text_color()),
                    SyncOp::Download => ("⬇", ui.visuals().text_color()),
                    SyncOp::DeleteLocal | SyncOp::DeleteRemote => ("🗑", error_color),
                    SyncOp::None => ("•", ui.visuals().weak_text_color()),
                };
                let width = ui.available_width();
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(width, row_height), egui::Sense::hover());
                let font = egui::TextStyle::Body.resolve(ui.style());
                let mut reason = sync_reason(item).to_string();
                if item.size > 0 {
                    reason = format!("{}   {reason}", format_size(item.size));
                }
                let reason_rect = ui.painter().text(
                    egui::pos2(rect.max.x - 4.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    reason,
                    egui::FontId::proportional(font.size - 1.5),
                    ui.visuals().weak_text_color(),
                );
                // La ruta, recortada para no pisar el motivo.
                let path_rect = egui::Rect::from_min_max(
                    rect.min,
                    egui::pos2(reason_rect.min.x - 10.0, rect.max.y),
                );
                let slash = if item.is_dir { "/" } else { "" };
                ui.painter().with_clip_rect(path_rect).text(
                    egui::pos2(rect.min.x + 4.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("{icon} {}{slash}", item.path),
                    font,
                    color,
                );
            }
        });
    if sync.listed.is_empty() {
        ui.label(RichText::new(tr("Las dos carpetas tienen lo mismo.")).weak());
    }
    ui.separator();

    let mut outcome = None;
    let nothing = summary.nothing_to_do();
    ui.horizontal(|ui| {
        let label = if sync.delete {
            RichText::new(tr("Sincronizar y borrar")).color(error_color)
        } else {
            RichText::new(tr("Sincronizar"))
        };
        if ui.add_enabled(!nothing, egui::Button::new(label)).clicked() {
            outcome = Some(true);
        }
        if ui.button(tr("Cancelar")).clicked() {
            outcome = Some(false);
        }
        if nothing {
            ui.label(RichText::new(tr("No hay nada que copiar ni borrar.")).weak());
        }
    });
    outcome
}

/// La vista funcionando sin ventana: los fotogramas se ejecutan a mano, se
/// pulsa sobre los textos que pinta y el cliente SFTP es de mentira (se ve
/// lo que la vista le manda y se le entregan los eventos a mano).
#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc::Sender;

    use tokio::sync::mpsc::UnboundedReceiver;
    use tokio::sync::oneshot;

    use super::*;
    use crate::sftp::compare::Checksums;
    use crate::sftp::{RemoteEntry, RemoteTarget, SyncFile, SyncTree};

    #[derive(Debug)]
    struct Dropped(PathBuf);

    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }

        fn bytes(&self) -> Result<Vec<u8>, String> {
            Err("no se lee en las pruebas".into())
        }
    }

    fn dropped(path: &str) -> egui::DroppedFileHandle {
        Arc::new(Dropped(PathBuf::from(path)))
    }

    fn hovered(path: &str) -> egui::HoveredFile {
        egui::HoveredFile {
            path: Some(PathBuf::from(path)),
            ..Default::default()
        }
    }

    struct Harness {
        ctx: egui::Context,
        view: SftpView,
        cmds: UnboundedReceiver<SftpCmd>,
        events: Sender<SftpEvent>,
        /// Textos pintados en el último fotograma y dónde.
        texts: Vec<(String, egui::Rect)>,
        size: egui::Vec2,
        time: f64,
        /// Hay otra ventana de la aplicación abierta encima de la vista.
        other_window: bool,
        /// Hay una pregunta encima (la contraseña de otra conexión).
        question: bool,
    }

    fn entry(name: &str, is_dir: bool, is_symlink: bool, permissions: u32) -> RemoteEntry {
        RemoteEntry {
            name: name.to_string(),
            is_dir,
            is_symlink,
            size: 1234,
            mtime: Some(1_700_000_000),
            permissions: Some(permissions),
        }
    }

    impl Harness {
        /// Vista recién creada, aún conectando.
        fn connecting() -> Self {
            let (cmd, cmds) = tokio::sync::mpsc::unbounded_channel();
            let (events, rx) = std::sync::mpsc::channel();
            let client = SftpClient {
                cmd,
                events: rx,
                algorithms: Default::default(),
            };
            Self {
                ctx: egui::Context::default(),
                view: SftpView::new(client),
                cmds,
                events,
                texts: vec![],
                size: egui::vec2(1200.0, 800.0),
                time: 0.0,
                other_window: false,
                question: false,
            }
        }

        /// Vista conectada, viendo `/srv/datos`.
        fn new() -> Self {
            let mut h = Self::connecting();
            h.event(SftpEvent::Ready {
                home: "/srv/datos".into(),
            });
            h.event(SftpEvent::Listing {
                path: "/srv/datos".into(),
                entries: vec![
                    entry("carpeta-remota", true, false, 0o40755),
                    entry("enlace-remoto", false, true, 0o120777),
                    entry("script-remoto.sh", false, false, 0o100644),
                ],
            });
            h.settle();
            assert!(matches!(h.sent()[..], [SftpCmd::List(_)]));
            h
        }

        fn event(&mut self, event: SftpEvent) {
            self.events.send(event).unwrap();
        }

        fn frame_with(&mut self, edit: impl FnOnce(&mut egui::RawInput)) {
            self.time += 1.0 / 60.0;
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
                time: Some(self.time),
                ..Default::default()
            };
            edit(&mut input);
            let (view, other_window) = (&mut self.view, self.other_window);
            let question = self.question;
            let mut output = self.ctx.run_ui(input, |ui| {
                view.ui(ui);
                if other_window {
                    egui::Window::new("Otra ventana").show(ui.ctx(), |ui| ui.label("…"));
                }
                if question {
                    let modal = egui::Modal::new(egui::Id::unique("question"));
                    modal.show(ui.ctx(), |ui| ui.text_edit_singleline(&mut String::new()));
                }
            });
            output.textures_delta.clear();
            fn collect(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        let rect = text.galley.rect.translate(text.pos.to_vec2());
                        out.push((text.galley.text().to_string(), rect));
                    }
                    egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
                    _ => {}
                }
            }
            self.texts.clear();
            for clipped in &output.shapes {
                collect(&clipped.shape, &mut self.texts);
            }
        }

        fn frame(&mut self) {
            self.frame_with(|_| {});
        }

        /// Unos cuantos fotogramas: lo recién abierto termina de colocarse.
        fn settle(&mut self) {
            for _ in 0..4 {
                self.frame();
            }
        }

        fn sees(&self, text: &str) -> bool {
            self.texts.iter().any(|(t, _)| t.contains(text))
        }

        /// Dónde está pintado un texto: el que coincide entero o, si no,
        /// uno que lo contenga.
        fn rect_of(&self, text: &str) -> egui::Rect {
            // De atrás adelante: lo último pintado es lo que queda encima.
            let mut texts = self.texts.iter().rev();
            let exact = texts.clone().find(|(t, _)| t == text);
            let found = exact.or_else(|| texts.find(|(t, _)| t.contains(text)));
            match found {
                Some((_, rect)) => *rect,
                None => panic!("no se ve {text:?} entre {:?}", self.all_texts()),
            }
        }

        fn all_texts(&self) -> Vec<&str> {
            self.texts.iter().map(|(t, _)| t.as_str()).collect()
        }

        fn click_at(&mut self, pos: egui::Pos2, button: egui::PointerButton) {
            self.click_at_with(pos, button, egui::Modifiers::NONE);
        }

        fn click_at_with(
            &mut self,
            pos: egui::Pos2,
            button: egui::PointerButton,
            modifiers: egui::Modifiers,
        ) {
            // Separado del clic anterior, para que no cuente como doble.
            self.time += 1.0;
            let press = move |pressed| egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            };
            self.frame_with(|i| {
                i.events.push(egui::Event::ModifiersChanged(modifiers));
                i.events.push(egui::Event::PointerMoved(pos));
            });
            self.frame_with(|i| i.events.push(press(true)));
            self.frame_with(|i| i.events.push(press(false)));
            self.frame_with(|i| {
                let none = egui::Modifiers::NONE;
                i.events.push(egui::Event::ModifiersChanged(none));
            });
            self.settle();
        }

        fn click(&mut self, text: &str) {
            let pos = self.rect_of(text).center();
            self.click_at(pos, egui::PointerButton::Primary);
        }

        fn right_click(&mut self, text: &str) {
            let pos = self.rect_of(text).center();
            self.click_at(pos, egui::PointerButton::Secondary);
        }

        fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
            let event = |pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            };
            self.frame_with(|i| {
                i.events.push(egui::Event::ModifiersChanged(modifiers));
                i.events.push(event(true));
            });
            self.frame_with(|i| {
                i.events.push(event(false));
                let none = egui::Modifiers::NONE;
                i.events.push(egui::Event::ModifiersChanged(none));
            });
            self.settle();
        }

        /// Sustituye el contenido del campo de texto que tiene el foco.
        fn retype(&mut self, text: &str) {
            self.key(egui::Key::A, egui::Modifiers::COMMAND);
            self.frame_with(|i| i.events.push(egui::Event::Text(text.to_string())));
            self.settle();
        }

        /// Órdenes que la vista ha mandado al cliente desde la última vez.
        fn sent(&mut self) -> Vec<SftpCmd> {
            std::iter::from_fn(|| self.cmds.try_recv().ok()).collect()
        }

        /// Hace llegar a la vista la pregunta de una transferencia.
        fn conflict(
            &mut self,
            id: u64,
            source_size: u64,
            dest_size: u64,
            multiple: bool,
        ) -> oneshot::Receiver<ConflictAnswer> {
            let (reply, answer) = oneshot::channel();
            self.event(SftpEvent::Conflict(Conflict {
                id,
                upload: true,
                path: format!("/srv/datos/fichero-{id}"),
                source_size,
                dest_size,
                multiple,
                reply,
            }));
            self.settle();
            answer
        }

        /// Suelta ficheros sobre la vista y devuelve los identificadores de
        /// las subidas que lanza.
        fn drop_files(&mut self, paths: &[&str]) -> Vec<u64> {
            self.frame_with(|i| i.dropped_files = paths.iter().map(|p| dropped(p)).collect());
            self.settle();
            self.sent()
                .into_iter()
                .map(|cmd| match cmd {
                    SftpCmd::Upload { id, .. } => id,
                    _ => panic!("se esperaba una subida"),
                })
                .collect()
        }
    }

    #[test]
    fn dropped_files_are_uploaded_to_the_visible_remote_folder() {
        let mut h = Harness::new();
        // Mientras se arrastra por encima se indica adónde irá, sin subir.
        h.frame_with(|i| i.hovered_files.push(hovered("/tmp/x/informe.pdf")));
        assert!(
            h.sees("Suelta para subir a /srv/datos"),
            "{:?}",
            h.all_texts()
        );
        assert!(h.sent().is_empty());
        h.frame();
        assert!(!h.sees("Suelta para subir"));

        // Al soltar: una subida por cada cosa, a la carpeta remota visible
        // y preguntando si el destino ya existe.
        h.frame_with(|i| {
            i.dropped_files = vec![dropped("/tmp/x/informe.pdf"), dropped("/tmp/x/carpeta")];
        });
        let sent = h.sent();
        let uploads: Vec<(&Path, &str)> = sent
            .iter()
            .map(|cmd| match cmd {
                SftpCmd::Upload {
                    local,
                    remote,
                    on_conflict: OnConflict::Ask,
                    ..
                } => (local.as_path(), remote.as_str()),
                _ => panic!("se esperaba una subida"),
            })
            .collect();
        assert_eq!(
            uploads,
            [
                (Path::new("/tmp/x/informe.pdf"), "/srv/datos/informe.pdf"),
                (Path::new("/tmp/x/carpeta"), "/srv/datos/carpeta"),
            ]
        );
        // Las dos van en el mismo lote y aparecen en la cola.
        assert_eq!(h.view.transfers.len(), 2);
        assert_eq!(h.view.transfers[0].batch, h.view.transfers[1].batch);
        h.settle();
        assert!(h.sees("informe.pdf") && h.sees("Transferencias"));
        // Lo soltado no se vuelve a subir en los fotogramas siguientes.
        assert!(h.sent().is_empty());

        // Algo sin nombre (la raíz) no se puede subir: se avisa.
        assert!(h.drop_files(&["/"]).is_empty());
        assert!(h.sees("No se puede subir /"));
    }

    #[test]
    fn drops_only_count_when_the_view_is_ready_and_uncovered() {
        let file = "/tmp/x/informe.pdf";
        let hover_and_drop = |h: &mut Harness| {
            h.frame_with(|i| i.hovered_files.push(hovered(file)));
            let hint = h.sees("Suelta para subir");
            (hint, h.drop_files(&[file]).len())
        };

        // Conectando todavía.
        let mut h = Harness::connecting();
        h.settle();
        assert_eq!(hover_and_drop(&mut h), (false, 0));
        // Conexión cerrada.
        h.event(SftpEvent::Closed(None));
        h.settle();
        assert_eq!(hover_and_drop(&mut h), (false, 0));

        // Con un diálogo de la vista abierto.
        let mut h = Harness::new();
        h.view.dialog = Some(Dialog::Mkdir {
            place: Place::Right,
            name: String::new(),
            focused: false,
        });
        h.settle();
        assert_eq!(hover_and_drop(&mut h), (false, 0));
        h.view.dialog = None;
        h.settle();
        assert_eq!(hover_and_drop(&mut h), (true, 1));

        // Con otra ventana encima (la de temas también acepta ficheros).
        h.other_window = true;
        h.settle();
        assert_eq!(hover_and_drop(&mut h), (false, 0));
        h.other_window = false;
        h.settle();
        assert_eq!(hover_and_drop(&mut h), (true, 1));
    }

    #[test]
    fn conflicts_are_asked_and_answers_apply_to_the_whole_batch() {
        let mut h = Harness::new();
        let ids = h.drop_files(&["/tmp/x/a.bin", "/tmp/x/b.bin", "/tmp/x/c.bin"]);
        let all = "Hacer lo mismo con los demás de esta transferencia";

        // Destino más pequeño: se ofrece reanudar.
        let mut first = h.conflict(ids[0], 3000, 1000, false);
        assert!(h.sees("El fichero ya existe") && h.sees("/srv/datos/fichero-"));
        assert!(h.sees("Origen: 2.9 KB") && h.sees("Destino: 1000 B"));
        assert!(first.try_recv().is_err());
        h.click(all);
        h.click("Reanudar");
        let answer = ConflictAnswer {
            choice: ConflictChoice::Resume,
            all: true,
        };
        assert_eq!(first.try_recv(), Ok(answer));
        assert!(!h.sees("El fichero ya existe"));

        // Otra subida del mismo lote: la respuesta ya está dada.
        let mut second = h.conflict(ids[1], 500, 100, false);
        assert_eq!(second.try_recv(), Ok(answer));
        assert!(!h.sees("El fichero ya existe"));

        // «Reanudar» no vale para un destino que no es más pequeño: se
        // pregunta, sin esa opción y con la casilla otra vez desmarcada.
        let mut third = h.conflict(ids[2], 500, 500, false);
        assert!(h.sees("El fichero ya existe") && !h.sees("Reanudar"));
        assert!(!h.view.conflict_all);
        h.click("Omitir");
        let skip = ConflictAnswer {
            choice: ConflictChoice::Skip,
            all: false,
        };
        assert_eq!(third.try_recv(), Ok(skip));

        // Un fichero suelto no tiene «demás»: no hay casilla. Escape lo
        // deja como está.
        let ids = h.drop_files(&["/tmp/x/solo.bin"]);
        let mut single = h.conflict(ids[0], 500, 500, false);
        assert!(h.sees("Sustituir") && !h.sees(all));
        h.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert_eq!(single.try_recv(), Ok(skip));
        // …pero una carpeta sí, aunque sea una sola transferencia.
        let ids = h.drop_files(&["/tmp/x/carpeta"]);
        let mut folder = h.conflict(ids[0], 500, 500, true);
        assert!(h.sees(all));
        h.click("Sustituir");
        let replace = ConflictAnswer {
            choice: ConflictChoice::Replace,
            all: false,
        };
        assert_eq!(folder.try_recv(), Ok(replace));
    }

    #[test]
    fn queued_conflicts_follow_an_answer_for_all_and_cancel_stops_the_batch() {
        let mut h = Harness::new();
        let ids = h.drop_files(&["/tmp/x/a.bin", "/tmp/x/b.bin", "/tmp/x/c.bin"]);
        // Tres preguntas a la vez: se enseña la primera y las otras esperan.
        let mut answers: Vec<_> = ids.iter().map(|&id| h.conflict(id, 9, 9, false)).collect();
        assert_eq!(h.view.conflicts.len(), 3);
        h.click("Hacer lo mismo con los demás de esta transferencia");
        h.click("Sustituir");
        let replace = ConflictAnswer {
            choice: ConflictChoice::Replace,
            all: true,
        };
        for answer in &mut answers {
            assert_eq!(answer.try_recv(), Ok(replace));
        }
        assert!(h.view.conflicts.is_empty() && !h.sees("El fichero ya existe"));

        // «Cancelar» cancela todas las del lote y deja sin respuesta la
        // pregunta (con lo que su transferencia también se cancela).
        let ids = h.drop_files(&["/tmp/x/d.bin", "/tmp/x/e.bin"]);
        let mut pending = h.conflict(ids[0], 9, 9, false);
        h.click("Cancelar");
        let mut cancelled: Vec<u64> = h
            .sent()
            .iter()
            .map(|cmd| match cmd {
                SftpCmd::Cancel(id) => *id,
                _ => panic!("se esperaba una cancelación"),
            })
            .collect();
        cancelled.sort();
        cancelled.dedup();
        assert_eq!(cancelled, ids);
        assert_eq!(
            pending.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        );

        // Si la transferencia termina (o se cancela) antes de contestar, la
        // pregunta se retira.
        let ids = h.drop_files(&["/tmp/x/f.bin"]);
        let _pending = h.conflict(ids[0], 9, 9, false);
        assert!(h.sees("El fichero ya existe"));
        h.event(SftpEvent::TransferFinished {
            id: ids[0],
            error: Some("Cancelado".into()),
            stats: TransferStats::default(),
        });
        h.settle();
        assert!(!h.sees("El fichero ya existe") && h.sees("Error: Cancelado"));
        assert!(matches!(h.sent()[..], [SftpCmd::List(_)]));

        // Al cerrar la vista con una pregunta pendiente, la transferencia
        // se entera: no se queda esperando.
        let ids = h.drop_files(&["/tmp/x/g.bin"]);
        let mut pending = h.conflict(ids[0], 9, 9, false);
        drop(h);
        assert_eq!(
            pending.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        );
    }

    #[test]
    fn permissions_dialog_keeps_boxes_and_octal_in_sync() {
        let mut h = Harness::new();
        // La lista remota enseña los permisos de cada entrada.
        assert!(h.sees("rw-r--r--") && h.sees("rwxr-xr-x"));

        // Menú contextual de una entrada y, en él, «Permisos…».
        h.right_click("script-remoto.sh");
        let selected: Vec<_> = h.view.remote.sel.iter().collect();
        assert_eq!(selected, ["script-remoto.sh"]);
        h.click("Permisos…");
        let state = |h: &Harness| match &h.view.dialog {
            Some(Dialog::Permissions { mode, text, .. }) => (*mode, text.clone()),
            _ => panic!("no está abierto el diálogo de permisos"),
        };
        assert_eq!(state(&h), (0o644, "644".to_string()));
        assert!(h.sees("«script-remoto.sh»") && h.sees("Lectura") && h.sees("Otros"));
        // Un fichero no tiene contenido al que aplicarlo.
        assert!(!h.sees("Aplicar también"));

        // Marcar una casilla actualiza el octal…
        let cell = |h: &Harness, who: &str, what: &str| {
            egui::pos2(h.rect_of(what).min.x + 9.0, h.rect_of(who).center().y)
        };
        let pos = cell(&h, "Dueño", "Ejecución");
        h.click_at(pos, egui::PointerButton::Primary);
        assert_eq!(state(&h), (0o744, "744".to_string()));
        assert!(h.sees("rwxr--r--"));
        let pos = cell(&h, "Otros", "Lectura");
        h.click_at(pos, egui::PointerButton::Primary);
        assert_eq!(state(&h), (0o740, "740".to_string()));

        // …y escribir el octal, las casillas.
        h.click("740");
        h.retype("600");
        assert_eq!(state(&h).0, 0o600);
        assert!(h.sees("rw-------"));
        // Un valor a medias o imposible no cambia nada ni se puede aplicar.
        h.retype("68");
        assert_eq!(state(&h), (0o600, "68".to_string()));
        assert!(h.sees("no es válido"));
        h.key(egui::Key::Enter, egui::Modifiers::NONE);
        assert!(h.view.dialog.is_some() && h.sent().is_empty());
        // También vale como lo escribe `ls`, y los bits especiales.
        h.click("68");
        h.retype("rwxr-x---");
        assert_eq!(state(&h).0, 0o750);
        h.retype("4755");
        assert_eq!(state(&h).0, 0o4755);
        assert!(h.sees("rwsr-xr-x"));
        // Las casillas conservan los bits especiales.
        let pos = cell(&h, "Otros", "Ejecución");
        h.click_at(pos, egui::PointerButton::Primary);
        assert_eq!(state(&h), (0o4754, "4754".to_string()));

        h.click("Aplicar");
        assert!(h.view.dialog.is_none());
        assert!(matches!(
            &h.sent()[..],
            [SftpCmd::Chmod { path, mode: 0o4754, recursive: false }]
                if path == "/srv/datos/script-remoto.sh"
        ));

        // En una carpeta se puede aplicar también a su contenido.
        h.right_click("carpeta-remota");
        h.click("Permisos…");
        assert_eq!(state(&h), (0o755, "755".to_string()));
        h.click("Aplicar también a todo su contenido");
        h.click("Aplicar");
        assert!(matches!(
            &h.sent()[..],
            [SftpCmd::Chmod { path, mode: 0o755, recursive: true }]
                if path == "/srv/datos/carpeta-remota"
        ));

        // De un enlace no se saben los permisos de su destino; y cancelar
        // no manda nada.
        h.view.open_permissions(Place::Right, "enlace-remoto");
        h.settle();
        assert!(h.sees("No se conocen sus permisos"));
        h.click("Cancelar");
        assert!(h.view.dialog.is_none() && h.sent().is_empty());
    }

    fn tree(files: &[(&str, u64, i64)], dirs: &[&str]) -> SyncTree {
        SyncTree {
            files: files
                .iter()
                .map(|&(path, size, mtime)| {
                    let mtime = Some(mtime);
                    (path.to_string(), SyncFile { size, mtime })
                })
                .collect(),
            dirs: dirs.iter().map(|d| d.to_string()).collect(),
            ..Default::default()
        }
    }

    fn sample_scan() -> SyncScan {
        SyncScan {
            local: tree(
                &[("igual.txt", 5, 100), ("nuevo.txt", 2048, 100)],
                &["solo-local"],
            ),
            remote: tree(
                &[("igual.txt", 5, 100), ("sobra/viejo.txt", 7, 100)],
                &["sobra"],
            ),
        }
    }

    impl Harness {
        /// Abre «Sincronizar…» y devuelve el identificador de la comparación.
        fn open_sync(&mut self) -> u64 {
            self.click("Sincronizar…");
            let local = self.view.local_path.clone();
            match &self.sent()[..] {
                [
                    SftpCmd::SyncScan {
                        id,
                        local: l,
                        remote,
                    },
                ] => {
                    assert_eq!((l, remote.as_str()), (&local, "/srv/datos"));
                    *id
                }
                _ => panic!("se esperaba una comparación"),
            }
        }

        fn scanned(&mut self, id: u64, result: Result<SyncScan, String>) {
            self.event(SftpEvent::SyncScanned { id, result });
            self.settle();
        }

        fn sync(&self) -> &SyncDialog {
            match &self.view.dialog {
                Some(Dialog::Sync(sync)) => sync,
                _ => panic!("no está abierto el diálogo de sincronización"),
            }
        }
    }

    #[test]
    fn sync_shows_the_plan_and_runs_it_only_when_confirmed() {
        let mut h = Harness::new();
        let id = h.open_sync();
        assert!(h.sees("Comparando las dos carpetas"));
        h.event(SftpEvent::Progress {
            id,
            done: 0,
            total: 0,
            current: "/srv/datos/sobra".into(),
        });
        h.settle();
        assert!(h.sees("/srv/datos/sobra"));

        h.scanned(id, Ok(sample_scan()));
        // Plan por defecto: de local a remoto y sin borrar nada.
        assert_eq!((h.sync().mode, h.sync().delete), (SyncMode::Upload, false));
        assert!(h.sees("1 fichero (2.0 KB)"), "{:?}", h.all_texts());
        assert!(h.sees("1 en local, 1 en el servidor"));
        assert!(h.sees("nuevo.txt") && h.sees("sobra/viejo.txt"));
        assert!(h.sees("solo en el servidor"));
        // Lo que se borraría está a la vista en la casilla, sin marcar.
        let delete = "Borrar del servidor lo que no está en el origen: 1 fichero y 1 carpeta";
        assert!(h.sees(delete) && !h.sees("Se BORRARÁN"));
        // Hasta aquí no se ha mandado hacer nada.
        assert!(h.sent().is_empty());

        // Al marcarla, el aviso y el botón lo dicen bien claro.
        h.click(delete);
        assert!(h.sync().delete);
        assert!(h.sees("Se BORRARÁN del servidor 1 fichero y 1 carpeta"));
        assert!(h.sees("Sincronizar y borrar") && h.sees("sobra: se borra"));

        // Cambiar de sentido la desmarca: lo que sobra ya es otra cosa.
        h.click("Remoto ➡ local");
        assert_eq!(
            (h.sync().mode, h.sync().delete),
            (SyncMode::Download, false)
        );
        assert!(!h.sees("Se BORRARÁN"));
        assert!(
            h.sees("Borrar del equipo local lo que no está en el origen: 1 fichero y 1 carpeta")
        );
        // En los dos sentidos no se puede borrar.
        h.click("En los dos sentidos");
        assert_eq!(h.sync().mode, SyncMode::Both);
        h.click("Borrar lo que sobra en el destino");
        assert!(!h.sync().delete && !h.sees("Se BORRARÁN"));
        let summary = h.sync().summary;
        assert_eq!((summary.upload, summary.download), (1, 1));

        // Se confirma el plan de subida, sin borrado.
        h.click("Local ➡ remoto");
        assert!(h.sent().is_empty());
        h.click("Sincronizar");
        assert!(h.view.dialog.is_none());
        let expected: Vec<SyncItem> = plan_sync(&sample_scan(), SyncMode::Upload, false)
            .into_iter()
            .filter(|item| item.op != SyncOp::None)
            .collect();
        assert_eq!(expected.len(), 2);
        let sent = h.sent();
        let sync_id = match &sent[..] {
            [
                SftpCmd::Sync {
                    id,
                    local,
                    remote,
                    items,
                },
            ] => {
                assert_eq!((local, remote.as_str()), (&h.view.local_path, "/srv/datos"));
                assert_eq!(items, &expected);
                *id
            }
            _ => panic!("se esperaba una sincronización"),
        };
        // Va a la cola de transferencias, con su progreso y su «Cancelar».
        h.event(SftpEvent::Progress {
            id: sync_id,
            done: 1024,
            total: 2048,
            current: "nuevo.txt".into(),
        });
        h.settle();
        assert!(h.sees("Sincronizar /srv/datos") && h.sees("1.0 KB / 2.0 KB"));
        h.click("Cancelar");
        assert!(matches!(h.sent()[..], [SftpCmd::Cancel(id)] if id == sync_id));
        // Al terminar se actualiza el panel remoto.
        let stats = TransferStats {
            bytes: 2048,
            copied: 1,
            ..Default::default()
        };
        h.event(SftpEvent::TransferFinished {
            id: sync_id,
            error: None,
            stats,
        });
        h.settle();
        assert!(h.sees("Completada: 1 copiado (2.0 KB)"));
        assert!(matches!(&h.sent()[..], [SftpCmd::List(path)] if path == "/srv/datos"));
    }

    #[test]
    fn sync_with_delete_and_ways_out_of_the_dialog() {
        // Con la casilla marcada, el plan que se ejecuta incluye el borrado.
        let mut h = Harness::new();
        let id = h.open_sync();
        h.scanned(id, Ok(sample_scan()));
        h.click("Borrar del servidor");
        h.click("Sincronizar y borrar");
        let sent = h.sent();
        let [SftpCmd::Sync { items, .. }] = &sent[..] else {
            panic!("se esperaba una sincronización");
        };
        let ops: Vec<(&str, SyncOp)> = items.iter().map(|i| (i.path.as_str(), i.op)).collect();
        assert_eq!(
            ops,
            [
                ("nuevo.txt", SyncOp::Upload),
                ("sobra", SyncOp::DeleteRemote),
                ("sobra/viejo.txt", SyncOp::DeleteRemote),
                ("solo-local", SyncOp::Upload),
            ]
        );

        // Cancelar el plan no hace nada.
        let id = h.open_sync();
        h.scanned(id, Ok(sample_scan()));
        h.click("Cancelar");
        assert!(h.view.dialog.is_none() && h.sent().is_empty());

        // Cerrar durante la comparación la cancela, y su resultado, si
        // llega tarde, se ignora.
        let id = h.open_sync();
        h.click("Cancelar");
        assert!(matches!(h.sent()[..], [SftpCmd::Cancel(of)] if of == id));
        h.scanned(id, Ok(sample_scan()));
        assert!(h.view.dialog.is_none());
        let id = h.open_sync();
        h.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(matches!(h.sent()[..], [SftpCmd::Cancel(of)] if of == id));

        // Un fallo al comparar se explica.
        let id = h.open_sync();
        h.scanned(id, Err("leyendo /srv/datos: permiso denegado".into()));
        assert!(h.sees("No se pudieron comparar las carpetas: leyendo /srv/datos"));
        h.click("Cerrar");
        assert!(h.view.dialog.is_none() && h.sent().is_empty());

        // Con las carpetas iguales no hay nada que confirmar.
        let same = tree(&[("a.txt", 1, 100)], &[]);
        let scan = SyncScan {
            local: same.clone(),
            remote: same,
        };
        let id = h.open_sync();
        h.scanned(id, Ok(scan));
        assert!(h.sees("No hay nada que copiar ni borrar"));
        assert!(h.sees("Las dos carpetas tienen lo mismo"));
        h.click("Sincronizar");
        assert!(h.view.dialog.is_some() && h.sent().is_empty());
    }

    #[test]
    fn finished_transfers_say_what_happened() {
        let stats = |bytes, copied, resumed, skipped, deleted| TransferStats {
            bytes,
            copied,
            resumed,
            skipped,
            deleted,
            failed: 0,
        };
        let text = |kind, done, stats| finished_text(kind, done, &stats, None);
        use TransferKind::*;
        assert_eq!(
            text(Upload, 2048, stats(2048, 1, 0, 0, 0)),
            "Completada (2.0 KB)"
        );
        assert_eq!(
            text(Download, 3072, stats(1024, 1, 1, 0, 0)),
            "Completada (3.0 KB), reanudada: faltaban 1.0 KB"
        );
        assert_eq!(text(Upload, 0, stats(0, 0, 0, 1, 0)), "Omitida");
        assert_eq!(
            text(Upload, 2048, stats(2048, 3, 0, 2, 0)),
            "Completada (2.0 KB), 2 omitidos"
        );
        assert_eq!(
            text(Sync, 2048, stats(2048, 2, 0, 0, 3)),
            "Completada: 2 copiados (2.0 KB), 3 borrados"
        );
        assert_eq!(count_text(1, 0), "1 fichero");
        assert_eq!(count_text(3, 1), "3 ficheros y 1 carpeta");
        assert_eq!(count_text(0, 2), "0 ficheros y 2 carpetas");
        assert_eq!(
            text(Sync, 9, stats(9, 1, 0, 0, 1)),
            "Completada: 1 copiado (9 B), 1 borrado"
        );
    }

    impl Harness {
        /// Dónde están pintados todos los textos que coinciden enteros, de
        /// izquierda a derecha.
        fn rects_of(&self, text: &str) -> Vec<egui::Rect> {
            let mut rects: Vec<egui::Rect> = self
                .texts
                .iter()
                .filter(|(t, _)| t == text)
                .map(|(_, rect)| *rect)
                .collect();
            rects.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
            rects
        }

        /// Pulsa el texto de un panel: el de la izquierda (local) o el de
        /// la derecha (remoto).
        fn click_in_pane(&mut self, text: &str, remote: bool) {
            let rects = self.rects_of(text);
            let rect = if remote { rects.last() } else { rects.first() };
            let pos = rect
                .unwrap_or_else(|| panic!("no se ve {text:?} entre {:?}", self.all_texts()))
                .center();
            self.click_at(pos, egui::PointerButton::Primary);
        }

        fn typed(&mut self, text: &str) {
            self.frame_with(|i| i.events.push(egui::Event::Text(text.to_string())));
            self.settle();
        }
    }

    /// Un equipo guardado propio de una prueba. La carpeta que recuerda el
    /// panel izquierdo de cada equipo (`LAST_FOLDERS`) es de todo el
    /// proceso: con un identificador propio, las pruebas no se cruzan.
    fn own_host(n: u128, name: &str) -> PaneHost {
        PaneHost {
            id: uuid::Uuid::from_u128(n),
            name: name.into(),
            detail: "Oficina · backup@copias:22".into(),
            tags: vec![],
            protocol: "SFTP",
            favorite: false,
            recent: None,
        }
    }

    fn hosts() -> Vec<PaneHost> {
        vec![
            PaneHost {
                id: uuid::Uuid::from_u128(1),
                name: "web-02".into(),
                detail: "Producción · deploy@web-02:22".into(),
                tags: vec!["web".into(), "producción".into()],
                protocol: "SFTP",
                favorite: true,
                recent: None,
            },
            PaneHost {
                id: uuid::Uuid::from_u128(2),
                name: "copias".into(),
                detail: "Oficina · backup@copias:22".into(),
                tags: vec![],
                protocol: "SFTP",
                favorite: false,
                recent: Some(0),
            },
            PaneHost {
                id: uuid::Uuid::from_u128(3),
                name: "descargas".into(),
                detail: "ftp@descargas:21".into(),
                tags: vec!["producción".into()],
                protocol: "FTP",
                favorite: false,
                recent: None,
            },
        ]
    }

    /// El cliente de mentira del panel izquierdo.
    struct LeftFake {
        cmds: UnboundedReceiver<SftpCmd>,
        events: Sender<SftpEvent>,
    }

    impl LeftFake {
        fn sent(&mut self) -> Vec<SftpCmd> {
            std::iter::from_fn(|| self.cmds.try_recv().ok()).collect()
        }
    }

    impl Harness {
        /// La aplicación pone a la izquierda el equipo `host`; se conecta y
        /// enseña `/copias`.
        fn attach_left(&mut self, host: PaneHost) -> LeftFake {
            let (cmd, cmds) = tokio::sync::mpsc::unbounded_channel();
            let (events, rx) = std::sync::mpsc::channel();
            let client = SftpClient {
                cmd,
                events: rx,
                algorithms: Default::default(),
            };
            self.view.attach_left(client, host, None);
            self.settle();
            let fake = LeftFake { cmds, events };
            fake.events
                .send(SftpEvent::Ready {
                    home: "/home/backup".into(),
                })
                .unwrap();
            fake.events
                .send(SftpEvent::Listing {
                    path: "/copias".into(),
                    entries: vec![
                        entry("diarias", true, false, 0o40755),
                        entry("vieja copia.tar", false, false, 0o100600),
                    ],
                })
                .unwrap();
            self.settle();
            fake
        }

        /// Arrastra con el ratón de un punto a otro.
        fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) {
            self.drag_with(from, to, egui::Modifiers::NONE);
        }

        /// Lo mismo con unas teclas pulsadas (Ctrl, Mayús).
        fn drag_with(&mut self, from: egui::Pos2, to: egui::Pos2, modifiers: egui::Modifiers) {
            self.time += 1.0;
            let press = move |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            };
            let step_to = |h: &mut Self, event: egui::Event| {
                h.frame_with(|i| i.events.push(event));
            };
            self.frame_with(|i| i.events.push(egui::Event::ModifiersChanged(modifiers)));
            step_to(self, egui::Event::PointerMoved(from));
            step_to(self, press(from, true));
            for step in 1..=10 {
                let pos = from + (to - from) * (step as f32 / 10.0);
                step_to(self, egui::Event::PointerMoved(pos));
            }
            // Un fotograma más: el rectángulo marca lo que toca en el
            // siguiente a aquel en el que se mueve.
            step_to(self, egui::Event::PointerMoved(to));
            step_to(self, press(to, false));
            let none = egui::Modifiers::NONE;
            step_to(self, egui::Event::ModifiersChanged(none));
            self.settle();
        }

        /// Arrastra de `from` a `to` y se queda ahí sin soltar: así se ve
        /// lo que se indica mientras se arrastra por encima.
        fn hold(&mut self, from: egui::Pos2, to: egui::Pos2) {
            self.time += 1.0;
            let press = move |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame_with(|i| i.events.push(egui::Event::PointerMoved(from)));
            self.frame_with(|i| i.events.push(press(from, true)));
            for step in 1..=10 {
                let pos = from + (to - from) * (step as f32 / 10.0);
                self.frame_with(|i| i.events.push(egui::Event::PointerMoved(pos)));
            }
            // Un fotograma más con el puntero quieto: lo que se pinta ya es
            // lo que se va a indicar.
            self.frame();
        }

        /// Suelta en `at` lo que se estaba arrastrando.
        fn drop_at(&mut self, at: egui::Pos2) {
            self.frame_with(|i| {
                i.events.push(egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
            });
            self.settle();
        }
    }

    #[test]
    fn the_left_pane_shows_another_server_and_copies_between_them() {
        let mut h = Harness::new();
        h.view.host = "datos".into();
        h.settle();
        // El panel izquierdo enseña este equipo; su cabecera lo cambia.
        h.click("🖥 Este equipo");
        assert!(std::mem::take(&mut h.view.requests.left_hosts));
        assert!(h.sees("Panel izquierdo") && h.sees("Leyendo los equipos guardados…"));
        h.view.offer_hosts(hosts());
        h.settle();
        assert!(h.sees("⭐ Favoritos") && h.sees("🕘 Recientes") && h.sees("Todos los equipos"));
        assert!(h.sees("Oficina · backup@copias:22 · SFTP"));
        // Con la búsqueda.
        h.typed("copi");
        assert!(!h.sees("🖧 web-02") && h.sees("🖧 copias"));
        h.click("🖧 copias");
        assert_eq!(h.view.requests.open_left, Some(uuid::Uuid::from_u128(2)));
        assert!(h.view.dialog.is_none());

        // La aplicación conecta; el panel enseña sus carpetas.
        h.view.requests.open_left = None;
        let mut left = h.attach_left(hosts()[1].clone());
        assert!(std::mem::take(&mut h.view.requests.title_changed));
        assert!(matches!(&left.sent()[..], [SftpCmd::List(home)] if home == "/home/backup"));
        assert!(h.sees("🖧 copias") && h.sees("📄 vieja copia.tar") && h.sees("📁 diarias"));
        assert_eq!(h.view.left_session(), Some(uuid::Uuid::from_u128(2)));
        let hint = h.view.tab_hint().unwrap();
        assert!(hint.contains("copias") && hint.contains("datos"), "{hint}");

        // Del servidor de la derecha al de la izquierda: lo hace la
        // conexión de la derecha, en lo que le presta la de la izquierda.
        h.click("📄 script-remoto.sh");
        h.click("⬅ Copiar");
        assert!(matches!(&left.sent()[..], [SftpCmd::ShareFs(_)]));
        let id = match &h.sent()[..] {
            [
                SftpCmd::CopyRemote {
                    id,
                    sources,
                    target: RemoteTarget::Fs(_),
                    dest_dir,
                    host,
                    on_conflict: OnConflict::Ask,
                },
            ] => {
                assert_eq!(sources, &["/srv/datos/script-remoto.sh"]);
                assert_eq!((dest_dir.as_str(), host.as_str()), ("/copias", "copias"));
                *id
            }
            other => panic!("se esperaba la copia, no {} órdenes", other.len()),
        };
        assert!(h.sees("script-remoto.sh ➡ copias"));
        h.event(SftpEvent::TransferFinished {
            id,
            error: None,
            stats: TransferStats {
                bytes: 1234,
                copied: 1,
                ..Default::default()
            },
        });
        h.settle();
        assert!(h.sees("Completada: 1 copiado (1.2 KB)"));
        // Al acabar, el panel que la ha recibido vuelve a leer su carpeta.
        assert!(matches!(&left.sent()[..], [SftpCmd::List(path)] if path == "/copias"));

        // Y al revés, arrastrando: la hace la conexión de la izquierda.
        let from = h.rect_of("📄 vieja copia.tar").center();
        let to = h.rect_of("📄 script-remoto.sh").center();
        h.drag(from, to);
        assert!(matches!(&h.sent()[..], [SftpCmd::ShareFs(_)]));
        let id = match &left.sent()[..] {
            [
                SftpCmd::CopyRemote {
                    id,
                    sources,
                    dest_dir,
                    host,
                    ..
                },
            ] => {
                assert_eq!(sources, &["/copias/vieja copia.tar"]);
                assert_eq!((dest_dir.as_str(), host.as_str()), ("/srv/datos", "datos"));
                *id
            }
            other => panic!("se esperaba la copia, no {} órdenes", other.len()),
        };
        // Su progreso y sus preguntas llegan por la conexión de la
        // izquierda; cancelar se le pide a ella.
        left.events
            .send(SftpEvent::Progress {
                id,
                done: 512,
                total: 1024,
                current: "/copias/vieja copia.tar".into(),
            })
            .unwrap();
        h.settle();
        assert!(h.sees("512 B / 1.0 KB"), "{:?}", h.all_texts());
        h.click("Cancelar");
        assert!(matches!(&left.sent()[..], [SftpCmd::Cancel(of)] if *of == id));
        assert!(h.sent().is_empty());
        left.events
            .send(SftpEvent::TransferFinished {
                id,
                error: Some("Cancelado".into()),
                stats: TransferStats::default(),
            })
            .unwrap();
        h.settle();
        assert!(h.sees("Error: Cancelado"));
        // (Lo que la ha recibido, la derecha, vuelve a leer su carpeta.)
        assert!(matches!(&h.sent()[..], [SftpCmd::List(path)] if path == "/srv/datos"));

        // En el panel de la izquierda: crear carpeta, con su conexión.
        h.click_in_pane("➕📁", false);
        assert!(h.sees("En copias:"), "{:?}", h.all_texts());
        h.typed("nueva");
        h.click("Crear");
        assert!(matches!(&left.sent()[..], [SftpCmd::Mkdir(path)] if path == "/copias/nueva"));
        // Sus marcadores son los de su equipo.
        h.click_in_pane("⭐", false);
        assert!(h.sees("Carpeta del servidor:"));
        h.click("Guardar");
        assert_eq!(h.view.bookmarks.left.len(), 1);
        assert_eq!(h.view.bookmarks.left[0].path, "/copias");
        assert!(h.view.bookmarks.left_changed && !h.view.bookmarks.remote_changed);
        // Comparar y sincronizar son con este equipo: están desactivados.
        h.click_in_pane("Comparar…", false);
        assert!(h.view.compare.is_none() && h.sent().is_empty());

        // Una copia en marcha con la izquierda se cancela al volver a este
        // equipo (y el selector lo avisa).
        h.click("📄 script-remoto.sh");
        h.click("⬅ Copiar");
        let id = match &h.sent()[..] {
            [SftpCmd::CopyRemote { id, .. }] => *id,
            _ => panic!("se esperaba la copia"),
        };
        left.sent();
        h.click("🖧 copias");
        assert!(h.sees("Hay copias en marcha"), "{:?}", h.all_texts());
        // (El diálogo tarda unos fotogramas en quedarse en su sitio.)
        h.settle();
        h.click("🖥 Este equipo");
        assert!(h.view.left_session().is_none());
        assert!(matches!(&h.sent()[..], [SftpCmd::Cancel(of)] if *of == id));
        assert!(h.view.requests.title_changed);
        assert!(h.sees("Comparar…") && h.sees("Subir ➡"));

        // Al volver a elegirlo, empieza en la carpeta en la que se quedó.
        let mut left = h.attach_left(hosts()[1].clone());
        assert!(matches!(
            &left.sent()[..],
            [SftpCmd::List(home), SftpCmd::List(last)] if home == "/home/backup" && last == "/copias"
        ));
        // Si su conexión se cae, se puede reconectar o volver.
        left.events
            .send(SftpEvent::Closed(Some("reset".into())))
            .unwrap();
        h.settle();
        assert!(h.sees("Desconectado") && h.sees("reset"));
        h.click("⟳ Reconectar");
        assert_eq!(h.view.requests.open_left, Some(uuid::Uuid::from_u128(2)));
        h.click("🖥 Volver a este equipo");
        assert!(h.view.left_session().is_none());
        assert_eq!(
            finished_text(
                TransferKind::ToLeft,
                0,
                &TransferStats {
                    failed: 2,
                    ..Default::default()
                },
                None
            ),
            "No se ha copiado nada, 2 con errores"
        );
        // Con un solo fallo, el motivo sale en el propio aviso.
        assert_eq!(
            finished_text(
                TransferKind::ToLeft,
                0,
                &TransferStats {
                    failed: 1,
                    ..Default::default()
                },
                Some("Permiso denegado")
            ),
            "No se ha copiado nada, 1 con error: Permiso denegado"
        );
    }

    /// Soltar encima de una carpeta de la lista del otro panel lleva lo
    /// arrastrado DENTRO de ella, no a la carpeta que el panel está
    /// mirando; encima de un fichero o del hueco, a la que mira.
    #[test]
    fn dropping_on_a_folder_copies_inside_that_folder() {
        let mut h = Harness::new();
        h.view.host = "datos".into();
        h.event(SftpEvent::Listing {
            path: "/srv/datos".into(),
            entries: vec![
                entry("informes", true, false, 0o40755),
                entry("archivo", true, false, 0o40755),
                entry("enlace-a-carpeta", true, true, 0o120777),
                entry("script-remoto.sh", false, false, 0o100644),
            ],
        });
        h.settle();
        let mut left = h.attach_left(own_host(101, "copias"));
        left.sent();
        h.sent();
        assert!(h.sees("📁 informes") && h.sees("📄 vieja copia.tar"));

        // Adónde ha ido lo último que se ha copiado de la izquierda a la
        // derecha (la copia la hace la conexión del origen).
        let copied_right = |h: &mut Harness, left: &mut LeftFake| {
            assert!(matches!(&h.sent()[..], [SftpCmd::ShareFs(_)]));
            match &left.sent()[..] {
                [
                    SftpCmd::CopyRemote {
                        sources, dest_dir, ..
                    },
                ] => (sources.clone(), dest_dir.clone()),
                other => panic!("se esperaba una copia, no {} órdenes", other.len()),
            }
        };
        let drag_onto = |h: &mut Harness, what: &str, onto: &str| {
            let from = h.rect_of(what).center();
            let to = h.rect_of(onto).center();
            h.hold(from, to);
            h.drop_at(to);
        };

        // Mientras se arrastra por encima de una carpeta, se resalta (su
        // icono se abre) y junto al puntero se dice adónde va.
        let from = h.rect_of("📄 vieja copia.tar").center();
        let to = h.rect_of("📁 informes").center();
        h.hold(from, to);
        assert!(h.sees("📂 informes"), "{:?}", h.all_texts());
        assert!(
            h.sees("vieja copia.tar ➡ 📂 informes"),
            "{:?}",
            h.all_texts()
        );
        h.drop_at(to);
        assert_eq!(
            copied_right(&mut h, &mut left),
            (
                vec!["/copias/vieja copia.tar".to_string()],
                "/srv/datos/informes".to_string()
            )
        );

        // Un enlace que apunta a una carpeta se ve como carpeta y también
        // vale: lo que hay al otro lado lo resuelve el servidor.
        drag_onto(&mut h, "📄 vieja copia.tar", "📁 enlace-a-carpeta");
        assert_eq!(
            copied_right(&mut h, &mut left).1,
            "/srv/datos/enlace-a-carpeta"
        );

        // Encima de un fichero: a la carpeta que ve el panel, como siempre.
        drag_onto(&mut h, "📄 vieja copia.tar", "📄 script-remoto.sh");
        assert_eq!(copied_right(&mut h, &mut left).1, "/srv/datos");

        // En el hueco de debajo de la lista: lo mismo, y se dice la ruta.
        let from = h.rect_of("📄 vieja copia.tar").center();
        let last = h.rect_of("📄 script-remoto.sh");
        let gap = egui::pos2(last.center().x, last.max.y + 24.0);
        h.hold(from, gap);
        assert!(
            h.sees("vieja copia.tar ➡ 📂 /srv/datos"),
            "{:?}",
            h.all_texts()
        );
        h.drop_at(gap);
        assert_eq!(copied_right(&mut h, &mut left).1, "/srv/datos");

        // Varios elementos marcados van todos a la misma carpeta.
        h.click("📁 diarias");
        let pos = h.rect_of("📄 vieja copia.tar").center();
        h.click_at_with(pos, egui::PointerButton::Primary, egui::Modifiers::COMMAND);
        h.sent();
        left.sent();
        drag_onto(&mut h, "📄 vieja copia.tar", "📁 informes");
        assert_eq!(
            copied_right(&mut h, &mut left),
            (
                vec![
                    "/copias/diarias".to_string(),
                    "/copias/vieja copia.tar".to_string()
                ],
                "/srv/datos/informes".to_string()
            )
        );

        // Con la lista al revés y filtrada, manda lo que hay bajo el
        // puntero: la fila, no el sitio que ocupaba antes.
        h.click_in_pane("Nombre ⬆", true);
        let order = |h: &Harness| {
            let mut shown: Vec<(f32, &str)> = ["📁 informes", "📁 archivo"]
                .iter()
                .map(|name| (h.rect_of(name).min.y, &name[5..]))
                .collect();
            shown.sort_by(|a, b| a.0.total_cmp(&b.0));
            shown.into_iter().map(|(_, name)| name).collect::<Vec<_>>()
        };
        assert_eq!(order(&h), ["informes", "archivo"]);
        drag_onto(&mut h, "📄 vieja copia.tar", "📁 archivo");
        assert_eq!(copied_right(&mut h, &mut left).1, "/srv/datos/archivo");
        h.click_in_pane("Filtrar por nombre…", true);
        h.typed("enlace");
        assert!(!h.sees("📁 informes") && h.sees("📁 enlace-a-carpeta"));
        drag_onto(&mut h, "📄 vieja copia.tar", "📁 enlace-a-carpeta");
        assert_eq!(
            copied_right(&mut h, &mut left).1,
            "/srv/datos/enlace-a-carpeta"
        );

        // Y al revés, de la derecha a una carpeta de la izquierda.
        h.view.views[Place::Right as usize].filter.clear();
        h.settle();
        h.sent();
        left.sent();
        drag_onto(&mut h, "📄 script-remoto.sh", "📁 diarias");
        assert!(matches!(&left.sent()[..], [SftpCmd::ShareFs(_)]));
        match &h.sent()[..] {
            [
                SftpCmd::CopyRemote {
                    sources, dest_dir, ..
                },
            ] => {
                assert_eq!(sources, &["/srv/datos/script-remoto.sh"]);
                assert_eq!(dest_dir, "/copias/diarias");
            }
            other => panic!("se esperaba una copia, no {} órdenes", other.len()),
        }
    }

    /// Entre este equipo y el servidor pasa lo mismo: subir y descargar
    /// dentro de la carpeta sobre la que se suelta.
    #[test]
    fn dropping_on_a_folder_uploads_and_downloads_inside_it() {
        let mut h = Harness::new();
        h.event(SftpEvent::Listing {
            path: "/srv/datos".into(),
            entries: vec![
                entry("informes", true, false, 0o40755),
                entry("script-remoto.sh", false, false, 0o100644),
            ],
        });
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("destino")).unwrap();
        std::fs::write(dir.path().join("suelto.txt"), "hola").unwrap();
        h.view.go_local(dir.path().to_path_buf());
        h.settle();
        h.sent();
        let local = h.view.local_path.clone();
        assert!(h.sees("📁 destino") && h.sees("📄 suelto.txt"));

        // De este equipo al servidor, dentro de la carpeta remota.
        let from = h.rect_of("📄 suelto.txt").center();
        let to = h.rect_of("📁 informes").center();
        h.hold(from, to);
        assert!(h.sees("suelto.txt ➡ 📂 informes"), "{:?}", h.all_texts());
        h.drop_at(to);
        match &h.sent()[..] {
            // (Contra la ruta que el panel resolvió, `local`, y no contra
            // la del directorio temporal: en macOS `/var` es un enlace a
            // `/private/var` y en Windows la ruta canónica lleva prefijo.)
            [
                SftpCmd::Upload {
                    local: sent,
                    remote,
                    ..
                },
            ] => {
                assert_eq!(sent, &local.join("suelto.txt"));
                assert_eq!(remote, "/srv/datos/informes/suelto.txt");
            }
            other => panic!("se esperaba una subida, no {} órdenes", other.len()),
        }

        // Y del servidor a una carpeta de este equipo.
        let from = h.rect_of("📄 script-remoto.sh").center();
        let to = h.rect_of("📁 destino").center();
        h.hold(from, to);
        assert!(
            h.sees("script-remoto.sh ➡ 📂 destino"),
            "{:?}",
            h.all_texts()
        );
        h.drop_at(to);
        match &h.sent()[..] {
            [
                SftpCmd::Download {
                    remote, local: to, ..
                },
            ] => {
                assert_eq!(remote, "/srv/datos/script-remoto.sh");
                assert_eq!(to, &local.join("destino").join("script-remoto.sh"));
            }
            other => panic!("se esperaba una descarga, no {} órdenes", other.len()),
        }

        // En el hueco del panel de este equipo: a la carpeta que ve.
        let from = h.rect_of("📄 script-remoto.sh").center();
        let last = h.rect_of("📄 suelto.txt");
        let gap = egui::pos2(last.center().x, last.max.y + 24.0);
        h.hold(from, gap);
        let shown = format!("script-remoto.sh ➡ 📂 {}", local.display());
        assert!(h.sees(&shown), "{:?}", h.all_texts());
        h.drop_at(gap);
        match &h.sent()[..] {
            [SftpCmd::Download { local: to, .. }] => {
                assert_eq!(to, &local.join("script-remoto.sh"));
            }
            other => panic!("se esperaba una descarga, no {} órdenes", other.len()),
        }
    }

    /// Con el mismo servidor en los dos paneles, no se deja copiar una
    /// carpeta dentro de sí misma: se avisa y no se empieza nada.
    #[test]
    fn nothing_is_copied_into_itself_on_the_same_host() {
        let mut h = Harness::new();
        h.view.host = "copias".into();
        // El panel izquierdo enseña el mismo equipo guardado que la
        // pestaña: son dos conexiones al mismo servidor.
        h.view.right_session = Some(uuid::Uuid::from_u128(102));
        let mut left = h.attach_left(own_host(102, "copias"));
        // La derecha, dentro de «copias»; la izquierda, en la raíz.
        h.event(SftpEvent::Listing {
            path: "/copias".into(),
            entries: vec![entry("diarias", true, false, 0o40755)],
        });
        left.events
            .send(SftpEvent::Listing {
                path: "/".into(),
                entries: vec![entry("copias", true, false, 0o40755)],
            })
            .unwrap();
        h.settle();
        h.sent();
        left.sent();

        let drag_onto = |h: &mut Harness, what: &str, onto: &str| {
            let from = h.rect_of(what).center();
            let to = h.rect_of(onto).center();
            h.hold(from, to);
            h.drop_at(to);
        };
        // «copias» dentro de «copias/diarias»: una copia sin fin.
        drag_onto(&mut h, "📁 copias", "📁 diarias");
        assert!(
            h.sees("No se puede copiar «copias» dentro de sí misma"),
            "{:?}",
            h.all_texts()
        );
        assert!(h.sent().is_empty() && left.sent().is_empty());

        // Y a la carpeta de la que sale no hay nada que copiar.
        h.view.right_session = Some(uuid::Uuid::from_u128(102));
        left.events
            .send(SftpEvent::Listing {
                path: "/copias".into(),
                entries: vec![entry("diarias", true, false, 0o40755)],
            })
            .unwrap();
        h.settle();
        h.sent();
        left.sent();
        let from = h.rects_of("📁 diarias")[0].center();
        let to = h.rects_of("📁 diarias")[1];
        let gap = egui::pos2(to.center().x, to.max.y + 24.0);
        h.hold(from, gap);
        h.drop_at(gap);
        assert!(h.sees("no hay nada que copiar"), "{:?}", h.all_texts());
        assert!(h.sent().is_empty() && left.sent().is_empty());

        // Con dos servidores distintos, la misma ruta son sitios distintos:
        // se copia sin más.
        h.view.right_session = Some(uuid::Uuid::from_u128(1));
        h.settle();
        h.sent();
        left.sent();
        let from = h.rects_of("📁 diarias")[0].center();
        let to = h.rects_of("📁 diarias")[1].center();
        h.hold(from, to);
        h.drop_at(to);
        assert!(matches!(&h.sent()[..], [SftpCmd::ShareFs(_)]));
        match &left.sent()[..] {
            [
                SftpCmd::CopyRemote {
                    sources, dest_dir, ..
                },
            ] => {
                assert_eq!(sources, &["/copias/diarias"]);
                assert_eq!(dest_dir, "/copias/diarias");
            }
            other => panic!("se esperaba una copia, no {} órdenes", other.len()),
        }
    }

    #[test]
    fn failures_say_which_file_and_why() {
        let mut h = Harness::new();
        let stats = |failed| TransferStats {
            failed,
            ..Default::default()
        };
        // Una subida con un solo fallo: el motivo sale en el aviso.
        let ids = h.drop_files(&["/tmp/x/informe.pdf"]);
        h.event(SftpEvent::FileFailed {
            id: ids[0],
            path: "/srv/datos/informe.pdf".into(),
            error: "Permiso denegado".into(),
        });
        h.event(SftpEvent::TransferFinished {
            id: ids[0],
            error: None,
            stats: stats(1),
        });
        h.settle();
        assert!(
            h.sees("1 con error: Permiso denegado"),
            "{:?}",
            h.all_texts()
        );

        // Con varios, el aviso se pulsa y abre la lista con cada fichero.
        h.sent();
        let ids = h.drop_files(&["/tmp/x/carpeta"]);
        for name in ["uno", "dos"] {
            h.event(SftpEvent::FileFailed {
                id: ids[0],
                path: format!("/srv/datos/carpeta/{name}"),
                error: format!("No se pudo escribir {name}"),
            });
        }
        h.event(SftpEvent::TransferFinished {
            id: ids[0],
            error: None,
            stats: stats(2),
        });
        h.settle();
        assert!(h.sees("2 con errores"), "{:?}", h.all_texts());
        assert!(!h.sees("Qué ha fallado"));
        h.click("2 con errores");
        assert!(h.sees("Qué ha fallado"), "{:?}", h.all_texts());
        assert!(h.sees("/srv/datos/carpeta/uno") && h.sees("No se pudo escribir uno"));
        assert!(h.sees("/srv/datos/carpeta/dos") && h.sees("No se pudo escribir dos"));
        // Y se puede copiar como texto.
        h.click("Copiar");
        assert!(h.sees("Qué ha fallado"));

        // Eliminar varios va en una sola orden, que no se detiene en el
        // primer fallo y guarda el motivo de cada uno.
        h.click("📄 script-remoto.sh");
        let pos = h.rect_of("📁 carpeta-remota").center();
        h.click_at_with(pos, egui::PointerButton::Primary, egui::Modifiers::COMMAND);
        h.sent();
        h.click("🗑");
        h.click("Eliminar");
        let id = match h.sent()[..] {
            [SftpCmd::RemoveMany { id, ref paths }] => {
                assert_eq!(
                    paths,
                    &[
                        ("/srv/datos/carpeta-remota".to_string(), true),
                        ("/srv/datos/script-remoto.sh".to_string(), false),
                    ]
                );
                id
            }
            _ => panic!("se esperaba una sola orden de eliminar"),
        };
        h.event(SftpEvent::FileFailed {
            id,
            path: "/srv/datos/carpeta-remota".into(),
            error: "No está vacía".into(),
        });
        h.event(SftpEvent::BatchFinished {
            id,
            done: 1,
            failed: 1,
        });
        h.settle();
        assert!(
            h.sees("Eliminado 1 elemento, 1 con error: No está vacía"),
            "{:?}",
            h.all_texts()
        );
    }

    /// Cancelar con Escape la pregunta de otra conexión no quita lo marcado.
    #[test]
    fn escape_is_for_the_question_on_top() {
        let mut h = Harness::new();
        h.click("📄 script-remoto.sh");
        h.question = true;
        h.settle();
        h.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert_eq!(h.view.remote.sel.names(), ["script-remoto.sh"]);
        h.question = false;
        h.settle();
        h.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(h.view.remote.sel.names().is_empty());
    }

    #[test]
    fn the_mouse_marks_several_files_dragging_and_with_shift() {
        let mut h = Harness::new();
        let file = |name: &str| entry(name, false, false, 0o100644);
        h.event(SftpEvent::Listing {
            path: "/srv/datos".into(),
            entries: vec![
                file("uno.txt"),
                file("dos.txt"),
                file("tres.txt"),
                file("cuatro.txt"),
            ],
        });
        h.settle();
        // Ordenada por nombre: cuatro, dos, tres, uno.
        let row = |h: &Harness, name: &str| h.rect_of(&format!("📄 {name}"));
        let marked = |h: &Harness| h.view.remote.sel.names();

        // Un clic marca uno; Mayús+clic, el rango de lo que se ve.
        h.click("📄 dos.txt");
        assert_eq!(marked(&h), ["dos.txt"]);
        let pos = row(&h, "uno.txt").center();
        h.click_at_with(pos, egui::PointerButton::Primary, egui::Modifiers::SHIFT);
        assert_eq!(marked(&h), ["dos.txt", "tres.txt", "uno.txt"]);
        // Ctrl+clic quita de uno en uno.
        let pos = row(&h, "tres.txt").center();
        h.click_at_with(pos, egui::PointerButton::Primary, egui::Modifiers::COMMAND);
        assert_eq!(marked(&h), ["dos.txt", "uno.txt"]);
        // Escape desmarca y Ctrl+A marca todo lo del panel.
        h.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(marked(&h).is_empty());
        h.key(egui::Key::A, egui::Modifiers::COMMAND);
        assert_eq!(
            marked(&h),
            ["cuatro.txt", "dos.txt", "tres.txt", "uno.txt"],
            "Ctrl+A marca todo"
        );

        // Arrastrar por el hueco de debajo hacia arriba marca lo que toca.
        let bottom = row(&h, "uno.txt");
        let gap = egui::pos2(bottom.center().x, bottom.max.y + 24.0);
        h.drag(gap, row(&h, "tres.txt").center());
        assert_eq!(marked(&h), ["tres.txt", "uno.txt"], "{:?}", h.all_texts());
        // Un clic en el hueco lo desmarca todo.
        h.click_at(gap, egui::PointerButton::Primary);
        assert!(marked(&h).is_empty());
        // Con Ctrl, el rectángulo suma a lo que ya estaba.
        h.click("📄 cuatro.txt");
        h.drag_with(gap, row(&h, "uno.txt").center(), egui::Modifiers::COMMAND);
        assert_eq!(marked(&h), ["cuatro.txt", "uno.txt"]);

        // El panel de este equipo va por su cuenta: Ctrl+A marca el suyo.
        assert!(h.view.local_sel.is_empty());
        h.key(egui::Key::A, egui::Modifiers::COMMAND);
        assert!(h.view.local_sel.is_empty());
    }

    #[test]
    fn lists_are_sorted_and_filtered() {
        let mut h = Harness::new();
        let file = |name: &str, size: u64, mtime: u32| RemoteEntry {
            name: name.into(),
            is_dir: false,
            is_symlink: false,
            size,
            mtime: Some(mtime),
            permissions: Some(0o100644),
        };
        h.event(SftpEvent::Listing {
            path: "/srv/datos".into(),
            entries: vec![
                file("b-mediano.log", 500, 3),
                file("a-grande.iso", 9000, 1),
                file("C-pequeño.txt", 10, 2),
                entry("zeta", true, false, 0o40755),
            ],
        });
        h.settle();
        // De arriba abajo, como se ven.
        let order = |h: &Harness| {
            let mut shown: Vec<(f32, String)> = [
                "📁 zeta",
                "📄 a-grande.iso",
                "📄 b-mediano.log",
                "📄 C-pequeño.txt",
            ]
            .iter()
            .filter(|name| h.sees(name))
            .map(|name| (h.rect_of(name).min.y, name[5..].to_string()))
            .collect();
            shown.sort_by(|a, b| a.0.total_cmp(&b.0));
            shown.into_iter().map(|(_, name)| name).collect::<Vec<_>>()
        };
        // Por nombre, sin distinguir mayúsculas, con las carpetas primero.
        assert_eq!(
            order(&h),
            ["zeta", "a-grande.iso", "b-mediano.log", "C-pequeño.txt"]
        );
        h.click_in_pane("Tamaño", true);
        assert_eq!(
            order(&h),
            ["zeta", "C-pequeño.txt", "b-mediano.log", "a-grande.iso"]
        );
        // Otra vez, al revés.
        h.click_in_pane("Tamaño ⬆", true);
        assert_eq!(
            order(&h),
            ["zeta", "a-grande.iso", "b-mediano.log", "C-pequeño.txt"]
        );
        h.click_in_pane("Fecha", true);
        assert_eq!(
            order(&h),
            ["zeta", "a-grande.iso", "C-pequeño.txt", "b-mediano.log"]
        );
        // El filtro deja a la vista lo que coincide, y lo seleccionado que
        // se oculta deja de estarlo.
        h.click("📄 b-mediano.log");
        h.click_in_pane("Filtrar por nombre…", true);
        h.typed("GRANDE");
        assert_eq!(order(&h), ["a-grande.iso"]);
        assert!(h.view.remote.sel.is_empty());
        // (La lista de este equipo no se filtra con la del servidor.)
        assert!(h.view.views[Place::Local as usize].filter.is_empty());
    }

    #[test]
    fn copy_to_another_server_opens_the_left_pane_picker() {
        let mut h = Harness::new();
        h.right_click("script-remoto.sh");
        h.click("🔀 Copiar a otro servidor…");
        assert!(
            h.sees("Elige el servidor de destino"),
            "{:?}",
            h.all_texts()
        );
        assert!(h.view.requests.left_hosts);
        h.view.offer_hosts(hosts());
        h.settle();
        // Intro elige el primero de lo que se ve.
        h.typed("descar");
        h.key(egui::Key::Enter, egui::Modifiers::NONE);
        assert_eq!(h.view.requests.open_left, Some(uuid::Uuid::from_u128(3)));
        // La selección de la derecha sigue ahí, para copiarla.
        assert_eq!(
            h.view.remote.sel.iter().collect::<Vec<_>>(),
            ["script-remoto.sh"]
        );
    }

    /// Con la búsqueda del árbol: las etiquetas también cuentan.
    #[test]
    fn the_left_pane_finds_servers_like_the_tree() {
        mask::plain_mode(|| {
            let mut h = Harness::new();
            h.click("🖥 Este equipo");
            h.view.offer_hosts(hosts());
            h.settle();
            assert!(h.sees("🔍 Equipo o #etiqueta…"));
            assert!(h.sees("Producción · deploy@web-02:22 · #web #producción · SFTP"));
            // Al empezar una etiqueta se ofrecen; la lista sigue entera.
            h.typed("#");
            assert!(h.sees("🖧 copias") && h.sees("🖧 web-02") && h.sees("🖥 Este equipo"));
            h.typed("PRODU");
            assert!(!h.sees("🖧 web-02") && !h.sees("🖧 copias"));
            h.click("#producción");
            assert!(h.sees("🖧 web-02") && h.sees("🖧 descargas") && !h.sees("🖧 copias"));
            // Otra palabra, que no va seguida, y sin acentos.
            h.typed("deploy PRODUCCION");
            assert!(h.sees("🖧 web-02") && !h.sees("🖧 descargas"));
            h.key(egui::Key::Enter, egui::Modifiers::NONE);
            assert_eq!(h.view.requests.open_left, Some(uuid::Uuid::from_u128(1)));
            assert!(h.view.dialog.is_none());
        });
    }

    /// Un árbol con esas notas en los equipos de [`hosts`], ya publicado
    /// para la vista.
    fn publish_notes(h: &Harness, notes: &[(u128, &str)]) {
        let mut tree = crate::model::Tree::default();
        for (id, notes) in notes {
            let session = crate::model::Session {
                id: uuid::Uuid::from_u128(*id),
                notes: (*notes).into(),
                ..Default::default()
            };
            tree.insert(None, crate::model::Node::Session(session));
        }
        crate::ui::tree_look_view::publish(&h.ctx, &tree, false);
    }

    /// Un servidor también se encuentra por sus notas, y se dice.
    #[test]
    fn the_left_pane_finds_servers_by_their_notes() {
        mask::plain_mode(|| {
            let mut h = Harness::new();
            publish_notes(&h, &[(1, "Copias de antes de la mudanza"), (2, "Rack 14")]);
            h.click("🖥 Este equipo");
            h.view.offer_hosts(hosts());
            h.settle();
            h.typed("copias");
            assert!(h.sees("🖧 web-02") && h.sees("🖧 copias") && !h.sees("🖧 descargas"));
            assert!(h.sees("en las notas · Producción · deploy@web-02:22 · #web #producción"));
            // Al otro ya se le ve en el nombre.
            assert!(h.sees("Oficina · backup@copias:22 · SFTP"));
            assert!(!h.sees("en las notas · Oficina"));
            assert!(!h.sees("mudanza"));
            h.typed(" mudanza");
            assert!(h.sees("🖧 web-02") && !h.sees("🖧 copias"));
            h.key(egui::Key::Enter, egui::Modifiers::NONE);
            assert_eq!(h.view.requests.open_left, Some(uuid::Uuid::from_u128(1)));
        });
    }

    /// Las notas de los dos servidores, en la cabecera de cada panel.
    #[test]
    fn each_pane_shows_the_notes_of_its_server() {
        const LEFT: &str = "Rack 9, el de la copia nocturna";
        const RIGHT: &str = "Rack 14, avisar antes";
        mask::plain_mode(|| {
            let mut h = Harness::new();
            h.view.host = "datos".into();
            h.view.right_session = Some(uuid::Uuid::from_u128(203));
            h.settle();
            assert!(!h.sees("📃"));
            publish_notes(&h, &[(203, RIGHT), (204, LEFT)]);
            h.settle();
            // «Este equipo» no tiene notas.
            assert_eq!(h.rects_of("📃").len(), 1);
            h.click("📃");
            assert!(h.sees(RIGHT) && !h.sees(LEFT));
            h.key(egui::Key::Escape, egui::Modifiers::NONE);
            assert!(!h.sees(RIGHT));

            // También mientras conecta el de la izquierda, que es cuando se
            // quiere saber por qué no contesta.
            let (cmd, _cmds) = tokio::sync::mpsc::unbounded_channel();
            let (_events, rx) = std::sync::mpsc::channel();
            let client = SftpClient {
                cmd,
                events: rx,
                algorithms: Default::default(),
            };
            h.view.attach_left(client, own_host(204, "nocturna"), None);
            h.settle();
            let icons = h.rects_of("📃");
            assert_eq!(icons.len(), 2);
            let left = icons.iter().min_by(|a, b| a.min.x.total_cmp(&b.min.x));
            h.click_at(left.unwrap().center(), egui::PointerButton::Primary);
            assert!(h.sees(LEFT) && !h.sees(RIGHT));
            h.key(egui::Key::Escape, egui::Modifiers::NONE);

            // Ya conectado, con los botones: un nombre largo se corta, y el
            // icono sigue a la vista.
            let long = "el servidor de las copias nocturnas de la oficina de Vigo";
            let _left = h.attach_left(own_host(204, long));
            let (name, icon) = (h.rect_of(long), h.rects_of("📃")[0]);
            assert!(name.width() > 100.0 && name.right() < icon.left(), "{name}");
            assert!(icon.right() < h.rect_of("Comparar…").left(), "{icon}");
            h.click_at(icon.center(), egui::PointerButton::Primary);
            assert!(h.sees(LEFT));
            h.key(egui::Key::Escape, egui::Modifiers::NONE);

            // Y a la derecha, donde el explorador de un terminal lleva otro
            // botón más.
            let follow = "Seguir al terminal";
            h.view.host = "el servidor de los datos de la oficina de Lugo".into();
            for linked in [false, true] {
                h.view.linked = linked;
                h.settle();
                let (name, icon) = (h.rect_of(&h.view.host), h.rects_of("📃")[1]);
                let next = h.rect_of(if linked { follow } else { "Ocultos" });
                assert!(name.width() > 100.0 && name.right() < icon.left(), "{name}");
                // (La casilla va delante de su texto.)
                assert!(icon.right() + 16.0 < next.left(), "{linked}: {icon} {next}");
            }
        });
        mask::presenting(|| {
            let mut h = Harness::new();
            h.view.host = "datos".into();
            h.view.right_session = Some(uuid::Uuid::from_u128(203));
            publish_notes(&h, &[(203, RIGHT)]);
            h.settle();
            h.click("📃");
            assert!(h.sees("Con el modo presentación no se enseñan."));
            assert!(!h.sees("Rack 14"));
        });
    }

    /// Con el modo presentación no se enseñan ni los nombres ni las
    /// etiquetas, y se busca por los de verdad.
    #[test]
    fn the_left_pane_hides_the_tags_while_presenting() {
        mask::presenting(|| {
            use crate::mask::Kind;
            mask::learn(&[
                (Kind::Host, "web-02".into()),
                (Kind::User, "deploy".into()),
                (Kind::Folder, "Producción".into()),
            ]);
            let mut h = Harness::new();
            h.click("🖥 Este equipo");
            h.view.offer_hosts(hosts());
            h.settle();
            assert!(!h.sees("web-02") && !h.sees("#web") && !h.sees("Producción"));
            h.typed("#web web-02");
            h.key(egui::Key::Enter, egui::Modifiers::NONE);
            assert_eq!(h.view.requests.open_left, Some(uuid::Uuid::from_u128(1)));
        });
    }

    /// En la lista, un fichero o una carpeta con el nombre de un equipo o de un
    /// usuario salen tapados; lo que se hace con ellos va con el de verdad.
    #[test]
    fn a_file_named_after_a_host_is_hidden_while_presenting() {
        mask::presenting(|| {
            mask::learn(&[(crate::mask::Kind::Host, "zzfichero".into())]);
            let mut h = Harness::new();
            h.event(SftpEvent::Listing {
                path: "/srv/datos".into(),
                entries: vec![entry("zzfichero.conf", false, false, 0o100644)],
            });
            h.settle();
            let shown = format!("{}.conf", mask::host("zzfichero"));
            assert!(h.sees(&shown) && !h.sees("zzfichero"));
            h.click(&shown);
            h.click("🗑");
            assert!(h.sees("Eliminar del servidor") && !h.sees("zzfichero"));
            h.sent();
            h.click("Eliminar");
            assert!(matches!(
                &h.sent()[..],
                [SftpCmd::Remove { path, .. }] if path == "/srv/datos/zzfichero.conf"
            ));
        });
    }

    #[test]
    fn bookmarks_are_marked_listed_renamed_and_removed() {
        let mut h = Harness::new();
        assert!(h.view.bookmarks.remote.is_empty());
        // La estrella del panel remoto marca la carpeta que se ve.
        h.click_in_pane("⭐", true);
        assert!(h.sees("Marcar esta carpeta") && h.sees("Carpeta del servidor:"));
        assert!(h.sees("/srv/datos"));
        h.typed("Datos del proyecto");
        h.click("Guardar");
        let datos = Bookmark {
            path: "/srv/datos".into(),
            name: "Datos del proyecto".into(),
        };
        assert_eq!(h.view.bookmarks.remote, std::slice::from_ref(&datos));
        assert!(std::mem::take(&mut h.view.bookmarks.remote_changed));
        assert!(!h.view.bookmarks.local_changed);

        // El menú los lista y lleva a ellos.
        h.view.bookmarks.remote.push(Bookmark {
            path: "/var/log".into(),
            name: String::new(),
        });
        h.click_in_pane("🔖", true);
        assert!(h.sees("Datos del proyecto"));
        h.click("/var/log");
        assert!(matches!(&h.sent()[..], [SftpCmd::List(path)] if path == "/var/log"));

        // Volver a pulsar la estrella de una carpeta marcada deja cambiarle
        // el nombre o quitarla.
        h.click_in_pane("⭐", true);
        assert!(h.sees("Marcador") && h.sees("Quitar el marcador"));
        h.key(egui::Key::A, egui::Modifiers::COMMAND);
        h.typed("Datos");
        h.click("Guardar");
        assert_eq!(h.view.bookmarks.remote[0].name, "Datos");
        h.click_in_pane("⭐", true);
        h.click("Quitar el marcador");
        assert_eq!(h.view.bookmarks.remote.len(), 1);
        assert_eq!(h.view.bookmarks.remote[0].path, "/var/log");
        // Y desde el menú, con su papelera.
        h.click_in_pane("🔖", true);
        h.click("🗑");
        assert!(h.view.bookmarks.remote.is_empty());
        assert!(h.view.bookmarks.remote_changed);
        h.key(egui::Key::Escape, egui::Modifiers::NONE);

        // Los del panel local van aparte.
        h.click_in_pane("⭐", false);
        assert!(h.sees("Carpeta de este equipo:"));
        h.click("Guardar");
        let local = h.view.local_path.display().to_string();
        assert_eq!(h.view.bookmarks.local.len(), 1);
        assert_eq!(h.view.bookmarks.local[0].path, local);
        assert!(h.view.bookmarks.local_changed);

        // Con los del equipo bloqueados (equipo compartido o sin guardar),
        // la estrella no hace nada y el menú solo enseña.
        h.view.bookmarks.remote = vec![datos];
        h.view.bookmarks.remote_changed = false;
        h.view.bookmarks.remote_locked = Some("equipo de una carpeta compartida".into());
        h.settle();
        h.click_in_pane("⭐", true);
        assert!(h.view.dialog.is_none());
        h.click_in_pane("🔖", true);
        assert!(h.sees("equipo de una carpeta compartida"));
        // (La única papelera es la del panel, no la del menú.)
        assert_eq!(h.rects_of("🗑").len(), 1);
        h.click("Datos del proyecto");
        assert!(matches!(&h.sent()[..], [SftpCmd::List(path)] if path == "/srv/datos"));
        assert!(!h.view.bookmarks.remote_changed);
    }

    fn compare_scan() -> SyncScan {
        SyncScan {
            local: tree(
                &[
                    ("igual.txt", 5, 100),
                    ("nuevo.txt", 2048, 100),
                    ("tamaño.txt", 3, 100),
                    ("mismo.txt", 4, 100),
                    ("sub/hondo.txt", 1, 100),
                ],
                &["sub"],
            ),
            remote: tree(
                &[
                    ("igual.txt", 5, 100),
                    ("tamaño.txt", 9, 100),
                    ("mismo.txt", 4, 100),
                    ("allí/viejo.txt", 7, 100),
                ],
                &["allí"],
            ),
        }
    }

    impl Harness {
        fn open_compare(&mut self) -> u64 {
            self.click("Comparar…");
            match &self.sent()[..] {
                [SftpCmd::SyncScan { id, remote, .. }] => {
                    assert_eq!(remote, "/srv/datos");
                    *id
                }
                _ => panic!("se esperaba una comparación"),
            }
        }

        fn compare(&self) -> &compare::CompareView {
            self.view.compare.as_deref().expect("la comparación")
        }
    }

    #[test]
    fn comparing_lists_differences_with_filters_and_copies_items() {
        let mut h = Harness::new();
        let id = h.open_compare();
        assert!(h.sees("Comparar carpetas") && h.sees("Comparando las dos carpetas"));
        h.event(SftpEvent::SyncScanned {
            id,
            result: Ok(compare_scan()),
        });
        h.settle();
        // Lo que difiere, a la vista; lo igual, oculto de fábrica.
        assert!(h.sees("Solo en local (3)"), "{:?}", h.all_texts());
        assert!(h.sees("Solo en el servidor (2)") && h.sees("Distintos (1)"));
        assert!(h.sees("Iguales (2)"));
        assert!(h.sees("📄 nuevo.txt") && h.sees("📄 allí/viejo.txt"));
        assert!(h.sees("📄 tamaño.txt") && h.sees("misma fecha y distinto tamaño"));
        assert!(!h.sees("📄 igual.txt") && !h.sees("📄 mismo.txt"));
        h.click("Iguales (2)");
        assert!(h.sees("📄 igual.txt"));
        h.click("Iguales (2)");
        // Por nombre.
        h.click("Filtrar por nombre…");
        h.typed("viejo");
        assert!(h.sees("📄 allí/viejo.txt") && !h.sees("📄 nuevo.txt"));
        h.key(egui::Key::A, egui::Modifiers::COMMAND);
        h.key(egui::Key::Backspace, egui::Modifiers::NONE);
        assert!(h.sees("📄 nuevo.txt"));
        // En árbol, cada cosa en su carpeta.
        h.click("Árbol");
        assert!(h.sees("📁 sub") && h.sees("📄 hondo.txt") && h.sees("📁 allí"));
        h.click("Lista");

        // Copiar un elemento hacia el servidor.
        h.click("📄 nuevo.txt");
        assert!(h.sees("no está"));
        h.click("⬆ Copiar al servidor");
        let copy = match &h.sent()[..] {
            [
                SftpCmd::Sync {
                    id, remote, items, ..
                },
            ] => {
                assert_eq!(remote, "/srv/datos");
                let ops: Vec<(&str, SyncOp)> =
                    items.iter().map(|i| (i.path.as_str(), i.op)).collect();
                assert_eq!(ops, [("nuevo.txt", SyncOp::Upload)]);
                *id
            }
            _ => panic!("se esperaba la copia"),
        };
        assert!(h.sees("Copiar nuevo.txt al servidor"));
        h.event(SftpEvent::TransferFinished {
            id: copy,
            error: None,
            stats: TransferStats::default(),
        });
        h.settle();
        // Ya es igual: sale de la lista y cuenta entre los iguales.
        assert!(!h.sees("📄 nuevo.txt") && h.sees("Iguales (3)"));
        h.sent();

        // Una carpeta que solo está en el servidor se baja con lo de dentro.
        h.click("📁 allí/");
        h.click("⬇ Copiar a local lo que falta o difiere (2)");
        match &h.sent()[..] {
            [SftpCmd::Sync { items, .. }] => {
                let ops: Vec<(&str, bool, SyncOp)> = items
                    .iter()
                    .map(|i| (i.path.as_str(), i.is_dir, i.op))
                    .collect();
                assert_eq!(
                    ops,
                    [
                        ("allí", true, SyncOp::Download),
                        ("allí/viejo.txt", false, SyncOp::Download)
                    ]
                );
            }
            _ => panic!("se esperaba la copia"),
        }

        // El contenido: solo de los del mismo tamaño en los dos lados.
        h.click("Comparar también el contenido (SHA-256)");
        let (sums_id, files) = match h.sent().pop() {
            Some(SftpCmd::Checksums { id, files, .. }) => (id, files),
            _ => panic!("se esperaban las sumas"),
        };
        let names: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(names, ["igual.txt", "mismo.txt", "nuevo.txt"]);
        let ok = |s: &str| Ok(s.to_string());
        h.event(SftpEvent::Checksummed {
            id: sums_id,
            result: Ok(Checksums {
                local: [
                    ("igual.txt", "aa"),
                    ("mismo.txt", "bb"),
                    ("nuevo.txt", "cc"),
                ]
                .map(|(p, s)| (p.to_string(), ok(s)))
                .into(),
                remote: [
                    ("igual.txt", "aa"),
                    ("mismo.txt", "b2"),
                    ("nuevo.txt", "cc"),
                ]
                .map(|(p, s)| (p.to_string(), ok(s)))
                .into(),
                remote_unavailable: None,
            }),
        });
        h.settle();
        // Mismo tamaño y fecha, otro contenido: ahora es distinto.
        assert!(h.sees("Distintos (2)"));
        assert!(h.sees("mismo tamaño y fecha, distinto contenido"));
        h.click("📄 mismo.txt");
        assert!(h.sees("distinto (SHA-256)"));
        assert!(h.sees("⬆ Sustituir en el servidor") && h.sees("⬇ Sustituir en local"));

        // Volver a comparar y cerrar.
        h.click("⟳ Volver a comparar");
        assert!(matches!(h.sent()[..], [SftpCmd::SyncScan { .. }]));
        assert!(h.compare().running().len() == 1);
        h.click("✖ Cerrar la comparación");
        assert!(matches!(h.sent()[..], [SftpCmd::Cancel(_)]));
        assert!(h.view.compare.is_none());
        assert!(h.sees("Servidor remoto") && h.sees("Este equipo"));
    }

    #[test]
    fn ftp_tabs_hide_what_needs_ssh() {
        let mut h = Harness::new();
        h.event(SftpEvent::Features(Features {
            protocol: "FTPS",
            ssh: false,
            chmod: true,
        }));
        h.settle();
        assert_eq!(h.view.features().protocol, "FTPS");
        h.right_click("script-remoto.sh");
        assert!(h.sees("📝 Editar") && h.sees("Permisos…") && h.sees("Renombrar…"));
        // Copiar a otro servidor también va con FTP; editar aquí, no.
        assert!(h.sees("Copiar a otro servidor") && !h.sees("Editar aquí"));
        h.key(egui::Key::Escape, egui::Modifiers::NONE);

        // Un servidor sin SITE CHMOD: los permisos, fuera del menú.
        h.event(SftpEvent::Features(Features {
            protocol: "FTP",
            ssh: false,
            chmod: false,
        }));
        h.settle();
        h.right_click("script-remoto.sh");
        assert!(h.sees("Renombrar…") && !h.sees("Permisos…"));
        h.key(egui::Key::Escape, egui::Modifiers::NONE);

        // La comparación no ofrece la suma del contenido (sha256sum).
        h.open_compare();
        assert!(!h.compare().can_hash);

        // Al cerrarse, dice que era FTP.
        let mut h = Harness::connecting();
        h.event(SftpEvent::Features(Features {
            protocol: "FTP",
            ssh: false,
            chmod: false,
        }));
        h.event(SftpEvent::Closed(None));
        h.settle();
        assert!(h.sees("Conexión FTP cerrada."));
    }

    // Quedarse sin conexión y volver, y los ficheros en edición.
    mod bars;
    mod edited;
    mod outage;
    // Lo que se abre como root.
    mod root;

    #[test]
    fn plain_ftp_asks_before_sending_the_password() {
        let mut h = Harness::connecting();
        let (reply, mut answer) = oneshot::channel();
        h.event(SftpEvent::PlainWarning {
            host: "ftp.ejemplo.org".into(),
            reply,
        });
        h.settle();
        assert!(h.sees("FTP sin cifrar") && h.sees("ftp.ejemplo.org"));
        // Cancelar es no seguir (y no recordar nada).
        h.click("Cancelar");
        assert_eq!(answer.try_recv(), Ok(false));
        assert!(!h.view.requests.plain_ok && !h.sees("FTP sin cifrar"));

        let (reply, mut answer) = oneshot::channel();
        h.event(SftpEvent::PlainWarning {
            host: "ftp.ejemplo.org".into(),
            reply,
        });
        h.settle();
        h.click("No volver a avisar para este equipo");
        h.click("Conectar sin cifrar");
        assert_eq!(answer.try_recv(), Ok(true));
        assert!(
            h.view.requests.plain_ok,
            "la aplicación lo guarda en el equipo"
        );
        assert!(!h.sees("FTP sin cifrar"));
    }
}
