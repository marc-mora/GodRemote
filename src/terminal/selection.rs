//! La selección con el ratón, atada al texto y no a la pantalla: guarda
//! filas absolutas (véase [`super::cells`]), así que sigue a su texto al
//! mover la rueda, al recorrer el historial y cuando llega salida nueva.
//!
//! - Arrastrar por encima de la primera fila (o por debajo de la última)
//!   desplaza el historial solo, más deprisa cuanto más lejos esté el
//!   ratón, y la selección se va ampliando; también con el ratón quieto o
//!   fuera de la ventana. Hacia abajo, hasta volver al final.
//! - La rueda durante el arrastre, o con algo seleccionado, no la borra: se
//!   mueve con el texto y se puede seguir arrastrando.
//! - Mayús+clic amplía la selección hasta el punto pulsado (de palabra en
//!   palabra o de línea en línea si se empezó con doble o triple clic).
//! - Copiar da el texto entero, aunque parte quede fuera de la vista: se lee
//!   solo lo seleccionado, página a página (nunca todo el historial).
//!
//! Se suelta cuando su texto deja de existir: si sale del historial, si se
//! limpia la pantalla o el historial, si una secuencia mueve las líneas en
//! que está, al reiniciar el terminal y al entrar o salir de la pantalla
//! alternativa. En esta (vim, less…) no hay historial, así que no hay
//! desplazamiento automático.

use egui::{Pos2, Vec2};

use super::TerminalView;
use super::cells::Erased;
use super::prompts::Pos;
use super::select::Cell;

/// Un punto del texto: fila absoluta (véase [`super::cells`]) y columna.
pub(super) type Point = (u64, u16);

/// Lo seleccionado: de dónde se partió (`anchor`) a dónde se ha llegado
/// (`head`, el extremo que sigue al ratón), incluidas las dos celdas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Selection {
    /// Es de la pantalla alternativa (lleva su propia cuenta de filas).
    pub alternate: bool,
    pub anchor: Point,
    pub head: Point,
}

impl Selection {
    /// Primero y último punto, en el orden del texto.
    pub fn ordered(&self) -> (Point, Point) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }
}

/// Dónde están las celdas en la pantalla.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Grid {
    /// Esquina de la primera celda.
    pub origin: Pos2,
    /// Ancho y alto de una celda.
    pub cell: Vec2,
    pub rows: u16,
    pub cols: u16,
}

impl Grid {
    /// La celda bajo `pos`; fuera de las filas o columnas, la del borde.
    pub fn cell_at(&self, pos: Pos2) -> Cell {
        let col = ((pos.x - self.origin.x) / self.cell.x.max(1.0))
            .floor()
            .clamp(0.0, self.cols.saturating_sub(1) as f32) as u16;
        let row = ((pos.y - self.origin.y) / self.cell.y.max(1.0))
            .floor()
            .clamp(0.0, self.rows.saturating_sub(1) as f32) as u16;
        (row, col)
    }

    /// Cuánto se ha salido `pos` de las filas, en filas: positivo por
    /// encima de la primera, negativo por debajo de la última; `None` entre
    /// ellas.
    pub fn outside(&self, pos: Pos2) -> Option<f32> {
        let height = self.cell.y.max(1.0);
        let top = self.origin.y;
        let bottom = top + self.rows as f32 * height;
        if pos.y < top {
            Some((top - pos.y) / height)
        } else if pos.y >= bottom {
            Some(-(pos.y - bottom) / height - f32::EPSILON)
        } else {
            None
        }
    }
}

/// Filas por segundo al llegar al borde, y lo más deprisa que se va.
const SCROLL_MIN: f32 = 6.0;
const SCROLL_MAX: f32 = 400.0;

/// Filas por segundo que se desplaza el historial con el ratón `outside`
/// filas fuera del terminal (positivo: por encima, hacia lo antiguo). Más
/// deprisa cuanto más lejos.
pub(super) fn scroll_speed(outside: f32) -> f32 {
    let distance = outside.abs();
    let speed = (SCROLL_MIN + 10.0 * distance + distance * distance).min(SCROLL_MAX);
    speed.copysign(outside)
}

/// Un arrastre para seleccionar, mientras dura.
#[derive(Debug, Default)]
pub(super) struct Drag {
    /// Está en marcha (entre empezar a arrastrar y soltar).
    pub active: bool,
    /// La pulsación fue un Mayús+clic sobre una selección: la amplía en
    /// lugar de empezar otra.
    pub extending: bool,
    /// Último sitio conocido del puntero (sigue valiendo si sale de la
    /// ventana y deja de saberse).
    pointer: Option<Pos2>,
    /// Filas por desplazar que aún no llegan a una entera.
    pending: f32,
}

/// Las secuencias que borran dentro de una línea (`CSI K`, `CSI X`,
/// `CSI P`, `CSI @`) no sueltan la selección: los programas lo hacen a cada
/// momento al redibujar el indicador o una barra de progreso. Las que
/// limpian la pantalla o mueven líneas, sí.
fn erases_lines(sequence: &[u8]) -> bool {
    !matches!(sequence.last(), Some(b'K' | b'X' | b'P' | b'@'))
}

impl TerminalView {
    /// El punto de una celda de las que se ven.
    pub(super) fn point_at(&self, (row, col): Cell) -> Point {
        (self.cell_view().view_top() + row as u64, col)
    }

    /// La selección sigue teniendo su texto: es de la pantalla en uso y no
    /// se ha caído del historial.
    fn selection_alive(&self, selection: &Selection) -> bool {
        let view = self.cell_view();
        let (start, end) = selection.ordered();
        selection.alternate == view.alternate
            && start.0 >= view.first
            && end.0 < view.top + view.rows as u64
    }

    /// Lo seleccionado, en orden, si su texto sigue ahí. (Una celda sola es
    /// un clic, salvo que sea una palabra de una letra elegida con doble
    /// clic.)
    pub(super) fn selection_ordered(&self) -> Option<(Point, Point)> {
        let selection = self.selection.as_ref()?;
        let (start, end) = selection.ordered();
        if start == end && !self.picking_by_unit() {
            return None;
        }
        self.selection_alive(selection).then_some((start, end))
    }

    /// Hay algo seleccionado (sin leer su texto).
    pub fn has_selection(&self) -> bool {
        self.selection_ordered().is_some()
    }

    /// El texto seleccionado, entero aunque parte esté fuera de la vista;
    /// las líneas partidas en varias filas, juntas.
    pub fn selected_text(&mut self) -> Option<String> {
        let (start, end) = self.selection_ordered()?;
        let text = self.read_text(
            Pos {
                row: start.0,
                col: start.1,
            },
            Pos {
                row: end.0,
                col: end.1.saturating_add(1),
            },
        );
        (!text.is_empty()).then_some(text)
    }

    /// Selecciona de carácter en carácter entre dos celdas de las que se ven.
    pub(super) fn select_cells(&mut self, start: Cell, end: Cell) {
        self.selection = Some(Selection {
            alternate: self.cell_view().alternate,
            anchor: self.point_at(start),
            head: self.point_at(end),
        });
    }

    /// Suelta la selección si su texto ya no existe.
    pub(super) fn forget_lost_selection(&mut self) {
        if self
            .selection
            .as_ref()
            .is_some_and(|s| !self.selection_alive(s))
        {
            self.selection = None;
        }
    }

    /// `sequence` acaba de borrar o mover las celdas de `erased`: si limpia
    /// la pantalla o mueve líneas y toca la selección, se suelta.
    pub(super) fn selection_erased(&mut self, sequence: &[u8], erased: &Erased) {
        let Some(selection) = self.selection else {
            return;
        };
        if selection.alternate != erased.alternate || !(erased.whole || erases_lines(sequence)) {
            return;
        }
        let (start, end) = selection.ordered();
        let from = (erased.rows.0, erased.first_col);
        let to = (erased.rows.1, erased.last_col);
        if start <= to && from <= end {
            self.selection = None;
        }
    }

    /// Lleva el extremo de la selección a `cell` (de palabra en palabra o
    /// de línea en línea si se empezó así).
    fn move_head(&mut self, cell: Cell, word_chars: &str) {
        if self.pick_drag(cell, word_chars) {
            return;
        }
        let head = self.point_at(cell);
        if let Some(selection) = &mut self.selection {
            selection.head = head;
        }
    }

    /// Mayús+clic en `cell`: si hay algo seleccionado, lo amplía hasta ahí
    /// (y si se arrastra después, sigue ampliándolo). Devuelve si lo ha
    /// hecho.
    pub(super) fn extend_selection(&mut self, cell: Cell, word_chars: &str) -> bool {
        if self.selection_ordered().is_none() {
            return false;
        }
        self.move_head(cell, word_chars);
        self.drag.extending = true;
        true
    }

    /// Empieza a arrastrar desde `start`, la celda donde se pulsó (salvo si
    /// se amplía lo que ya había, o se elige por palabras o líneas: eso ya
    /// lo ha puesto la pulsación).
    pub(super) fn drag_begin(&mut self, start: Cell, pointer: Pos2) {
        self.drag.active = true;
        self.drag.pointer = Some(pointer);
        self.drag.pending = 0.0;
        if !self.drag.extending && !self.picking_by_unit() {
            self.select_cells(start, start);
        }
    }

    /// Mientras se arrastra, en cada fotograma (también con el ratón quieto
    /// o fuera de la ventana): desplaza el historial si el puntero está por
    /// encima o por debajo de las filas y lleva hasta él el extremo de la
    /// selección. `pointer`: dónde está, si se sabe; `dt`: segundos desde el
    /// fotograma anterior. Devuelve si se está desplazando solo (hay que
    /// volver a pintar aunque no pase nada más).
    pub(super) fn drag_update(
        &mut self,
        grid: &Grid,
        pointer: Option<Pos2>,
        dt: f32,
        word_chars: &str,
    ) -> bool {
        if !self.drag.active {
            return false;
        }
        if pointer.is_some() {
            self.drag.pointer = pointer;
        }
        let Some(pointer) = self.drag.pointer else {
            return false;
        };
        let scrolling = self.auto_scroll(grid, pointer, dt);
        self.move_head(grid.cell_at(pointer), word_chars);
        scrolling
    }

    /// Termina el arrastre (o la pulsación con Mayús).
    pub(super) fn drag_end(&mut self) {
        self.drag = Drag::default();
    }

    /// Desplazamiento solo, con el puntero fuera de las filas: devuelve si
    /// sigue habiendo adónde ir. En la pantalla alternativa no hay historial.
    fn auto_scroll(&mut self, grid: &Grid, pointer: Pos2, dt: f32) -> bool {
        let screen = self.parser.screen();
        let outside = grid.outside(pointer).filter(|_| !screen.alternate_screen());
        let room = match outside {
            Some(rows) if rows > 0.0 => screen.scrollback() < screen.scrollback_len(),
            Some(_) => screen.scrollback() > 0,
            None => false,
        };
        let Some(outside) = outside.filter(|_| room) else {
            self.drag.pending = 0.0;
            return false;
        };
        self.drag.pending += scroll_speed(outside) * dt.clamp(0.0, 0.1);
        let lines = self.drag.pending.trunc();
        if lines != 0.0 {
            self.drag.pending -= lines;
            self.scroll_view(lines as i64);
        }
        true
    }

    /// Desplaza lo que se ve del historial `lines` filas (positivo: hacia lo
    /// antiguo). La selección se queda con su texto.
    pub(super) fn scroll_view(&mut self, lines: i64) {
        let current = self.parser.screen().scrollback() as i64;
        let next = current.saturating_add(lines).max(0) as usize;
        self.parser.screen_mut().set_scrollback(next);
    }
}

#[cfg(test)]
mod tests;
