//! Cómo se asocia algo a unas celdas de la pantalla y se sigue con ellas al
//! desplazarse el texto, al redimensionar y en el historial.
//!
//! vt100 no deja guardar nada propio en sus celdas, así que se cuenta en
//! «filas absolutas»: la primera fila que se escribió en el terminal es la 0
//! y cada fila nueva tiene el número siguiente, para siempre. Lo que se
//! quiera atar a unas celdas guarda su fila absoluta y su columna, y al
//! pintar se busca dónde se ve esa fila ahora. La cuenta sale de dos datos
//! de vt100:
//!
//! - cuántas filas se han caído ya por arriba del historial (la llamada
//!   `on_scroll` de vt100, que las va contando: [`Scrolled`]), y
//! - cuántas hay en el historial ahora (`Screen::scrollback_len`).
//!
//! La fila 0 de la pantalla (la de arriba de lo que no es historial) es
//! entonces la `caídas + en el historial`. vt100 mantiene la cuenta al
//! desplazar, al redimensionar (las filas que bajan del historial a la
//! pantalla, o que suben) y al borrar el historial con `CSI 3 J`. La
//! pantalla alternativa (vim, less…) no tiene historial y lleva su propia
//! cuenta.
//!
//! Lo que mueve el texto sin que cambie la cuenta (zonas de desplazamiento
//! con margen arriba, insertar o borrar líneas) o lo borra (`CSI J`,
//! `CSI K`…) se trata con [`Erased`]: lo que estuviera atado a esas celdas
//! se suelta. Y, por si algo se escapa, lo atado guarda el carácter de cada
//! celda y solo se da por bueno donde sigue estando ese carácter: lo peor
//! que puede pasar es que algo deje de verse, no que aparezca donde no es.

use std::collections::VecDeque;

/// Filas que vt100 ha tirado por arriba, de cada pantalla.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Scrolled {
    pub main: u64,
    pub alternate: u64,
}

/// Dónde está, en filas absolutas, lo que se ve y lo que hay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    /// La pantalla alternativa está en uso.
    pub alternate: bool,
    /// Fila absoluta de la fila 0 de la pantalla (sin historial).
    pub top: u64,
    /// Fila absoluta más antigua que aún existe (la primera del historial).
    pub first: u64,
    /// Filas del historial que se están mirando (0: la pantalla).
    pub offset: usize,
    pub rows: u16,
    pub cols: u16,
}

impl View {
    pub fn of(screen: &vt100::Screen, scrolled: Scrolled) -> Self {
        let (rows, cols) = screen.size();
        let alternate = screen.alternate_screen();
        let (first, history) = if alternate {
            (scrolled.alternate, 0)
        } else {
            (scrolled.main, screen.scrollback_len() as u64)
        };
        View {
            alternate,
            top: first + history,
            first,
            offset: screen.scrollback(),
            rows: rows.get(),
            cols: cols.get(),
        }
    }

    /// Fila absoluta de la primera fila que se ve.
    pub fn view_top(&self) -> u64 {
        self.top.saturating_sub(self.offset as u64)
    }

    /// Fila absoluta de una fila de la pantalla (sin contar el historial:
    /// las coordenadas del cursor).
    pub fn absolute(&self, row: u16) -> u64 {
        self.top + row as u64
    }

    /// Fila que se ve en `absolute`, si se ve.
    pub fn visible(&self, absolute: u64) -> Option<u16> {
        let row = absolute.checked_sub(self.view_top())?;
        (row < self.rows as u64).then_some(row as u16)
    }
}

/// Celdas que una secuencia acaba de borrar o de mover (sin que cambie la
/// cuenta de filas): filas absolutas y, en la primera y la última, desde y
/// hasta qué columna.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Erased {
    pub alternate: bool,
    /// Primera y última fila (incluida).
    pub rows: (u64, u64),
    /// Primera columna de la primera fila.
    pub first_col: u16,
    /// Última columna (incluida) de la última fila.
    pub last_col: u16,
    /// No empieza en el cursor: es la pantalla entera (o desde arriba),
    /// esté donde esté.
    pub whole: bool,
}

impl Erased {
    pub fn hits(&self, alternate: bool, row: u64, col: u16) -> bool {
        alternate == self.alternate
            && (self.rows.0..=self.rows.1).contains(&row)
            && !(row == self.rows.0 && col < self.first_col)
            && !(row == self.rows.1 && col > self.last_col)
    }

    /// ¿Toca alguna de las columnas `[from, to)` de `row`?
    pub fn hits_span(&self, alternate: bool, row: u64, from: u16, to: u16) -> bool {
        (from..to).any(|col| self.hits(alternate, row, col))
    }
}

/// Lo que borra o mueve la secuencia `seq` (una CSI o ESC completa) con el
/// cursor en `(row, col)`. Se consulta antes de dársela a vt100.
pub fn erased_by(seq: &[u8], view: &View, cursor: (u16, u16)) -> Option<Erased> {
    let (row, col) = cursor;
    let last_row = view.rows.saturating_sub(1);
    let last_col = view.cols.saturating_sub(1);
    let region = |first: (u16, u16), last: (u16, u16)| Erased {
        alternate: view.alternate,
        rows: (view.absolute(first.0), view.absolute(last.0)),
        first_col: first.1,
        last_col: last.1,
        whole: false,
    };
    let whole = |first: (u16, u16), last: (u16, u16)| Erased {
        whole: true,
        ..region(first, last)
    };
    // ESC M (subir una línea) en la fila de arriba baja todo el texto.
    if seq == b"\x1bM" {
        return (row == 0).then(|| whole((0, 0), (last_row, last_col)));
    }
    let body = seq.strip_prefix(b"\x1b[")?;
    let (&last, params) = body.split_last()?;
    // `CSI ? J` y `CSI ? K` (borrado selectivo) borran igual para vt100.
    let params = params.strip_prefix(b"?").unwrap_or(params);
    if !params.iter().all(|b| b.is_ascii_digit() || *b == b';') {
        return None;
    }
    let first = std::str::from_utf8(params)
        .ok()?
        .split(';')
        .next()
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or(0);
    let col = col.min(last_col);
    match last {
        b'J' => match first {
            0 => Some(region((row, col), (last_row, last_col))),
            1 => Some(whole((0, 0), (row, col))),
            2 => Some(whole((0, 0), (last_row, last_col))),
            // (`3`, el historial, lo cuenta vt100.)
            _ => None,
        },
        b'K' => match first {
            0 => Some(region((row, col), (row, last_col))),
            1 => Some(region((row, 0), (row, col))),
            2 => Some(region((row, 0), (row, last_col))),
            _ => None,
        },
        // Insertar, borrar o tachar caracteres: el resto de la fila se mueve.
        b'@' | b'P' => Some(region((row, col), (row, last_col))),
        b'X' => {
            let count = first.max(1).min(u16::MAX as u32) as u16;
            Some(region(
                (row, col),
                (row, col.saturating_add(count - 1).min(last_col)),
            ))
        }
        // Insertar o borrar líneas: lo de debajo se mueve.
        b'L' | b'M' => Some(region((row, 0), (last_row, last_col))),
        // Desplazar hacia abajo: se mueve todo.
        b'T' => Some(whole((0, 0), (last_row, last_col))),
        _ => None,
    }
}

/// Celda donde vt100 acaba de escribir un carácter, sabiendo dónde estaba
/// el cursor antes (`before`, y la fila absoluta de arriba) y dónde está
/// después: `(fila absoluta, columna, ancho)`. `None` si no ha escrito en
/// ninguna celda nueva (un carácter de ancho cero se suma a la anterior).
pub fn written_cell(
    before: (u16, u16),
    top_before: u64,
    after: (u16, u16),
    top_after: u64,
) -> Option<(u64, u16, u16)> {
    if before == after && top_before == top_after {
        return None;
    }
    if after.0 == before.0 && top_after == top_before && after.1 > before.1 {
        // En la misma fila: donde estaba el cursor.
        Some((top_after + after.0 as u64, before.1, after.1 - before.1))
    } else if after.1 > 0 {
        // No cabía y ha pasado al principio de la fila siguiente.
        Some((top_after + after.0 as u64, 0, after.1))
    } else {
        None
    }
}

/// Lo más que se recuerda de los enlaces con texto (OSC 8).
pub const MAX_LINKS: usize = 500;
/// Celdas de un mismo enlace que se recuerdan (el resto del texto se ve,
/// pero no es enlace).
pub const MAX_LINK_CELLS: usize = 1000;
/// Celdas de todos los enlaces juntos.
pub const MAX_TOTAL_CELLS: usize = 50_000;
/// Caracteres del texto de un enlace que se guardan para el aviso.
const MAX_LINK_TEXT: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LinkCell {
    row: u64,
    col: u16,
    width: u16,
    ch: char,
}

/// Un enlace con texto propio.
#[derive(Debug, Clone)]
struct Hyperlink {
    serial: u64,
    uri: String,
    id: Option<String>,
    alternate: bool,
    cells: Vec<LinkCell>,
    /// Primera y última fila de sus celdas (para descartarlo deprisa).
    rows: (u64, u64),
    /// Lo que se escribió con él (para ver si aparenta otra dirección).
    text: String,
}

/// Un enlace con texto propio tal como se ve ahora.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub uri: String,
    /// Lo que dice su texto.
    pub text: String,
    /// Sus tramos visibles: fila, primera columna y la siguiente a la
    /// última.
    pub spans: Vec<(u16, u16, u16)>,
}

/// Los enlaces con texto propio (OSC 8) que se han escrito en el terminal.
#[derive(Debug, Default)]
pub struct Hyperlinks {
    links: VecDeque<Hyperlink>,
    /// El que está abierto: lo que se escriba ahora es parte de él.
    open: Option<u64>,
    next_serial: u64,
    total_cells: usize,
}

impl Hyperlinks {
    /// Hay un enlace abierto: hay que anotar dónde cae cada carácter.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Empieza un enlace (y termina el que hubiera: no se anidan).
    pub fn open(&mut self, uri: String, id: Option<String>, alternate: bool) {
        // Otro trozo del mismo enlace (mismo id y dirección): sigue en él.
        if id.is_some()
            && let Some(link) = self
                .links
                .iter()
                .rev()
                .take(8)
                .find(|l| l.id == id && l.uri == uri && l.alternate == alternate)
        {
            self.open = Some(link.serial);
            return;
        }
        if self.links.len() >= MAX_LINKS
            && let Some(old) = self.links.pop_front()
        {
            self.total_cells -= old.cells.len();
        }
        self.next_serial += 1;
        self.links.push_back(Hyperlink {
            serial: self.next_serial,
            uri,
            id,
            alternate,
            cells: vec![],
            rows: (u64::MAX, 0),
            text: String::new(),
        });
        self.open = Some(self.next_serial);
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    /// Lo escrito en esta celda es parte del enlace abierto.
    pub fn record(&mut self, alternate: bool, (row, col, width): (u64, u16, u16), ch: char) {
        let Some(serial) = self.open else {
            return;
        };
        if self.total_cells >= MAX_TOTAL_CELLS {
            self.drop_oldest_cells();
        }
        let Some(link) = self.links.iter_mut().rev().find(|l| l.serial == serial) else {
            self.open = None;
            return;
        };
        if link.alternate != alternate || link.cells.len() >= MAX_LINK_CELLS {
            return;
        }
        let before = link.cells.len();
        // Si se vuelve a escribir encima de una celda suya (el cursor ha
        // vuelto atrás), vale la última.
        if link
            .cells
            .last()
            .is_some_and(|last| (row, col) <= (last.row, last.col))
        {
            link.cells.retain(|c| !(c.row == row && c.col == col));
        }
        link.cells.push(LinkCell {
            row,
            col,
            width,
            ch,
        });
        link.rows = (link.rows.0.min(row), link.rows.1.max(row));
        if link.text.chars().count() < MAX_LINK_TEXT {
            link.text.push(ch);
        }
        self.total_cells = self.total_cells + link.cells.len() - before;
    }

    /// Hace sitio quitando los enlaces más antiguos (salvo el abierto).
    fn drop_oldest_cells(&mut self) {
        while self.total_cells >= MAX_TOTAL_CELLS {
            let Some(index) = self.links.iter().position(|l| Some(l.serial) != self.open) else {
                return;
            };
            if let Some(old) = self.links.remove(index) {
                self.total_cells -= old.cells.len();
            }
        }
    }

    /// Suelta lo que haya en celdas borradas o movidas.
    pub fn erase(&mut self, erased: &Erased) {
        let mut touched = false;
        for link in &mut self.links {
            if link.alternate != erased.alternate
                || link.rows.1 < erased.rows.0
                || link.rows.0 > erased.rows.1
            {
                continue;
            }
            let before = link.cells.len();
            link.cells
                .retain(|c| !erased.hits_span(link.alternate, c.row, c.col, c.col + c.width));
            touched |= link.cells.len() != before;
        }
        if touched {
            self.tidy();
        }
    }

    /// Olvida lo que ya no existe: las filas que se han caído del historial
    /// y lo de la pantalla alternativa al entrar o salir de ella.
    pub fn forget(&mut self, scrolled: Scrolled, alternate_too: bool) {
        for link in &mut self.links {
            if link.alternate && alternate_too {
                link.cells.clear();
            }
            let first = if link.alternate {
                scrolled.alternate
            } else {
                scrolled.main
            };
            if link.rows.0 < first {
                link.cells.retain(|c| c.row >= first);
            }
        }
        self.tidy();
    }

    /// Olvida todo (el terminal se ha reiniciado).
    pub fn clear(&mut self) {
        *self = Self {
            next_serial: self.next_serial,
            ..Self::default()
        };
    }

    fn tidy(&mut self) {
        let open = self.open;
        self.links
            .retain(|l| !l.cells.is_empty() || Some(l.serial) == open);
        self.total_cells = self.links.iter().map(|l| l.cells.len()).sum();
    }

    /// Los enlaces que se ven, con sus tramos. `still_there(fila, columna,
    /// carácter)` dice si esa celda visible sigue teniendo ese carácter.
    pub fn shown(&self, view: &View, still_there: impl Fn(u16, u16, char) -> bool) -> Vec<Shown> {
        let mut out = vec![];
        for link in self.links.iter().filter(|l| l.alternate == view.alternate) {
            let mut cells: Vec<(u16, u16, u16)> = link
                .cells
                .iter()
                .filter_map(|c| {
                    let row = view.visible(c.row)?;
                    (c.col < view.cols && still_there(row, c.col, c.ch)).then_some((
                        row,
                        c.col,
                        (c.col + c.width).min(view.cols),
                    ))
                })
                .collect();
            if cells.is_empty() {
                continue;
            }
            cells.sort_unstable();
            // Celdas seguidas de la misma fila, en un tramo.
            let mut spans: Vec<(u16, u16, u16)> = vec![];
            for (row, start, end) in cells {
                match spans.last_mut() {
                    Some(last) if last.0 == row && last.2 >= start => last.2 = last.2.max(end),
                    _ => spans.push((row, start, end)),
                }
            }
            out.push(Shown {
                uri: link.uri.clone(),
                text: link.text.clone(),
                spans,
            });
        }
        out
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.links.len()
    }

    #[cfg(test)]
    pub fn cells(&self) -> usize {
        self.total_cells
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(top: u64, offset: usize) -> View {
        View {
            alternate: false,
            top,
            first: 0,
            offset,
            rows: 5,
            cols: 10,
        }
    }

    #[test]
    fn absolute_rows_map_to_what_is_seen() {
        let v = view(100, 0);
        assert_eq!(v.absolute(2), 102);
        assert_eq!(v.visible(102), Some(2));
        assert_eq!(v.visible(99), None);
        assert_eq!(v.visible(105), None);
        // Mirando el historial, se ven filas de antes.
        let v = view(100, 3);
        assert_eq!(v.view_top(), 97);
        assert_eq!(v.visible(97), Some(0));
        assert_eq!(v.visible(102), None);
    }

    #[test]
    fn erasing_sequences_are_understood() {
        let v = view(100, 0);
        let at = |seq: &[u8]| erased_by(seq, &v, (2, 4));
        let region = |rows: (u64, u64), first_col, last_col| {
            Some(Erased {
                alternate: false,
                rows,
                first_col,
                last_col,
                whole: false,
            })
        };
        let whole = |rows: (u64, u64), first_col, last_col| {
            region(rows, first_col, last_col).map(|e| Erased { whole: true, ..e })
        };
        assert_eq!(at(b"\x1b[J"), region((102, 104), 4, 9));
        assert_eq!(at(b"\x1b[0J"), region((102, 104), 4, 9));
        assert_eq!(at(b"\x1b[1J"), whole((100, 102), 0, 4));
        assert_eq!(at(b"\x1b[2J"), whole((100, 104), 0, 9));
        assert_eq!(at(b"\x1b[?2J"), whole((100, 104), 0, 9));
        assert_eq!(at(b"\x1b[3J"), None);
        assert_eq!(at(b"\x1b[K"), region((102, 102), 4, 9));
        assert_eq!(at(b"\x1b[1K"), region((102, 102), 0, 4));
        assert_eq!(at(b"\x1b[2K"), region((102, 102), 0, 9));
        assert_eq!(at(b"\x1b[3X"), region((102, 102), 4, 6));
        assert_eq!(at(b"\x1b[99X"), region((102, 102), 4, 9));
        assert_eq!(at(b"\x1b[2P"), region((102, 102), 4, 9));
        assert_eq!(at(b"\x1b[L"), region((102, 104), 0, 9));
        assert_eq!(at(b"\x1b[T"), whole((100, 104), 0, 9));
        // Lo que no borra nada.
        for seq in [
            &b"\x1b[31m"[..],
            b"\x1b[H",
            b"\x1b[>c",
            b"\x1b[ q",
            b"\x1bM",
            b"\x1b7",
        ] {
            assert_eq!(at(seq), None, "{seq:?}");
        }
        // ESC M solo mueve el texto desde la fila de arriba.
        assert_eq!(erased_by(b"\x1bM", &v, (0, 3)), whole((100, 104), 0, 9));
        let e = at(b"\x1b[K").unwrap();
        assert!(e.hits(false, 102, 4) && !e.hits(false, 102, 3) && !e.hits(true, 102, 5));
        assert!(e.hits_span(false, 102, 2, 5) && !e.hits_span(false, 102, 0, 4));
    }

    #[test]
    fn the_written_cell_follows_the_cursor() {
        // Normal, ancho doble, sin moverse (combinación), al final de la
        // fila y bajando una fila con desplazamiento.
        assert_eq!(written_cell((3, 5), 10, (3, 6), 10), Some((13, 5, 1)));
        assert_eq!(written_cell((3, 5), 10, (3, 7), 10), Some((13, 5, 2)));
        assert_eq!(written_cell((3, 5), 10, (3, 5), 10), None);
        assert_eq!(written_cell((3, 9), 10, (3, 10), 10), Some((13, 9, 1)));
        assert_eq!(written_cell((3, 10), 10, (4, 1), 10), Some((14, 0, 1)));
        assert_eq!(written_cell((4, 10), 10, (4, 1), 11), Some((15, 0, 1)));
    }

    #[test]
    fn links_are_bounded_and_let_go_of_erased_cells() {
        let mut links = Hyperlinks::default();
        // Sin enlace abierto no se anota nada.
        links.record(false, (0, 0, 1), 'x');
        assert_eq!(links.len(), 0);
        links.open("https://a.org".into(), None, false);
        for (col, ch) in "abc".chars().enumerate() {
            links.record(false, (5, col as u16, 1), ch);
        }
        links.close();
        let v = view(3, 0);
        let all = |_: u16, _: u16, _: char| true;
        assert_eq!(
            links.shown(&v, all),
            vec![Shown {
                uri: "https://a.org".into(),
                text: "abc".into(),
                spans: vec![(2, 0, 3)]
            }]
        );
        // Solo donde sigue estando su carácter.
        assert_eq!(
            links.shown(&v, |_, col, _| col != 1)[0].spans,
            [(2, 0, 1), (2, 2, 3)]
        );
        // Fuera de la vista, no está.
        assert!(links.shown(&view(20, 0), all).is_empty());
        // Un borrado que lo toca suelta esas celdas.
        links.erase(&Erased {
            alternate: false,
            rows: (5, 5),
            first_col: 2,
            last_col: 9,
            whole: false,
        });
        assert_eq!(links.shown(&v, all)[0].spans, [(2, 0, 2)]);
        // Las filas caídas del historial se olvidan.
        links.forget(
            Scrolled {
                main: 6,
                alternate: 0,
            },
            false,
        );
        assert_eq!(links.len(), 0);

        // Fragmentos con el mismo id son el mismo enlace.
        links.open("https://b.org".into(), Some("x".into()), false);
        links.record(false, (1, 0, 1), 'b');
        links.open("https://c.org".into(), None, false);
        links.record(false, (1, 1, 1), 'c');
        links.open("https://b.org".into(), Some("x".into()), false);
        links.record(false, (2, 0, 1), 'B');
        assert_eq!(links.len(), 2);
        let shown = links.shown(&view(0, 0), all);
        assert_eq!(shown[0].spans, [(1, 0, 1), (2, 0, 1)]);

        // Muchos enlaces, o muchas celdas: se olvidan los más antiguos.
        for n in 0..MAX_LINKS * 2 {
            links.open(format!("https://{n}.org"), None, false);
            links.record(false, (n as u64, 0, 1), 'z');
        }
        assert_eq!(links.len(), MAX_LINKS);
        for n in 0..MAX_TOTAL_CELLS * 2 / MAX_LINK_CELLS {
            links.open(format!("https://largo{n}.org"), None, false);
            for cell in 0..MAX_LINK_CELLS * 2 {
                links.record(false, (cell as u64 / 10, cell as u16 % 10, 1), 'z');
            }
            assert!(links.cells() <= MAX_TOTAL_CELLS);
        }
        let real: usize = links.links.iter().map(|l| l.cells.len()).sum();
        assert_eq!(real, links.cells());
        assert!(links.links.iter().all(|l| l.cells.len() <= MAX_LINK_CELLS));
    }
}
