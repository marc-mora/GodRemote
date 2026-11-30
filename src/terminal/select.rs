//! Selección con el ratón por palabras y por líneas: doble clic elige la
//! palabra bajo el puntero, triple clic la línea entera (aunque esté partida
//! en varias filas), y arrastrar después amplía de palabra en palabra o de
//! línea en línea.
//!
//! «Palabra»: letras y números (de cualquier alfabeto) y los caracteres que
//! diga el ajuste ([`crate::keymap::WORD_CHARS`] de fábrica, como el
//! terminal de GNOME más los dos puntos), para que un doble clic coja de una
//! vez `usuario@servidor:/var/log/syslog`, una IP o una dirección web. Se
//! busca en la pantalla que se ve (también con el historial desplazado) y
//! lo elegido se guarda atado al texto, como el resto de la selección
//! (véase [`super::selection`]).

use egui::Pos2;

use super::TerminalView;
use super::selection::{Point, Selection};

/// Una celda: fila y columna de lo que se ve.
pub(super) type Cell = (u16, u16);

/// De qué en qué se amplía la selección al arrastrar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Unit {
    #[default]
    Char,
    Word,
    Line,
}

/// Lo que hace falta recordar entre fotogramas: las pulsaciones seguidas y
/// la palabra o la línea de la que se partió.
#[derive(Debug, Default)]
pub(super) struct Picking {
    /// Última pulsación: cuándo, dónde y cuántas van seguidas.
    last: Option<(f64, Pos2, u8)>,
    pub unit: Unit,
    /// La palabra o la línea del doble o el triple clic (atada al texto).
    anchor: Option<(Point, Point)>,
}

/// Distancia máxima (en puntos) entre dos pulsaciones para que cuenten
/// como seguidas.
const SAME_PLACE: f32 = 6.0;

impl Picking {
    /// Una pulsación del botón principal: devuelve cuántas van seguidas (1,
    /// 2 o 3; la cuarta vuelve a empezar). `delay`: lo que puede pasar entre
    /// una y otra.
    pub fn press(&mut self, time: f64, pos: Pos2, delay: f64) -> u8 {
        let count = match self.last {
            Some((at, last_pos, count))
                if time - at <= delay && last_pos.distance(pos) <= SAME_PLACE && count < 3 =>
            {
                count + 1
            }
            _ => 1,
        };
        self.last = Some((time, pos, count));
        count
    }
}

/// Qué es cada celda para el doble clic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Word,
    Space,
    /// Otro signo: se elige solo él.
    Other,
}

fn class_of(c: char, word_chars: &str) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || word_chars.contains(c) {
        Class::Word
    } else {
        Class::Other
    }
}

/// El carácter de una celda (espacio si está vacía; el de la celda
/// anterior si es la segunda mitad de uno ancho).
fn char_at(screen: &vt100::Screen, row: u16, col: u16) -> char {
    let Some(cell) = screen.cell(row, col) else {
        return ' ';
    };
    if cell.is_wide_continuation() && col > 0 {
        return char_at(screen, row, col - 1);
    }
    cell.contents().chars().next().unwrap_or(' ')
}

/// Primera y última fila de la línea lógica de `row` (las filas partidas
/// por el ancho del terminal van juntas).
fn logical_rows(screen: &vt100::Screen, row: u16) -> (u16, u16) {
    let rows = screen.size().0.get();
    let mut top = row;
    while top > 0 && screen.row_wrapped(top - 1) {
        top -= 1;
    }
    let mut bottom = row;
    while bottom + 1 < rows && screen.row_wrapped(bottom) {
        bottom += 1;
    }
    (top, bottom)
}

/// Signos que no se quedan al final de una palabra aunque sean de palabra:
/// el punto de una frase, los dos puntos de «fichero.rs:42:»…
const TRAILING: [char; 4] = ['.', ',', ':', '?'];

/// La palabra bajo `cell`: sus celdas primera y última. Sobre un espacio,
/// todos los espacios seguidos; sobre otro signo, solo él.
pub(super) fn word_at(screen: &vt100::Screen, cell: Cell, word_chars: &str) -> (Cell, Cell) {
    let cols = screen.size().1.get();
    let (top, bottom) = logical_rows(screen, cell.0);
    let cells: Vec<(Cell, char)> = (top..=bottom)
        .flat_map(|row| (0..cols).map(move |col| (row, col)))
        .map(|(row, col)| ((row, col), char_at(screen, row, col)))
        .collect();
    let Some(at) = cells.iter().position(|(c, _)| *c == cell) else {
        return (cell, cell);
    };
    let class = |i: usize| class_of(cells[i].1, word_chars);
    let wanted = class(at);
    let (mut start, mut end) = (at, at);
    if wanted == Class::Other {
        // (Con sus dos mitades, si es un signo ancho.)
        if at > 0 && is_continuation(screen, cells[at].0) {
            start = at - 1;
        }
        if end + 1 < cells.len() && is_continuation(screen, cells[end + 1].0) {
            end += 1;
        }
        return (cells[start].0, cells[end].0);
    }
    while start > 0 && class(start - 1) == wanted {
        start -= 1;
    }
    while end + 1 < cells.len() && class(end + 1) == wanted {
        end += 1;
    }
    if wanted == Class::Word {
        while end > at && TRAILING.contains(&cells[end].1) {
            end -= 1;
        }
    }
    (cells[start].0, cells[end].0)
}

fn is_continuation(screen: &vt100::Screen, (row, col): Cell) -> bool {
    screen
        .cell(row, col)
        .is_some_and(|cell| cell.is_wide_continuation())
}

/// La línea lógica bajo `cell`, entera.
pub(super) fn line_at(screen: &vt100::Screen, cell: Cell) -> (Cell, Cell) {
    let cols = screen.size().1.get();
    let (top, bottom) = logical_rows(screen, cell.0);
    ((top, 0), (bottom, cols.saturating_sub(1)))
}

/// La palabra o la línea bajo `cell` (con `Unit::Char`, la propia celda).
pub(super) fn unit_at(
    screen: &vt100::Screen,
    unit: Unit,
    cell: Cell,
    word_chars: &str,
) -> (Cell, Cell) {
    match unit {
        Unit::Char => (cell, cell),
        Unit::Word => word_at(screen, cell, word_chars),
        Unit::Line => line_at(screen, cell),
    }
}

impl TerminalView {
    /// Pulsación del botón principal sobre `cell`, la `count`-ésima seguida:
    /// con dos se elige la palabra y con tres la línea.
    pub(super) fn pick_press(&mut self, count: u8, cell: Cell, word_chars: &str) {
        let unit = match count {
            2 => Unit::Word,
            3 => Unit::Line,
            _ => Unit::Char,
        };
        self.picking.unit = unit;
        if unit == Unit::Char {
            self.picking.anchor = None;
            return;
        }
        let (start, end) = unit_at(self.parser.screen(), unit, cell, word_chars);
        let range = (self.point_at(start), self.point_at(end));
        self.picking.anchor = Some(range);
        self.selection = Some(Selection {
            alternate: self.cell_view().alternate,
            anchor: range.0,
            head: range.1,
        });
    }

    /// Arrastrando tras un doble o un triple clic: la selección va de la
    /// palabra (o la línea) de partida a la que hay bajo `cell`. Devuelve
    /// `false` si la selección es de carácter en carácter. (Si se ha
    /// soltado entretanto, porque su texto ya no está, no vuelve.)
    pub(super) fn pick_drag(&mut self, cell: Cell, word_chars: &str) -> bool {
        let Some((anchor_start, anchor_end)) = self.picking.anchor else {
            return false;
        };
        if self.picking.unit == Unit::Char {
            return false;
        }
        let (start, end) = unit_at(self.parser.screen(), self.picking.unit, cell, word_chars);
        let (start, end) = (self.point_at(start), self.point_at(end));
        if let Some(selection) = &mut self.selection {
            selection.anchor = start.min(anchor_start);
            selection.head = end.max(anchor_end);
        }
        true
    }

    /// La selección es de palabras o de líneas (doble o triple clic).
    pub(super) fn picking_by_unit(&self) -> bool {
        self.picking.unit != Unit::Char
    }
}

#[cfg(test)]
mod tests;
