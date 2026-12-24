use egui::{Event, Key, Modifiers, ViewportId};

use super::*;

/// Una pregunta que pide una contraseña, como las de las conexiones.
struct Ask {
    name: &'static str,
    /// Sale sola: espera su turno. Si no, la acaba de pedir el usuario.
    alone: bool,
    value: String,
    focused: bool,
}

impl Ask {
    fn alone(name: &'static str) -> Self {
        Self {
            name,
            alone: true,
            value: String::new(),
            focused: false,
        }
    }

    fn asked_for(name: &'static str) -> Self {
        Self {
            alone: false,
            ..Self::alone(name)
        }
    }
}

/// Las preguntas que hay, en el orden en que se pintan, y lo que se ha
/// contestado a cada una (`None`, cancelar).
struct Window {
    ctx: Context,
    asks: Vec<Ask>,
    /// Las que han salido en el último fotograma.
    seen: Vec<&'static str>,
    answers: Vec<(&'static str, Option<String>)>,
    /// Lo de detrás (un terminal) pide el teclado en cuanto se pinta.
    terminal_asks: bool,
    viewport: ViewportId,
}

impl Window {
    fn new(asks: Vec<Ask>) -> Self {
        let mut window = Self {
            ctx: Context::default(),
            asks,
            seen: vec![],
            answers: vec![],
            terminal_asks: false,
            viewport: ViewportId::ROOT,
        };
        window.settle();
        window
    }

    fn frame(&mut self, events: Vec<Event>) {
        let input = egui::RawInput {
            events,
            focused: true,
            viewport_id: self.viewport,
            viewports: [ViewportId::ROOT, self.viewport]
                .map(|id| (id, Default::default()))
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let (asks, seen, answers) = (&mut self.asks, &mut self.seen, &mut self.answers);
        let terminal_asks = std::mem::take(&mut self.terminal_asks);
        let mut output = self.ctx.run_ui(input, |ui| {
            seen.clear();
            let terminal = ui.button("terminal");
            if terminal_asks {
                terminal.request_focus();
            }
            let ctx = ui.ctx().clone();
            asks.retain_mut(|ask| {
                let id = Id::unique(ask.name);
                if ask.alone && !turn(&ctx, id) {
                    return true;
                }
                seen.push(ask.name);
                let modal = egui::Modal::new(id).show(&ctx, |ui| {
                    hold(ui);
                    let field = ui.add(egui::TextEdit::singleline(&mut ask.value).password(true));
                    if !ask.focused {
                        field.request_focus();
                        ask.focused = true;
                    }
                    let cancel = ui.button("Cancelar").clicked();
                    if pressed(ui, Key::Enter) {
                        Some(Some(ask.value.clone()))
                    } else if cancel || pressed(ui, Key::Escape) {
                        Some(None)
                    } else {
                        None
                    }
                });
                let answer = modal.inner;
                answers.extend(answer.clone().map(|answer| (ask.name, answer)));
                answer.is_none()
            });
        });
        output.textures_delta.clear();
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(vec![]);
        }
    }

    fn write(&mut self, text: &str) {
        for letter in text.chars() {
            self.frame(vec![Event::Text(letter.into())]);
        }
    }

    fn down(&mut self, key: Key, pressed: bool) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
    }

    fn key(&mut self, key: Key) {
        self.down(key, true);
        self.down(key, false);
        self.settle();
    }

    fn value(&self, name: &str) -> &str {
        &self.asks.iter().find(|ask| ask.name == name).unwrap().value
    }
}

/// Llega otra pregunta con una contraseña a medio escribir: espera, y cada
/// tecla y cada Intro son de una sola.
#[test]
fn a_question_that_comes_up_alone_waits_for_the_one_in_sight() {
    // (La que llega se pinta antes, después o las dos a la vez.)
    for (first, later) in [(0, 1), (1, 0)] {
        let mut w = Window::new(vec![Ask::alone("una")]);
        w.write("cla");
        w.asks.insert(later, Ask::alone("otra"));
        w.write("ve");
        w.settle();
        assert_eq!(w.seen, ["una"]);
        assert_eq!((w.value("una"), w.value("otra")), ("clave", ""));
        assert_eq!(w.asks[first].name, "una");
        w.key(Key::Enter);
        assert_eq!(w.answers, [("una", Some("clave".into()))]);
        assert_eq!(w.seen, ["otra"]);
        w.write("suya");
        w.key(Key::Enter);
        assert_eq!(w.answers[1..], [("otra", Some("suya".into()))]);
        assert!(w.seen.is_empty());
    }
}

/// Se está escribiendo en otro sitio que no es una pregunta: la que sale sola
/// espera a que se acabe, y no se queda con media contraseña.
#[test]
fn a_question_does_not_cut_what_is_being_typed() {
    let writing = |alone: bool| {
        let mut w = Window::new(vec![]);
        watch_typing(&w.ctx);
        w.write("cla");
        w.asks.push(match alone {
            true => Ask::alone("huella"),
            false => Ask::asked_for("salir"),
        });
        w.write("ve");
        w
    };
    let mut w = writing(true);
    assert!(w.seen.is_empty());
    // Al parar un segundo, sale, y ya no se va aunque se siga tecleando.
    for _ in 0..70 {
        w.frame(vec![]);
    }
    assert_eq!(w.seen, ["huella"]);
    w.write("más");
    assert_eq!((&w.seen[..], w.value("huella")), (&["huella"][..], "más"));
    // Con Intro ya se ha acabado: no hay que esperar.
    let mut w = writing(true);
    w.key(Key::Enter);
    assert_eq!(w.seen, ["huella"]);
    assert!(w.answers.is_empty(), "ese Intro no era para ella");
    // La que se acaba de pedir no espera.
    assert_eq!(writing(false).seen, ["salir"]);
}

/// Dos que salen en el mismo fotograma: una, y luego la otra.
#[test]
fn two_at_once_come_out_one_by_one() {
    let mut w = Window::new(vec![Ask::alone("una"), Ask::alone("otra")]);
    assert_eq!(w.seen, ["una"]);
    w.key(Key::Escape);
    assert_eq!(w.answers, [("una", None)]);
    assert_eq!(w.seen, ["otra"]);
    // Y si la de delante desaparece sin contestar (se cortó), también.
    let mut w = Window::new(vec![Ask::alone("una"), Ask::alone("otra")]);
    w.asks.remove(0);
    w.settle();
    assert_eq!(w.seen, ["otra"]);
}

/// La que se acaba de pedir sale encima. Escape es solo suyo, y al irse la de
/// debajo sigue donde estaba.
#[test]
fn one_asked_for_covers_the_other_and_gives_the_keyboard_back() {
    for place in [0, 1] {
        let mut w = Window::new(vec![Ask::alone("clave")]);
        w.write("a medi");
        w.asks.insert(place, Ask::asked_for("salir"));
        w.settle();
        assert_eq!(w.seen.len(), 2);
        w.write("x");
        assert_eq!((w.value("clave"), w.value("salir")), ("a medi", "x"));
        w.key(Key::Escape);
        assert_eq!(w.answers, [("salir", None)]);
        w.write("as");
        assert_eq!(w.value("clave"), "a medias");
        w.key(Key::Enter);
        assert_eq!(w.answers[1..], [("clave", Some("a medias".into()))]);
    }
}

/// Un Intro que se queda apretado contesta a una, no a las que vienen detrás.
#[test]
fn a_key_held_down_answers_only_one() {
    let mut w = Window::new(vec![Ask::alone("una"), Ask::alone("otra")]);
    w.write("clave");
    for _ in 0..30 {
        w.down(Key::Enter, true);
    }
    assert_eq!(w.answers.len(), 1);
    assert_eq!(w.seen, ["otra"]);
    w.down(Key::Enter, false);
    w.key(Key::Enter);
    assert_eq!(w.answers.len(), 2);
}

/// Cada ventana tiene su teclado: la pregunta de una no espera a la de otra.
#[test]
fn every_window_has_its_own_turn() {
    let mut w = Window::new(vec![Ask::alone("una")]);
    assert_eq!(w.seen, ["una"]);
    w.viewport = ViewportId::from_hash_of("suelta");
    w.asks[0].name = "otra";
    w.frame(vec![]);
    assert_eq!(w.seen, ["otra"]);
}

/// Un terminal que conecta detrás pide el teclado: no se pierde ni una letra de
/// la contraseña. Tampoco si se pulsa fuera, y con Tab se da la vuelta.
#[test]
fn nothing_behind_takes_the_keyboard() {
    let mut w = Window::new(vec![Ask::alone("clave")]);
    w.write("cla");
    w.terminal_asks = true;
    w.write("ve");
    assert_eq!(w.value("clave"), "clave");
    let press = |pressed| Event::PointerButton {
        pos: egui::pos2(2.0, 2.0),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    w.frame(vec![Event::PointerMoved(egui::pos2(2.0, 2.0)), press(true)]);
    w.frame(vec![press(false)]);
    w.settle();
    w.write("1");
    assert_eq!(w.value("clave"), "clave1");
    // Al botón, y de él otra vez al campo.
    w.key(Key::Tab);
    w.write("x");
    assert_eq!(w.value("clave"), "clave1");
    w.key(Key::Tab);
    w.write("2");
    assert_eq!(w.value("clave"), "clave12");
}

// --- Lo que no es una pregunta y mira las teclas -----------------------------

/// Pulsa `key` en una ventana que no es una pregunta (`show`, que la pinta), con
/// una pregunta encima o sin ella, y da lo que contesta.
pub(in crate::ui) fn press<T>(key: Key, question: bool, mut show: impl FnMut(&Context) -> T) -> T {
    let ctx = Context::default();
    let mut frame = |events: Vec<Event>| {
        let input = egui::RawInput {
            events,
            focused: true,
            ..Default::default()
        };
        let mut answer = None;
        let mut output = ctx.run_ui(input, |ui| {
            answer = Some(show(ui.ctx()));
            if question {
                let modal = egui::Modal::new(Id::unique("question"));
                modal.show(ui.ctx(), |ui| ui.label("¿Seguir?"));
            }
        });
        output.textures_delta.clear();
        answer.unwrap()
    };
    for _ in 0..4 {
        frame(vec![]);
    }
    frame(vec![Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }])
}

/// La ficha de una carpeta se guarda con el Intro que no sea de ningún campo:
/// tampoco lo es el de la pregunta que tenga encima.
#[test]
fn enter_on_a_question_does_not_save_the_folder_behind() {
    use crate::model::{Node, Tree};
    use crate::ui::folder_editor::{FolderEditor, FolderResult};
    let saves = |question| {
        let mut tree = Tree::default();
        let id = tree.add_folder(None, "Clientes");
        let Some(Node::Folder(folder)) = tree.find(id) else {
            panic!("no es una carpeta");
        };
        let mut editor = FolderEditor::edit(folder, None);
        let result = press(Key::Enter, question, |ctx| {
            editor.show(ctx, &mut tree, &mut None)
        });
        matches!(result, FolderResult::Saved(_))
    };
    assert!(saves(false));
    assert!(!saves(true));
}
