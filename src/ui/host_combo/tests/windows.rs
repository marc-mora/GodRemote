//! Las ventanas que eligen con el desplegable: qué ofrece cada una, qué dice
//! cuando lo elegido ya no está y que las teclas del desplegable no llegan a
//! ellas. (Las de las copias, los ficheros vigilados y los inventarios se
//! prueban en su propio módulo.)

use super::*;
use crate::cmd_history::{HistorySettings, HistoryStore, LOCAL_KEY};
use crate::triggers::{Scope, Trigger, TriggerSettings};
use crate::tunnel_manager::{SavedTunnel, TunnelStore};
use crate::ui::editor::jump_list_ui;
use crate::ui::folder_editor::{FolderEditor, FolderResult};
use crate::ui::history_view::{HistoryRequest, HistoryWindow, Hosts};
use crate::ui::triggers_view::TriggersWindow;
use crate::ui::tunnels_view::{TunnelView, TunnelsWindow};

fn folder(tree: &Tree, path: &str) -> Uuid {
    let folders = tree.folder_paths();
    let found = folders.iter().find(|(_, shown)| shown == path);
    found.expect("no está la carpeta").0
}

// --- Los saltos ------------------------------------------------------------

struct Jumps {
    tree: Tree,
    jumps: Vec<Uuid>,
    own: Option<Uuid>,
}

impl Jumps {
    fn screen(self) -> Screen<Self> {
        Screen::new(self, |state, ui| {
            jump_list_ui(ui, &state.tree, &mut state.jumps, state.own, "prueba");
        })
    }
}

#[test]
fn jumps_are_picked_among_the_other_ssh_hosts() {
    crate::mask::plain_mode(|| {
        let tree = sample();
        let mut screen = Jumps {
            jumps: vec![id_of(&tree, "bastión"), Uuid::new_v4()],
            own: Some(id_of(&tree, "correo")),
            tree: tree.clone(),
        }
        .screen();
        assert!(screen.sees("bastión (root@salto.example.org:2222)"));
        assert!(screen.sees("(sesión eliminada)"));

        // Ni él mismo, ni los que ya están, ni los que no tienen SSH.
        screen.click("➕ Añadir salto…");
        assert_eq!(rows(&screen, &tree), ["tienda", "mostrador", "ficheros"]);
        // Con la búsqueda del árbol, y al final de la lista.
        screen.write("#produccion despliegue");
        assert_eq!(rows(&screen, &tree), ["tienda"]);
        screen.key(egui::Key::Enter);
        assert_eq!(screen.state.jumps[2..], [id_of(&tree, "tienda")]);
        assert!(screen.sees("tienda (despliegue@192.168.7.5:22)"));
        screen.click("➕ Añadir salto…");
        assert_eq!(rows(&screen, &tree), ["mostrador", "ficheros"]);
    });
}

#[test]
fn without_more_hosts_to_jump_through_it_says_so() {
    let mut screen = Jumps {
        tree: Tree::default(),
        jumps: vec![],
        own: None,
    }
    .screen();
    screen.click("➕ Añadir salto…");
    assert!(screen.sees("No hay más sesiones SSH en el árbol"));
}

/// Tapados en la lista de saltos y en el desplegable, y se buscan por su
/// nombre de verdad.
#[test]
fn jumps_are_hidden_while_presenting() {
    crate::mask::presenting(|| {
        let tree = sample();
        mask::learn_tree(&tree);
        let mut screen = Jumps {
            jumps: vec![id_of(&tree, "bastión")],
            own: None,
            tree: tree.clone(),
        }
        .screen();
        screen.click("➕ Añadir salto…");
        for name in ["bastión", "salto.example.org", "tienda", "Clientes"] {
            assert!(!screen.sees(name), "{name}");
        }
        screen.write("tienda");
        screen.key(egui::Key::Enter);
        assert_eq!(screen.state.jumps[1..], [id_of(&tree, "tienda")]);
        assert!(!screen.sees("tienda"));
    });
}

// --- La ficha de una carpeta -----------------------------------------------

struct FolderForm {
    editor: FolderEditor,
    tree: Tree,
    saved: usize,
    cancelled: usize,
}

/// La ficha de una carpeta toma por «Guardar» un Intro que no sea de ningún
/// campo.
#[test]
fn choosing_a_jump_does_not_save_the_folder() {
    crate::mask::plain_mode(|| {
        let mut tree = sample();
        let (clients, acme) = (folder(&tree, "Clientes"), folder(&tree, "Clientes / Acme"));
        defaults(&mut tree, acme).jumps = Some(vec![]);
        let Some(Node::Folder(edited)) = tree.find(acme) else {
            panic!("no es una carpeta");
        };
        let form = FolderForm {
            editor: FolderEditor::edit(edited, Some(clients)),
            tree: tree.clone(),
            saved: 0,
            cancelled: 0,
        };
        let mut screen = Screen::new(form, |form, ui| {
            match form.editor.show(ui.ctx(), &mut form.tree, &mut None) {
                FolderResult::Open => {}
                FolderResult::Saved(_) => form.saved += 1,
                FolderResult::Cancelled => form.cancelled += 1,
            }
        });
        // Aunque se tenga pulsado un buen rato.
        screen.click("➕ Añadir salto…");
        screen.write("bastion");
        screen.press(egui::Key::Enter, true, false);
        for _ in 0..30 {
            screen.press(egui::Key::Enter, true, true);
        }
        screen.press(egui::Key::Enter, false, false);
        screen.settle();
        assert!(screen.sees("bastión (root@salto.example.org:2222)"));
        assert!(!screen.sees(HINT));
        assert_eq!((screen.state.saved, screen.state.cancelled), (0, 0));
        // Ni al completar una etiqueta con el tabulador.
        screen.click("➕ Añadir salto…");
        screen.write("#produ");
        screen.key(egui::Key::Tab);
        screen.key(egui::Key::Enter);
        assert!(screen.sees("#producción "));
        assert_eq!(rows(&screen, &tree), ["tienda", "mostrador", "correo"]);
        screen.key(egui::Key::Escape);
        assert_eq!((screen.state.saved, screen.state.cancelled), (0, 0));
        // Ni sin nada que elegir, ni al cerrarlo con Escape.
        screen.click("➕ Añadir salto…");
        screen.write("zzz");
        screen.key(egui::Key::Enter);
        screen.key(egui::Key::Escape);
        assert!(!screen.sees("Nada coincide"));
        assert!(screen.sees("Editar carpeta"));
        assert_eq!((screen.state.saved, screen.state.cancelled), (0, 0));

        // Sin nada con el foco sigue siendo «Guardar».
        screen.click("Editar carpeta");
        screen.key(egui::Key::Enter);
        assert!(screen.state.saved > 0);
        let Some(Node::Folder(saved)) = screen.state.tree.find(acme) else {
            panic!("no es una carpeta");
        };
        assert_eq!(saved.defaults.jumps, Some(vec![id_of(&tree, "bastión")]));
    });
}

// --- El historial ----------------------------------------------------------

struct History {
    window: HistoryWindow,
    store: HistoryStore,
    settings: HistorySettings,
    tree: Tree,
    active: Option<String>,
    sent: Vec<String>,
    closed: usize,
}

impl History {
    fn show(&mut self, ui: &mut egui::Ui) {
        let hosts = Hosts {
            tree: &self.tree,
            active: self.active.as_deref(),
        };
        let (store, settings) = (&mut self.store, &mut self.settings);
        let (open, _, request) =
            self.window
                .show(ui.ctx(), store, settings, &hosts, Some("terminal"));
        self.closed += usize::from(!open);
        match request {
            HistoryRequest::None => {}
            HistoryRequest::Type(command) | HistoryRequest::Run(command) => self.sent.push(command),
        }
    }
}

#[test]
fn the_history_lists_who_has_one_and_keys_stay_in_the_list() {
    crate::mask::plain_mode(|| {
        let tree = sample();
        let key = |name: &str| id_of(&tree, name).to_string();
        let mut store = HistoryStore::default();
        for (host, name, command) in [
            (key("bastión"), "bastión", "uptime"),
            (Uuid::new_v4().to_string(), "viejo", "ls"),
            (LOCAL_KEY.to_string(), "Terminales locales", "make"),
            (key("tienda"), "tienda", "systemctl status tienda"),
        ] {
            store.record(&host, name, command, 0, 100);
        }
        let history = History {
            window: HistoryWindow::new(key("correo")),
            store,
            settings: HistorySettings::default(),
            tree: tree.clone(),
            active: Some(key("mostrador")),
            sent: vec![],
            closed: 0,
        };
        let mut screen = Screen::new(history, History::show);
        // Primero los terminales locales, luego los del árbol en su orden
        // (con el de la pestaña activa, que aún no tiene) y al final los que
        // ya no están en él.
        screen.click("(sin historial)");
        assert_eq!(rows(&screen, &tree), ["tienda", "mostrador", "bastión"]);
        let top = |text: &str| screen.rect_of(text).top();
        assert!(top("Terminales locales") < top("tiendaClientes"));
        assert!(top("bastiónroot@") < top("viejo (eliminado)"));

        // Intro elige el equipo; la orden que hay debajo no se envía.
        screen.write("#web desp");
        screen.key(egui::Key::Enter);
        assert!(screen.sees("Clientes / Acme / tienda"));
        assert!(screen.sees("systemctl status tienda"));
        assert!(screen.state.sent.is_empty());
        // Con Escape se cierra el desplegable, y no la ventana.
        screen.click("Clientes / Acme / tienda");
        assert!(screen.sees(HINT));
        screen.key(egui::Key::Escape);
        assert!(!screen.sees(HINT));
        assert_eq!(screen.state.closed, 0);

        screen.click("Clientes / Acme / tienda");
        screen.write("locales");
        screen.key(egui::Key::Enter);
        assert!(screen.sees("make"));
        screen.click("Terminales locales");
        screen.write("eliminado");
        screen.key(egui::Key::Enter);
        assert!(screen.sees("viejo (eliminado)") && screen.sees("ls"));
        assert!(screen.state.sent.is_empty() && screen.state.closed == 0);
        // Elegido el equipo se sigue en su buscador: ahí Intro sí la envía.
        screen.key(egui::Key::Enter);
        assert_eq!(screen.state.sent, ["ls"]);
    });
}

// --- Los túneles -----------------------------------------------------------

#[test]
fn a_tunnel_says_if_its_host_is_gone() {
    crate::mask::plain_mode(|| {
        let mut store = TunnelStore::default();
        store.tunnels.push(SavedTunnel {
            session: Some(Uuid::new_v4()),
            ..Default::default()
        });
        let window = TunnelsWindow::new(&store);
        let state = (window, store, Tree::default());
        let mut screen = Screen::new(state, |(window, store, tree), ui| {
            window.show(ui.ctx(), store, tree, &Default::default(), &[]);
        });
        screen.click("(el equipo ya no existe)");
        assert!(screen.sees("No hay equipos SSH guardados"));
        screen.key(egui::Key::Escape);

        let tree = sample();
        screen.state.2 = tree.clone();
        screen.click("(el equipo ya no existe)");
        let all = ["tienda", "mostrador", "correo", "bastión", "ficheros"];
        assert_eq!(rows(&screen, &tree), all);
        screen.write("#produccion correo");
        screen.key(egui::Key::Enter);
        assert!(screen.sees("correo (ana@correo.example.org:22)"));
        // Al quitar el equipo del árbol, lo vuelve a decir.
        screen.state.2 = Tree::default();
        screen.settle();
        assert!(screen.sees("(el equipo ya no existe)"));
        screen.click("➕ Nuevo túnel");
        assert!(screen.sees("Elige un equipo…"));
    });
}

/// El error de un túnel, por larga que sea la ruta que lleve, no se sale de su
/// columna.
#[test]
fn a_long_tunnel_error_stays_in_its_column() {
    use crate::tunnel_manager::RunState;

    let mut store = TunnelStore::default();
    store.tunnels.push(SavedTunnel::default());
    let path = "/home/ana/proyectos/servidores/claves/2026/diciembre/tienda-de-la-esquina-ed25519";
    let view = TunnelView {
        state: RunState::Failed(format!("El servidor rechazó la clave {path}")),
        retry: None,
    };
    let states = std::collections::HashMap::from([(store.tunnels[0].id, view)]);
    let window = TunnelsWindow::new(&store);
    let mut screen = Screen::new((window, store), move |(window, store), ui| {
        window.show(ui.ctx(), store, &Tree::default(), &states, &[]);
    });
    screen.settle();
    let error = screen.rect_of("El servidor rechazó la clave");
    let column = screen.rect_of("Nombre").left();
    assert!(error.left() > column, "{error:?} {column}");
    assert!(error.right() < column + 490.0, "{error:?} {column}");
}

// --- Los disparadores ------------------------------------------------------

#[test]
fn a_trigger_can_watch_every_terminal_a_folder_or_a_host() {
    crate::mask::plain_mode(|| {
        let tree = sample();
        let rule = |pattern: &str, scope| Trigger {
            pattern: pattern.into(),
            scope,
            ..Default::default()
        };
        let settings = TriggerSettings {
            rules: vec![
                rule("primera", Scope::All),
                rule("segunda", Scope::Folder(Uuid::new_v4())),
                rule("tercera", Scope::Session(Uuid::new_v4())),
            ],
            ..Default::default()
        };
        let window = TriggersWindow::new(&settings);
        let state = (window, settings, tree.clone());
        let mut screen = Screen::new(state, |(window, settings, tree), ui| {
            window.show(ui.ctx(), settings, tree);
        });
        screen.click("segunda");
        assert!(screen.sees("(carpeta eliminada)"));
        screen.click("tercera");
        assert!(screen.sees("(equipo eliminado)"));

        // Una carpeta, por la etiqueta que da a sus equipos: va antes que
        // ellos.
        screen.click("(equipo eliminado)");
        screen.write("#web");
        assert!(screen.sees("📁 Clientes / Acme"));
        assert_eq!(rows(&screen, &tree), ["tienda", "mostrador"]);
        screen.key(egui::Key::Enter);
        screen.click("Guardar");
        let acme = folder(&tree, "Clientes / Acme");
        assert_eq!(screen.state.1.rules[2].scope, Scope::Folder(acme));
        // Un equipo de cualquier protocolo.
        screen.click("📁 Clientes / Acme");
        screen.write("escritorio");
        screen.key(egui::Key::Enter);
        screen.click("Guardar");
        let desktop = Scope::Session(id_of(&tree, "escritorio"));
        assert_eq!(screen.state.1.rules[2].scope, desktop);
        // Y todos, que está a la vista se busque lo que se busque.
        screen.click("escritorio");
        screen.write("correo");
        screen.click("Todos los terminales");
        screen.click("Guardar");
        assert_eq!(screen.state.1.rules[2].scope, Scope::All);
    });
}

#[test]
fn what_a_trigger_watches_is_hidden_while_presenting() {
    crate::mask::presenting(|| {
        let tree = sample();
        mask::learn_tree(&tree);
        let settings = TriggerSettings {
            rules: vec![Trigger {
                pattern: "algo".into(),
                scope: Scope::Folder(folder(&tree, "Clientes / Acme")),
                ..Default::default()
            }],
            ..Default::default()
        };
        let window = TriggersWindow::new(&settings);
        let state = (window, settings, tree);
        let mut screen = Screen::new(state, |(window, settings, tree), ui| {
            window.show(ui.ctx(), settings, tree);
        });
        let closed = screen.texts().into_iter().find(|text| text.contains("📁"));
        let closed = closed.expect("se ve la carpeta").to_string();
        assert!(!closed.contains("Acme"), "{closed}");
        screen.click(&closed);
        screen.write("acme");
        for name in ["Acme", "tienda", "mostrador", "despliegue"] {
            assert!(!screen.sees(name), "{name}");
        }
        assert!(screen.sees("equipo-"));
    });
}
