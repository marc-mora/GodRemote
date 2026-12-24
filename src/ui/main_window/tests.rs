use super::*;
use crate::inventory::{self, Found, Harvest, Inventory};
use crate::model::{Folder, Node, Session};
use crate::ui::tree_look_view::Dnd;

// ----------------------------------------------------------------------
// Dónde ponerla
// ----------------------------------------------------------------------

fn monitor(x: f32, y: f32, width: f32, height: f32, unit: f32) -> Monitor {
    Monitor {
        area: Rect::from_min_size(pos2(x, y), vec2(width, height)),
        unit,
    }
}

fn full_hd() -> Monitor {
    monitor(0.0, 0.0, 1920.0, 1080.0, 1.0)
}

fn place(x: f32, y: f32, width: f32, height: f32) -> Place {
    Place {
        at: Some([x, y]),
        unit: 1.0,
        size: [width, height],
        cut: false,
    }
}

/// Se ve entera, con el marco que tendrá y sin perdonarle nada.
fn fits(place: Place, monitor: Monitor) -> bool {
    let window = Rect::from_min_size(place.at().unwrap(), (place.size() + FRAME) * place.unit);
    monitor.area.contains_rect(window)
}

#[test]
fn a_visible_window_opens_exactly_where_it_was() {
    let two = [full_hd(), monitor(1920.0, 0.0, 2560.0, 1440.0, 1.0)];
    for saved in [
        place(100.0, 60.0, 1280.0, 800.0),
        // Pegada a los bordes. En Windows, las que se ajustan a media
        // pantalla empiezan un poco fuera, por los bordes que no se ven.
        place(0.0, 0.0, 1920.0, 1042.0),
        place(-8.0, 0.0, 974.0, 1047.0),
        // En el segundo monitor, y a caballo entre los dos.
        place(2300.0, 400.0, 1500.0, 900.0),
        place(1500.0, 100.0, 1300.0, 800.0),
    ] {
        assert_eq!(saved.fitted(&two), saved);
    }
    // Sin saber qué monitores hay, o sin saber dónde estaba, se deja.
    let far = place(9000.0, 9000.0, 1280.0, 800.0);
    assert_eq!(far.fitted(&[]), far);
    let nowhere = Place { at: None, ..far };
    assert_eq!(nowhere.fitted(&two), nowhere);
}

#[test]
fn without_yesterdays_monitor_it_comes_back_into_view() {
    let main = full_hd();
    // Estaba en un monitor a la derecha, a la izquierda (con posiciones
    // negativas) o encima, que ya no está: en medio del que queda.
    for saved in [
        place(2300.0, 100.0, 1280.0, 800.0),
        place(-1800.0, 200.0, 1280.0, 800.0),
        place(300.0, -1000.0, 1280.0, 800.0),
    ] {
        let now = saved.fitted(&[main]);
        assert_eq!(now.size, saved.size);
        assert!(fits(now, main), "{saved:?} → {now:?}");
        assert_eq!(now.at, Some([312.0, 112.0]));
    }
    // Con otro en su lugar, vuelve al principal y no al otro.
    let other = monitor(-1280.0, 0.0, 1280.0, 1024.0, 1.0);
    let now = place(2300.0, 100.0, 1280.0, 800.0).fitted(&[main, other]);
    assert!(fits(now, main), "{now:?}");
}

#[test]
fn a_window_that_hardly_shows_is_brought_inside() {
    let main = full_hd();
    for saved in [
        // Asoma por la derecha, por abajo y por la izquierda.
        place(1900.0, 300.0, 1280.0, 800.0),
        place(300.0, 1075.0, 1280.0, 800.0),
        place(-1250.0, 300.0, 1280.0, 800.0),
        // Se ve casi entera, pero no hay de dónde cogerla.
        place(300.0, -60.0, 1280.0, 800.0),
    ] {
        // Aunque la dejaran así.
        for cut in [false, true] {
            let now = Place { cut, ..saved }.fitted(&[main]);
            assert!(fits(now, main), "{saved:?} → {now:?}");
            assert_eq!(now.size, saved.size);
            assert!(!now.cut);
        }
    }
    // Se queda lo más cerca posible de donde estaba.
    let now = place(1900.0, 150.0, 1280.0, 800.0).fitted(&[main]);
    assert_eq!(now.at, Some([1920.0 - 1296.0, 150.0]));
}

#[test]
fn left_half_way_out_on_purpose_it_stays_so() {
    let main = full_hd();
    let half = place(1300.0, 500.0, 1280.0, 800.0);
    // La dejaron asomando por la esquina: así se vuelve a abrir.
    let on_purpose = Place { cut: true, ..half };
    assert_eq!(on_purpose.fitted(&[main]), on_purpose);
    // Estaba entera (en un monitor más grande que ya no está): se mete.
    let now = half.fitted(&[main]);
    assert!(fits(now, main), "{now:?}");
}

#[test]
fn on_a_smaller_monitor_it_shrinks() {
    let small = monitor(0.0, 0.0, 1366.0, 768.0, 1.0);
    let now = place(400.0, 200.0, 1800.0, 1100.0).fitted(&[small]);
    assert!(fits(now, small), "{now:?}");
    assert_eq!(now.size, [1366.0 - 16.0, 768.0 - 56.0]);
    // Nunca menos de lo que admite la ventana.
    let tiny = monitor(0.0, 0.0, 640.0, 400.0, 1.0);
    let now = place(400.0, 200.0, 1800.0, 1100.0).fitted(&[tiny]);
    assert_eq!(now.size(), MIN_SIZE);
    assert_eq!(now.at, Some([0.0, 0.0]));
}

#[test]
fn where_the_position_is_unknown_it_shrinks_if_it_fits_nowhere() {
    let sized = |width: f32, height: f32, unit: f32| Place {
        at: None,
        unit,
        ..place(0.0, 0.0, width, height)
    };
    let laptop = monitor(0.0, 0.0, 2256.0, 1504.0, 2.0);
    let large = monitor(2256.0, 0.0, 3840.0, 2160.0, 1.0);
    // La dejaron en el grande y hoy solo está el portátil.
    let saved = sized(2000.0, 1300.0, 1.0);
    assert_eq!(saved.fitted(&[laptop, large]), saved);
    assert_eq!(saved.fitted(&[laptop]), sized(1128.0, 752.0, 1.0));
    // El portátil está al 150 %, aunque él diga que al 200 %: cabe, y se
    // abre igual que se dejó.
    let saved = sized(1400.0, 900.0, 1.5);
    assert_eq!(saved.fitted(&[laptop]), saved);
    // Y en un monitor girado, que dice sus lados sin girar.
    let saved = sized(1000.0, 1700.0, 1.0);
    assert_eq!(saved.fitted(&[full_hd()]), saved);
    // De un fichero dañado.
    let saved = sized(MIN_SIZE.x, MAX_SIDE, 1.0);
    assert_eq!(saved.fitted(&[full_hd()]), sized(760.0, 1080.0, 1.0));
    let tiny = monitor(0.0, 0.0, 640.0, 400.0, 1.0);
    assert_eq!(saved.fitted(&[tiny]).size(), MIN_SIZE);
}

#[test]
fn with_monitors_of_different_scales_it_looks_the_same_size() {
    let main = full_hd();
    let sharp = monitor(1920.0, 0.0, 3840.0, 2160.0, 1.5);
    // En el de escala 1,5, cuenta con lo que ocupa ahí.
    let saved = Place {
        unit: 1.5,
        ..place(3700.0, 900.0, 1280.0, 800.0)
    };
    assert_eq!(saved.fitted(&[main, sharp]), saved);
    // Sin él, en el principal: igual de grande a la vista.
    let now = saved.fitted(&[main]);
    assert_eq!((now.size, now.unit), (saved.size, 1.0));
    assert!(fits(now, main), "{now:?}");
    // Le han cambiado la escala al monitor: con la nueva ya no cabe.
    let doubled = Monitor { unit: 2.0, ..main };
    let now = place(100.0, 60.0, 1280.0, 800.0).fitted(&[doubled]);
    assert_eq!(now.unit, 2.0);
    assert_eq!(now.size, [944.0, 484.0]);
    assert!(fits(now, doubled), "{now:?}");
}

#[test]
fn monitors_are_measured_in_the_units_of_the_desktop() {
    let sharp = Monitor::new((1920, -200), (3840, 2160), 1.5).unwrap();
    if cfg!(target_os = "macos") {
        // winit los da en los píxeles de cada uno, y ahí todo va en puntos.
        assert_eq!(sharp, monitor(1280.0, -400.0 / 3.0, 2560.0, 1440.0, 1.0));
    } else {
        assert_eq!(sharp, monitor(1920.0, -200.0, 3840.0, 2160.0, 1.5));
    }
    // Lo que no puede ser un monitor no cuenta.
    assert_eq!(Monitor::new((0, 0), (1, 1), 1.0), None);
    assert_eq!(Monitor::new((0, 0), (1920, 1080), 0.0), None);
}

#[test]
fn the_window_is_measured_in_the_units_of_the_desktop() {
    // Al 200 % y con la interfaz ampliada, que no cuenta: a 200 y 100 puntos
    // de la esquina, con 1000×700 por dentro.
    let ctx = egui::Context::default();
    ctx.set_zoom_factor(1.25);
    let at = pos2(200.0, 100.0) / 1.25;
    let info = egui::ViewportInfo {
        native_pixels_per_point: Some(2.0),
        inner_rect: Some(Rect::from_min_size(at, vec2(1000.0, 700.0) / 1.25)),
        outer_rect: Some(Rect::from_min_size(at, vec2(1000.0, 722.0) / 1.25)),
        ..Default::default()
    };
    let input = egui::RawInput {
        viewports: [(egui::ViewportId::ROOT, info)].into_iter().collect(),
        ..Default::default()
    };
    let mut seen = None;
    let mut output = ctx.run_ui(input, |ui| seen = look(ui.ctx()));
    output.textures_delta.clear();
    let place = seen.unwrap().place;
    assert_eq!(place.size, [1000.0, 700.0]);
    let expected = if cfg!(target_os = "macos") {
        (Some([200.0, 100.0]), 1.0)
    } else {
        (Some([400.0, 200.0]), 2.0)
    };
    assert_eq!((place.at, place.unit), expected);
}

// ----------------------------------------------------------------------
// Lo que se guarda
// ----------------------------------------------------------------------

/// Lo que se lee de un fichero con ese contenido.
fn read(text: &[u8]) -> Saved {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    std::fs::write(&path, text).unwrap();
    Saved::load(&path)
}

#[test]
fn it_is_written_and_read_back() {
    let folder = Uuid::from_u128(7);
    let saved = Saved {
        place: Some(Place {
            unit: 1.25,
            ..place(-1200.0, 37.0, 1001.6, 700.0)
        }),
        maximized: true,
        tree_width: 312.5,
        folded: [folder].into(),
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    saved.save(&path).unwrap();
    assert_eq!(Saved::load(&path), saved);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("a_medias"), "{text}");
    // Sin fichero, la primera vez: el tamaño de siempre y todo desplegado.
    let first = Saved::load(&dir.path().join("no-existe.json"));
    assert_eq!(first, Saved::default());
    assert_eq!((first.place, first.maximized), (None, false));
    assert_eq!(first.tree_width, 250.0);
    assert!(first.folded.is_empty());
}

#[test]
fn it_is_not_in_the_backup() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("settings.json"), "{}").unwrap();
    Saved::default().save(&dir.path().join(FILE)).unwrap();
    let backup = crate::backup::Backup::create(dir.path(), true).unwrap();
    let names: Vec<_> = backup.files.iter().map(|file| &file.path).collect();
    assert_eq!(names, ["settings.json"]);
}

#[test]
fn a_damaged_file_opens_it_as_the_first_time() {
    for text in [
        &b""[..],
        b"{",
        b"no es json",
        b"[]",
        b"null",
        b"12",
        b"\xff\xfe\x00",
        br#"{"ventana": 5, "maximizada": "si", "ancho_arbol": [], "plegadas": {}}"#,
        br#"{"ventana": {"posicion": [1, 2], "escala": 1}, "plegadas": [1, null, "x"]}"#,
        br#"{"ventana": {"escala": 0, "tamano": [1280, 800]}}"#,
        br#"{"ventana": {"escala": 1, "tamano": [1e39, 800]}}"#,
    ] {
        assert_eq!(
            read(text),
            Saved::default(),
            "{}",
            String::from_utf8_lossy(text)
        );
    }
}

#[test]
fn whatever_is_right_in_the_file_is_used() {
    let folder = Uuid::from_u128(7);
    let saved = read(
        format!(
            r#"{{"ventana": {{"posicion": [1e9, 5], "escala": 1, "tamano": [3, 1e6]}},
                "maximizada": true, "ancho_arbol": 9999, "plegadas": ["mal", "{folder}"],
                "algo_de_otra_version": 1}}"#
        )
        .as_bytes(),
    );
    let place = saved.place.unwrap();
    assert_eq!(place.at, None);
    assert_eq!(place.size, [MIN_SIZE.x, MAX_SIDE]);
    assert!(saved.maximized);
    assert_eq!(saved.tree_width, 480.0);
    assert_eq!(saved.folded, [folder].into());
}

#[test]
fn the_window_is_created_with_its_size_and_in_its_place() {
    let asked = |saved: Saved| {
        let base = egui::ViewportBuilder::default().with_inner_size(FIRST_SIZE);
        let viewport = saved.builder(base);
        (viewport.inner_size, viewport.position, viewport.maximized)
    };
    assert_eq!(asked(Saved::default()), (Some(FIRST_SIZE), None, None));
    // El sitio se pide en puntos.
    let saved = Saved {
        place: Some(Place {
            unit: 1.5,
            ..place(2100.0, 300.0, 1000.0, 700.0)
        }),
        ..Default::default()
    };
    assert_eq!(
        asked(saved.clone()),
        (Some(vec2(1000.0, 700.0)), Some(pos2(1400.0, 200.0)), None)
    );
    // Donde no se sabe el sitio, solo el tamaño y si estaba maximizada.
    let saved = Saved {
        place: saved.place.map(|place| Place { at: None, ..place }),
        maximized: true,
        ..saved
    };
    assert_eq!(asked(saved), (Some(vec2(1000.0, 700.0)), None, Some(true)));
}

// ----------------------------------------------------------------------
// Con la ventana abierta
// ----------------------------------------------------------------------

/// Un escritorio de mentira con la ventana dentro: hace con ella lo que le
/// pide la aplicación, lo que haría el sistema y lo que haría el usuario, y
/// se lo cuenta a egui como eframe.
struct Desktop {
    dir: tempfile::TempDir,
    monitors: Vec<Monitor>,
    tree: Tree,
    /// Lo que ocupa el marco: a la izquierda, arriba, a la derecha y abajo.
    frame: [f32; 4],
    /// Lo que el sistema la pone más allá de donde se le pide, y lo que la
    /// deja más pequeña, en píxeles.
    shift: Vec2,
    shrink: Vec2,
    /// El sistema no dice dónde está la ventana (Wayland).
    blind: bool,
    zoom: f32,
    ctx: egui::Context,
    window: MainWindow,
    now: Instant,
    /// La ventana sin maximizar, en píxeles.
    at: Pos2,
    size: Vec2,
    maximized: bool,
    minimized: bool,
    /// Las veces que la aplicación ha pedido maximizarla.
    maximize_asked: usize,
}

impl Desktop {
    /// Con esos monitores, y con la ventana abierta por primera vez.
    fn new(monitors: &[Monitor]) -> Self {
        let mut this = Self {
            dir: tempfile::tempdir().unwrap(),
            monitors: monitors.to_vec(),
            tree: Tree::default(),
            frame: [1.0, 22.0, 1.0, 4.0],
            shift: Vec2::ZERO,
            shrink: Vec2::ZERO,
            blind: false,
            zoom: 1.0,
            ctx: egui::Context::default(),
            window: MainWindow::load(None),
            now: Instant::now(),
            at: Pos2::ZERO,
            size: Vec2::ZERO,
            maximized: false,
            minimized: false,
            maximize_asked: 0,
        };
        this.open();
        this
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join(FILE)
    }

    /// Lo que hay escrito.
    fn saved(&self) -> Saved {
        Saved::load(&self.file())
    }

    /// Dónde ha quedado escrita la ventana: esquina y tamaño.
    fn saved_place(&self) -> ([f32; 2], [f32; 2]) {
        let place = self.saved().place.unwrap();
        (place.at.unwrap(), place.size)
    }

    /// El monitor en el que más cae.
    fn monitor(&self) -> Monitor {
        let window = Rect::from_min_size(self.at, self.size);
        let overlap = |m: &Monitor| {
            let seen = m.area.intersect(window);
            seen.width().max(0.0) * seen.height().max(0.0)
        };
        let most = |a: &&Monitor, b: &&Monitor| overlap(a).total_cmp(&overlap(b));
        *self.monitors.iter().rev().max_by(most).unwrap()
    }

    /// Abre la aplicación (con lo que haya guardado) y deja que se asiente.
    fn open(&mut self) {
        self.ctx = egui::Context::default();
        self.zoom = 1.0;
        // (Si seguía abierta, se va antes: no es una segunda.)
        self.window = MainWindow::load(None);
        self.window = MainWindow::load(Some(self.file()));
        let aimed = self.window.aim(&self.monitors);
        (self.maximized, self.minimized) = (false, false);
        let size = aimed.map_or(FIRST_SIZE, |place| place.size());
        self.at = aimed
            .and_then(|place| place.at())
            .unwrap_or(pos2(320.0, 90.0))
            + self.shift;
        // (Con la escala del monitor en el que cae.)
        self.size = size;
        self.size = (size * self.monitor().unit).round() - self.shrink;
        self.maximize_asked = 0;
        self.frame();
        self.wait();
    }

    fn info(&self) -> egui::ViewportInfo {
        let scale = self.monitor().unit;
        let [left, top, right, bottom] = self.frame;
        let points = scale * self.zoom;
        let outer = if self.maximized {
            self.monitor().area
        } else {
            let inner = Rect::from_min_size(self.at + vec2(left, top), self.size);
            Rect::from_min_max(self.at, inner.max + vec2(right, bottom))
        };
        let inner =
            Rect::from_min_max(outer.min + vec2(left, top), outer.max - vec2(right, bottom));
        let shown = !self.blind && !self.minimized;
        egui::ViewportInfo {
            native_pixels_per_point: Some(scale),
            inner_rect: shown.then_some(inner / points),
            outer_rect: shown.then_some(outer / points),
            minimized: Some(self.minimized),
            maximized: Some(self.maximized),
            fullscreen: Some(false),
            ..Default::default()
        }
    }

    fn frame_with(&mut self, events: Vec<egui::ViewportEvent>) {
        self.ctx.set_zoom_factor(self.zoom);
        let info = egui::ViewportInfo {
            events,
            ..self.info()
        };
        let size = if self.maximized {
            self.monitor().area.size()
        } else {
            self.size
        };
        let points = self.monitor().unit * self.zoom;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size / points)),
            viewports: [(egui::ViewportId::ROOT, info)].into_iter().collect(),
            ..Default::default()
        };
        let (window, tree, now) = (&mut self.window, &self.tree, self.now);
        let monitors = &self.monitors;
        let mut output = self.ctx.run_ui(input, |ui| {
            window.tick(ui.ctx(), now, tree, || Desk {
                monitors: monitors.clone(),
                maximized: None,
            });
        });
        output.textures_delta.clear();
        for command in &output.viewport_output[&egui::ViewportId::ROOT].commands {
            if let ViewportCommand::Maximized(on) = command {
                self.maximized = *on;
                self.maximize_asked += usize::from(*on);
            }
        }
        self.now += Duration::from_millis(16);
    }

    fn frame(&mut self) {
        self.frame_with(vec![]);
    }

    /// Pasa un segundo sin que nadie toque nada.
    fn wait(&mut self) {
        for _ in 0..60 {
            self.frame();
        }
    }

    fn close(&mut self) {
        self.frame_with(vec![egui::ViewportEvent::Close]);
        self.window = MainWindow::load(None);
    }
}

#[test]
fn the_first_time_nothing_changes_and_then_it_is_remembered() {
    let mut desktop = Desktop::new(&[full_hd()]);
    assert_eq!(desktop.size, vec2(1280.0, 800.0));
    assert_eq!(desktop.maximize_asked, 0);
    // Donde la puso el sistema es donde se abrirá mañana.
    assert_eq!(desktop.saved_place(), ([320.0, 90.0], [1280.0, 800.0]));
    desktop.close();
    desktop.open();
    assert_eq!(desktop.at, pos2(320.0, 90.0));
    assert_eq!(desktop.size, vec2(1280.0, 800.0));
}

#[test]
fn dragging_it_does_not_write_until_it_stops() {
    let mut desktop = Desktop::new(&[full_hd()]);
    let before = desktop.saved_place();
    for step in 0..200 {
        desktop.at = pos2(320.0 + step as f32, 90.0);
        desktop.frame();
        assert_eq!(desktop.saved_place(), before, "fotograma {step}");
    }
    desktop.wait();
    assert_eq!(desktop.saved_place().0, [519.0, 90.0]);
    // Y quieta no se vuelve a escribir.
    std::fs::remove_file(desktop.file()).unwrap();
    desktop.wait();
    assert!(!desktop.file().exists());
}

#[test]
fn closing_it_does_not_wait() {
    let mut desktop = Desktop::new(&[full_hd()]);
    desktop.at = pos2(40.0, 50.0);
    desktop.size = vec2(900.0, 600.0);
    desktop.close();
    assert_eq!(desktop.saved_place(), ([40.0, 50.0], [900.0, 600.0]));
}

#[test]
fn it_does_not_drift_from_one_launch_to_the_next() {
    let mut desktop = Desktop::new(&[full_hd()]);
    desktop.at = pos2(200.0, 100.0);
    desktop.size = vec2(1000.0, 700.0);
    desktop.wait();
    desktop.close();
    let left = desktop.saved_place();
    assert_eq!(left, ([200.0, 100.0], [1000.0, 700.0]));
    // Un sistema que la pone siempre un poco más allá y la deja un poco más
    // pequeña de lo que se le pide.
    desktop.shift = vec2(1.0, 22.0);
    desktop.shrink = vec2(0.0, 35.0);
    for launch in 0..5 {
        desktop.open();
        assert_eq!(desktop.at, pos2(201.0, 122.0), "arranque {launch}");
        assert_eq!(desktop.size, vec2(1000.0, 665.0), "arranque {launch}");
        // Que se guarde otra cosa no apunta el sitio.
        desktop.window.note_tree_width(300.0 + launch as f32);
        desktop.wait();
        desktop.close();
        assert_eq!(desktop.saved_place(), left, "arranque {launch}");
        assert_eq!(desktop.saved().tree_width, 300.0 + launch as f32);
    }
    // Si solo la mueven, el tamaño sigue siendo el que se pidió; y al revés.
    desktop.open();
    desktop.at = pos2(400.0, 300.0);
    desktop.wait();
    assert_eq!(desktop.saved_place(), ([400.0, 300.0], [1000.0, 700.0]));
    desktop.size = vec2(1100.0, 600.0);
    desktop.wait();
    assert_eq!(desktop.saved_place(), ([400.0, 300.0], [1100.0, 600.0]));
}

#[test]
fn maximized_keeps_the_size_it_had_before() {
    let mut desktop = Desktop::new(&[full_hd()]);
    desktop.at = pos2(200.0, 100.0);
    desktop.size = vec2(1000.0, 700.0);
    desktop.wait();
    desktop.maximized = true;
    desktop.wait();
    let left = ([200.0, 100.0], [1000.0, 700.0]);
    assert!(desktop.saved().maximized);
    assert_eq!(desktop.saved_place(), left);
    desktop.close();

    for launch in 0..3 {
        desktop.open();
        assert_eq!(desktop.saved_place(), left, "arranque {launch}");
        // Se pide una sola vez: quien la restaure la tiene restaurada.
        assert_eq!(desktop.maximize_asked, 1, "arranque {launch}");
        assert!(desktop.maximized && desktop.saved().maximized);
        desktop.close();
    }
    // Al restaurarla, el sistema la deja como se le pidió al crearla.
    desktop.open();
    desktop.maximized = false;
    desktop.wait();
    assert!(!desktop.saved().maximized);
    assert_eq!(desktop.saved_place(), left);
    desktop.close();
    desktop.open();
    assert!(!desktop.maximized);
    assert_eq!(
        (desktop.at, desktop.size),
        (pos2(200.0, 100.0), vec2(1000.0, 700.0))
    );
}

// (En macOS no hay escritorio en píxeles: véase `unit`.)
#[cfg(not(target_os = "macos"))]
#[test]
fn maximized_on_another_monitor_it_opens_on_that_one() {
    let sharp = monitor(1920.0, 0.0, 3840.0, 2160.0, 1.5);
    let mut desktop = Desktop::new(&[full_hd(), sharp]);
    desktop.maximized = true;
    desktop.wait();
    // Se la llevan al otro sin dejar de estar maximizada (en Windows, con
    // Mayús+Win+flecha): el sistema mueve también su sitio.
    desktop.at = pos2(2400.0, 200.0);
    desktop.wait();
    desktop.close();
    let place = desktop.saved().place.unwrap();
    assert_eq!((place.size, place.unit), ([1280.0, 800.0], 1.5));
    assert!(fits(place, sharp), "{place:?}");
    desktop.open();
    assert!(desktop.maximized);
    assert_eq!(desktop.monitor(), sharp);
}

#[test]
fn minimized_it_opens_as_it_was_before() {
    let mut desktop = Desktop::new(&[full_hd()]);
    desktop.at = pos2(40.0, 50.0);
    desktop.wait();
    desktop.minimized = true;
    // (En Windows, minimizada está en −32000.)
    desktop.at = pos2(-32000.0, -32000.0);
    desktop.wait();
    desktop.close();
    assert_eq!(desktop.saved_place(), ([40.0, 50.0], [1280.0, 800.0]));
    assert!(!desktop.saved().maximized);

    // Movida y minimizada al momento: vale lo último que se vio.
    desktop.open();
    desktop.at = pos2(60.0, 70.0);
    desktop.frame();
    desktop.minimized = true;
    desktop.wait();
    assert_eq!(desktop.saved_place().0, [60.0, 70.0]);
}

#[test]
fn when_yesterdays_monitor_is_back_so_is_the_window() {
    let other = monitor(1920.0, 0.0, 1920.0, 1080.0, 1.0);
    let mut desktop = Desktop::new(&[full_hd(), other]);
    desktop.at = pos2(2300.0, 100.0);
    desktop.wait();
    desktop.close();
    // Hoy falta: se abre en el que hay, pero no se olvida dónde estaba.
    desktop.monitors.pop();
    desktop.open();
    assert_eq!(desktop.at, pos2(312.0, 112.0));
    desktop.window.note_tree_width(200.0);
    desktop.wait();
    desktop.close();
    desktop.monitors.push(other);
    desktop.open();
    assert_eq!(desktop.at, pos2(2300.0, 100.0));
    desktop.close();
    // Si mientras tanto la cambian, manda lo que hayan hecho: también si
    // solo le cambian el tamaño, se queda donde la vieron.
    desktop.monitors.pop();
    desktop.open();
    desktop.size = vec2(1000.0, 700.0);
    desktop.wait();
    desktop.close();
    desktop.monitors.push(other);
    desktop.open();
    assert_eq!(desktop.at, pos2(312.0, 112.0));
    assert_eq!(desktop.size, vec2(1000.0, 700.0));
}

#[test]
fn a_second_one_opens_aside_and_is_not_remembered() {
    let mut desktop = Desktop::new(&[full_hd()]);
    desktop.at = pos2(200.0, 100.0);
    desktop.size = vec2(1000.0, 700.0);
    desktop.wait();
    let left = desktop.saved_place();
    // Otro GodRemote con este abierto: no lo tapa del todo.
    let first = std::mem::replace(&mut desktop.window, MainWindow::load(None));
    let mut second = MainWindow::load(Some(desktop.file()));
    let place = second.aim(&desktop.monitors).unwrap();
    assert_eq!((place.at, place.size), (Some([232.0, 132.0]), left.1));
    // Si no se toca, no mueve lo guardado; y maximizada, se queda en su
    // sitio: la taparía igual.
    desktop.window = second;
    desktop.at = pos2(232.0, 132.0);
    desktop.wait();
    desktop.window.note_tree_width(300.0);
    desktop.maximized = true;
    desktop.close();
    assert_eq!(desktop.saved_place(), left);
    assert_eq!(desktop.saved().tree_width, 300.0);
    let mut third = MainWindow::load(Some(desktop.file()));
    assert_eq!(third.aim(&desktop.monitors), desktop.saved().place);
    // Cerradas todas, la siguiente vuelve a ser la primera.
    drop((first, third));
    assert!(!MainWindow::load(Some(desktop.file())).second);
}

/// Cada uno guarda lo suyo entero: al segundo se le avisa, una vez.
#[test]
fn only_the_second_one_says_that_there_is_another() {
    let desktop = Desktop::new(&[full_hd()]);
    let mut first = desktop.window;
    let mut second = MainWindow::load(first.file.clone());
    assert!(!first.news_of_another());
    assert!(second.news_of_another());
    assert!(!second.news_of_another());
    // Cerrado el primero, el siguiente está solo; también el que abre él mismo
    // al irse. (Y en la prueba de arranque cada uno va por su cuenta.)
    drop(second);
    first.let_go();
    assert!(!MainWindow::load(first.file.clone()).news_of_another());
    assert!(!MainWindow::load(None).news_of_another());
}

#[test]
fn resizing_a_second_one_does_not_move_what_is_remembered() {
    let mut desktop = Desktop::new(&[full_hd()]);
    desktop.at = pos2(200.0, 100.0);
    desktop.size = vec2(1000.0, 700.0);
    desktop.wait();
    let _first = std::mem::replace(&mut desktop.window, MainWindow::load(None));
    desktop.window = MainWindow::load(Some(desktop.file()));
    desktop.window.aim(&desktop.monitors).unwrap();
    desktop.at = pos2(232.0, 132.0);
    desktop.wait();
    for size in [vec2(1100.0, 750.0), vec2(1200.0, 800.0)] {
        desktop.size = size;
        desktop.wait();
        assert_eq!(desktop.saved_place(), ([200.0, 100.0], size.into()));
    }
    // Si se la lleva el usuario, su sitio ya es de recordar.
    desktop.at = pos2(400.0, 150.0);
    desktop.wait();
    desktop.size = vec2(1000.0, 700.0);
    desktop.wait();
    assert_eq!(desktop.saved_place(), ([400.0, 150.0], [1000.0, 700.0]));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn between_monitors_of_different_scales_it_keeps_its_size() {
    let sharp = monitor(1920.0, 0.0, 3840.0, 2160.0, 1.25);
    let mut desktop = Desktop::new(&[full_hd(), sharp]);
    desktop.size = vec2(1001.0, 703.0);
    desktop.wait();
    // Al llevarla al otro, el sistema la agranda; y el tamaño, redondeado a
    // píxeles, ya no es exactamente el mismo.
    desktop.at = pos2(2300.0, 150.0);
    desktop.size = (vec2(1001.0, 703.0) * 1.25).round();
    desktop.wait();
    desktop.close();
    for launch in 0..5 {
        desktop.open();
        assert_eq!(desktop.at, pos2(2300.0, 150.0), "arranque {launch}");
        assert_eq!(desktop.size, vec2(1251.0, 879.0), "arranque {launch}");
        assert_eq!(desktop.saved_place().1, [1001.0, 703.0]);
        desktop.close();
    }
    let place = desktop.saved().place.unwrap();
    assert_eq!(place.unit, 1.25);
    // De vuelta al de siempre, el de siempre.
    desktop.open();
    desktop.at = pos2(100.0, 100.0);
    desktop.size = vec2(1001.0, 703.0);
    desktop.wait();
    assert_eq!(desktop.saved_place(), ([100.0, 100.0], [1001.0, 703.0]));
}

#[test]
fn left_half_way_out_it_is_written_down() {
    let mut desktop = Desktop::new(&[full_hd()]);
    desktop.at = pos2(1500.0, 600.0);
    desktop.wait();
    desktop.close();
    assert!(desktop.saved().place.unwrap().cut);
    desktop.open();
    assert_eq!(desktop.at, pos2(1500.0, 600.0));
    // Casi fuera, vuelve.
    desktop.at = pos2(1890.0, 600.0);
    desktop.wait();
    desktop.close();
    desktop.open();
    assert_eq!(desktop.at.x, 1920.0 - 1296.0);
    // Y entera otra vez, deja de contar.
    desktop.at = pos2(100.0, 100.0);
    desktop.wait();
    assert!(!desktop.saved().place.unwrap().cut);
}

#[test]
fn zooming_the_interface_is_not_resizing_the_window() {
    let mut desktop = Desktop::new(&[full_hd()]);
    desktop.size = vec2(1003.0, 701.0);
    desktop.at = pos2(77.0, 55.0);
    desktop.wait();
    let left = ([77.0, 55.0], [1003.0, 701.0]);
    assert_eq!(desktop.saved_place(), left);
    std::fs::remove_file(desktop.file()).unwrap();
    // (El de Ctrl +, que al arrancar vuelve a ser el de siempre.)
    for zoom in [1.1, 1.3, 0.7] {
        desktop.zoom = zoom;
        desktop.wait();
        assert!(!desktop.file().exists(), "zoom {zoom}");
    }
    desktop.at.x = 78.0;
    desktop.wait();
    assert_eq!(desktop.saved_place(), ([78.0, 55.0], left.1));
}

#[test]
fn where_the_system_hides_the_position_the_size_is_kept() {
    let mut desktop = Desktop::new(&[full_hd()]);
    std::fs::remove_file(desktop.file()).unwrap();
    desktop.blind = true;
    desktop.open();
    desktop.size = vec2(1000.0, 700.0);
    desktop.wait();
    let place = desktop.saved().place.unwrap();
    assert_eq!((place.at, place.size), (None, [1000.0, 700.0]));
    desktop.maximized = true;
    desktop.close();
    let saved = desktop.saved();
    assert!(saved.maximized);
    assert_eq!(saved.place, Some(place));
    desktop.open();
    assert!(desktop.maximized);
    assert_eq!(desktop.size, vec2(1000.0, 700.0));
}

#[test]
fn a_damaged_file_is_replaced_by_a_good_one() {
    let mut desktop = Desktop::new(&[full_hd()]);
    std::fs::write(desktop.file(), "{\"ventana\": [").unwrap();
    desktop.open();
    assert_eq!(desktop.size, vec2(1280.0, 800.0));
    assert!(!desktop.maximized);
    assert_eq!(desktop.saved_place(), ([320.0, 90.0], [1280.0, 800.0]));
}

#[test]
fn in_the_startup_test_nothing_is_read_or_written() {
    let mut desktop = Desktop::new(&[full_hd()]);
    std::fs::remove_file(desktop.file()).unwrap();
    desktop.window = MainWindow::load(None);
    assert_eq!(desktop.window.aim(&desktop.monitors), None);
    assert_eq!(desktop.window.tree_width(), 250.0);
    desktop.at = pos2(40.0, 50.0);
    desktop.window.note_tree_width(300.0);
    desktop.wait();
    desktop.close();
    assert!(!desktop.file().exists());
}

// ----------------------------------------------------------------------
// El árbol
// ----------------------------------------------------------------------

/// El panel del árbol, pintado con egui como lo pinta la aplicación.
struct Panel {
    dir: tempfile::TempDir,
    ctx: egui::Context,
    window: MainWindow,
    tree: Tree,
    /// Lo escrito en el buscador.
    filter: String,
    time: f64,
    now: Instant,
    texts: Vec<(String, Rect)>,
    /// El borde del panel, para arrastrarlo.
    edge: f32,
}

impl Panel {
    fn new(tree: Tree) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let window = MainWindow::load(Some(dir.path().join(FILE)));
        let mut this = Self {
            dir,
            ctx: egui::Context::default(),
            window,
            tree,
            filter: String::new(),
            time: 0.0,
            now: Instant::now(),
            texts: vec![],
            edge: 0.0,
        };
        this.wait();
        this
    }

    /// Cierra la aplicación y la vuelve a abrir.
    fn reopen(&mut self) {
        self.window = MainWindow::load(None);
        self.window = MainWindow::load(Some(self.dir.path().join(FILE)));
        self.ctx = egui::Context::default();
        self.wait();
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 1.0 / 60.0;
        self.now += Duration::from_millis(16);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (window, tree, now) = (&mut self.window, &self.tree, self.now);
        let (filter, edge) = (&self.filter, &mut self.edge);
        let mut output = self.ctx.run_ui(input, |ui| {
            window.tick(ui.ctx(), now, tree, Desk::default);
            let panel = egui::Panel::left("sidebar")
                .resizable(true)
                .default_size(window.tree_width())
                .size_range(TREE_WIDTHS)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let folders = tree.folder_paths();
                            let mut actions = vec![];
                            if !filter.is_empty() {
                                for found in crate::tags::search(tree, filter) {
                                    ui.label(format!("encontrado {}", found.name));
                                }
                                return;
                            }
                            let mut dnd = Dnd::new(true, window);
                            crate::ui::tree_ui(
                                ui,
                                &tree.nodes,
                                None,
                                &folders,
                                &mut actions,
                                &mut dnd,
                            );
                        });
                });
            window.note_tree_width(panel.response.rect.width());
            *edge = panel.response.rect.right();
        });
        output.textures_delta.clear();
        fn collect(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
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

    fn wait(&mut self) {
        for _ in 0..60 {
            self.frame(vec![]);
        }
    }

    fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(text))
    }

    fn button(&mut self, at: Pos2, pressed: bool) {
        self.frame(vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
        ]);
    }

    fn click(&mut self, at: Pos2) {
        self.button(at, true);
        self.button(at, false);
        self.wait();
    }

    /// Pulsa el nombre de una carpeta, que la pliega o la despliega.
    fn click_on(&mut self, text: &str) {
        let (_, rect) = self
            .texts
            .iter()
            .find(|(t, _)| t.contains(text))
            .unwrap_or_else(|| panic!("no se ve «{text}»: {:?}", self.texts));
        self.click(rect.center());
    }

    fn folded(&self) -> BTreeSet<Uuid> {
        Saved::load(&self.dir.path().join(FILE)).folded
    }
}

fn folder(id: u128, name: &str, children: Vec<Node>) -> Node {
    Node::Folder(Folder {
        id: Uuid::from_u128(id),
        name: name.into(),
        defaults: Default::default(),
        inventory: None,
        children,
    })
}

fn host(name: &str) -> Node {
    Node::Session(Session {
        name: name.into(),
        host: format!("{name}.example.com"),
        ..Default::default()
    })
}

/// Tres carpetas, una con otra dentro.
fn sample() -> Tree {
    Tree {
        nodes: vec![
            folder(
                1,
                "Producción",
                vec![
                    folder(2, "Balanceadores", vec![host("lb-01")]),
                    host("web-01"),
                ],
            ),
            folder(3, "Pruebas", vec![host("ensayo-01")]),
            folder(4, "Casa", vec![host("nas-01")]),
        ],
    }
}

fn ids(list: &[u128]) -> BTreeSet<Uuid> {
    list.iter().copied().map(Uuid::from_u128).collect()
}

#[test]
fn folded_folders_stay_folded_even_after_a_search() {
    crate::mask::plain_mode(|| {
        let mut panel = Panel::new(sample());
        // La primera vez, todo desplegado.
        for name in ["web-01", "lb-01", "ensayo-01", "nas-01"] {
            assert!(panel.sees(name), "{name}: {:?}", panel.texts);
        }
        panel.click_on("Balanceadores");
        panel.click_on("Pruebas");
        assert_eq!(panel.folded(), ids(&[2, 3]));
        assert!(!panel.sees("lb-01") && !panel.sees("ensayo-01"));
        // Al buscar sale todo lo que haya, esté donde esté.
        panel.filter = "01".into();
        panel.wait();
        assert!(panel.sees("encontrado lb-01") && panel.sees("encontrado ensayo-01"));
        assert_eq!(panel.folded(), ids(&[2, 3]));
        // Se cierra a mitad de la búsqueda, y también después de ella.
        panel.reopen();
        assert_eq!(panel.folded(), ids(&[2, 3]));
        panel.filter.clear();
        panel.wait();
        for _ in 0..3 {
            assert!(panel.sees("web-01") && panel.sees("nas-01"));
            assert!(!panel.sees("lb-01") && !panel.sees("ensayo-01"));
            assert_eq!(panel.folded(), ids(&[2, 3]));
            panel.reopen();
        }
        // Y desplegadas otra vez, también se recuerda.
        panel.click_on("Pruebas");
        panel.reopen();
        assert!(panel.sees("ensayo-01") && !panel.sees("lb-01"));
        assert_eq!(panel.folded(), ids(&[2]));
    });
}

#[test]
fn a_folder_inside_a_folded_one_keeps_its_own() {
    crate::mask::plain_mode(|| {
        let mut panel = Panel::new(sample());
        panel.click_on("Balanceadores");
        panel.click_on("Producción");
        panel.reopen();
        assert!(!panel.sees("Balanceadores") && !panel.sees("web-01"));
        panel.click_on("Producción");
        assert!(panel.sees("Balanceadores") && !panel.sees("lb-01"));
        assert_eq!(panel.folded(), ids(&[2]));
        // Aunque se la lleven a otra carpeta (para egui es otra distinta).
        assert!(
            panel
                .tree
                .move_node(Uuid::from_u128(2), Some(Uuid::from_u128(4)))
        );
        panel.wait();
        assert!(panel.sees("Balanceadores") && !panel.sees("lb-01"));
        assert_eq!(panel.folded(), ids(&[2]));
    });
}

#[test]
fn folders_that_no_longer_exist_are_forgotten() {
    crate::mask::plain_mode(|| {
        let mut panel = Panel::new(sample());
        panel.click_on("Balanceadores");
        panel.click_on("Pruebas");
        // No se ha podido leer el árbol (o aún no hay ninguno): no se tira
        // nada por eso.
        let tree = std::mem::take(&mut panel.tree);
        panel.window.note_tree_width(300.0);
        panel.wait();
        assert_eq!(panel.folded(), ids(&[2, 3]));
        // Falta una, pero hay una copia apartada que aún se puede recuperar.
        let copy = panel.dir.path().join("sessions.danado-1.json");
        std::fs::write(&copy, "").unwrap();
        panel.tree = tree;
        panel.tree.nodes.remove(1);
        panel.wait();
        panel.click_on("Casa");
        assert_eq!(panel.folded(), ids(&[2, 3, 4]));
        // La han borrado: la próxima vez que se guarda algo, se olvida.
        std::fs::remove_file(copy).unwrap();
        panel.click_on("Balanceadores");
        assert_eq!(panel.folded(), ids(&[4]));
    });
}

#[test]
fn the_folders_of_an_inventory_and_the_shared_ones_too() {
    crate::mask::plain_mode(|| {
        let root = Uuid::from_u128(1);
        let shared = crate::share::local_id(Uuid::from_u128(8), Uuid::from_u128(9));
        let harvest = Harvest {
            hosts: [("i-1", "db"), ("i-2", "web")]
                .map(|(key, group)| Found {
                    key: key.into(),
                    name: format!("{group}-01"),
                    host: format!("{group}.example.com"),
                    groups: vec![group.to_uppercase()],
                    ..Default::default()
                })
                .into(),
            ..Default::default()
        };
        let mut tree = Tree {
            nodes: vec![
                Node::Folder(Folder {
                    id: root,
                    name: "Nube".into(),
                    defaults: Default::default(),
                    inventory: Some(Box::new(Inventory::default())),
                    children: vec![],
                }),
                folder(shared.as_u128(), "De Ana", vec![host("prestado-01")]),
            ],
        };
        inventory::apply(&mut tree, root, &harvest).unwrap();
        let mut panel = Panel::new(tree);
        assert!(panel.sees("db-01") && panel.sees("web-01") && panel.sees("prestado-01"));
        panel.click_on("DB");
        panel.click_on("De Ana");
        let group = inventory::group_id(root, "DB");
        assert_eq!(panel.folded(), [group, shared].into());
        // El inventario se vuelve a preguntar: sus carpetas son otras, pero
        // con el mismo identificador.
        let Some(Node::Folder(nube)) = panel.tree.find_mut(root) else {
            panic!("no está la carpeta");
        };
        nube.children.clear();
        inventory::apply(&mut panel.tree, root, &harvest).unwrap();
        panel.reopen();
        assert!(!panel.sees("db-01") && panel.sees("web-01") && !panel.sees("prestado-01"));
        assert_eq!(panel.folded(), [group, shared].into());
    });
}

#[test]
fn the_tree_opens_with_its_width() {
    crate::mask::plain_mode(|| {
        let mut panel = Panel::new(sample());
        assert_eq!(panel.edge, 250.0);
        // Nadie lo ha tocado: no hay nada que apuntar.
        assert_eq!(panel.window.tree_width(), 250.0);
        assert!(!panel.dir.path().join(FILE).exists());
        panel.button(pos2(250.0, 400.0), true);
        for x in [280.0, 320.0, 341.0] {
            panel.frame(vec![egui::Event::PointerMoved(pos2(x, 400.0))]);
        }
        panel.button(pos2(341.0, 400.0), false);
        panel.wait();
        let width = panel.edge;
        assert!((width - 341.0).abs() < 2.0, "{width}");
        for launch in 0..3 {
            panel.reopen();
            assert_eq!(panel.edge, width, "arranque {launch}");
            assert_eq!(panel.window.tree_width(), width, "arranque {launch}");
        }
    });
}

#[test]
fn a_very_narrow_tree_is_not_saved_wider_than_it_is() {
    crate::mask::plain_mode(|| {
        let mut panel = Panel::new(sample());
        panel.button(pos2(250.0, 400.0), true);
        panel.frame(vec![egui::Event::PointerMoved(pos2(20.0, 400.0))]);
        panel.button(pos2(20.0, 400.0), false);
        panel.wait();
        let width = panel.edge;
        for launch in 0..3 {
            panel.reopen();
            assert_eq!(panel.edge, width, "arranque {launch}");
        }
    });
}
