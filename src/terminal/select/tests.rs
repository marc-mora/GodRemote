use super::*;
use crate::keymap::WORD_CHARS;

/// Una pantalla de `cols` columnas con este texto.
fn screen(cols: u16, text: &str) -> vt100::Parser {
    let size = |n| std::num::NonZeroU16::new(n).unwrap();
    let mut parser = vt100::Parser::new(size(6), size(cols), 0);
    parser.process(text.replace('\n', "\r\n").as_bytes());
    parser
}

/// El texto de la palabra bajo la celda.
fn word(parser: &vt100::Parser, cell: Cell) -> String {
    word_with(parser, cell, WORD_CHARS)
}

fn word_with(parser: &vt100::Parser, cell: Cell, chars: &str) -> String {
    let (start, end) = word_at(parser.screen(), cell, chars);
    parser
        .screen()
        .contents_between(start.0, start.1, end.0, end.1 + 1)
}

#[test]
fn a_word_takes_paths_addresses_and_ips_whole() {
    let p = screen(80, "ssh usuario@servidor:/var/log/syslog ya");
    for col in [4, 15, 22, 35] {
        assert_eq!(
            word(&p, (0, col)),
            "usuario@servidor:/var/log/syslog",
            "{col}"
        );
    }
    assert_eq!(word(&p, (0, 0)), "ssh");
    assert_eq!(word(&p, (0, 38)), "ya");

    // El punto de la frase no es de la IP; el paréntesis, tampoco de la
    // dirección.
    let p = screen(80, "ping 192.168.1.10. (https://ejemplo.com/a?b=c&d=e#f)");
    assert_eq!(word(&p, (0, 8)), "192.168.1.10");
    assert_eq!(word(&p, (0, 25)), "https://ejemplo.com/a?b=c&d=e#f");
    // Lo de grep: «fichero:línea:».
    let p = screen(80, "src/main.rs:42: error");
    assert_eq!(word(&p, (0, 3)), "src/main.rs:42");
    // Variables, comillas y rutas de Windows.
    let p = screen(80, r#"export A=b; echo "hola mundo" C:\Users\ana"#);
    assert_eq!(word(&p, (0, 8)), "A=b");
    assert_eq!(word(&p, (0, 19)), "hola");
    assert_eq!(word(&p, (0, 33)), r"C:\Users\ana");
    // Letras de cualquier alfabeto.
    let p = screen(80, "año añadido ñandú");
    assert_eq!(word(&p, (0, 6)), "añadido");
}

#[test]
fn spaces_signs_and_line_ends() {
    let p = screen(20, "inicio   (fin)");
    // Al principio y al final de la línea.
    assert_eq!(word(&p, (0, 0)), "inicio");
    assert_eq!(word(&p, (0, 11)), "fin");
    // Sobre un espacio, los espacios seguidos; sobre un signo, solo él.
    assert_eq!(word_at(p.screen(), (0, 7), WORD_CHARS), ((0, 6), (0, 8)));
    assert_eq!(word_at(p.screen(), (0, 9), WORD_CHARS), ((0, 9), (0, 9)));
    // Más allá del texto, el resto de la fila (vacía).
    assert_eq!(word_at(p.screen(), (0, 17), WORD_CHARS), ((0, 14), (0, 19)));
    // El punto sobre el que se pulsa sí se queda.
    let p = screen(20, "fin.");
    assert_eq!(word(&p, (0, 3)), "fin.");
    // Sin caracteres de palabra (el ajuste vacío), solo letras y números.
    let p = screen(80, "usuario@servidor:/ruta");
    assert_eq!(word_with(&p, (0, 2), ""), "usuario");
}

#[test]
fn wide_characters_are_one_cell_of_the_word() {
    // 日, 本 y 語 ocupan dos columnas cada uno.
    let p = screen(20, "日本語 x");
    for col in 0..6 {
        assert_eq!(
            word_at(p.screen(), (0, col), WORD_CHARS),
            ((0, 0), (0, 5)),
            "{col}"
        );
    }
    assert_eq!(word(&p, (0, 3)), "日本語");
    let p = screen(20, "a日b c");
    assert_eq!(word(&p, (0, 2)), "a日b");
    // Un signo ancho, con sus dos mitades.
    let p = screen(20, "x「y");
    assert_eq!(word_at(p.screen(), (0, 2), WORD_CHARS), ((0, 1), (0, 2)));
}

#[test]
fn split_lines_go_together() {
    // Diez columnas: la ruta sigue en la fila de abajo.
    let p = screen(10, "ls /una/ruta/larga x\nsiguiente");
    assert_eq!(word(&p, (0, 5)), "/una/ruta/larga");
    assert_eq!(word(&p, (1, 2)), "/una/ruta/larga");
    assert_eq!(word_at(p.screen(), (1, 2), WORD_CHARS), ((0, 3), (1, 7)));
    // La línea entera, sus dos filas; la de abajo es otra.
    assert_eq!(line_at(p.screen(), (1, 0)), ((0, 0), (1, 9)));
    assert_eq!(line_at(p.screen(), (2, 4)), ((2, 0), (2, 9)));
    let (start, end) = line_at(p.screen(), (0, 0));
    assert_eq!(
        p.screen()
            .contents_between(start.0, start.1, end.0, end.1 + 1),
        "ls /una/ruta/larga x"
    );
}

#[test]
fn presses_in_a_row_are_counted() {
    let mut picking = Picking::default();
    let here = Pos2::new(10.0, 10.0);
    assert_eq!(picking.press(0.0, here, 0.5), 1);
    assert_eq!(picking.press(0.2, here, 0.5), 2);
    assert_eq!(picking.press(0.4, Pos2::new(12.0, 11.0), 0.5), 3);
    // La cuarta vuelve a empezar.
    assert_eq!(picking.press(0.6, here, 0.5), 1);
    // Tarde, o en otro sitio, también.
    assert_eq!(picking.press(1.5, here, 0.5), 1);
    assert_eq!(picking.press(1.6, Pos2::new(60.0, 10.0), 0.5), 1);
}

#[test]
fn double_click_and_drag_grows_word_by_word() {
    let mut view = TerminalView::viewer(40, 4);
    view.parser
        .process(b"uno dos-tres cuatro\r\nsegunda linea larga");
    // Doble clic en «dos-tres».
    view.pick_press(2, (0, 6), WORD_CHARS);
    assert_eq!(view.selected_text().as_deref(), Some("dos-tres"));
    assert!(view.picking_by_unit());
    // Arrastrando hasta «cuatro»: de palabra en palabra.
    assert!(view.pick_drag((0, 15), WORD_CHARS));
    assert_eq!(view.selected_text().as_deref(), Some("dos-tres cuatro"));
    // Hacia atrás, hasta «uno», sin perder la de partida.
    view.pick_drag((0, 1), WORD_CHARS);
    assert_eq!(view.selected_text().as_deref(), Some("uno dos-tres"));
    // Triple clic: la línea; arrastrando, de línea en línea.
    view.pick_press(3, (0, 2), WORD_CHARS);
    assert_eq!(view.selected_text().as_deref(), Some("uno dos-tres cuatro"));
    view.pick_drag((1, 3), WORD_CHARS);
    assert_eq!(
        view.selected_text().as_deref(),
        Some("uno dos-tres cuatro\nsegunda linea larga")
    );
    // Una pulsación sola vuelve a la selección de carácter en carácter.
    view.pick_press(1, (0, 0), WORD_CHARS);
    assert!(!view.picking_by_unit());
    assert!(!view.pick_drag((0, 5), WORD_CHARS));
}

#[test]
fn a_one_letter_word_can_be_picked() {
    let mut view = TerminalView::viewer(20, 2);
    view.parser.process(b"ls a b");
    view.pick_press(2, (0, 3), WORD_CHARS);
    assert_eq!(view.selected_text().as_deref(), Some("a"));
    // Un clic solo en una celda no es una selección.
    view.pick_press(1, (0, 3), WORD_CHARS);
    view.selection = Some(((0, 3), (0, 3)));
    assert_eq!(view.selected_text(), None);
}
