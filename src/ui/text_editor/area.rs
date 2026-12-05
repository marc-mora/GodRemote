//! El área de texto del editor, hecha aquí en lugar de con el `TextEdit` de
//! egui para que un fichero de varios megas siga respondiendo.
//!
//! `TextEdit` necesita el texto entero maquetado (unos 200 bytes por
//! carácter: con 4 MiB, cerca de 1 GB) y, con todo seleccionado, copia en
//! cada fotograma todas sus filas para pintar la selección. Aquí, en cambio:
//!
//! - se guarda dónde empieza cada línea ([`Lines`]) y lo que cada una recibe
//!   abierto de la anterior al resaltarla ([`Carries`]); los dos se
//!   actualizan solo en lo que cambia;
//! - en cada fotograma se resaltan y se maquetan solo las líneas que se ven
//!   (egui guarda de un fotograma a otro las que no cambian);
//! - el cursor y la selección son posiciones en bytes, y deshacer guarda los
//!   cambios ([`History`]), no copias del texto.

use std::ops::Range;
use std::sync::Arc;

use egui::text::{ByteIndex, CCursor, LayoutJob, LayoutSection, TextWrapping};
use egui::{Color32, Event, Galley, Key, Modifiers};

use super::super::text_highlight::{Carry, Span, Token, highlight_line};
use super::{EditBuffer, Style};
use crate::i18n::tr;
use crate::remote_edit::Syntax;

// --- Líneas -----------------------------------------------------------------

/// Dónde empieza (en bytes) cada línea del texto. Siempre hay al menos una.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Lines {
    starts: Vec<usize>,
}

impl Lines {
    pub(super) fn of(text: &str) -> Self {
        let mut starts = Vec::with_capacity(text.len() / 40 + 1);
        starts.push(0);
        starts.extend(text.match_indices('\n').map(|(at, _)| at + 1));
        Self { starts }
    }

    pub(super) fn count(&self) -> usize {
        self.starts.len()
    }

    pub(super) fn start(&self, line: usize) -> usize {
        self.starts[line.min(self.starts.len() - 1)]
    }

    /// Línea (desde 0) en la que cae un byte.
    pub(super) fn line_of(&self, byte: usize) -> usize {
        self.starts.partition_point(|&start| start <= byte) - 1
    }

    /// Tramo de la línea `line`, sin su salto.
    pub(super) fn range(&self, line: usize, text_len: usize) -> Range<usize> {
        let line = line.min(self.starts.len() - 1);
        let start = self.starts[line];
        let end = self.starts.get(line + 1).map_or(text_len, |next| next - 1);
        start..end.max(start)
    }

    /// Anota que `removed` bytes desde `at` se han sustituido por
    /// `inserted`. Devuelve la línea del cambio y cuántos saltos de línea
    /// se han quitado y puesto.
    pub(super) fn edit(
        &mut self,
        at: usize,
        removed: usize,
        inserted: &str,
    ) -> (usize, usize, usize) {
        let first = self.starts.partition_point(|&start| start <= at);
        let last = self.starts.partition_point(|&start| start <= at + removed);
        let new: Vec<usize> = inserted
            .match_indices('\n')
            .map(|(offset, _)| at + offset + 1)
            .collect();
        let added = new.len();
        let shift = inserted.len() as isize - removed as isize;
        self.starts.splice(first..last, new);
        for start in &mut self.starts[first + added..] {
            *start = start.wrapping_add_signed(shift);
        }
        (first - 1, last - first, added)
    }
}

// --- Resaltado ----------------------------------------------------------------

/// Lo que cada línea recibe abierto de la anterior (una cadena, un
/// comentario de bloque), para resaltar cualquier línea sin mirar las de
/// antes. Se calcula según hace falta, de arriba abajo.
#[derive(Debug, Clone)]
pub(super) struct Carries {
    syntax: Option<Syntax>,
    /// Lo que recibe cada línea; solo las `clean` primeras están seguras.
    carry: Vec<Carry>,
    clean: usize,
    /// Tras un cambio, lo que había después vuelve a valer si, a partir de
    /// la línea `settle`, lo recalculado coincide con lo de antes: entonces
    /// está bien hasta `stale`.
    settle: usize,
    stale: usize,
    /// Líneas resaltadas la última vez que se ha calculado algo (para las
    /// pruebas).
    pub(super) relaid: usize,
}

impl Carries {
    pub(super) fn new(lines: usize) -> Self {
        Self {
            syntax: None,
            carry: vec![Carry::None; lines.max(1)],
            clean: 1,
            settle: 1,
            stale: 1,
            relaid: 0,
        }
    }

    /// Tras [`Lines::edit`]: la línea `line` ha cambiado, y en su lugar
    /// donde había `gone + 1` líneas ahora hay `added + 1`.
    pub(super) fn edit(&mut self, line: usize, gone: usize, added: usize) {
        // Un cambio anterior aún por comprobar: se renuncia a aprovecharlo.
        if self.stale > self.clean {
            self.stale = self.clean;
        }
        let end = (line + 1 + gone).min(self.carry.len());
        let from = (line + 1).min(end);
        self.carry
            .splice(from..end, std::iter::repeat_n(Carry::None, added));
        let old_clean = self.clean;
        self.clean = self.clean.min(line + 1).max(1);
        self.settle = line + 1 + added;
        self.stale = if old_clean > line + 1 + gone {
            (old_clean + added - gone).min(self.carry.len())
        } else {
            self.clean
        };
    }

    /// Lo que recibe cada línea hasta `upto` (incluida), ya calculado.
    pub(super) fn upto(
        &mut self,
        upto: usize,
        text: &str,
        lines: &Lines,
        syntax: Syntax,
        spans: &mut Vec<Span>,
    ) -> &[Carry] {
        if self.syntax != Some(syntax) || self.carry.len() != lines.count() {
            *self = Self {
                syntax: Some(syntax),
                ..Self::new(lines.count())
            };
        }
        let upto = upto.min(lines.count() - 1);
        self.relaid = 0;
        while self.clean <= upto {
            let previous = self.clean - 1;
            spans.clear();
            let out = highlight_line(
                syntax,
                &text[lines.range(previous, text.len())],
                self.carry[previous],
                spans,
            );
            self.relaid += 1;
            let next = self.clean;
            if next >= self.settle && next < self.stale && self.carry[next] == out {
                // Ha vuelto a coincidir: lo de después sigue valiendo.
                self.clean = self.stale;
            } else {
                self.carry[next] = out;
                self.clean = next + 1;
            }
        }
        &self.carry[..=upto]
    }
}

/// Maqueta una línea con sus trozos resaltados.
pub(super) fn layout_line(ui: &egui::Ui, line: &str, spans: &[Span], style: &Style) -> Arc<Galley> {
    let mut sections = Vec::with_capacity(spans.len().max(1));
    let mut start = 0;
    for (end, token) in spans {
        sections.push(LayoutSection {
            leading_space: 0.0,
            byte_range: ByteIndex(start)..ByteIndex(*end),
            format: style.format(*token),
        });
        start = *end;
    }
    if sections.is_empty() {
        // Sin sección no tendría altura.
        sections.push(LayoutSection {
            leading_space: 0.0,
            byte_range: ByteIndex(0)..ByteIndex(line.len()),
            format: style.format(Token::Plain),
        });
    }
    let job = LayoutJob {
        text: line.to_owned(),
        sections,
        wrap: TextWrapping::no_max_width(),
        keep_trailing_whitespace: true,
        ..Default::default()
    };
    ui.fonts_mut(|f| f.layout_job(job))
}

/// Una línea sin resaltar: para medir (las posiciones son las mismas, la
/// letra es la misma para todos los trozos).
fn plain_galley(ui: &egui::Ui, line: &str, style: &Style) -> Arc<Galley> {
    layout_line(ui, line, &[(line.len(), Token::Plain)], style)
}

/// Caracteres de `line` antes del byte `byte` (relativo a la línea).
fn column_of(line: &str, byte: usize) -> usize {
    let byte = byte.min(line.len());
    line.as_bytes()[..byte]
        .iter()
        .filter(|b| (**b & 0xC0) != 0x80)
        .count()
}

/// Byte (relativo a la línea) del carácter número `column`.
fn byte_of_column(line: &str, column: usize) -> usize {
    line.char_indices()
        .nth(column)
        .map_or(line.len(), |(at, _)| at)
}

// --- Deshacer -----------------------------------------------------------------

/// Un cambio del texto: en `at`, `removed` pasa a ser `inserted`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Change {
    pub(super) at: usize,
    pub(super) removed: String,
    pub(super) inserted: String,
}

/// De qué tipo es un cambio, para agrupar los seguidos al deshacer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Typing,
    /// Borrar hacia atrás (retroceso).
    Backspace,
    /// Borrar hacia delante (Supr).
    Delete,
    Other,
}

#[derive(Debug, Clone)]
struct Step {
    change: Change,
    kind: Kind,
    /// Selección (ancla, cursor) antes y después.
    before: (usize, usize),
    after: (usize, usize),
    time: f64,
}

impl Step {
    fn bytes(&self) -> usize {
        self.change.removed.len() + self.change.inserted.len()
    }
}

/// Cambios que se pueden deshacer y rehacer. Guarda los cambios, no copias
/// del texto, y como mucho [`History::MAX_BYTES`] entre todos.
#[derive(Debug, Default)]
pub(super) struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    bytes: usize,
}

impl History {
    /// Lo que pueden ocupar, entre todos, los cambios guardados.
    pub(super) const MAX_BYTES: usize = 64 * 1024 * 1024;
    pub(super) const MAX_STEPS: usize = 1000;
    /// Lo tecleado con menos de esta pausa se deshace de una vez.
    const PAUSE: f64 = 1.0;

    fn record(
        &mut self,
        change: Change,
        kind: Kind,
        before: (usize, usize),
        after: (usize, usize),
        time: f64,
    ) {
        self.redo.clear();
        if let Some(last) = self.undo.last_mut()
            && last.kind == kind
            && time - last.time < Self::PAUSE
        {
            let merged = match kind {
                Kind::Typing => {
                    change.removed.is_empty()
                        && last.change.at + last.change.inserted.len() == change.at
                }
                Kind::Backspace => {
                    change.inserted.is_empty()
                        && last.change.inserted.is_empty()
                        && change.at + change.removed.len() == last.change.at
                }
                Kind::Delete => {
                    change.inserted.is_empty()
                        && last.change.inserted.is_empty()
                        && change.at == last.change.at
                }
                Kind::Other => false,
            };
            if merged {
                self.bytes += change.removed.len() + change.inserted.len();
                match kind {
                    Kind::Typing => last.change.inserted.push_str(&change.inserted),
                    Kind::Backspace => {
                        last.change.removed.insert_str(0, &change.removed);
                        last.change.at = change.at;
                    }
                    _ => last.change.removed.push_str(&change.removed),
                }
                last.after = after;
                last.time = time;
                return;
            }
        }
        let step = Step {
            change,
            kind,
            before,
            after,
            time,
        };
        self.bytes += step.bytes();
        self.undo.push(step);
        // Lo más antiguo se olvida antes que pasarse.
        while self.undo.len() > 1
            && (self.bytes > Self::MAX_BYTES || self.undo.len() > Self::MAX_STEPS)
        {
            let old = self.undo.remove(0);
            self.bytes -= old.bytes();
        }
    }

    /// Pasos que se pueden deshacer y lo que ocupan (para las pruebas).
    #[cfg(test)]
    pub(super) fn size(&self) -> (usize, usize) {
        (self.undo.len(), self.bytes)
    }
}

// --- Palabras -------------------------------------------------------------------

/// Clase de un carácter para saltar de palabra en palabra.
fn class(c: char) -> u8 {
    if c == ' ' || c == '\t' {
        0
    } else if c.is_alphanumeric() || c == '_' {
        2
    } else {
        1
    }
}

/// Final de la palabra que sigue a `at` (sin pasar de la línea; en un fin
/// de línea, la siguiente).
fn next_word(text: &str, at: usize) -> usize {
    let mut chars = text[at..].char_indices().peekable();
    match chars.peek() {
        None => return at,
        Some((_, '\n')) => return at + 1,
        _ => {}
    }
    while chars.next_if(|(_, c)| class(*c) == 0).is_some() {}
    let Some(&(_, first)) = chars.peek() else {
        return text.len();
    };
    if first == '\n' {
        return at + chars.peek().map_or(0, |(i, _)| *i);
    }
    let kind = class(first);
    while chars
        .next_if(|(_, c)| *c != '\n' && class(*c) == kind)
        .is_some()
    {}
    chars.peek().map_or(text.len(), |(i, _)| at + i)
}

/// Principio de la palabra anterior a `at`.
fn previous_word(text: &str, at: usize) -> usize {
    let mut chars = text[..at].char_indices().rev().peekable();
    match chars.peek() {
        None => return 0,
        Some((i, '\n')) => return *i,
        _ => {}
    }
    while chars.next_if(|(_, c)| class(*c) == 0).is_some() {}
    let Some(&(start, first)) = chars.peek() else {
        return 0;
    };
    if first == '\n' {
        return start + 1;
    }
    let kind = class(first);
    let mut begin = start;
    while let Some((i, _)) = chars.next_if(|(_, c)| *c != '\n' && class(*c) == kind) {
        begin = i;
    }
    begin
}

/// La palabra (o el hueco, o el signo) en la que cae `at`.
fn word_at(text: &str, at: usize, line: Range<usize>) -> Range<usize> {
    let here = &text[line.clone()];
    let offset = at - line.start;
    let Some(c) = here[offset..]
        .chars()
        .next()
        .or_else(|| here[..offset].chars().next_back())
    else {
        return at..at;
    };
    let kind = class(c);
    let start = here[..offset]
        .char_indices()
        .rev()
        .take_while(|(_, c)| class(*c) == kind)
        .last()
        .map_or(offset, |(i, _)| i);
    let end = here[offset..]
        .char_indices()
        .find(|(_, c)| class(*c) != kind)
        .map_or(here.len(), |(i, _)| offset + i);
    line.start + start..line.start + end
}

fn previous_char(text: &str, at: usize) -> usize {
    text[..at]
        .chars()
        .next_back()
        .map_or(at, |c| at - c.len_utf8())
}

fn next_char(text: &str, at: usize) -> usize {
    text[at..].chars().next().map_or(at, |c| at + c.len_utf8())
}

// --- El área ------------------------------------------------------------------

/// Margen alrededor del texto.
const MARGIN: egui::Vec2 = egui::vec2(4.0, 2.0);

/// Lo que se pinta encima o debajo del texto, además de la selección.
pub(super) struct Marks<'a> {
    /// Coincidencias de la búsqueda (en bytes, ordenadas).
    pub(super) found: &'a [Range<usize>],
    pub(super) current: Option<usize>,
    pub(super) weak: Color32,
    pub(super) strong: Color32,
}

/// Lo que sale de pintar el área.
pub(super) struct Shown {
    /// Línea (desde 0) de arriba de lo que se ve y cuántas se ven.
    pub(super) first: usize,
    pub(super) last: usize,
    /// Altura (en pantalla) de la parte de arriba de la línea 0.
    pub(super) top: f32,
}

// --- El menú del botón derecho ----------------------------------------------

/// Lo que ofrece el menú del botón derecho del área de texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuAction {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl MenuAction {
    /// Su nombre en el menú.
    fn label(self) -> &'static str {
        match self {
            MenuAction::Cut => tr("Cortar"),
            MenuAction::Copy => tr("Copiar"),
            MenuAction::Paste => tr("Pegar"),
            MenuAction::SelectAll => tr("Seleccionar todo"),
        }
    }

    /// El atajo que hace lo mismo con el teclado.
    fn shortcut(self) -> egui::KeyboardShortcut {
        let key = match self {
            MenuAction::Cut => Key::X,
            MenuAction::Copy => Key::C,
            MenuAction::Paste => Key::V,
            MenuAction::SelectAll => Key::A,
        };
        egui::KeyboardShortcut::new(Modifiers::COMMAND, key)
    }
}

/// Con qué cuenta el menú del botón derecho: lo que hay seleccionado, lo
/// que se sabe del portapapeles y si el texto se puede cambiar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MenuState {
    /// Hay algo seleccionado.
    pub(super) selection: bool,
    /// Hay algo en el portapapeles; `None`: todavía no se sabe (véase
    /// [`ClipboardPeek`]).
    pub(super) clipboard: Option<bool>,
    /// El texto no está vacío.
    pub(super) any_text: bool,
    /// El texto se puede cambiar; si no, solo se copia y se selecciona.
    pub(super) editable: bool,
}

impl MenuState {
    /// Las entradas que salen, en orden. Un texto de solo lectura no ofrece
    /// las que lo cambiarían.
    pub(super) fn entries(&self) -> Vec<MenuAction> {
        if self.editable {
            vec![
                MenuAction::Cut,
                MenuAction::Copy,
                MenuAction::Paste,
                MenuAction::SelectAll,
            ]
        } else {
            vec![MenuAction::Copy, MenuAction::SelectAll]
        }
    }

    /// Si una entrada está activa. Lo que no se sabe del portapapeles no
    /// desactiva nada: más vale intentar pegar y que no haya nada que no
    /// dejar pegar lo que sí hay.
    pub(super) fn enabled(&self, action: MenuAction) -> bool {
        match action {
            MenuAction::Cut => self.editable && self.selection,
            MenuAction::Copy => self.selection,
            MenuAction::Paste => self.editable && self.clipboard.unwrap_or(true),
            MenuAction::SelectAll => self.any_text,
        }
    }
}

/// Lo que se sabe del portapapeles para el menú. egui no deja leerlo: al
/// abrir el menú se pide un pegado y, si llega texto, es que hay algo; si
/// no llega nada en un momento, está vacío (un pegado vacío no genera
/// ningún evento). Hasta saberlo, «Pegar» sigue activo.
#[derive(Debug, Clone, Copy)]
struct ClipboardPeek {
    /// Cuándo se pidió (segundos de egui).
    asked: f64,
    /// Lo que se sabe.
    has: Option<bool>,
}

/// Lo que se espera a que llegue el pegado con el que se mira el
/// portapapeles, en segundos.
const PEEK_WAIT: f64 = 0.25;

/// Estado del área: cursor, selección, deshacer y método de entrada.
#[derive(Default)]
pub(super) struct Area {
    /// Selección como ancla y cursor (bytes); iguales, no hay selección.
    pub(super) anchor: usize,
    pub(super) cursor: usize,
    /// Posición horizontal que se quiere conservar al subir y bajar.
    want_x: Option<f32>,
    pub(super) history: History,
    /// Lo que el método de entrada (IME) está componiendo.
    ime: Option<Range<usize>>,
    /// Hay que llevar la vista al cursor; `true`: centrándolo.
    reveal: Option<bool>,
    last_interaction: f64,
    /// Ancho de la línea más ancha vista (crece; no se recalcula).
    widest: f32,
    /// Caracteres de la línea más larga, para el ancho antes de verla.
    longest: usize,
    /// Arrastrando con el ratón desde el área.
    dragging: bool,
    /// Lo que se sabe del portapapeles para el menú del botón derecho.
    clipboard: Option<ClipboardPeek>,
    /// Se ha pedido «Pegar» desde el menú: el texto que llegue es para el
    /// área, aunque el menú se haya quedado con el foco.
    menu_paste: bool,
    /// El menú del botón derecho estaba abierto el fotograma anterior (al
    /// cerrarse, el teclado vuelve al texto).
    menu_was_open: bool,
}

impl Area {
    /// Para un texto nuevo: sin historial, el cursor al principio.
    pub(super) fn reset(&mut self, text: &str) {
        let longest = text
            .split('\n')
            .map(|line| {
                if line.is_ascii() {
                    line.len()
                } else {
                    line.chars().count()
                }
            })
            .max()
            .unwrap_or(0);
        *self = Self {
            longest,
            reveal: Some(false),
            ..Self::default()
        };
    }

    /// Selección ordenada.
    pub(super) fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    /// Selecciona un tramo (el cursor, al final) y lo lleva a la vista.
    pub(super) fn select(&mut self, range: Range<usize>, text_len: usize) {
        self.anchor = range.start.min(text_len);
        self.cursor = range.end.min(text_len);
        self.want_x = None;
        self.ime = None;
        self.reveal = Some(true);
    }

    /// Hace un cambio y lo anota para deshacerlo.
    pub(super) fn edit(
        &mut self,
        text: &mut EditBuffer,
        range: Range<usize>,
        with: &str,
        kind: Kind,
        time: f64,
    ) {
        if range.is_empty() && with.is_empty() {
            return;
        }
        let before = (self.anchor, self.cursor);
        let at = range.start;
        let change = text.replace(range, with);
        self.cursor = at + with.len();
        self.anchor = self.cursor;
        let longest = with
            .split('\n')
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(0);
        let line = text
            .lines()
            .range(text.lines().line_of(at), text.text().len());
        let current = text.text()[line].chars().count();
        self.longest = self.longest.max(longest).max(current);
        self.history
            .record(change, kind, before, (self.anchor, self.cursor), time);
        self.want_x = None;
        self.reveal.get_or_insert(false);
    }

    /// Pone lo pegado en el sitio de la selección.
    fn paste_text(&mut self, text: &mut EditBuffer, pasted: String, time: f64) {
        // (Lo pegado no lleva la sangría de un Tab o un Intro.)
        let range = self.selection();
        let pasted = if pasted == "\t" || pasted == "\n" {
            pasted
        } else {
            text.adapt(range.start, &pasted)
        };
        self.edit(text, range, &pasted, Kind::Other, time);
    }

    /// Sustituye lo seleccionado por lo tecleado (adaptado al fichero).
    fn type_text(&mut self, text: &mut EditBuffer, typed: &str, kind: Kind, time: f64) {
        let range = self.selection();
        let adapted = text.adapt(range.start, typed);
        self.edit(text, range, &adapted, kind, time);
    }

    pub(super) fn undo(&mut self, text: &mut EditBuffer) {
        let Some(step) = self.history.undo.pop() else {
            return;
        };
        let change = &step.change;
        text.replace(
            change.at..change.at + change.inserted.len(),
            &change.removed,
        );
        (self.anchor, self.cursor) = step.before;
        self.history.bytes -= step.bytes();
        self.history.redo.push(step);
        self.after_history(text);
    }

    pub(super) fn redo(&mut self, text: &mut EditBuffer) {
        let Some(step) = self.history.redo.pop() else {
            return;
        };
        let change = &step.change;
        text.replace(
            change.at..change.at + change.removed.len(),
            &change.inserted,
        );
        (self.anchor, self.cursor) = step.after;
        self.history.bytes += step.bytes();
        self.history.undo.push(step);
        self.after_history(text);
    }

    fn after_history(&mut self, text: &EditBuffer) {
        let len = text.text().len();
        self.anchor = self.anchor.min(len);
        self.cursor = self.cursor.min(len);
        self.want_x = None;
        self.ime = None;
        self.reveal = Some(false);
    }

    /// Byte del texto bajo un punto (relativo a la esquina del texto).
    fn position_at(
        &self,
        ui: &egui::Ui,
        text: &EditBuffer,
        style: &Style,
        at: egui::Vec2,
    ) -> usize {
        let lines = text.lines();
        let line = ((at.y / style.row_height).floor().max(0.0) as usize).min(lines.count() - 1);
        self.position_in_line(ui, text, style, line, at.x)
    }

    /// Byte de la línea `line` más cerca de la posición horizontal `x`.
    fn position_in_line(
        &self,
        ui: &egui::Ui,
        text: &EditBuffer,
        style: &Style,
        line: usize,
        x: f32,
    ) -> usize {
        let range = text.lines().range(line, text.text().len());
        let here = &text.text()[range.clone()];
        let galley = plain_galley(ui, here, style);
        let column = galley
            .cursor_from_pos(egui::vec2(x, style.row_height / 2.0))
            .index
            .0;
        range.start + byte_of_column(here, column)
    }

    /// Posición horizontal de un byte dentro de su línea.
    fn x_of(&self, ui: &egui::Ui, text: &EditBuffer, style: &Style, byte: usize) -> f32 {
        let lines = text.lines();
        let range = lines.range(lines.line_of(byte), text.text().len());
        let here = &text.text()[range.clone()];
        let column = column_of(here, byte - range.start);
        if here.is_ascii() {
            // (Letra de ancho fijo: no hace falta maquetar.)
            if let Some(width) = ascii_width(ui, style) {
                return column as f32 * width;
            }
        }
        plain_galley(ui, here, style)
            .pos_from_cursor(CCursor::new(column))
            .min
            .x
    }

    /// Pinta el área y atiende al teclado y al ratón. `id` es el de la
    /// interacción (el que recibe el foco).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        id: egui::Id,
        scroll_id: (&'static str, u64),
        text: &mut EditBuffer,
        style: &Style,
        marks: Marks<'_>,
        want_focus: bool,
    ) -> Shown {
        let char_width = ui.fonts_mut(|f| f.glyph_width(&style.font, '0'));
        let row_height = style.row_height;
        let mut shown = Shown {
            first: 0,
            last: 0,
            top: 0.0,
        };
        egui::ScrollArea::both()
            .id_salt(scroll_id)
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let lines = text.lines().count();
                let width = (self.longest as f32 * char_width).max(self.widest)
                    + 2.0 * MARGIN.x
                    + char_width;
                let height = lines as f32 * row_height + 2.0 * MARGIN.y;
                let size = egui::vec2(width.max(viewport.width()), height.max(viewport.height()));
                let (_, rect) = ui.allocate_space(size);
                let origin = rect.min + MARGIN;
                let response = ui.interact(rect, id, egui::Sense::click_and_drag());
                // El teclado se atiende desde el fotograma siguiente al de
                // pedir el foco: la tecla con la que se pidió (Intro en «ir
                // a línea») no llega al texto.
                let focused = response.has_focus();
                if want_focus {
                    response.request_focus();
                }
                if focused {
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(
                            id,
                            egui::EventFilter {
                                tab: true,
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                escape: true,
                            },
                        )
                    });
                }
                let page = ((viewport.height() / row_height).floor() as usize).max(2) - 1;
                self.pointer(ui, &response, text, style, origin);
                // (Hoy el área del editor siempre se puede cambiar; el menú
                // está preparado para un texto de solo lectura.)
                self.menu_ui(ui, &response, text, true);
                if focused {
                    self.keyboard(ui, text, style, page);
                }
                let len = text.text().len();
                self.anchor = self.anchor.min(len);
                self.cursor = self.cursor.min(len);
                // (Lo tecleado puede haber cambiado el número de líneas.)
                let lines = text.lines().count();
                let first = ((viewport.top() - MARGIN.y) / row_height).floor().max(0.0) as usize;
                let last = (((viewport.bottom() - MARGIN.y) / row_height)
                    .ceil()
                    .max(0.0) as usize)
                    .min(lines)
                    .max(first.min(lines));

                // Que se vea el cursor.
                if let Some(center) = self.reveal.take() {
                    let line = text.lines().line_of(self.cursor);
                    let x = self.x_of(ui, text, style, self.cursor);
                    let at = origin + egui::vec2(x, line as f32 * row_height);
                    let target = egui::Rect::from_min_size(at, egui::vec2(1.0, row_height));
                    if center {
                        ui.scroll_to_rect_animation(
                            target.expand2(egui::vec2(8.0 * char_width, 3.0 * row_height)),
                            Some(egui::Align::Center),
                            egui::style::ScrollAnimation::none(),
                        );
                    } else {
                        ui.scroll_to_rect_animation(
                            target.expand2(egui::vec2(2.0 * char_width, 0.0)),
                            None,
                            egui::style::ScrollAnimation::none(),
                        );
                    }
                }

                self.paint(ui, text, style, origin, first..last, &marks, focused);
                if focused {
                    self.ime_output(ui, text, style, origin, rect);
                }
                shown = Shown {
                    first,
                    last,
                    top: origin.y,
                };
            });
        shown
    }

    /// El ratón: pulsar pone el cursor, arrastrar selecciona, doble clic
    /// elige una palabra y triple clic la línea.
    fn pointer(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        text: &mut EditBuffer,
        style: &Style,
        origin: egui::Pos2,
    ) {
        if response.hovered() || self.dragging {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        let Some(pos) = response.interact_pointer_pos() else {
            self.dragging = false;
            return;
        };
        let at = self.position_at(ui, text, style, pos - origin);
        let shift = ui.input(|i| i.modifiers.shift);
        if response.triple_clicked() {
            let lines = text.lines();
            let line = lines.line_of(at);
            let range = lines.range(line, text.text().len());
            let end = if line + 1 < lines.count() {
                range.end + 1
            } else {
                range.end
            };
            self.anchor = range.start;
            self.cursor = end;
        } else if response.double_clicked() {
            let lines = text.lines();
            let word = word_at(
                text.text(),
                at,
                lines.range(lines.line_of(at), text.text().len()),
            );
            self.anchor = word.start;
            self.cursor = word.end;
        } else if response.hovered() && ui.input(|i| i.pointer.any_pressed()) {
            response.request_focus();
            // Con el botón derecho dentro de lo seleccionado no se pierde la
            // selección: el menú actúa sobre ella.
            let keep = ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary))
                && self.selection().contains(&at);
            if !keep {
                self.cursor = at;
                if !shift {
                    self.anchor = at;
                }
                self.dragging = true;
            }
        } else if self.dragging && response.is_pointer_button_down_on() {
            if self.cursor != at {
                self.cursor = at;
                // Al salirse por arriba o por abajo, la vista lo sigue.
                self.reveal = Some(false);
            }
        } else {
            self.dragging = false;
            return;
        }
        self.want_x = None;
        self.ime = None;
        self.last_interaction = ui.input(|i| i.time);
    }

    /// El menú del botón derecho: cortar, copiar, pegar y seleccionar todo,
    /// con sus atajos a la derecha y desactivado lo que no aplique. Usa la
    /// misma ayuda que el menú del terminal (`terminal::keys::context_popup`).
    /// `editable`: el texto se puede cambiar.
    fn menu_ui(
        &mut self,
        ui: &mut egui::Ui,
        response: &egui::Response,
        text: &mut EditBuffer,
        editable: bool,
    ) {
        let time = ui.input(|i| i.time);
        let opening = response.secondary_clicked();
        if opening {
            self.ask_clipboard(ui);
        }
        self.poll_clipboard(ui, text, time, self.menu_was_open || opening);
        let state = MenuState {
            selection: !self.selection().is_empty(),
            clipboard: self.clipboard.and_then(|peek| peek.has),
            any_text: !text.text().is_empty(),
            editable,
        };
        let mut chosen = None;
        let shown = crate::terminal::keys::context_popup(response, opening).show(|ui| {
            for action in state.entries() {
                let button = egui::Button::new(action.label())
                    .shortcut_text(ui.ctx().format_shortcut(&action.shortcut()));
                if ui.add_enabled(state.enabled(action), button).clicked() {
                    chosen = Some(action);
                    ui.close();
                }
            }
        });
        // Al cerrarse el menú, el teclado vuelve al texto sin tener que
        // pulsar en él (como en el terminal).
        let open = shown.is_some();
        if self.menu_was_open && !open {
            response.request_focus();
            ui.ctx().request_repaint();
        }
        self.menu_was_open = open;
        if let Some(action) = chosen {
            self.apply_menu(ui, text, action, time);
            response.request_focus();
        }
    }

    /// Pide un pegado para saber si hay algo en el portapapeles.
    fn ask_clipboard(&mut self, ui: &egui::Ui) {
        self.clipboard = Some(ClipboardPeek {
            asked: ui.input(|i| i.time),
            has: None,
        });
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }

    /// Recoge el pegado que se pidió: el de mirar el portapapeles (solo
    /// mientras el menú está abierto, para no quedarse con un Ctrl+V del
    /// usuario) y el de la entrada «Pegar», que sí se pone en el texto.
    fn poll_clipboard(&mut self, ui: &egui::Ui, text: &mut EditBuffer, time: f64, menu_open: bool) {
        let peeking = menu_open && self.clipboard.is_some_and(|peek| peek.has.is_none());
        if !self.menu_paste && !peeking {
            return;
        }
        let pasted = ui.input_mut(|i| {
            let mut found = None;
            i.events.retain(|event| match event {
                Event::Paste(pasted) if found.is_none() => {
                    found = Some(pasted.clone());
                    false
                }
                _ => true,
            });
            found
        });
        match pasted {
            Some(pasted) => {
                if let Some(peek) = &mut self.clipboard {
                    peek.has = Some(!pasted.is_empty());
                }
                if std::mem::take(&mut self.menu_paste) && !pasted.is_empty() {
                    self.paste_text(text, pasted, time);
                    self.reveal.get_or_insert(false);
                }
            }
            // Sin pegado: pasado un momento, es que no hay nada.
            None if self
                .clipboard
                .is_some_and(|peek| time - peek.asked > PEEK_WAIT) =>
            {
                if let Some(peek) = &mut self.clipboard {
                    peek.has = Some(false);
                }
                self.menu_paste = false;
            }
            None => ui.ctx().request_repaint(),
        }
    }

    /// Lo que hace cada entrada del menú.
    fn apply_menu(&mut self, ui: &egui::Ui, text: &mut EditBuffer, action: MenuAction, time: f64) {
        let known = |has: bool| {
            Some(ClipboardPeek {
                asked: time,
                has: Some(has),
            })
        };
        match action {
            MenuAction::Cut => {
                let selection = self.selection();
                if !selection.is_empty() {
                    ui.ctx()
                        .copy_text(text.text()[selection.clone()].to_string());
                    self.edit(text, selection, "", Kind::Other, time);
                    self.clipboard = known(true);
                }
            }
            MenuAction::Copy => {
                let selection = self.selection();
                if !selection.is_empty() {
                    ui.ctx().copy_text(text.text()[selection].to_string());
                    self.clipboard = known(true);
                }
            }
            MenuAction::Paste => {
                // El menú se queda con el foco: lo que llegue es para el
                // área (véase `poll_clipboard`).
                self.menu_paste = true;
                self.clipboard = known(true);
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            MenuAction::SelectAll => {
                self.anchor = 0;
                self.cursor = text.text().len();
                self.want_x = None;
            }
        }
    }

    /// El teclado, con el foco en el área.
    fn keyboard(&mut self, ui: &egui::Ui, text: &mut EditBuffer, style: &Style, page: usize) {
        let (events, time) = ui.input(|i| (i.events.clone(), i.time));
        let os = ui.ctx().os();
        for event in events {
            let before = (self.anchor, self.cursor, text.text().len());
            match event {
                Event::Copy => {
                    let selection = self.selection();
                    if !selection.is_empty() {
                        ui.ctx().copy_text(text.text()[selection].to_string());
                    }
                }
                Event::Cut => {
                    let selection = self.selection();
                    if !selection.is_empty() {
                        ui.ctx()
                            .copy_text(text.text()[selection.clone()].to_string());
                        self.edit(text, selection, "", Kind::Other, time);
                    }
                }
                Event::Paste(pasted) if !pasted.is_empty() => {
                    self.paste_text(text, pasted, time);
                }
                Event::Text(typed) if !typed.is_empty() && typed != "\n" && typed != "\r" => {
                    if self.ime.is_none() {
                        self.type_text(text, &typed, Kind::Typing, time);
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => self.key(ui, text, style, os, key, modifiers, page, time),
                Event::Ime(ime) => self.ime_event(text, ime, time),
                _ => {}
            }
            if (self.anchor, self.cursor, text.text().len()) != before {
                self.last_interaction = time;
                self.reveal.get_or_insert(false);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn key(
        &mut self,
        ui: &egui::Ui,
        text: &mut EditBuffer,
        style: &Style,
        os: egui::os::OperatingSystem,
        key: Key,
        modifiers: Modifiers,
        page: usize,
        time: f64,
    ) {
        let mac = os == egui::os::OperatingSystem::Mac;
        let len = text.text().len();
        match key {
            Key::Z | Key::Y
                if (key == Key::Y && modifiers.matches_logically(Modifiers::COMMAND))
                    || (key == Key::Z
                        && modifiers.matches_logically(Modifiers::SHIFT | Modifiers::COMMAND)) =>
            {
                self.redo(text);
            }
            Key::Z if modifiers.matches_logically(Modifiers::COMMAND) => self.undo(text),
            Key::A if modifiers.command => {
                self.anchor = 0;
                self.cursor = len;
                self.want_x = None;
            }
            Key::ArrowLeft
            | Key::ArrowRight
            | Key::ArrowUp
            | Key::ArrowDown
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown => self.motion(ui, text, style, key, modifiers, page),
            Key::P | Key::N | Key::B | Key::F | Key::A | Key::E
                if mac && modifiers.ctrl && !modifiers.shift =>
            {
                let key = match key {
                    Key::P => Key::ArrowUp,
                    Key::N => Key::ArrowDown,
                    Key::B => Key::ArrowLeft,
                    Key::F => Key::ArrowRight,
                    Key::A => Key::Home,
                    _ => Key::End,
                };
                self.motion(ui, text, style, key, Modifiers::NONE, page);
            }
            Key::Backspace => {
                let range = self.selection();
                let range = if !range.is_empty() {
                    range
                } else if modifiers.mac_cmd {
                    self.line_start(text)..self.cursor
                } else if modifiers.alt || modifiers.ctrl {
                    previous_word(text.text(), self.cursor)..self.cursor
                } else {
                    previous_char(text.text(), self.cursor)..self.cursor
                };
                self.edit(text, range, "", Kind::Backspace, time);
            }
            Key::Delete if !modifiers.shift || os != egui::os::OperatingSystem::Windows => {
                let range = self.selection();
                let range = if !range.is_empty() {
                    range
                } else if modifiers.mac_cmd {
                    self.cursor..self.line_end(text)
                } else if modifiers.alt || modifiers.ctrl {
                    self.cursor..next_word(text.text(), self.cursor)
                } else {
                    self.cursor..next_char(text.text(), self.cursor)
                };
                self.edit(text, range, "", Kind::Delete, time);
            }
            Key::H if modifiers.ctrl => {
                let range = previous_char(text.text(), self.cursor)..self.cursor;
                self.edit(text, range, "", Kind::Backspace, time);
            }
            Key::K if modifiers.ctrl => {
                let range = self.cursor..self.line_end(text);
                self.edit(text, range, "", Kind::Other, time);
            }
            Key::U if modifiers.ctrl => {
                let range = self.line_start(text)..self.cursor;
                self.edit(text, range, "", Kind::Other, time);
            }
            Key::W if modifiers.ctrl => {
                let range = self.selection();
                let range = if range.is_empty() {
                    previous_word(text.text(), self.cursor)..self.cursor
                } else {
                    range
                };
                self.edit(text, range, "", Kind::Other, time);
            }
            Key::Tab => self.tab(text, modifiers.shift, time),
            Key::Enter if !modifiers.command && !modifiers.alt => {
                self.type_text(text, "\n", Kind::Typing, time);
            }
            _ => {}
        }
    }

    fn line_start(&self, text: &EditBuffer) -> usize {
        let lines = text.lines();
        lines.start(lines.line_of(self.cursor))
    }

    fn line_end(&self, text: &EditBuffer) -> usize {
        let lines = text.lines();
        lines
            .range(lines.line_of(self.cursor), text.text().len())
            .end
    }

    /// Tab y Mayús+Tab: la sangría de la línea del cursor o, con varias
    /// líneas seleccionadas, la de todas ellas.
    fn tab(&mut self, text: &mut EditBuffer, back: bool, time: f64) {
        let selection = self.selection();
        let lines = text.lines();
        let first = lines.line_of(selection.start);
        let mut last = lines.line_of(selection.end);
        // Una selección que acaba al principio de una línea no la incluye.
        if last > first && lines.start(last) == selection.end {
            last -= 1;
        }
        if !back && first == last {
            self.type_text(text, "\t", Kind::Typing, time);
            return;
        }
        let block = lines.start(first)..lines.range(last, text.text().len()).end;
        let unit = text.indent_unit();
        let mut changed = String::with_capacity(block.len() + (last - first + 1) * unit.len());
        // Cuánto se mueven el ancla y el cursor.
        let mut moved = [0isize; 2];
        let marks = [self.anchor, self.cursor];
        for line in first..=last {
            let range = text.lines().range(line, text.text().len());
            let here = &text.text()[range.clone()];
            let delta = if back {
                let cut = text.dedent(line);
                changed.push_str(&here[cut.end - range.start..]);
                -((cut.end - cut.start) as isize)
            } else if here.is_empty() {
                0
            } else {
                changed.push_str(&unit);
                changed.push_str(here);
                unit.len() as isize
            };
            for (mark, shift) in marks.iter().zip(&mut moved) {
                if *mark > range.start {
                    *shift += if back {
                        delta.max(range.start as isize - *mark as isize)
                    } else {
                        delta
                    };
                } else if *mark == range.start && !back && line != first {
                    *shift += delta;
                }
            }
            if line < last {
                changed.push('\n');
            }
        }
        if changed == text.text()[block.clone()] {
            return;
        }
        let [anchor, cursor] = [
            marks[0].wrapping_add_signed(moved[0]),
            marks[1].wrapping_add_signed(moved[1]),
        ];
        self.edit(text, block, &changed, Kind::Other, time);
        self.anchor = anchor;
        self.cursor = cursor;
        if let Some(step) = self.history.undo.last_mut() {
            step.after = (anchor, cursor);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn motion(
        &mut self,
        ui: &egui::Ui,
        text: &EditBuffer,
        style: &Style,
        key: Key,
        modifiers: Modifiers,
        page: usize,
    ) {
        let all = text.text();
        let lines = text.lines();
        let selection = self.selection();
        let vertical = matches!(
            key,
            Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown
        ) && !modifiers.command;
        if !vertical {
            self.want_x = None;
        }
        let line = lines.line_of(self.cursor);
        let new = match key {
            // Con algo seleccionado, las flechas solas van a un extremo.
            Key::ArrowLeft if modifiers.is_none() && !selection.is_empty() => selection.start,
            Key::ArrowRight if modifiers.is_none() && !selection.is_empty() => selection.end,
            Key::ArrowLeft if modifiers.alt || modifiers.ctrl => previous_word(all, self.cursor),
            Key::ArrowRight if modifiers.alt || modifiers.ctrl => next_word(all, self.cursor),
            Key::ArrowLeft if modifiers.mac_cmd => lines.start(line),
            Key::ArrowRight if modifiers.mac_cmd => lines.range(line, all.len()).end,
            Key::ArrowLeft => previous_char(all, self.cursor),
            Key::ArrowRight => next_char(all, self.cursor),
            Key::ArrowUp | Key::PageUp if modifiers.command => 0,
            Key::ArrowDown | Key::PageDown if modifiers.command => all.len(),
            Key::Home if modifiers.ctrl => 0,
            Key::End if modifiers.ctrl => all.len(),
            Key::Home => lines.start(line),
            Key::End => lines.range(line, all.len()).end,
            _ => {
                let rows = match key {
                    Key::ArrowUp => -1,
                    Key::ArrowDown => 1,
                    Key::PageUp => -(page as isize),
                    _ => page as isize,
                };
                let x = match self.want_x {
                    Some(x) => x,
                    None => self.x_of(ui, text, style, self.cursor),
                };
                self.want_x = Some(x);
                let target = line as isize + rows;
                if target < 0 {
                    0
                } else if target as usize >= lines.count() {
                    all.len()
                } else {
                    self.position_in_line(ui, text, style, target as usize, x)
                }
            }
        };
        self.cursor = new;
        if !modifiers.shift {
            self.anchor = new;
        }
        self.ime = None;
    }

    /// El método de entrada (IME): lo que compone se ve en el texto y se
    /// sustituye por el resultado al confirmarlo.
    fn ime_event(&mut self, text: &mut EditBuffer, event: egui::ImeEvent, time: f64) {
        match event {
            egui::ImeEvent::Preedit { text: preedit, .. } => {
                if preedit.is_empty() && self.ime.is_none() {
                    return;
                }
                if preedit == "\n" || preedit == "\r" {
                    return;
                }
                let range = match self.ime.take() {
                    Some(range) => range,
                    None => {
                        // Lo seleccionado se va, y eso sí se puede deshacer.
                        let selection = self.selection();
                        self.edit(text, selection, "", Kind::Other, time);
                        self.cursor..self.cursor
                    }
                };
                text.replace(range.clone(), &preedit);
                self.cursor = range.start + preedit.len();
                self.anchor = self.cursor;
                if !preedit.is_empty() {
                    self.ime = Some(range.start..self.cursor);
                }
            }
            egui::ImeEvent::Commit(commit) => {
                if commit == "\n" || commit == "\r" {
                    return;
                }
                if let Some(range) = self.ime.take() {
                    text.replace(range.clone(), "");
                    self.cursor = range.start;
                    self.anchor = range.start;
                } else if commit.is_empty() {
                    return;
                }
                self.type_text(text, &commit, Kind::Typing, time);
            }
            egui::ImeEvent::DeleteSurrounding {
                before_chars,
                after_chars,
            } => {
                let all = text.text();
                let mut start = self.cursor;
                for _ in 0..before_chars {
                    start = previous_char(all, start);
                }
                let mut end = self.cursor;
                for _ in 0..after_chars {
                    end = next_char(all, end);
                }
                self.edit(text, start..end, "", Kind::Other, time);
            }
            #[allow(deprecated)]
            egui::ImeEvent::Enabled | egui::ImeEvent::Disabled => {}
        }
    }

    /// Dónde está el cursor, para el método de entrada del sistema.
    fn ime_output(
        &self,
        ui: &egui::Ui,
        text: &EditBuffer,
        style: &Style,
        origin: egui::Pos2,
        rect: egui::Rect,
    ) {
        let line = text.lines().line_of(self.cursor);
        let x = self.x_of(ui, text, style, self.cursor);
        let cursor = egui::Rect::from_min_size(
            origin + egui::vec2(x, line as f32 * style.row_height),
            egui::vec2(1.0, style.row_height),
        );
        let to_global = ui
            .ctx()
            .layer_transform_to_global(ui.layer_id())
            .unwrap_or_default();
        let visible = rect.intersect(ui.clip_rect());
        ui.output_mut(|o| {
            o.ime = Some(egui::output::IMEOutput {
                purpose: egui::IMEPurpose::Normal,
                rect: to_global * visible,
                cursor_rect: to_global * cursor,
                should_interrupt_composition: false,
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        ui: &egui::Ui,
        text: &mut EditBuffer,
        style: &Style,
        origin: egui::Pos2,
        visible: Range<usize>,
        marks: &Marks<'_>,
        focused: bool,
    ) {
        let row_height = style.row_height;
        let painter = ui.painter();
        let selection = self.selection();
        let selection_color = ui.visuals().selection.bg_fill;
        let mut spans = Vec::new();
        let upto = visible.end.max(1) - 1;
        let (all, lines, carry) = text.highlighted(upto, style.syntax, &mut spans);
        for line in visible.clone() {
            let range = lines.range(line, all.len());
            let here = &all[range.clone()];
            spans.clear();
            highlight_line(style.syntax, here, carry[line], &mut spans);
            let galley = layout_line(ui, here, &spans, style);
            self.widest = self.widest.max(galley.size().x);
            let top = origin + egui::vec2(0.0, line as f32 * row_height);
            let x_of = |byte: usize| {
                galley
                    .pos_from_cursor(CCursor::new(column_of(here, byte - range.start)))
                    .min
                    .x
            };
            // La selección, debajo del texto (el salto de línea, como medio
            // carácter).
            if selection.start <= range.end && selection.end > range.start && !selection.is_empty()
            {
                let left = if selection.start > range.start {
                    x_of(selection.start)
                } else {
                    0.0
                };
                let right = if selection.end <= range.end {
                    x_of(selection.end)
                } else {
                    galley.size().x + row_height * 0.5
                };
                painter.rect_filled(
                    egui::Rect::from_min_max(
                        top + egui::vec2(left, 0.0),
                        top + egui::vec2(right, row_height),
                    ),
                    0.0,
                    selection_color,
                );
            }
            // Lo que se busca.
            let from = marks.found.partition_point(|m| m.end <= range.start);
            for (index, found) in marks.found.iter().enumerate().skip(from) {
                if found.start >= range.end && !(found.start == range.end && found.is_empty()) {
                    break;
                }
                let start = found.start.max(range.start);
                let end = found.end.min(range.end);
                let color = if marks.current == Some(index) {
                    marks.strong
                } else {
                    marks.weak
                };
                painter.rect_filled(
                    egui::Rect::from_min_max(
                        top + egui::vec2(x_of(start), 0.0),
                        top + egui::vec2(x_of(end), row_height),
                    ),
                    2.0,
                    color,
                );
            }
            // Lo que compone el método de entrada, subrayado.
            if let Some(ime) = &self.ime
                && ime.start >= range.start
                && ime.end <= range.end
            {
                let y = row_height - 1.0;
                painter.line_segment(
                    [
                        top + egui::vec2(x_of(ime.start), y),
                        top + egui::vec2(x_of(ime.end), y),
                    ],
                    egui::Stroke::new(1.0, style.colors[0]),
                );
            }
            painter.galley(top, galley, style.colors[0]);
        }
        if focused {
            let line = text.lines().line_of(self.cursor);
            if visible.contains(&line) || (visible.is_empty() && line == 0) {
                let x = self.x_of(ui, text, style, self.cursor);
                let rect = egui::Rect::from_min_size(
                    origin + egui::vec2(x, line as f32 * row_height),
                    egui::vec2(0.0, row_height),
                );
                let since = ui.input(|i| i.time) - self.last_interaction;
                egui::text_selection::visuals::paint_text_cursor(ui, painter, rect, since);
            }
        }
    }
}

/// Ancho de un carácter ASCII con la letra del editor, si todos miden lo
/// mismo (con la de ancho fijo, sí).
fn ascii_width(ui: &egui::Ui, style: &Style) -> Option<f32> {
    let (narrow, wide) = ui.fonts_mut(|f| {
        (
            f.glyph_width(&style.font, 'i'),
            f.glyph_width(&style.font, 'W'),
        )
    });
    ((narrow - wide).abs() < 0.01).then_some(narrow)
}

#[cfg(test)]
pub(super) fn words_for_tests(text: &str, at: usize) -> (usize, usize) {
    (previous_word(text, at), next_word(text, at))
}
