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
    /// Se está escribiendo en la ficha de un equipo, que es una ventana.
    form: Option<String>,
    /// Su campo acaba de salir y pide el teclado.
    form_asks: bool,
    viewport: ViewportId,
    /// Lo que falta para el fotograma siguiente si no pasa nada.
    next: Duration,
}

impl Window {
    fn new(asks: Vec<Ask>) -> Self {
        let ctx = Context::default();
        watch(&ctx);
        let mut window = Self {
            ctx,
            asks,
            seen: vec![],
            answers: vec![],
            terminal_asks: false,
            form: None,
            form_asks: false,
            viewport: ViewportId::ROOT,
            next: Duration::ZERO,
        };
        window.settle();
        window
    }

    /// Con la ficha de un equipo abierta y el teclado en ella.
    fn with_form(text: &str) -> Self {
        let mut window = Self::new(vec![]);
        window.form = Some(String::new());
        window.settle();
        let form = Id::unique("form");
        window.ctx.memory_mut(|m| m.request_focus(form));
        window.write(text);
        assert_eq!(window.form.as_deref(), Some(text));
        window
    }

    /// Pasa un segundo largo sin que se toque nada.
    fn rest(&mut self) {
        for _ in 0..70 {
            self.frame(vec![]);
        }
    }

    /// Pulsa y suelta el ratón.
    fn click(&mut self, pos: egui::Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.settle();
    }

    fn click_terminal(&mut self) {
        self.click(egui::pos2(2.0, 2.0));
    }

    fn terminal_has_keyboard(&self) -> bool {
        self.ctx.memory(|m| m.has_focus(Id::unique("terminal")))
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
        let (form, terminal_asks) = (&mut self.form, &mut self.terminal_asks);
        let form_asks = &mut self.form_asks;
        let mut output = self.ctx.run_ui(input, |ui| {
            seen.clear();
            let ctx = ui.ctx().clone();
            let place = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(80.0, 20.0));
            let terminal = ui.interact(place, Id::unique("terminal"), egui::Sense::click());
            if std::mem::take(terminal_asks) || terminal.clicked() {
                terminal.request_focus();
            }
            if let Some(text) = form {
                let window = egui::Window::new("ficha").id(Id::unique("ficha"));
                window.collapsible(false).show(&ctx, |ui| {
                    let field = ui.add(egui::TextEdit::singleline(text).id(Id::unique("form")));
                    ask_keyboard(ui, &field, form_asks);
                });
            }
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
                if answer.is_some() && ask.alone && !give_back(&ctx) {
                    *terminal_asks = true;
                }
                answer.is_none()
            });
        });
        output.textures_delta.clear();
        self.next = output.viewport_output[&self.viewport].repaint_delay;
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
    w.rest();
    assert_eq!(w.seen, ["huella"]);
    w.write("más");
    assert_eq!((&w.seen[..], w.value("huella")), (&["huella"][..], "más"));
    // Con Intro ya se ha acabado: no hay que esperar.
    let mut w = writing(true);
    w.key(Key::Enter);
    assert_eq!(w.seen, ["huella"]);
    assert!(w.answers.is_empty(), "ese Intro no era para ella");
    // Con Tab, no: detrás viene la contraseña, en el campo siguiente.
    for key in [Key::Tab, Key::Escape] {
        let mut w = writing(true);
        w.key(key);
        assert!(w.seen.is_empty(), "{key:?}");
        w.rest();
        assert_eq!(w.seen, ["huella"]);
    }
    // Y borrar o pegar es escribir.
    let backspace = Event::Key {
        key: Key::Backspace,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    for event in [backspace, Event::Paste("clave".into())] {
        let mut w = writing(true);
        for _ in 0..50 {
            w.frame(vec![]);
        }
        w.frame(vec![event]);
        for _ in 0..50 {
            w.frame(vec![]);
        }
        assert!(w.seen.is_empty());
        w.rest();
        assert_eq!(w.seen, ["huella"]);
    }
    // La que se acaba de pedir no espera.
    assert_eq!(writing(false).seen, ["salir"]);
}

/// Un método de entrada que no para de mandar avisos vacíos no es alguien
/// escribiendo.
#[test]
fn empty_input_method_events_are_not_typing() {
    let empty = || {
        Event::Ime(ImeEvent::Preedit {
            text: String::new(),
            active_range_chars: None,
        })
    };
    let mut w = Window::new(vec![]);
    w.write("a");
    w.asks.push(Ask::alone("huella"));
    for _ in 0..70 {
        w.frame(vec![empty()]);
    }
    assert_eq!(w.seen, ["huella"]);
}

/// Se contesta una pregunta que ha salido con la ficha de un equipo a medias: lo
/// que falta es para la ficha, y no para el terminal de detrás.
#[test]
fn after_answering_one_goes_on_writing_where_one_was() {
    let mut w = Window::with_form("media cla");
    w.asks = vec![Ask::alone("una"), Ask::alone("otra")];
    w.rest();
    for name in ["una", "otra"] {
        assert_eq!(w.seen, [name]);
        w.write("suya");
        w.key(Key::Enter);
        assert_eq!(w.answers.last(), Some(&(name, Some("suya".into()))));
    }
    w.write("ve");
    assert_eq!(w.form.as_deref(), Some("media clave"));
    // Sin ficha (o si se ha cerrado mientras tanto), al terminal.
    w.asks.push(Ask::alone("clave"));
    w.rest();
    w.form = None;
    w.settle();
    w.key(Key::Enter);
    assert!(w.terminal_has_keyboard());
}

/// La pregunta en la que se escribía se quita sola (se ha agotado el plazo): lo
/// que falta de la contraseña no es para la siguiente, ni para lo de detrás.
#[test]
fn one_that_goes_by_itself_takes_the_rest_of_the_password_with_it() {
    let mut w = Window::with_form("ficha");
    w.asks = vec![Ask::alone("una"), Ask::alone("otra")];
    w.rest();
    w.write("cla");
    w.asks.remove(0);
    w.write("ve");
    assert!(w.seen.is_empty());
    w.rest();
    assert_eq!((&w.seen[..], w.value("otra")), (&["otra"][..], ""));
    assert_eq!(w.form.as_deref(), Some("ficha"));
}

/// Un campo que sale debajo de la pregunta tiene el teclado cuando ella se va,
/// pero tampoco se lleva lo que falta de la contraseña.
#[test]
fn a_field_that_comes_up_behind_waits_for_the_keyboard() {
    for answered in [true, false] {
        let mut w = Window::new(vec![Ask::alone("una")]);
        (w.form, w.form_asks) = (Some(String::new()), true);
        w.write("cla");
        assert_eq!((w.value("una"), w.form.as_deref()), ("cla", Some("")));
        if answered {
            w.key(Key::Enter);
            w.settle();
        } else {
            w.asks.clear();
            w.write("ve secreta");
            while w.form_asks {
                assert!(w.next <= LOOK_EVERY);
                w.frame(vec![]);
            }
            // (Y se ve que lo tiene, aunque no se toque nada.)
            assert_eq!(w.next, Duration::ZERO);
            w.settle();
        }
        w.write("web");
        assert_eq!(w.form.as_deref(), Some("web"), "{answered}");
    }
}

/// Sale un campo (el buscador de Bitwarden, cuando `bw` contesta) y mientras
/// tanto se ha ido al terminal: ni una letra es para él, ni la orden ni la
/// contraseña que pide después. Lo tiene al volver a su ventana.
#[test]
fn a_field_that_comes_up_does_not_take_what_is_typed_elsewhere() {
    // (Sale nada más pulsar, a media orden, tras el Intro o con la pregunta.)
    for comes in 0..4 {
        for clicked in [true, false] {
            let mut w = Window::new(vec![]);
            leave_for_window(&w.ctx);
            // (O lo ha cogido él solo, y se le ha escrito algo.)
            if clicked {
                w.click_terminal();
            } else {
                w.terminal_asks = true;
                w.settle();
                w.write("s");
            }
            for (step, text) in ["su", "do su", "\n", "clave"].into_iter().enumerate() {
                if step == comes {
                    (w.form, w.form_asks) = (Some(String::new()), true);
                }
                match text {
                    "\n" => w.key(Key::Enter),
                    _ => w.write(text),
                }
                if step == 2 {
                    w.rest();
                }
            }
            w.rest();
            assert_eq!(w.form.as_deref(), Some(""), "{comes} {clicked}");
            assert!(w.terminal_has_keyboard(), "{comes} {clicked}");
            let window = w.ctx.memory(|m| m.area_rect(Id::unique("ficha"))).unwrap();
            w.click(window.left_top() + egui::vec2(12.0, 8.0));
            w.write("web");
            assert_eq!(w.form.as_deref(), Some("web"), "{comes} {clicked}");
        }
    }
}

/// Un terminal que coge el teclado él solo, sin que nadie lo haya tocado, no se
/// lo quita al campo que sale.
#[test]
fn a_field_that_comes_up_takes_it_from_who_was_not_being_used() {
    let mut w = Window::new(vec![]);
    leave_for_window(&w.ctx);
    w.terminal_asks = true;
    w.settle();
    assert!(w.terminal_has_keyboard());
    (w.form, w.form_asks) = (Some(String::new()), true);
    w.frame(vec![]);
    w.write("web");
    assert_eq!(w.form.as_deref(), Some("web"));
}

/// Quien abre una ventana y escribe es para ella: también con la barra
/// espaciadora, que deja el teclado en el botón, y sin esperar a que salga.
#[test]
fn what_is_typed_after_opening_a_window_is_for_its_field() {
    for early in ["", "ser"] {
        let mut w = Window::new(vec![]);
        w.terminal_asks = true;
        w.settle();
        // (Hace del botón.)
        w.write(" ");
        leave_for_window(&w.ctx);
        w.write(early);
        (w.form, w.form_asks) = (Some(String::new()), true);
        w.frame(vec![]);
        w.write("vidor");
        assert_eq!(w.form.as_deref(), Some("vidor"));
    }
}

/// La pregunta en la que se escribía se va sola justo antes de que salga: lo que
/// falta de la contraseña no es para él.
#[test]
fn a_field_that_comes_up_after_a_question_does_not_take_the_rest() {
    let mut w = Window::new(vec![Ask::alone("una")]);
    w.write("cla");
    w.asks.clear();
    w.write("ve se");
    (w.form, w.form_asks) = (Some(String::new()), true);
    w.write("creta");
    assert_eq!(w.form.as_deref(), Some(""));
    w.rest();
    w.write("web");
    assert_eq!(w.form.as_deref(), Some("web"));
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
    w.click_terminal();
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
