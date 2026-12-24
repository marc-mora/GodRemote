use super::*;
use crate::changed_key::Shown;

const SAVED: &str = "SHA256:abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQ";
const RECEIVED: &str = "SHA256:QPONMLKJIHGFEDCBAzyxwvutsrqponmlkjihgfedcba";

fn change() -> Change {
    let shown = |fingerprint: &str| Shown {
        kind: "ssh-ed25519".into(),
        fingerprint: fingerprint.into(),
    };
    Change {
        host: "192.0.2.77".into(),
        port: 2222,
        name: "servidor-secreto".into(),
        hop: false,
        certificate: false,
        saved: vec![shown(SAVED)],
        received: shown(RECEIVED),
    }
}

/// Pinta la pregunta de verdad con egui, lee los textos que quedan en pantalla
/// y usa el teclado y el ratón.
struct Harness {
    ctx: egui::Context,
    question: Question,
    answer: oneshot::Receiver<bool>,
    window: egui::Vec2,
    /// En cuál de las ventanas de la aplicación sale.
    viewport: egui::ViewportId,
    /// Cada texto y lo que ocupa. Los que no se ven enteros, porque hay que
    /// desplazarse hasta ellos, van aparte.
    texts: Vec<(String, egui::Rect)>,
    hidden: Vec<String>,
    time: f64,
    /// Ya se ha contestado (la ventana se cierra).
    done: bool,
}

impl Harness {
    /// La pregunta, ya leída.
    fn new(change: Change) -> Self {
        let mut h = Self::just_shown(change);
        h.wait(PAUSE);
        h
    }

    /// La pregunta, que acaba de salir.
    fn just_shown(change: Change) -> Self {
        Self::in_a_window(change, egui::vec2(1000.0, 700.0))
    }

    fn in_a_window(change: Change, window: egui::Vec2) -> Self {
        let (reply, answer) = oneshot::channel();
        let mut h = Self {
            ctx: egui::Context::default(),
            question: Question::new(change, reply),
            answer,
            window,
            viewport: egui::ViewportId::ROOT,
            texts: vec![],
            hidden: vec![],
            time: 0.0,
            done: false,
        };
        h.settle();
        h
    }

    fn frame_with(&mut self, events: Vec<Event>) {
        if self.done {
            return;
        }
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.window)),
            time: Some(self.time),
            events,
            viewport_id: self.viewport,
            viewports: [(self.viewport, Default::default())].into_iter().collect(),
            ..Default::default()
        };
        let (question, done) = (&mut self.question, &mut self.done);
        let mut output = self.ctx.run_ui(input, |ui| {
            // (egui puede repetir el fotograma: contestada, no se vuelve.)
            let id = egui::Id::unique("changed_key");
            *done = *done || question.show(ui.ctx(), id, |_| ()).is_some();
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
        self.hidden.clear();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, self.window);
        for clipped in &output.shapes {
            let mut texts = vec![];
            collect(&clipped.shape, &mut texts);
            for (text, rect) in texts {
                // (Con un punto de margen, por los redondeos.)
                if clipped
                    .clip_rect
                    .intersect(screen)
                    .expand(1.0)
                    .contains_rect(rect)
                {
                    self.texts.push((text, rect));
                } else {
                    self.hidden.push(text);
                }
            }
        }
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame_with(vec![]);
        }
    }

    /// Pasa un rato sin tocar nada.
    fn wait(&mut self, seconds: f64) {
        self.time += seconds;
        self.settle();
    }

    fn press_with(&mut self, key: Key, modifiers: egui::Modifiers) {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        let mut events = vec![event(true)];
        if key == Key::Space {
            events.push(Event::Text(" ".into()));
        }
        self.frame_with(events);
        self.frame_with(vec![event(false)]);
    }

    fn press(&mut self, key: Key) {
        self.press_with(key, egui::Modifiers::NONE);
    }

    fn click(&mut self, text: &str) {
        let pos = self.rect_of(text).center();
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame_with(vec![Event::PointerMoved(pos)]);
        self.frame_with(vec![press(true)]);
        self.frame_with(vec![press(false)]);
    }

    fn rect_of(&self, text: &str) -> egui::Rect {
        match self.texts.iter().find(|(t, _)| t == text) {
            Some((_, rect)) => *rect,
            None => panic!("no se ve {text:?} entre {:?}", self.texts),
        }
    }

    fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(text))
    }

    /// Lo que se ha contestado, si se ha contestado algo.
    fn answered(&mut self) -> Option<bool> {
        self.answer.try_recv().ok()
    }
}

#[test]
fn it_says_who_it_is_and_what_may_be_happening() {
    let h = mask::plain_mode(|| Harness::new(change()));
    for text in [
        "Ha cambiado la clave de «servidor-secreto»",
        "192.0.2.77:2222",
        "Guardada (ssh-ed25519)",
        SAVED,
        "Recibida (ssh-ed25519)",
        RECEIVED,
        "El equipo se ha reinstalado o ha cambiado de clave.",
        "Alguien se está haciendo pasar por él.",
        "known_hosts.old",
    ] {
        assert!(h.sees(text), "{text}: {:?}", h.texts);
    }
    assert!(!h.sees("Es un salto"), "{:?}", h.texts);
    // Una huella debajo de la otra, y empezando en el mismo sitio.
    let (saved, received) = (h.rect_of(SAVED), h.rect_of(RECEIVED));
    assert!(saved.bottom() <= received.top());
    assert_eq!(saved.left(), received.left());
    assert_eq!(saved.width(), received.width());
    // «Cancelar» es lo primero, y lo delicado queda aparte.
    let (cancel, replace) = (h.rect_of("Cancelar"), h.rect_of("Sustituir y conectar"));
    assert!(replace.left() - cancel.right() > 100.0);
}

/// En la ventana principal más pequeña cabe entera, también con las huellas y
/// los tipos más largos. En una suelta diminuta hay que desplazarse, pero los
/// botones siguen a la vista.
#[test]
fn it_fits_in_a_small_window() {
    let mut long = change();
    long.hop = true;
    long.saved[0].kind = "ecdsa-sha2-nistp521".into();
    long.received.kind = "ecdsa-sha2-nistp521".into();
    let mut certificate = change();
    certificate.certificate = true;
    for shown in [&mut certificate.saved[0], &mut certificate.received] {
        shown.kind.clear();
        shown.fingerprint = format!("SHA256:{}", "a".repeat(64));
    }
    for change in [long, certificate] {
        let h = mask::plain_mode(|| Harness::in_a_window(change, egui::vec2(760.0, 480.0)));
        assert!(h.hidden.is_empty(), "{:?}", h.hidden);
        assert!(h.sees("Ha cambiado"));
    }

    let mut h = Harness::in_a_window(change(), egui::vec2(360.0, 240.0));
    assert!(!h.hidden.is_empty());
    h.wait(PAUSE);
    h.rect_of("Cancelar");
    h.click("Sustituir y conectar");
    assert_eq!(h.answered(), Some(true));
}

#[test]
fn a_hop_and_a_certificate_say_so() {
    let mut hop = change();
    hop.hop = true;
    let h = mask::plain_mode(|| Harness::new(hop));
    assert!(h.sees("Es un salto"), "{:?}", h.texts);

    let certificate = |c: char| Shown {
        kind: String::new(),
        fingerprint: format!("SHA256:{}", String::from(c).repeat(64)),
    };
    let h = mask::plain_mode(|| {
        Harness::new(Change {
            certificate: true,
            saved: vec![certificate('a')],
            received: certificate('b'),
            ..change()
        })
    });
    assert!(h.sees("Ha cambiado el certificado de «servidor-secreto»"));
    assert!(h.sees("ha renovado su certificado"));
    assert!(!h.sees("known_hosts") && !h.sees("()"), "{:?}", h.texts);
    // Cada huella, entera en su línea: si se partieran no se compararían bien.
    let saved = h.rect_of(&certificate('a').fingerprint);
    let received = h.rect_of(&certificate('b').fingerprint);
    assert!(saved.height() < 25.0, "{saved}");
    assert_eq!(saved.width(), received.width());
}

/// Lo que cancela: Intro, Escape, el botón y el espacio, que es de «Cancelar»
/// porque lleva el foco.
#[test]
fn enter_and_escape_cancel_and_so_does_the_focused_button() {
    for key in [Key::Enter, Key::Escape, Key::Space] {
        let mut h = Harness::new(change());
        h.press(key);
        assert_eq!(h.answered(), Some(false), "{key:?}");
        assert!(h.done);
    }
    let mut h = Harness::new(change());
    h.click("Cancelar");
    assert_eq!(h.answered(), Some(false));
    // Cancelar no hay que esperar para poder hacerlo, ni deja de estar a mano
    // al hacer clic en otra parte.
    let mut h = Harness::just_shown(change());
    h.click("Puede ser por dos cosas:");
    h.settle();
    assert_eq!(h.answered(), None);
    h.press(Key::Space);
    assert_eq!(h.answered(), Some(false));
}

/// Intro cancela aunque se haya llevado el foco a «Sustituir y conectar», con
/// los modificadores que sea: no hay forma de aceptar pulsándolo.
#[test]
fn enter_never_accepts() {
    use egui::Modifiers;
    for modifiers in [
        Modifiers::NONE,
        Modifiers::SHIFT,
        Modifiers::CTRL,
        Modifiers::ALT,
        Modifiers::COMMAND,
    ] {
        let mut h = Harness::new(change());
        h.press(Key::Tab);
        h.wait(5.0);
        h.press_with(Key::Enter, modifiers);
        assert_eq!(h.answered(), Some(false), "{modifiers:?}");
    }
}

#[test]
fn only_pressing_the_delicate_button_accepts() {
    let mut h = Harness::new(change());
    h.click("Sustituir y conectar");
    assert_eq!(h.answered(), Some(true));
    assert!(h.done);

    // Con el teclado también se puede llegar a él, a propósito.
    let mut h = Harness::new(change());
    h.press(Key::Tab);
    h.wait(1.5);
    assert_eq!(h.answered(), None);
    h.press(Key::Space);
    assert_eq!(h.answered(), Some(true));
}

/// La ventana puede salir mientras se escribe en un terminal: «ls /va», el
/// tabulador y un espacio no pueden aceptar una clave que nadie ha mirado.
#[test]
fn what_was_being_typed_does_not_accept() {
    let mut h = Harness::new(change());
    h.press(Key::A);
    h.press(Key::Tab);
    for _ in 0..5 {
        h.press(Key::Space);
        h.press(Key::B);
        h.wait(0.3);
    }
    assert_eq!(h.answered(), None);
    assert!(!h.done);
}

/// Al sustituir la de un salto sale en el mismo sitio la de su destino: el
/// segundo clic de un doble clic no puede aceptarla.
#[test]
fn a_double_click_on_the_previous_question_does_not_accept_this_one() {
    let mut h = Harness::just_shown(change());
    for _ in 0..3 {
        h.click("Sustituir y conectar");
        assert_eq!(h.answered(), None);
    }
    h.wait(PAUSE);
    h.click("Sustituir y conectar");
    assert_eq!(h.answered(), Some(true));

    // Lo mismo si aparece bajo el puntero al pasar a otra ventana.
    let mut h = Harness::new(change());
    h.viewport = egui::ViewportId::from_hash_of("suelta");
    h.settle();
    h.click("Sustituir y conectar");
    assert_eq!(h.answered(), None);
    h.wait(PAUSE);
    h.click("Sustituir y conectar");
    assert_eq!(h.answered(), Some(true));
}

/// En modo presentación se tapan el nombre y la dirección, y las huellas no.
#[test]
fn presenting_hides_who_it_is_but_not_the_fingerprints() {
    let h = mask::presenting(|| {
        mask::learn(&[(mask::Kind::Host, "servidor-secreto".to_string())]);
        Harness::new(change())
    });
    assert!(h.sees(SAVED) && h.sees(RECEIVED), "{:?}", h.texts);
    assert!(h.sees(":2222"), "{:?}", h.texts);
    for hidden in ["servidor-secreto", "192.0.2.77"] {
        assert!(!h.sees(hidden), "{hidden}: {:?}", h.texts);
    }
}

#[test]
fn a_question_nobody_waits_for_is_abandoned() {
    let (reply, answer) = oneshot::channel();
    let question = Question::new(change(), reply);
    assert!(!question.abandoned());
    // Se ha cerrado la pestaña que preguntaba.
    drop(answer);
    assert!(question.abandoned());
}

/// Varias conexiones que pasan por el mismo salto preguntan todas por él: lo
/// que se decida vale para las que han encontrado esa misma clave.
#[test]
fn only_the_same_new_key_is_the_same_question() {
    let question = Question::new(change(), oneshot::channel().0);
    // (Da igual con qué nombre o para llegar adónde se pregunte.)
    let mut same = change();
    same.name = "otro nombre".into();
    same.hop = !same.hop;
    assert!(question.is_about(&same));
    let others: [fn(&mut Change); 4] = [
        |c| c.host.push('x'),
        |c| c.port += 1,
        |c| c.certificate = !c.certificate,
        |c| c.received.fingerprint.push('x'),
    ];
    for alter in others {
        let mut other = change();
        alter(&mut other);
        assert!(!question.is_about(&other), "{other:?}");
    }
}
