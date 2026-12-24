//! Pestañas sueltas: cualquier pestaña (terminal, explorador SFTP o FTP,
//! escritorio remoto, editor de ficheros remotos, un fichero seguido, una
//! comparación de dos ficheros…) se puede llevar a una
//! ventana propia del sistema, con la misma conexión, y devolver después a
//! la ventana principal. Se desacopla con el clic derecho en la pestaña, con
//! la paleta o arrastrándola fuera de la barra de pestañas.
//!
//! La pestaña sigue en la lista de pestañas de la aplicación (`App::tabs`):
//! sus eventos, la reconexión, la difusión, los disparadores y el guardado
//! para reabrirla funcionan igual que si estuviera en la barra. Aquí solo
//! se lleva qué pestañas van sueltas, su ventana (un *viewport* inmediato de
//! egui, como las ventanas sueltas del servidor X de `xwindows_view`) y lo
//! que se recuerda de ellas. La ventana principal no las enseña (ni en la
//! fila de pestañas ni en el mosaico; sí en la lista de todas, marcadas) y
//! su pestaña activa es siempre una de las suyas: si no le queda ninguna,
//! `App::active` apunta más allá de la última.
//!
//! Mientras se pinta una ventana suelta, su pestaña hace de pestaña activa:
//! así los atajos, la paleta, la búsqueda o el aviso de cerrar actúan sobre
//! ella, y la paleta, esa pregunta y las de los snippets salen en esa
//! ventana. Las contraseñas y huellas que piden las conexiones salen donde
//! esté el usuario (no se sabe de qué pestaña son). Lo que abra otra
//! pestaña o una ventana de la aplicación sale en la principal, que se trae
//! al frente.
//!
//! Dónde quedó la última ventana suelta de cada equipo (y tipo de pestaña)
//! se guarda en `ventanas.json`, que es de este equipo: no se sincroniza ni
//! entra en la copia de seguridad.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use egui::{Pos2, Rect, RichText, Vec2, ViewportCommand, ViewportId, pos2, vec2};
use serde::{Deserialize, Serialize};

use super::palette_view::{Command, PaletteAction, PaletteItem};
use super::{App, Tab, TabKind, chrome, refocus, status_dot, tab_badge, titlebar};
use crate::i18n::tr;
use crate::mark;
use crate::theme::ok_color;

/// Fichero (en la carpeta de datos) con el sitio de las ventanas sueltas.
pub const FILE: &str = "ventanas.json";
/// Sitios que se recuerdan como mucho (los más recientes).
const MAX_PLACES: usize = 200;
/// Tamaño de una ventana suelta, en puntos: el mínimo, el máximo de cada
/// lado y el que se usa si no se sabe otro.
const MIN_SIZE: Vec2 = vec2(360.0, 240.0);
const MAX_SIDE: f32 = 16_384.0;
const DEFAULT_SIZE: Vec2 = vec2(960.0, 640.0);
/// Lo que se desplaza una ventana que caería justo encima de otra.
const CASCADE: f32 = 30.0;
/// Cuánto hay que sacar una pestaña de la barra (por arriba o por abajo)
/// para que al soltarla vaya a su propia ventana.
const PULL: f32 = 40.0;
/// Los cambios de sitio se guardan, como mucho, cada este tiempo.
const SAVE_EVERY: Duration = Duration::from_secs(2);
/// Si en la ventana principal aparece algo nuevo (una ventana, una
/// pregunta) hasta este tiempo después de un clic en una ventana suelta, es
/// por ese clic: se trae al frente la principal.
const RAISE_AFTER_CLICK: Duration = Duration::from_millis(1500);

/// Posición (la esquina de arriba a la izquierda del marco, en puntos de la
/// pantalla, si el sistema la dice) y tamaño (del interior) de una ventana.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct Place {
    #[serde(default, rename = "posicion", skip_serializing_if = "Option::is_none")]
    position: Option<[f32; 2]>,
    #[serde(rename = "tamano")]
    size: [f32; 2],
}

impl Place {
    fn new(position: Option<Pos2>, size: Vec2) -> Self {
        Self {
            position: position.map(|p| [p.x, p.y]),
            size: [size.x, size.y],
        }
    }

    fn position(&self) -> Option<Pos2> {
        self.position.map(|[x, y]| pos2(x, y))
    }

    fn size(&self) -> Vec2 {
        vec2(self.size[0], self.size[1])
    }

    /// Lo mismo, con valores sensatos: un fichero dañado (o editado a mano)
    /// no debe dar ventanas de tamaño absurdo. `None` si no hay nada que
    /// aprovechar.
    fn sanitized(self) -> Option<Self> {
        let [w, h] = self.size;
        if !w.is_finite() || !h.is_finite() {
            return None;
        }
        Some(Self {
            position: self
                .position
                .filter(|p| p.iter().all(|v| v.is_finite() && v.abs() <= 2.0 * MAX_SIDE)),
            size: [w.clamp(MIN_SIZE.x, MAX_SIDE), h.clamp(MIN_SIZE.y, MAX_SIDE)],
        })
    }
}

/// Dónde se dejó la última ventana suelta de cada equipo y tipo de pestaña
/// (la más reciente, al final).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Places {
    #[serde(default, rename = "ventanas")]
    entries: Vec<PlaceEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct PlaceEntry {
    #[serde(rename = "clave")]
    key: String,
    #[serde(flatten)]
    place: Place,
}

impl Places {
    pub(super) fn file(dir: &Path) -> PathBuf {
        dir.join(FILE)
    }

    /// Lee lo guardado. Lo que no se entienda se descarta sin más: es solo
    /// una comodidad.
    fn load(path: &Path) -> Self {
        let Some(value) = std::fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok())
        else {
            return Self::default();
        };
        let entries = value
            .get("ventanas")
            .and_then(|list| list.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|item| serde_json::from_value::<PlaceEntry>(item.clone()).ok())
                    .filter(|entry| !entry.key.is_empty() && entry.key.len() <= 100)
                    .filter_map(|entry| {
                        Some(PlaceEntry {
                            place: entry.place.sanitized()?,
                            key: entry.key,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut places = Self { entries };
        places.trim();
        places
    }

    fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::paths::write_private(path, &serde_json::to_vec_pretty(self)?)
    }

    fn get(&self, key: &str) -> Option<Place> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.key == key)
            .map(|entry| entry.place)
    }

    /// Recuerda dónde ha quedado la ventana de `key`. Devuelve si cambia
    /// algo.
    fn remember(&mut self, key: &str, place: Place) -> bool {
        let Some(place) = place.sanitized() else {
            return false;
        };
        // (Lo de siempre, sin cambios, no se reordena: con varias ventanas
        // se recuerdan todas en cada fotograma.)
        if self
            .entries
            .iter()
            .any(|entry| entry.key == key && entry.place == place)
        {
            return false;
        }
        self.entries.retain(|entry| entry.key != key);
        self.entries.push(PlaceEntry {
            key: key.to_string(),
            place,
        });
        self.trim();
        true
    }

    /// Sin claves repetidas (vale la última) y solo las más recientes.
    fn trim(&mut self) {
        let mut seen = HashSet::new();
        let mut kept: Vec<PlaceEntry> = self
            .entries
            .drain(..)
            .rev()
            .filter(|entry| seen.insert(entry.key.clone()))
            .take(MAX_PLACES)
            .collect();
        kept.reverse();
        self.entries = kept;
    }
}

/// Clave con la que se recuerda el sitio de la ventana de una pestaña: su
/// equipo (o «local») y el tipo de pestaña. Va al fichero tal cual.
fn place_key(tab: &Tab) -> String {
    let who = tab
        .session
        .as_ref()
        .map_or_else(|| "local".to_string(), |s| s.id.to_string());
    let kind = match &tab.kind {
        TabKind::Terminal(_) => "terminal",
        TabKind::Sftp(_) => "explorador",
        TabKind::Desktop(_) => "escritorio",
        TabKind::Editor(_) => "editor",
        TabKind::Follow(_) => "seguir",
        TabKind::Diff(_) => "comparar",
        TabKind::WhatsNew(_) => "novedades",
    };
    format!("{who}/{kind}")
}

/// La posición recordada, solo si la barra de arriba de la ventana caería a
/// la vista: dentro de la franja del monitor de la ventana principal y de
/// otro del mismo tamaño a cada lado (de los monitores no se sabe más). Si
/// no, la ventana la coloca el sistema.
fn plausible(place: Place, monitor: Option<Vec2>) -> Place {
    let Some(monitor) = monitor.filter(|m| m.x >= 100.0 && m.y >= 100.0) else {
        return place;
    };
    let area = Rect::from_min_max(pos2(-monitor.x, 0.0), pos2(2.0 * monitor.x, monitor.y));
    let visible = place.position().is_some_and(|p| {
        let bar = Rect::from_min_size(p, vec2(place.size[0].min(200.0), 30.0));
        area.contains_rect(bar)
    });
    if visible {
        place
    } else {
        Place::new(None, place.size())
    }
}

/// El sitio, dentro del monitor ([`fit`]) y, si ya hay una ventana suelta
/// justo ahí (otra pestaña del mismo equipo, p. ej.), un poco más abajo y a
/// la derecha.
fn cascade(place: Place, taken: &[Pos2], monitor: Option<Vec2>) -> Place {
    let Some(mut position) = place.position() else {
        return place;
    };
    let mut placed = fit(place, monitor);
    for _ in 0..20 {
        placed = fit(Place::new(Some(position), place.size()), monitor);
        let at = placed.position().unwrap_or(position);
        if !taken.iter().any(|t| (*t - at).length() < 8.0) {
            break;
        }
        // (Junto al borde, `fit` la devuelve adentro: avanza por el otro
        // lado.)
        position += vec2(CASCADE, CASCADE);
    }
    placed
}

/// Lo que una ventana suelta lleva alrededor de su pestaña: los márgenes y la
/// barra de arriba. Con menos ancho que en la principal, un terminal perdería
/// columnas al desacoplarlo y, con ellas, el final de las líneas ya escritas.
const AROUND: Vec2 = vec2(16.0, 56.0);

/// Tamaño de la ventana de una pestaña de la que no se recuerda ninguno: el
/// del escritorio remoto si lo tiene (con su cabecera), o el sitio que tenía
/// en la ventana principal.
fn default_size(content: Vec2, desktop: Option<(u32, u32)>, monitor: Option<Vec2>) -> Vec2 {
    let wanted = match desktop {
        Some((w, h)) => vec2(w as f32, h as f32 + 30.0) + AROUND,
        None if content.x >= MIN_SIZE.x && content.y >= MIN_SIZE.y => content + AROUND,
        None => DEFAULT_SIZE,
    };
    let max = monitor
        .filter(|m| m.x >= MIN_SIZE.x && m.y >= MIN_SIZE.y)
        .map_or(vec2(1600.0, 1000.0), |m| m * 0.9);
    wanted.max(MIN_SIZE).min(max.max(MIN_SIZE))
}

/// Sitio de una ventana nueva de la que no se sabe dónde ponerla: un poco
/// más abajo y a la derecha de la esquina de la ventana principal (`main`,
/// su marco en la pantalla), sin salirse del monitor. Sin saber dónde está
/// la principal, la coloca el sistema.
fn near_main(size: Vec2, main: Option<Rect>, monitor: Option<Vec2>) -> Place {
    match main {
        Some(main) => fit(Place::new(Some(main.min + vec2(48.0, 48.0)), size), monitor),
        None => Place::new(None, size),
    }
}

/// Lo que se calcula que ocupan el marco y la barra de título del sistema.
const FRAME: Vec2 = vec2(16.0, 56.0);

/// Si la esquina de la ventana cae en el monitor que se conoce, la sube o la
/// lleva a la izquierda (y, si aun así no cabe, la achica) para que entre
/// entera, con su marco. (Si cae fuera, estará en otro monitor del que no
/// se sabe el tamaño: no se toca.)
fn fit(place: Place, monitor: Option<Vec2>) -> Place {
    let (Some(mut position), Some(monitor)) = (place.position(), monitor) else {
        return place;
    };
    let mut size = place.size();
    if (0.0..monitor.x).contains(&position.x) {
        position.x = position.x.min(monitor.x - FRAME.x - size.x).max(0.0);
        size.x = size.x.min(monitor.x - FRAME.x - position.x).max(MIN_SIZE.x);
    }
    if (0.0..monitor.y).contains(&position.y) {
        position.y = position.y.min(monitor.y - FRAME.y - size.y).max(0.0);
        size.y = size.y.min(monitor.y - FRAME.y - position.y).max(MIN_SIZE.y);
    }
    Place::new(Some(position), size)
}

/// La pestaña que se arrastra se ha sacado de la barra: el puntero está
/// fuera de la ventana, o por encima o por debajo de la fila de pestañas
/// (`row`) a más de [`PULL`] puntos.
fn pulled_out(row: Rect, pointer: Pos2, window: Rect) -> bool {
    !window.contains(pointer) || pointer.y < row.top() - PULL || pointer.y > row.bottom() + PULL
}

/// La pestaña que enseña la ventana principal, de las `ids` (en su orden):
/// la activa si no va suelta; si no, la que enseñaba antes (`previous`) o la
/// más cercana a la activa que no vaya suelta (primero a su izquierda, como
/// al cerrarla). `None`: todas van sueltas (o no hay ninguna).
fn main_tab(
    ids: &[u64],
    active: usize,
    previous: Option<u64>,
    detached: impl Fn(u64) -> bool,
) -> Option<usize> {
    let own = |index: usize| ids.get(index).is_some_and(|id| !detached(*id));
    if own(active) {
        return Some(active);
    }
    if let Some(index) = previous.and_then(|p| ids.iter().position(|id| *id == p))
        && own(index)
    {
        return Some(index);
    }
    let start = active.min(ids.len().saturating_sub(1));
    (0..=start)
        .rev()
        .chain(start + 1..ids.len())
        .find(|&index| own(index))
}

/// La pestaña siguiente (o la anterior) de la ventana principal, sin contar
/// las sueltas.
fn cycle(
    ids: &[u64],
    active: usize,
    forward: bool,
    detached: impl Fn(u64) -> bool,
) -> Option<usize> {
    let count = ids.len();
    let active = active.min(count.saturating_sub(1));
    (1..count)
        .map(|step| {
            if forward {
                (active + step) % count
            } else {
                (active + count - step) % count
            }
        })
        .find(|&index| !detached(ids[index]))
}

/// Ventana en la que sale una pregunta: la de su dueña si sigue suelta;
/// si no (o no tiene), la principal (`None`).
fn owner_window(owner: Option<u64>, detached: impl Fn(u64) -> bool) -> Option<u64> {
    owner.filter(|id| detached(*id))
}

/// Título de la ventana de una pestaña suelta: el de la pestaña, con su
/// marca (campana, disparador) y, si no tiene y hay salida sin ver, un
/// punto.
fn window_title(tab: &Tab) -> String {
    let mark = match tab.mark() {
        "" if tab.unseen => "• ",
        mark => mark,
    };
    // El título lo lee el sistema (la barra de tareas, un vídeo): con el
    // modo presentación va tapado (véase `crate::mask`).
    format!("{mark}{}", crate::mask::names(&tab.title))
}

/// Icono de las ventanas sueltas (el de la aplicación), leído una sola vez:
/// egui solo se lo vuelve a dar al sistema si cambia.
fn icon() -> Option<Arc<egui::IconData>> {
    static ICON: OnceLock<Option<Arc<egui::IconData>>> = OnceLock::new();
    ICON.get_or_init(|| {
        eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icono-256.png"))
            .ok()
            .map(Arc::new)
    })
    .clone()
}

/// Por qué no se puede desacoplar esta pestaña (ya traducido); `None` si se
/// puede.
pub(super) fn why_not(tab: &Tab, available: bool) -> Option<&'static str> {
    if !available {
        Some(tr(
            "Este sistema no deja abrir más ventanas: las pestañas no se pueden desacoplar",
        ))
    } else if tab.x_server {
        Some(tr(
            "La pantalla del servidor X va siempre en la ventana principal. Para que cada \
             aplicación tenga su propia ventana, elige «cada una en su ventana» en los ajustes, \
             en «Aplicaciones gráficas (X11)».",
        ))
    } else {
        None
    }
}

/// La entrada «Desacoplar en una ventana» del menú de una pestaña,
/// desactivada (con el porqué) si no se puede. Devuelve si se ha elegido.
pub(super) fn menu_entry(ui: &mut egui::Ui, why_not: Option<&str>) -> bool {
    let button = ui
        .add_enabled(
            why_not.is_none(),
            egui::Button::new(tr("Desacoplar en una ventana")),
        )
        .on_hover_text(tr(
            "Lleva la pestaña a una ventana propia, con la misma conexión",
        ));
    let button = match why_not {
        Some(reason) => button.on_disabled_hover_text(reason),
        None => button,
    };
    if button.clicked() {
        ui.close();
        return true;
    }
    false
}

/// Preguntas y ventanas modales que salen en la ventana donde se pidieron.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Dialog {
    /// La paleta de órdenes.
    Palette,
    /// ¿Cerrar pestañas con sesiones conectadas?
    Close,
    /// ¿Reconectar una pestaña con la sesión conectada?
    Reconnect,
    /// Los valores de las preguntas de un snippet.
    Snippet,
    /// Contraseñas y huellas que piden las conexiones (en la ventana en la
    /// que esté el usuario).
    Prompt,
}

impl Dialog {
    const ALL: [Dialog; 5] = [
        Dialog::Palette,
        Dialog::Close,
        Dialog::Reconnect,
        Dialog::Snippet,
        Dialog::Prompt,
    ];
}

/// La ventana de una pestaña suelta.
struct Window {
    viewport: ViewportId,
    /// Sitio con el que se creó. Se le da siempre el mismo a egui: solo
    /// pide al sistema lo que cambia, y así no deshace lo que haga el
    /// usuario.
    initial: Place,
    /// Se creó con la barra de título del sistema (luego la pone o la quita
    /// `titlebar`, si cambia el ajuste).
    decorated: bool,
    focused: bool,
    minimized: bool,
    /// Traerla al frente en el próximo fotograma.
    raise: bool,
    /// Marca que llevaba el título (para pedir atención una vez por aviso).
    mark: &'static str,
}

impl Window {
    fn new(tab: u64, initial: Place, decorated: bool) -> Self {
        Self {
            viewport: ViewportId::from_hash_of(("godremote-suelta", tab)),
            initial,
            decorated,
            focused: false,
            minimized: false,
            raise: false,
            mark: "",
        }
    }

    /// Cómo debe ser la ventana. egui aplica al sistema lo que cambie de un
    /// fotograma a otro (aquí, solo el título).
    fn builder(&self, title: String) -> egui::ViewportBuilder {
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_app_id("godremote")
            .with_inner_size(self.initial.size())
            .with_min_inner_size(MIN_SIZE)
            .with_decorations(self.decorated);
        if let Some(position) = self.initial.position() {
            builder = builder.with_position(position);
        }
        if let Some(icon) = icon() {
            builder = builder.with_icon(icon);
        }
        builder
    }
}

/// Las pestañas sueltas y lo que se recuerda de sus ventanas.
#[derive(Default)]
pub(super) struct DetachUi {
    /// Por identificador de pestaña.
    windows: BTreeMap<u64, Window>,
    /// egui puede abrir más ventanas (no en todos los sistemas).
    available: bool,
    /// Tamaño del monitor de la ventana principal y dónde está su marco.
    monitor: Option<Vec2>,
    main_rect: Option<Rect>,
    /// Sitios recordados (se leen la primera vez que hacen falta) y desde
    /// cuándo hay cambios sin guardar.
    places: Option<Places>,
    unsaved: Option<Instant>,
    /// Última pestaña que enseñó la ventana principal.
    main_active: Option<u64>,
    /// Ventana en la que ha estado el usuario por última vez (la de una
    /// pestaña suelta; `None`: la principal).
    last_focus: Option<u64>,
    /// Ventana en la que sale cada pregunta abierta (`None`: la principal).
    owners: HashMap<Dialog, Option<u64>>,
    /// Ventanas y preguntas de la principal en el fotograma anterior.
    main_layers: HashSet<egui::LayerId>,
    /// Último clic en una ventana suelta (o elección en su paleta).
    last_click: Option<Instant>,
    /// Traer al frente la ventana principal.
    raise_main: bool,
    /// La pestaña que se arrastra está fuera de la barra y, si se sabe,
    /// dónde está el puntero en la pantalla.
    drag_out: bool,
    drag_screen: Option<Pos2>,
}

impl DetachUi {
    /// La pestaña va suelta, en su propia ventana.
    pub(super) fn has(&self, tab: u64) -> bool {
        self.windows.contains_key(&tab)
    }

    /// Lo que se acaba de abrir sale en la ventana principal: se trae al
    /// frente.
    pub(super) fn raise_main(&mut self) {
        self.raise_main = true;
    }

    /// Su ventana tiene el foco: el usuario la está mirando.
    pub(super) fn is_focused(&self, tab: u64) -> bool {
        self.windows.get(&tab).is_some_and(|w| w.focused)
    }

    /// Va suelta y su ventana se ve (no está minimizada).
    pub(super) fn is_shown(&self, tab: u64) -> bool {
        self.windows.get(&tab).is_some_and(|w| !w.minimized)
    }

    /// Se pueden desacoplar pestañas en este sistema.
    pub(super) fn available(&self) -> bool {
        self.available
    }
}

impl App {
    /// Al empezar cada fotograma de la ventana principal.
    pub(super) fn detach_begin(&mut self, ctx: &egui::Context) {
        self.detach.available = !ctx.embed_viewports();
        (self.detach.monitor, self.detach.main_rect) =
            ctx.input(|i| (i.viewport().monitor_size, i.viewport().outer_rect));
        if self.detach.places.is_none() {
            let path = Places::file(&crate::paths::data_dir());
            self.detach.places = Some(Places::load(&path));
        }
        // (Las de pestañas que ya no existen desaparecen.)
        let tabs = &self.tabs;
        self.detach
            .windows
            .retain(|id, _| tabs.iter().any(|tab| tab.id == *id));
        if ctx.input(|i| i.focused)
            || self
                .detach
                .last_focus
                .is_some_and(|id| !self.detach.has(id))
        {
            self.detach.last_focus = None;
        }
        self.fix_active();
    }

    pub(super) fn tab_index(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    /// La pestaña activa de la ventana principal es siempre una de las
    /// suyas (o ninguna: más allá de la última).
    pub(super) fn fix_active(&mut self) {
        let ids: Vec<u64> = self.tabs.iter().map(|tab| tab.id).collect();
        let detach = &self.detach;
        match main_tab(&ids, self.active, detach.main_active, |id| detach.has(id)) {
            Some(index) => {
                self.detach.main_active = Some(ids[index]);
                if index != self.active {
                    self.active = index;
                    self.focus_active_terminal();
                }
            }
            None => self.active = self.tabs.len(),
        }
    }

    /// Lleva la pestaña `index` a su propia ventana; `at`: dónde ponerla
    /// (en puntos de la pantalla), si se ha soltado allí.
    pub(super) fn detach_tab(&mut self, index: usize, at: Option<Pos2>) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if self.detach.has(tab.id) {
            return;
        }
        if let Some(reason) = why_not(tab, self.detach.available) {
            self.notify(reason, true);
            return;
        }
        let id = tab.id;
        let desktop = match &tab.kind {
            TabKind::Desktop(view) => view.remote_size(),
            _ => None,
        };
        let monitor = self.detach.monitor;
        let remembered = self
            .detach
            .places
            .as_ref()
            .and_then(|places| places.get(&place_key(tab)));
        let mut place = match remembered {
            Some(place) => plausible(place, monitor),
            None => Place::new(None, default_size(self.content_size, desktop, monitor)),
        };
        match at {
            Some(at) => place = fit(Place::new(Some(at), place.size()), monitor),
            None if place.position().is_none() => {
                place = near_main(place.size(), self.detach.main_rect, monitor);
            }
            None => {}
        }
        // (Las de pestañas recién cerradas aún están: no cuentan.)
        let taken: Vec<Pos2> = self
            .detach
            .windows
            .iter()
            .filter(|(id, _)| self.tabs.iter().any(|tab| tab.id == **id))
            .filter_map(|(_, w)| w.initial.position())
            .collect();
        // (Que quepa en el monitor y no caiga justo encima de otra.)
        let place = cascade(place, &taken, monitor);
        let decorated = !titlebar::wanted(&self.settings);
        self.detach
            .windows
            .insert(id, Window::new(id, place, decorated));
        // El teclado, a su ventana nueva.
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.request_focus();
        }
        // (Ni en el mosaico ni en la difusión cambia nada más: el mosaico
        // se salta las sueltas.)
        self.fix_active();
    }

    /// Desacopla la pestaña `id` (al reabrirla, si iba suelta).
    pub(super) fn detach_by_id(&mut self, id: u64) {
        if let Some(index) = self.tab_index(id) {
            self.detach_tab(index, None);
        }
    }

    /// Devuelve la pestaña a la ventana principal, al final de la barra, y
    /// la deja a la vista.
    pub(super) fn attach_tab(&mut self, id: u64) {
        if self.detach.windows.remove(&id).is_none() {
            return;
        }
        self.save_places(true);
        let Some(index) = self.tab_index(id) else {
            return;
        };
        let last = self.tabs.len() - 1;
        self.move_tab(index, last);
        self.active = last;
        self.detach.main_active = Some(id);
        if self.detach.last_focus == Some(id) {
            self.detach.last_focus = None;
        }
        self.focus_active_terminal();
        self.detach.raise_main = true;
    }

    /// Trae a la vista una pestaña: en la ventana principal o, si va
    /// suelta, su ventana.
    pub(super) fn show_tab(&mut self, index: usize) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if let Some(window) = self.detach.windows.get_mut(&tab.id) {
            window.raise = true;
            return;
        }
        self.active = index;
        self.focus_active_terminal();
    }

    /// Pasa a la pestaña siguiente o a la anterior de la ventana principal.
    /// (En una ventana suelta no hay otras: no hace nada.)
    pub(super) fn cycle_tabs(&mut self, forward: bool) {
        if self
            .tabs
            .get(self.active)
            .is_some_and(|tab| self.detach.has(tab.id))
        {
            return;
        }
        let ids: Vec<u64> = self.tabs.iter().map(|tab| tab.id).collect();
        let detach = &self.detach;
        if let Some(index) = cycle(&ids, self.active, forward, |id| detach.has(id)) {
            self.active = index;
            self.focus_active_terminal();
        }
    }

    /// Las órdenes de la paleta para la pestaña activa: desacoplarla o, en
    /// una ventana suelta, devolverla a la principal.
    pub(super) fn detach_palette_items(&self, items: &mut Vec<PaletteItem>) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let (label, command) = if self.detach.has(tab.id) {
            (tr("Volver a la ventana principal"), Command::AttachTab)
        } else if why_not(tab, self.detach.available).is_none() {
            (
                tr("Desacoplar la pestaña en una ventana"),
                Command::DetachTab,
            )
        } else {
            return;
        };
        items.push(PaletteItem {
            kind: mark!("Acción"),
            label: label.to_string(),
            detail: tab.title.clone(),
            action: PaletteAction::Command(command),
        });
    }

    /// Órdenes `DetachTab` y `AttachTab` de la paleta.
    pub(super) fn detach_command(&mut self, command: Command) {
        let Some(id) = self.tabs.get(self.active).map(|tab| tab.id) else {
            return;
        };
        match command {
            Command::DetachTab => self.detach_tab(self.active, None),
            Command::AttachTab => self.attach_tab(id),
            _ => {}
        }
    }

    /// Si todas las pestañas van sueltas, la ventana principal lo dice (y
    /// devuelve `true`).
    pub(super) fn detached_only_ui(&mut self, ui: &mut egui::Ui) -> bool {
        if self.tabs.is_empty() || self.tabs.get(self.active).is_some() {
            return false;
        }
        let mut show = None;
        let mut attach = None;
        ui.add_space(16.0);
        ui.label(RichText::new(tr("Todas las pestañas van en su propia ventana.")).strong());
        ui.add_space(8.0);
        egui::Grid::new("detached_only")
            .num_columns(3)
            .spacing(vec2(12.0, 6.0))
            .show(ui, |ui| {
                for (index, tab) in self.tabs.iter().enumerate() {
                    let (icon, color) = tab_badge(tab, ui.visuals());
                    ui.horizontal(|ui| {
                        status_dot(ui, color);
                        let title = crate::mask::names(&tab.title);
                        ui.label(format!("{}{icon} {title}", tab.mark()));
                    });
                    if ui.button(tr("Ir a su ventana")).clicked() {
                        show = Some(index);
                    }
                    if ui.button(tr("Volver a la ventana principal")).clicked() {
                        attach = Some(tab.id);
                    }
                    ui.end_row();
                }
            });
        if let Some(index) = show {
            self.show_tab(index);
        }
        if let Some(id) = attach {
            self.attach_tab(id);
        }
        true
    }

    /// Mientras se arrastra la pestaña `id`: si se ha sacado de la barra (de
    /// la que `rects` son las pestañas), se avisa de que al soltarla irá a
    /// su propia ventana y devuelve `true` (no se reordena).
    pub(super) fn drag_tab_out(&mut self, ui: &egui::Ui, id: u64, rects: &[Rect]) -> bool {
        let detachable = self
            .tabs
            .iter()
            .find(|tab| tab.id == id)
            .is_some_and(|tab| why_not(tab, self.detach.available).is_none());
        let row = rects
            .iter()
            .filter(|r| r.width() > 0.0)
            .copied()
            .reduce(Rect::union);
        let (pointer, inner) = ui.input(|i| (i.pointer.latest_pos(), i.viewport().inner_rect));
        let window = ui.ctx().viewport_rect();
        let out = detachable
            && match (row, pointer) {
                (Some(row), Some(pointer)) => pulled_out(row, pointer, window),
                // (Fuera de la ventana el puntero puede dejar de verse: si
                // ya estaba fuera, sigue fuera.)
                (_, None) => self.detach.drag_out,
                (None, Some(_)) => false,
            };
        self.detach.drag_out = out;
        if !out {
            self.detach.drag_screen = None;
            return false;
        }
        if let Some(pointer) = pointer {
            self.detach.drag_screen = inner.map(|inner| inner.min + pointer.to_vec2());
            egui::Area::new(egui::Id::unique("godremote_detach_hint"))
                .order(egui::Order::Tooltip)
                .fixed_pos(pointer + vec2(16.0, 18.0))
                .interactable(false)
                .constrain(true)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.label(tr("Suéltala para abrirla en su propia ventana"));
                    });
                });
        }
        true
    }

    /// Al soltar la pestaña que se arrastraba: si estaba fuera de la barra,
    /// a su propia ventana, donde se ha soltado.
    pub(super) fn drop_tab_out(&mut self, id: u64) {
        if !std::mem::take(&mut self.detach.drag_out) {
            return;
        }
        // (Con el puntero sobre su barra de arriba.)
        let at = self.detach.drag_screen.take().map(|p| p - vec2(80.0, 16.0));
        if let Some(index) = self.tab_index(id) {
            self.detach_tab(index, at);
        }
    }

    /// Si una pregunta (`dialog`) sale en la ventana `window` (`None`: la
    /// principal). Sin la pregunta abierta, la principal llama igual a quien
    /// la pinta (como siempre).
    pub(super) fn shows_dialog(&mut self, dialog: Dialog, window: Option<u64>) -> bool {
        if !self.dialog_open(dialog) {
            self.detach.owners.remove(&dialog);
            return window.is_none();
        }
        // Las de las conexiones (contraseñas, huellas), donde esté el
        // usuario: no se sabe de qué pestaña son. Las demás, donde se
        // pidieron (lo anota cada ventana suelta).
        let owner = match dialog {
            Dialog::Prompt => self.detach.last_focus,
            _ => *self.detach.owners.entry(dialog).or_insert(None),
        };
        let detach = &self.detach;
        owner_window(owner, |id| detach.has(id)) == window
    }

    fn dialog_open(&self, dialog: Dialog) -> bool {
        match dialog {
            Dialog::Palette => self.palette.is_some(),
            Dialog::Close => self.pending_close.is_some(),
            Dialog::Reconnect => self.pending_reconnect.is_some(),
            Dialog::Snippet => self.snippet_prompt.is_some(),
            Dialog::Prompt => !self.prompts.is_empty(),
        }
    }

    fn open_dialogs(&self) -> [bool; 5] {
        Dialog::ALL.map(|dialog| self.dialog_open(dialog))
    }

    /// Las preguntas que se han abierto desde la ventana suelta de `tab`
    /// (no lo estaban en `before`) salen en ella.
    fn claim_dialogs(&mut self, before: [bool; 5], tab: u64) {
        for (dialog, was_open) in Dialog::ALL.into_iter().zip(before) {
            if dialog != Dialog::Prompt && !was_open && self.dialog_open(dialog) {
                self.detach.owners.insert(dialog, Some(tab));
            }
        }
    }

    /// Guarda los sitios recordados si han cambiado (pasado un rato desde el
    /// último cambio, o ya si `now`).
    fn save_places(&mut self, now: bool) {
        let Some(since) = self.detach.unsaved else {
            return;
        };
        if !now && since.elapsed() < SAVE_EVERY {
            return;
        }
        self.detach.unsaved = None;
        if let Some(places) = &self.detach.places {
            // (Si no se puede escribir, se pierde una comodidad: sin aviso.)
            let _ = places.save(&Places::file(&crate::paths::data_dir()));
        }
    }

    /// Las ventanas de las pestañas sueltas. Se llama al final de cada
    /// fotograma de la ventana principal: cada una se pinta dentro de él (en
    /// egui son *viewports* inmediatos).
    pub(super) fn detached_windows_ui(&mut self, ctx: &egui::Context) {
        // ¿Ha aparecido en la principal algo nuevo (una ventana, una
        // pregunta) por un clic en una suelta? Se trae al frente.
        let layers: HashSet<egui::LayerId> = ctx
            .memory(|m| m.areas().visible_layer_ids())
            .into_iter()
            .filter(|layer| matches!(layer.order, egui::Order::Middle | egui::Order::Foreground))
            .collect();
        let appeared = layers.iter().any(|l| !self.detach.main_layers.contains(l));
        self.detach.main_layers = layers;
        if appeared
            && self
                .detach
                .last_click
                .is_some_and(|at| at.elapsed() < RAISE_AFTER_CLICK)
        {
            self.detach.raise_main = true;
        }

        let ids: Vec<u64> = self.detach.windows.keys().copied().collect();
        for id in ids {
            let Some(tab) = self.tabs.iter().find(|tab| tab.id == id) else {
                continue;
            };
            let title = window_title(tab);
            let Some(window) = self.detach.windows.get_mut(&id) else {
                continue;
            };
            let viewport = window.viewport;
            if std::mem::take(&mut window.raise) {
                ctx.send_viewport_cmd_to(viewport, ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd_to(viewport, ViewportCommand::Focus);
            }
            let builder = window.builder(title);
            ctx.show_viewport_immediate(viewport, builder, |ui, _| {
                self.detached_window_ui(ui, id);
            });
        }
        if std::mem::take(&mut self.detach.raise_main) {
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
        }
        self.save_places(false);
    }

    /// Lo que se sabe de la ventana de la pestaña `id` en este fotograma:
    /// si tiene el foco, si está minimizada, dónde está y su tamaño. (Donde
    /// no se sabe el sitio, en Wayland, egui tampoco da el tamaño: vale el
    /// de lo que se pinta, `painted`.)
    fn note_window(&mut self, id: u64, info: &egui::ViewportInfo, painted: Vec2) {
        let key = self.tabs.iter().find(|tab| tab.id == id).map(place_key);
        let Some(window) = self.detach.windows.get_mut(&id) else {
            return;
        };
        window.focused = info.focused.unwrap_or(false);
        window.minimized = info.minimized.unwrap_or(false);
        if window.focused {
            self.detach.last_focus = Some(id);
        }
        // Se recuerda el sitio de la ventana normal (ni minimizada, ni
        // maximizada, ni a pantalla completa).
        let normal = !window.minimized
            && !info.maximized.unwrap_or(false)
            && !info.fullscreen.unwrap_or(false);
        if let (true, Some(key), Some(places)) = (normal, key, self.detach.places.as_mut()) {
            let size = info.inner_rect.map_or(painted, |inner| inner.size());
            let place = Place::new(info.outer_rect.map(|r| r.min), size);
            if places.remember(&key, place) {
                self.detach.unsaved.get_or_insert_with(Instant::now);
            }
        }
    }

    /// Tras cada paso del fotograma de la ventana suelta de `me`: si la
    /// pestaña activa ya no es la suya (se ha abierto otra, se ha elegido
    /// otra en la paleta…), lo anota en `intent` y vuelve a la suya.
    /// Devuelve si sigue suelta (si no, ya no hay nada que pintar en ella).
    fn settle(&mut self, me: u64, intent: &mut Option<u64>) -> bool {
        let Some(index) = self.tab_index(me) else {
            // Se ha cerrado: que otra haya quedado activa no es elección de
            // nadie.
            return false;
        };
        if !self.detach.has(me) {
            // Ha vuelto a la ventana principal.
            *intent = Some(me);
            return false;
        }
        let now = self.tabs.get(self.active).map(|tab| tab.id);
        if now != Some(me) {
            if now.is_some() {
                *intent = now;
            }
            self.active = index;
        }
        true
    }

    /// El fotograma de la ventana de la pestaña suelta `id`.
    fn detached_window_ui(&mut self, ui: &mut egui::Ui, id: u64) {
        let ctx = ui.ctx().clone();
        let Some(index) = self.tab_index(id) else {
            return;
        };
        let (info, painted) = ctx.input(|i| (i.viewport().clone(), i.viewport_rect().size()));
        self.note_window(id, &info, painted);
        let focused = info.focused.unwrap_or(false);
        let (clicked, active_input) = ctx.input(|i| {
            (
                i.pointer.any_pressed(),
                !i.events.is_empty() || i.pointer.any_down(),
            )
        });
        if clicked {
            self.detach.last_click = Some(Instant::now());
        }
        // Lo que se hace aquí también cuenta para bloquear el baúl por
        // inactividad.
        if active_input {
            self.last_activity = Instant::now();
        }

        // Mientras se pinta, su pestaña es la activa.
        let main_active = self.tabs.get(self.active).map(|tab| tab.id);
        let before = self.open_dialogs();
        // (La pregunta por los ficheros sin guardar sale en la principal.)
        let editors_asking = self.editors.asking();
        self.active = index;
        let mut intent = None;
        let mut attach = false;

        // Los atajos, con el teclado de esta ventana.
        self.dispatch_shortcuts(&ctx);
        let mut alive = self.settle(id, &mut intent);
        // Cerrar la ventana es cerrar la pestaña, con la pregunta de siempre
        // si tiene una sesión conectada.
        if alive && info.close_requested() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.request_close(&[self.active]);
            alive = self.settle(id, &mut intent);
        }

        if alive {
            let title_bar = titlebar::TitleBar::begin_with(
                &ctx,
                titlebar::wanted(&self.settings),
                egui::Id::unique(("godremote_detached_titlebar", id)),
            );
            let bar = egui::Panel::top(("detached_bar", id))
                .frame(title_bar.frame(ui.style()))
                .show(ui, |ui| {
                    title_bar.toolbar(ui, |ui, fit| attach = self.detached_bar(ui, fit));
                });
            refocus::bar(ui, bar.response.rect, None);
            if focused && let Some(notice) = self.notices.current() {
                // (Con el modo presentación, tapado: `crate::mask`.)
                let message = crate::mask::foreign(&notice.text).into_owned();
                let is_error = notice.is_error;
                let status = egui::Panel::bottom(("detached_status", id))
                    .frame(chrome::bar_frame(ui.style()))
                    .show(ui, |ui| {
                        let color = if is_error {
                            ui.visuals().error_fg_color
                        } else {
                            ok_color()
                        };
                        ui.add(egui::Label::new(RichText::new(&message).color(color)).truncate())
                            .on_hover_text(message);
                    });
                refocus::bar(ui, status.response.rect, None);
            } else {
                // Que el aviso salga o se vaya no puede cambiar el
                // identificador de lo que viene detrás: el terminal perdería
                // el teclado, y el clic que hubiera a medias.
                ui.skip_ahead_auto_ids(1);
            }
            egui::CentralPanel::default().show(ui, |ui| {
                // El color de la carpeta o del equipo, como en la principal.
                if let Some(color) = self
                    .tabs
                    .get(self.active)
                    .and_then(|tab| tab.session.as_ref())
                    .and_then(|session| session.color)
                {
                    let (band, _) = ui
                        .allocate_exact_size(vec2(ui.available_width(), 3.0), egui::Sense::hover());
                    let color = chrome::visible_on(color.color32(), ui.visuals().panel_fill);
                    ui.painter().rect_filled(band, 1.0, color);
                }
                self.active_tab_ui(ui);
            });
            title_bar.finish(&ctx);
            alive = self.settle(id, &mut intent);
        } else {
            egui::CentralPanel::default().show(ui, |_| {});
        }

        // Las preguntas que son de esta ventana.
        for dialog in Dialog::ALL {
            if !alive {
                break;
            }
            self.claim_dialogs(before, id);
            if !self.shows_dialog(dialog, Some(id)) {
                continue;
            }
            match dialog {
                Dialog::Palette => {
                    self.palette_ui(&ctx);
                    // Lo elegido puede abrir algo en la principal.
                    if self.palette.is_none() {
                        self.detach.last_click = Some(Instant::now());
                    }
                }
                Dialog::Close => self.close_confirm_ui(&ctx),
                Dialog::Reconnect => self.reconnect_confirm_ui(&ctx),
                Dialog::Snippet => self.snippet_prompt_ui(&ctx),
                Dialog::Prompt => self.prompt_ui(&ctx),
            }
            alive = self.settle(id, &mut intent);
        }

        if alive {
            self.refocus_after_bars(&ctx);
        }

        // Un aviso nuevo (campana, disparador) con la ventana en segundo
        // plano: se pide atención al sistema, como la principal.
        if alive
            && let Some(tab) = self.tabs.get(self.active)
            && let Some(window) = self.detach.windows.get_mut(&id)
        {
            let mark = tab.mark();
            if !mark.is_empty() && window.mark != mark && !focused {
                ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(
                    egui::UserAttentionType::Informational,
                ));
            }
            window.mark = mark;
        }

        // Si ha hecho falta preguntar en la principal (cerrar un editor con
        // cambios, p. ej.), se trae al frente.
        if !editors_asking && self.editors.asking() {
            self.detach.raise_main = true;
        }
        self.finish_detached_pass(id, main_active, intent, attach);
    }

    /// La barra de arriba de una ventana suelta: el estado y el nombre de la
    /// pestaña y el botón que la devuelve a la ventana principal (devuelve
    /// si se ha pulsado). Con la barra de título integrada, hace de barra de
    /// título.
    fn detached_bar(&mut self, ui: &mut egui::Ui, fit: titlebar::Fit) -> bool {
        let active = self.active;
        let Some(tab) = self.tabs.get(active) else {
            return false;
        };
        // Lo mismo que el menú de la pestaña en la barra de la principal,
        // con lo que tiene sentido aquí.
        let offers_reconnect = super::tab_strip::offers_reconnect(tab);
        let mut reconnect = false;
        let mut attach = false;
        titlebar::row(ui, fit, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if fit.title {
                    tr("⬅ Volver a la ventana principal")
                } else {
                    "⬅"
                };
                if ui
                    .button(label)
                    .on_hover_text(tr(
                        "Devuelve esta pestaña a la barra de pestañas de la ventana principal, \
                         sin reconectar",
                    ))
                    .clicked()
                {
                    attach = true;
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let (icon, color) = tab_badge(tab, ui.visuals());
                    status_dot(ui, color);
                    let title = crate::mask::names(&tab.title);
                    let label = ui.add(
                        egui::Label::new(
                            RichText::new(format!("{}{icon} {title}", tab.mark())).strong(),
                        )
                        .truncate()
                        .sense(egui::Sense::click()),
                    );
                    if offers_reconnect {
                        label.context_menu(|ui| {
                            if ui.button(tr("🔄 Reconectar")).clicked() {
                                reconnect = true;
                                ui.close();
                            }
                        });
                    }
                });
            });
        });
        if reconnect {
            self.request_reconnect(active);
        }
        attach
    }

    /// Al terminar el fotograma de una ventana suelta: la ventana principal
    /// vuelve a su pestaña activa, salvo que desde la suelta se haya pedido
    /// otra (`intent`: una pestaña nueva, una elegida en la paleta o la
    /// propia, devuelta a la principal); entonces se enseña esa, trayendo al
    /// frente su ventana.
    fn finish_detached_pass(
        &mut self,
        me: u64,
        main_active: Option<u64>,
        intent: Option<u64>,
        attach: bool,
    ) {
        let restore = |app: &mut App| {
            app.active = main_active
                .and_then(|id| app.tab_index(id))
                .unwrap_or(app.tabs.len());
        };
        if attach && self.detach.has(me) {
            restore(self);
            self.attach_tab(me);
            return;
        }
        match intent.and_then(|id| Some((id, self.tab_index(id)?))) {
            Some((id, _)) if self.detach.has(id) => {
                restore(self);
                if id != me
                    && let Some(window) = self.detach.windows.get_mut(&id)
                {
                    window.raise = true;
                }
            }
            Some((id, index)) => {
                self.active = index;
                self.detach.main_active = Some(id);
                self.focus_active_terminal();
                self.detach.raise_main = true;
            }
            None => restore(self),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_remembered_per_key_most_recent_last() {
        let mut places = Places::default();
        let a = Place::new(Some(pos2(10.0, 20.0)), vec2(800.0, 600.0));
        let b = Place::new(None, vec2(1000.0, 700.0));
        assert!(places.remember("uno/terminal", a));
        // Lo mismo otra vez no cambia nada (no hay que guardar).
        assert!(!places.remember("uno/terminal", a));
        assert!(places.remember("dos/explorador", b));
        // Tampoco si no es la última: nada que guardar.
        assert!(!places.remember("uno/terminal", a));
        assert_eq!(places.entries.last().unwrap().key, "dos/explorador");
        assert_eq!(places.get("uno/terminal"), Some(a));
        assert_eq!(places.get("dos/explorador"), Some(b));
        assert_eq!(places.get("tres/terminal"), None);
        // Al volver a usar una, pasa al final.
        let moved = Place::new(Some(pos2(50.0, 60.0)), vec2(800.0, 600.0));
        assert!(places.remember("uno/terminal", moved));
        assert_eq!(places.entries.len(), 2);
        assert_eq!(places.entries.last().unwrap().key, "uno/terminal");
        assert_eq!(places.get("uno/terminal"), Some(moved));
        // Solo las más recientes.
        for n in 0..MAX_PLACES + 20 {
            places.remember(&format!("{n}/terminal"), a);
        }
        assert_eq!(places.entries.len(), MAX_PLACES);
        assert_eq!(places.get("uno/terminal"), None);
        assert!(
            places
                .get(&format!("{}/terminal", MAX_PLACES + 19))
                .is_some()
        );
    }

    #[test]
    fn absurd_places_are_tamed() {
        let tiny = Place::new(Some(pos2(5.0, 5.0)), vec2(10.0, 10.0));
        assert_eq!(tiny.sanitized().unwrap().size(), MIN_SIZE);
        let huge = Place::new(Some(pos2(1e9, 5.0)), vec2(1e9, 1e9));
        let tamed = huge.sanitized().unwrap();
        assert_eq!(tamed.size(), vec2(MAX_SIDE, MAX_SIDE));
        assert_eq!(tamed.position(), None);
        let broken = Place::new(None, vec2(f32::NAN, 300.0));
        assert_eq!(broken.sanitized(), None);
        let mut places = Places::default();
        assert!(!places.remember("x/terminal", broken));
    }

    #[test]
    fn places_survive_a_restart_and_bad_files_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = Places::file(dir.path());
        assert!(path.ends_with(FILE));
        // Sin fichero: nada.
        assert_eq!(Places::load(&path), Places::default());
        let mut places = Places::default();
        let place = Place::new(Some(pos2(100.0, 80.0)), vec2(900.0, 500.0));
        places.remember("local/terminal", place);
        places.remember("x/escritorio", Place::new(None, vec2(1024.0, 838.0)));
        places.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"clave\": \"local/terminal\""));
        assert!(text.contains("\"posicion\""));
        assert_eq!(Places::load(&path), places);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // Entradas dañadas entre otras buenas: se quedan las buenas.
        std::fs::write(
            &path,
            r#"{"ventanas":[{"clave":"a/terminal","tamano":[800,600]},
                {"clave":"b/terminal"},{"tamano":[1,2]},42,
                {"clave":"c/terminal","posicion":[1,2],"tamano":["x",3]},
                {"clave":"d/terminal","tamano":[50,50],"otra":1}],"version":3}"#,
        )
        .unwrap();
        let loaded = Places::load(&path);
        assert_eq!(loaded.entries.len(), 2);
        assert_eq!(loaded.get("a/terminal").unwrap().size(), vec2(800.0, 600.0));
        assert_eq!(loaded.get("d/terminal").unwrap().size(), MIN_SIZE);
        // Un fichero que no es JSON: nada.
        std::fs::write(&path, "no es json").unwrap();
        assert_eq!(Places::load(&path), Places::default());
    }

    #[test]
    fn remembered_positions_must_be_on_screen() {
        let monitor = Some(vec2(1920.0, 1080.0));
        let at = |x: f32, y: f32| Place::new(Some(pos2(x, y)), vec2(800.0, 600.0));
        // En el monitor, o en otro igual a cada lado: se respeta.
        assert_eq!(plausible(at(100.0, 100.0), monitor), at(100.0, 100.0));
        assert_eq!(plausible(at(2500.0, 100.0), monitor), at(2500.0, 100.0));
        assert_eq!(plausible(at(-1500.0, 0.0), monitor), at(-1500.0, 0.0));
        // Con la barra fuera (por arriba, por abajo o muy lejos): que la
        // coloque el sistema, con el mismo tamaño.
        for (x, y) in [
            (100.0, -50.0),
            (100.0, 1070.0),
            (6000.0, 100.0),
            (-4000.0, 9.0),
        ] {
            let fixed = plausible(at(x, y), monitor);
            assert_eq!(fixed.position(), None, "{x},{y}");
            assert_eq!(fixed.size(), vec2(800.0, 600.0));
        }
        // Sin saber el monitor, no se toca.
        assert_eq!(plausible(at(6000.0, 100.0), None), at(6000.0, 100.0));
    }

    #[test]
    fn windows_of_the_same_host_do_not_stack_exactly() {
        let place = Place::new(Some(pos2(100.0, 100.0)), vec2(800.0, 600.0));
        assert_eq!(cascade(place, &[], None), place);
        assert_eq!(cascade(place, &[pos2(500.0, 500.0)], None), place);
        let taken = [pos2(100.0, 100.0), pos2(130.0, 130.0)];
        assert_eq!(
            cascade(place, &taken, None).position(),
            Some(pos2(160.0, 160.0))
        );
        // Sin posición, la pone el sistema: nada que mover.
        let free = Place::new(None, vec2(800.0, 600.0));
        assert_eq!(cascade(free, &taken, None), free);
        // Junto al borde de abajo del monitor no se apilan: avanza a la
        // derecha (y cabe entera).
        let monitor = Some(vec2(1400.0, 900.0));
        let low = Place::new(Some(pos2(100.0, 300.0)), vec2(800.0, 700.0));
        let first = cascade(low, &[], monitor);
        assert_eq!(first.position(), Some(pos2(100.0, 144.0)));
        let second = cascade(low, &[first.position().unwrap()], monitor);
        assert_eq!(second.position(), Some(pos2(130.0, 144.0)));
    }

    #[test]
    fn new_windows_get_a_sensible_size() {
        let monitor = Some(vec2(1920.0, 1080.0));
        // El sitio que tenía la pestaña, más lo que lleva alrededor.
        assert_eq!(
            default_size(vec2(1000.0, 700.0), None, monitor),
            vec2(1016.0, 756.0)
        );
        // Un escritorio remoto, a su tamaño (sin pasar del monitor).
        assert_eq!(
            default_size(vec2(1000.0, 700.0), Some((1280, 720)), monitor),
            vec2(1296.0, 806.0)
        );
        assert_eq!(
            default_size(vec2(1000.0, 700.0), Some((3840, 2160)), monitor),
            vec2(1728.0, 972.0)
        );
        // Sin sitio conocido, el de siempre.
        assert_eq!(default_size(Vec2::ZERO, None, None), DEFAULT_SIZE);
    }

    #[test]
    fn new_windows_open_near_the_main_one_and_fit_the_monitor() {
        let monitor = Some(vec2(1400.0, 900.0));
        let main = Some(Rect::from_min_size(pos2(60.0, 37.0), vec2(1282.0, 823.0)));
        let place = near_main(vec2(1014.0, 732.0), main, monitor);
        assert_eq!(place.position(), Some(pos2(108.0, 85.0)));
        assert_eq!(place.size(), vec2(1014.0, 732.0));
        // Por abajo no cabría (con su marco): se sube lo justo…
        let place = near_main(vec2(1014.0, 800.0), main, monitor);
        assert_eq!(place.position(), Some(pos2(108.0, 44.0)));
        assert_eq!(place.size(), vec2(1014.0, 800.0));
        // …y si es más alta que el monitor, además se achica.
        let place = near_main(vec2(1014.0, 2000.0), main, monitor);
        assert_eq!(place.position(), Some(pos2(108.0, 0.0)));
        assert_eq!(place.size(), vec2(1014.0, 900.0 - FRAME.y));
        // Junto a la esquina: se mueve, con el mismo tamaño.
        let corner = Some(Rect::from_min_size(pos2(1300.0, 850.0), vec2(800.0, 600.0)));
        let place = near_main(vec2(900.0, 600.0), corner, monitor);
        assert_eq!(place.position(), Some(pos2(484.0, 244.0)));
        assert_eq!(place.size(), vec2(900.0, 600.0));
        // Con la principal en otro monitor (más allá del conocido), no se
        // toca.
        let other = Some(Rect::from_min_size(pos2(1500.0, 40.0), vec2(800.0, 600.0)));
        let place = near_main(vec2(900.0, 600.0), other, monitor);
        assert_eq!(place.position(), Some(pos2(1548.0, 88.0)));
        assert_eq!(place.size(), vec2(900.0, 600.0));
        // Sin saber dónde está la principal, la coloca el sistema.
        assert_eq!(
            near_main(vec2(900.0, 600.0), None, monitor).position(),
            None
        );
    }

    #[test]
    fn a_tab_is_pulled_out_of_the_bar_vertically_or_out_of_the_window() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));
        let row = Rect::from_min_max(pos2(260.0, 40.0), pos2(1200.0, 64.0));
        // A lo largo de la barra (aunque se salga un poco): se reordena.
        assert!(!pulled_out(row, pos2(600.0, 50.0), window));
        assert!(!pulled_out(row, pos2(600.0, 100.0), window));
        assert!(!pulled_out(row, pos2(600.0, 10.0), window));
        // Bien abajo, sobre el contenido, o fuera de la ventana: se suelta.
        assert!(pulled_out(row, pos2(600.0, 120.0), window));
        assert!(pulled_out(row, pos2(-20.0, 50.0), window));
        assert!(pulled_out(row, pos2(600.0, 900.0), window));
    }

    #[test]
    fn the_main_window_always_shows_one_of_its_own_tabs() {
        let ids = [1, 2, 3, 4];
        let loose = |set: &'static [u64]| move |id: u64| set.contains(&id);
        // La activa es suya: se queda.
        assert_eq!(main_tab(&ids, 1, None, loose(&[3])), Some(1));
        // La activa se ha soltado: la que enseñaba antes, si sigue siendo
        // suya…
        assert_eq!(main_tab(&ids, 2, Some(1), loose(&[3])), Some(0));
        // …o la más cercana: primero a la izquierda, luego a la derecha.
        assert_eq!(main_tab(&ids, 2, None, loose(&[3])), Some(1));
        assert_eq!(main_tab(&ids, 0, None, loose(&[1, 2])), Some(2));
        assert_eq!(main_tab(&ids, 2, Some(3), loose(&[3])), Some(1));
        // Más allá de la última (no había ninguna suya): la última suya.
        assert_eq!(main_tab(&ids, 4, None, loose(&[4])), Some(2));
        // Todas sueltas, o ninguna pestaña.
        assert_eq!(main_tab(&ids, 1, Some(2), loose(&[1, 2, 3, 4])), None);
        assert_eq!(main_tab(&[], 0, None, loose(&[])), None);
    }

    #[test]
    fn next_and_previous_skip_loose_tabs() {
        let ids = [1, 2, 3, 4, 5];
        let loose = |id: u64| id == 2 || id == 4;
        assert_eq!(cycle(&ids, 0, true, loose), Some(2));
        assert_eq!(cycle(&ids, 2, true, loose), Some(4));
        assert_eq!(cycle(&ids, 4, true, loose), Some(0));
        assert_eq!(cycle(&ids, 0, false, loose), Some(4));
        assert_eq!(cycle(&ids, 2, false, loose), Some(0));
        // Una sola suya: no hay otra a la que pasar.
        assert_eq!(cycle(&ids, 0, true, |id| id != 1), None);
        assert_eq!(cycle(&[], 0, true, loose), None);
        assert_eq!(cycle(&[7], 0, false, |_| false), None);
    }

    #[test]
    fn questions_follow_their_window_while_it_is_loose() {
        let loose = |id: u64| id == 7;
        assert_eq!(owner_window(None, loose), None);
        assert_eq!(owner_window(Some(7), loose), Some(7));
        // Su ventana ya no está (cerrada o devuelta): sale en la principal.
        assert_eq!(owner_window(Some(8), loose), None);
    }

    #[test]
    fn saved_tabs_remember_which_were_loose() {
        use super::super::SavedTab;
        // Las de antes (sin el campo) se leen como no sueltas…
        let old: SavedTab = serde_json::from_str(r#"{"sesion":null,"tipo":"terminal"}"#).unwrap();
        assert!(!old.detached);
        assert_eq!(old.path, None);
        // …y una no suelta se guarda sin él.
        let text = serde_json::to_string(&old).unwrap();
        assert!(!text.contains("suelta"));
        let loose = SavedTab {
            detached: true,
            ..old
        };
        let text = serde_json::to_string(&loose).unwrap();
        assert!(text.contains("\"suelta\":true"));
        let back: SavedTab = serde_json::from_str(&text).unwrap();
        assert_eq!(back, loose);
    }
}
