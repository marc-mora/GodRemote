//! Pruebas del cálculo de diferencias entre dos ficheros.

use super::*;

/// Cómo quedan las filas: «=» igual, «≠» distinta, «<» solo a la izquierda,
/// «>» solo a la derecha, con los números de línea de cada lado.
fn shape(diff: &Diff) -> Vec<String> {
    diff.rows
        .iter()
        .map(|row| {
            let mark = match row.change {
                Change::Equal => '=',
                Change::Changed => '≠',
                Change::OnlyLeft => '<',
                Change::OnlyRight => '>',
            };
            let side = |n: Option<usize>| match n {
                Some(n) => n.to_string(),
                None => "-".to_string(),
            };
            format!("{mark}{}/{}", side(row.left), side(row.right))
        })
        .collect()
}

fn of(left: &str, right: &str) -> Diff {
    diff(&lines(left), &lines(right))
}

/// El tope de líneas que se pueden alinear con la tabla de la que ya
/// dispone el informe agrupado.
fn max_aligned() -> usize {
    crate::fleet_groups::MAX_CELLS.isqrt() - 1
}

#[test]
fn two_files_with_the_same_text_have_no_differences() {
    let text = "uno\ndos\ntres\n";
    let diff = of(text, text);
    assert!(diff.same() && diff.aligned);
    assert_eq!(diff.rows.len(), 3);
    assert!(diff.rows.iter().all(|row| row.change.is_equal()));
    assert_eq!(diff.counts(), (0, 0, 0));
    // El salto final no añade una línea de más, y da igual que falte.
    assert!(of("uno\ndos", "uno\ndos\n").same());
    assert_eq!(lines(""), Vec::<&str>::new());
    assert_eq!(lines("\n"), [""]);
    // Dos vacíos tampoco se diferencian en nada.
    let empty = of("", "");
    assert!(empty.same() && empty.rows.is_empty());
}

#[test]
fn changed_added_and_removed_lines_are_lined_up() {
    let left = "igual\ncambia aquí\nsobra\nfinal\n";
    let right = "igual\ncambiada\nfinal\n";
    let d = of(left, right);
    assert_eq!(shape(&d), ["=0/0", "≠1/1", "<2/-", "=3/2"]);
    let diff = d;
    assert_eq!(diff.counts(), (1, 1, 0));
    assert_eq!(diff.hunks.len(), 1);
    assert_eq!(diff.hunks[0].rows, 1..3);
    assert_eq!(
        (diff.hunks[0].left.clone(), diff.hunks[0].right.clone()),
        (1..3, 1..2)
    );

    // Una línea nueva en medio y otra al final.
    let diff = of("a\nb\n", "a\nnueva\nb\nzeta\n");
    assert_eq!(shape(&diff), ["=0/0", ">-/1", "=1/2", ">-/3"]);
    assert_eq!(diff.counts(), (0, 0, 2));
    assert_eq!(diff.hunks.len(), 2);
    // El tramo que no tiene líneas en un lado dice dónde iría.
    assert_eq!(
        (diff.hunks[0].left.clone(), diff.hunks[0].right.clone()),
        (1..1, 1..2)
    );
    assert_eq!(
        (diff.hunks[1].left.clone(), diff.hunks[1].right.clone()),
        (2..2, 3..4)
    );
    // Y la fila elegida lleva a su tramo.
    assert_eq!(diff.hunk_of(1), Some(&diff.hunks[0]));
    assert_eq!(diff.hunk_of(2), None);

    // Un fichero vacío frente a otro con texto: todo es de la derecha.
    let diff = of("", "a\nb\n");
    assert_eq!(shape(&diff), [">-/0", ">-/1"]);
    assert_eq!(diff.hunks[0].left, 0..0);
}

#[test]
fn only_the_middle_is_aligned_and_very_big_middles_are_not() {
    // Miles de líneas iguales alrededor: el tramo de en medio es pequeño y
    // se alinea sin problema.
    let mut left = String::new();
    let mut right = String::new();
    for i in 0..5_000 {
        left.push_str(&format!("línea {i}\n"));
        right.push_str(&format!("línea {i}\n"));
    }
    left.push_str("solo aquí\n");
    let diff = of(&left, &right);
    assert!(diff.aligned);
    assert_eq!(diff.counts(), (0, 1, 0));
    assert_eq!(diff.rows.len(), 5_001);

    // Dos ficheros grandes y distintos de arriba abajo: no se alinean, y se
    // dice; el bloque sale entero, primero el de la izquierda.
    let big = |prefix: &str, n: usize| {
        (0..n)
            .map(|i| format!("{prefix} {i}\n"))
            .collect::<String>()
    };
    let n = max_aligned() + 10;
    let (a, b) = (big("a", n), big("b", n));
    let big_diff = of(&a, &b);
    assert!(!big_diff.aligned);
    assert_eq!(big_diff.hunks.len(), 1);
    let (changed, left_only, right_only) = big_diff.counts();
    assert_eq!(changed + left_only + right_only, n);
}

#[test]
fn different_line_endings_do_not_make_everything_different() {
    use crate::remote_edit::{LineEnding, decode};
    let (unix, unix_format) = decode(b"uno\ndos\ntres\n").unwrap();
    let (dos, dos_format) = decode(b"uno\r\ndos\r\ntres\r\n").unwrap();
    assert_eq!(unix_format.eol, LineEnding::Lf);
    assert_eq!(dos_format.eol, LineEnding::Crlf);
    // Descodificados, los dos textos son el mismo.
    assert!(of(&unix, &dos).same());
    // Lo que sí cambia es cómo están escritos, y eso se dice aparte.
    assert_ne!(unix_format.eol, dos_format.eol);
}

#[test]
fn binary_and_oversized_files_are_rejected_before_comparing() {
    use crate::remote_edit::{MAX_FILE_SIZE, Rejected, decode};
    assert_eq!(decode(b"texto\0binario"), Err(Rejected::Binary));
    assert_eq!(decode(&[0xff, 0xfe, 0x41]), Err(Rejected::NotUtf8));
    let huge = vec![b'x'; MAX_FILE_SIZE + 1];
    assert_eq!(
        decode(&huge),
        Err(Rejected::TooLarge(Some(MAX_FILE_SIZE as u64 + 1)))
    );
    // El mensaje dice el tamaño y el máximo.
    let message = Rejected::Binary.message();
    assert!(message.contains("no es un fichero de texto"), "{message}");
}

#[test]
fn copying_a_block_changes_only_that_block() {
    let left = "cabecera\nvalor = 1\npie\n";
    let right = "cabecera\nvalor = 2\nextra\npie\n";
    let (l, r) = (lines(left), lines(right));
    let changes = diff(&l, &r);
    assert_eq!(shape(&changes), ["=0/0", "≠1/1", ">-/2", "=2/3"]);
    let hunk = &changes.hunks[0];
    // De la izquierda a la derecha: el bloque de la derecha pasa a ser el
    // de la izquierda (y la línea de más desaparece).
    assert_eq!(
        apply(&r, &l, hunk, true, true),
        "cabecera\nvalor = 1\npie\n"
    );
    // Y al revés.
    assert_eq!(
        apply(&l, &r, hunk, false, true),
        "cabecera\nvalor = 2\nextra\npie\n"
    );
    // Sin salto final, se queda sin él.
    assert_eq!(apply(&r, &l, hunk, true, false), "cabecera\nvalor = 1\npie");
    // Copiar un bloque que solo está en un lado lo añade o lo quita.
    let (l, r) = (lines("a\nb\n"), lines("a\nnueva\nb\n"));
    let changes = diff(&l, &r);
    assert_eq!(
        apply(&l, &r, &changes.hunks[0], false, true),
        "a\nnueva\nb\n"
    );
    assert_eq!(apply(&r, &l, &changes.hunks[0], true, true), "a\nb\n");
}
