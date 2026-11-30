//! Dónde está cada orden en el terminal, según las marcas de la shell (OSC
//! 133, véase [`crate::shell_marks`]): su indicador, dónde empieza y acaba
//! su salida y con qué código terminó. Sirve para saltar de un indicador a
//! otro, copiar la salida de una orden y marcar en el margen cómo acabó.
//!
//! Las posiciones van en filas absolutas de la pantalla normal (véase
//! [`super::cells`]); en la pantalla alternativa no hay órdenes.

use std::collections::VecDeque;

use crate::shell_marks::Mark;

use super::cells::Erased;

/// Órdenes que se recuerdan (las más antiguas se olvidan).
pub const MAX_BLOCKS: usize = 2000;
/// Caracteres del indicador que se guardan para comprobar que sigue ahí.
const MAX_PROMPT_TEXT: usize = 200;

/// Una posición en el terminal: fila absoluta y columna.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Pos {
    pub row: u64,
    pub col: u16,
}

/// Dónde estaba el cursor al llegar una marca, y lo que había escrito en su
/// fila delante de él.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub pos: Pos,
    pub before: String,
}

/// Una orden: su indicador, su salida y cómo acabó.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    serial: u64,
    /// Principio del indicador (`A`).
    pub prompt: Pos,
    /// Fin del indicador (`B`): ahí empieza lo que se teclea.
    pub input: Option<Pos>,
    /// Principio de la salida (`C`).
    pub output: Option<Pos>,
    /// Fin de la salida (`D`).
    pub end: Option<Pos>,
    pub exit_code: Option<i32>,
    /// La fila del fin del indicador, hasta él: si ya no se ve igual, lo
    /// que hay ahí es otra cosa.
    pub prompt_text: String,
}

impl Block {
    /// Primera y última fila que ocupa (hasta donde se sabe).
    fn rows(&self) -> (u64, u64) {
        let last = [self.input, self.output, self.end]
            .iter()
            .flatten()
            .map(|p| p.row)
            .max()
            .unwrap_or(self.prompt.row);
        (self.prompt.row, last.max(self.prompt.row))
    }

    /// Se ejecutó una orden y se sabe dónde acaba su salida.
    pub fn output_range(&self) -> Option<(Pos, Pos)> {
        let end = self.end?;
        // Sin `C`, desde la fila siguiente a la del indicador.
        let start = self.output.or_else(|| {
            self.input.map(|input| Pos {
                row: input.row + 1,
                col: 0,
            })
        })?;
        (start <= end).then_some((start, end))
    }

    /// Código con el que terminó la orden, si se ejecutó alguna y la shell
    /// lo dijo.
    pub fn result(&self) -> Option<i32> {
        self.output.and(self.end).and(self.exit_code)
    }
}

/// Las órdenes de un terminal.
#[derive(Debug, Default)]
pub struct Prompts {
    blocks: VecDeque<Block>,
    /// La que está en curso (la última, si no se ha borrado).
    current: Option<u64>,
    next_serial: u64,
    /// La shell ha marcado alguna vez sus órdenes.
    seen: bool,
}

impl Prompts {
    /// La shell marca sus órdenes (OSC 133).
    pub fn is_known(&self) -> bool {
        self.seen
    }

    fn current(&mut self) -> Option<&mut Block> {
        let serial = self.current?;
        self.blocks.back_mut().filter(|b| b.serial == serial)
    }

    fn push(&mut self, prompt: Pos) -> &mut Block {
        if self.blocks.len() >= MAX_BLOCKS {
            self.blocks.pop_front();
        }
        self.next_serial += 1;
        self.current = Some(self.next_serial);
        self.blocks.push_back(Block {
            serial: self.next_serial,
            prompt,
            input: None,
            output: None,
            end: None,
            exit_code: None,
            prompt_text: String::new(),
        });
        self.blocks.back_mut().expect("recién añadida")
    }

    /// Ha llegado una marca de la shell, con el cursor en `place`.
    pub fn mark(&mut self, mark: &Mark, place: Place) {
        self.seen = true;
        let pos = place.pos;
        match mark {
            Mark::PromptStart => {
                self.push(pos);
            }
            Mark::PromptEnd => {
                let block = match self.current() {
                    Some(block) if block.input.is_none() && block.output.is_none() => block,
                    // Sin `A` (o se borró): el indicador empieza aquí.
                    _ => self.push(pos),
                };
                block.input = Some(pos);
                block.prompt_text = place.before.chars().take(MAX_PROMPT_TEXT).collect();
            }
            Mark::CommandStart => {
                let block = match self.current() {
                    Some(block) if block.output.is_none() => block,
                    _ => self.push(pos),
                };
                block.output = Some(pos);
            }
            Mark::CommandEnd(code) => {
                // Un fin sin orden en curso (la primera vez, o tras borrar la
                // pantalla) no es de ninguna.
                if let Some(block) = self.current()
                    && block.end.is_none()
                {
                    block.end = Some(pos);
                    block.exit_code = *code;
                }
                self.current = None;
            }
        }
    }

    /// Olvida las órdenes cuyo indicador estaba en celdas borradas o
    /// movidas (solo de la pantalla normal).
    pub fn erase(&mut self, erased: &Erased) {
        if erased.alternate {
            return;
        }
        let current = self.current;
        let mut lost_current = false;
        self.blocks.retain(|block| {
            let (first, last) = block.rows();
            if last < erased.rows.0 || first > erased.rows.1 {
                return true;
            }
            // Lo que identifica a la orden: su indicador. Y su salida, si se
            // borran varias filas de golpe (`clear`, un programa que redibuja
            // la pantalla), pero no si es una sola (una barra de progreso
            // que se repinta), ni si el borrado empieza donde ya había
            // acabado (zsh limpia lo de debajo antes de cada indicador).
            let input = block.input.unwrap_or(block.prompt);
            let screenful = erased.rows.0 < erased.rows.1;
            let after_end = !erased.whole
                && block
                    .end
                    .is_some_and(|end| (erased.rows.0, erased.first_col) >= (end.row, end.col));
            let hit = erased.hits(false, block.prompt.row, block.prompt.col)
                || erased.hits_span(false, input.row, 0, input.col.max(1))
                || (screenful
                    && !after_end
                    && block
                        .output
                        .is_some_and(|out| erased.hits(false, out.row, out.col)));
            if hit && Some(block.serial) == current {
                lost_current = true;
            }
            !hit
        });
        if lost_current {
            self.current = None;
        }
    }

    /// Olvida las órdenes que ya no están en el historial.
    pub fn forget_before(&mut self, first_row: u64) {
        while self
            .blocks
            .front()
            .is_some_and(|block| block.rows().1 < first_row)
        {
            self.blocks.pop_front();
        }
    }

    /// Olvida todo (el terminal se ha reiniciado). Se sigue sabiendo que la
    /// shell marca sus órdenes.
    pub fn clear(&mut self) {
        self.blocks.clear();
        self.current = None;
    }

    /// Fila del indicador anterior a `row` (el más cercano por encima).
    pub fn previous(&self, row: u64, first_row: u64) -> Option<u64> {
        self.blocks
            .iter()
            .rev()
            .map(|b| b.prompt.row)
            .find(|r| *r < row && *r >= first_row)
    }

    /// Fila del indicador siguiente a `row`.
    pub fn next(&self, row: u64) -> Option<u64> {
        self.blocks.iter().map(|b| b.prompt.row).find(|r| *r > row)
    }

    /// La última orden que ha terminado y de la que se sabe dónde está su
    /// salida.
    pub fn last_output(&self) -> Option<(Pos, Pos)> {
        self.blocks.iter().rev().find_map(Block::output_range)
    }

    /// La orden a la que pertenece la fila `row` (desde su indicador hasta
    /// el siguiente).
    pub fn block_at(&self, row: u64) -> Option<&Block> {
        let index = self.blocks.iter().rposition(|b| b.prompt.row <= row)?;
        let block = &self.blocks[index];
        let until = self
            .blocks
            .get(index + 1)
            .map(|next| next.prompt.row)
            .unwrap_or(u64::MAX);
        (row < until).then_some(block)
    }

    /// Las órdenes cuyo indicador está entre las filas `[from, to)`.
    pub fn between(&self, from: u64, to: u64) -> impl Iterator<Item = &Block> {
        self.blocks
            .iter()
            .filter(move |b| (from..to).contains(&b.prompt.row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(row: u64, col: u16) -> Place {
        Place {
            pos: Pos { row, col },
            before: if col > 0 { "$ ".into() } else { String::new() },
        }
    }

    /// Una orden completa: indicador en `row`, salida de `lines` filas.
    fn command(prompts: &mut Prompts, row: u64, lines: u64, code: Option<i32>) {
        prompts.mark(&Mark::PromptStart, at(row, 0));
        prompts.mark(&Mark::PromptEnd, at(row, 2));
        prompts.mark(&Mark::CommandStart, at(row + 1, 0));
        prompts.mark(&Mark::CommandEnd(code), at(row + 1 + lines, 0));
    }

    #[test]
    fn commands_are_followed_from_prompt_to_result() {
        let mut prompts = Prompts::default();
        assert!(!prompts.is_known());
        // Un fin suelto (el primer indicador de bash) no es de ninguna.
        prompts.mark(&Mark::CommandEnd(Some(0)), at(0, 0));
        assert!(prompts.is_known() && prompts.blocks.is_empty());
        command(&mut prompts, 0, 3, Some(0));
        command(&mut prompts, 4, 0, Some(1));
        command(&mut prompts, 5, 10, None);
        // La última, aún en el indicador.
        prompts.mark(&Mark::PromptStart, at(16, 0));
        prompts.mark(&Mark::PromptEnd, at(16, 2));
        let results: Vec<_> = prompts.between(0, 100).map(|b| b.result()).collect();
        assert_eq!(results, [Some(0), Some(1), None, None]);
        assert_eq!(prompts.blocks[0].prompt_text, "$ ");
        // La salida de la última que terminó, aunque no dijera su código.
        assert_eq!(
            prompts.last_output(),
            Some((Pos { row: 6, col: 0 }, Pos { row: 16, col: 0 }))
        );
        // Una orden sin salida: del principio al fin, nada.
        assert_eq!(
            prompts.blocks[1].output_range(),
            Some((Pos { row: 5, col: 0 }, Pos { row: 5, col: 0 }))
        );
        // A qué orden pertenece cada fila.
        assert_eq!(prompts.block_at(2).map(|b| b.prompt.row), Some(0));
        assert_eq!(prompts.block_at(4).map(|b| b.prompt.row), Some(4));
        assert_eq!(prompts.block_at(15).map(|b| b.prompt.row), Some(5));
        assert_eq!(prompts.block_at(30).map(|b| b.prompt.row), Some(16));
        // Saltar entre indicadores.
        assert_eq!(prompts.previous(16, 0), Some(5));
        assert_eq!(prompts.previous(5, 0), Some(4));
        assert_eq!(prompts.previous(4, 1), None);
        assert_eq!(prompts.previous(0, 0), None);
        assert_eq!(prompts.next(0), Some(4));
        assert_eq!(prompts.next(5), Some(16));
        assert_eq!(prompts.next(16), None);
    }

    #[test]
    fn shells_that_skip_marks_still_work() {
        // Sin `A` (solo B, C y D) y un Intro en vacío (D sin C).
        let mut prompts = Prompts::default();
        prompts.mark(&Mark::PromptEnd, at(0, 2));
        prompts.mark(&Mark::CommandStart, at(1, 0));
        prompts.mark(&Mark::CommandEnd(Some(2)), at(3, 0));
        prompts.mark(&Mark::PromptStart, at(3, 0));
        prompts.mark(&Mark::PromptEnd, at(3, 2));
        prompts.mark(&Mark::CommandEnd(Some(0)), at(4, 0));
        let results: Vec<_> = prompts.between(0, 10).map(|b| b.result()).collect();
        assert_eq!(results, [Some(2), None]);
        // Un segundo fin seguido no cambia nada.
        prompts.mark(&Mark::CommandEnd(Some(9)), at(5, 0));
        assert_eq!(prompts.blocks[1].exit_code, Some(0));
        // Sin `B`, la salida va desde `C`; sin `C` ni `B`, no se sabe.
        prompts.mark(&Mark::PromptStart, at(6, 0));
        prompts.mark(&Mark::CommandEnd(Some(0)), at(7, 0));
        assert_eq!(prompts.blocks[2].output_range(), None);
    }

    #[test]
    fn erased_prompts_are_forgotten() {
        let mut prompts = Prompts::default();
        command(&mut prompts, 0, 3, Some(0));
        command(&mut prompts, 4, 1, Some(0));
        prompts.mark(&Mark::PromptStart, at(6, 0));
        prompts.mark(&Mark::PromptEnd, at(6, 2));
        // Lo que se teclea tras el indicador (y se borra al editar) no lo
        // borra.
        prompts.erase(&Erased {
            alternate: false,
            rows: (6, 6),
            first_col: 2,
            last_col: 79,
            whole: false,
        });
        assert_eq!(prompts.blocks.len(), 3);
        // Una barra de progreso que se repinta en la primera fila de la
        // salida (`\r` y `CSI K`) tampoco.
        prompts.erase(&Erased {
            alternate: false,
            rows: (5, 5),
            first_col: 0,
            last_col: 79,
            whole: false,
        });
        assert_eq!(prompts.blocks.len(), 3);
        // La pantalla alternativa no tiene que ver.
        prompts.erase(&Erased {
            alternate: true,
            rows: (0, 100),
            first_col: 0,
            last_col: 79,
            whole: false,
        });
        assert_eq!(prompts.blocks.len(), 3);
        // Borrar la pantalla (`clear`): se van las que se veían, también la
        // que estaba en curso, cuyo fin ya no se apunta a nadie.
        prompts.mark(&Mark::CommandStart, at(7, 0));
        prompts.erase(&Erased {
            alternate: false,
            rows: (4, 30),
            first_col: 0,
            last_col: 79,
            whole: true,
        });
        assert_eq!(prompts.blocks.len(), 1);
        prompts.mark(&Mark::CommandEnd(Some(0)), at(4, 0));
        assert_eq!(prompts.blocks.len(), 1);
        assert_eq!(prompts.blocks[0].end, Some(Pos { row: 4, col: 0 }));
        // Lo que se cae del historial, también.
        prompts.forget_before(4);
        assert_eq!(prompts.blocks.len(), 1);
        prompts.forget_before(5);
        assert!(prompts.blocks.is_empty());
        assert!(prompts.is_known());
        // Si se borran varias filas a partir de su salida (el indicador ya
        // estaba en el historial), la orden se olvida: lo que hay ahí ya no
        // es suyo.
        command(&mut prompts, 10, 5, Some(1));
        prompts.erase(&Erased {
            alternate: false,
            rows: (11, 20),
            first_col: 0,
            last_col: 79,
            whole: false,
        });
        assert!(prompts.blocks.is_empty());
        // Y hay un tope.
        for n in 0..MAX_BLOCKS as u64 + 10 {
            command(&mut prompts, n * 2, 0, Some(0));
        }
        assert_eq!(prompts.blocks.len(), MAX_BLOCKS);
    }
}
