//! La selección atada al texto, con un terminal conectado a una shell de
//! mentira: anclaje, desplazamiento solo al arrastrar fuera, texto copiado a
//! través del historial, salida nueva mientras se selecciona y lo que pasa
//! cuando el texto desaparece.

use tokio::sync::mpsc;

use super::super::{TermBackend, TermCmd, TermEvent};
use super::*;
use crate::keymap::WORD_CHARS;

struct Fake {
    view: TerminalView,
    events: std::sync::mpsc::Sender<TermEvent>,
    _sent: mpsc::UnboundedReceiver<TermCmd>,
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
        Fake {
            view,
            events,
            _sent: sent,
        }
    }

    fn feed(&mut self, data: &[u8]) {
        self.events.send(TermEvent::Data(data.to_vec())).unwrap();
        self.view.poll();
    }

    /// Como `seq from to`: un número por línea.
    fn seq(&mut self, from: u32, to: u32) {
        let text: String = (from..=to).map(|n| format!("{n}\r\n")).collect();
        self.feed(text.as_bytes());
    }

    fn offset(&self) -> usize {
        self.view.parser.screen().scrollback()
    }

    /// La celda que se ve donde está ese punto, si se ve.
    fn shown(&self, point: Point) -> Option<Cell> {
        let row = self.view.cell_view().visible(point.0)?;
        Some((row, point.1))
    }
}

/// Celdas de 10×20 puntos a partir de (0, 0).
fn grid(view: &TerminalView) -> Grid {
    let (cols, rows) = view.size();
    Grid {
        origin: Pos2::ZERO,
        cell: Vec2::new(10.0, 20.0),
        rows,
        cols,
    }
}

/// El centro de una celda.
fn at((row, col): Cell) -> Pos2 {
    Pos2::new(col as f32 * 10.0 + 5.0, row as f32 * 20.0 + 10.0)
}

/// Los números de `from` a `to`, uno por línea.
fn numbers(from: u32, to: u32) -> String {
    (from..=to)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_selection_stays_with_its_text() {
    let mut fake = Fake::new(40, 10);
    fake.seq(1, 50);
    fake.feed(b"$ ");
    // En pantalla, del 42 al 50 y el indicador.
    fake.view.select_cells((0, 0), (1, 1));
    assert_eq!(fake.view.selected_text().as_deref(), Some("42\n43"));
    let (start, end) = fake.view.selection_ordered().unwrap();
    // Con la rueda (o Mayús+RePág) se mueve con su texto.
    fake.view.scroll_view(5);
    assert_eq!(fake.offset(), 5);
    assert_eq!(fake.view.selection_ordered(), Some((start, end)));
    assert_eq!(fake.shown(start), Some((5, 0)));
    assert_eq!(fake.view.selected_text().as_deref(), Some("42\n43"));
    // Y si se sale de la vista, sigue seleccionado (y se copia entero).
    fake.view.scroll_view(-5);
    fake.seq(51, 70);
    assert_eq!(fake.shown(start), None);
    assert_eq!(fake.view.selected_text().as_deref(), Some("42\n43"));
    // Buscar o saltar al indicador tampoco la suelta.
    fake.view.open_search();
    fake.view.search.as_mut().unwrap().query = "45".into();
    fake.view.search_step(true);
    assert!(fake.offset() > 0);
    assert_eq!(fake.view.selected_text().as_deref(), Some("42\n43"));
}

#[test]
fn copying_reads_only_the_selection_across_the_history() {
    let mut fake = Fake::new(40, 10);
    fake.seq(1, 500);
    // La fila absoluta `n - 1` es la del número `n`.
    fake.view.selection = Some(Selection {
        alternate: false,
        anchor: (408, 2),
        head: (9, 0),
    });
    let text = fake.view.selected_text().unwrap();
    assert_eq!(text, numbers(10, 409));
    // Leerlo no mueve lo que se ve.
    assert_eq!(fake.offset(), 0);
    // A medias de una línea, y una línea partida en varias filas.
    let long = "x".repeat(95);
    fake.feed(format!("{long}\r\nfin\r\n").as_bytes());
    // (El 500 está en la fila 499, la línea larga ocupa tres filas y «fin»
    // va en la 503.)
    fake.view.selection = Some(Selection {
        alternate: false,
        anchor: (499, 1),
        head: (503, 1),
    });
    // (Del 500 sin su «5», la línea larga entera y «fi».)
    assert_eq!(
        fake.view.selected_text().unwrap(),
        format!("00\n{long}\nfi")
    );
}

#[test]
fn dragging_above_the_terminal_scrolls_the_history_and_extends() {
    let mut fake = Fake::new(40, 10);
    fake.seq(1, 500);
    fake.feed(b"$ ");
    let grid = grid(&fake.view);
    // Se pulsa al final de la línea del 497 (fila 5) y se sube.
    fake.view.pick_press(1, (5, 39), WORD_CHARS);
    fake.view.drag_begin((5, 39), at((5, 39)));
    assert!(
        !fake
            .view
            .drag_update(&grid, Some(at((3, 0))), 0.016, WORD_CHARS)
    );
    assert_eq!(fake.view.selected_text().unwrap(), numbers(495, 497));
    // Por encima de la primera fila, el historial se desplaza solo, también
    // sin mover el ratón (sin posición nueva).
    let above = Pos2::new(5.0, -30.0);
    assert!(fake.view.drag_update(&grid, Some(above), 0.1, WORD_CHARS));
    let mut frames = 0;
    while fake.offset() < 40 {
        assert!(fake.view.drag_update(&grid, None, 0.1, WORD_CHARS));
        frames += 1;
        assert!(frames < 1000, "no se desplaza");
    }
    let offset = fake.offset();
    // La selección va de la primera fila que se ve al 497.
    let top = fake.view.cell_view().view_top();
    assert_eq!(top, 491 - offset as u64);
    assert_eq!(
        fake.view.selected_text().unwrap(),
        numbers(top as u32 + 1, 497)
    );
    // Más lejos, más deprisa.
    let before = fake.offset();
    fake.view.drag_update(&grid, Some(above), 0.1, WORD_CHARS);
    let near = fake.offset() - before;
    let far_away = Pos2::new(5.0, -400.0);
    let before = fake.offset();
    fake.view
        .drag_update(&grid, Some(far_away), 0.1, WORD_CHARS);
    let far = fake.offset() - before;
    assert!(far > near && near >= 1, "{near} {far}");
    // Hasta el principio del historial, y ahí se para.
    while fake.view.drag_update(&grid, None, 0.1, WORD_CHARS) {}
    assert_eq!(fake.offset(), 491);
    assert_eq!(fake.view.selected_text().unwrap(), numbers(1, 497));
    // Y viceversa: por debajo de la última fila, de vuelta hasta el final.
    let below = Pos2::new(5.0, grid.rows as f32 * 20.0 + 50.0);
    while fake.view.drag_update(&grid, Some(below), 0.1, WORD_CHARS) {}
    assert_eq!(fake.offset(), 0);
    // La selección va ahora del 497 a la última fila (la del indicador).
    assert_eq!(fake.view.selected_text().unwrap(), "\n498\n499\n500\n$");
    fake.view.drag_end();
    assert!(!fake.view.drag_update(&grid, Some(above), 0.1, WORD_CHARS));
}

#[test]
fn the_wheel_while_dragging_keeps_the_selection() {
    let mut fake = Fake::new(40, 10);
    fake.seq(1, 100);
    let grid = grid(&fake.view);
    // Desde el final de la línea del 100 (fila 8) hasta su principio.
    fake.view.drag_begin((8, 39), at((8, 39)));
    fake.view
        .drag_update(&grid, Some(at((8, 0))), 0.016, WORD_CHARS);
    assert_eq!(fake.view.selected_text().unwrap(), "100");
    // La rueda sube 20 filas: el ratón queda sobre otro texto y la
    // selección crece hasta él.
    fake.view.scroll_view(20);
    fake.view.drag_update(&grid, None, 0.016, WORD_CHARS);
    assert_eq!(fake.view.selected_text().unwrap(), numbers(80, 100));
    fake.view.drag_end();
    // Ya soltado, la rueda no la cambia.
    fake.view.scroll_view(-20);
    assert_eq!(fake.view.selected_text().unwrap(), numbers(80, 100));
}

#[test]
fn new_output_while_selecting_moves_the_text_not_the_selection() {
    let mut fake = Fake::new(40, 10);
    fake.seq(1, 20);
    let grid = grid(&fake.view);
    // Del 13 (fila 1) al 15 (fila 3).
    fake.view.drag_begin((1, 0), at((1, 0)));
    fake.view
        .drag_update(&grid, Some(at((3, 1))), 0.016, WORD_CHARS);
    assert_eq!(fake.view.selected_text().unwrap(), numbers(13, 15));
    // Llega salida: el 13 sube dos filas y el ratón, quieto, queda sobre
    // el 17.
    fake.seq(21, 22);
    assert_eq!(fake.view.selected_text().unwrap(), numbers(13, 15));
    fake.view.drag_update(&grid, None, 0.016, WORD_CHARS);
    assert_eq!(fake.view.selected_text().unwrap(), numbers(13, 17));
    fake.view.drag_end();
    // Mucha salida: lo seleccionado se va al historial y sigue ahí.
    fake.seq(23, 300);
    assert_eq!(fake.view.selected_text().unwrap(), numbers(13, 17));
}

#[test]
fn the_selection_is_dropped_when_its_text_is_gone() {
    // Un historial pequeño (el del reproductor de grabaciones).
    let mut view = TerminalView::viewer(20, 5);
    let lines: String = (1..=VIEWER_LINES).map(|n| format!("{n}\r\n")).collect();
    view.viewer_feed(lines.as_bytes());
    // Lo más antiguo que queda.
    view.scroll_view(i64::MAX / 2);
    let first = VIEWER_LINES - 2000 - 4 + 1;
    view.select_cells((0, 0), (1, 3));
    assert_eq!(
        view.selected_text().unwrap(),
        format!("{first}\n{}", first + 1)
    );
    // Una línea más tira la primera del historial: ya no hay selección (y
    // nada se rompe).
    view.viewer_feed(b"otra\r\n");
    assert_eq!(view.selection, None);
    assert_eq!(view.selected_text(), None);
    assert!(!view.has_selection());

    let mut fake = Fake::new(40, 10);
    fake.seq(1, 30);
    let alive = |fake: &mut Fake| fake.view.selected_text().is_some();
    // Borrar dentro de una línea (una barra de progreso, el indicador) no
    // la suelta…
    fake.view.select_cells((7, 0), (9, 1));
    fake.feed(b"\x1b[8;1H\x1b[K");
    assert!(alive(&mut fake));
    // …limpiar la pantalla, sí.
    fake.feed(b"\x1b[H\x1b[2J");
    assert!(!alive(&mut fake));
    // Lo del historial se va al limpiar el historial (`clear` hace las dos
    // cosas), o con el botón del menú.
    fake.seq(31, 60);
    fake.view.scroll_view(15);
    fake.view.select_cells((0, 0), (2, 1));
    fake.feed(b"\x1b[H\x1b[2J");
    assert!(alive(&mut fake));
    fake.feed(b"\x1b[3J");
    assert!(!alive(&mut fake));
    fake.seq(61, 90);
    fake.view.scroll_view(15);
    fake.view.select_cells((0, 0), (2, 1));
    fake.view.clear_history();
    assert!(!alive(&mut fake));
    // Insertar líneas sobre ella la mueve: se suelta.
    fake.view.select_cells((5, 0), (6, 1));
    fake.feed(b"\x1b[3;1H\x1b[2L");
    assert!(!alive(&mut fake));
    // Entrar en la pantalla alternativa (less, vim…) o salir de ella, y
    // reiniciar el terminal, también.
    fake.view.select_cells((0, 0), (1, 1));
    assert!(alive(&mut fake));
    fake.feed(b"\x1b[?1049h\x1b[Hhola");
    assert!(!alive(&mut fake));
    fake.view.select_cells((0, 0), (0, 3));
    assert_eq!(fake.view.selected_text().as_deref(), Some("hola"));
    fake.feed(b"\x1b[?1049l");
    assert!(!alive(&mut fake));
    fake.view.select_cells((0, 0), (1, 1));
    assert!(alive(&mut fake));
    fake.feed(b"\x1bc");
    assert_eq!(fake.view.selection, None);
}

/// Líneas que se dan al reproductor (más de las que caben en su historial).
const VIEWER_LINES: u32 = 2100;

#[test]
fn the_alternate_screen_has_no_history_to_scroll() {
    let mut fake = Fake::new(40, 10);
    fake.seq(1, 100);
    fake.feed(b"\x1b[?1049h\x1b[Huno\r\ndos\r\ntres");
    let grid = grid(&fake.view);
    fake.view.drag_begin((2, 3), at((2, 3)));
    let above = Pos2::new(5.0, -100.0);
    assert!(!fake.view.drag_update(&grid, Some(above), 0.1, WORD_CHARS));
    assert_eq!(fake.offset(), 0);
    // Se selecciona hasta la primera fila, sin más.
    assert_eq!(fake.view.selected_text().unwrap(), "uno\ndos\ntres");
}

#[test]
fn shift_click_extends_the_selection() {
    let mut fake = Fake::new(40, 10);
    fake.feed(b"uno dos tres\r\ncuatro cinco\r\nseis siete ocho");
    // Sin nada seleccionado, Mayús+clic no hace nada especial.
    assert!(!fake.view.extend_selection((2, 3), WORD_CHARS));
    fake.view.select_cells((0, 4), (0, 6));
    assert_eq!(fake.view.selected_text().unwrap(), "dos");
    assert!(fake.view.extend_selection((1, 8), WORD_CHARS));
    assert_eq!(fake.view.selected_text().unwrap(), "dos tres\ncuatro ci");
    // Hacia atrás, desde el mismo punto de partida.
    assert!(fake.view.extend_selection((0, 0), WORD_CHARS));
    assert_eq!(fake.view.selected_text().unwrap(), "uno d");
    // Tras un doble clic, de palabra en palabra.
    fake.view.pick_press(2, (1, 1), WORD_CHARS);
    assert_eq!(fake.view.selected_text().unwrap(), "cuatro");
    assert!(fake.view.extend_selection((2, 6), WORD_CHARS));
    assert_eq!(
        fake.view.selected_text().unwrap(),
        "cuatro cinco\nseis siete"
    );
    // Arrastrar después sigue ampliando lo mismo.
    let grid = grid(&fake.view);
    fake.view.drag_begin((2, 6), at((2, 6)));
    fake.view
        .drag_update(&grid, Some(at((2, 12))), 0.016, WORD_CHARS);
    assert_eq!(
        fake.view.selected_text().unwrap(),
        "cuatro cinco\nseis siete ocho"
    );
}

#[test]
fn double_and_triple_click_still_work_on_the_history() {
    let mut fake = Fake::new(40, 10);
    fake.seq(1, 30);
    fake.feed(b"ssh ana@web:/var/log\r\n");
    fake.seq(31, 35);
    // La línea de «ssh …» se ve en la fila 3; tres filas más arriba en el
    // historial, en la 6.
    fake.view.scroll_view(3);
    fake.view.pick_press(2, (6, 6), WORD_CHARS);
    assert_eq!(fake.view.selected_text().unwrap(), "ana@web:/var/log");
    fake.view.scroll_view(-3);
    assert_eq!(fake.view.selected_text().unwrap(), "ana@web:/var/log");
    fake.view.pick_press(3, (3, 0), WORD_CHARS);
    assert_eq!(fake.view.selected_text().unwrap(), "ssh ana@web:/var/log");
}

#[test]
fn speed_and_edges() {
    let grid = Grid {
        origin: Pos2::new(10.0, 30.0),
        cell: Vec2::new(8.0, 16.0),
        rows: 10,
        cols: 80,
    };
    assert_eq!(grid.outside(Pos2::new(50.0, 30.0)), None);
    assert_eq!(grid.outside(Pos2::new(50.0, 189.0)), None);
    assert_eq!(grid.outside(Pos2::new(50.0, 14.0)), Some(1.0));
    assert!(grid.outside(Pos2::new(50.0, 190.0)).unwrap() < 0.0);
    assert!((grid.outside(Pos2::new(50.0, 222.0)).unwrap() + 2.0).abs() < 0.01);
    // Fuera, la celda del borde.
    assert_eq!(grid.cell_at(Pos2::new(-100.0, -100.0)), (0, 0));
    assert_eq!(grid.cell_at(Pos2::new(5000.0, 5000.0)), (9, 79));
    // Hacia arriba positivo, hacia abajo negativo; más deprisa cuanto más
    // lejos, con un tope.
    assert!(scroll_speed(0.01) > 0.0 && scroll_speed(-0.01) < 0.0);
    assert!(scroll_speed(0.5) < scroll_speed(3.0));
    assert!(scroll_speed(3.0) < scroll_speed(10.0));
    assert_eq!(scroll_speed(1000.0), SCROLL_MAX);
    assert_eq!(scroll_speed(-1000.0), -SCROLL_MAX);
}
