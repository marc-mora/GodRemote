//! Copiar, pegar y los demás atajos del terminal, con un terminal conectado
//! a una shell de mentira y mapas de teclas hechos a propósito (los mismos
//! en los tres sistemas).

use tokio::sync::mpsc;

use super::super::{TermBackend, TermCmd, TermEvent};
use super::*;
use crate::keymap::KeyboardSettings;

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
        self.view.selection = Some(((0, 0), (0, 3)));
    }

    fn key(&mut self, keymap: &Keymap, key: Key, modifiers: Modifiers, now: f64) -> Clip {
        self.press(keymap, press(key, modifiers), now)
    }

    fn press(&mut self, keymap: &Keymap, press: KeyPress, now: f64) -> Clip {
        self.view.key_pressed(keymap, press, 10, now)
    }

    fn clipboard(&mut self, keymap: &Keymap, event: Event, modifiers: Modifiers, now: f64) -> Clip {
        self.view
            .clipboard_event(keymap, event, modifiers, false, now)
    }
}

fn press(key: Key, modifiers: Modifiers) -> KeyPress {
    KeyPress {
        key,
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
    fake.view.selection = Some(((0, 5), (0, 9)));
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
