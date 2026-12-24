//! Los clics sobre los enlaces, con el terminal pintado de verdad (sin
//! ventana) y el ratón y el reloj de mentira: qué abre, qué no y cuándo.

use egui::{Event, Modifiers, RawInput, vec2};
use tokio::sync::mpsc;

use super::super::{TermBackend, TermCmd, TermEvent};
use super::*;

/// Un enlace escrito tal cual.
const WEB: &str = "https://ejemplo.com/a?b=1&c=2";

const CTRL: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: false,
    mac_cmd: false,
    command: true,
};

/// Los textos de un fotograma, con su sitio, y sus trazos.
#[derive(Default)]
struct Painted {
    texts: Vec<(String, Rect)>,
    lines: Vec<(Pos2, Pos2)>,
}

impl Painted {
    fn add(&mut self, shape: &egui::Shape) {
        match shape {
            egui::Shape::Text(text) => {
                let rect = text.galley.rect.translate(text.pos.to_vec2());
                self.texts.push((text.galley.text().to_string(), rect));
            }
            egui::Shape::LineSegment { points, .. } => self.lines.push((points[0], points[1])),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| self.add(shape)),
            _ => {}
        }
    }
}

pub(in crate::terminal) struct Lab {
    pub ctx: egui::Context,
    pub view: TerminalView,
    events: std::sync::mpsc::Sender<TermEvent>,
    sent: mpsc::UnboundedReceiver<TermCmd>,
    time: f64,
    modifiers: Modifiers,
    /// Lo del último fotograma: lo pintado, el puntero y cuándo se ha pedido
    /// volver a pintar.
    painted: Painted,
    cursor: CursorIcon,
    repaint: Duration,
}

impl Lab {
    fn new() -> Self {
        let (cmd, sent) = mpsc::unbounded_channel();
        let (events, receiver) = std::sync::mpsc::channel();
        let mut view = TerminalView::new(TermBackend {
            cmd,
            events: receiver,
        });
        view.clicks.one_click = Some(true);
        events.send(TermEvent::Connected(None)).unwrap();
        view.poll();
        let ctx = egui::Context::default();
        // Como en la aplicación.
        ctx.options_mut(|o| o.input_options.max_double_click_delay = 0.5);
        let mut lab = Self {
            ctx,
            view,
            events,
            sent,
            time: 0.0,
            modifiers: Modifiers::NONE,
            painted: Painted::default(),
            cursor: CursorIcon::Default,
            repaint: Duration::MAX,
        };
        lab.frame(vec![]);
        lab
    }

    /// Un terminal con esa salida ya en pantalla.
    pub fn showing(output: &str) -> Self {
        let mut lab = Self::new();
        lab.feed(output);
        lab
    }

    fn feed(&mut self, output: &str) {
        let data = output.as_bytes().to_vec();
        self.events.send(TermEvent::Data(data)).unwrap();
        self.frame(vec![]);
    }

    pub fn frame(&mut self, mut events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        events.insert(0, Event::ModifiersChanged(self.modifiers));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 600.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let view = &mut self.view;
        let mut output = self.ctx.run_ui(input, |ui| view.ui(ui));
        output.textures_delta.clear();
        self.cursor = output.platform_output.cursor_icon;
        self.repaint = output.viewport_output[&ViewportId::ROOT].repaint_delay;
        self.painted = Painted::default();
        for clipped in &output.shapes {
            self.painted.add(&clipped.shape);
        }
    }

    /// El centro de `text` donde está pintado (la primera vez que sale).
    pub fn at(&self, text: &str) -> Pos2 {
        let texts = &self.painted.texts;
        let (line, rect) = texts
            .iter()
            .find(|(line, _)| line.contains(text))
            .unwrap_or_else(|| panic!("no se ve {text:?} en {texts:?}"));
        let before = line[..line.find(text).unwrap()].chars().count() as f32;
        let middle = before + text.chars().count() as f32 / 2.0;
        let width = rect.width() / line.chars().count() as f32;
        Pos2::new(rect.min.x + middle * width, rect.center().y)
    }

    pub fn sees(&self, text: &str) -> bool {
        self.painted
            .texts
            .iter()
            .any(|(line, _)| line.contains(text))
    }

    /// Hay un trazo que pasa por debajo de ese punto: está subrayado.
    fn underlined(&self, pos: Pos2) -> bool {
        self.painted.lines.iter().any(|(a, b)| {
            a.y == b.y && (a.x..=b.x).contains(&pos.x) && (0.0..20.0).contains(&(a.y - pos.y))
        })
    }

    fn button(&self, pos: Pos2, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: self.modifiers,
        }
    }

    fn hover(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
    }

    fn press(&mut self, pos: Pos2) {
        self.frame(vec![self.button(pos, PointerButton::Primary, true)]);
    }

    fn release(&mut self, pos: Pos2) {
        self.frame(vec![self.button(pos, PointerButton::Primary, false)]);
    }

    /// Un clic entero, repartido en tres fotogramas.
    pub fn click(&mut self, pos: Pos2) {
        self.hover(pos);
        self.press(pos);
        self.release(pos);
    }

    pub fn right_click(&mut self, pos: Pos2) {
        self.hover(pos);
        self.frame(vec![self.button(pos, PointerButton::Secondary, true)]);
        self.frame(vec![self.button(pos, PointerButton::Secondary, false)]);
        self.frame(vec![]);
    }

    pub fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: self.modifiers,
            }]);
        }
    }

    pub fn wait(&mut self, secs: f64) {
        self.time += secs;
        self.frame(vec![]);
    }

    /// Lo que se ha pedido abrir desde la última vez.
    fn asked(&mut self) -> Vec<String> {
        self.view
            .take_link_requests()
            .into_iter()
            .map(|request| request.url)
            .collect()
    }

    /// Y lo mismo, dejando pasar antes la espera del doble clic.
    fn asked_later(&mut self) -> Vec<String> {
        self.wait(0.6);
        self.asked()
    }

    /// Lo que ha llegado a la shell.
    pub fn sent(&mut self) -> Vec<u8> {
        let mut out = vec![];
        while let Ok(cmd) = self.sent.try_recv() {
            if let TermCmd::Input(bytes) = cmd {
                out.extend(bytes);
            }
        }
        out
    }
}

/// Un enlace con su propio texto (OSC 8).
fn labelled(text: &str, url: &str) -> String {
    format!("\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\\r\n")
}

/// Un clic abre el enlace, una sola vez y con su dirección exacta, en cuanto
/// se sabe que no era el primero de un doble clic.
#[test]
fn a_click_opens_the_link() {
    let mut lab = Lab::showing(&format!("ver {WEB}, y ya\r\n"));
    let pos = lab.at(WEB);
    lab.hover(pos);
    assert_eq!(lab.cursor, CursorIcon::PointingHand);
    assert!(lab.underlined(pos));
    lab.press(pos);
    lab.release(pos);
    // Mientras tanto, la mano y el subrayado, y el siguiente fotograma ya
    // pedido (nadie más va a mover la ventana).
    assert_eq!(lab.asked(), [""; 0]);
    assert_eq!(lab.cursor, CursorIcon::PointingHand);
    assert!(lab.underlined(pos));
    assert!(
        lab.repaint <= Duration::from_secs_f64(WAIT),
        "{:?}",
        lab.repaint
    );
    lab.wait(0.2);
    assert_eq!(lab.asked(), [""; 0]);
    lab.wait(0.1);
    assert_eq!(lab.asked(), [WEB]);
    // Una vez y ninguna más.
    assert_eq!(lab.asked_later(), [""; 0]);
    // El teclado se queda en el terminal, y nada de esto le llega a la shell.
    assert!(lab.view.has_focus);
    assert_eq!(lab.sent(), b"");
    // Fuera del enlace no hay nada que abrir.
    let beside = lab.at("y ya");
    lab.click(beside);
    assert_ne!(lab.cursor, CursorIcon::PointingHand);
    assert_eq!(lab.asked_later(), [""; 0]);
}

/// La espera es la justa: si cuando se suelta el botón ya no puede venir otro
/// clic, no se espera más.
#[test]
fn a_slow_click_does_not_wait() {
    let mut lab = Lab::showing(&format!("{WEB}\r\n"));
    let pos = lab.at(WEB);
    lab.hover(pos);
    lab.press(pos);
    lab.wait(0.55);
    lab.release(pos);
    assert_eq!(lab.asked(), [WEB]);
}

/// Sigue subrayado mientras espera aunque se aparte el ratón, y cuenta el
/// enlace que se pulsó aunque entretanto se haya movido la pantalla.
#[test]
fn the_link_that_was_pressed_is_the_one_that_opens() {
    let mut lab = Lab::showing(&format!("{WEB}\r\nhttp://otro.example/\r\n"));
    let pos = lab.at(WEB);
    lab.click(pos);
    lab.hover(Pos2::new(pos.x, pos.y + 200.0));
    assert!(lab.underlined(pos));
    lab.feed(&"\r\n".repeat(40));
    assert_eq!(lab.asked_later(), [WEB]);
}

#[test]
fn double_and_triple_click_still_select() {
    let mut lab = Lab::showing(&format!("ver {WEB} ahora\r\n"));
    let pos = lab.at(WEB);
    lab.click(pos);
    lab.wait(0.15);
    lab.click(pos);
    assert_eq!(lab.view.selected_text().as_deref(), Some(WEB));
    assert_eq!(lab.asked_later(), [""; 0]);
    // Triple: la línea.
    lab.view.selection = None;
    for _ in 0..3 {
        lab.click(pos);
    }
    let line = lab.view.selected_text().unwrap();
    assert!(
        line.starts_with("ver ") && line.ends_with("ahora"),
        "{line:?}"
    );
    assert_eq!(lab.asked_later(), [""; 0]);
    // Y con las dos pulsaciones en el mismo fotograma, que también pasa.
    let mut lab = Lab::showing(&format!("ver {WEB} ahora\r\n"));
    let button = |pressed| lab.button(pos, PointerButton::Primary, pressed);
    let events = vec![button(true), button(false), button(true), button(false)];
    lab.hover(pos);
    lab.frame(events);
    assert_eq!(lab.view.selected_text().as_deref(), Some(WEB));
    assert_eq!(lab.asked_later(), [""; 0]);
}

/// Un clic en otro sitio dice que el de antes era uno suelto: se abren los
/// dos, y ninguno se pierde.
#[test]
fn a_click_elsewhere_does_not_lose_the_first_one() {
    let mut lab = Lab::showing(&format!("{WEB}\r\n\r\nhttp://otro.example/\r\n"));
    let (one, two) = (lab.at(WEB), lab.at("http://otro.example/"));
    lab.click(one);
    lab.hover(two);
    lab.press(two);
    assert_eq!(lab.asked(), [WEB]);
    lab.release(two);
    assert_eq!(lab.asked_later(), ["http://otro.example/"]);
}

#[test]
fn dragging_from_a_link_selects() {
    let mut lab = Lab::showing(&format!("{WEB} sigue\r\n"));
    let (from, to) = (lab.at("ejemplo"), lab.at("sigue"));
    lab.hover(from);
    lab.press(from);
    for step in 1..=4 {
        lab.hover(from + (to - from) * (step as f32 / 4.0));
    }
    // Arrastrando ya no hay mano: no se va a abrir nada.
    assert_ne!(lab.cursor, CursorIcon::PointingHand);
    lab.release(to);
    assert!(lab.view.has_selection());
    assert_eq!(lab.asked_later(), [""; 0]);
}

/// Con algo seleccionado, ese clic solo lo suelta; el siguiente ya abre.
#[test]
fn with_a_selection_the_click_only_clears_it() {
    let mut lab = Lab::showing(&format!("{WEB}\r\nuna palabra\r\n"));
    let (word, link) = (lab.at("palabra"), lab.at(WEB));
    lab.click(word);
    lab.click(word);
    assert_eq!(lab.view.selected_text().as_deref(), Some("palabra"));
    lab.wait(1.0);
    lab.hover(link);
    assert_ne!(lab.cursor, CursorIcon::PointingHand);
    lab.click(link);
    assert!(!lab.view.has_selection());
    assert_eq!(lab.asked_later(), [""; 0]);
    lab.click(link);
    assert_eq!(lab.asked_later(), [WEB]);
}

/// Mayús+clic amplía la selección, como siempre, y no abre nada.
#[test]
fn shift_click_extends_the_selection() {
    let mut lab = Lab::showing(&format!("una {WEB}\r\n"));
    let (word, link) = (lab.at("una"), lab.at("ejemplo"));
    lab.click(word);
    lab.click(word);
    lab.wait(1.0);
    lab.modifiers = Modifiers::SHIFT;
    lab.click(link);
    let text = lab.view.selected_text().unwrap();
    assert!(text.starts_with("una https://ej"), "{text:?}");
    assert_eq!(lab.asked_later(), [""; 0]);
    // Sin nada seleccionado y sin ninguna aplicación con el ratón cogido, no
    // hace nada.
    lab.view.selection = None;
    lab.click(link);
    assert_eq!(lab.asked_later(), [""; 0]);
}

/// Con el ratón cogido por la aplicación remota, el clic es suyo (y se
/// recuerda, sin pesadez, cómo abrir el enlace); con Mayús, lo abre.
#[test]
fn an_application_with_the_mouse_keeps_its_clicks() {
    let mut lab = Lab::showing(&format!("\x1b[?1000h\x1b[?1006h{WEB}\r\nnada\r\n"));
    let (link, beside) = (lab.at(WEB), lab.at("nada"));
    const HINT: &str = "Mayús + clic para abrir el enlace";
    lab.click(beside);
    assert!(lab.sent().starts_with(b"\x1b[<0;"));
    assert!(!lab.sees(HINT));
    for time in 0..HINTS + 2 {
        lab.wait(5.0);
        lab.click(link);
        assert!(lab.sent().starts_with(b"\x1b[<0;"));
        assert_eq!(lab.sees(HINT), time < HINTS, "vez {time}");
        assert_ne!(lab.cursor, CursorIcon::PointingHand);
    }
    assert_eq!(lab.asked_later(), [""; 0]);
    lab.modifiers = Modifiers::SHIFT;
    lab.hover(link);
    assert_eq!(lab.cursor, CursorIcon::PointingHand);
    lab.click(link);
    assert_eq!(lab.sent(), b"");
    assert_eq!(lab.asked_later(), [WEB]);

    // Quien ya lo sabe no lo necesita.
    let mut lab = Lab::showing(&format!("\x1b[?1000h{WEB}\r\n"));
    lab.modifiers = Modifiers::SHIFT;
    lab.click(link);
    assert_eq!(lab.asked_later(), [WEB]);
    lab.modifiers = Modifiers::NONE;
    lab.click(link);
    assert!(!lab.sees(HINT));
}

/// Con el teclado en el terminal, para egui Intro y Espacio también son
/// clics: con el puntero encima de un enlace solo tienen que escribir.
#[test]
fn enter_and_space_only_type() {
    let mut lab = Lab::showing(&format!("{WEB}\r\n"));
    let pos = lab.at(WEB);
    lab.hover(pos);
    assert!(lab.view.has_focus);
    lab.key(Key::Enter);
    lab.frame(vec![Event::Text(" ".into())]);
    lab.key(Key::Space);
    assert!(lab.sent().contains(&b'\r'));
    assert_eq!(lab.asked_later(), [""; 0]);
    lab.modifiers = CTRL;
    lab.key(Key::Enter);
    lab.key(Key::Space);
    assert_eq!(lab.asked_later(), [""; 0]);
    // Ni acortan la espera de un clic, ni lo repiten.
    lab.modifiers = Modifiers::NONE;
    lab.click(pos);
    lab.key(Key::Enter);
    assert_eq!(lab.asked(), [""; 0]);
    assert_eq!(lab.asked_later(), [WEB]);
}

/// El clic que cierra un menú no abre el enlace que haya debajo, sea el del
/// propio terminal o cualquier otro de la ventana.
#[test]
fn the_click_that_closes_a_menu_opens_nothing() {
    let mut lab = Lab::showing(&format!("{WEB}\r\n{}nada\r\n", "\r\n".repeat(12)));
    let (link, beside) = (lab.at(WEB), lab.at("nada"));
    lab.right_click(beside);
    assert!(lab.sees("Copiar toda la pantalla"));
    lab.hover(link);
    assert_ne!(lab.cursor, CursorIcon::PointingHand);
    lab.press(link);
    lab.release(link);
    lab.wait(0.6);
    assert!(!lab.sees("Copiar toda la pantalla"));
    assert_eq!(lab.asked(), [""; 0]);
    // Ya sin menú, el siguiente sí.
    lab.click(link);
    assert_eq!(lab.asked_later(), [WEB]);

    // Otro menú, que se cierra antes de que el terminal vea la pulsación.
    let id = egui::Id::unique("otro menú");
    egui::Popup::open_id(&lab.ctx, id);
    lab.frame(vec![]);
    egui::Popup::close_id(&lab.ctx, id);
    let button = |pressed| lab.button(link, PointerButton::Primary, pressed);
    let events = vec![button(true), button(false)];
    lab.frame(events);
    assert_eq!(lab.asked_later(), [""; 0]);
    lab.click(link);
    assert_eq!(lab.asked_later(), [WEB]);
}

/// Ctrl+clic abre siempre y al momento: con un clic elegido en los ajustes o
/// sin él, y con algo seleccionado.
#[test]
fn ctrl_click_opens_at_once() {
    for one_click in [true, false] {
        let mut lab = Lab::showing(&format!("{WEB}\r\nuna palabra\r\n"));
        lab.view.clicks.one_click = Some(one_click);
        let (link, word) = (lab.at(WEB), lab.at("palabra"));
        lab.modifiers = CTRL;
        lab.hover(link);
        assert_eq!(lab.cursor, CursorIcon::PointingHand);
        lab.click(link);
        assert_eq!(lab.asked(), [WEB]);
        assert_eq!(lab.asked_later(), [""; 0]);
        // (Y con Mayús, que además amplía lo seleccionado.)
        for modifiers in [CTRL, CTRL | Modifiers::SHIFT] {
            lab.wait(1.0);
            lab.modifiers = Modifiers::NONE;
            lab.click(word);
            lab.click(word);
            assert!(lab.view.has_selection());
            lab.modifiers = modifiers;
            lab.click(link);
            assert_eq!(lab.view.has_selection(), modifiers.shift);
            assert_eq!(lab.asked(), [WEB]);
            assert_eq!(lab.asked_later(), [""; 0]);
        }
    }
}

/// Con el ajuste en Ctrl+clic, un clic suelto no abre ni promete nada.
#[test]
fn without_the_setting_a_click_is_only_a_click() {
    let mut lab = Lab::showing(&format!("\x1b[?1000h{WEB}\r\n"));
    lab.view.clicks.one_click = Some(false);
    let pos = lab.at(WEB);
    lab.click(pos);
    assert!(!lab.sees("Mayús + clic para abrir el enlace"));
    // Tampoco con Mayús, aunque la aplicación use el ratón; con las dos
    // teclas, sí.
    lab.modifiers = Modifiers::SHIFT;
    lab.click(pos);
    assert_eq!(lab.asked_later(), [""; 0]);
    lab.modifiers = CTRL | Modifiers::SHIFT;
    lab.click(pos);
    assert_eq!(lab.asked(), [WEB]);
    lab.modifiers = Modifiers::NONE;
    lab.feed("\x1b[?1000l");
    lab.wait(1.0);
    lab.hover(pos);
    assert_ne!(lab.cursor, CursorIcon::PointingHand);
    assert!(lab.underlined(pos));
    lab.click(pos);
    assert_eq!(lab.asked_later(), [""; 0]);
}

/// Un enlace que engaña pregunta antes, y dice adónde va de verdad. Mientras
/// pregunta, lo que se teclea no va a la shell.
#[test]
fn a_deceiving_link_asks_first() {
    crate::mask::plain_mode(|| {
        const REAL: &str = "https://otro.example/entrar?x=1";
        const TITLE: &str = "Este enlace no lleva a donde parece";
        let mut lab = Lab::showing(&labelled("https://banco.es", REAL));
        let pos = lab.at("https://banco.es");
        lab.click(pos);
        lab.wait(0.6);
        lab.frame(vec![]);
        assert!(lab.sees(TITLE) && lab.sees("«banco.es»"));
        assert!(
            lab.painted
                .texts
                .iter()
                .any(|(text, _)| text == "otro.example")
        );
        assert!(lab.sees(REAL));
        assert_eq!(lab.asked(), [""; 0]);
        // Intro no lo abre, y tampoco le llega a la shell.
        lab.key(Key::Enter);
        lab.frame(vec![Event::Text("x".into())]);
        assert_eq!(lab.sent(), b"");
        assert!(lab.sees(TITLE));
        // Esc cancela, y el teclado vuelve.
        lab.key(Key::Escape);
        lab.frame(vec![]);
        assert!(!lab.sees(TITLE));
        assert_eq!(lab.asked_later(), [""; 0]);
        lab.frame(vec![Event::Text("x".into())]);
        assert_eq!(lab.sent(), b"x");
        // Con el botón, se abre.
        lab.click(pos);
        lab.wait(0.6);
        lab.frame(vec![]);
        let button = lab.at("Abrir de todos modos");
        lab.click(button);
        assert_eq!(lab.asked(), [REAL]);
        lab.frame(vec![]);
        assert!(!lab.sees(TITLE));
        // También con Ctrl+clic, y también si lo que engaña es un usuario
        // delante del equipo.
        lab.wait(1.0);
        lab.feed("https://banco.es@otro.example/\r\n");
        let pos = lab.at("https://banco.es@otro.example/");
        lab.modifiers = CTRL;
        lab.click(pos);
        lab.modifiers = Modifiers::NONE;
        lab.frame(vec![]);
        assert!(lab.sees(TITLE) && lab.sees("delante de la arroba"));
        let button = lab.at("Cancelar");
        lab.click(button);
        lab.frame(vec![]);
        assert!(!lab.sees(TITLE));
        assert_eq!(lab.asked_later(), [""; 0]);
    });
}

/// Un enlace con su propio texto que no engaña se abre sin más.
#[test]
fn an_honest_label_does_not_ask() {
    let mut lab = Lab::showing(&labelled("el manual", WEB));
    let pos = lab.at("el manual");
    lab.click(pos);
    assert_eq!(lab.asked_later(), [WEB]);
}

/// La leyenda solo sale donde dice algo que no se ve: en los enlaces con su
/// propio texto y donde hay que decir por dónde se abren.
#[test]
fn the_legend_only_says_what_is_not_seen() {
    crate::mask::plain_mode(|| {
        let own = "http://localhost:3000/";
        let mut lab = Lab::showing(&format!(
            "{WEB}\r\n\r\n{own}\r\n\r\n{}",
            labelled("el manual", "https://docs.example/x")
        ));
        // El texto pintado que se ha añadido al pasar el ratón por `text`.
        let tip = |lab: &mut Lab, text: &str| {
            let pos = lab.at(text);
            lab.hover(pos);
            for _ in 0..3 {
                lab.wait(0.5);
            }
            let tip = lab.painted.texts.last().unwrap().0.clone();
            lab.hover(Pos2::new(pos.x, 580.0));
            lab.wait(1.0);
            lab.frame(vec![]);
            let before = lab.painted.texts.last().unwrap().0.clone();
            (tip != before).then_some(tip)
        };
        assert_eq!(tip(&mut lab, WEB), None);
        assert_eq!(
            tip(&mut lab, "el manual").as_deref(),
            Some("https://docs.example/x")
        );
        // El del propio servidor: se pregunta a la aplicación por dónde saldría,
        // y solo mientras el ratón está encima.
        assert_eq!(tip(&mut lab, own), None);
        assert_eq!(lab.view.take_own_link(), None);
        let pos = lab.at(own);
        lab.hover(pos);
        assert_eq!(lab.view.take_own_link().as_deref(), Some(own));
        assert!(lab.view.set_link_note(own.into(), "por web-1".into()));
        assert!(!lab.view.set_link_note(own.into(), "por web-1".into()));
        assert_eq!(tip(&mut lab, own).as_deref(), Some("por web-1"));
        assert_eq!(tip(&mut lab, WEB), None);
        // Con Ctrl+clic, además, cómo se abre.
        lab.view.clicks.one_click = Some(false);
        assert_eq!(tip(&mut lab, WEB), None);
        let shown = tip(&mut lab, "el manual").unwrap();
        assert_eq!(
            shown,
            format!("https://docs.example/x\n{}", open_with_ctrl())
        );
    });
}

/// En el modo presentación, los nombres que se añaden a lo que ya pone el
/// terminal salen tapados: en la leyenda y en la pregunta.
#[test]
fn the_names_are_hidden_while_presenting() {
    use crate::mask::Kind;
    crate::mask::presenting(|| {
        crate::mask::learn(&[
            (Kind::Host, "intranet.example".into()),
            (Kind::Host, "espejo.example".into()),
        ]);
        let mut lab = Lab::showing(&labelled(
            "https://intranet.example",
            "https://espejo.example/x",
        ));
        let names = |lab: &Lab| {
            let texts = lab.painted.texts.iter();
            texts.filter(|(text, _)| text.contains("example")).count()
        };
        // (Lo que escribe el servidor no se toca.)
        let on_screen = names(&lab);
        let pos = lab.at("https://intranet.example");
        lab.hover(pos);
        for _ in 0..3 {
            lab.wait(0.5);
        }
        assert!(lab.sees("⚠ El texto dice"));
        assert_eq!(names(&lab), on_screen);
        lab.click(pos);
        lab.wait(0.6);
        lab.frame(vec![]);
        assert!(lab.sees("Este enlace no lleva a donde parece"));
        assert_eq!(names(&lab), on_screen);
    });
}

/// «Abrir enlace», del menú del terminal, va por el mismo camino.
#[test]
fn the_menu_opens_it_too() {
    let mut lab = Lab::showing(&format!("{WEB}\r\n"));
    lab.view.clicks.one_click = Some(false);
    let pos = lab.at(WEB);
    lab.right_click(pos);
    // Sin una conexión SSH no hay ningún servidor por el que abrirlo.
    assert!(!lab.sees("Abrir por este servidor"));
    let item = lab.at("Abrir enlace");
    lab.click(item);
    assert_eq!(
        lab.view.take_link_requests(),
        [LinkRequest {
            url: WEB.into(),
            by_server: false
        }]
    );
}

/// Si la pestaña deja de pintarse con un clic a medias, al volver a ella ya
/// no se abre nada.
#[test]
fn a_forgotten_click_opens_nothing() {
    let mut lab = Lab::showing(&format!("{WEB}\r\n"));
    let pos = lab.at(WEB);
    lab.click(pos);
    lab.wait(30.0);
    assert_eq!(lab.asked(), [""; 0]);
    lab.click(pos);
    lab.time += 30.0;
    lab.press(pos);
    assert_eq!(lab.asked(), [""; 0]);
}

/// En las grabaciones es igual (no hay nadie al otro lado: el ratón es
/// siempre de quien mira).
#[test]
fn recordings_have_links_too() {
    let mut lab = Lab::new();
    lab.view = TerminalView::viewer(60, 10);
    lab.view.clicks.one_click = Some(true);
    lab.view
        .viewer_feed(format!("\x1b[?1000h{WEB}\r\n").as_bytes());
    lab.frame(vec![]);
    let pos = lab.at(WEB);
    lab.click(pos);
    assert_eq!(lab.asked_later(), [WEB]);
}
