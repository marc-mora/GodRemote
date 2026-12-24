//! La ventana principal se abre como se dejó: con su tamaño, en su sitio y
//! maximizada si lo estaba; el árbol, con su ancho y con las mismas carpetas
//! plegadas.
//!
//! Se guarda en `ventana-principal.json`, que es de este equipo: no se
//! sincroniza ni entra en la copia de seguridad. (El sitio de las pestañas
//! sueltas va aparte: véase `detach`.) No está en `ventanas.json` porque hay
//! que leerlo antes de crear la ventana, y porque las versiones que solo
//! conocen las sueltas lo borrarían al reescribirlo.
//!
//! Son tres momentos:
//!
//! - [`restored`] pide la ventana ya con su tamaño y en su sitio, para que
//!   no se la vea saltar.
//! - [`MainWindow::open`], con la ventana creada y todavía sin enseñar, mira
//!   si con los monitores de hoy quedaría a la vista. Si no, la mete en uno.
//! - [`MainWindow::tick`] la mira en cada fotograma y, cuando lleva un
//!   momento quieta (o se está cerrando), guarda lo que haya cambiado.
//!
//! Solo se guarda lo que cambia **desde que se abrió**: el sistema puede
//! ponerla unos puntos más allá de donde se le pide (por el marco, un panel
//! o la escala), y si eso se apuntara, la ventana se iría moviendo o
//! encogiendo en cada arranque. Por lo mismo, si hoy falta el monitor en el
//! que estaba, mañana vuelve a él, salvo que la muevan entre tanto; y si se
//! abre un segundo GodRemote, que sale un poco apartado para no tapar justo
//! al primero, no mueve lo que se recuerda.

use std::collections::BTreeSet;
use std::fs::{File, OpenOptions, TryLockError};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Pos2, Rect, Vec2, ViewportCommand, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::{App, probe};
use crate::model::Tree;

#[cfg(test)]
mod tests;

/// Fichero (en la carpeta de datos) con cómo se dejó la ventana.
pub const FILE: &str = "ventana-principal.json";
/// Tamaño de la ventana la primera vez, en puntos, y el menor que se le
/// puede dar.
pub const FIRST_SIZE: Vec2 = vec2(1280.0, 800.0);
pub const MIN_SIZE: Vec2 = vec2(760.0, 480.0);
/// Ancho del árbol la primera vez, y entre cuáles se puede poner.
const FIRST_TREE_WIDTH: f32 = 250.0;
pub(super) const TREE_WIDTHS: RangeInclusive<f32> = 160.0..=480.0;

/// Lo más grande y lo más lejos que se cree de un fichero, que puede estar
/// dañado o editado a mano.
const MAX_SIDE: f32 = 16_384.0;
const MAX_AWAY: f32 = 65_536.0;
/// Lo que tiene que llevar quieta la ventana para guardar cómo ha quedado:
/// mientras se arrastra cambia en cada fotograma.
const CALM: Duration = Duration::from_millis(500);
/// Recién abierta, lo que puede estar la ventana de lo que se pidió, en
/// puntos, sin que nadie la haya tocado (una barra de título, un panel).
const NEAR: f32 = 64.0;
/// Lo que se aparta, a la derecha y hacia abajo, si ya hay otro GodRemote
/// abierto: en el mismo sitio lo taparía del todo.
const ASIDE: Vec2 = vec2(32.0, 32.0);

/// Lo que se calcula que ocupan el marco y la barra de título del sistema.
const FRAME: Vec2 = vec2(16.0, 56.0);
/// Lo que puede salirse una ventana de la pantalla y darse por entera: en
/// Windows el marco tiene unos bordes que no se ven.
const EDGE: f32 = 12.0;
/// Alto de la barra de arriba de la ventana, y lo que tiene que verse de
/// ella (de ancho y de alto) para poder cogerla con el ratón.
const BAR: f32 = 30.0;
const GRIP: Vec2 = vec2(200.0, 16.0);

// ----------------------------------------------------------------------
// El escritorio
// ----------------------------------------------------------------------

/// Cuántas unidades del escritorio son un punto en un monitor de escala
/// `scale`. El escritorio, donde están los monitores y las ventanas, se mide
/// en píxeles; en macOS, en puntos, y ahí la escala del monitor no cuenta.
fn unit(scale: f32) -> f32 {
    if cfg!(target_os = "macos") {
        1.0
    } else {
        scale
    }
}

/// Un monitor: lo que ocupa en el escritorio y sus unidades por punto.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Monitor {
    area: Rect,
    unit: f32,
}

impl Monitor {
    /// Con los datos de winit, que los da siempre en píxeles. `None` si no
    /// son de un monitor de verdad (sin ninguno, X11 da uno de mentira).
    fn new((x, y): (i32, i32), (width, height): (u32, u32), scale: f64) -> Option<Self> {
        let scale = scale as f32;
        if scale <= 0.0 || width < 100 || height < 100 {
            return None;
        }
        let pixels = scale / unit(scale);
        Some(Self {
            area: Rect::from_min_size(
                pos2(x as f32, y as f32) / pixels,
                vec2(width as f32, height as f32) / pixels,
            ),
            unit: unit(scale),
        })
    }
}

/// Los monitores que hay, con el principal el primero. (Es una macro porque
/// winit, que es de quien es la ventana, no es una dependencia de GodRemote:
/// se puede usar la que da eframe, pero no nombrar su tipo en una función.)
macro_rules! monitors {
    ($window:expr) => {{
        let main = $window.primary_monitor();
        let others = $window
            .available_monitors()
            .filter(|monitor| Some(monitor) != main.as_ref());
        main.clone()
            .into_iter()
            .chain(others)
            .filter_map(|monitor| {
                let (at, size) = (monitor.position(), monitor.size());
                Monitor::new(
                    (at.x, at.y),
                    (size.width, size.height),
                    monitor.scale_factor(),
                )
            })
            .collect::<Vec<Monitor>>()
    }};
}

/// Se ve entera: sus cuatro esquinas caen en algún monitor.
fn whole(window: Rect, unit: f32, monitors: &[Monitor]) -> bool {
    let r = window.shrink(EDGE * unit);
    [
        r.left_top(),
        r.right_top(),
        r.left_bottom(),
        r.right_bottom(),
    ]
    .iter()
    .all(|corner| monitors.iter().any(|m| m.area.contains(*corner)))
}

/// Se ve lo bastante de su barra de arriba como para cogerla.
fn within_reach(window: Rect, unit: f32, monitors: &[Monitor]) -> bool {
    let bar = Rect::from_min_size(window.min, vec2(window.width(), BAR * unit));
    monitors.iter().any(|m| {
        let seen = m.area.intersect(bar);
        seen.width() >= GRIP.x * unit && seen.height() >= GRIP.y * unit
    })
}

// ----------------------------------------------------------------------
// Lo que se guarda
// ----------------------------------------------------------------------

/// El sitio y el tamaño de la ventana sin maximizar.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Place {
    /// La esquina de arriba a la izquierda del marco, en unidades del
    /// escritorio. No está si el sistema no la dice (Wayland).
    #[serde(default, rename = "posicion", skip_serializing_if = "Option::is_none")]
    at: Option<[f32; 2]>,
    /// Unidades del escritorio por punto en el monitor donde estaba.
    #[serde(rename = "escala")]
    unit: f32,
    /// Lo que mide por dentro, en puntos: así se ve igual de grande en
    /// cualquier monitor.
    #[serde(rename = "tamano")]
    size: [f32; 2],
    /// La dejaron asomando por un borde de la pantalla. Se distingue de la
    /// que se sale porque ha cambiado el monitor.
    #[serde(
        default,
        rename = "a_medias",
        skip_serializing_if = "std::ops::Not::not"
    )]
    cut: bool,
}

impl Place {
    fn at(&self) -> Option<Pos2> {
        self.at.map(Pos2::from)
    }

    fn size(&self) -> Vec2 {
        Vec2::from(self.size)
    }

    /// Lo que ocupa en el escritorio (sin contar el marco).
    fn rect(&self) -> Option<Rect> {
        Some(Rect::from_min_size(self.at()?, self.size() * self.unit))
    }

    /// Lo mismo, con valores sensatos; `None` si no hay nada que aprovechar.
    fn sanitized(self) -> Option<Self> {
        if !self.size().is_finite() || !(0.1..=20.0).contains(&self.unit) {
            return None;
        }
        Some(Self {
            at: self
                .at
                .filter(|at| at.iter().all(|v| v.is_finite() && v.abs() <= MAX_AWAY)),
            size: self.size().max(MIN_SIZE).min(Vec2::splat(MAX_SIDE)).into(),
            ..self
        })
    }

    /// Dónde ponerla con los monitores de hoy (el principal, el primero):
    /// donde estaba si se ve entera, o si ya la dejaron a medias y se puede
    /// coger. Si no, entera dentro del monitor en el que más cae y, si no
    /// cae en ninguno, en medio del principal.
    fn fitted(self, monitors: &[Monitor]) -> Self {
        let Some(main) = monitors.first() else {
            return self;
        };
        let Some(before) = self.rect() else {
            return self.shrunk(monitors);
        };
        let overlap = |m: &Monitor| {
            let seen = m.area.intersect(before);
            seen.width().max(0.0) * seen.height().max(0.0)
        };
        let home = monitors
            .iter()
            .max_by(|a, b| overlap(a).total_cmp(&overlap(b)))
            .filter(|m| overlap(m) > 0.0);
        // Con la escala de hoy: la del monitor puede haber cambiado.
        let unit = home.map_or(self.unit, |m| m.unit);
        let now = Rect::from_min_size(before.min, self.size() * unit);
        if whole(now, unit, monitors) || (self.cut && within_reach(now, unit, monitors)) {
            return self;
        }
        let monitor = home.unwrap_or(main);
        let room = monitor.area.size() / monitor.unit - FRAME;
        let size = self.size().min(room).max(MIN_SIZE);
        // Lo que queda libre alrededor.
        let free = (monitor.area.size() - (size + FRAME) * monitor.unit).max(Vec2::ZERO);
        let at = match home {
            Some(m) => before.min.clamp(m.area.min, m.area.min + free),
            None => main.area.min + free / 2.0,
        };
        Self {
            at: Some(at.round().into()),
            unit: monitor.unit,
            size: size.into(),
            cut: false,
        }
    }

    /// Sin saber dónde estaba, tampoco se sabe en qué monitor se abrirá: con
    /// su tamaño si cabe en alguno y, si no, con lo que quepa en el mayor.
    fn shrunk(self, monitors: &[Monitor]) -> Self {
        // En Wayland, que es donde pasa, un monitor da su escala redondeada
        // hacia arriba (la de verdad es la que se guardó de la ventana) y, si
        // está girado, sus lados sin girar.
        let rooms = monitors.iter().map(|m| {
            let same = self.unit.ceil() == m.unit;
            m.area.size() / if same { self.unit } else { m.unit }
        });
        let fits = |room: Vec2| self.size().min(room) == self.size();
        if rooms.clone().any(|room| fits(room) || fits(room.yx())) {
            return self;
        }
        let room = rooms.fold(Vec2::ZERO, Vec2::max);
        Self {
            size: self.size().min(room).max(MIN_SIZE).into(),
            ..self
        }
    }

    /// En medio de `area`, con el mismo tamaño.
    fn centered(self, area: Rect, unit: f32) -> Self {
        let free = (area.size() - self.size() * unit).max(Vec2::ZERO);
        Self {
            at: Some((area.min + free / 2.0).round().into()),
            unit,
            cut: false,
            ..self
        }
    }
}

/// Todo lo que se recuerda.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Saved {
    #[serde(rename = "ventana", skip_serializing_if = "Option::is_none")]
    place: Option<Place>,
    #[serde(rename = "maximizada")]
    maximized: bool,
    #[serde(rename = "ancho_arbol")]
    tree_width: f32,
    /// Las carpetas plegadas, por su identificador: las demás están
    /// desplegadas.
    #[serde(rename = "plegadas")]
    folded: BTreeSet<Uuid>,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            place: None,
            maximized: false,
            tree_width: FIRST_TREE_WIDTH,
            folded: BTreeSet::new(),
        }
    }
}

impl Saved {
    /// Lee lo guardado. Lo que no se entienda se queda como la primera vez
    /// sin más, cada cosa por su lado: es solo una comodidad.
    fn load(path: &Path) -> Self {
        let value: Value = std::fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let get = |key: &str| value.get(key).cloned().unwrap_or_default();
        Self {
            place: serde_json::from_value::<Place>(get("ventana"))
                .ok()
                .and_then(Place::sanitized),
            maximized: get("maximizada").as_bool().unwrap_or(false),
            tree_width: get("ancho_arbol")
                .as_f64()
                .map_or(FIRST_TREE_WIDTH, |width| {
                    (width as f32).clamp(*TREE_WIDTHS.start(), *TREE_WIDTHS.end())
                }),
            folded: get("plegadas")
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| Uuid::parse_str(id.as_str()?).ok())
                .collect(),
        }
    }

    fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::paths::write_private(path, &serde_json::to_vec_pretty(self)?)
    }

    fn builder(&self, mut viewport: egui::ViewportBuilder) -> egui::ViewportBuilder {
        if let Some(place) = self.place {
            viewport = viewport.with_inner_size(place.size());
            if let Some(at) = place.at() {
                viewport = viewport.with_position(at / place.unit);
            }
        }
        if self.maximized {
            viewport = viewport.with_maximized(true);
        }
        viewport
    }
}

/// Dónde se guarda. En la prueba de arranque, en ninguna parte: ahí la
/// ventana sale siempre como la primera vez.
fn file() -> Option<PathBuf> {
    let probing = std::env::var_os(probe::ENV).is_some_and(|path| !path.is_empty());
    (!probing).then(|| crate::paths::data_dir().join(FILE))
}

/// Bloquea el fichero (vacío, al lado de `file`) que dice que hay una
/// ventana abierta. Se suelta al cerrarlo; si GodRemote acaba de mala manera,
/// lo suelta el sistema.
fn claim(file: &Path) -> Result<File, TryLockError> {
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(file.with_extension("lock"))
        .map_err(TryLockError::Error)?;
    lock.try_lock()?;
    Ok(lock)
}

/// La ventana que se va a crear, con el tamaño y en el sitio en que se dejó.
pub fn restored(viewport: egui::ViewportBuilder) -> egui::ViewportBuilder {
    match file() {
        Some(file) => Saved::load(&file).builder(viewport),
        None => viewport,
    }
}

// ----------------------------------------------------------------------
// Con la ventana abierta
// ----------------------------------------------------------------------

/// Cómo está la ventana en un fotograma.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    place: Place,
    /// Lo que ocupa en el escritorio, con su marco.
    outer: Option<Rect>,
    maximized: bool,
}

/// La ventana, tal como la cuenta egui en este fotograma. `None` si no se
/// puede saber cómo la tiene el usuario: minimizada o a pantalla completa.
fn look(ctx: &egui::Context) -> Option<Seen> {
    // (El zoom de egui, el de Ctrl +, no se guarda: al arrancar vuelve a ser
    // 1. Se deshace para tener lo mismo con él que sin él.)
    let zoom = ctx.zoom_factor();
    ctx.input(|i| {
        let info = i.viewport();
        if info.minimized == Some(true) || info.fullscreen == Some(true) {
            return None;
        }
        let scale = info.native_pixels_per_point.filter(|scale| *scale > 0.0)?;
        let inner = match info.inner_rect {
            Some(inner) => inner.size() * scale * zoom,
            // Donde no se sabe el sitio, egui tampoco da el tamaño: vale el
            // de lo que se ha pintado.
            None => i.viewport_rect().size() * i.pixels_per_point(),
        };
        // (En píxeles enteros, que es lo que son: las divisiones de egui
        // dejan restos y parecería que cambia.)
        let size = inner.round() / scale;
        if size.x < 1.0 || size.y < 1.0 {
            return None;
        }
        let unit = unit(scale);
        let outer = info
            .outer_rect
            .map(|outer| (outer * (scale * zoom)).round() / (scale / unit));
        Some(Seen {
            place: Place {
                at: outer.map(|outer| outer.min.into()),
                unit,
                size: size.into(),
                cut: false,
            },
            outer,
            maximized: info.maximized == Some(true),
        })
    })
}

/// Lo que egui no cuenta y hay que preguntar al sistema. Solo se hace cuando
/// se va a guardar, no en cada fotograma.
#[derive(Default)]
struct Desk {
    monitors: Vec<Monitor>,
    /// En macOS egui no se entera de que se ha maximizado (ni de que se ha
    /// dejado de estarlo) si no lo ha pedido la aplicación.
    maximized: Option<bool>,
}

impl Desk {
    fn ask(frame: &eframe::Frame) -> Self {
        match frame.winit_window() {
            Some(window) => Self {
                monitors: monitors!(window),
                maximized: cfg!(target_os = "macos").then(|| window.is_maximized()),
            },
            None => Self::default(),
        }
    }
}

/// La mayor diferencia entre dos sitios (o dos tamaños), por un lado o por
/// el otro.
fn apart(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

/// Cómo está la ventana principal y qué hay que recordar de ella.
pub(super) struct MainWindow {
    /// Dónde se guarda (véase [`file`]).
    file: Option<PathBuf>,
    /// La marca de que hay una ventana abierta, mientras lo esté esta (véase
    /// [`claim`]). Si ya la tenía otro GodRemote, esta es la segunda.
    _claim: Option<File>,
    second: bool,
    /// Y no se ha dicho todavía.
    unsaid: bool,
    /// Y sigue donde se apartó, que no es un sitio que haya que recordar.
    aside: bool,
    /// Lo que se recuerda, y lo que ya está escrito.
    saved: Saved,
    written: Saved,
    /// Ya se ha visto el primer fotograma.
    started: bool,
    /// La ventana en el último fotograma en que se pudo mirar.
    seen: Option<Seen>,
    /// Lo último que se pidió o se apuntó de la ventana sin maximizar, y
    /// cómo se veía entonces (`None`: no se ha visto aún quieta). No tienen
    /// por qué ser iguales: es la diferencia que no hay que apuntar.
    known: Option<Place>,
    looked: Option<Place>,
    /// Ha cambiado el árbol (su ancho o una carpeta) desde el fotograma
    /// anterior.
    touched: bool,
    /// Hay algo sin guardar, y no ha dejado de cambiar hasta este momento.
    changed: Option<Instant>,
}

impl MainWindow {
    fn load(file: Option<PathBuf>) -> Self {
        let saved = file.as_deref().map(Saved::load).unwrap_or_default();
        let claim = file.as_deref().map(claim);
        let second = matches!(claim, Some(Err(TryLockError::WouldBlock)));
        Self {
            file,
            second,
            unsaid: second,
            aside: false,
            _claim: claim.and_then(Result::ok),
            written: saved.clone(),
            started: false,
            seen: None,
            known: None,
            looked: None,
            touched: false,
            changed: None,
            saved,
        }
    }

    /// Con la ventana recién creada (véase [`restored`]) y aún sin enseñar:
    /// se asegura de que está donde tiene que estar y de que ahí se ve.
    pub(super) fn open(cc: &eframe::CreationContext<'_>) -> Self {
        let mut this = Self::load(file());
        let Some(window) = cc.winit_window() else {
            return this;
        };
        let monitors = monitors!(window);
        let Some(place) = this.aim(&monitors) else {
            return this;
        };
        // Maximizada y en su monitor: tocarla la dejaría sin maximizar.
        // (Con monitores de distinta escala no se sabe si se ha creado en
        // el suyo: el sitio se pide en puntos, y no se sabía de cuál.)
        let sure = Some(place) == this.saved.place && monitors.iter().all(|m| m.unit == place.unit);
        if sure && window.is_maximized() {
            return this;
        }
        // Dos veces: al caer en un monitor de otra escala, el sistema le
        // cambia el tamaño y puede moverla unos píxeles.
        for _ in 0..2 {
            if let (Some(at), Ok(mut now)) = (place.at(), window.outer_position()) {
                let scale = window.scale_factor() as f32;
                let at = (at.to_vec2() * (scale / unit(scale))).round();
                let (x, y) = (at.x as i32, at.y as i32);
                if (now.x, now.y) != (x, y) {
                    (now.x, now.y) = (x, y);
                    window.set_outer_position(now);
                }
            }
            let size = (place.size() * window.scale_factor() as f32).round();
            let (width, height) = (size.x as u32, size.y as u32);
            let mut now = window.inner_size();
            if (now.width, now.height) != (width, height) {
                (now.width, now.height) = (width, height);
                let _ = window.request_inner_size(now);
            }
        }
        this
    }

    /// `true`, una vez, si al abrirse ya había otro GodRemote abierto.
    pub(super) fn news_of_another(&mut self) -> bool {
        std::mem::take(&mut self.unsaid)
    }

    /// La ventana se está cerrando: el GodRemote que se abra ahora (la versión
    /// nueva, en macOS) ya no es el segundo.
    pub(super) fn let_go(&mut self) {
        self._claim = None;
    }

    /// Dónde tiene que quedar la ventana con los monitores que hay hoy.
    fn aim(&mut self, monitors: &[Monitor]) -> Option<Place> {
        // (Maximizada taparía a la otra de todas formas.)
        self.aside = self.second && !self.saved.maximized;
        let aside = self.aside;
        self.known = self.saved.place.map(|mut place| {
            if let (true, Some(at)) = (aside, place.at()) {
                place.at = Some((at + ASIDE * place.unit).into());
            }
            place.fitted(monitors)
        });
        self.known
    }

    /// El ancho con el que se abre el árbol.
    pub(super) fn tree_width(&self) -> f32 {
        self.saved.tree_width
    }

    /// El ancho con el que se ha pintado.
    pub(super) fn note_tree_width(&mut self, width: f32) {
        if (width - self.saved.tree_width).abs() >= 0.5 && TREE_WIDTHS.contains(&width) {
            self.saved.tree_width = width;
            self.touched = true;
        }
    }

    /// Esa carpeta del árbol se dejó plegada.
    pub(super) fn is_folded(&self, folder: Uuid) -> bool {
        self.saved.folded.contains(&folder)
    }

    /// Cómo ha quedado una carpeta del árbol al pintarla. (Al buscar no se
    /// pinta el árbol sino la lista de lo que se encuentra: no hay nada que
    /// apuntar, y al acabar está como estaba.)
    pub(super) fn note_folder(&mut self, folder: Uuid, open: bool) {
        self.touched |= if open {
            self.saved.folded.remove(&folder)
        } else {
            self.saved.folded.insert(folder)
        };
    }

    /// En cada fotograma, también con la ventana minimizada. `desk` solo se
    /// llama si hay que guardar.
    fn tick(
        &mut self,
        ctx: &egui::Context,
        now: Instant,
        tree: &Tree,
        desk: impl FnOnce() -> Desk,
    ) {
        if self.file.is_none() {
            return;
        }
        let seen = look(ctx);
        if !std::mem::replace(&mut self.started, true)
            && self.saved.maximized
            && !seen.is_some_and(|seen| seen.maximized)
        {
            // En X11, una ventana que aún no se ve no se puede maximizar.
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
        let moved = seen.is_some() && seen != self.seen;
        if moved {
            self.seen = seen;
        }
        if std::mem::take(&mut self.touched) || moved {
            self.changed = Some(now);
        }
        // Al cerrar no se espera a que pare.
        if !ctx.input(|i| i.viewport().close_requested()) {
            let Some(since) = self.changed else {
                return;
            };
            let quiet = now.saturating_duration_since(since);
            if quiet < CALM {
                ctx.request_repaint_after(CALM - quiet);
                return;
            }
        }
        self.changed = None;
        let mut desk = desk();
        if seen.is_none() {
            // Minimizada: lo que diga ahora no es de cómo se dejó.
            desk.maximized = None;
        }
        self.note(&desk);
        self.forget_missing(tree);
        self.save();
    }

    /// Apunta cómo ha quedado la ventana.
    fn note(&mut self, desk: &Desk) {
        let Some(seen) = self.seen else {
            return;
        };
        self.saved.maximized = desk.maximized.unwrap_or(seen.maximized);
        if self.saved.maximized {
            // El sitio que se guarda es el de sin maximizar. Pero si se la
            // han llevado a otro monitor maximizada, es en ese donde hay que
            // volver a abrirla.
            if let (Some(place), Some(outer)) = (self.known, seen.outer)
                && place.rect().is_some_and(|r| !outer.contains(r.center()))
            {
                self.remember(place.centered(outer, seen.place.unit));
            }
            return;
        }
        let now = Place {
            cut: seen
                .outer
                .is_some_and(|outer| !whole(outer, seen.place.unit, &desk.monitors))
                && !desk.monitors.is_empty(),
            ..seen.place
        };
        // Lo que ha cambiado desde la última vez; recién abierta, desde lo
        // que se pidió. (Al cambiar de escala, el tamaño se redondea a otros
        // píxeles.)
        let (before, slack) = match (self.looked, self.known) {
            (Some(before), _) if before.unit == now.unit => (Some(before), 0.0),
            (Some(before), _) => (Some(before), 1.0),
            (None, known) => (known, NEAR),
        };
        let first = self.looked.replace(now).is_none();
        let (moved, resized) = match before {
            Some(before) => (
                match (before.at, now.at) {
                    (Some(a), Some(b)) if first => apart(a, b) > NEAR * now.unit,
                    (a, b) => !first && (a != b || before.unit != now.unit),
                },
                apart(before.size, now.size) > slack,
            ),
            None => (true, true),
        };
        if moved || resized {
            let known = self.known.unwrap_or(now);
            let left = self.saved.place;
            self.remember(Place {
                at: if moved { now.at } else { known.at },
                unit: if moved { now.unit } else { known.unit },
                size: if resized { now.size } else { known.size },
                cut: now.cut,
            });
            // La que se apartó y solo ha cambiado de tamaño deja el sitio que
            // había: si no, la siguiente se abriría cada vez más allá.
            self.aside &= !moved;
            if let (true, Some(place), Some(left)) = (self.aside, &mut self.saved.place, left) {
                *place = Place {
                    size: place.size,
                    ..left
                };
            }
        }
    }

    fn remember(&mut self, place: Place) {
        self.known = Some(place);
        self.saved.place = Some(place);
    }

    /// Olvida las carpetas que ya no existen. (Con el árbol vacío no se toca
    /// nada: puede que no se haya podido leer. Ni si las que faltan pueden
    /// volver.)
    fn forget_missing(&mut self, tree: &Tree) {
        let sessions = self
            .file
            .as_deref()
            .map(|file| file.with_file_name("sessions.json"));
        if !tree.nodes.is_empty()
            && !self.saved.folded.is_empty()
            && !sessions.is_some_and(|file| crate::damaged::may_come_back(&file))
        {
            let all: BTreeSet<Uuid> = tree.folder_paths().into_iter().map(|(id, _)| id).collect();
            self.saved.folded.retain(|id| all.contains(id));
        }
    }

    /// Escribe lo que haya cambiado. (Si no se puede, se pierde una
    /// comodidad: sin aviso, como con las ventanas sueltas.)
    fn save(&mut self) {
        if let Some(file) = &self.file
            && self.saved != self.written
            && self.saved.save(file).is_ok()
        {
            self.written = self.saved.clone();
        }
    }
}

/// Si se sale sin que la ventana pida cerrarse (en macOS, con Cmd+Q), lo que
/// estuviera esperando a que parase no se pierde.
impl Drop for MainWindow {
    fn drop(&mut self) {
        self.save();
    }
}

impl App {
    /// En cada fotograma: guarda, con calma, cómo está la ventana.
    pub(super) fn main_window_tick(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        self.main_window
            .tick(ctx, Instant::now(), &self.tree, || Desk::ask(frame));
    }
}
