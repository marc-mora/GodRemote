//! Pruebas con flujos de bytes reales: el portapapeles desde el servidor
//! (OSC 52), los enlaces con texto (OSC 8) y la navegación por órdenes
//! (OSC 133) en un terminal conectado a una shell de mentira.

use base64::Engine as _;
use tokio::sync::mpsc;

use super::super::{SCROLLBACK, TermBackend, TermCmd, TermEvent};
use super::*;
use crate::highlight::{Compiled, Highlight};

/// Un enlace como se ve: dirección, tramos y, si es del servidor, el
/// aviso por si su texto aparenta otra dirección.
type SeenLink = (String, Vec<(u16, u16, u16)>, Option<Option<String>>);

/// Un terminal conectado a una shell de mentira.
struct Fake {
    view: TerminalView,
    sent: mpsc::UnboundedReceiver<TermCmd>,
    events: std::sync::mpsc::Sender<TermEvent>,
}

impl Fake {
    fn new(cols: u16, rows: u16) -> Self {
        let (cmd, sent) = mpsc::unbounded_channel();
        let (events, receiver) = std::sync::mpsc::channel();
        let mut view = TerminalView::new(TermBackend {
            cmd,
            events: receiver,
        });
        events.send(TermEvent::Connected(None)).unwrap();
        view.poll();
        view.resize(cols, rows);
        Fake { view, sent, events }
    }

    fn feed(&mut self, data: &[u8]) {
        self.events.send(TermEvent::Data(data.to_vec())).unwrap();
        self.view.poll();
    }

    /// Como si llegara de byte en byte.
    fn trickle(&mut self, data: &[u8]) {
        for byte in data {
            self.feed(&[*byte]);
        }
    }

    fn sent(&mut self) -> Vec<Vec<u8>> {
        let mut out = vec![];
        while let Ok(cmd) = self.sent.try_recv() {
            if let TermCmd::Input(bytes) = cmd {
                out.push(bytes);
            }
        }
        out
    }

    /// Los enlaces que se ven, con las reglas de fábrica.
    fn links(&mut self) -> Vec<SeenLink> {
        let rules = Compiled::new(&Highlight::default());
        self.view
            .decor(&rules)
            .links
            .iter()
            .map(|l| (l.url.clone(), l.spans.clone(), l.explicit.clone()))
            .collect()
    }

    /// Los de la fila `row`.
    fn links_on(&mut self, row: u16) -> Vec<SeenLink> {
        self.links()
            .into_iter()
            .filter(|l| l.1.iter().any(|span| span.0 == row))
            .collect()
    }
}

fn b64(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text)
}

fn own(url: &str, spans: &[(u16, u16, u16)], warning: Option<&str>) -> SeenLink {
    (
        url.to_string(),
        spans.to_vec(),
        Some(warning.map(str::to_string)),
    )
}

#[test]
fn the_server_can_copy_to_the_clipboard_but_never_read_it() {
    let mut t = Fake::new(60, 10);
    // Terminada en BEL; lo de alrededor se ve como siempre.
    t.feed(format!("antes\x1b]52;c;{}\x07después", b64("hola")).as_bytes());
    assert_eq!(t.view.take_clipboard().as_deref(), Some("hola"));
    assert_eq!(
        t.view.take_infos(),
        ["El servidor ha copiado 4 caracteres al portapapeles"]
    );
    assert_eq!(t.view.contents(), "antesdespués");
    assert_eq!(t.view.take_clipboard(), None);
    // Terminada en ST, llegando de byte en byte y con varias líneas.
    t.trickle(format!("\x1b]52;c;{}\x1b\\", b64("año\nnuevo")).as_bytes());
    assert_eq!(t.view.take_clipboard().as_deref(), Some("año\nnuevo"));
    // Leer: nunca se contesta.
    t.feed(b"\x1b]52;c;?\x07\x1b]52;;?\x1b\\\x1b]52;p;?\x07");
    assert!(t.sent().is_empty());
    assert_eq!(t.view.take_clipboard(), None);
    // Lo que no es base64, una selección que no existe o nada: nada.
    t.feed(b"\x1b]52;c;esto no es base64\x07\x1b]52;z;aG9sYQ==\x07\x1b]52;c;\x07");
    assert_eq!(t.view.take_clipboard(), None);
    assert!(t.view.notices.is_empty());
    // Más de 1 MiB: no se copia, y se avisa.
    t.view.take_infos();
    let big = "x".repeat(osc::MAX_CLIPBOARD + 1);
    t.feed(format!("\x1b]52;c;{}\x07", b64(&big)).as_bytes());
    assert_eq!(t.view.take_clipboard(), None);
    assert_eq!(t.view.notices.len(), 1);
    // Mucho más (ni siquiera se guarda entero), troceado entre lecturas.
    let huge = format!("\x1b]52;c;{}\x07fin", "QUFB".repeat(osc::CLIPBOARD_LIMIT));
    for part in huge.as_bytes().chunks(64 * 1024) {
        t.feed(part);
    }
    assert_eq!(t.view.take_clipboard(), None);
    assert_eq!(t.view.notices.len(), 2);
    assert!(t.view.contents().ends_with("fin"), "{}", t.view.contents());
    // Justo 1 MiB, sí.
    let most = "y".repeat(osc::MAX_CLIPBOARD);
    t.feed(format!("\x1b]52;c;{}\x07", b64(&most)).as_bytes());
    assert_eq!(
        t.view.take_clipboard().map(|text| text.len()),
        Some(osc::MAX_CLIPBOARD)
    );
}

#[test]
fn the_clipboard_setting_can_ask_or_refuse() {
    let mut t = Fake::new(60, 10);
    t.view.extras.policy = Some(ClipboardPolicy::Ask);
    t.feed(format!("\x1b]52;c;{}\x07", b64("primero")).as_bytes());
    t.feed(format!("\x1b]52;c;{}\x07", b64("segundo")).as_bytes());
    // Se pregunta por la última; hasta que se conteste, nada.
    assert_eq!(t.view.take_clipboard(), None);
    assert_eq!(t.view.clipboard_question(), Some("segundo"));
    t.view.answer_clipboard(false);
    assert_eq!(t.view.clipboard_question(), None);
    assert_eq!(t.view.take_clipboard(), None);
    t.feed(format!("\x1b]52;c;{}\x07", b64("tercero")).as_bytes());
    t.view.answer_clipboard(true);
    assert_eq!(t.view.take_clipboard().as_deref(), Some("tercero"));
    // Sin permiso: nada, y se avisa una sola vez.
    t.view.take_infos();
    t.view.extras.policy = Some(ClipboardPolicy::Deny);
    for _ in 0..3 {
        t.feed(format!("\x1b]52;c;{}\x07", b64("no")).as_bytes());
    }
    assert_eq!(t.view.take_clipboard(), None);
    assert_eq!(t.view.clipboard_question(), None);
    assert_eq!(t.view.take_infos().len(), 1);
    // Una grabación que se reproduce no copia nada.
    let mut viewer = TerminalView::viewer(40, 5);
    viewer.viewer_feed(format!("\x1b]52;c;{}\x07visto", b64("x")).as_bytes());
    assert_eq!(viewer.take_clipboard(), None);
    assert_eq!(viewer.contents(), "visto");
}

#[test]
fn recordings_keep_the_links_but_not_the_clipboard() {
    let dir = tempfile::tempdir().unwrap();
    let mut t = Fake::new(60, 10);
    let path = t.view.start_cast(dir.path(), "osc").unwrap();
    t.feed(
        format!(
            "\x1b]52;c;{}\x07\x1b]8;;https://ejemplo.com\x07enlace\x1b]8;;\x07 y texto",
            b64("secreto")
        )
        .as_bytes(),
    );
    t.view.stop_cast();
    let recorded = std::fs::read_to_string(&path).unwrap();
    assert!(!recorded.contains(&b64("secreto")), "{recorded}");
    assert!(!recorded.contains("]52"), "{recorded}");
    assert!(recorded.contains("https://ejemplo.com") && recorded.contains(" y texto"));
    // Al reproducirla se ve lo mismo, enlace incluido.
    let cast = crate::cast::Cast::load(&path).unwrap();
    let mut copy = TerminalView::viewer(cast.cols, cast.rows);
    let mut player = crate::cast::Player::new(cast);
    player.seek(f64::MAX);
    player.drain(usize::MAX, |step| match step {
        crate::cast::Step::Output(bytes) => copy.viewer_feed(bytes),
        crate::cast::Step::Resize(cols, rows) => copy.viewer_resize(cols, rows),
    });
    assert_eq!(copy.contents(), t.view.contents());
    assert_eq!(
        copy.visible_links(),
        [("https://ejemplo.com".to_string(), "enlace".to_string())]
    );
}

#[test]
fn links_with_their_own_text_are_drawn_and_opened_like_the_others() {
    let mut t = Fake::new(40, 10);
    t.feed(
        "ver \x1b]8;;https://ejemplo.com/doc\x1b\\la \x1b[1mdocumentación\x1b[0m\x1b]8;;\x1b\\ \
         y más\r\n"
            .as_bytes(),
    );
    assert_eq!(
        t.links(),
        [own("https://ejemplo.com/doc", &[(0, 4, 20)], None)]
    );
    let rules = Compiled::new(&Highlight::default());
    let decor = t.view.decor(&rules);
    assert_eq!(
        [
            decor.link_at(0, 3),
            decor.link_at(0, 4),
            decor.link_at(0, 19),
            decor.link_at(0, 20)
        ],
        [None, Some(0), Some(0), None]
    );
    // Un texto que aparenta otra dirección: manda el enlace del servidor
    // (no el que se reconocería en el texto), y se avisa.
    t.feed(b"\x1b]8;;https://malo.example/\x07https://banco.es/entrar\x1b]8;;\x07\r\n");
    assert_eq!(
        t.links_on(1),
        [own(
            "https://malo.example/",
            &[(1, 0, 23)],
            Some("banco.es")
        )]
    );
    // Esquemas que no se abren: el texto no es enlace, ni se queda abierto.
    t.feed(
        b"\x1b]8;;file:///etc/passwd\x07fichero\x1b]8;;javascript:alert(1)\x07js\x1b]8;;\x07 \
          suelto\r\n",
    );
    assert!(t.links_on(2).is_empty());
    // Uno nuevo sin cerrar el anterior lo sustituye; un cierre de más no
    // hace nada.
    t.feed(
        b"\x1b]8;;https://a.example\x07A\x1b]8;;https://b.example\x07B\x1b]8;;\x07C\x1b]8;;\x07\r\n",
    );
    assert_eq!(
        t.links_on(3),
        [
            own("https://a.example", &[(3, 0, 1)], None),
            own("https://b.example", &[(3, 1, 2)], None)
        ]
    );
    // Mal formada: es un cierre. Y una dirección demasiado larga no vale.
    t.feed(b"\x1b]8;;https://c.example\x07c\x1b]8;https://d.example\x07d\r\n");
    let long = "a".repeat(osc::MAX_URI);
    t.feed(format!("\x1b]8;;https://e.example/{long}\x07largo\x1b]8;;\x07\r\n").as_bytes());
    assert_eq!(
        t.links_on(4),
        [own("https://c.example", &[(4, 0, 1)], None)]
    );
    assert!(t.links_on(5).is_empty());
    // Troceado byte a byte sale igual, también con caracteres anchos.
    t.trickle("\x1b]8;id=x;https://f.example\x1b\\日本 ñ\x1b]8;;\x1b\\\r\n".as_bytes());
    assert_eq!(
        t.links_on(6),
        [own("https://f.example", &[(6, 0, 6)], None)]
    );
    // Con los enlaces apagados en los ajustes, tampoco estos.
    let off = Compiled::new(&Highlight {
        links: false,
        ..Highlight::default()
    });
    assert!(t.view.decor(&off).links.is_empty());
}

#[test]
fn links_follow_their_text_through_scrolling_resizing_and_history() {
    let mut t = Fake::new(30, 5);
    let spans = |t: &mut Fake| -> Vec<(u16, u16, u16)> {
        t.links()
            .into_iter()
            .filter(|l| l.2.is_some())
            .flat_map(|l| l.1)
            .collect()
    };
    t.feed(b"\x1b]8;;https://ejemplo.com\x07enlace\x1b]8;;\x07\r\nuno\r\ndos\r\n");
    assert_eq!(spans(&mut t), [(0, 0, 6)]);
    // La pantalla se desplaza: el enlace sube con su texto, al historial.
    t.feed(b"tres\r\ncuatro\r\ncinco\r\n");
    assert!(spans(&mut t).is_empty());
    // Mirando el historial vuelve a verse, en su sitio.
    t.view.parser.screen_mut().set_scrollback(2);
    assert_eq!(spans(&mut t), [(0, 0, 6)]);
    t.view.parser.screen_mut().set_scrollback(1);
    assert!(spans(&mut t).is_empty());
    t.view.parser.screen_mut().set_scrollback(0);
    // Al agrandar la ventana, las filas del historial bajan a la pantalla,
    // y el enlace con ellas.
    t.view.resize(30, 8);
    assert!(t.view.contents().starts_with("enlace"));
    assert_eq!(spans(&mut t), [(0, 0, 6)]);
    // Al estrecharla se pierde lo que no cabe, y no vuelve.
    t.view.resize(3, 8);
    assert_eq!(spans(&mut t), [(0, 0, 3)]);
    t.view.resize(30, 8);
    assert_eq!(spans(&mut t), [(0, 0, 3)]);
    // Borrar la pantalla lo suelta: el mismo texto en el mismo sitio ya no
    // es un enlace.
    t.feed(b"\x1b[2J\x1b[Henlace");
    assert!(spans(&mut t).is_empty());
    assert_eq!(t.view.extras.links.len(), 0);
    // Borrar la línea (para reescribirla) también.
    t.feed(b"\r\n\x1b]8;;https://ejemplo.com\x07enlace\x1b]8;;\x07");
    assert_eq!(spans(&mut t), [(1, 0, 6)]);
    t.feed(b"\r\x1b[K");
    assert!(spans(&mut t).is_empty());

    // La pantalla alternativa tiene los suyos, que desaparecen al salir.
    t.feed(b"\r\n\x1b]8;;https://normal.example\x07normal\x1b]8;;\x07\r\n");
    t.feed(b"\x1b[?1049h\x1b[H\x1b]8;;https://alterna.example\x07alterna\x1b]8;;\x07");
    assert_eq!(
        t.view.visible_links(),
        [("https://alterna.example".to_string(), "alterna".to_string())]
    );
    t.feed(b"\x1b[?1049l");
    assert_eq!(
        t.view.visible_links(),
        [("https://normal.example".to_string(), "normal".to_string())]
    );
    // Lo que se cae del historial se olvida.
    t.feed(&b"x\r\n".repeat(SCROLLBACK + 20));
    assert_eq!(t.view.extras.links.len(), 0);
    // Un reinicio del terminal (ESC c) no deja nada.
    t.feed(b"\x1b]8;;https://ejemplo.com\x07enlace\x1b]8;;\x07\x1bc");
    assert_eq!(t.view.extras.links.len(), 0);
}

#[test]
fn shell_marks_let_you_walk_commands_and_copy_their_output() {
    let mut t = Fake::new(30, 5);
    // Sin marcas no hay órdenes, y el atajo lo explica.
    assert!(!t.view.shell_marks_known());
    t.view.prompt_shortcut(true);
    assert_eq!(t.view.take_infos(), [integration_help()]);
    assert!(!t.view.copy_last_output());
    t.view.take_infos();
    const PROMPT: &str = "\x1b]133;A\x07$ \x1b]133;B\x07";
    let run = |command: &str, output: &str, code: i32| {
        format!("{command}\r\n\x1b]133;C\x07{output}\x1b]133;D;{code}\x07{PROMPT}")
    };
    t.feed(PROMPT.as_bytes());
    t.feed(run("ls", "a\r\nb\r\n", 0).as_bytes());
    t.feed(run("false", "", 1).as_bytes());
    t.trickle(run("seq 3", "1\r\n2\r\n3\r\n", 0).as_bytes());
    // Filas: 0 «$ ls», 1-2 su salida, 3 «$ false», 4 «$ seq 3», 5-7 su
    // salida, 8 el indicador de ahora. Se ven de la 4 a la 8.
    assert!(t.view.shell_marks_known());
    assert_eq!(t.view.command_results(), [0, 1, 0]);
    assert_eq!(t.view.last_output().as_deref(), Some("1\n2\n3"));
    assert_eq!(t.view.result_marks(), [(0, 0)]);
    // Al indicador anterior: el de «false», arriba del todo.
    assert!(t.view.jump_to_prompt(true));
    assert_eq!(t.view.parser.screen().scrollback(), 1);
    assert_eq!(t.view.result_marks(), [(0, 1), (1, 0)]);
    assert!(t.view.jump_to_prompt(true));
    assert_eq!(t.view.parser.screen().scrollback(), 4);
    assert_eq!(t.view.result_marks(), [(0, 0), (3, 1), (4, 0)]);
    // No hay más arriba.
    assert!(!t.view.jump_to_prompt(true));
    // Y hacia abajo, hasta la pantalla.
    assert!(t.view.jump_to_prompt(false));
    assert_eq!(t.view.parser.screen().scrollback(), 1);
    assert!(t.view.jump_to_prompt(false));
    assert_eq!(t.view.parser.screen().scrollback(), 0);
    assert!(!t.view.jump_to_prompt(false));
    // La salida de la orden sobre la que se pulsa, y la de la última.
    assert_eq!(t.view.output_at(1).as_deref(), Some("a\nb"));
    assert_eq!(t.view.output_at(3).as_deref(), Some(""));
    assert!(t.view.copy_last_output());
    assert_eq!(t.view.take_clipboard().as_deref(), Some("1\n2\n3"));
    assert_eq!(
        t.view.take_infos(),
        ["Copiada la salida de la orden (3 líneas)"]
    );
    // Una orden que no escribe nada no deja nada que pegar.
    t.feed(run("true", "", 0).as_bytes());
    assert!(t.view.copy_last_output());
    assert_eq!(t.view.take_clipboard(), None);
    assert_eq!(t.view.take_infos(), ["La orden no escribió nada"]);
    // Una salida más ancha que la fila se junta en una línea.
    t.feed(run("echo", &format!("{}\r\n", "z".repeat(45)), 3).as_bytes());
    assert_eq!(t.view.last_output(), Some("z".repeat(45)));
    assert_eq!(t.view.command_results(), [0, 1, 0, 0, 3]);
    // En un programa a pantalla completa no hay indicadores.
    t.feed(b"\x1b[?1049h");
    assert!(!t.view.jump_to_prompt(true));
    assert!(t.view.result_marks().is_empty());
    t.feed(b"\x1b[?1049l");
    // `clear`: las órdenes que se veían, y las del historial, se olvidan.
    t.feed(
        format!("clear\r\n\x1b]133;C\x07\x1b[H\x1b[2J\x1b[3J\x1b]133;D;0\x07{PROMPT}").as_bytes(),
    );
    assert!(t.view.command_results().is_empty());
    assert_eq!(t.view.last_output(), None);
    assert!(!t.view.jump_to_prompt(true));
    // Con «Limpiar historial» tampoco quedan órdenes a las que saltar.
    t.feed(run("seq 9", "1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9\r\n", 0).as_bytes());
    t.view.clear_history();
    assert!(!t.view.jump_to_prompt(true));
    // Y una orden partida entre lecturas se reconoce igual.
    t.trickle(run("uname", "Linux\r\n", 0).as_bytes());
    assert_eq!(t.view.last_output().as_deref(), Some("Linux"));
}

#[test]
fn margin_marks_are_only_drawn_where_the_prompt_still_is() {
    let mut t = Fake::new(30, 8);
    const PROMPT: &str = "\x1b]133;A\x07web$ \x1b]133;B\x07";
    t.feed(PROMPT.as_bytes());
    t.feed(format!("make\r\n\x1b]133;C\x07error\r\n\x1b]133;D;2\x07{PROMPT}").as_bytes());
    assert_eq!(t.view.result_marks(), [(0, 2)]);
    // Si algo reescribe esa fila sin que se note (aquí, a mano, sin borrar),
    // la marca deja de pintarse.
    t.feed(b"\x1b[1;1Hotra cosa");
    assert!(t.view.result_marks().is_empty());
    assert_eq!(result_text(0), "La orden terminó bien (código 0)");
    assert_eq!(result_text(2), "La orden terminó con error (código 2)");
}

/// Lo que escriben bash 5.2 y zsh 5.9 con el fragmento de integración del
/// README al ejecutar `true`, `false`, un Intro en vacío y
/// `echo hola; (exit 7)` (grabado de una sesión de verdad, a 80 columnas).
#[test]
fn real_bash_and_zsh_sessions_are_understood() {
    let bash = "\x1b]133;D;0\x07\x1b[?2004h\x1b]133;A\x07mi-indicador$ \x1b]133;B\x07true\r\n\
                \x1b[?2004l\r\x1b]133;C\x07\x1b]133;D;0\x07\x1b[?2004h\x1b]133;A\x07mi-indicador$ \
                \x1b]133;B\x07false\r\n\x1b[?2004l\r\x1b]133;C\x07\x1b]133;D;1\x07\x1b[?2004h\
                \x1b]133;A\x07mi-indicador$ \x1b]133;B\x07\r\n\x1b[?2004l\r\x1b]133;D;1\x07\
                \x1b[?2004h\x1b]133;A\x07mi-indicador$ \x1b]133;B\x07echo hola; (exit 7)\r\n\
                \x1b[?2004l\r\x1b]133;C\x07hola\r\n\x1b]133;D;7\x07\x1b[?2004h\x1b]133;A\x07\
                mi-indicador$ \x1b]133;B\x07";
    // zsh marca el final de una salida sin salto de línea («%» en vídeo
    // inverso y espacios hasta el borde) y borra lo de debajo antes de cada
    // indicador.
    let sp = format!(
        "\x1b[1m\x1b[7m#\x1b[27m\x1b[1m\x1b[0m{}\r \r",
        " ".repeat(79)
    );
    let prompt = "\x1b]133;A\x07mi-indicador% \x1b]133;B\x07\x1b[K\x1b[?2004h";
    let end =
        |code: i32| format!("{sp}\x1b]133;D;{code}\x07\r\x1b[0m\x1b[27m\x1b[24m\x1b[J{prompt}");
    let zsh = format!(
        "{}t\x08true\x1b[?2004l\r\r\n\x1b]133;C\x07{}f\x08false\x1b[?2004l\r\r\n\x1b]133;C\x07{}\
         \x1b[?2004l\r\r\n{}e\x08echo hola; (exit 7)\x1b[?2004l\r\r\n\x1b]133;C\x07hola\r\n{}",
        end(0),
        end(0),
        end(1),
        end(1),
        end(7)
    );
    for (shell, stream) in [("bash", bash.to_string()), ("zsh", zsh)] {
        let mut t = Fake::new(80, 24);
        t.feed(stream.as_bytes());
        assert_eq!(t.view.command_results(), [0, 1, 7], "{shell}");
        assert_eq!(t.view.last_output().as_deref(), Some("hola"), "{shell}");
        // Una marca por orden, en la fila de su indicador.
        let rows: Vec<u16> = t.view.result_marks().iter().map(|(row, _)| *row).collect();
        assert_eq!(rows, [0, 1, 3], "{shell}");
        // Y de uno en uno, también.
        let mut t = Fake::new(80, 24);
        t.trickle(stream.as_bytes());
        assert_eq!(t.view.command_results(), [0, 1, 7], "{shell} troceado");
    }
}
