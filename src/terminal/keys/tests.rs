//! Copiar, pegar y los demás atajos del terminal, con un terminal conectado
//! a una shell de mentira y mapas de teclas hechos a propósito (los mismos
//! en los tres sistemas).

use tokio::sync::mpsc;

use super::super::links::tests::Lab;
use super::super::{TermBackend, TermCmd, TermEvent};
use super::*;
use crate::keymap::{KeyboardSettings, OptionKey};

/// Alt en Windows y Linux (AltGr no llega como Alt).
const LINUX: AltKeys = AltKeys {
    system: System::Other,
    option: OptionKey::Characters,
};
/// macOS de fábrica: Opción escribe caracteres.
const MAC: AltKeys = AltKeys {
    system: System::Mac,
    option: OptionKey::Characters,
};
/// macOS con Opción como Meta.
const MAC_META: AltKeys = AltKeys {
    system: System::Mac,
    option: OptionKey::Meta,
};

const CTRL_SHIFT: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: true,
    mac_cmd: false,
    command: true,
};

struct Fake {
    view: TerminalView,
    sent: mpsc::UnboundedReceiver<TermCmd>,
    events: std::sync::mpsc::Sender<TermEvent>,
}

impl Fake {
    fn new() -> Self {
        let (cmd, sent) = mpsc::unbounded_channel();
        let (events, receiver) = std::sync::mpsc::channel();
        let mut view = TerminalView::new(TermBackend {
            cmd,
            events: receiver,
        });
        events.send(TermEvent::Connected(None)).unwrap();
        view.poll();
        view.resize(40, 10);
        Fake { view, sent, events }
    }

    fn feed(&mut self, data: &[u8]) {
        self.events.send(TermEvent::Data(data.to_vec())).unwrap();
        self.view.poll();
    }

    fn sent(&mut self) -> Vec<u8> {
        let mut out = vec![];
        while let Ok(cmd) = self.sent.try_recv() {
            if let TermCmd::Input(bytes) = cmd {
                out.extend(bytes);
            }
        }
        out
    }

    /// «hola mundo» en pantalla, con «hola» seleccionado.
    fn with_selection(&mut self) {
        self.feed(b"hola mundo");
        self.view.select_cells((0, 0), (0, 3));
    }

    fn key(&mut self, keymap: &Keymap, key: Key, modifiers: Modifiers, now: f64) -> Clip {
        self.press(keymap, press(key, modifiers), now)
    }

    fn press(&mut self, keymap: &Keymap, press: KeyPress, now: f64) -> Clip {
        self.press_with(keymap, LINUX, press, now)
    }

    /// Con Alt (Opción) tratado como en ese sistema y con ese ajuste.
    fn press_with(&mut self, keymap: &Keymap, alt: AltKeys, press: KeyPress, now: f64) -> Clip {
        self.view.key_pressed(keymap, alt, press, 10, now)
    }

    fn clipboard(&mut self, keymap: &Keymap, event: Event, modifiers: Modifiers, now: f64) -> Clip {
        self.view
            .clipboard_event(keymap, event, modifiers, false, now)
    }
}

fn press(key: Key, modifiers: Modifiers) -> KeyPress {
    KeyPress {
        key,
        physical: Some(key),
        modifiers,
        repeat: false,
        right_ctrl: false,
    }
}

fn s(text: &str) -> Shortcut {
    Shortcut::parse(text).unwrap()
}

/// Un mapa de fábrica salvo copiar y pegar, que llevan estas combinaciones.
fn keymap_with(copy: &[&str], paste: &[&str]) -> Keymap {
    let mut settings = KeyboardSettings::default();
    settings.set(Action::Copy, copy.iter().map(|t| s(t)).collect());
    settings.set(Action::Paste, paste.iter().map(|t| s(t)).collect());
    Keymap::new(&settings)
}

/// Como en Linux y Windows de fábrica.
fn usual() -> Keymap {
    keymap_with(
        &["Ctrl+C", "Ctrl+Shift+C", "Ctrl+Insert"],
        &["Ctrl+V", "Ctrl+Shift+V", "Shift+Insert"],
    )
}

#[test]
fn ctrl_shift_c_copies_the_selection_and_never_interrupts() {
    let keymap = usual();
    let mut fake = Fake::new();
    fake.with_selection();
    assert_eq!(
        fake.key(&keymap, Key::C, CTRL_SHIFT, 1.0),
        Clip::Copy("hola".into())
    );
    assert!(fake.view.selection.is_none());
    // Sin nada seleccionado no se envía nada (antes llegaba un ^C).
    assert_eq!(fake.key(&keymap, Key::C, CTRL_SHIFT, 1.0), Clip::Nothing);
    assert_eq!(
        fake.key(&keymap, Key::Insert, Modifiers::CTRL, 1.0),
        Clip::Nothing
    );
    assert!(fake.sent().is_empty());
    // Con Ctrl+Insert, igual.
    fake.view.select_cells((0, 5), (0, 9));
    assert_eq!(
        fake.key(&keymap, Key::Insert, Modifiers::CTRL, 1.0),
        Clip::Copy("mundo".into())
    );
    // Mantener la tecla pulsada no repite la copia.
    fake.with_selection();
    let repeat = fake.press(
        &keymap,
        KeyPress {
            repeat: true,
            ..press(Key::C, CTRL_SHIFT)
        },
        1.0,
    );
    assert_eq!(repeat, Clip::Nothing);
}

#[test]
fn ctrl_c_copies_the_selection_or_interrupts() {
    let mut fake = Fake::new();
    // De fábrica en Linux y Windows: Ctrl+C copia si hay selección y, si
    // no, es la interrupción de siempre.
    let keymap = usual();
    fake.with_selection();
    assert_eq!(
        fake.clipboard(&keymap, Event::Copy, Modifiers::CTRL, 1.0),
        Clip::Copy("hola".into())
    );
    assert!(fake.sent().is_empty());
    assert_eq!(
        fake.clipboard(&keymap, Event::Copy, Modifiers::CTRL, 1.0),
        Clip::Nothing
    );
    assert_eq!(fake.sent(), b"\x03");
    // Sin Ctrl+C entre los de copiar, siempre interrumpe (como en los
    // terminales de Linux), y Ctrl+X sigue siendo ^X (salir de nano).
    let keymap = keymap_without_system_keys();
    fake.with_selection();
    assert_eq!(
        fake.clipboard(&keymap, Event::Copy, Modifiers::CTRL, 1.0),
        Clip::Nothing
    );
    assert_eq!(fake.sent(), b"\x03");
    assert_eq!(
        fake.clipboard(&keymap, Event::Cut, Modifiers::CTRL, 1.0),
        Clip::Nothing
    );
    assert_eq!(fake.sent(), b"\x18");
    // Comando+C (macOS) sin selección no envía nada al servidor.
    let keymap = keymap_with(&["Cmd+C", "Ctrl+Shift+C"], &["Cmd+V"]);
    fake.view.selection = None;
    assert_eq!(
        fake.clipboard(&keymap, Event::Copy, Modifiers::MAC_CMD, 1.0),
        Clip::Nothing
    );
    assert!(fake.sent().is_empty());
}

fn keymap_without_system_keys() -> Keymap {
    keymap_with(&["Ctrl+Shift+C"], &["Ctrl+Shift+V"])
}

#[test]
fn ctrl_shift_v_asks_for_the_clipboard_and_pastes_it() {
    let keymap = usual();
    let mut fake = Fake::new();
    // La tecla no trae el texto: se pide al sistema y llega después.
    assert_eq!(
        fake.key(&keymap, Key::V, CTRL_SHIFT, 10.0),
        Clip::RequestPaste
    );
    assert!(fake.sent().is_empty());
    // (Con las teclas aún pulsadas.)
    let paste = Event::Paste("ls -la".into());
    assert_eq!(
        fake.clipboard(&keymap, paste, CTRL_SHIFT, 10.1),
        Clip::Nothing
    );
    assert_eq!(fake.sent(), b"ls -la");
    // Varias líneas: con la protección de pegado, se pregunta antes.
    fake.key(&keymap, Key::V, CTRL_SHIFT, 11.0);
    let lines = Event::Paste("rm -rf a\nrm -rf b".into());
    fake.clipboard(&keymap, lines, Modifiers::NONE, 11.1);
    assert!(fake.sent().is_empty());
    assert_eq!(
        fake.view.pending_paste.as_deref(),
        Some("rm -rf a\nrm -rf b")
    );
    fake.view.pending_paste = None;
    // Con el pegado entre corchetes de la aplicación, como siempre.
    fake.feed(b"\x1b[?2004h");
    fake.key(&keymap, Key::Insert, Modifiers::SHIFT, 12.0);
    fake.clipboard(&keymap, Event::Paste("x".into()), Modifiers::SHIFT, 12.0);
    assert_eq!(fake.sent(), b"\x1b[200~x\x1b[201~");
    // Mantener la tecla no vuelve a pegar.
    let repeat = fake.press(
        &keymap,
        KeyPress {
            repeat: true,
            ..press(Key::V, CTRL_SHIFT)
        },
        13.0,
    );
    assert_eq!(repeat, Clip::Nothing);
}

#[test]
fn ctrl_v_pastes_or_reaches_the_shell() {
    let mut fake = Fake::new();
    let paste = || Event::Paste("echo hola".into());
    // De fábrica en Linux y Windows, Ctrl+V pega…
    fake.clipboard(&usual(), paste(), Modifiers::CTRL, 1.0);
    assert_eq!(fake.sent(), b"echo hola");
    // …y quitándolo, la shell recibe ^V (escribir tal cual la siguiente).
    let keymap = keymap_without_system_keys();
    fake.clipboard(&keymap, paste(), Modifiers::CTRL, 2.0);
    assert_eq!(fake.sent(), b"\x16");
    // Lo pedido (menú, botón derecho, Ctrl+Mayús+V) se pega aunque llegue
    // con Ctrl pulsado…
    assert_eq!(fake.view.request_paste(3.0), Clip::RequestPaste);
    fake.clipboard(&keymap, paste(), Modifiers::CTRL, 3.5);
    assert_eq!(fake.sent(), b"echo hola");
    // …pero una petición vieja (el sistema no tenía texto que dar) no
    // convierte en pegado el Ctrl+V de después.
    fake.view.request_paste(4.0);
    fake.clipboard(&keymap, paste(), Modifiers::CTRL, 9.0);
    assert_eq!(fake.sent(), b"\x16");
}

#[test]
fn ctrl_c_still_interrupts_when_a_slow_frame_hides_ctrl() {
    // Con una salida que no para, un fotograma puede juntar pulsar Ctrl,
    // la C y soltar Ctrl: al final del fotograma ya no hay Ctrl.
    let mut fake = Fake::new();
    fake.clipboard(&usual(), Event::Copy, Modifiers::NONE, 1.0);
    if cfg!(target_os = "macos") {
        // (En macOS el sistema copia con Comando, y Ctrl+C no se convierte.)
        assert!(fake.sent().is_empty());
    } else {
        assert_eq!(fake.sent(), b"\x03");
    }
}

#[test]
fn windows_insert_and_delete_combinations() {
    // En Windows, Mayús+Insert y Mayús+Supr llegan ya convertidos.
    let keymap = usual();
    let mut fake = Fake::new();
    fake.clipboard(&keymap, Event::Paste("pwd".into()), Modifiers::SHIFT, 1.0);
    assert_eq!(fake.sent(), b"pwd");
    // Mayús+Supr no tiene acción: es Supr (antes llegaba un ^X).
    fake.clipboard(&keymap, Event::Cut, Modifiers::SHIFT, 1.0);
    assert_eq!(fake.sent(), b"\x1b[3~");
    // Sin Mayús+Insert entre los de pegar, llega como tecla.
    let keymap = keymap_without_system_keys();
    fake.clipboard(&keymap, Event::Paste("pwd".into()), Modifiers::SHIFT, 2.0);
    assert_eq!(fake.sent(), b"\x1b[2~");
}

#[test]
fn search_and_prompts_follow_the_keymap() {
    let mut fake = Fake::new();
    let keymap = Keymap::default();
    fake.key(&keymap, Key::F, CTRL_SHIFT, 1.0);
    assert!(fake.view.is_searching());
    fake.view.search = None;
    // Con otra combinación, la de antes vuelve a ser del terminal.
    let mut settings = KeyboardSettings::default();
    settings.set(Action::Search, vec![s("F3")]);
    let keymap = Keymap::new(&settings);
    fake.key(&keymap, Key::F, CTRL_SHIFT, 1.0);
    assert!(!fake.view.is_searching());
    assert_eq!(fake.sent(), b"\x06");
    fake.key(&keymap, Key::F3, Modifiers::NONE, 1.0);
    assert!(fake.view.is_searching());
    assert!(fake.sent().is_empty());
    // En un programa a pantalla completa, los de los indicadores son suyos.
    fake.feed(b"\x1b[?1049h");
    fake.key(&keymap, Key::ArrowUp, CTRL_SHIFT, 1.0);
    assert_eq!(fake.sent(), b"\x1b[1;6A");
    // Mayús+RePág sigue recorriendo el historial.
    fake.feed(b"\x1b[?1049l");
    for _ in 0..30 {
        fake.feed(b"linea\r\n");
    }
    fake.key(&keymap, Key::PageUp, Modifiers::SHIFT, 1.0);
    assert!(fake.view.parser.screen().scrollback() > 0);
    assert!(fake.sent().is_empty());
}

#[test]
fn copy_on_select_and_viewers() {
    let mut fake = Fake::new();
    fake.with_selection();
    assert_eq!(
        fake.view.selection_finished(&Keymap::default()),
        Clip::Nothing
    );
    let keymap = Keymap::new(&KeyboardSettings {
        copy_on_select: true,
        ..Default::default()
    });
    assert_eq!(
        fake.view.selection_finished(&keymap),
        Clip::Copy("hola".into())
    );
    // La selección se queda.
    assert!(fake.view.selection.is_some());
    // En una reproducción no hay dónde pegar.
    let mut viewer = TerminalView::viewer(20, 5);
    assert_eq!(viewer.request_paste(1.0), Clip::Nothing);
}

#[test]
fn the_right_ctrl_leaves_the_left_one_to_the_shell() {
    // Buscar con Ctrl derecho+F; Ctrl+F con el izquierdo es de la shell.
    let mut settings = KeyboardSettings::default();
    settings.set(
        Action::Search,
        vec![Shortcut::pressed(Key::F, Modifiers::CTRL, true)],
    );
    let keymap = Keymap::new(&settings);
    let mut fake = Fake::new();
    fake.key(&keymap, Key::F, Modifiers::CTRL, 1.0);
    assert!(!fake.view.is_searching());
    assert_eq!(fake.sent(), b"\x06");
    let right = KeyPress {
        right_ctrl: true,
        ..press(Key::F, Modifiers::CTRL)
    };
    fake.press(&keymap, right, 1.0);
    assert!(fake.view.is_searching());
    assert!(fake.sent().is_empty());
}

// --- Alt, la tecla Opción de macOS y AltGr ----------------------------------

impl Fake {
    /// Los eventos de un fotograma, en orden, como los da egui-winit; con
    /// Alt (Opción) tratado como en `alt`. Devuelve lo que se envía.
    fn frame(&mut self, alt: AltKeys, end: Modifiers, events: Vec<Event>) -> Vec<u8> {
        let keymap = usual();
        self.frame_with(&keymap, alt, end, events)
    }

    fn frame_with(
        &mut self,
        keymap: &Keymap,
        alt: AltKeys,
        end: Modifiers,
        events: Vec<Event>,
    ) -> Vec<u8> {
        let mut typing = Typing::new(end, false);
        for event in events {
            self.view
                .keyboard_event(keymap, alt, &mut typing, event, 10, 1.0);
        }
        self.sent()
    }

    /// Una tecla con su texto, si lo da, con los modificadores pulsados.
    /// `key` es la tecla que egui deduce del carácter (o la física, si no
    /// tiene tecla propia), y `physical`, la de su posición.
    fn typed(
        &mut self,
        alt: AltKeys,
        key: Key,
        physical: Key,
        modifiers: Modifiers,
        text: Option<&str>,
    ) -> Vec<u8> {
        let mut events = vec![key_event(key, physical, modifiers)];
        events.extend(text.map(|t| Event::Text(t.into())));
        self.frame(alt, modifiers, events)
    }
}

fn key_event(key: Key, physical: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: Some(physical),
        pressed: true,
        repeat: false,
        modifiers,
    }
}

const ALT_SHIFT: Modifiers = Modifiers {
    alt: true,
    ctrl: false,
    shift: true,
    mac_cmd: false,
    command: false,
};

#[test]
fn option_types_the_layout_characters_on_macos() {
    let mut fake = Fake::new();
    let alt = Modifiers::ALT;
    // Un Mac con teclado español: Opción+2 = @, Opción+3 = #, Opción+1 = |,
    // Opción+º = \, Opción+ç = }, Opción+e = €.
    for (key, physical, text) in [
        (Key::Num2, Key::Num2, "@"),
        (Key::Num3, Key::Num3, "#"),
        (Key::Pipe, Key::Num1, "|"),
        (Key::Backslash, Key::Backtick, "\\"),
        (Key::CloseCurlyBracket, Key::Backslash, "}"),
        (Key::OpenBracket, Key::OpenBracket, "["),
        (Key::E, Key::E, "€"),
    ] {
        assert_eq!(
            fake.typed(MAC, key, physical, alt, Some(text)),
            text.as_bytes(),
            "{text}"
        );
    }
    // Con Mayús también (Opción+Mayús+8 = {); y una letra no manda además
    // Esc+letra (Opción+f = ƒ en un teclado estadounidense).
    assert_eq!(
        fake.typed(MAC, Key::Num8, Key::Num8, ALT_SHIFT, Some("{")),
        b"{"
    );
    assert_eq!(
        fake.typed(MAC, Key::F, Key::F, alt, Some("ƒ")),
        "ƒ".as_bytes()
    );
    // Una tecla muerta (Opción+n, la ~ que espera a la siguiente) no manda
    // nada.
    assert!(fake.typed(MAC, Key::N, Key::N, alt, None).is_empty());
    // Las que no escriben siguen llevando Alt, como siempre.
    assert_eq!(
        fake.typed(MAC, Key::Backspace, Key::Backspace, alt, None),
        b"\x1b\x7f"
    );
    assert_eq!(
        fake.typed(MAC, Key::ArrowLeft, Key::ArrowLeft, alt, None),
        b"\x1b[1;3D"
    );
    // Un atajo del terminal con Alt+letra no se queda la tecla en macOS…
    let mut settings = KeyboardSettings::default();
    settings.set(Action::Search, vec![s("Alt+F")]);
    let keymap = Keymap::new(&settings);
    let option_f = |text: &str| vec![key_event(Key::F, Key::F, alt), Event::Text(text.into())];
    assert_eq!(
        fake.frame_with(&keymap, MAC, alt, option_f("ƒ")),
        "ƒ".as_bytes()
    );
    assert!(!fake.view.is_searching());
    // …pero sí con Opción como Meta, o en Windows y Linux.
    for (alt_keys, text) in [(MAC_META, "ƒ"), (LINUX, "f")] {
        assert!(
            fake.frame_with(&keymap, alt_keys, alt, option_f(text))
                .is_empty()
        );
        assert!(fake.view.is_searching(), "{alt_keys:?}");
        fake.view.search = None;
    }
}

#[test]
fn option_as_meta_sends_escape_and_the_key_on_macos() {
    let mut fake = Fake::new();
    let alt = Modifiers::ALT;
    // Opción+b (∫) es Esc b, con su mayúscula si va con Mayús.
    assert_eq!(
        fake.typed(MAC_META, Key::B, Key::B, alt, Some("∫")),
        b"\x1bb"
    );
    assert_eq!(
        fake.typed(MAC_META, Key::B, Key::B, ALT_SHIFT, Some("ı")),
        b"\x1bB"
    );
    // Los números, por su posición, aunque Opción dé ahí otra cosa.
    assert_eq!(
        fake.typed(MAC_META, Key::Num2, Key::Num2, alt, Some("@")),
        b"\x1b2"
    );
    assert_eq!(
        fake.typed(MAC_META, Key::Pipe, Key::Num1, alt, Some("|")),
        b"\x1b1"
    );
    // Los signos, el de la tecla (Opción+. es Esc .: el último argumento).
    assert_eq!(
        fake.typed(MAC_META, Key::Period, Key::Period, alt, Some("…")),
        b"\x1b."
    );
    // Sin Opción, todo como siempre.
    assert_eq!(
        fake.typed(MAC_META, Key::Num2, Key::Num2, Modifiers::NONE, Some("2")),
        b"2"
    );
}

#[test]
fn alt_is_meta_on_windows_and_linux() {
    let mut fake = Fake::new();
    let alt = Modifiers::ALT;
    assert_eq!(fake.typed(LINUX, Key::B, Key::B, alt, Some("b")), b"\x1bb");
    assert_eq!(
        fake.typed(LINUX, Key::B, Key::B, ALT_SHIFT, Some("B")),
        b"\x1bB"
    );
    // Alt+. (el último argumento en bash) y Alt+número (repetir), que antes
    // no enviaban nada.
    assert_eq!(
        fake.typed(LINUX, Key::Period, Key::Period, alt, Some(".")),
        b"\x1b."
    );
    assert_eq!(
        fake.typed(LINUX, Key::Num2, Key::Num2, alt, Some("2")),
        b"\x1b2"
    );
    // Lo que no es ASCII llega tal cual (la ñ de un teclado español no
    // tiene tecla en egui: llega la de su posición).
    assert_eq!(
        fake.typed(LINUX, Key::Semicolon, Key::Semicolon, alt, Some("ñ")),
        "ñ".as_bytes()
    );
    // Si Alt se suelta en el mismo fotograma, el texto va con su tecla: no
    // se escribe además la letra.
    let events = vec![
        key_event(Key::B, Key::B, alt),
        Event::Text("b".into()),
        Event::ModifiersChanged(Modifiers::NONE),
    ];
    assert_eq!(fake.frame(LINUX, Modifiers::NONE, events), b"\x1bb");
}

#[test]
fn altgr_types_its_characters() {
    // AltGr no llega como Alt (winit lo quita en Windows; en Linux es otra
    // tecla): la tecla viene sin modificadores y el carácter, como texto.
    // Teclado español: AltGr+2 = @, AltGr+3 = #, AltGr+e = €, AltGr+` = [,
    // AltGr++ = ], AltGr+º = \, AltGr+1 = |, AltGr+´ = {.
    let mut fake = Fake::new();
    let keymap = Keymap::default();
    for (key, physical, text) in [
        (Key::Num2, Key::Num2, "@"),
        (Key::Num3, Key::Num3, "#"),
        (Key::E, Key::E, "€"),
        (Key::OpenBracket, Key::OpenBracket, "["),
        (Key::CloseBracket, Key::CloseBracket, "]"),
        (Key::Backslash, Key::Backtick, "\\"),
        (Key::Pipe, Key::Num1, "|"),
        (Key::OpenCurlyBracket, Key::Quote, "{"),
    ] {
        for alt in [LINUX, MAC, MAC_META] {
            assert_eq!(
                fake.typed(alt, key, physical, Modifiers::NONE, Some(text)),
                text.as_bytes(),
                "{text} {alt:?}"
            );
        }
        // Ningún atajo de fábrica es una de esas teclas sin modificadores.
        assert_eq!(keymap.lookup(key, Modifiers::NONE, false), None, "{text}");
    }
    // Si el sistema lo presentara como Ctrl+Alt, egui no da el texto: no se
    // envía nada raro (ni Esc ni un carácter de control).
    let ctrl_alt = Modifiers::CTRL | Modifiers::ALT;
    assert!(
        fake.typed(LINUX, Key::Num2, Key::Num2, ctrl_alt, None)
            .is_empty()
    );
    assert_eq!(keymap.lookup(Key::Num2, ctrl_alt, false), None);
}

/// Lo que se teclea con un menú abierto no llega a la shell. El Esc que lo
/// cierra, tampoco: le cambiaría la letra siguiente («eco» saldría «co»).
#[test]
fn an_open_menu_keeps_the_keys() {
    const ENTRY: &str = "Copiar toda la pantalla";
    let escape = |pressed| Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let text = |text: &str| Event::Text(text.into());
    let mut lab = Lab::showing("hola mundo\r\n");
    let pos = lab.at("hola");
    lab.click(pos);
    lab.right_click(pos);
    assert!(lab.sees(ENTRY));
    lab.frame(vec![text("rm")]);
    lab.key(Key::Space);
    lab.key(Key::Enter);
    lab.key(Key::ArrowDown);
    assert!(lab.sees(ENTRY));
    lab.key(Key::Escape);
    assert!(!lab.sees(ENTRY));
    assert_eq!(lab.sent(), b"");
    lab.frame(vec![text("eco")]);
    assert_eq!(lab.sent(), b"eco");

    // Todo en un fotograma: lo de después de cerrarlo ya es de la shell.
    lab.right_click(pos);
    lab.frame(vec![text("no"), escape(true), escape(false), text("sí")]);
    assert_eq!(lab.sent(), "sí".as_bytes());

    // Un menú que se cierra antes de que el terminal vea la tecla.
    let id = egui::Id::unique("otro menú");
    egui::Popup::open_id(&lab.ctx, id);
    lab.frame(vec![]);
    egui::Popup::close_id(&lab.ctx, id);
    lab.frame(vec![escape(true), text("a")]);
    assert_eq!(lab.sent(), b"a");

    // Sin ninguno, el Esc es de la shell, como siempre.
    lab.key(Key::Escape);
    assert_eq!(lab.sent(), b"\x1b");
}

/// Para egui, Intro y Espacio también son clics en quien tiene el teclado: no
/// quitan lo seleccionado, como no lo quita ninguna otra tecla.
#[test]
fn enter_and_space_keep_the_selection() {
    let mut lab = Lab::showing("hola mundo\r\n");
    let pos = lab.at("mundo");
    lab.click(pos);
    lab.view.select_cells((0, 0), (0, 3));
    for key in [Key::A, Key::Space, Key::Enter] {
        lab.key(key);
        let selected = lab.view.selected_text();
        assert_eq!(selected.as_deref(), Some("hola"), "{key:?}");
    }
    // Un clic de verdad, sí.
    lab.wait(1.0);
    lab.click(pos);
    assert_eq!(lab.view.selected_text(), None);
}
