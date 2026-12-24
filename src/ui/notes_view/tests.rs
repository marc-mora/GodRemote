//! Las notas a la vista, pintándolas de verdad con egui: al pasar el ratón
//! por el árbol, en los resultados de una búsqueda, en la cabecera de una
//! pestaña, en su ventana y en la ficha; y que con el modo presentación no
//! salen en ninguno de esos sitios.

use egui::{Event, PointerButton, Pos2};

use super::*;
use crate::ui::host_combo::tests::{Screen, host, id_of, note, sample};
use crate::ui::{found_row, session_row};

const NOTES: &str = "Rack 14, fila B\nAvisar a operaciones antes de reiniciar";
const HIDDEN: &str = "Con el modo presentación no se enseñan.";

/// El árbol de siempre, con notas en «tienda» y en «bastión».
fn tree() -> Tree {
    let mut tree = sample();
    note(&mut tree, "tienda", NOTES);
    note(&mut tree, "bastión", "Clave de la consola: Hunter2");
    tree
}

fn press(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn wheel(delta: f32) -> Event {
    Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, delta),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    }
}

// ----------------------------------------------------------------------
// El recorte
// ----------------------------------------------------------------------

#[test]
fn an_excerpt_is_a_couple_of_rows() {
    let short = |notes: &str| excerpt(notes).unwrap_or_default();
    // Lo que cabe sale tal cual, con sus líneas.
    assert_eq!(short("Rack 14"), "Rack 14");
    assert_eq!(short("  uno\t dos \r\ntres\n"), "uno dos\ntres");
    // Las líneas vacías no gastan sitio.
    assert_eq!(short("\n\nuno\n\n   \n\ndos\n\n"), "uno\ndos");
    // La tercera ya no sale, y se nota.
    assert_eq!(short("uno\ndos\ntres"), "uno\ndos…");
    // No hay nada que decir.
    for nothing in ["", "  ", "\n\t\n"] {
        assert_eq!(excerpt(nothing), None);
    }

    // Una línea larga ocupa las dos filas y se corta entre palabras.
    let long = "palabra ".repeat(40);
    let cut = short(&long);
    assert!(cut.ends_with("palabra…"), "{cut}");
    assert!(!cut.contains('\n'));
    let columns = cut.chars().count() - 1;
    assert!((100..=EXCERPT_ROWS * EXCERPT_COLUMNS + 1).contains(&columns));
    // Si cabe justa, ni se corta ni lleva puntos.
    let row = "a".repeat(EXCERPT_COLUMNS);
    assert_eq!(short(&row), row);
    assert_eq!(short(&format!("{row}\n{row}")), format!("{row}\n{row}"));
    assert_eq!(short(&format!("{row} {row}")), format!("{row} {row}"));
    assert_eq!(
        short(&format!("{row}\n{row} b")),
        format!("{row}\n{row}…"),
        "la segunda ya está llena"
    );
    // Una palabra que no cabe ni sola se parte, sin partir un carácter.
    let url = "ñ".repeat(EXCERPT_COLUMNS * 5);
    assert_eq!(short(&url), format!("{}…", "ñ".repeat(EXCERPT_COLUMNS)));
    assert_eq!(
        short(&format!("ver {url} y ya")),
        format!("ver {}…", "ñ".repeat(EXCERPT_COLUMNS))
    );
}

/// Pueden ser larguísimas: el recorte no pasa de lo que enseña.
#[test]
fn an_excerpt_never_grows_with_the_notes() {
    let huge = "una línea cualquiera de las muchas que hay\n".repeat(200_000);
    let started = Instant::now();
    for _ in 0..1000 {
        let cut = excerpt(&huge).unwrap();
        assert_eq!(cut.lines().count(), EXCERPT_ROWS);
        assert!(cut.ends_with('…'));
    }
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn blank_notes_are_no_notes() {
    let with = |notes: &str| Session {
        notes: notes.into(),
        ..Default::default()
    };
    assert_eq!(written(&with(" \n\t\n")), None);
    assert_eq!(written(&with("")), None);
    // Sin las líneas vacías de los extremos, y con la sangría de la primera.
    assert_eq!(
        written(&with("\n  \n  - uno\n  - dos\n\n")),
        Some("  - uno\n  - dos")
    );
    let mut tree = tree();
    note(&mut tree, "correo", "\n \n");
    let noted = of_tree(&tree);
    assert_eq!(noted.len(), 2);
    assert_eq!(&*noted[&id_of(&tree, "tienda")], NOTES);
}

// ----------------------------------------------------------------------
// En el árbol
// ----------------------------------------------------------------------

/// Lo que pinta el panel del árbol: con algo escrito en el buscador, lo que
/// sale; si no, los equipos.
struct Sidebar {
    tree: Tree,
    filter: String,
    actions: Vec<TreeAction>,
}

impl Sidebar {
    fn screen(tree: Tree, filter: &str) -> Screen<Self> {
        Self::sized(1000.0, tree, filter)
    }

    fn sized(width: f32, tree: Tree, filter: &str) -> Screen<Self> {
        let state = Self {
            tree,
            filter: filter.into(),
            actions: vec![],
        };
        Screen::sized(vec2(width, 800.0), state, |state, ui| {
            tree_look_view::publish(ui.ctx(), &state.tree, true);
            let found = tree_look_view::searched(ui.ctx(), &state.filter).unwrap();
            for s in found.sessions(&state.tree) {
                if state.filter.is_empty() {
                    session_row(ui, s, None, &[], &mut state.actions);
                } else {
                    found_row(ui, s, None, &[], &mut state.actions, &found);
                }
            }
        })
    }
}

#[test]
fn hovering_a_host_shows_the_beginning_of_its_notes() {
    mask::plain_mode(|| {
        let mut tree = tree();
        note(
            &mut tree,
            "correo",
            &format!("{NOTES}\nTercera línea\n{}", "y más\n".repeat(500)),
        );
        let mut screen = Sidebar::screen(tree, "");
        assert!(!screen.sees("Rack 14"));
        // Al final de lo que ya salía.
        screen.rest_on(screen.rect_of("tienda").center());
        let shown = screen.texts();
        let hover = shown.iter().find(|t| t.contains("Rack 14")).unwrap();
        assert!(hover.starts_with("SSH"), "{hover}");
        assert!(
            hover.ends_with(&format!("\nNotas: {NOTES}")),
            "entera, que cabe: {hover}"
        );
        // Larga: las dos primeras líneas y nada más.
        screen.rest_on(screen.rect_of("correo").center());
        let shown = screen.texts();
        let hover = shown.iter().find(|t| t.contains("Rack 14")).unwrap();
        assert!(hover.ends_with("antes de reiniciar…"), "{hover}");
        assert!(!hover.contains("Tercera"));
        // Quien no tiene, nada.
        screen.rest_on(screen.rect_of("mostrador").center());
        assert!(screen.sees("ana@192.168.7.6") && !screen.sees("Notas"));
    });
}

#[test]
fn hovering_a_host_while_presenting_only_says_it_has_notes() {
    mask::presenting(|| {
        let tree = tree();
        mask::learn_tree(&tree);
        let name = mask::names("bastión").into_owned();
        let mut screen = Sidebar::screen(tree, "");
        screen.rest_on(screen.rect_of(&name).center());
        assert!(screen.sees("\nTiene notas"), "{:?}", screen.texts());
        assert!(!screen.sees("Hunter2") && !screen.sees("Clave"));
        // Y del que no tiene no se dice que tenga.
        let name = mask::names("escritorio").into_owned();
        screen.rest_on(screen.rect_of(&name).center());
        assert!(!screen.sees("Tiene notas"));
    });
}

#[test]
fn a_result_that_is_only_in_the_notes_says_so() {
    let marked = |screen: &Screen<Sidebar>| {
        let texts = screen.texts();
        texts.iter().filter(|t| **t == "en las notas").count()
    };
    mask::plain_mode(|| {
        let mut screen = Sidebar::screen(tree(), "operaciones");
        assert!(screen.sees("tienda") && !screen.sees("bastión"));
        assert_eq!(marked(&screen), 1);
        // En su misma fila.
        let (name, mark) = (screen.rect_of("tienda"), screen.rect_of("en las notas"));
        assert!(mark.left() > name.right() && name.y_range().contains(mark.center().y));

        // Por lo que se ve de él, no; aunque su nota también lo diga.
        screen.state.filter = "tienda".into();
        screen.settle();
        assert!(screen.sees("tienda"));
        assert_eq!(marked(&screen), 0);
        // Una palabra en cada sitio: hace falta la nota.
        screen.state.filter = "#web rack".into();
        screen.settle();
        assert_eq!(marked(&screen), 1);

        // Si cambia la nota, cambia lo que sale.
        note(&mut screen.state.tree, "tienda", "nada de particular");
        screen.settle();
        assert!(!screen.sees("tienda"));
    });
    mask::presenting(|| {
        let mut screen = Sidebar::screen(tree(), "hunter2");
        assert_eq!(marked(&screen), 1);
        screen.rest_on(screen.rect_of("en las notas").center());
        assert!(screen.sees("Tiene notas") && !screen.sees("Hunter2"));
    });
}

/// Donde no cabe todo, se corta el nombre y no el porqué.
#[test]
fn in_a_narrow_tree_the_name_gives_way_to_the_mark() {
    mask::plain_mode(|| {
        let mut tree = Tree::default();
        let name = "servidor-de-un-cliente-con-un-nombre-muy-largo-01";
        tree.upsert_session(None, host(name, "ana", "10.1.1.1", &[]));
        note(&mut tree, name, NOTES);
        for width in [160.0, 250.0, 480.0] {
            let screen = Sidebar::sized(width, tree.clone(), "operaciones");
            let (name, mark) = (screen.rect_of(name), screen.rect_of("en las notas"));
            assert!(
                name.width() > 40.0 && name.right() < mark.left(),
                "{name:?}"
            );
            assert!(mark.right() <= width, "{mark:?} en {width}");
        }
    });
}

#[test]
fn view_notes_is_only_offered_when_there_are_any() {
    let menu = |name: &str| {
        let tree = tree();
        let id = id_of(&tree, name);
        let mut screen = Sidebar::screen(tree, "");
        let at = screen.rect_of(name).center();
        screen.point(at);
        screen.frame(vec![press(at, PointerButton::Secondary, true)]);
        screen.frame(vec![press(at, PointerButton::Secondary, false)]);
        screen.settle();
        assert!(screen.sees("Conectar") && screen.sees("✏ Editar…"));
        (screen, id)
    };
    mask::plain_mode(|| {
        let (screen, _) = menu("mostrador");
        assert!(!screen.sees("Ver notas"));
        let (mut screen, id) = menu("tienda");
        screen.click("📃 Ver notas");
        let asked = &screen.state.actions[..];
        assert!(matches!(asked, [TreeAction::Notes(host)] if *host == id));
    });
}

// ----------------------------------------------------------------------
// En una pestaña
// ----------------------------------------------------------------------

fn seen(now: f64) -> Seen {
    Seen {
        now,
        on_icon: false,
        on_notes: false,
        clicked: false,
        pressed: false,
        held: false,
        escape: false,
    }
}

fn on_icon(now: f64) -> Seen {
    Seen {
        on_icon: true,
        ..seen(now)
    }
}

#[test]
fn the_notes_open_when_the_mouse_stays_and_close_when_it_leaves() {
    let next = |peek: Peek, seen: Seen| peek.next(&seen, 0.5);
    // Pasar por encima no las abre: hay que quedarse.
    let peek = next(Peek::Closed, on_icon(1.0));
    assert_eq!(peek, Peek::Waiting(1.0));
    assert_eq!(next(peek, on_icon(1.4)), Peek::Waiting(1.0));
    assert_eq!(next(peek, seen(1.4)), Peek::Closed);
    assert_eq!(next(peek, on_icon(1.5)), Peek::Hovered(None));
    // Ni arrastrando algo, como lo que se selecciona en el terminal.
    let dragging = Seen {
        held: true,
        ..on_icon(1.0)
    };
    assert_eq!(next(Peek::Closed, dragging), Peek::Closed);
    // Del icono al texto hay un hueco, y volver vale.
    let open = Peek::Hovered(None);
    let gone = next(open, seen(2.0));
    assert_eq!(gone, Peek::Hovered(Some(2.0)));
    assert!(next(gone, seen(2.2)).is_open());
    let on_notes = |now| Seen {
        on_notes: true,
        ..seen(now)
    };
    assert_eq!(next(gone, on_notes(2.2)), open);
    assert_eq!(next(open, on_notes(60.0)), open);
    assert_eq!(next(gone, seen(2.4)), Peek::Closed);
    // Los avisos para despertar solo cuando hay algo que esperar.
    assert!(Peek::Waiting(1.0).wakes_in(1.1, 0.5).unwrap() >= Duration::from_millis(400));
    assert!(gone.wakes_in(2.1, 0.5).unwrap() < Duration::from_millis(300));
    for quiet in [Peek::Closed, open, Peek::Pinned, Peek::Dismissed] {
        assert_eq!(quiet.wakes_in(1.0, 0.5), None);
    }
}

#[test]
fn clicked_notes_stay_until_told_otherwise() {
    let next = |peek: Peek, seen: Seen| peek.next(&seen, 0.5);
    let click = |now| Seen {
        clicked: true,
        ..on_icon(now)
    };
    for from in [
        Peek::Closed,
        Peek::Waiting(1.0),
        Peek::Hovered(None),
        Peek::Dismissed,
    ] {
        assert_eq!(next(from, click(1.0)), Peek::Pinned, "{from:?}");
    }
    let pinned = Peek::Pinned;
    // Da igual por dónde ande el ratón.
    assert_eq!(next(pinned, seen(50.0)), pinned);
    let press = |on_notes| Seen {
        pressed: true,
        held: true,
        on_notes,
        ..seen(2.0)
    };
    assert_eq!(next(pinned, press(true)), pinned);
    // Pulsar en el texto (para copiar un trozo) también las deja fijas.
    assert_eq!(next(Peek::Hovered(None), press(true)), pinned);
    // Se cierran al pulsar fuera, con Escape o pulsando el icono otra vez.
    let escape = Seen {
        escape: true,
        ..seen(2.0)
    };
    for open in [Peek::Hovered(None), pinned] {
        assert_eq!(next(open, press(false)), Peek::Closed);
        assert_eq!(next(open, Seen { ..escape }), Peek::Closed);
    }
    // Con el ratón todavía en el icono no vuelven a abrirse solas.
    let closed = next(pinned, click(3.0));
    assert_eq!(closed, Peek::Dismissed);
    assert_eq!(next(closed, on_icon(60.0)), Peek::Dismissed);
    assert_eq!(next(closed, seen(61.0)), Peek::Closed);
}

/// Unas pestañas a la vista, como en el mosaico: cada una con su cabecera.
struct Tabs {
    tree: Tree,
    hosts: Vec<Option<Uuid>>,
    /// En el mosaico, los botones van a la derecha.
    tiles: bool,
    /// Veces que una pestaña ha tenido que recuperar el teclado.
    returned: usize,
    /// Los Escape que les llegan a las pestañas.
    escapes: usize,
    /// No se pintan (se ha cambiado de pestaña).
    away: bool,
}

impl Tabs {
    fn screen(tree: Tree, hosts: &[&str], tiles: bool) -> Screen<Self> {
        let state = Self {
            hosts: hosts.iter().map(|name| Some(id_of(&tree, name))).collect(),
            tree,
            tiles,
            returned: 0,
            escapes: 0,
            away: false,
        };
        Screen::new(state, Self::show)
    }

    fn show(&mut self, ui: &mut Ui) {
        tree_look_view::publish(ui.ctx(), &self.tree, false);
        if self.away {
            return;
        }
        for (index, host) in self.hosts.iter().enumerate() {
            let returned = ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("pestaña {index}"));
                    if !self.tiles {
                        return tab_button(ui, *host);
                    }
                    let right = Layout::right_to_left(Align::Center);
                    ui.with_layout(right, |ui| tab_button(ui, *host)).inner
                })
                .inner
            });
            self.returned += usize::from(returned.inner);
            ui.add_space(350.0);
        }
        self.escapes += usize::from(ui.input(|i| i.key_pressed(Key::Escape)));
    }
}

/// Todas las veces que se lee un texto.
fn times<S>(screen: &Screen<S>, text: &str) -> usize {
    let texts = screen.texts();
    texts.iter().filter(|shown| shown.contains(text)).count()
}

const AWAY: Pos2 = Pos2::new(500.0, 780.0);

#[test]
fn a_tab_shows_the_whole_notes_behind_an_icon() {
    mask::plain_mode(|| {
        // Sin notas no hay icono; ni en una conexión que no es del árbol.
        let mut screen = Tabs::screen(tree(), &["mostrador"], false);
        assert!(!screen.sees(ICON));
        screen.state.hosts = vec![None, Some(Uuid::new_v4())];
        screen.settle();
        assert!(!screen.sees(ICON));

        let mut screen = Tabs::screen(tree(), &["tienda"], false);
        let icon = screen.rect_of(ICON).center();
        assert!(!screen.sees("Rack 14"));
        // Al pasar el ratón, enteras.
        screen.rest_on(icon);
        assert_eq!(times(&screen, NOTES), 1);
        // Hasta el texto, y de vuelta fuera.
        screen.rest_on(screen.rect_of(NOTES).center());
        assert!(screen.sees(NOTES));
        screen.rest_on(AWAY);
        assert!(!screen.sees(NOTES));
        // Como solo se ha mirado, el teclado no se ha movido, y un Escape
        // sigue siendo de la pestaña.
        screen.rest_on(icon);
        screen.key(Key::Escape);
        assert!(!screen.sees(NOTES));
        assert_eq!((screen.state.returned, screen.state.escapes), (0, 1));

        // Al pulsarlo se quedan, aunque se siga escribiendo en la pestaña.
        screen.click_at(icon);
        assert_eq!(screen.state.returned, 1);
        screen.rest_on(AWAY);
        assert!(screen.sees(NOTES));
        // Y se copian enteras.
        screen.click("📋 Copiar");
        assert_eq!(screen.copied, [NOTES]);
        assert!(screen.sees("✔ Copiado"));
        assert_eq!(screen.state.returned, 1);
        // Se cierran con el icono o con Escape, que entonces es para ellas.
        screen.click_at(icon);
        assert!(!screen.sees(NOTES));
        assert_eq!(screen.state.returned, 2);
        screen.click_at(icon);
        assert!(screen.sees(NOTES));
        screen.key(Key::Escape);
        assert!(!screen.sees(NOTES));
        assert_eq!((screen.state.returned, screen.state.escapes), (4, 1));
        // Pulsando en otra cosa, el teclado se lo queda ella.
        screen.click_at(icon);
        screen.click_at(AWAY);
        assert!(!screen.sees(NOTES));
        assert_eq!(screen.state.returned, 5);

        // Al volver a la pestaña no siguen abiertas.
        screen.click_at(icon);
        screen.state.away = true;
        screen.rest_on(AWAY);
        screen.state.away = false;
        screen.settle();
        assert!(screen.sees(ICON) && !screen.sees(NOTES));

        // Son siempre las del árbol.
        note(&mut screen.state.tree, "tienda", "Ya no está en el rack");
        screen.rest_on(icon);
        assert!(screen.sees("Ya no está en el rack") && !screen.sees(NOTES));
        note(&mut screen.state.tree, "tienda", " ");
        screen.settle();
        assert!(!screen.sees(ICON) && !screen.sees("Ya no está"));
    });
}

/// En el mosaico hay varias cabeceras, y dos pueden ser del mismo equipo.
#[test]
fn each_tile_opens_its_own_notes() {
    mask::plain_mode(|| {
        let mut screen = Tabs::screen(tree(), &["tienda", "tienda"], true);
        assert_eq!(times(&screen, ICON), 2);
        assert!(!screen.sees("use of"), "identificadores repetidos");
        let second = screen.rect_of("pestaña 1");
        let at = Pos2::new(990.0, second.center().y);
        // (El icono queda pegado al borde de la derecha.)
        screen.rest_on(at);
        assert_eq!(times(&screen, NOTES), 1);
        let notes = screen.rect_of(NOTES);
        assert!(notes.top() > second.bottom(), "debajo del suyo");
        assert!(notes.left() >= 0.0 && notes.right() <= 1000.0, "{notes:?}");
        assert!(!screen.sees("use of"));
        // Al ir al otro, se cierran unas y se abren las otras.
        screen.rest_on(Pos2::new(990.0, screen.rect_of("pestaña 0").center().y));
        assert_eq!(times(&screen, NOTES), 1);
        assert!(screen.rect_of(NOTES).bottom() < second.top());
    });
}

#[test]
fn long_notes_scroll_inside_the_window() {
    mask::plain_mode(|| {
        let mut tree = tree();
        let lines: Vec<String> = (0..400).map(|n| format!("línea {n}")).collect();
        let long = lines.join("\n");
        note(&mut tree, "tienda", &long);
        let mut screen = Tabs::screen(tree, &["tienda"], false);
        screen.click(ICON);
        let before = screen.rect_of("línea 0");
        assert!(before.height() > 4000.0, "enteras: {before:?}");
        let inside = before.left_top() + vec2(20.0, 40.0);
        screen.point(inside);
        for _ in 0..40 {
            screen.frame(vec![wheel(-400.0)]);
        }
        screen.rest_on(inside);
        // Se llega al final, y el final está en la pantalla.
        let after = screen.rect_of("línea 0");
        assert!(after.top() < before.top() - 1000.0);
        assert!(after.bottom() > inside.y && after.bottom() < 800.0);
    });
}

#[test]
fn a_tab_does_not_show_the_notes_while_presenting() {
    mask::presenting(|| {
        let mut screen = Tabs::screen(tree(), &["bastión"], true);
        // Se sabe que las hay.
        assert!(screen.sees(ICON));
        screen.click(ICON);
        assert!(screen.sees(HIDDEN));
        assert!(!screen.sees("Hunter2") && !screen.sees("Clave"));
        // Copiar es pedir el dato de verdad, como en todo lo demás.
        screen.click("📋 Copiar");
        assert_eq!(screen.copied, ["Clave de la consola: Hunter2"]);
        assert!(!screen.sees("Hunter2"));
    });
}

// ----------------------------------------------------------------------
// La ventana
// ----------------------------------------------------------------------

struct Reader {
    tree: Tree,
    window: NotesWindow,
    asked: Vec<Asked>,
}

impl Reader {
    fn screen(tree: Tree, host: Uuid, shared: bool) -> Screen<Self> {
        let state = Self {
            window: NotesWindow::new(&tree, host, |_| shared),
            tree,
            asked: vec![],
        };
        Screen::new(state, |state, ui| {
            state.asked.extend(state.window.show(ui.ctx(), &state.tree));
        })
    }
}

#[test]
fn the_window_reads_the_notes_and_leads_to_the_form() {
    mask::plain_mode(|| {
        let tree = tree();
        let id = id_of(&tree, "tienda");
        let mut screen = Reader::screen(tree, id, false);
        assert!(screen.sees("Notas de tienda") && screen.sees(NOTES));
        assert!(screen.state.asked.is_empty());
        screen.click("📋 Copiar");
        assert_eq!(screen.copied, [NOTES]);
        screen.click("✏ Editar…");
        assert_eq!(screen.state.asked[..1], [Asked::Edit]);

        // Si se queda sin notas, o sin equipo, no hay nada que leer.
        screen.state.asked.clear();
        note(&mut screen.state.tree, "tienda", "");
        screen.frame(vec![]);
        assert_eq!(screen.state.asked, [Asked::Close]);
        screen.state.tree = Tree::default();
        screen.frame(vec![]);
        assert_eq!(screen.state.asked, [Asked::Close, Asked::Close]);
    });
}

/// Pequeña, pero sin dejar escondida la mitad de una nota corriente.
#[test]
fn the_window_is_as_tall_as_the_notes_need() {
    assert_eq!(window_rows("Rack 14"), 4);
    assert_eq!(window_rows(&"línea\n".repeat(12)), 12);
    // Una línea larga ocupa varias filas.
    assert_eq!(window_rows(&"palabra ".repeat(50)), 7);
    assert_eq!(window_rows(&"línea\n".repeat(200_000)), 20);

    mask::plain_mode(|| {
        let mut tree = tree();
        let lines: Vec<String> = (1..=15).map(|n| format!("línea {n}")).collect();
        note(&mut tree, "tienda", &lines.join("\n"));
        let id = id_of(&tree, "tienda");
        let mut screen = Reader::screen(tree, id, false);
        screen.settle();
        let (text, close) = (
            screen.rect_of("línea 15"),
            screen.rect_of("Notas de tienda"),
        );
        assert!(text.top() > close.bottom());
        // Cabe entera: por mucho que se intente, no se desplaza.
        let inside = text.left_top() + vec2(20.0, 20.0);
        screen.point(inside);
        screen.frame(vec![wheel(-400.0)]);
        screen.rest_on(inside);
        assert_eq!(screen.rect_of("línea 15"), text);
    });
}

/// Son los equipos cuyas notas no había forma de leer.
#[test]
fn hosts_that_cannot_be_edited_can_be_read() {
    use crate::inventory::{Inventory, session_id};

    mask::plain_mode(|| {
        // De una carpeta compartida.
        let shared = tree();
        let id = id_of(&shared, "tienda");
        let screen = Reader::screen(shared, id, true);
        assert!(screen.sees(NOTES) && !screen.sees("Editar"));

        // Generado por una de inventario.
        let mut cloud = tree();
        let folder = cloud.add_folder(None, "AWS");
        if let Some(Node::Folder(f)) = cloud.find_mut(folder) {
            f.inventory = Some(Box::<Inventory>::default());
        }
        let mut host = host("web-1", "", "203.0.113.10", &[]);
        host.id = session_id(folder, "i-1");
        host.notes = "AWS EC2 · i-1".into();
        cloud.upsert_session(Some(folder), host.clone());
        let screen = Reader::screen(cloud.clone(), host.id, false);
        assert!(screen.sees("AWS EC2 · i-1") && !screen.sees("Editar"));
        // Y lo que el usuario ha metido a mano en esa carpeta sí es suyo.
        host.id = Uuid::new_v4();
        cloud.upsert_session(Some(folder), host.clone());
        assert!(Reader::screen(cloud, host.id, false).sees("✏ Editar…"));
    });
}

#[test]
fn the_window_does_not_show_the_notes_while_presenting() {
    mask::presenting(|| {
        let tree = tree();
        mask::learn_tree(&tree);
        let id = id_of(&tree, "bastión");
        let screen = Reader::screen(tree, id, false);
        assert!(screen.sees(HIDDEN) && !screen.sees("Hunter2"));
        assert!(screen.sees(&format!("Notas de {}", mask::names("bastión"))));
        assert!(!screen.sees("bastión") && !screen.sees("salto.example.org"));
    });
}

// ----------------------------------------------------------------------
// La ficha
// ----------------------------------------------------------------------

fn form(notes: &str) -> Screen<(String, bool)> {
    Screen::new((notes.to_string(), false), |(notes, shown), ui| {
        field(ui, notes, shown, 300.0);
    })
}

#[test]
fn the_form_asks_before_showing_the_notes_while_presenting() {
    mask::plain_mode(|| {
        let screen = form(NOTES);
        assert!(screen.sees(NOTES) && !screen.sees("Mostrar"));
    });
    mask::presenting(|| {
        let mut screen = form(NOTES);
        assert!(screen.sees(HIDDEN) && !screen.sees("Rack 14"));
        screen.click("Mostrar");
        assert!(screen.sees(NOTES) && !screen.sees(HIDDEN));
        // Escribir unas nuevas no las esconde a la primera letra.
        let mut screen = form("");
        assert!(!screen.sees(HIDDEN));
        screen.click_at(Pos2::new(50.0, 15.0));
        screen.write("uno");
        screen.write(" dos");
        assert!(screen.sees("uno dos"));
        assert_eq!(screen.state.0, "uno dos");
    });
}

#[test]
fn the_icon_is_in_the_fonts() {
    let ctx = egui::Context::default();
    let mut there = false;
    let mut output = ctx.run_ui(Default::default(), |ui| {
        let font = egui::TextStyle::Button.resolve(ui.style());
        there = ui.ctx().fonts_mut(|f| f.has_glyphs(&font, ICON));
    });
    output.textures_delta.clear();
    assert!(there);
    assert!(crate::i18n::tr("📃 Ver notas").starts_with(ICON));
}
