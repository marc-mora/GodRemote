//! Pruebas de la entrada de los menús y de la lista, pintándolas de verdad
//! con egui: se leen los textos que quedan en pantalla y se pulsa sobre
//! ellos. (La tanda entera, con la aplicación completa y conexiones de
//! verdad, está en `tests/connect_all.rs`.)

use super::*;
use crate::mask::{plain_mode, presenting};
use crate::model::{Protocol, Tree};

/// Lo que se pinta en cada fotograma.
trait Scene {
    fn show(&mut self, ui: &mut egui::Ui);
}

struct Harness<S: Scene> {
    ctx: egui::Context,
    scene: S,
    size: egui::Vec2,
    /// Textos pintados en el último fotograma y dónde.
    texts: Vec<(String, egui::Rect)>,
    time: f64,
}

impl<S: Scene> Harness<S> {
    fn new(scene: S) -> Self {
        Self::sized(scene, egui::vec2(1200.0, 900.0))
    }

    fn sized(scene: S, size: egui::Vec2) -> Self {
        let mut h = Self {
            ctx: egui::Context::default(),
            scene,
            size,
            texts: vec![],
            time: 0.0,
        };
        h.settle();
        h
    }

    fn frame_with(&mut self, events: Vec<egui::Event>) {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let scene = &mut self.scene;
        let mut output = self.ctx.run_ui(input, |ui| scene.show(ui));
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

    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame_with(vec![]);
        }
    }

    fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(text))
    }

    fn all_texts(&self) -> Vec<&str> {
        self.texts.iter().map(|(t, _)| t.as_str()).collect()
    }

    fn rect_of(&self, text: &str) -> egui::Rect {
        self.texts
            .iter()
            .find(|(t, _)| t == text)
            .or_else(|| self.texts.iter().find(|(t, _)| t.contains(text)))
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("no se ve {text:?} entre {:?}", self.all_texts()))
    }

    fn click(&mut self, text: &str) {
        let pos = self.rect_of(text).center();
        self.time += 1.0;
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame_with(vec![egui::Event::PointerMoved(pos)]);
        self.frame_with(vec![press(true)]);
        self.frame_with(vec![press(false)]);
        self.settle();
    }
}

// --- En los menús ------------------------------------------------------------

/// Las entradas del menú de una carpeta de inventario (la de una normal es
/// la misma: véase `tests/connect_all.rs`).
struct Menu {
    folder: Folder,
    actions: Vec<TreeAction>,
}

impl Scene for Menu {
    fn show(&mut self, ui: &mut egui::Ui) {
        super::super::inventory_view::folder_menu(ui, &self.folder, &[], &mut self.actions);
    }
}

fn session(name: &str, protocol: Protocol) -> Session {
    Session {
        name: name.into(),
        host: format!("{name}.example.org"),
        username: "root".into(),
        protocol,
        ..Default::default()
    }
}

/// Una carpeta de inventario con `hosts` equipos, uno de ellos en un grupo.
fn inventory(hosts: usize) -> Folder {
    let mut tree = Tree::default();
    let root = tree.add_folder(None, "Nube");
    let group = tree.add_folder(Some(root), "Grupo");
    for n in 0..hosts {
        let parent = if n == 0 { group } else { root };
        tree.upsert_session(Some(parent), session(&format!("vm-{n:02}"), Protocol::Ssh));
    }
    let Some(Node::Folder(folder)) = tree.find_mut(root) else {
        panic!("no está la carpeta");
    };
    folder.inventory = Some(Default::default());
    folder.clone()
}

#[test]
fn the_menu_entry_says_how_many_and_is_not_there_without_hosts() {
    plain_mode(|| {
        let mut h = Harness::new(Menu {
            folder: inventory(8),
            actions: vec![],
        });
        // (Cuentan también los de las subcarpetas.)
        h.click("Conectar con todos (8)…");
        assert!(
            matches!(h.scene.actions.as_slice(), [TreeAction::ConnectAll(id)] if *id == h.scene.folder.id)
        );
        // En una vacía no sale, y lo demás sigue estando.
        let h = Harness::new(Menu {
            folder: inventory(0),
            actions: vec![],
        });
        assert!(!h.sees("Conectar con todos"), "{:?}", h.all_texts());
        assert!(h.sees("Ejecutar una orden en sus equipos"));
    });
}

#[test]
fn its_icon_is_in_the_fonts() {
    let ctx = egui::Context::default();
    let icon = activity::Source::ConnectAll(0).icon();
    let mut found = false;
    let mut output = ctx.run_ui(Default::default(), |ui| {
        let font = egui::TextStyle::Button.resolve(ui.style());
        found = ui.ctx().fonts_mut(|f| f.has_glyphs(&font, icon));
    });
    output.textures_delta.clear();
    assert!(found, "sin glifo en la letra: {icon}");
}

// --- La lista ----------------------------------------------------------------

struct List {
    window: ConnectAllWindow,
    busy: Option<(usize, usize)>,
    decision: Decision,
}

impl Scene for List {
    fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = &ui.ctx().clone();
        let decision = self.window.show(ctx, self.busy);
        if decision != Decision::Wait {
            self.decision = decision;
        }
    }
}

fn row(name: &str, protocol: Protocol, opens: Opens) -> Row {
    let session = session(name, protocol);
    Row {
        chosen: opens.in_a_tab(),
        open: false,
        host: Listed {
            id: session.id,
            name: name.into(),
            folder: String::new(),
            target: session.target(),
            protocol,
            opens,
            only_in_notes: false,
        },
    }
}

fn terminals(count: usize) -> Vec<Row> {
    (1..=count)
        .map(|n| row(&format!("web-{n:02}"), Protocol::Ssh, Opens::Terminal))
        .collect()
}

fn list(rows: Vec<Row>, mosaic: bool) -> List {
    List {
        window: ConnectAllWindow::new("Producción".into(), rows, mosaic),
        busy: None,
        decision: Decision::Wait,
    }
}

#[test]
fn what_opens_in_a_tab_comes_checked_and_the_rest_says_why_not() {
    plain_mode(|| {
        let mut open = row("web-01", Protocol::Ssh, Opens::Terminal);
        open.open = true;
        let mut h = Harness::new(list(
            vec![
                open,
                row("escritorio", Protocol::Vnc, Opens::Desktop),
                row("ficheros", Protocol::Sftp, Opens::Files),
                row("windows", Protocol::Rdp, Opens::Outside),
                row("antiguo", Protocol::Ftp, Opens::Nowhere),
            ],
            false,
        ));
        assert!(h.sees("Equipos de «Producción»") && h.sees("3 de 5"));
        assert!(h.sees("root@web-01.example.org:22"));
        assert!(h.sees("ya conectado"));
        assert!(h.sees("se abre en otro programa"));
        assert!(h.sees("esta edición no lo tiene"));
        assert!(h.sees("Conectar con 3"));

        // El de fuera se puede marcar; el que no se puede abrir, no.
        h.click("windows");
        assert!(h.sees("Conectar con 4"));
        h.click("antiguo");
        assert!(h.sees("Conectar con 4"));
        h.click("Ninguno");
        assert!(h.sees("0 de 5"));
        h.click("Conectar con 0");
        assert_eq!(h.scene.decision, Decision::Wait, "sin nadie no se empieza");
        h.click("Todos");
        assert!(h.sees("Conectar con 4"));
        h.click("web-01");
        h.click("Conectar con 3");
        assert_eq!(h.scene.decision, Decision::Connect);
        let names: Vec<&str> = h
            .scene
            .window
            .rows
            .iter()
            .filter(|row| row.chosen)
            .map(|row| row.host.name.as_str())
            .collect();
        assert_eq!(names, ["escritorio", "ficheros", "windows"]);
    });
}

#[test]
fn from_twenty_on_it_asks_again() {
    plain_mode(|| {
        // Con diecinueve, una pulsación.
        let mut h = Harness::new(list(terminals(CONFIRM_FROM - 1), false));
        h.click("Conectar con 19");
        assert_eq!(h.scene.decision, Decision::Connect);

        let mut h = Harness::new(list(terminals(CONFIRM_FROM), false));
        h.click("Conectar con 20");
        assert_eq!(h.scene.decision, Decision::Wait);
        assert!(h.sees("Vas a conectar con 20 equipos de una vez. ¿Seguro?"));
        h.click("No");
        assert!(!h.sees("¿Seguro?"));
        assert_eq!(h.scene.decision, Decision::Wait);
        // Si se cambia lo elegido, la pregunta ya no vale.
        h.click("Conectar con 20");
        h.click("web-02");
        assert!(!h.sees("¿Seguro?") && h.sees("Conectar con 19"));
        h.click("Todos");
        h.click("Conectar con 20");
        h.click("Sí, conectar");
        assert_eq!(h.scene.decision, Decision::Connect);
    });
}

#[test]
fn tiles_and_typing_in_all_are_only_for_two_terminals_or_more() {
    plain_mode(|| {
        // El mosaico se queda como se dejó; escribir en todos, no: siempre
        // hay que pedirlo.
        let mut h = Harness::new(list(terminals(MAX_TILES + 4), true));
        assert!(h.scene.window.mosaic && !h.scene.window.broadcast);
        assert!(h.sees("Caben 16 a la vez: los otros 4 se quedan en su pestaña."));
        assert!(!h.sees("Se activa cuando acaben de conectar"));
        h.click("Escribir en todos a la vez");
        assert!(h.scene.window.broadcast);
        assert!(h.sees("Se activa cuando acaben de conectar, y solo en los que hayan entrado."));
        h.click("Ponerlos en mosaico");
        assert!(!h.scene.window.mosaic && !h.sees("Caben 16"));

        let h = Harness::new(list(terminals(MAX_TILES + 1), true));
        assert!(h.sees("Caben 16 a la vez: el otro se queda en su pestaña."));
        let h = Harness::new(list(terminals(MAX_TILES), true));
        assert!(!h.sees("Caben 16"));

        // Un terminal y un escritorio: no hay con quién.
        let mut rows = terminals(1);
        rows.push(row("escritorio", Protocol::Vnc, Opens::Desktop));
        let mut h = Harness::new(list(rows, false));
        h.click("Ponerlos en mosaico");
        h.click("Escribir en todos a la vez");
        assert!(!h.scene.window.mosaic && !h.scene.window.broadcast);
    });
}

/// Lo que se dice de cada opción cabe a su lado, y los botones no se mueven
/// al marcarla.
#[test]
fn ticking_an_option_does_not_move_the_buttons() {
    const OPTIONS: [(&str, &str); 2] = [
        (
            "Ponerlos en mosaico",
            "Caben 16 a la vez: los otros 4 se quedan en su pestaña.",
        ),
        (
            "Escribir en todos a la vez",
            "Se activa cuando acaben de conectar, y solo en los que hayan entrado.",
        ),
    ];
    plain_mode(|| {
        let mut h = Harness::new(list(terminals(MAX_TILES + 4), false));
        let before = h.rect_of("Cancelar");
        for (option, note) in OPTIONS {
            assert!(!h.sees(note));
            h.click(option);
            assert_eq!(h.rect_of("Cancelar"), before, "{option}");
            let (option, note) = (h.rect_of(option), h.rect_of(note));
            assert!((option.center().y - note.center().y).abs() < 2.0);
            assert!(option.right() < note.left());
        }
        // En inglés también cabe todo en la fila.
        let width = |text: &str| {
            let text = crate::i18n::translate(crate::i18n::Lang::En, text).to_string();
            let layout = |f: &mut egui::epaint::FontsView<'_>| {
                f.layout_no_wrap(text, egui::FontId::proportional(14.0), egui::Color32::WHITE)
            };
            h.ctx.fonts_mut(layout).size().x
        };
        let (_, broadcast) = OPTIONS[1];
        assert!(width("Escribir en todos a la vez") + width(broadcast) + 40.0 < WIDTH);
    });
}

#[test]
fn who_is_in_the_view_only_for_its_notes_says_so() {
    plain_mode(|| {
        let mut rows = terminals(2);
        rows[1].host.only_in_notes = true;
        let mut h = Harness::new(list(rows, false));
        assert_eq!(
            h.texts.iter().filter(|(t, _)| t == "en las notas").count(),
            1
        );
        let (name, mark) = (h.rect_of("web-02"), h.rect_of("en las notas"));
        assert!((name.center().y - mark.center().y).abs() < 4.0 && name.right() < mark.left());
        // Es parte de su casilla.
        h.click("en las notas");
        assert!(h.sees("Conectar con 1"));
    });
}

#[test]
fn another_batch_has_to_finish_first() {
    plain_mode(|| {
        let mut scene = list(terminals(3), false);
        scene.busy = Some((5, 12));
        let mut h = Harness::new(scene);
        assert!(h.sees("Aún se está conectando con otros equipos (5 de 12)"));
        h.click("Conectar con 3");
        assert_eq!(h.scene.decision, Decision::Wait);
        h.scene.busy = None;
        h.settle();
        h.click("Conectar con 3");
        assert_eq!(h.scene.decision, Decision::Connect);
        let mut h = Harness::new(list(terminals(3), false));
        h.click("Cancelar");
        assert_eq!(h.scene.decision, Decision::Close);
    });
}

#[test]
fn a_thousand_hosts_fit_in_the_smallest_window() {
    plain_mode(|| {
        // Lo mínimo que puede medir la ventana de GodRemote, y con todo lo
        // que puede salir debajo de la lista.
        let mut rows = terminals(1000);
        rows[3].host.folder = "ACME / Armarios / Fila 3".into();
        let mut scene = list(rows, true);
        scene.window.broadcast = true;
        scene.busy = Some((5, 12));
        let h = Harness::sized(scene, egui::vec2(760.0, 480.0));
        let button = h.rect_of("Conectar con 1000");
        assert!(
            button.bottom() < 480.0 && button.right() < 760.0,
            "el botón se sale: {button:?}"
        );
        assert!(h.rect_of("Ninguno").right() < 760.0);
        // Solo se pinta lo que se ve.
        let painted = h.texts.iter().filter(|(t, _)| t.contains("root@")).count();
        assert!((4..40).contains(&painted), "{painted} filas pintadas");
        assert!(h.sees("ACME / Armarios"));
    });
}

#[test]
fn long_names_are_cut_and_the_columns_stay_in_their_place() {
    plain_mode(|| {
        let mut rows = terminals(2);
        let long = "un-nombre-larguisimo-que-no-cabe-de-ninguna-manera-en-su-columna";
        rows[0].host.name = long.into();
        rows[0].host.target = format!("maria@{long}.example.org:22");
        rows[1].host.folder = format!("Clientes / {long}");
        let h = Harness::new(list(rows, false));
        let window = h.rect_of("Ninguno").right();
        let (name, target) = (h.rect_of(long), h.rect_of("maria@"));
        let (folder, second) = (h.rect_of("Clientes / "), h.rect_of("root@web-02"));
        // Cada cosa acaba antes de donde empieza la siguiente…
        assert!(name.right() <= folder.left(), "{name:?} {folder:?}");
        assert!(folder.right() <= target.left(), "{folder:?} {target:?}");
        assert!(target.right() <= window, "{target:?} {window}");
        // … y la dirección, en el mismo sitio en las dos filas.
        assert_eq!(target.left(), second.left());
    });
}

#[test]
fn the_list_says_nothing_of_who_they_are_in_presentation_mode() {
    let mut tree = Tree::default();
    let root = tree.add_folder(None, "Clientes");
    let works = tree.add_folder(Some(root), "Obras");
    let mut host = session("correo", Protocol::Ssh);
    host.username = "maria".into();
    tree.upsert_session(Some(works), host);
    let rows: Vec<Row> = connect_all::list(&tree, &Source::Folder(root), true)
        .into_iter()
        .map(|host| Row {
            chosen: true,
            open: false,
            host,
        })
        .collect();
    let scene = |rows| {
        let mut scene = list(rows, false);
        scene.window.name = "Clientes".into();
        scene
    };
    presenting(|| {
        crate::mask::learn_tree(&tree);
        let h = Harness::new(scene(rows));
        for secret in ["correo", "maria", "Obras", "Clientes", "example.org"] {
            assert!(!h.sees(secret), "se ve {secret}: {:?}", h.all_texts());
        }
        assert!(h.sees("Conectar con 1") && h.sees(":22"));
    });
}

// --- La tanda en los demás sitios --------------------------------------------

fn run(hosts: usize) -> Run {
    Run {
        number: 3,
        name: "Producción".into(),
        batch: Batch::new(
            terminals(hosts)
                .into_iter()
                .map(|r| (r.host.id, r.host.name)),
        ),
        mosaic: false,
        split_before: None,
        broadcast: false,
        vault_asked: false,
        shown: false,
        reminded: false,
    }
}

struct Prompt {
    ui: ConnectAllUi,
    stops: usize,
}

impl Scene for Prompt {
    fn show(&mut self, ui: &mut egui::Ui) {
        ui.label("Contraseña");
        self.stops += usize::from(self.ui.prompt_row(ui));
    }
}

#[test]
fn a_question_that_covers_everything_also_lets_you_stop() {
    let mut h = Harness::new(Prompt {
        ui: ConnectAllUi::default(),
        stops: 0,
    });
    // Sin una tanda en marcha, la pregunta es la de siempre.
    assert_eq!(h.all_texts(), ["Contraseña"]);

    h.scene.ui.run = Some(run(3));
    h.settle();
    assert!(h.sees("Conectando con todos: 0 de 3"));
    h.click("⏹ Parar");
    assert_eq!(h.scene.stops, 1);

    // Con el último, cancelar la pregunta ya es pararla.
    let batch = &mut h.scene.ui.run.as_mut().unwrap().batch;
    batch.set(0, State::In { tab: Some(1) });
    batch.set(1, State::Closed);
    h.settle();
    assert_eq!(h.all_texts(), ["Contraseña"]);
}

#[test]
fn its_row_in_the_activity_panel_says_what_it_is() {
    let several = run(8).item(3);
    assert_eq!(several.what, "8 equipos de «Producción»");
    assert_eq!(several.source, activity::Source::ConnectAll(3));
    assert_eq!(
        several.progress,
        Some(activity::Progress::Steps { done: 3, total: 8 })
    );
    // De uno solo, su nombre.
    assert_eq!(run(1).item(0).what, "web-01");
}
