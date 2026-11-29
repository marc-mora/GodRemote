//! Agrupar lo que contestan los equipos de «Ejecutar en varios equipos»:
//! los que dan lo mismo forman un grupo, y de los grupos minoritarios se
//! saca en qué líneas se apartan del mayoritario.
//!
//! Aquí no hay red ni interfaz: solo texto. La comparación es por líneas,
//! con un LCS clásico acotado en memoria.

use std::collections::HashMap;

use crate::fleet::HostState;
use crate::i18n::tr;
use crate::trf;

/// Lo que se necesita saber de un equipo para agruparlo.
#[derive(Debug, Clone, Copy)]
pub struct Answer<'a> {
    pub name: &'a str,
    pub state: &'a HostState,
    pub output: &'a str,
    /// Se descartó salida por ser demasiado larga.
    pub truncated: bool,
    /// `host:puerto` del equipo: en los mensajes de error se tapa, para que
    /// el mismo fallo en dos equipos sea el mismo motivo.
    pub address: &'a str,
}

/// Qué tienen en común los equipos de un grupo.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GroupKind {
    /// Terminaron con la misma salida y el mismo código.
    Output {
        code: Option<u32>,
        truncated: bool,
    },
    /// No se pudo conectar, no se pudo ejecutar o se agotó el tiempo: el
    /// motivo, sin la dirección de cada equipo.
    Failed(String),
    Cancelled,
    /// Aún no han terminado.
    Pending,
}

impl GroupKind {
    /// Para desempatar entre grupos del mismo tamaño: primero los que
    /// contestaron.
    fn rank(&self) -> u8 {
        match self {
            GroupKind::Output { .. } => 0,
            GroupKind::Failed(_) => 1,
            GroupKind::Cancelled => 2,
            GroupKind::Pending => 3,
        }
    }

    /// En pocas palabras, como en la lista de equipos.
    pub fn label(&self) -> String {
        match self {
            GroupKind::Output {
                code: Some(code), ..
            } => trf!("código {code}", code),
            GroupKind::Output { code: None, .. } => tr("terminado").to_string(),
            GroupKind::Failed(error) => trf!("error: {error}", error),
            GroupKind::Cancelled => tr("cancelado").to_string(),
            GroupKind::Pending => tr("sin terminar").to_string(),
        }
    }
}

/// Qué pasa con una línea al comparar una salida con la del grupo
/// mayoritario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Está en las dos.
    Same,
    /// Solo la tiene este grupo.
    Added,
    /// La tiene el mayoritario y aquí falta.
    Removed,
}

/// Una línea de las diferencias ya resumidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffLine {
    Line(Op, String),
    /// Tantas líneas iguales que no se enseñan.
    Gap(usize),
}

/// Diferencias de un grupo respecto al mayoritario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Diff {
    /// Línea a línea, con algo de contexto alrededor de cada cambio.
    Lines {
        lines: Vec<DiffLine>,
        added: usize,
        removed: usize,
    },
    /// Las salidas son demasiado grandes para compararlas línea a línea.
    TooBig,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub kind: GroupKind,
    /// Equipos que lo forman (su posición en la lista), por orden.
    pub members: Vec<usize>,
    /// Es el grupo con el que se comparan los demás: el más numeroso de
    /// los que contestaron.
    pub reference: bool,
    /// En qué se aparta del mayoritario; `None` en el propio mayoritario y
    /// en los grupos que no tienen salida que comparar.
    pub diff: Option<Diff>,
}

impl Group {
    /// El equipo cuya salida representa al grupo (todas son iguales salvo
    /// espacios finales).
    pub fn sample(&self) -> usize {
        self.members[0]
    }

    /// «3 equipos · código 0».
    pub fn title(&self) -> String {
        let count = match self.members.len() {
            1 => tr("1 equipo").to_string(),
            n => trf!("{n} equipos", n),
        };
        format!("{count} · {}", self.kind.label())
    }
}

/// Celdas que puede tener, como mucho, la tabla del LCS (dos bytes cada
/// una). Con salidas más distintas y más largas que esto no se compara.
pub const MAX_CELLS: usize = 4_000_000;

/// Líneas iguales que se enseñan antes y después de cada cambio.
pub const CONTEXT: usize = 2;

/// Las líneas de una salida tal como se comparan: sin los espacios del
/// final de cada una (un `\r` incluido) y sin las líneas vacías del final.
/// Nada más: los espacios de dentro, las mayúsculas y el orden cuentan.
pub fn normalized_lines(output: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = output.split('\n').map(str::trim_end).collect();
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines
}

/// El motivo de un fallo, sin la dirección del equipo.
fn reason(error: &str, address: &str) -> String {
    let address = address.trim();
    if address.is_empty() {
        error.to_string()
    } else {
        error.replace(address, "…")
    }
}

/// Agrupa las respuestas: del grupo más numeroso al menos, con los que
/// siguen sin terminar al final.
pub fn group(answers: &[Answer]) -> Vec<Group> {
    group_with(answers, MAX_CELLS)
}

/// Como [`group`], con el tope de la tabla del LCS a elegir (las pruebas lo
/// bajan).
pub fn group_with(answers: &[Answer], max_cells: usize) -> Vec<Group> {
    let mut groups: Vec<Group> = vec![];
    // Para las salidas, la clave lleva el texto ya normalizado.
    let mut found: HashMap<(GroupKind, String), usize> = HashMap::new();
    for (index, answer) in answers.iter().enumerate() {
        let (kind, text) = match answer.state {
            HostState::Done(code) => (
                GroupKind::Output {
                    code: *code,
                    truncated: answer.truncated,
                },
                normalized_lines(answer.output).join("\n"),
            ),
            HostState::Failed(error) => (
                GroupKind::Failed(reason(error, answer.address)),
                String::new(),
            ),
            HostState::Cancelled => (GroupKind::Cancelled, String::new()),
            _ => (GroupKind::Pending, String::new()),
        };
        let slot = *found.entry((kind.clone(), text)).or_insert_with(|| {
            groups.push(Group {
                kind,
                members: vec![],
                reference: false,
                diff: None,
            });
            groups.len() - 1
        });
        groups[slot].members.push(index);
    }
    // (Orden estable: a igualdad de todo, por el primero de sus equipos.)
    groups.sort_by_key(|group| {
        (
            group.kind == GroupKind::Pending,
            std::cmp::Reverse(group.members.len()),
            group.kind.rank(),
            group.members[0],
        )
    });
    let Some(reference) = groups
        .iter()
        .position(|group| matches!(group.kind, GroupKind::Output { .. }))
    else {
        return groups;
    };
    groups[reference].reference = true;
    let base = normalized_lines(answers[groups[reference].sample()].output);
    for (index, group) in groups.iter_mut().enumerate() {
        if index != reference && matches!(group.kind, GroupKind::Output { .. }) {
            let lines = normalized_lines(answers[group.sample()].output);
            group.diff = Some(diff(&base, &lines, max_cells));
        }
    }
    groups
}

/// Compara dos listas de líneas. Devuelve, por orden, qué pasa con cada
/// una; `None` si la tabla que haría falta pasa de `max_cells`.
pub fn diff_ops(old: &[&str], new: &[&str], max_cells: usize) -> Option<Vec<(Op, usize)>> {
    // Lo que coincide al principio y al final no necesita tabla: dos
    // salidas casi iguales, por largas que sean, se comparan enseguida.
    let prefix = old
        .iter()
        .zip(new.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &old[prefix..old.len() - suffix];
    let b = &new[prefix..new.len() - suffix];
    let (rows, columns) = (a.len() + 1, b.len() + 1);
    let cells = rows.checked_mul(columns)?;
    // (Con ese tope, el lado corto no llega a 65 536 líneas: cabe en u16.)
    if cells > max_cells || a.len().min(b.len()) >= usize::from(u16::MAX) {
        return None;
    }
    // Cada línea distinta, un número: comparar es comparar enteros.
    let mut ids: HashMap<&str, u32> = HashMap::new();
    let mut id = |line| {
        let next = ids.len() as u32;
        *ids.entry(line).or_insert(next)
    };
    let a_ids: Vec<u32> = a.iter().map(|line| id(line)).collect();
    let b_ids: Vec<u32> = b.iter().map(|line| id(line)).collect();
    // lcs[i][j]: líneas comunes, en orden, entre a[i..] y b[j..].
    let mut lcs = vec![0u16; cells];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i * columns + j] = if a_ids[i] == b_ids[j] {
                lcs[(i + 1) * columns + j + 1] + 1
            } else {
                lcs[(i + 1) * columns + j].max(lcs[i * columns + j + 1])
            };
        }
    }
    let mut ops = Vec::with_capacity(old.len().max(new.len()));
    ops.extend((0..prefix).map(|i| (Op::Same, i)));
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a_ids[i] == b_ids[j] {
            ops.push((Op::Same, prefix + j));
            i += 1;
            j += 1;
        } else if lcs[(i + 1) * columns + j] >= lcs[i * columns + j + 1] {
            ops.push((Op::Removed, prefix + i));
            i += 1;
        } else {
            ops.push((Op::Added, prefix + j));
            j += 1;
        }
    }
    ops.extend((i..a.len()).map(|i| (Op::Removed, prefix + i)));
    ops.extend((j..b.len()).map(|j| (Op::Added, prefix + j)));
    ops.extend((new.len() - suffix..new.len()).map(|j| (Op::Same, j)));
    Some(ops)
}

/// Diferencias de `new` respecto a `old`, resumidas: los cambios con
/// [`CONTEXT`] líneas iguales alrededor.
pub fn diff(old: &[&str], new: &[&str], max_cells: usize) -> Diff {
    let Some(ops) = diff_ops(old, new, max_cells) else {
        return Diff::TooBig;
    };
    // Se enseña cada línea que cambia y las que tiene cerca.
    let mut shown = vec![false; ops.len()];
    for (at, (op, _)) in ops.iter().enumerate() {
        if *op != Op::Same {
            let from = at.saturating_sub(CONTEXT);
            let to = (at + CONTEXT + 1).min(ops.len());
            shown[from..to].fill(true);
        }
    }
    let (mut added, mut removed, mut hidden) = (0, 0, 0);
    let mut lines = vec![];
    for (at, (op, index)) in ops.iter().enumerate() {
        if !shown[at] {
            hidden += 1;
            continue;
        }
        let skipped = std::mem::take(&mut hidden);
        if skipped > 0 {
            lines.push(DiffLine::Gap(skipped));
        }
        let text = match op {
            Op::Removed => {
                removed += 1;
                old[*index]
            }
            Op::Added => {
                added += 1;
                new[*index]
            }
            Op::Same => new[*index],
        };
        lines.push(DiffLine::Line(*op, text.to_string()));
    }
    if hidden > 0 && !lines.is_empty() {
        lines.push(DiffLine::Gap(hidden));
    }
    Diff::Lines {
        lines,
        added,
        removed,
    }
}

/// Nombres de los equipos de un grupo, separados por comas.
pub fn member_names(group: &Group, answers: &[Answer]) -> String {
    group
        .members
        .iter()
        .map(|index| answers[*index].name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Cuánto cambia, en una frase: «2 líneas de más y 1 de menos».
pub fn diff_summary(diff: &Diff) -> String {
    match diff {
        Diff::TooBig => tr("demasiado grande para compararla línea a línea").to_string(),
        Diff::Lines {
            added: 0,
            removed: 0,
            ..
        } => tr("la misma salida que el grupo mayoritario").to_string(),
        Diff::Lines { added, removed, .. } => trf!(
            "{added} línea(s) de más y {removed} de menos respecto al grupo mayoritario",
            added,
            removed
        ),
    }
}

/// El informe agrupado, como texto: cada grupo una vez, con sus equipos; el
/// mayoritario con su salida y los demás con sus diferencias y su salida.
pub fn report(groups: &[Group], answers: &[Answer]) -> String {
    let mut out = String::new();
    let block = |out: &mut String, text: &str| {
        out.push_str(text);
        if !text.is_empty() && !text.ends_with('\n') {
            out.push('\n');
        }
    };
    for group in groups {
        out.push_str(&format!("===== {} =====\n", group.title()));
        out.push_str(&trf!(
            "Equipos: {lista}",
            lista = member_names(group, answers)
        ));
        out.push('\n');
        if !matches!(group.kind, GroupKind::Output { .. }) {
            out.push('\n');
            continue;
        }
        let sample = &answers[group.sample()];
        match &group.diff {
            None => {
                if group.reference && groups.iter().any(|g| g.diff.is_some()) {
                    out.push_str(tr("(grupo mayoritario: los demás se comparan con él)"));
                    out.push('\n');
                }
            }
            Some(Diff::TooBig) => {
                out.push_str(tr(
                    "(demasiado grande para compararla línea a línea con la del grupo \
                     mayoritario: va entera)",
                ));
                out.push('\n');
            }
            Some(
                diff @ Diff::Lines {
                    added: 0,
                    removed: 0,
                    ..
                },
            ) => {
                out.push_str(&format!("({})\n", diff_summary(diff)));
            }
            Some(diff @ Diff::Lines { lines, .. }) => {
                out.push_str(&format!("--- {} ---\n", diff_summary(diff)));
                out.push_str(tr(
                    "(+ solo en estos equipos, - solo en el grupo mayoritario)",
                ));
                out.push('\n');
                for line in lines {
                    match line {
                        DiffLine::Line(Op::Same, text) => out.push_str(&format!("  {text}\n")),
                        DiffLine::Line(Op::Added, text) => out.push_str(&format!("+ {text}\n")),
                        DiffLine::Line(Op::Removed, text) => out.push_str(&format!("- {text}\n")),
                        DiffLine::Gap(n) => {
                            out.push_str(&trf!("  … {n} línea(s) iguales", n));
                            out.push('\n');
                        }
                    }
                }
                out.push_str(&format!("--- {} ---\n", tr("salida entera")));
            }
        }
        block(&mut out, sample.output);
        if sample.truncated {
            out.push_str(tr("[salida recortada]"));
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: HostState = HostState::Done(Some(0));

    fn answer<'a>(name: &'a str, state: &'a HostState, output: &'a str) -> Answer<'a> {
        Answer {
            name,
            state,
            output,
            truncated: false,
            address: "",
        }
    }

    fn names(group: &Group, answers: &[Answer]) -> String {
        member_names(group, answers)
    }

    fn changes(diff: &Diff) -> Vec<String> {
        match diff {
            Diff::TooBig => vec!["demasiado grande".into()],
            Diff::Lines { lines, .. } => lines
                .iter()
                .map(|line| match line {
                    DiffLine::Line(Op::Same, text) => format!("  {text}"),
                    DiffLine::Line(Op::Added, text) => format!("+ {text}"),
                    DiffLine::Line(Op::Removed, text) => format!("- {text}"),
                    DiffLine::Gap(n) => format!("… {n}"),
                })
                .collect(),
        }
    }

    #[test]
    fn equal_answers_form_one_group() {
        let answers = [
            answer("web01", &OK, "nginx 1.24\nactivo\n"),
            // Espacios al final de línea, `\r` y líneas vacías finales no cuentan…
            answer("web02", &OK, "nginx 1.24  \r\nactivo\t\n\n\n"),
            answer("web03", &OK, "nginx 1.24\nactivo"),
            // …pero nada más: ni los de dentro, ni las mayúsculas, ni una
            // línea vacía en medio o al principio.
            answer("raro1", &OK, "nginx  1.24\nactivo\n"),
            answer("raro2", &OK, "Nginx 1.24\nactivo\n"),
            answer("raro3", &OK, "nginx 1.24\n\nactivo\n"),
            answer("raro4", &OK, "\nnginx 1.24\nactivo\n"),
            answer("raro5", &OK, " nginx 1.24\nactivo\n"),
        ];
        let groups = group(&answers);
        assert_eq!(groups.len(), 6);
        assert_eq!(names(&groups[0], &answers), "web01, web02, web03");
        assert!(groups[0].reference && groups[0].diff.is_none());
        assert_eq!(groups[0].title(), "3 equipos · código 0");
        // Los de un solo equipo, por orden de lista.
        let rest: Vec<String> = groups[1..].iter().map(|g| names(g, &answers)).collect();
        assert_eq!(rest, ["raro1", "raro2", "raro3", "raro4", "raro5"]);
        assert!(groups[1..].iter().all(|g| !g.reference && g.diff.is_some()));
        assert_eq!(groups[1].title(), "1 equipo · código 0");
        assert_eq!(
            changes(groups[1].diff.as_ref().unwrap()),
            ["- nginx 1.24", "+ nginx  1.24", "  activo"]
        );
        assert_eq!(
            changes(groups[3].diff.as_ref().unwrap()),
            ["  nginx 1.24", "+ ", "  activo"]
        );
    }

    #[test]
    fn same_output_with_another_code_is_another_group() {
        let failed = HostState::Done(Some(3));
        let killed = HostState::Done(None);
        let answers = [
            answer("a", &OK, "inactive\n"),
            answer("b", &failed, "inactive\n"),
            answer("c", &failed, "inactive\n"),
            answer("d", &killed, "inactive\n"),
            Answer {
                truncated: true,
                ..answer("e", &failed, "inactive\n")
            },
        ];
        let groups = group(&answers);
        let titles: Vec<String> = groups.iter().map(Group::title).collect();
        assert_eq!(
            titles,
            [
                "2 equipos · código 3",
                "1 equipo · código 0",
                "1 equipo · terminado",
                "1 equipo · código 3",
            ]
        );
        // Misma salida y distinto código: nada que enseñar línea a línea.
        match groups[1].diff.as_ref().unwrap() {
            Diff::Lines {
                lines,
                added,
                removed,
            } => assert!(lines.is_empty() && *added == 0 && *removed == 0),
            Diff::TooBig => panic!("no es grande"),
        }
        // Una salida recortada no se da por igual a otra entera.
        assert_eq!(names(&groups[3], &answers), "e");
    }

    #[test]
    fn one_different_line_is_shown_with_its_context() {
        let base: String = (1..=20).map(|n| format!("línea {n}\n")).collect();
        let other = base.replace("línea 10\n", "línea diez\n");
        let answers = [
            answer("a", &OK, &base),
            answer("b", &OK, &base),
            answer("c", &OK, &other),
        ];
        let groups = group(&answers);
        assert_eq!(groups.len(), 2);
        let diff = groups[1].diff.as_ref().unwrap();
        assert_eq!(
            changes(diff),
            [
                "… 7",
                "  línea 8",
                "  línea 9",
                "- línea 10",
                "+ línea diez",
                "  línea 11",
                "  línea 12",
                "… 8",
            ]
        );
        assert!(matches!(
            diff,
            Diff::Lines {
                added: 1,
                removed: 1,
                ..
            }
        ));
        assert_eq!(
            diff_summary(diff),
            "1 línea(s) de más y 1 de menos respecto al grupo mayoritario"
        );
        // Dos cambios cercanos comparten contexto; alejados, van aparte.
        let two = base
            .replace("línea 3\n", "")
            .replace("línea 5\n", "línea 5\nnueva\n")
            .replace("línea 18\n", "");
        let lines_base = normalized_lines(&base);
        let lines_two = normalized_lines(&two);
        assert_eq!(
            changes(&super::diff(&lines_base, &lines_two, MAX_CELLS)),
            [
                "  línea 1",
                "  línea 2",
                "- línea 3",
                "  línea 4",
                "  línea 5",
                "+ nueva",
                "  línea 6",
                "  línea 7",
                "… 8",
                "  línea 16",
                "  línea 17",
                "- línea 18",
                "  línea 19",
                "  línea 20",
            ]
        );
    }

    #[test]
    fn reordered_lines_are_a_difference() {
        let answers = [
            answer("a", &OK, "uno\ndos\ntres\n"),
            answer("b", &OK, "uno\ndos\ntres\n"),
            answer("c", &OK, "tres\nuno\ndos\n"),
        ];
        let groups = group(&answers);
        assert_eq!(groups.len(), 2, "el orden cuenta");
        assert_eq!(
            changes(groups[1].diff.as_ref().unwrap()),
            ["+ tres", "  uno", "  dos", "- tres"]
        );
        // Aplicar las operaciones al mayoritario da la otra salida.
        let (old, new) = (["a", "b", "c", "d", "e"], ["e", "b", "x", "d", "a", "c"]);
        let ops = diff_ops(&old, &new, MAX_CELLS).unwrap();
        let rebuilt: Vec<&str> = ops
            .iter()
            .filter(|(op, _)| *op != Op::Removed)
            .map(|(_, index)| new[*index])
            .collect();
        assert_eq!(rebuilt, new);
        let original: Vec<&str> = ops
            .iter()
            .filter_map(|(op, index)| match op {
                Op::Same => Some(new[*index]),
                Op::Removed => Some(old[*index]),
                Op::Added => None,
            })
            .collect();
        assert_eq!(original, old);
        // Y lo común es lo más largo posible (b, d: dos líneas).
        assert_eq!(ops.iter().filter(|(op, _)| *op == Op::Same).count(), 2);
    }

    #[test]
    fn empty_answers_group_together() {
        let answers = [
            answer("a", &OK, ""),
            answer("b", &OK, "\n\n"),
            answer("c", &OK, "  \r\n"),
            answer("d", &OK, "algo\n"),
        ];
        let groups = group(&answers);
        assert_eq!(groups.len(), 2);
        assert_eq!(names(&groups[0], &answers), "a, b, c");
        assert_eq!(changes(groups[1].diff.as_ref().unwrap()), ["+ algo"]);
        // Al revés: el mayoritario tiene algo y al otro le falta todo.
        let answers = [
            answer("a", &OK, "algo\nmás\n"),
            answer("b", &OK, "algo\nmás\n"),
            answer("c", &OK, ""),
        ];
        let groups = group(&answers);
        assert_eq!(
            changes(groups[1].diff.as_ref().unwrap()),
            ["- algo", "- más"]
        );
        // Sin equipos no hay grupos, y sin ninguno que conteste no hay
        // mayoritario con el que comparar.
        assert!(group(&[]).is_empty());
        let down = HostState::Failed("sin red".into());
        let groups = group(&[answer("x", &down, "")]);
        assert!(groups.iter().all(|g| !g.reference && g.diff.is_none()));
    }

    #[test]
    fn failures_group_by_reason_without_the_address() {
        let refused = |address: &str| {
            HostState::Failed(format!(
                "No se pudo conectar a {address}: Connection refused (os error 111)"
            ))
        };
        let (r1, r2) = (refused("10.0.0.5:22"), refused("db02.interno:2222"));
        let slow = HostState::Failed("no terminó en 60 s".into());
        let cancelled = HostState::Cancelled;
        let running = HostState::Running;
        let waiting = HostState::Waiting;
        let with = |name, state, address| Answer {
            address,
            ..answer(name, state, "")
        };
        let answers = [
            with("lento1", &slow, "10.0.0.1:22"),
            with("db01", &r1, "10.0.0.5:22"),
            with("en-cola", &waiting, "10.0.0.9:22"),
            with("web01", &OK, "10.0.0.2:22"),
            with("db02", &r2, "db02.interno:2222"),
            with("lento2", &slow, "10.0.0.3:22"),
            with("db03", &r1, "10.0.0.5:22"),
            with("parado", &cancelled, "10.0.0.4:22"),
            with("en-marcha", &running, "10.0.0.8:22"),
        ];
        let groups = group(&answers);
        let seen: Vec<(String, String)> = groups
            .iter()
            .map(|g| (g.title(), names(g, &answers)))
            .collect();
        let expect = |title: &str, hosts: &str| (title.to_string(), hosts.to_string());
        assert_eq!(
            seen,
            [
                expect(
                    "3 equipos · error: No se pudo conectar a …: Connection refused (os error 111)",
                    "db01, db02, db03"
                ),
                expect("2 equipos · error: no terminó en 60 s", "lento1, lento2"),
                expect("1 equipo · código 0", "web01"),
                expect("1 equipo · cancelado", "parado"),
                // Los que no han terminado, siempre al final.
                expect("2 equipos · sin terminar", "en-cola, en-marcha"),
            ]
        );
        // El mayoritario es el más numeroso de los que contestaron.
        assert!(groups[2].reference);
        assert!(groups.iter().all(|g| g.diff.is_none()));
    }

    #[test]
    fn huge_answers_are_bounded() {
        // Casi iguales: por largas que sean, se comparan (lo común del
        // principio y del final no necesita tabla).
        let big: String = (0..200_000).map(|n| format!("fila {n}\n")).collect();
        let near = big.replace("fila 100000\n", "fila cien mil\n");
        let answers = [
            answer("a", &OK, &big),
            answer("b", &OK, &big),
            answer("c", &OK, &near),
        ];
        let groups = group(&answers);
        assert_eq!(groups.len(), 2);
        assert_eq!(
            changes(groups[1].diff.as_ref().unwrap()),
            [
                "… 99998",
                "  fila 99998",
                "  fila 99999",
                "- fila 100000",
                "+ fila cien mil",
                "  fila 100001",
                "  fila 100002",
                "… 99997",
            ]
        );
        // Distintas de arriba abajo: la tabla no cabe, y se dice.
        let other: String = (0..200_000).map(|n| format!("otra {n}\n")).collect();
        let answers = [
            answer("a", &OK, &big),
            answer("b", &OK, &big),
            answer("c", &OK, &other),
        ];
        let groups = group(&answers);
        assert_eq!(groups[1].diff, Some(Diff::TooBig));
        let text = report(&groups, &answers);
        assert!(text.contains("demasiado grande para compararla línea a línea"));
        // …y va entera.
        assert!(text.ends_with("otra 199999\n\n"));
        // Justo en el tope se compara; una celda más, ya no.
        let old: Vec<&str> = vec!["a"; 9];
        let new: Vec<&str> = vec!["b"; 9];
        assert!(diff_ops(&old, &new, 100).is_some());
        assert!(diff_ops(&old, &new, 99).is_none());
        assert_eq!(diff(&old, &new, 99), Diff::TooBig);
        // Una sola línea enorme no es problema.
        let long = "x".repeat(400_000);
        let longer = format!("{long}y");
        let ops = diff_ops(&[&long], &[&longer], MAX_CELLS).unwrap();
        assert_eq!(ops, [(Op::Removed, 0), (Op::Added, 0)]);
    }

    #[test]
    fn answers_that_were_not_utf8_still_group_and_compare() {
        // Lo que no era UTF-8 llega ya con el carácter de sustitución.
        let raw = b"caf\xe9 con leche\nfin\n";
        let latin = String::from_utf8_lossy(raw).into_owned();
        let other = String::from_utf8_lossy(b"caf\xe9 solo\nfin\n").into_owned();
        assert!(latin.contains('\u{fffd}'));
        let binary = String::from_utf8_lossy(&[0xff, 0x00, 0x1b, b'[', b'3', b'1', b'm', b'\n'])
            .into_owned();
        let answers = [
            answer("a", &OK, &latin),
            answer("b", &OK, &latin),
            answer("c", &OK, &other),
            answer("d", &OK, &binary),
        ];
        let groups = group(&answers);
        assert_eq!(groups.len(), 3);
        assert_eq!(names(&groups[0], &answers), "a, b");
        assert_eq!(
            changes(groups[1].diff.as_ref().unwrap()),
            ["- caf\u{fffd} con leche", "+ caf\u{fffd} solo", "  fin"]
        );
        assert!(matches!(
            groups[2].diff,
            Some(Diff::Lines {
                added: 1,
                removed: 2,
                ..
            })
        ));
    }

    #[test]
    fn the_grouped_report_lists_each_group_once() {
        let down = HostState::Failed("No se pudo conectar a 10.0.0.7:22: sin ruta".into());
        let answers = [
            answer("web01", &OK, "kernel 6.1\nnginx activo\n"),
            answer("web02", &OK, "kernel 6.1\nnginx activo\n"),
            answer("web03", &OK, "kernel 5.10\nnginx activo\n"),
            Answer {
                address: "10.0.0.7:22",
                ..answer("web04", &down, "")
            },
            Answer {
                truncated: true,
                ..answer("web05", &OK, "kernel 6.1\nnginx activo\n")
            },
        ];
        let groups = group(&answers);
        assert_eq!(
            report(&groups, &answers),
            "===== 2 equipos · código 0 =====\n\
             Equipos: web01, web02\n\
             (grupo mayoritario: los demás se comparan con él)\n\
             kernel 6.1\n\
             nginx activo\n\
             \n\
             ===== 1 equipo · código 0 =====\n\
             Equipos: web03\n\
             --- 1 línea(s) de más y 1 de menos respecto al grupo mayoritario ---\n\
             (+ solo en estos equipos, - solo en el grupo mayoritario)\n\
             - kernel 6.1\n\
             + kernel 5.10\n\
             \x20 nginx activo\n\
             --- salida entera ---\n\
             kernel 5.10\n\
             nginx activo\n\
             \n\
             ===== 1 equipo · código 0 =====\n\
             Equipos: web05\n\
             (la misma salida que el grupo mayoritario)\n\
             kernel 6.1\n\
             nginx activo\n\
             [salida recortada]\n\
             \n\
             ===== 1 equipo · error: No se pudo conectar a …: sin ruta =====\n\
             Equipos: web04\n\
             \n"
        );
        // Todos iguales: un grupo, sin hablar de comparaciones.
        let same = [answer("a", &OK, "x\n"), answer("b", &OK, "x")];
        assert_eq!(
            report(&group(&same), &same),
            "===== 2 equipos · código 0 =====\nEquipos: a, b\nx\n\n"
        );
    }
}
