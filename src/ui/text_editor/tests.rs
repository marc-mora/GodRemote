//! Pruebas de la vista del editor de ficheros remotos: el texto y sus
//! teclas, el maquetado por líneas y lo que la vista pide a la tarea de
//! fondo al guardar. La tarea se sustituye por dos canales.

use std::sync::mpsc::Sender;
use std::time::Instant;

use egui::{Event, Key, Modifiers};
use tokio::sync::mpsc::UnboundedReceiver;

use super::*;
use crate::remote_edit::{EditClient, Loaded};

fn session() -> Session {
    Session {
        name: "web".into(),
        host: "10.0.0.7".into(),
        username: "ana".into(),
        ..Default::default()
    }
}

struct Harness {
    ctx: egui::Context,
    view: TextEditorView,
    cmds: UnboundedReceiver<EditCmd>,
    events: Sender<EditEvent>,
    /// Textos pintados en el último fotograma y dónde.
    texts: Vec<(String, egui::Rect)>,
    /// Lo que se ha copiado al portapapeles.
    copied: Vec<String>,
    time: f64,
    /// Lo ancha que es la ventana.
    width: f32,
    /// Hay una pregunta encima, y si le ha llegado un Escape.
    question: Option<bool>,
}

impl Harness {
    /// Vista recién creada, aún cargando.
    fn loading(path: &str) -> Self {
        let (cmd, cmds) = tokio::sync::mpsc::unbounded_channel();
        let (events, rx) = std::sync::mpsc::channel();
        let client = EditClient { cmd, events: rx };
        Self {
            ctx: egui::Context::default(),
            view: TextEditorView::new(client, path.into(), &session()),
            cmds,
            events,
            texts: vec![],
            copied: vec![],
            time: 0.0,
            width: 1200.0,
            question: None,
        }
    }

    /// Vista con el fichero `bytes` ya cargado y el teclado en el texto.
    fn open(path: &str, bytes: &[u8]) -> Self {
        let mut h = Self::loading(path);
        assert!(matches!(h.sent()[..], [EditCmd::Load]));
        h.load(path, bytes);
        h
    }

    fn load(&mut self, path: &str, bytes: &[u8]) {
        let (text, format) = remote_edit::decode(bytes).unwrap();
        self.event(EditEvent::Loaded(Box::new(Loaded {
            path: path.into(),
            text,
            format,
            stamp: Stamp {
                size: bytes.len() as u64,
                mtime: Some(1_700_000_000),
            },
        })));
        self.settle();
        assert_eq!(self.view.state, EditorState::Ready);
    }

    fn event(&mut self, event: EditEvent) {
        self.events.send(event).unwrap();
    }

    fn frame_with(&mut self, mut events: Vec<Event>, modifiers: Modifiers) {
        self.time += 1.0 / 60.0;
        // Las teclas de control que están pulsadas llegan como un evento más.
        events.insert(0, Event::ModifiersChanged(modifiers));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(self.width, 800.0),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (view, question) = (&mut self.view, &mut self.question);
        let mut output = self.ctx.run_ui(input, |ui| {
            view.ui(ui);
            if let Some(escaped) = question {
                let modal = egui::Modal::new(egui::Id::unique("question"));
                modal.show(ui.ctx(), |ui| {
                    *escaped |= modal::pressed(ui, Key::Escape);
                });
            }
        });
        output.textures_delta.clear();
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.copied.push(text.clone());
            }
        }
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

    fn frame(&mut self) {
        self.frame_with(vec![], Modifiers::NONE);
    }

    /// Unos cuantos fotogramas: lo recién abierto termina de colocarse.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame();
        }
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let event = Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        self.frame_with(vec![event], modifiers);
        self.frame();
    }

    fn type_text(&mut self, text: &str) {
        self.frame_with(vec![Event::Text(text.into())], Modifiers::NONE);
        self.frame();
    }

    /// Pulsa con el ratón sobre el texto pintado `label`.
    fn click(&mut self, label: &str) {
        // (Si está dos veces, el último: el botón, tras una casilla.)
        let pos = self
            .texts
            .iter()
            .rfind(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("no se ve «{label}» entre {:?}", self.painted()))
            .1
            .center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame_with(vec![Event::PointerMoved(pos)], Modifiers::NONE);
        self.frame_with(vec![button(true)], Modifiers::NONE);
        self.frame_with(vec![button(false)], Modifiers::NONE);
        self.settle();
    }

    fn painted(&self) -> Vec<&str> {
        self.texts.iter().map(|(text, _)| text.as_str()).collect()
    }

    fn sees(&self, label: &str) -> bool {
        self.texts.iter().any(|(text, _)| text == label)
    }

    fn sees_part(&self, part: &str) -> bool {
        self.texts.iter().any(|(text, _)| text.contains(part))
    }

    /// Órdenes enviadas a la tarea de fondo desde la última vez.
    fn sent(&mut self) -> Vec<EditCmd> {
        let mut out = vec![];
        while let Ok(cmd) = self.cmds.try_recv() {
            out.push(cmd);
        }
        out
    }

    /// El único guardado pedido desde la última vez: (número, bytes, si
    /// sobrescribe sin mirar).
    fn saved(&mut self) -> (u64, Vec<u8>, bool) {
        match self.sent().as_slice() {
            [
                EditCmd::Save {
                    id,
                    data,
                    expected,
                    overwrite,
                },
            ] => {
                assert!(expected.is_some());
                (*id, data.clone(), *overwrite)
            }
            other => panic!("se esperaba un guardado y hay {} órdenes", other.len()),
        }
    }
}

/// Ctrl, como llega en Linux y Windows.
const CTRL: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: false,
    mac_cmd: false,
    command: true,
};

/// Lleva el cursor al final del texto con el atajo de cada sistema: Ctrl+Fin
/// en Linux y Windows; en macOS egui no mueve nada con Ctrl+Fin y lo hace con
/// Cmd+Flecha abajo.
fn go_to_end(h: &mut Harness) {
    if cfg!(target_os = "macos") {
        let cmd = Modifiers {
            mac_cmd: true,
            command: true,
            ..Modifiers::NONE
        };
        h.key(Key::ArrowDown, cmd);
    } else {
        h.key(Key::End, CTRL);
    }
}

// --- El texto ---------------------------------------------------------------

/// Teclea `typed` en `at` como lo haría el área: adaptado al fichero.
/// Devuelve los bytes puestos.
fn type_at(buffer: &mut EditBuffer, at: usize, typed: &str) -> usize {
    let adapted = buffer.adapt(at, typed);
    buffer.replace(at..at, &adapted);
    adapted.len()
}

#[test]
fn tab_inserts_what_the_file_uses() {
    let mut spaces = EditBuffer::new("a:\n".into(), Indent::Spaces(4), true);
    // Al principio de una línea: una sangría entera.
    assert_eq!(type_at(&mut spaces, 3, "\t"), 4);
    assert_eq!(spaces.text(), "a:\n    ");
    // A media línea: hasta la siguiente parada.
    type_at(&mut spaces, 7, "xy");
    assert_eq!(type_at(&mut spaces, 9, "\t"), 2);
    assert_eq!(spaces.text(), "a:\n    xy  ");
    // Las columnas son caracteres, no bytes.
    let mut two = EditBuffer::new("ñ".into(), Indent::Spaces(2), true);
    assert_eq!(type_at(&mut two, 2, "\t"), 1);
    assert_eq!(two.text(), "ñ ");
    let mut tabs = EditBuffer::new("a".into(), Indent::Tabs, true);
    assert_eq!(type_at(&mut tabs, 0, "\t"), 1);
    assert_eq!(tabs.text(), "\ta");
    // Un tabulador pegado dentro de otro texto no se toca.
    assert_eq!(type_at(&mut spaces, 0, "a\tb"), 3);
    assert!(spaces.text().starts_with("a\tb"));
    assert_eq!(spaces.indent_unit(), "    ");
    assert_eq!(tabs.indent_unit(), "\t");
}

#[test]
fn enter_keeps_the_indentation_and_shift_tab_removes_it() {
    let mut buffer = EditBuffer::new("servidor:\n    puerto: 80".into(), Indent::Spaces(4), true);
    let end = buffer.text().len();
    assert_eq!(type_at(&mut buffer, end, "\n"), 5);
    assert_eq!(buffer.text(), "servidor:\n    puerto: 80\n    ");
    // En una línea sin sangría, solo el salto.
    assert_eq!(type_at(&mut buffer, 9, "\n"), 1);
    assert_eq!(buffer.text(), "servidor:\n\n    puerto: 80\n    ");
    // Con el cursor dentro de la sangría, solo la que queda a su izquierda.
    let mut buffer = EditBuffer::new("\t\tx".into(), Indent::Tabs, true);
    assert_eq!(type_at(&mut buffer, 1, "\n"), 2);
    assert_eq!(buffer.text(), "\t\n\t\tx");

    // Mayús+Tab: un nivel, o lo que haya.
    let buffer = EditBuffer::new("a\n      b\n  c\n\td\n".into(), Indent::Spaces(4), true);
    assert_eq!(buffer.dedent(0), 0..0);
    assert_eq!(buffer.dedent(1), 2..6);
    assert_eq!(buffer.dedent(2), 10..12);
    assert_eq!(buffer.dedent(3), 14..15);
    assert_eq!(buffer.dedent(4), 17..17);
}

#[test]
fn the_buffer_counts_changes_and_keeps_its_lines() {
    let mut buffer = EditBuffer::new("abc".into(), Indent::Spaces(4), true);
    let version = buffer.version;
    let change = buffer.replace(1..1, "ñ🐧\nx");
    assert_eq!(buffer.text(), "añ🐧\nxbc");
    assert!(buffer.version > version);
    assert_eq!(
        change,
        Change {
            at: 1,
            removed: String::new(),
            inserted: "ñ🐧\nx".into()
        }
    );
    assert_eq!(buffer.lines().count(), 2);
    assert_eq!(buffer.lines().range(1, buffer.text().len()), 8..11);
    assert_eq!(buffer.line_start(9), 8);
    let change = buffer.replace(1..9, "");
    assert_eq!(change.removed, "ñ🐧\nx");
    assert_eq!(buffer.text(), "abc");
    assert_eq!(buffer.lines().count(), 1);
    // Lo pegado desde Windows llega con `\r\n`.
    assert_eq!(buffer.adapt(3, "1\r\n2\r3"), "1\n2\n3");
    // En un fichero con finales mezclados no se toca nada.
    let mixed = EditBuffer::new(String::new(), Indent::Tabs, false);
    assert_eq!(mixed.adapt(0, "1\r\n2"), "1\r\n2");
    // El cambio más pequeño entre dos textos, en límites de carácter.
    let buffer = EditBuffer::new("uno ñandú tres".into(), Indent::Tabs, true);
    assert_eq!(buffer.diff("uno ñu tres"), (6..11, 6..7));
    assert_eq!(buffer.diff("uno ñandú tres"), (16..16, 16..16));
    let buffer = EditBuffer::new("aé".into(), Indent::Tabs, true);
    // («é» y «è» empiezan por el mismo byte: no se parte el carácter.)
    assert_eq!(buffer.diff("aè"), (1..3, 1..3));
}

// --- Líneas, resaltado y deshacer -------------------------------------------------

#[test]
fn lines_and_highlighting_follow_every_change() {
    // Un generador fijo: la prueba es siempre la misma.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below.max(1) as u64) as usize
    };
    let pieces = [
        "a",
        "ñ",
        "🐧",
        " ",
        "\n",
        "\n\n",
        "\"",
        "'",
        "#",
        "x=1",
        "\t",
        "if",
        "$V",
        "\\",
        "línea entera con cosas # y comentario\n",
    ];
    let mut buffer = EditBuffer::new(
        (0..40).map(|n| format!("echo \"{n}\" # nota\n")).collect(),
        Indent::Tabs,
        true,
    );
    let mut spans = vec![];
    for round in 0..600 {
        let text = buffer.text().to_string();
        let mut at = next(text.len() + 1);
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        let mut end = if round % 3 == 2 {
            (at + next(30)).min(text.len())
        } else {
            at
        };
        while !text.is_char_boundary(end) {
            end += 1;
        }
        if round % 100 == 99 {
            (at, end) = (0, text.len());
        }
        buffer.replace(at..end, pieces[next(pieces.len())]);
        let text = buffer.text().to_string();
        assert_eq!(*buffer.lines(), Lines::of(&text), "ronda {round}");
        // A veces se miran solo unas líneas de arriba: lo de debajo queda
        // pendiente, y debe salir bien igualmente cuando se pida.
        let lines = buffer.lines().count();
        let upto = if round % 4 == 0 {
            next(lines)
        } else {
            lines - 1
        };
        let (_, _, carry) = buffer.highlighted(upto, Syntax::Shell, &mut spans);
        let carry = carry.to_vec();
        let mut fresh = area::Carries::new(lines);
        let expected = fresh
            .upto(upto, &text, &Lines::of(&text), Syntax::Shell, &mut spans)
            .to_vec();
        assert_eq!(carry, expected, "ronda {round}\n{text:?}");
    }
}

#[test]
fn only_the_lines_that_change_are_highlighted_again() {
    let text: String = (0..500).map(|n| format!("linea {n} = valor\n")).collect();
    let mut buffer = EditBuffer::new(text, Indent::Tabs, true);
    let mut spans = vec![];
    let mut relaid = |buffer: &mut EditBuffer| {
        let last = buffer.lines().count() - 1;
        buffer.highlighted(last, Syntax::Shell, &mut spans);
        buffer.carries.relaid
    };
    assert_eq!(relaid(&mut buffer), 500);
    // Sin cambios no se mira nada.
    assert_eq!(relaid(&mut buffer), 0);
    // Una letra en medio: esa línea (lo que deja abierto no cambia).
    let at = buffer.text().find("linea 250").unwrap();
    buffer.replace(at + 3..at + 3, "X");
    assert_eq!(relaid(&mut buffer), 1);
    // Una línea nueva: la partida y la nueva.
    buffer.replace(at + 4..at + 4, "\n");
    assert_eq!(relaid(&mut buffer), 2);
    // Borrar un bloque de líneas enteras.
    let from = buffer.text().find("linea 100").unwrap();
    let to = buffer.text().find("linea 200").unwrap();
    buffer.replace(from..to, "");
    assert!(relaid(&mut buffer) <= 1);
    // Abrir una cadena cambia lo que recibe todo lo que sigue…
    let at = buffer.text().find("linea 300").unwrap();
    buffer.replace(at..at, "\"");
    let lines = buffer.lines().count();
    let open_line = buffer.lines().line_of(at);
    assert_eq!(relaid(&mut buffer), lines - 1 - open_line);
    // …y al cerrarla dos líneas más abajo, el resto vuelve a lo de antes.
    let close = buffer.text().find("linea 302").unwrap();
    buffer.replace(close..close, "\"");
    assert_eq!(relaid(&mut buffer), lines - 1 - open_line - 2);
    // Otro resaltado: todo de nuevo.
    let last = buffer.lines().count() - 1;
    buffer.highlighted(last, Syntax::Config, &mut spans);
    assert_eq!(buffer.carries.relaid, last);
}

#[test]
fn common_parts_of_two_texts() {
    assert_eq!(common_prefix(b"", b""), 0);
    assert_eq!(common_prefix(b"abc", b"abd"), 2);
    assert_eq!(common_prefix(b"abc", b"abcd"), 3);
    assert_eq!(common_suffix(b"xbc", b"abc"), 2);
    assert_eq!(common_suffix(b"abc", b"zabc"), 3);
    assert_eq!(common_suffix(b"", b"abc"), 0);
    // Más largos que un trozo.
    let a: Vec<u8> = (0..2000).map(|n| (n % 251) as u8).collect();
    let mut b = a.clone();
    assert_eq!(common_prefix(&a, &b), 2000);
    assert_eq!(common_suffix(&a, &b), 2000);
    b[1234] ^= 1;
    assert_eq!(common_prefix(&a, &b), 1234);
    assert_eq!(common_suffix(&a, &b), 2000 - 1235);
    b.insert(0, 7);
    assert_eq!(common_prefix(&a, &b), 0);
    assert_eq!(common_suffix(&a, &b), 2000 - 1235);
}

#[test]
fn words_are_whole_runs_of_letters_or_signs() {
    let text = "  let año_1 = foo(bar);\nsiguiente";
    let (_, next) = area::words_for_tests(text, 0);
    assert_eq!(&text[..next], "  let");
    let (_, next) = area::words_for_tests(text, 5);
    assert_eq!(&text[5..next], " año_1");
    let (previous, _) = area::words_for_tests(text, 13);
    assert_eq!(&text[previous..13], "año_1 ");
    // Al final de una línea, el salto es un paso por sí mismo.
    let end = text.find('\n').unwrap();
    assert_eq!(area::words_for_tests(text, end).1, end + 1);
    assert_eq!(area::words_for_tests(text, end + 1).0, end);
    assert_eq!(area::words_for_tests(text, 0).0, 0);
    assert_eq!(area::words_for_tests(text, text.len()).1, text.len());
}

/// Qué entradas del menú del botón derecho salen y cuáles están activas,
/// según la selección, el portapapeles y si el texto se puede cambiar.
#[test]
fn the_context_menu_enables_what_applies() {
    use area::MenuAction::{Copy, Cut, Paste, SelectAll};
    let state = |selection, clipboard, any_text, editable| area::MenuState {
        selection,
        clipboard,
        any_text,
        editable,
    };

    // Con texto, sin seleccionar nada y con algo en el portapapeles: solo
    // pegar y seleccionar todo.
    let plain = state(false, Some(true), true, true);
    assert_eq!(plain.entries(), vec![Cut, Copy, Paste, SelectAll]);
    assert!(!plain.enabled(Cut) && !plain.enabled(Copy));
    assert!(plain.enabled(Paste) && plain.enabled(SelectAll));

    // Con selección, las cuatro.
    let selected = state(true, Some(true), true, true);
    assert!(
        [Cut, Copy, Paste, SelectAll]
            .iter()
            .all(|action| selected.enabled(*action))
    );

    // Portapapeles vacío: pegar, no.
    let empty = state(true, Some(false), true, true);
    assert!(!empty.enabled(Paste));
    assert!(empty.enabled(Cut) && empty.enabled(Copy));
    // Mientras no se sabe, pegar sigue activo.
    assert!(state(true, None, true, true).enabled(Paste));

    // Un fichero vacío: nada que copiar ni que seleccionar.
    let blank = state(false, Some(true), false, true);
    assert!(!blank.enabled(SelectAll) && !blank.enabled(Copy));
    assert!(blank.enabled(Paste));

    // Un texto de solo lectura no ofrece lo que lo cambiaría.
    let read_only = state(true, Some(true), true, false);
    assert_eq!(read_only.entries(), vec![Copy, SelectAll]);
    assert!(read_only.enabled(Copy) && read_only.enabled(SelectAll));
    assert!(!read_only.enabled(Cut) && !read_only.enabled(Paste));
}

/// Los rectángulos de los textos pintados que son líneas del fichero.
fn painted_lines<'a>(h: &'a Harness, lines: &[&str]) -> Vec<&'a egui::Rect> {
    lines
        .iter()
        .map(|line| {
            &h.texts
                .iter()
                .find(|(text, _)| text == line)
                .unwrap_or_else(|| panic!("no se ve {line:?} entre {:?}", h.painted()))
                .1
        })
        .collect()
}

#[test]
fn every_line_is_painted_on_its_own_row_of_the_same_height() {
    let text = "uno\n\tdos ñandú 🐧 中文\n\"cadena\nabierta\" # nota\nfin";
    let h = Harness::open("/tmp/a.sh", text.as_bytes());
    let rects = painted_lines(
        &h,
        &[
            "uno",
            "\tdos ñandú 🐧 中文",
            "\"cadena",
            "abierta\" # nota",
            "fin",
        ],
    );
    let height = rects[0].height();
    for pair in rects.windows(2) {
        assert!(
            (pair[1].top() - pair[0].top() - height).abs() < 0.01,
            "{rects:?}"
        );
        assert!((pair[1].left() - pair[0].left()).abs() < 0.01);
    }
    // Las líneas que no se ven no se maquetan ni se pintan.
    let long: String = (1..=5000).map(|n| format!("línea {n}\n")).collect();
    let h = Harness::open("/tmp/largo.txt", long.as_bytes());
    assert!(h.sees("línea 1") && h.sees("línea 20"));
    assert!(!h.sees_part("línea 200"), "{:?}", h.painted());
    let painted = h
        .texts
        .iter()
        .filter(|(t, _)| t.starts_with("línea "))
        .count();
    assert!(painted < 100, "{painted}");
}

// --- La vista ---------------------------------------------------------------

#[test]
fn keys_and_the_clipboard_move_select_and_edit() {
    let mut h = Harness::open("/tmp/notas.txt", b"uno dos\ntres\ncuatro\n");
    let shift_ctrl = Modifiers {
        shift: true,
        ..CTRL
    };
    // Mayús+Fin selecciona hasta el final de la línea, y se corta.
    h.key(Key::End, Modifiers::SHIFT);
    assert_eq!(h.view.selection, 0..7);
    h.frame_with(vec![Event::Cut], Modifiers::NONE);
    h.frame();
    assert_eq!(h.copied, ["uno dos"]);
    assert_eq!(h.view.text(), "\ntres\ncuatro\n");
    // Pegar va donde está el cursor (con sus `\r\n` arreglados).
    h.frame_with(vec![Event::Paste("uno\r\ndos".into())], Modifiers::NONE);
    h.frame();
    assert_eq!(h.view.text(), "uno\ndos\ntres\ncuatro\n");
    // De palabra en palabra, seleccionando, y copiar.
    h.key(Key::Home, CTRL);
    h.key(Key::ArrowRight, shift_ctrl);
    assert_eq!(h.view.selection, 0..3);
    h.frame_with(vec![Event::Copy], Modifiers::NONE);
    assert_eq!(h.copied.last().map(String::as_str), Some("uno"));
    // Una flecha sola deja la selección en uno de sus extremos.
    h.key(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(h.view.selection, 3..3);
    // Ctrl+Retroceso borra la palabra; Supr, la letra siguiente (el salto).
    h.key(Key::Backspace, CTRL);
    assert_eq!(h.view.text(), "\ndos\ntres\ncuatro\n");
    h.key(Key::Delete, Modifiers::NONE);
    assert_eq!(h.view.text(), "dos\ntres\ncuatro\n");
    // Abajo conserva la columna (o lo más cerca que se pueda).
    h.key(Key::End, Modifiers::NONE);
    h.key(Key::ArrowDown, Modifiers::NONE);
    assert!(h.sees("Lín. 2, col. 4"), "{:?}", h.painted());
    h.key(Key::ArrowDown, Modifiers::NONE);
    assert!(h.sees("Lín. 3, col. 4"), "{:?}", h.painted());
    // Varias líneas seleccionadas: Tab las sangra todas y Mayús+Tab quita
    // lo sangrado.
    h.key(Key::Home, CTRL);
    h.key(Key::ArrowDown, Modifiers::SHIFT);
    h.key(Key::ArrowDown, Modifiers::SHIFT);
    h.key(Key::End, Modifiers::SHIFT);
    h.key(Key::Tab, Modifiers::NONE);
    assert_eq!(h.view.text(), "    dos\n    tres\n    cuatro\n");
    assert_eq!(h.view.selection, 0..27);
    h.key(Key::Tab, Modifiers::SHIFT);
    assert_eq!(h.view.text(), "dos\ntres\ncuatro\n");
    // Y todo se deshace paso a paso.
    h.key(Key::Z, CTRL);
    assert_eq!(h.view.text(), "    dos\n    tres\n    cuatro\n");
    h.key(Key::A, CTRL);
    assert_eq!(h.view.selection, 0..h.view.text().len());
    // Lo tecleado sustituye a lo seleccionado.
    h.type_text("fin");
    assert_eq!(h.view.text(), "fin");
}

#[test]
fn the_mouse_places_the_cursor_and_selects() {
    let mut h = Harness::open("/tmp/notas.txt", b"primera linea\nsegunda linea\n");
    let rect = *painted_lines(&h, &["segunda linea"])[0];
    let at = |column: f32| egui::pos2(rect.left() + rect.width() * column / 13.0, rect.center().y);
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    // Pulsar entre dos letras pone ahí el cursor.
    h.frame_with(vec![Event::PointerMoved(at(8.0))], Modifiers::NONE);
    h.frame_with(vec![press(at(8.0), true)], Modifiers::NONE);
    h.frame_with(vec![press(at(8.0), false)], Modifiers::NONE);
    h.settle();
    assert!(h.sees("Lín. 2, col. 9"), "{:?}", h.painted());
    // Arrastrar selecciona.
    h.time += 1.0;
    h.frame_with(vec![press(at(0.0), true)], Modifiers::NONE);
    h.frame_with(vec![Event::PointerMoved(at(7.0))], Modifiers::NONE);
    h.frame_with(vec![press(at(7.0), false)], Modifiers::NONE);
    h.settle();
    assert_eq!(&h.view.text()[h.view.selection.clone()], "segunda");
    // Doble clic, la palabra.
    h.time += 1.0;
    for pressed in [true, false, true, false] {
        h.frame_with(vec![press(at(10.0), pressed)], Modifiers::NONE);
    }
    h.settle();
    assert_eq!(&h.view.text()[h.view.selection.clone()], "linea");
}

#[test]
fn undo_keeps_the_changes_not_copies_of_the_text() {
    let mut buffer = EditBuffer::new("x".repeat(1_000_000), Indent::Tabs, true);
    let mut area = Area::default();
    area.reset(buffer.text());
    // Lo tecleado seguido es un solo paso; tras una pausa, otro.
    for (n, time) in [(0, 0.0), (1, 0.3), (2, 0.6), (3, 3.0)] {
        area.edit(&mut buffer, n..n, "a", Kind::Typing, time);
    }
    assert_eq!(area.history.size(), (2, 4));
    // El retroceso seguido, también.
    area.edit(&mut buffer, 3..4, "", Kind::Backspace, 3.1);
    area.edit(&mut buffer, 2..3, "", Kind::Backspace, 3.2);
    assert_eq!(area.history.size().0, 3);
    area.undo(&mut buffer);
    assert!(buffer.text().starts_with("aaaax"));
    area.undo(&mut buffer);
    assert!(buffer.text().starts_with("aaax"));
    area.redo(&mut buffer);
    assert!(buffer.text().starts_with("aaaax"));
    // Cambiar mucho texto muchas veces no guarda copias enteras: como
    // mucho lo que cabe en el límite, olvidando lo más antiguo.
    for round in 0..100 {
        let fill = if round % 2 == 0 { "y" } else { "x" };
        let all = 0..buffer.text().len();
        area.edit(&mut buffer, all, &fill.repeat(1_000_000), Kind::Other, 10.0);
    }
    let (steps, bytes) = area.history.size();
    assert!(bytes <= area::History::MAX_BYTES, "{bytes}");
    assert!(steps < 100, "{steps}");
    area.undo(&mut buffer);
    assert!(buffer.text().starts_with('y'));
}

#[test]
fn a_file_is_loaded_shown_and_typed_into() {
    let mut h = Harness::loading("/etc/app/app.conf");
    h.frame();
    assert!(h.sees("Conectando…"), "{:?}", h.painted());
    h.event(EditEvent::Status("Autenticando…".into()));
    h.frame();
    assert!(h.sees("Autenticando…"));
    assert!(!h.view.is_modified());
    assert!(matches!(h.sent()[..], [EditCmd::Load]));

    h.load("/etc/app/app.conf", b"[servidor]\npuerto = 8080\n");
    assert_eq!(h.view.text(), "[servidor]\npuerto = 8080\n");
    assert_eq!(h.view.syntax(), Syntax::Config);
    assert_eq!(h.view.file_name(), "app.conf");
    assert_eq!(h.view.tab_icon(), "📝");
    assert!(h.sees("📝 /etc/app/app.conf"), "{:?}", h.painted());
    assert!(h.sees("Sin cambios"));
    assert!(h.sees("Lín. 1, col. 1"));
    assert!(h.sees("3 líneas"));
    assert!(h.sees("UTF-8") && h.sees("LF"));
    // Los números de línea.
    for number in ["1", "2", "3"] {
        assert!(h.sees(number), "{number}");
    }

    // El teclado va al texto sin tener que pulsar en él.
    h.type_text("# ");
    assert_eq!(h.view.text(), "# [servidor]\npuerto = 8080\n");
    assert!(h.view.is_modified());
    assert_eq!(h.view.tab_icon(), "📝 •");
    assert!(h.sees("Modificado"));
    assert!(h.sees("Lín. 1, col. 3"));
    h.key(Key::ArrowDown, Modifiers::NONE);
    h.key(Key::End, Modifiers::NONE);
    assert!(h.sees("Lín. 2, col. 14"), "{:?}", h.painted());
    h.key(Key::Enter, Modifiers::NONE);
    h.type_text("nombre = web");
    assert_eq!(h.view.text(), "# [servidor]\npuerto = 8080\nnombre = web\n");
    assert!(h.sees("4 líneas"));
    // Deshacer lo tecleado deja el fichero como estaba: ya no hay cambios.
    h.view.set_text("[servidor]\npuerto = 8080\n");
    h.frame();
    assert!(!h.view.is_modified());
    assert_eq!(h.view.tab_icon(), "📝");
}

#[test]
fn undo_and_redo_walk_back_and_forth_through_what_was_typed() {
    let mut h = Harness::open("/etc/motd", b"hola\n");
    h.key(Key::End, Modifiers::NONE);
    h.type_text(" mundo");
    // egui anota un punto al que volver cuando el texto lleva un rato quieto.
    let pause = |h: &mut Harness| {
        h.time += 2.0;
        h.settle();
    };
    pause(&mut h);
    h.type_text("!");
    pause(&mut h);
    assert_eq!(h.view.text(), "hola mundo!\n");
    h.key(Key::Z, CTRL);
    assert_eq!(h.view.text(), "hola mundo\n");
    h.key(Key::Z, CTRL);
    assert_eq!(h.view.text(), "hola\n");
    // Deshecho todo, vuelve a ser el fichero del servidor.
    assert!(!h.view.is_modified());
    assert_eq!(h.view.tab_icon(), "📝");
    // Rehacer: Ctrl+Mayús+Z o Ctrl+Y.
    let ctrl_shift = Modifiers {
        shift: true,
        ..CTRL
    };
    h.key(Key::Z, ctrl_shift);
    assert_eq!(h.view.text(), "hola mundo\n");
    h.key(Key::Y, CTRL);
    assert_eq!(h.view.text(), "hola mundo!\n");
    assert!(h.view.is_modified());
    // Una recarga empieza un historial nuevo: no se deshace hacia el texto
    // de antes.
    h.view.reload();
    h.load("/etc/motd", b"otro\n");
    h.key(Key::Z, CTRL);
    assert_eq!(h.view.text(), "otro\n");
}

#[test]
fn tab_and_enter_follow_the_indentation_of_the_file() {
    let mut h = Harness::open(
        "/srv/compose.yml",
        b"servicios:\n  web:\n    imagen: nginx\n",
    );
    assert_eq!(h.view.syntax(), Syntax::Yaml);
    assert_eq!(h.view.indent(), Indent::Spaces(2));
    h.view.go_to_line(3, 99);
    h.frame();
    h.key(Key::Enter, Modifiers::NONE);
    h.type_text("puertos:");
    h.key(Key::Enter, Modifiers::NONE);
    h.key(Key::Tab, Modifiers::NONE);
    h.type_text("- 80");
    assert_eq!(
        h.view.text(),
        "servicios:\n  web:\n    imagen: nginx\n    puertos:\n      - 80\n"
    );
    // Mayús+Tab quita un nivel.
    h.key(Key::Tab, Modifiers::SHIFT);
    assert!(
        h.view.text().ends_with("\n    - 80\n"),
        "{:?}",
        h.view.text()
    );

    // Un fichero con tabuladores recibe tabuladores…
    let mut h = Harness::open("/etc/nginx/nginx.conf", b"http {\n\tserver {\n\t}\n}\n");
    assert_eq!(h.view.indent(), Indent::Tabs);
    h.key(Key::Tab, Modifiers::NONE);
    assert!(h.view.text().starts_with("\thttp {"));
    // …y uno sin sangría, la habitual de su tipo.
    let h = Harness::open("/tmp/Makefile", b"all:\n");
    assert_eq!(h.view.indent(), Indent::Tabs);
    let h = Harness::open("/tmp/nota.sh", b"echo hola\n");
    assert_eq!(h.view.indent(), Indent::Spaces(4));
    assert_eq!(h.view.syntax(), Syntax::Shell);
}

#[test]
fn saving_sends_the_file_as_it_was_written() {
    let mut h = Harness::open("/etc/app.ini", b"\xEF\xBB\xBFa=1\r\nb=2\r\n");
    assert_eq!(h.view.text(), "a=1\nb=2\n");
    assert!(
        h.sees("UTF-8 con BOM") && h.sees("CRLF"),
        "{:?}",
        h.painted()
    );
    // Sin cambios no se envía nada.
    h.key(Key::S, CTRL);
    assert!(h.sent().is_empty());
    assert!(h.sees("No hay cambios que guardar"));

    go_to_end(&mut h);
    h.type_text("c=3");
    h.key(Key::Enter, Modifiers::NONE);
    h.key(Key::S, CTRL);
    let (id, data, overwrite) = h.saved();
    assert_eq!(data, b"\xEF\xBB\xBFa=1\r\nb=2\r\nc=3\r\n");
    assert!(!overwrite);
    assert!(h.view.is_saving());
    assert!(h.sees("Guardando…"));
    // Mientras se guarda, otro Ctrl+S no repite el envío.
    h.key(Key::S, CTRL);
    assert!(h.sent().is_empty());
    // Se sigue escribiendo mientras tanto: eso queda sin guardar.
    h.type_text("d");
    let stamp = Stamp {
        size: data.len() as u64,
        mtime: Some(1_700_000_100),
    };
    h.event(EditEvent::Saved {
        id,
        stamp,
        in_place: None,
    });
    h.settle();
    assert!(!h.view.is_saving());
    assert!(h.view.is_modified());
    assert!(h.sees("Modificado"));
    // El siguiente guardado ya se compara con el fichero recién escrito.
    h.key(Key::S, CTRL);
    match h.sent().as_slice() {
        [EditCmd::Save { expected, data, .. }] => {
            assert_eq!(*expected, Some(stamp));
            assert_eq!(data, b"\xEF\xBB\xBFa=1\r\nb=2\r\nc=3\r\nd");
        }
        _ => panic!("se esperaba un guardado"),
    }
    h.event(EditEvent::Saved {
        id: id + 1,
        stamp,
        in_place: Some("el servidor no deja renombrar sobre él (permiso denegado)".into()),
    });
    h.settle();
    assert!(!h.view.is_modified());
    assert!(h.sees_part("Guardado a las "), "{:?}", h.painted());
    // Si no se pudo sustituir el fichero, se dice.
    assert!(
        h.sees_part("Guardado sobrescribiendo el fichero")
            && h.sees_part("el servidor no deja renombrar"),
        "{:?}",
        h.painted()
    );
    // La respuesta de un guardado que no es el último se ignora.
    h.event(EditEvent::Saved {
        id: 99,
        stamp,
        in_place: None,
    });
    h.settle();
    assert!(!h.view.is_modified());
}

/// Un fichero abierto como root lo dice siempre, y si se queda sin permiso no se
/// pierde lo escrito.
#[test]
fn a_root_file_says_it_all_the_time() {
    const MARK: &str = "⚠ como root";
    let mut h = Harness::loading("/etc/shadow");
    h.settle();
    assert!(!h.sees(MARK) && h.view.root_hint().is_none());
    h.view.as_root = true;
    h.settle();
    assert!(h.sees(MARK), "también mientras se abre");
    h.load("/etc/shadow", b"root:*\n");
    assert!(h.sees(MARK));
    assert_eq!(h.view.tab_icon(), "⚠ root 📝");
    assert_eq!(
        h.view.root_hint().as_deref(),
        Some("Como root: ana@10.0.0.7:22 · /etc/shadow")
    );
    // Entera y sin nada encima, por estrecha que sea la ventana y diga lo que
    // diga la cabecera.
    let mark_is_clear = |h: &mut Harness| {
        for width in [1000.0, 900.0, 860.0, 820.0, 780.0, 700.0, 500.0, 1200.0] {
            h.width = width;
            h.settle();
            let mark = h.texts.iter().find(|(text, _)| text == MARK).unwrap().1;
            assert!(mark.left() >= 0.0 && mark.right() < width, "{mark:?}");
            let others = h.texts.iter().filter(|(text, _)| text != MARK);
            for (text, place) in others {
                assert!(!place.intersects(mark), "«{text}» a {width}: {place:?}");
            }
        }
    };
    mark_is_clear(&mut h);
    // El mismo fichero con el usuario es otra pestaña.
    let id = h.view.session;
    assert!(h.view.is_file(id, "/etc/shadow", true) && !h.view.is_file(id, "/etc/shadow", false));

    h.type_text("x");
    assert_eq!(h.view.tab_icon(), "⚠ root 📝 •");
    h.sent();
    h.event(EditEvent::RootLost("Se ha perdido la conexión".into()));
    h.settle();
    assert!(
        h.sees_part("Se ha perdido la conexión, y este fichero estaba abierto como root"),
        "{:?}",
        h.painted()
    );
    assert!(h.view.is_modified() && h.view.text().starts_with('x') && h.sent().is_empty());

    // Lo que haya que contar del guardado se ve, aunque fuera para cerrar.
    let done = |id| EditEvent::Saved {
        id,
        stamp: Stamp {
            size: 8,
            mtime: None,
        },
        in_place: None,
    };
    h.view.save_and_close();
    let (id, ..) = h.saved();
    h.event(EditEvent::Notice("Guardado, pero…".into()));
    h.event(done(id));
    h.settle();
    assert!(h.sees("Guardado, pero…") && !h.view.is_modified());
    assert!(!h.view.close_requested);
    assert!(h.sees_part("Guardado a las"), "{:?}", h.painted());
    mark_is_clear(&mut h);
    // Y no se arrastra al siguiente.
    h.type_text("y");
    h.view.save_and_close();
    let (id, ..) = h.saved();
    h.event(done(id));
    h.settle();
    assert!(!h.sees("Guardado, pero…") && h.view.close_requested);
}

#[test]
fn a_file_changed_on_the_server_asks_what_to_do() {
    let mut h = Harness::open("/etc/hosts", b"127.0.0.1 localhost\n");
    h.type_text("# mío\n");
    let conflict = |h: &mut Harness| {
        h.key(Key::S, CTRL);
        let (id, _, overwrite) = h.saved();
        assert!(!overwrite);
        h.event(EditEvent::Changed {
            id,
            remote: Some(Stamp {
                size: 4096,
                mtime: Some(1_700_009_999),
            }),
        });
        h.settle();
        assert!(h.view.has_conflict());
        assert!(
            h.sees("El fichero ha cambiado en el servidor"),
            "{:?}",
            h.painted()
        );
        assert!(h.sees_part("Ahora: 4,0 kB, del ") && h.sees_part("Al cargarlo: "));
    };

    // Cancelar: todo sigue como estaba, con los cambios sin guardar.
    conflict(&mut h);
    assert!(h.sees_part("Al cargarlo: 20 B, del "), "{:?}", h.painted());
    // (Con la pregunta en pantalla, los atajos no hacen nada.)
    h.key(Key::S, CTRL);
    assert!(h.sent().is_empty());
    h.click("Cancelar");
    assert!(!h.view.has_conflict() && h.view.is_modified());
    assert!(h.sent().is_empty());
    assert_eq!(h.view.text(), "# mío\n127.0.0.1 localhost\n");
    // (Y Escape hace lo mismo.)
    conflict(&mut h);
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.view.has_conflict() && h.sent().is_empty());

    // Sobrescribir: se vuelve a enviar, sin comprobar.
    conflict(&mut h);
    h.click("Sobrescribir");
    let (id, data, overwrite) = h.saved();
    assert!(overwrite);
    assert_eq!(data, "# mío\n127.0.0.1 localhost\n".as_bytes());
    h.event(EditEvent::Saved {
        id,
        stamp: Stamp {
            size: 27,
            mtime: None,
        },
        in_place: None,
    });
    h.settle();
    assert!(!h.view.is_modified());

    // Recargar: se pide el fichero y lo local se pierde.
    h.type_text("otra cosa");
    conflict(&mut h);
    h.click("Recargar");
    assert!(matches!(h.sent()[..], [EditCmd::Load]));
    h.load("/etc/hosts", b"10.0.0.1 nuevo\n");
    assert_eq!(h.view.text(), "10.0.0.1 nuevo\n");
    assert!(!h.view.is_modified());
    assert!(h.sees("Recargado del servidor"));

    // Si el fichero ha desaparecido, se dice.
    h.type_text("x");
    h.key(Key::S, CTRL);
    let (id, ..) = h.saved();
    h.event(EditEvent::Changed { id, remote: None });
    h.settle();
    assert!(h.sees_part("Ya no existe"), "{:?}", h.painted());
}

#[test]
fn a_failed_save_keeps_the_text_and_can_be_retried() {
    let mut h = Harness::open("/etc/motd", b"hola\n");
    h.type_text("adiós ");
    h.key(Key::S, CTRL);
    let (id, ..) = h.saved();
    h.event(EditEvent::SaveFailed {
        id,
        failure: Failure {
            message: "La conexión no responde".into(),
            connection: true,
            rejected: false,
        },
    });
    h.settle();
    assert_eq!(h.view.text(), "adiós hola\n");
    assert!(h.view.is_modified() && !h.view.is_saving());
    assert_eq!(
        h.view.save_error().map(|f| f.message.as_str()),
        Some("La conexión no responde")
    );
    assert!(
        h.sees_part("No se pudo guardar: La conexión no responde"),
        "{:?}",
        h.painted()
    );
    assert!(h.sees_part("El texto sigue aquí"));
    // El punto de la pestaña lo dice: sin conexión.
    let visuals = egui::Visuals::dark();
    assert_eq!(h.view.tab_color(&visuals), visuals.error_fg_color);

    // Una copia en este equipo, con el formato del fichero.
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("motd");
    h.view.save_copy_to(&copy);
    assert_eq!(std::fs::read(&copy).unwrap(), "adiós hola\n".as_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    h.settle();
    assert!(h.sees_part("Copia guardada en "), "{:?}", h.painted());
    assert!(h.view.is_modified());
    h.view.save_copy_to(&dir.path().join("no/existe/motd"));
    assert!(
        matches!(h.view.notice(), Some((text, true)) if text.contains("No se pudo guardar la copia"))
    );

    // Reintentar vuelve a enviarlo.
    h.click("⟳ Reintentar");
    let (id, data, _) = h.saved();
    assert_eq!(data, "adiós hola\n".as_bytes());
    h.event(EditEvent::Saved {
        id,
        stamp: Stamp {
            size: 12,
            mtime: Some(5),
        },
        in_place: None,
    });
    h.settle();
    assert!(!h.view.is_modified() && h.view.save_error().is_none());
    assert_eq!(h.view.tab_color(&visuals), crate::theme::ok_color());
}

#[test]
fn a_file_that_cannot_be_loaded_says_why() {
    let mut h = Harness::loading("/var/lib/datos.bin");
    let rejected = remote_edit::Rejected::Binary.message();
    h.event(EditEvent::LoadFailed(Failure {
        message: rejected.clone(),
        connection: false,
        rejected: true,
    }));
    h.settle();
    assert!(matches!(h.view.state, EditorState::Failed(_)));
    assert!(
        h.sees("No se pudo abrir /var/lib/datos.bin"),
        "{:?}",
        h.painted()
    );
    assert!(h.sees_part("«📝 Editar»"));
    // Lo que no es texto no se reintenta.
    assert!(!h.sees("⟳ Reintentar"));
    assert!(!h.view.is_modified());

    // Un fallo de conexión sí.
    let mut h = Harness::loading("/etc/hosts");
    h.sent();
    h.event(EditEvent::LoadFailed(Failure {
        message: "Tiempo de espera agotado".into(),
        connection: true,
        rejected: false,
    }));
    h.settle();
    assert!(h.sees("Tiempo de espera agotado"));
    h.click("⟳ Reintentar");
    assert!(matches!(h.sent()[..], [EditCmd::Load]));
    assert!(matches!(h.view.state, EditorState::Loading(_)));
    h.load("/etc/hosts", b"::1 localhost\n");
    assert_eq!(h.view.text(), "::1 localhost\n");

    // Una recarga que falla no se lleva el texto.
    h.type_text("x");
    h.view.reload();
    // Mientras se recarga no se guarda: lo escrito se va a sustituir.
    h.key(Key::S, CTRL);
    assert!(matches!(h.sent()[..], [EditCmd::Load]));
    h.event(EditEvent::LoadFailed(Failure {
        message: "sin red".into(),
        connection: true,
        rejected: false,
    }));
    h.settle();
    assert_eq!(h.view.state, EditorState::Ready);
    assert_eq!(h.view.text(), "x::1 localhost\n");
    assert!(h.sees("No se pudo recargar: sin red"));
}

#[test]
fn search_walks_the_matches_and_counts_them() {
    let text = "listen 80;\n# Listen aquí\nserver {\n    listen 443;\n}\n";
    let mut h = Harness::open("/etc/nginx/sites/web", text.as_bytes());
    h.key(Key::F, CTRL);
    assert!(h.sees("Buscar:"), "{:?}", h.painted());
    h.type_text("listen");
    assert!(h.sees("3 coincidencias"), "{:?}", h.painted());
    // Intro: la siguiente desde el cursor (que está al principio).
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.sees("1 de 3"), "{:?}", h.painted());
    assert_eq!(h.view.selection, 0..6);
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.sees("2 de 3"));
    assert_eq!(h.view.selection, 13..19);
    h.key(Key::Enter, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    // Da la vuelta.
    assert!(h.sees("1 de 3"));
    // Mayús+Intro y Mayús+F3: la anterior.
    h.key(Key::Enter, Modifiers::SHIFT);
    assert!(h.sees("3 de 3"));
    h.key(Key::F3, Modifiers::SHIFT);
    assert!(h.sees("2 de 3"));
    h.key(Key::F3, Modifiers::NONE);
    assert!(h.sees("3 de 3"));
    assert!(h.sees("Lín. 4, col. 11"), "{:?}", h.painted());
    // Lo buscado no ha cambiado el texto.
    assert_eq!(h.view.text(), text);
    assert!(!h.view.is_modified());

    // Distinguiendo mayúsculas hay una menos.
    h.view.search.case_sensitive = true;
    h.settle();
    assert!(h.sees("2 coincidencias"), "{:?}", h.painted());
    h.view.search.case_sensitive = false;
    h.view.search.query = "no está".into();
    h.settle();
    assert!(h.sees("Sin coincidencias"));
    h.key(Key::Enter, Modifiers::NONE);
    assert!(h.sees("Sin coincidencias"));

    // Escape cierra la barra y devuelve el teclado al texto, con lo
    // encontrado seleccionado.
    h.view.search.query = "listen".into();
    h.settle();
    h.key(Key::F3, Modifiers::NONE);
    assert!(h.sees("3 de 3"), "{:?}", h.painted());
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.sees("Buscar:"));
    // (En bytes: la «í» de antes ocupa dos.)
    assert_eq!(h.view.selection, 39..45);
    // Con algo seleccionado, al volver a buscar se propone eso…
    h.view.search.query.clear();
    h.key(Key::F, CTRL);
    assert_eq!(h.view.search.query, "listen");
    h.key(Key::Escape, Modifiers::NONE);
    // …y lo que se teclea lo sustituye.
    h.type_text("X");
    assert!(h.view.text().contains("    X 443;"), "{:?}", h.view.text());
}

#[test]
fn replace_changes_one_match_or_all() {
    let mut h = Harness::open("/etc/app.env", b"HOST=a\nPUERTO=a\nRUTA=/a/a\n");
    h.key(Key::F, CTRL);
    h.type_text("a");
    h.view.search.replace = true;
    h.view.search.replacement = "bb".into();
    h.view.search.case_sensitive = true;
    h.settle();
    assert!(h.sees("4 coincidencias"), "{:?}", h.painted());
    assert!(h.sees("Reemplazar por:"));
    // La primera vez solo va a la coincidencia.
    h.click("Reemplazar");
    assert_eq!(h.view.text(), "HOST=a\nPUERTO=a\nRUTA=/a/a\n");
    h.click("Reemplazar");
    assert_eq!(h.view.text(), "HOST=bb\nPUERTO=a\nRUTA=/a/a\n");
    assert!(h.sees("1 de 3"), "{:?}", h.painted());
    h.click("Reemplazar todo");
    assert_eq!(h.view.text(), "HOST=bb\nPUERTO=bb\nRUTA=/bb/bb\n");
    assert!(h.sees("3 coincidencias reemplazadas"), "{:?}", h.painted());
    assert!(h.view.is_modified());
    assert!(h.sees("Sin coincidencias"));
    // Reemplazar por algo que contiene lo buscado no entra en bucle.
    h.view.search.query = "b".into();
    h.view.search.replacement = "bb".into();
    assert_eq!(h.view.replace_all(), 8);
    assert_eq!(h.view.text(), "HOST=bbbb\nPUERTO=bbbb\nRUTA=/bbbb/bbbb\n");
}

#[test]
fn go_to_line_moves_the_cursor() {
    let text: String = (1..=300).map(|n| format!("línea {n}\n")).collect();
    let mut h = Harness::open("/tmp/largo.txt", text.as_bytes());
    assert!(h.sees("301 líneas"));
    // La 250 no cabe en pantalla: no está pintada.
    assert!(!h.sees("250"));
    h.key(Key::G, CTRL);
    assert!(h.sees("Ir a la línea:"), "{:?}", h.painted());
    h.type_text("250");
    h.key(Key::Enter, Modifiers::NONE);
    h.settle();
    assert!(!h.sees("Ir a la línea:"));
    assert!(h.sees("Lín. 250, col. 1"), "{:?}", h.painted());
    // La vista se ha desplazado hasta ella.
    assert!(h.sees("250") && !h.sees("1"), "{:?}", h.painted());
    h.type_text("» ");
    assert!(h.view.text().contains("\n» línea 250\n"));
    // Con columna, y más allá del final.
    h.view.go_to_line(2, 4);
    h.settle();
    assert!(h.sees("Lín. 2, col. 4"));
    h.type_text("_");
    assert!(h.view.text().starts_with("línea 1\nlín_ea 2\n"));
    h.view.go_to_line(9999, 1);
    h.settle();
    assert!(h.sees("Lín. 301, col. 1"), "{:?}", h.painted());
    h.view.go_to_line(0, 0);
    h.settle();
    assert!(h.sees("Lín. 1, col. 1"));
}

#[test]
fn closing_with_changes_saves_first_or_discards() {
    let mut h = Harness::open("/etc/motd", b"hola\n");
    // Sin cambios, guardar y cerrar es cerrar.
    h.view.save_and_close();
    assert!(h.view.close_requested && h.sent().is_empty());
    h.view.close_requested = false;

    h.type_text("x");
    h.view.save_and_close();
    let (id, ..) = h.saved();
    assert!(!h.view.close_requested);
    // Si el guardado falla, la pestaña no se cierra.
    h.event(EditEvent::SaveFailed {
        id,
        failure: Failure {
            message: "permiso denegado".into(),
            connection: false,
            rejected: false,
        },
    });
    h.settle();
    assert!(!h.view.close_requested && h.view.is_modified());
    // Ni después, cuando se consiga guardar por otro camino.
    h.key(Key::S, CTRL);
    let (id, ..) = h.saved();
    let stamp = Stamp {
        size: 6,
        mtime: None,
    };
    h.event(EditEvent::Saved {
        id,
        stamp,
        in_place: None,
    });
    h.settle();
    assert!(!h.view.close_requested && !h.view.is_modified());

    h.type_text("y");
    h.view.save_and_close();
    let (id, ..) = h.saved();
    h.event(EditEvent::Saved {
        id,
        stamp,
        in_place: None,
    });
    h.settle();
    assert!(h.view.close_requested);

    // Descartar: los cambios dejan de contar… hasta que se vuelva a escribir.
    h.type_text("z");
    assert!(h.view.is_modified());
    h.view.discard();
    assert!(!h.view.is_modified());
    h.type_text("w");
    assert!(h.view.is_modified());
}

#[test]
fn odd_files_are_shown_without_trouble() {
    let long_line = "x".repeat(remote_edit::MAX_LINE_BYTES);
    let samples: Vec<Vec<u8>> = vec![
        vec![],
        b"\n".to_vec(),
        b"sin salto final".to_vec(),
        "ñandú 🐧 中文 e\u{301}\n\t\tdos\n".as_bytes().to_vec(),
        b"mezcla\r\nde\nfinales\r\n".to_vec(),
        b"control \x1b[31m rojo \x07 \x08\n".to_vec(),
        format!("{long_line}\n\"sin cerrar\n'tampoco\n").into_bytes(),
        "\"\"\"\n".repeat(200).into_bytes(),
    ];
    for bytes in samples {
        for name in ["a.sh", "a.yml", "a.json", "a.conf", "Dockerfile", "a.txt"] {
            let mut h = Harness::open(&format!("/tmp/{name}"), &bytes);
            go_to_end(&mut h);
            h.type_text("é");
            h.key(Key::Enter, Modifiers::NONE);
            h.key(Key::Tab, Modifiers::NONE);
            h.key(Key::A, CTRL);
            h.key(Key::F, CTRL);
            h.type_text("e");
            h.key(Key::Enter, Modifiers::NONE);
            h.settle();
            // Guardado, vuelve tal cual salvo lo añadido.
            let saved = remote_edit::encode(h.view.text(), h.view.format());
            assert!(saved.len() > bytes.len());
        }
    }
}

/// Un fichero de prueba de casi [`remote_edit::MAX_FILE_SIZE`], de uno de
/// tres tipos: un registro (muchas líneas cortas), JSON y código de shell.
fn largest_file(kind: &str) -> (String, String) {
    let mut text = String::with_capacity(remote_edit::MAX_FILE_SIZE);
    let mut n = 0usize;
    while text.len() < remote_edit::MAX_FILE_SIZE - 200 {
        n += 1;
        match kind {
            "log" => text.push_str(&format!(
                "2026-11-30T10:{:02}:{:02}.{:03}Z INFO  web[{}]: GET /api/v1/items/{n} 200 {} ms\n",
                n / 60 % 60,
                n % 60,
                n % 1000,
                1000 + n % 7,
                n % 97
            )),
            "json" => text.push_str(&format!(
                "  {{\"id\": {n}, \"nombre\": \"elemento {n}\", \"activo\": {}, \"precio\": {}.{:02}, \"etiquetas\": [\"a\", \"b\"]}},\n",
                n.is_multiple_of(2),
                n % 500,
                n % 100
            )),
            _ => text.push_str(&match n % 6 {
                0 => "# Comprueba el servicio y lo reinicia si hace falta\n".to_string(),
                1 => "if [ \"$estado\" != \"activo\" ]; then\n".to_string(),
                2 => format!("    systemctl restart \"servicio-{}\"  # reinicio\n", n % 50),
                3 => "    echo 'reiniciado' >> /var/log/vigilante.log\n".to_string(),
                4 => "fi\n".to_string(),
                _ => "\n".to_string(),
            }),
        }
    }
    let name = match kind {
        "log" => "/var/log/app.log",
        "json" => "/srv/datos.json",
        _ => "/usr/local/bin/vigilante.sh",
    };
    if kind == "json" {
        text.insert_str(0, "[\n");
        text.push_str("  {}\n]\n");
    }
    (name.to_string(), text)
}

/// Medida de rendimiento con ficheros del tamaño máximo (un registro, JSON y
/// shell). No comprueba nada que dependa del reloj: escribe lo que tarda
/// cada cosa y la memoria del proceso. Con el código optimizado, como en
/// la aplicación de verdad:
///
/// `CARGO_PROFILE_TEST_OPT_LEVEL=2 cargo test --lib editor_speed -- --ignored --nocapture --test-threads=1`
#[test]
#[ignore = "medida de rendimiento: se lanza a mano"]
fn editor_speed_with_the_largest_file() {
    fn rss_mb() -> f64 {
        std::fs::read_to_string("/proc/self/statm")
            .ok()
            .and_then(|statm| statm.split(' ').nth(1)?.parse::<f64>().ok())
            .map_or(0.0, |pages| pages * 4096.0 / (1024.0 * 1024.0))
    }
    let key = |key: Key, modifiers: Modifiers| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    for kind in ["log", "json", "code"] {
        let (path, text) = largest_file(kind);
        let lines = text.matches('\n').count();
        let before = rss_mb();
        let started = Instant::now();
        let mut h = Harness::loading(&path);
        h.load(&path, text.as_bytes());
        println!(
            "\n== {kind}: {} bytes, {lines} líneas, resaltado {:?}",
            text.len(),
            h.view.syntax()
        );
        println!(
            "abrir (hasta 4 fotogramas): {:?}; memoria del proceso: {:.0} MB (+{:.0} MB)",
            started.elapsed(),
            rss_mb(),
            rss_mb() - before
        );
        let time =
            |what: &str, frames: usize, h: &mut Harness, run: &mut dyn FnMut(&mut Harness)| {
                let mut worst = std::time::Duration::ZERO;
                let started = Instant::now();
                for _ in 0..frames {
                    let frame = Instant::now();
                    run(h);
                    worst = worst.max(frame.elapsed());
                }
                println!(
                    "{what}: media {:?}, peor {:?}",
                    started.elapsed() / frames as u32,
                    worst
                );
            };
        time("fotograma sin cambios", 30, &mut h, &mut |h| h.frame());
        let inside = egui::pos2(600.0, 400.0);
        time("rueda del ratón (3 líneas)", 60, &mut h, &mut |h| {
            h.frame_with(
                vec![
                    Event::PointerMoved(inside),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: egui::vec2(0.0, -3.0),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                        modifiers: Modifiers::NONE,
                    },
                ],
                Modifiers::NONE,
            )
        });
        time("Av Pág", 30, &mut h, &mut |h| {
            h.frame_with(vec![key(Key::PageDown, Modifiers::NONE)], Modifiers::NONE)
        });
        h.view.go_to_line(lines / 2, 1);
        h.settle();
        time("teclear una letra (a mitad)", 30, &mut h, &mut |h| {
            h.frame_with(vec![Event::Text("x".into())], Modifiers::NONE)
        });
        time("Intro (a mitad)", 10, &mut h, &mut |h| {
            h.frame_with(vec![key(Key::Enter, Modifiers::NONE)], Modifiers::NONE)
        });
        time("mover el cursor", 30, &mut h, &mut |h| {
            h.frame_with(vec![key(Key::ArrowDown, Modifiers::NONE)], Modifiers::NONE)
        });
        h.time += 2.0;
        h.settle();
        time("deshacer (Ctrl+Z)", 5, &mut h, &mut |h| {
            h.frame_with(vec![key(Key::Z, CTRL)], CTRL)
        });
        h.view.go_to_line(1, 1);
        h.settle();
        time("teclear al principio", 30, &mut h, &mut |h| {
            h.frame_with(vec![Event::Text("x".into())], Modifiers::NONE)
        });
        h.key(Key::F, CTRL);
        time("buscar (una letra más cada vez)", 3, &mut h, &mut |h| {
            h.frame_with(vec![Event::Text("e".into())], Modifiers::NONE)
        });
        time("siguiente coincidencia (F3)", 10, &mut h, &mut |h| {
            h.frame_with(vec![key(Key::F3, Modifiers::NONE)], Modifiers::NONE)
        });
        h.view.search.query = "1".into();
        h.view.search.replacement = "uno".into();
        h.view.search.case_sensitive = true;
        h.settle();
        let started = Instant::now();
        let replaced = h.view.replace_all();
        h.frame();
        println!(
            "reemplazar todo ({replaced} coincidencias) y pintar: {:?}",
            started.elapsed()
        );
        h.key(Key::Escape, Modifiers::NONE);
        h.time += 2.0;
        h.settle();
        let started = Instant::now();
        h.frame_with(vec![key(Key::Z, CTRL)], CTRL);
        h.frame();
        println!("deshacer el reemplazo: {:?}", started.elapsed());
        h.key(Key::A, CTRL);
        time("todo seleccionado", 10, &mut h, &mut |h| h.frame());
        h.key(Key::ArrowUp, Modifiers::NONE);
        let started = Instant::now();
        h.view.syntax = Syntax::Shell;
        h.frame();
        println!("cambiar de resaltado: {:?}", started.elapsed());
        println!(
            "memoria del proceso al final: {:.0} MB (+{:.0} MB)",
            rss_mb(),
            rss_mb() - before
        );
    }
}

/// Con la barra de buscar abierta, el Escape de la pregunta de otra conexión es
/// de la pregunta: ni se lo queda el editor ni cierra la barra.
#[test]
fn escape_is_for_the_question_on_top() {
    let mut h = Harness::open("/etc/motd", b"uno\ndos\n");
    h.key(Key::F, Modifiers::COMMAND);
    h.question = Some(false);
    h.settle();
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.question.take(), Some(true));
    assert!(h.view.search.open);
    h.settle();
    h.key(Key::Escape, Modifiers::NONE);
    assert!(!h.view.search.open);
}
