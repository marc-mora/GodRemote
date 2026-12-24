//! Pruebas del desplegable de equipos, pintándolo de verdad con egui. Las
//! ventanas que lo usan prueban lo suyo con la misma [`Screen`].

use super::*;
use crate::model::Folder;

mod windows;

/// Una pantalla de mentira: pinta lo que se le dé, se leen los textos que
/// quedan a la vista y se teclea y se pulsa sobre ellos.
pub(in crate::ui) struct Screen<S> {
    pub ctx: egui::Context,
    pub state: S,
    #[allow(clippy::type_complexity)]
    show: Box<dyn FnMut(&mut S, &mut egui::Ui)>,
    size: egui::Vec2,
    /// Textos a la vista en el último fotograma y dónde.
    texts: Vec<(String, egui::Rect)>,
    /// Lo que se ha ido copiando al portapapeles.
    pub copied: Vec<String>,
    time: f64,
}

impl<S> Screen<S> {
    pub fn new(state: S, show: impl FnMut(&mut S, &mut egui::Ui) + 'static) -> Self {
        Self::sized(egui::vec2(1000.0, 800.0), state, show)
    }

    pub fn sized(
        size: egui::Vec2,
        state: S,
        show: impl FnMut(&mut S, &mut egui::Ui) + 'static,
    ) -> Self {
        let mut screen = Self {
            ctx: egui::Context::default(),
            state,
            show: Box::new(show),
            size,
            texts: vec![],
            copied: vec![],
            time: 0.0,
        };
        screen.settle();
        screen
    }

    pub fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (show, state) = (&mut self.show, &mut self.state);
        let mut output = self.ctx.run_ui(input, |ui| show(state, ui));
        output.textures_delta.clear();
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.copied.push(text.clone());
            }
        }
        fn collect(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    if clip.intersect(rect).is_positive() {
                        out.push((text.galley.text().to_string(), rect));
                    }
                }
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, clip, out)),
                _ => {}
            }
        }
        self.texts.clear();
        for clipped in &output.shapes {
            collect(&clipped.shape, clipped.clip_rect, &mut self.texts);
        }
    }

    pub fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(vec![]);
        }
    }

    /// Todo lo que se lee, en el orden en que se pinta.
    pub fn texts(&self) -> Vec<&str> {
        self.texts.iter().map(|(text, _)| text.as_str()).collect()
    }

    pub fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|(shown, _)| shown.contains(text))
    }

    /// Dónde está un texto: el que coincide entero o, si no, el primero que
    /// lo contenga.
    pub fn rect_of(&self, text: &str) -> egui::Rect {
        let entire = self.texts.iter().find(|(shown, _)| shown == text);
        entire
            .or_else(|| self.texts.iter().find(|(shown, _)| shown.contains(text)))
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("no se ve {text:?} entre {:?}", self.texts()))
    }

    pub fn point(&mut self, pos: egui::Pos2) {
        self.frame(vec![egui::Event::PointerMoved(pos)]);
    }

    pub fn click_at(&mut self, pos: egui::Pos2) {
        // (Que no se tome por el segundo clic de un doble clic.)
        self.time += 1.0;
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.point(pos);
        self.frame(vec![press(true)]);
        self.frame(vec![press(false)]);
        self.settle();
    }

    pub fn click(&mut self, text: &str) {
        self.click_at(self.rect_of(text).center());
    }

    pub fn press(&mut self, key: egui::Key, pressed: bool, repeat: bool) {
        self.frame(vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat,
            modifiers: egui::Modifiers::NONE,
        }]);
    }

    pub fn key(&mut self, key: egui::Key) {
        self.press(key, true, false);
        self.press(key, false, false);
        self.settle();
    }

    pub fn write(&mut self, text: &str) {
        self.frame(vec![egui::Event::Text(text.to_string())]);
        self.settle();
    }

    /// Deja el puntero quieto un buen rato: más de lo que tarda en salir una
    /// leyenda.
    pub fn rest_on(&mut self, pos: egui::Pos2) {
        self.point(pos);
        for _ in 0..120 {
            self.frame(vec![]);
        }
    }
}

/// Un equipo con lo que importa para buscarlo.
pub(in crate::ui) fn host(name: &str, user: &str, address: &str, tags: &[&str]) -> Session {
    Session {
        name: name.into(),
        host: address.into(),
        username: user.into(),
        tags: tags.iter().map(|tag| tag.to_string()).collect(),
        ..Default::default()
    }
}

fn defaults(tree: &mut Tree, folder: Uuid) -> &mut crate::model::FolderDefaults {
    match tree.find_mut(folder) {
        Some(Node::Folder(Folder { defaults, .. })) => defaults,
        _ => panic!("no es una carpeta"),
    }
}

/// Un árbol con de todo: una carpeta dentro de otra, etiquetas propias y
/// heredadas, un usuario heredado y equipos de otros protocolos. (Ninguna
/// dirección empieza por 10, que es como salen las tapadas.)
///
/// ```text
/// Clientes            #producción
///   Acme              #web, usuario «despliegue»
///     tienda          192.168.7.5 #bbdd
///     mostrador       ana@192.168.7.6
///   correo            ana@correo.example.org
/// bastión             root@salto.example.org:2222 #salto
/// ficheros            (SFTP) ana@ficheros.example.org
/// escritorio          (RDP) ana@192.168.7.9
/// ```
pub(in crate::ui) fn sample() -> Tree {
    let mut tree = Tree::default();
    let clients = tree.add_folder(None, "Clientes");
    let acme = tree.add_folder(Some(clients), "Acme");
    defaults(&mut tree, clients).tags = vec!["producción".into()];
    defaults(&mut tree, acme).tags = vec!["web".into()];
    defaults(&mut tree, acme).username = "despliegue".into();
    tree.upsert_session(Some(acme), host("tienda", "", "192.168.7.5", &["bbdd"]));
    tree.upsert_session(Some(acme), host("mostrador", "ana", "192.168.7.6", &[]));
    tree.upsert_session(
        Some(clients),
        host("correo", "ana", "correo.example.org", &[]),
    );
    let mut hop = host("bastión", "root", "salto.example.org", &["salto"]);
    hop.port = 2222;
    tree.upsert_session(None, hop);
    let mut files = host("ficheros", "ana", "ficheros.example.org", &[]);
    files.protocol = Protocol::Sftp;
    tree.upsert_session(None, files);
    let mut desktop = host("escritorio", "ana", "192.168.7.9", &[]);
    desktop.protocol = Protocol::Rdp;
    desktop.port = 3389;
    tree.upsert_session(None, desktop);
    tree
}

/// El identificador de un equipo por su nombre.
pub(in crate::ui) fn id_of(tree: &Tree, name: &str) -> Uuid {
    tags::search(tree, "")
        .into_iter()
        .find(|session| session.name == name)
        .map(|session| session.id)
        .unwrap_or_else(|| panic!("no hay ningún equipo {name:?}"))
}

/// Le pone notas a un equipo.
pub(in crate::ui) fn note(tree: &mut Tree, name: &str, notes: &str) {
    let id = id_of(tree, name);
    if let Some(Node::Session(session)) = tree.find_mut(id) {
        session.notes = notes.into();
    }
}

/// Los equipos que ofrece el desplegable abierto, de arriba abajo. (Una fila
/// se lee seguida, con el nombre antes del destino: «tiendaClientes / Acme ·
/// despliegue@…».)
pub(in crate::ui) fn rows<S>(screen: &Screen<S>, tree: &Tree) -> Vec<String> {
    let names = found(tree, "");
    let mut rows: Vec<(f32, String)> = screen
        .texts
        .iter()
        .filter_map(|(text, rect)| {
            let name = names.iter().find(|name| {
                text.strip_prefix(name.as_str())
                    .is_some_and(|rest| rest.contains('@') && !rest.starts_with(' '))
            })?;
            Some((rect.top(), name.clone()))
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, name)| name).collect()
}

/// Los nombres de los equipos que cumplen lo escrito.
fn found(tree: &Tree, text: &str) -> Vec<String> {
    let query = Query::parse(text);
    hosts(tree, |_| true)
        .into_iter()
        .filter(|choice| query.finds(&choice.search))
        .map(|choice| choice.name)
        .collect()
}

/// Un desplegable en una ventana que, como la ficha de una carpeta, toma por
/// suyos el Intro y el Escape que le lleguen.
struct Window {
    tree: Tree,
    current: Option<Uuid>,
    /// Veces que se ha pedido la lista.
    asked: usize,
    picked: Vec<Uuid>,
    /// Intros y Escapes que han llegado a la ventana.
    leaked: usize,
    /// Dónde está el desplegable.
    top: f32,
}

impl Window {
    fn new(tree: Tree) -> Self {
        Self {
            tree,
            current: None,
            asked: 0,
            picked: vec![],
            leaked: 0,
            top: 20.0,
        }
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        ui.add_space(self.top);
        let (tree, asked) = (&self.tree, &mut self.asked);
        let picked = HostCombo::new("prueba", 200.0, "Elige un equipo…")
            .current(self.current.as_ref())
            .empty("No hay equipos")
            .show(ui, || {
                *asked += 1;
                let mut all = vec![Choice::named(Uuid::nil(), "Todos los terminales").always()];
                all.extend(hosts(tree, |_| true));
                all
            });
        if let Some(id) = picked {
            self.picked.push(id);
            self.current = Some(id);
        }
        self.leaked +=
            ui.input(|i| i.num_presses(egui::Key::Enter) + i.num_presses(egui::Key::Escape));
    }
}

/// La pista del campo: se ve si el desplegable está abierto y sin nada
/// escrito.
const HINT: &str = "🔍 Equipo o #etiqueta…";

/// Abierto y listo para escribir.
fn opened(window: Window) -> Screen<Window> {
    let mut screen = Screen::new(window, Window::show);
    screen.click("Elige un equipo…");
    assert!(screen.sees(HINT));
    screen
}

/// Los nombres de equipo que se ven en la lista, de arriba abajo.
fn listed(screen: &Screen<Window>) -> Vec<String> {
    let names = found(&screen.state.tree, "");
    let mut seen: Vec<(f32, String)> = screen
        .texts
        .iter()
        .filter_map(|(text, rect)| {
            let name = names.iter().find(|name| text.starts_with(name.as_str()))?;
            Some((rect.top(), name.clone()))
        })
        .collect();
    seen.sort_by(|a, b| a.0.total_cmp(&b.0));
    seen.into_iter().map(|(_, name)| name).collect()
}

/// Los nombres de lo que se ha ido eligiendo.
fn picked(screen: &Screen<Window>) -> Vec<String> {
    let tree = &screen.state.tree;
    let name = |id: &Uuid| tree.session(*id).map(|session| session.name.clone());
    screen
        .state
        .picked
        .iter()
        .map(|id| name(id).unwrap_or_default())
        .collect()
}

#[test]
fn hosts_are_found_like_in_the_tree() {
    let tree = sample();
    // En el orden del árbol, sin reordenar por parecido.
    let all = [
        "tienda",
        "mostrador",
        "correo",
        "bastión",
        "ficheros",
        "escritorio",
    ];
    assert_eq!(found(&tree, ""), all);
    // Etiqueta propia, heredada de su carpeta y de la de encima.
    assert_eq!(found(&tree, "#bbdd"), ["tienda"]);
    assert_eq!(found(&tree, "#web"), ["tienda", "mostrador"]);
    let production = ["tienda", "mostrador", "correo"];
    assert_eq!(found(&tree, "#produccion"), production);
    // A medias no vale con «#», y sin él sí.
    assert!(found(&tree, "#prod").is_empty());
    assert_eq!(found(&tree, "prod"), production);
    // Sin acentos ni mayúsculas, y dos palabras aunque no vayan seguidas.
    assert_eq!(found(&tree, "BASTION"), ["bastión"]);
    assert_eq!(found(&tree, "org clientes"), ["correo"]);
    // Por la carpeta, por el usuario heredado y como se lee en la fila.
    assert_eq!(found(&tree, "acme"), ["tienda", "mostrador"]);
    assert_eq!(found(&tree, "despliegue"), ["tienda"]);
    assert_eq!(found(&tree, "despliegue@192.168.7.5"), ["tienda"]);
    assert_eq!(found(&tree, ":2222"), ["bastión"]);
    assert_eq!(found(&tree, "#web ana"), ["mostrador"]);
    assert!(found(&tree, "nada").is_empty());
}

#[test]
fn each_row_says_which_host_it_is() {
    crate::mask::plain_mode(|| {
        let screen = opened(Window::new(sample()));
        // El usuario es el que le toca, y el puerto, solo si no es el normal.
        for row in [
            "tiendaClientes / Acme · despliegue@192.168.7.5 · #bbdd #web #producción",
            "mostradorClientes / Acme · ana@192.168.7.6 · #web #producción",
            "correoClientes · ana@correo.example.org · #producción",
            "bastiónroot@salto.example.org:2222 · #salto",
            "ficherosana@ficheros.example.org",
            "escritorioana@192.168.7.9",
        ] {
            assert!(screen.texts().contains(&row), "{row}: {:?}", screen.texts());
        }
    });
}

/// También se encuentra por las notas y, como en la lista no se ven, se dice
/// cuando es solo por ellas.
#[test]
fn a_host_found_by_its_notes_says_so() {
    let with_notes = || {
        let mut tree = sample();
        note(
            &mut tree,
            "bastión",
            "Rack 14\nAvisar a operaciones antes de reiniciar",
        );
        note(&mut tree, "correo", "El correo de Acme, en el rack 9");
        tree
    };
    crate::mask::plain_mode(|| {
        let mut screen = opened(Window::new(with_notes()));
        assert!(!screen.sees("en las notas"));
        screen.write("reiniciar rack");
        assert_eq!(listed(&screen), ["bastión"]);
        assert!(screen.sees("bastiónen las notas · root@salto.example.org:2222 · #salto"));
        // La nota no se enseña; solo se dice que sale por ella.
        assert!(!screen.sees("operaciones"));
        screen.key(egui::Key::Enter);
        assert_eq!(picked(&screen), ["bastión"]);

        // De los que cumplen lo escrito, solo el que sale por la nota.
        let mut screen = opened(Window::new(with_notes()));
        screen.write("acme");
        assert_eq!(listed(&screen), ["tienda", "mostrador", "correo"]);
        let marked = |screen: &Screen<Window>| -> Vec<String> {
            let rows = screen.texts().into_iter();
            let marked = rows.filter(|text| text.contains("en las notas"));
            marked.map(str::to_string).collect()
        };
        assert_eq!(
            marked(&screen),
            ["correoen las notas · Clientes · ana@correo.example.org · #producción"]
        );
        // Y si las palabras ya están en lo que se ve, ninguno.
        let mut screen = opened(Window::new(with_notes()));
        screen.write("clientes correo");
        assert_eq!(listed(&screen), ["correo"]);
        assert!(marked(&screen).is_empty());
    });
    // Con el modo presentación se encuentra igual, y sigue sin enseñarse.
    crate::mask::presenting(|| {
        let tree = with_notes();
        mask::learn_tree(&tree);
        let mut screen = opened(Window::new(tree));
        screen.write("operaciones");
        assert!(screen.sees("en las notas") && !screen.sees("bastión"));
    });
}

#[test]
fn an_unnamed_host_is_not_said_twice() {
    let mut tree = Tree::default();
    tree.upsert_session(None, host("", "ana", "10.0.0.7", &[]));
    let mut serial = host("consola", "", "", &[]);
    serial.protocol = Protocol::Serial;
    serial.serial.device = "/dev/ttyUSB0".into();
    tree.upsert_session(None, serial);
    let choices = hosts(&tree, |_| true);
    assert_eq!(choices[0].name, "ana@10.0.0.7");
    assert_eq!(choices[0].target, "");
    assert!(choices[1].target.starts_with("/dev/ttyUSB0 · "));
    assert_eq!(found(&tree, "ttyusb0"), ["consola"]);
}

#[test]
fn typing_filters_and_the_keyboard_picks() {
    crate::mask::plain_mode(|| {
        let mut screen = opened(Window::new(sample()));
        assert_eq!(listed(&screen).len(), 6);
        // Se escribe sin tener que pulsar antes en el campo.
        screen.write("ana");
        assert_eq!(
            listed(&screen),
            ["mostrador", "correo", "ficheros", "escritorio"]
        );
        // Marcado, el primero; las flechas mueven la marca.
        screen.key(egui::Key::ArrowDown);
        screen.key(egui::Key::ArrowDown);
        screen.key(egui::Key::ArrowUp);
        screen.key(egui::Key::Enter);
        assert_eq!(picked(&screen), ["correo"]);
        // Se ha cerrado, y nada ha llegado a la ventana.
        assert!(listed(&screen).is_empty());
        assert_eq!(screen.state.leaked, 0);

        // Al volver a abrirlo no queda nada escrito, y se empieza por lo que
        // esté elegido.
        screen.click("Elige un equipo…");
        assert!(screen.sees(HINT));
        assert_eq!(listed(&screen).len(), 6);
        screen.key(egui::Key::ArrowDown);
        screen.key(egui::Key::Enter);
        assert_eq!(picked(&screen)[1..], ["bastión"]);

        // Y con el ratón.
        screen.click("Elige un equipo…");
        screen.write("esc");
        screen.click("escritorio");
        assert_eq!(picked(&screen)[2..], ["escritorio"]);
        assert!(listed(&screen).is_empty());
    });
}

#[test]
fn keys_do_not_reach_the_window_behind() {
    crate::mask::plain_mode(|| {
        let mut screen = opened(Window::new(sample()));
        // Sin nada marcado, Intro no elige ni cierra.
        screen.key(egui::Key::Enter);
        assert!(screen.sees(HINT));
        // Sin coincidencias, tampoco.
        screen.write("zzz");
        screen.key(egui::Key::Enter);
        assert!(screen.sees("Nada coincide con lo escrito."));
        assert!(screen.state.picked.is_empty());
        assert_eq!(screen.state.leaked, 0);

        // Escape cierra solo el desplegable, y tenerlo pulsado no sigue por
        // la ventana.
        screen.press(egui::Key::Escape, true, false);
        for _ in 0..5 {
            screen.press(egui::Key::Escape, true, true);
        }
        screen.press(egui::Key::Escape, false, false);
        screen.settle();
        assert!(!screen.sees("Nada coincide con lo escrito."));
        assert!(screen.state.picked.is_empty());
        assert_eq!(screen.state.leaked, 0);
        // El siguiente ya es para ella.
        screen.key(egui::Key::Escape);
        assert_eq!(screen.state.leaked, 1);

        // Tampoco le llega con el foco en una de las etiquetas que se
        // ofrecen.
        screen.state.leaked = 0;
        screen.click("Elige un equipo…");
        screen.write("#pro");
        screen.key(egui::Key::Tab);
        screen.key(egui::Key::Escape);
        assert!(!screen.sees("#pro"));
        assert_eq!(screen.state.leaked, 0);

        // Con Intro, igual: elige una vez y no vuelve a abrirlo.
        screen.click("Elige un equipo…");
        screen.write("tienda");
        screen.press(egui::Key::Enter, true, false);
        for _ in 0..5 {
            screen.press(egui::Key::Enter, true, true);
        }
        screen.press(egui::Key::Enter, false, false);
        screen.settle();
        assert_eq!(picked(&screen), ["tienda"]);
        assert!(listed(&screen).is_empty());
        assert_eq!(screen.state.leaked, 0);
        // El foco vuelve al botón: otro Intro lo abre otra vez.
        assert!(screen.ctx.memory(|m| m.focused()).is_some());
        screen.key(egui::Key::Enter);
        assert!(screen.sees(HINT));
    });
}

/// Lo escrito y el Intro pueden llegar en el mismo fotograma (se teclea
/// deprisa, o la máquina va lenta): se elige lo que se ha escrito.
#[test]
fn enter_waits_for_what_has_just_been_typed() {
    crate::mask::plain_mode(|| {
        let mut screen = opened(Window::new(sample()));
        let enter = |pressed| egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        screen.frame(vec![
            egui::Event::Text("correo".into()),
            enter(true),
            enter(false),
        ]);
        screen.settle();
        assert_eq!(picked(&screen), ["correo"]);
        assert_eq!(screen.state.leaked, 0);
    });
}

#[test]
fn a_tag_half_typed_offers_the_ones_that_complete_it() {
    crate::mask::plain_mode(|| {
        let mut screen = opened(Window::new(sample()));
        let offered = |screen: &Screen<Window>| -> Vec<String> {
            screen
                .texts()
                .into_iter()
                .filter(|text| text.starts_with('#'))
                .map(str::to_string)
                .collect()
        };
        // Las de los equipos de la lista, también las heredadas.
        screen.write("ana #");
        assert_eq!(offered(&screen), ["#bbdd", "#producción", "#salto", "#web"]);
        screen.write("PRODU");
        assert_eq!(offered(&screen), ["#producción"]);
        // A medias no la lleva nadie; al pulsarla, los que la tienen.
        assert!(listed(&screen).is_empty());
        assert!(screen.sees("Nada coincide con lo escrito."));
        screen.click("#producción");
        assert!(screen.sees("ana #producción "));
        assert_eq!(listed(&screen), ["mostrador", "correo"]);
        // Y se sigue escribiendo a continuación.
        screen.write("correo");
        assert_eq!(listed(&screen), ["correo"]);
        screen.key(egui::Key::Enter);
        assert_eq!(picked(&screen), ["correo"]);
    });
}

#[test]
fn what_is_always_offered_stays_on_top() {
    crate::mask::plain_mode(|| {
        let mut screen = opened(Window::new(sample()));
        // Se ve aunque lo escrito no lo cumpla, pero Intro es para lo que sí.
        screen.write("correo");
        assert!(
            screen.rect_of("Todos los terminales").top() < screen.rect_of("correoClientes").top()
        );
        screen.key(egui::Key::Enter);
        assert_eq!(screen.state.picked.len(), 1);
        assert_ne!(screen.state.picked[0], Uuid::nil());
        // Sin coincidencias se dice, y sigue ahí.
        screen.click("Elige un equipo…");
        screen.write("zzz");
        assert!(screen.sees("Nada coincide con lo escrito."));
        screen.click("Todos los terminales");
        assert_eq!(screen.state.picked[1..], [Uuid::nil()]);
        // Escribiendo lo suyo también se marca.
        screen.click("Elige un equipo…");
        screen.write("todos");
        assert!(!screen.sees("Nada coincide con lo escrito."));
        screen.key(egui::Key::Enter);
        assert_eq!(screen.state.picked[2..], [Uuid::nil()]);
    });
}

#[test]
fn clicking_outside_closes_it_and_inside_does_not() {
    crate::mask::plain_mode(|| {
        let mut screen = opened(Window::new(sample()));
        screen.click(HINT);
        assert!(screen.sees(HINT));
        screen.click_at(egui::pos2(990.0, 790.0));
        assert!(!screen.sees(HINT));
        assert!(screen.state.picked.is_empty());
    });
}

#[test]
fn an_empty_list_says_so() {
    let mut screen = Screen::new((), |_, ui| {
        HostCombo::<_, Uuid>::new("vacío", 200.0, "Abrir")
            .empty("No hay equipos SSH en el árbol")
            .show(ui, Vec::new);
    });
    screen.click("Abrir");
    assert!(screen.sees("No hay equipos SSH en el árbol"));
    screen.write("algo");
    assert!(screen.sees("No hay equipos SSH en el árbol"));
    assert!(!screen.sees("Nada coincide"));
    screen.key(egui::Key::Enter);
    screen.key(egui::Key::Escape);
    assert!(!screen.sees("No hay equipos SSH en el árbol"));
}

/// Con miles de equipos, la lista se prepara una sola vez por apertura (y
/// nunca con el desplegable cerrado) y solo se pintan las filas a la vista.
#[test]
fn thousands_of_hosts_are_not_noticed() {
    crate::mask::plain_mode(|| {
        let mut tree = Tree::default();
        for f in 0..50 {
            let folder = tree.add_folder(None, &format!("Carpeta {f}"));
            defaults(&mut tree, folder).tags = vec![format!("grupo-{f}")];
            for i in 0..100 {
                let (name, address) = (
                    format!("equipo {:04}", f * 100 + i),
                    format!("10.0.{f}.{i}"),
                );
                tree.upsert_session(Some(folder), host(&name, "ana", &address, &["todos"]));
            }
        }
        let mut screen = Screen::new(Window::new(tree), Window::show);
        for _ in 0..30 {
            screen.frame(vec![]);
        }
        assert_eq!(screen.state.asked, 0);

        screen.click("Elige un equipo…");
        for _ in 0..30 {
            screen.frame(vec![]);
        }
        assert_eq!(screen.state.asked, 1);
        let painted = |screen: &Screen<Window>| {
            let rows = screen.texts();
            rows.iter().filter(|t| t.starts_with("equipo ")).count()
        };
        assert!((8..=14).contains(&painted(&screen)), "{}", painted(&screen));

        // Escribir no la vuelve a preparar.
        screen.write("#grupo-37 42 ana");
        assert_eq!(painted(&screen), 1);
        screen.key(egui::Key::Enter);
        assert_eq!(screen.state.asked, 1);
        assert_eq!(picked(&screen), ["equipo 3742"]);

        // Al abrirlo de nuevo, la lista empieza por el elegido.
        screen.click("Elige un equipo…");
        assert_eq!(screen.state.asked, 2);
        assert!(screen.sees("equipo 3742"), "{:?}", screen.texts());
        // Y las flechas la llevan con ellas.
        for _ in 0..20 {
            screen.key(egui::Key::ArrowDown);
        }
        assert!(screen.sees("equipo 3762"), "{:?}", screen.texts());
        assert!(!screen.sees("equipo 3742"));
        screen.key(egui::Key::Enter);
        assert_eq!(picked(&screen)[1..], ["equipo 3762"]);
    });
}

/// Ni crece solo ni se mueve al escribir, que es cuando se está mirando:
/// tampoco cerca del borde de abajo, donde se abre hacia arriba.
#[test]
fn the_field_stays_put_while_typing() {
    crate::mask::plain_mode(|| {
        for top in [20.0, 740.0] {
            let mut tree = sample();
            for n in 0..40 {
                let name = format!("otro {n}");
                tree.upsert_session(None, host(&name, "eva", "10.1.1.1", &[]));
            }
            let mut screen = opened(Window {
                top,
                ..Window::new(tree)
            });
            let at = |screen: &Screen<Window>, text: &str| screen.rect_of(text).left_top();
            let before = at(&screen, HINT);
            // Hasta dónde llega la lista.
            let end = before + egui::vec2(0.0, MAX_ROWS as f32 * 20.0);
            let covered = |screen: &Screen<Window>| {
                let layer = screen.ctx.layer_id_at(end);
                layer.is_some_and(|layer| layer.order == egui::Order::Foreground)
            };
            for _ in 0..30 {
                screen.frame(vec![]);
            }
            assert_eq!(at(&screen, HINT), before);
            assert!(covered(&screen));
            screen.write("mostrador");
            assert_eq!(at(&screen, "mostrador"), before, "con el botón en {top}");
            screen.write(" #");
            assert!(screen.sees("#web"));
            assert_eq!(at(&screen, "mostrador #"), before, "con el botón en {top}");
            // Y al borrar vuelve a caber la lista entera.
            for _ in 0.."mostrador #".len() {
                screen.key(egui::Key::Backspace);
            }
            assert_eq!(at(&screen, HINT), before, "con el botón en {top}");
            assert!(covered(&screen));
        }
    });
}

#[test]
fn folders_carry_the_tags_they_give() {
    let all = folders(&sample());
    let found = |text: &str| -> Vec<String> {
        let query = Query::parse(text);
        all.iter()
            .filter(|choice| query.finds(&choice.search))
            .map(|choice| choice.name.clone())
            .collect()
    };
    assert_eq!(found(""), ["📁 Clientes", "📁 Clientes / Acme"]);
    assert_eq!(found("acme"), ["📁 Clientes / Acme"]);
    assert_eq!(found("#web"), ["📁 Clientes / Acme"]);
    assert_eq!(found("#produccion"), ["📁 Clientes", "📁 Clientes / Acme"]);
}

/// Con el modo presentación, cada nombre sale tapado (y las etiquetas no
/// salen), pero se busca por los de verdad.
#[test]
fn names_are_hidden_while_presenting() {
    crate::mask::presenting(|| {
        let tree = sample();
        mask::learn_tree(&tree);
        let mut screen = opened(Window::new(tree));
        for name in [
            "tienda",
            "Acme",
            "Clientes",
            "despliegue",
            "192.168.7.5",
            "salto.example.org",
            "#",
        ] {
            let mut texts = screen.texts().into_iter().filter(|text| *text != HINT);
            assert!(!texts.any(|text| text.contains(name)), "{name}");
        }
        let rows = |screen: &Screen<Window>| {
            let texts = screen.texts();
            texts.iter().filter(|text| text.contains("equipo-")).count()
        };
        assert_eq!(rows(&screen), 6);
        screen.write("tienda");
        assert_eq!(rows(&screen), 1);
        screen.key(egui::Key::Enter);
        assert_eq!(picked(&screen), ["tienda"]);
        // Y ya elegido, con el desplegable cerrado.
        let (tree, id) = (&screen.state.tree, screen.state.current);
        for shown in [name(tree, id, has_ssh), label(tree, id, has_ssh)] {
            let shown = shown.expect("sigue en el árbol");
            assert!(shown.starts_with("equipo-"), "{shown}");
            assert!(!shown.contains("despliegue") && !shown.contains("192.168.7.5"));
        }
    });
}
