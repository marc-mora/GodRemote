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
    time: f64,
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
            time: 0.0,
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
                egui::vec2(1200.0, 800.0),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let view = &mut self.view;
        let mut output = self.ctx.run_ui(input, |ui| view.ui(ui));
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

#[test]
fn tab_inserts_what_the_file_uses() {
    let mut spaces = EditBuffer::new("a:\n".into(), Indent::Spaces(4), true);
    // Al principio de una línea: una sangría entera.
    assert_eq!(spaces.insert_text("\t", CharIndex(3)), 4);
    assert_eq!(spaces.text(), "a:\n    ");
    // A media línea: hasta la siguiente parada.
    spaces.insert_text("xy", CharIndex(7));
    assert_eq!(spaces.insert_text("\t", CharIndex(9)), 2);
    assert_eq!(spaces.text(), "a:\n    xy  ");
    let mut two = EditBuffer::new("ñ".into(), Indent::Spaces(2), true);
    assert_eq!(two.insert_text("\t", CharIndex(1)), 1);
    assert_eq!(two.text(), "ñ ");
    let mut tabs = EditBuffer::new("a".into(), Indent::Tabs, true);
    assert_eq!(tabs.insert_text("\t", CharIndex(0)), 1);
    assert_eq!(tabs.text(), "\ta");
    // Un tabulador pegado dentro de otro texto no se toca.
    assert_eq!(spaces.insert_text("a\tb", CharIndex(0)), 3);
    assert!(spaces.text().starts_with("a\tb"));
}

#[test]
fn enter_keeps_the_indentation_and_shift_tab_removes_it() {
    let mut buffer = EditBuffer::new("servidor:\n    puerto: 80".into(), Indent::Spaces(4), true);
    let end = buffer.text().chars().count();
    assert_eq!(buffer.insert_text("\n", CharIndex(end)), 5);
    assert_eq!(buffer.text(), "servidor:\n    puerto: 80\n    ");
    // En una línea sin sangría, solo el salto.
    assert_eq!(buffer.insert_text("\n", CharIndex(9)), 1);
    assert_eq!(buffer.text(), "servidor:\n\n    puerto: 80\n    ");
    // Con el cursor dentro de la sangría, solo la que queda a su izquierda.
    let mut buffer = EditBuffer::new("\t\tx".into(), Indent::Tabs, true);
    assert_eq!(buffer.insert_text("\n", CharIndex(1)), 2);
    assert_eq!(buffer.text(), "\t\n\t\tx");

    let mut buffer = EditBuffer::new("a\n      b\n\tc\nd".into(), Indent::Spaces(4), true);
    let mut cursor = CCursor::new(8);
    buffer.decrease_indentation(&mut cursor);
    assert_eq!(buffer.text(), "a\n  b\n\tc\nd");
    assert_eq!(cursor.index, CharIndex(4));
    // Quedan dos espacios: se quitan los que hay.
    buffer.decrease_indentation(&mut cursor);
    assert_eq!(buffer.text(), "a\nb\n\tc\nd");
    assert_eq!(cursor.index, CharIndex(2));
    buffer.decrease_indentation(&mut cursor);
    assert_eq!(buffer.text(), "a\nb\n\tc\nd");
    let mut cursor = CCursor::new(6);
    buffer.decrease_indentation(&mut cursor);
    assert_eq!(buffer.text(), "a\nb\nc\nd");
    assert_eq!(cursor.index, CharIndex(5));
}

#[test]
fn the_buffer_counts_changes_and_handles_wide_characters() {
    let mut buffer = EditBuffer::new("abc".into(), Indent::Spaces(4), true);
    assert!(buffer.ascii);
    let version = buffer.version;
    buffer.insert_text("ñ🐧", CharIndex(1));
    assert_eq!(buffer.text(), "añ🐧bc");
    assert!(!buffer.ascii);
    assert!(buffer.version > version);
    // Posiciones en caracteres, no en bytes.
    assert_eq!(buffer.byte_of(3), 7);
    assert_eq!(buffer.char_of(7), 3);
    buffer.delete_char_range(CharIndex(1)..CharIndex(3));
    assert_eq!(buffer.text(), "abc");
    let version = buffer.version;
    buffer.delete_char_range(CharIndex(2)..CharIndex(2));
    assert_eq!(buffer.version, version);
    // Lo pegado desde Windows llega con `\r\n`.
    buffer.insert_text("1\r\n2\r3", CharIndex(3));
    assert_eq!(buffer.text(), "abc1\n2\n3");
    // En un fichero con finales mezclados no se toca nada.
    let mut mixed = EditBuffer::new(String::new(), Indent::Tabs, false);
    mixed.insert_text("1\r\n2", CharIndex(0));
    assert_eq!(mixed.text(), "1\r\n2");
    // Deshacer sustituye el texto entero.
    buffer.replace_with("ño");
    assert_eq!(buffer.text(), "ño");
    assert!(!buffer.ascii);
    assert_eq!(buffer.take(), "ño");
    assert!(buffer.text().is_empty() && buffer.ascii);
    buffer.replace_range(0..0, "xyz");
    buffer.replace_range(1..2, "é");
    assert_eq!(buffer.text(), "xéz");
    assert!(!buffer.ascii);
}

// --- Maquetado ----------------------------------------------------------------

/// Ejecuta `run` dentro de un fotograma de egui, con sus tipos de letra.
fn with_ui(mut run: impl FnMut(&egui::Ui, &Style)) {
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(Default::default(), |ui| {
        let palette = crate::theme::terminal_palette();
        let style = Style::current(ui, &palette, Syntax::Shell);
        run(ui, &style);
    });
    output.textures_delta.clear();
}

fn row_texts(galley: &Galley) -> Vec<String> {
    galley.rows.iter().map(|row| row.text()).collect()
}

#[test]
fn every_line_is_one_row_of_the_same_height() {
    with_ui(|ui, style| {
        let mut cache = LayoutCache::default();
        for text in [
            "",
            "\n",
            "uno",
            "uno\n",
            "uno\n\ndos",
            "\n\n\n",
            "a\r\nb\rc\n",
            "ñandú 🐧 中文\n\tsangrado\n",
        ] {
            let galley = cache.galley(ui, text, style);
            let lines: Vec<&str> = text.split('\n').collect();
            assert_eq!(galley.rows.len(), lines.len(), "{text:?}");
            assert_eq!(cache.line_count(), lines.len(), "{text:?}");
            assert_eq!(galley.text(), text);
            for (index, row) in galley.rows.iter().enumerate() {
                assert_eq!(row.height(), style.row_height, "{text:?} fila {index}");
                let top = index as f32 * style.row_height;
                assert!((row.pos.y - top).abs() < 0.01, "{text:?} fila {index}");
                assert_eq!(row.ends_with_newline, index + 1 < lines.len());
                // Un carácter por posición: el cursor cae donde debe.
                assert_eq!(row.glyphs.len(), lines[index].chars().count(), "{text:?}");
                let range = cache.line_range(index, text.len());
                assert_eq!(&text[range], lines[index]);
            }
        }
    });
}

#[test]
fn only_the_lines_that_change_are_laid_out_again() {
    with_ui(|ui, style| {
        let mut cache = LayoutCache::default();
        let mut text: String = (0..500).map(|n| format!("linea {n} = valor\n")).collect();
        cache.galley(ui, &text, style);
        assert_eq!(cache.relaid, 501);
        // Sin cambios no se toca nada (ni se recalcula).
        let before = cache.galley(ui, &text, style);
        assert!(Arc::ptr_eq(&before, &cache.galley(ui, &text, style)));

        // Una letra en medio.
        let at = text.find("linea 250").unwrap();
        text.insert(at + 3, 'X');
        let galley = cache.galley(ui, &text, style);
        assert_eq!(cache.relaid, 1);
        assert_eq!(galley.rows[250].text(), "linXea 250 = valor");
        // Las demás filas son las mismas de antes, no copias.
        assert!(Arc::ptr_eq(&galley.rows[0].row, &before.rows[0].row));
        assert!(Arc::ptr_eq(&galley.rows[400].row, &before.rows[400].row));

        // Una línea nueva: la partida y la nueva.
        text.insert(at + 4, '\n');
        let galley = cache.galley(ui, &text, style);
        assert_eq!(cache.relaid, 2);
        assert_eq!(galley.rows.len(), 502);
        assert_eq!(row_texts(&galley)[250..252], ["linX", "ea 250 = valor"]);
        // Unir dos líneas.
        text.remove(at + 4);
        let galley = cache.galley(ui, &text, style);
        assert_eq!(cache.relaid, 1);
        assert_eq!(galley.rows.len(), 501);
        // Borrar un bloque de líneas enteras.
        let from = text.find("linea 100").unwrap();
        let to = text.find("linea 200").unwrap();
        text.replace_range(from..to, "");
        let galley = cache.galley(ui, &text, style);
        assert!(cache.relaid <= 1, "{}", cache.relaid);
        assert_eq!(galley.rows.len(), 401);
        assert_eq!(galley.rows[100].text(), "linea 200 = valor");
        // Añadir al final y al principio.
        text.push_str("fin");
        cache.galley(ui, &text, style);
        assert_eq!(cache.relaid, 1);
        text.insert_str(0, "# cabecera\n");
        let galley = cache.galley(ui, &text, style);
        assert!(cache.relaid <= 2, "{}", cache.relaid);
        assert_eq!(galley.rows[0].text(), "# cabecera");
        assert_eq!(galley.rows.last().unwrap().text(), "fin");

        // Abrir una cadena (shell) cambia el color de todo lo que sigue…
        let at = text.find("linea 300").unwrap();
        text.insert(at, '"');
        let lines = text.split('\n').count();
        let open_line = text[..at].matches('\n').count();
        cache.galley(ui, &text, style);
        assert_eq!(cache.relaid, lines - open_line);
        // …y, dentro de ella, escribir vuelve a costar una línea.
        text.insert(at + 1, 'z');
        cache.galley(ui, &text, style);
        assert_eq!(cache.relaid, 1);
        // Al cerrarla dos líneas más abajo, el resto recupera su color.
        let close = text.find("linea 302").unwrap();
        text.insert(close, '"');
        cache.galley(ui, &text, style);
        assert_eq!(cache.relaid, lines - open_line - 2);

        // Otro estilo (el resaltado, el tema): todo de nuevo.
        let mut other = style.clone();
        other.syntax = Syntax::Config;
        cache.galley(ui, &text, &other);
        assert_eq!(cache.relaid, lines);
    });
}

#[test]
fn updating_by_parts_gives_the_same_as_laying_out_from_scratch() {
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
        "\r\n",
        "$V",
        "\\",
        "línea entera con cosas # y comentario\n",
    ];
    with_ui(|ui, style| {
        let mut cache = LayoutCache::default();
        let mut text: String = (0..40).map(|n| format!("echo \"{n}\" # nota\n")).collect();
        for round in 0..400 {
            let mut at = next(text.len() + 1);
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            if round % 3 == 2 {
                let mut end = (at + next(30)).min(text.len());
                while !text.is_char_boundary(end) {
                    end += 1;
                }
                text.replace_range(at..end, "");
            } else {
                text.insert_str(at, pieces[next(pieces.len())]);
            }
            if round % 50 == 49 {
                text.clear();
            }
            let galley = cache.galley(ui, &text, style);
            let fresh = LayoutCache::default().galley(ui, &text, style);
            assert_eq!(galley.rows.len(), text.split('\n').count(), "ronda {round}");
            assert!(
                *galley == *fresh,
                "ronda {round}: difiere de maquetar de cero\n{text:?}"
            );
            let starts: Vec<usize> = cache.lines.iter().map(|line| line.start).collect();
            let mut expected = vec![0];
            expected.extend(text.match_indices('\n').map(|(at, _)| at + 1));
            assert_eq!(starts, expected, "ronda {round}");
        }
    });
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

// --- La vista ---------------------------------------------------------------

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
    assert_eq!(h.view.selection, 38..44);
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

/// Medida de rendimiento con un fichero del tamaño máximo. No comprueba
/// nada que dependa del reloj: escribe lo que tarda cada cosa.
///
/// `cargo test --lib editor_speed -- --ignored --nocapture`
#[test]
#[ignore = "medida de rendimiento: se lanza a mano"]
fn editor_speed_with_the_largest_file() {
    fn rss_mb() -> f64 {
        std::fs::read_to_string("/proc/self/statm")
            .ok()
            .and_then(|statm| statm.split(' ').nth(1)?.parse::<f64>().ok())
            .map_or(0.0, |pages| pages * 4096.0 / (1024.0 * 1024.0))
    }
    let mut text = String::new();
    let mut n = 0;
    while text.len() < remote_edit::MAX_FILE_SIZE - 64 {
        n += 1;
        text.push_str(match n % 5 {
            0 => "# comentario de una sección cualquiera\n",
            1 => "[seccion]\n",
            2 => "    clave_larga = \"un valor entre comillas\"  # nota\n",
            3 => "    puerto = 8080\n",
            _ => "\n",
        });
    }
    let lines = text.matches('\n').count();
    let before = rss_mb();
    let started = Instant::now();
    let mut h = Harness::loading("/etc/grande.conf");
    h.load("/etc/grande.conf", text.as_bytes());
    println!(
        "fichero: {} bytes, {lines} líneas; abrir (4 fotogramas): {:?}; memoria: +{:.0} MB",
        text.len(),
        started.elapsed(),
        rss_mb() - before
    );
    let time = |what: &str, frames: usize, h: &mut Harness, run: &mut dyn FnMut(&mut Harness)| {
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
    h.view.go_to_line(lines / 2, 1);
    h.settle();
    time("teclear una letra (a mitad)", 30, &mut h, &mut |h| {
        h.frame_with(vec![Event::Text("x".into())], Modifiers::NONE)
    });
    time("Intro (a mitad)", 10, &mut h, &mut |h| {
        h.frame_with(
            vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            Modifiers::NONE,
        )
    });
    time("mover el cursor", 30, &mut h, &mut |h| {
        h.frame_with(
            vec![Event::Key {
                key: Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            Modifiers::NONE,
        )
    });
    h.view.go_to_line(1, 1);
    h.settle();
    time("teclear al principio", 30, &mut h, &mut |h| {
        h.frame_with(vec![Event::Text("x".into())], Modifiers::NONE)
    });
    h.key(Key::F, CTRL);
    time("buscar (una letra más cada vez)", 5, &mut h, &mut |h| {
        h.frame_with(vec![Event::Text("c".into())], Modifiers::NONE)
    });
    time("siguiente coincidencia", 10, &mut h, &mut |h| {
        h.frame_with(
            vec![Event::Key {
                key: Key::F3,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            Modifiers::NONE,
        )
    });
    h.key(Key::Escape, Modifiers::NONE);
    h.key(Key::A, CTRL);
    time("todo seleccionado", 10, &mut h, &mut |h| h.frame());
    h.key(Key::ArrowUp, Modifiers::NONE);
    let started = Instant::now();
    h.view.syntax = Syntax::Shell;
    h.frame();
    println!("cambiar de resaltado: {:?}", started.elapsed());
    println!("memoria al final: +{:.0} MB", rss_mb() - before);
}
