//! Diferencias entre dos ficheros de texto, línea a línea, para enseñarlas
//! lado a lado.
//!
//! Los dos ficheros llegan ya leídos y descodificados por
//! [`crate::remote_edit`] (que es quien pone los límites: 4 MB, nada de
//! binarios y nada de líneas larguísimas) y con sus finales de línea ya
//! normalizados, así que un fichero con `CRLF` y otro con `LF` no salen
//! enteros como distintos; que se escriban de forma distinta se dice aparte.
//!
//! El alineado es el mismo que el de los informes agrupados
//! ([`crate::fleet_groups::diff_ops`]): recorta las líneas iguales del
//! principio y del final, que es lo que hay casi siempre, y alinea el resto
//! con la subsecuencia común más larga, con un tope de memoria. Si el tramo
//! que difiere pasa de ese tope, se enseña el bloque entero como distinto y
//! se dice que no se ha podido alinear.

use crate::fleet_groups::{self, Op};

/// Qué le pasa a una fila de la comparación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// La misma línea en los dos.
    Equal,
    /// Distinta en los dos.
    Changed,
    /// Solo en el de la izquierda (en el otro no hay nada enfrente).
    OnlyLeft,
    /// Solo en el de la derecha.
    OnlyRight,
}

impl Change {
    pub fn is_equal(self) -> bool {
        self == Change::Equal
    }
}

/// Una fila de la comparación: qué línea de cada lado va enfrente de cuál.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub left: Option<usize>,
    pub right: Option<usize>,
    pub change: Change,
}

/// Un tramo seguido de filas que no son iguales: lo que se copia de un lado
/// al otro de una vez.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// Filas que ocupa, en [`Diff::rows`].
    pub rows: std::ops::Range<usize>,
    /// Líneas del fichero de la izquierda (vacío: no tiene ninguna).
    pub left: std::ops::Range<usize>,
    pub right: std::ops::Range<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Diff {
    pub rows: Vec<Row>,
    /// Tramos seguidos de filas distintas.
    pub hunks: Vec<Hunk>,
    /// Las líneas del tramo que difiere se han alineado una a una. Con
    /// `false`, el bloque sale entero como distinto.
    pub aligned: bool,
}

impl Diff {
    /// No hay ninguna diferencia.
    pub fn same(&self) -> bool {
        self.hunks.is_empty()
    }

    /// Líneas que cambian, que solo están en la izquierda y que solo están
    /// en la derecha.
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut counts = (0, 0, 0);
        for row in &self.rows {
            match row.change {
                Change::Equal => {}
                Change::Changed => counts.0 += 1,
                Change::OnlyLeft => counts.1 += 1,
                Change::OnlyRight => counts.2 += 1,
            }
        }
        counts
    }

    /// El tramo distinto al que pertenece una fila.
    pub fn hunk_of(&self, row: usize) -> Option<&Hunk> {
        self.hunks.iter().find(|h| h.rows.contains(&row))
    }
}

/// Parte un texto en líneas para compararlo. Un texto vacío no tiene
/// ninguna; el salto final no añade una línea vacía de más.
pub fn lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return vec![];
    }
    let text = text.strip_suffix('\n').unwrap_or(text);
    text.split('\n').collect()
}

/// Compara dos ficheros ya partidos en líneas.
pub fn diff(left: &[&str], right: &[&str]) -> Diff {
    let ops = fleet_groups::diff_ops(left, right, fleet_groups::MAX_CELLS);
    let aligned = ops.is_some();
    let mut rows: Vec<Row> = vec![];
    // Las bajas y las altas seguidas se ponen enfrente unas de otras.
    let (mut dels, mut ins) = (vec![], vec![]);
    let flush = |rows: &mut Vec<Row>, dels: &mut Vec<usize>, ins: &mut Vec<usize>| {
        for index in 0..dels.len().max(ins.len()) {
            let (l, r) = (dels.get(index).copied(), ins.get(index).copied());
            rows.push(Row {
                left: l,
                right: r,
                change: match (l, r) {
                    (Some(_), Some(_)) => Change::Changed,
                    (Some(_), None) => Change::OnlyLeft,
                    _ => Change::OnlyRight,
                },
            });
        }
        dels.clear();
        ins.clear();
    };
    match ops {
        Some(ops) => {
            // Los índices se llevan aquí: el de «igual» solo trae el del
            // fichero de la derecha.
            let (mut li, mut ri) = (0, 0);
            for (op, _) in ops {
                match op {
                    Op::Removed => {
                        dels.push(li);
                        li += 1;
                    }
                    Op::Added => {
                        ins.push(ri);
                        ri += 1;
                    }
                    Op::Same => {
                        flush(&mut rows, &mut dels, &mut ins);
                        rows.push(Row {
                            left: Some(li),
                            right: Some(ri),
                            change: Change::Equal,
                        });
                        li += 1;
                        ri += 1;
                    }
                }
            }
        }
        // Demasiado para alinearlo: un bloque, de un lado y del otro.
        None => {
            dels.extend(0..left.len());
            ins.extend(0..right.len());
        }
    }
    flush(&mut rows, &mut dels, &mut ins);
    let hunks = hunks(&rows, left.len(), right.len());
    Diff {
        rows,
        hunks,
        aligned,
    }
}

/// Los tramos seguidos de filas que no son iguales.
fn hunks(rows: &[Row], left_len: usize, right_len: usize) -> Vec<Hunk> {
    let mut hunks = vec![];
    let mut start = None;
    for index in 0..=rows.len() {
        let changed = rows.get(index).is_some_and(|row| !row.change.is_equal());
        match (changed, start) {
            (true, None) => start = Some(index),
            (false, Some(first)) => {
                let block = &rows[first..index];
                // Dónde se insertaría en el lado que no tiene líneas: justo
                // después de la última línea igual de antes.
                let after = |pick: fn(&Row) -> Option<usize>, len: usize| {
                    let used: Vec<usize> = block.iter().filter_map(pick).collect();
                    match (used.first(), used.last()) {
                        (Some(a), Some(b)) => *a..*b + 1,
                        _ => {
                            let before = rows[..first]
                                .iter()
                                .rev()
                                .find_map(pick)
                                .map_or(0, |i| i + 1);
                            before.min(len)..before.min(len)
                        }
                    }
                };
                hunks.push(Hunk {
                    rows: first..index,
                    left: after(|row| row.left, left_len),
                    right: after(|row| row.right, right_len),
                });
                start = None;
            }
            _ => {}
        }
    }
    hunks
}

/// El texto de un lado con un tramo cambiado por el del otro: lo que se
/// guarda al copiar un bloque. `into` son las líneas del fichero que se
/// cambia y `from`, las del otro; `trailing` dice si el fichero que se
/// cambia acababa en salto de línea, para dejarlo como estaba.
pub fn apply(into: &[&str], from: &[&str], hunk: &Hunk, to_right: bool, trailing: bool) -> String {
    let (target, source) = if to_right {
        (&hunk.right, &hunk.left)
    } else {
        (&hunk.left, &hunk.right)
    };
    let mut out: Vec<&str> = vec![];
    out.extend_from_slice(&into[..target.start.min(into.len())]);
    out.extend_from_slice(&from[source.start.min(from.len())..source.end.min(from.len())]);
    out.extend_from_slice(&into[target.end.min(into.len())..]);
    let mut text = out.join("\n");
    if trailing && !text.is_empty() {
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests;
