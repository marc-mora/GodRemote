//! Lo que el terminal hace con las secuencias que intercepta antes de vt100
//! (véase [`super::intercept`]) y con las marcas de la shell:
//!
//! - el portapapeles desde el servidor (OSC 52),
//! - los enlaces con texto propio (OSC 8), atados a sus celdas (véase
//!   [`super::cells`]),
//! - saltar entre los indicadores de la shell, copiar la salida de una
//!   orden y marcar en el margen cómo terminó cada una (OSC 133, véase
//!   [`super::prompts`]).

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use egui::{Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};

use super::TerminalView;
use super::cells::{self, Scrolled, View};
use super::intercept::{Kind, Piece, Splitter};
use super::osc::{self, ClipboardPolicy, ClipboardRequest, LinkCommand};
use super::prompts::Pos;
use crate::i18n::tr;
use crate::trf;

/// Ajustes del portapapeles desde el servidor y de las marcas de las
/// órdenes (en `Settings`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Integration {
    /// Qué hacer cuando el servidor quiere copiar algo al portapapeles.
    #[serde(rename = "portapapeles_servidor")]
    pub clipboard: ClipboardPolicy,
    /// Marcar en el margen si cada orden terminó bien o con error.
    #[serde(rename = "marcar_resultado")]
    pub result_marks: bool,
}

impl Default for Integration {
    fn default() -> Self {
        Self {
            clipboard: ClipboardPolicy::Allow,
            result_marks: true,
        }
    }
}

static CLIPBOARD: AtomicU8 = AtomicU8::new(0);
static RESULT_MARKS: AtomicBool = AtomicBool::new(true);

/// Pone en vigor los ajustes en todos los terminales.
pub fn set_integration(settings: &Integration) {
    let policy = ClipboardPolicy::ALL
        .iter()
        .position(|p| *p == settings.clipboard)
        .unwrap_or(0);
    CLIPBOARD.store(policy as u8, Ordering::Relaxed);
    RESULT_MARKS.store(settings.result_marks, Ordering::Relaxed);
}

fn clipboard_policy() -> ClipboardPolicy {
    ClipboardPolicy::ALL
        .get(CLIPBOARD.load(Ordering::Relaxed) as usize)
        .copied()
        .unwrap_or_default()
}

/// Avisos informativos que se guardan como mucho entre dos lecturas.
const MAX_INFOS: usize = 8;

/// Lo que necesita cada terminal para todo esto.
#[derive(Default)]
pub(super) struct Extras {
    pub(super) splitter: Splitter,
    pub(super) links: cells::Hyperlinks,
    /// Texto para el portapapeles de este equipo (lo recoge la aplicación).
    clipboard: Option<String>,
    /// Lo que el servidor quiere copiar, a la espera de que el usuario diga
    /// si le deja.
    asking: Option<String>,
    /// Ya se avisó de que no se deja al servidor copiar al portapapeles.
    denied_told: bool,
    /// Avisos para la barra de estado que no son errores.
    infos: Vec<String>,
    /// Filas caídas del historial la última vez que se miró.
    forgotten: Scrolled,
    /// Fila absoluta sobre la que se abrió el menú contextual.
    pub(super) menu_row: Option<u64>,
    /// Imágenes (sixel, kitty, iTerm2; véase `super::images`).
    pub(super) images: super::images::Images,
    /// Imagen sobre la que se abrió el menú contextual, y la que se ha
    /// pedido guardar.
    pub(super) menu_image: Option<u64>,
    pub(super) save_image: Option<u64>,
    /// En las pruebas, el ajuste del portapapeles de este terminal (el de
    /// verdad es de toda la aplicación, y las pruebas corren a la vez).
    #[cfg(test)]
    pub(super) policy: Option<ClipboardPolicy>,
    /// Lo mismo para el de las imágenes.
    #[cfg(test)]
    pub(super) images_on: Option<bool>,
}

impl Extras {
    /// Todo de nuevo: otro terminal (el reproductor de grabaciones vacía el
    /// suyo).
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn info(&mut self, text: String) {
        if self.infos.len() >= MAX_INFOS {
            self.infos.remove(0);
        }
        self.infos.push(text);
    }
}

/// Lo que se explica cuando la shell no marca sus órdenes.
pub fn integration_help() -> &'static str {
    tr(
        "La shell de este terminal no marca sus órdenes (OSC 133). fish 4 y PowerShell lo \
         hacen solas; para bash y zsh, añade a su fichero de arranque el fragmento de la \
         ayuda («Navegar por las órdenes»).",
    )
}

impl TerminalView {
    /// Dónde está lo que se ve, en filas absolutas.
    pub(super) fn cell_view(&self) -> View {
        View::of(self.parser.screen(), self.parser.callbacks().scrolled)
    }

    /// Pasa salida de la shell a vt100, atendiendo antes lo que se
    /// intercepta. (También graba la sesión, si se está grabando: lo que el
    /// servidor copie al portapapeles no se graba.)
    pub(super) fn feed_screen(&mut self, data: &[u8]) {
        self.sync_graphics();
        for piece in self.extras.splitter.feed(data) {
            match piece {
                Piece::Text(text) => {
                    self.record_cast(&text);
                    if self.extras.links.is_open() {
                        self.print_linked(&text);
                    } else {
                        self.parser.process(&text);
                    }
                }
                Piece::Pass(sequence) => {
                    self.record_cast(&sequence);
                    self.pass(&sequence);
                }
                Piece::Osc(payload) => self.intercepted_osc(&payload),
                Piece::TooLong(Kind::Osc(number)) => match number.as_slice() {
                    b"52" => self.server_clipboard(ClipboardRequest::TooBig),
                    b"8" => self.extras.links.close(),
                    _ => self.image_too_long(&Kind::Osc(number)),
                },
                // Imágenes: sixel y el paso de tmux (DCS) y kitty (APC).
                Piece::Dcs {
                    params,
                    intermediates,
                    final_byte,
                    data,
                } => self.image_dcs(&params, &intermediates, final_byte, &data, 0),
                Piece::Apc(data) => self.kitty_apc(&data),
                Piece::TooLong(kind) => self.image_too_long(&kind),
            }
        }
        // Lo que se ha caído del historial ya no está en ninguna parte.
        let scrolled = self.parser.callbacks().scrolled;
        if scrolled != self.extras.forgotten {
            self.extras.forgotten = scrolled;
            self.extras.links.forget(scrolled, false);
            self.extras.images.forget(scrolled);
            self.parser
                .callbacks_mut()
                .prompts
                .forget_before(scrolled.main);
            self.forget_lost_selection();
        }
    }

    pub(super) fn record_cast(&mut self, bytes: &[u8]) {
        if let Some(cast) = &mut self.cast {
            cast.output(bytes);
        }
    }

    /// Una secuencia que vt100 entiende. Lo que borre o mueva suelta lo que
    /// hubiera atado a esas celdas.
    fn pass(&mut self, sequence: &[u8]) {
        let screen = self.parser.screen();
        let alternate = screen.alternate_screen();
        let view = self.cell_view();
        let erased = matches!(
            sequence.last(),
            Some(b'J' | b'K' | b'@' | b'P' | b'X' | b'L' | b'M' | b'T')
        )
        .then(|| cells::erased_by(sequence, &view, screen.cursor_position()))
        .flatten();
        self.parser.process(sequence);
        if let Some(erased) = erased {
            self.extras.links.erase(&erased);
            self.parser.callbacks_mut().prompts.erase(&erased);
            self.extras.images.erase(&erased, &view);
            self.selection_erased(sequence, &erased);
        }
        if sequence == b"\x1bc" {
            // Reinicio completo: no queda nada de lo de antes.
            self.extras.links.clear();
            self.parser.callbacks_mut().prompts.clear();
            self.extras.images.clear();
            self.selection = None;
        } else if self.parser.screen().alternate_screen() != alternate {
            // La pantalla alternativa empieza vacía cada vez.
            let scrolled = self.parser.callbacks().scrolled;
            self.extras.links.forget(scrolled, true);
            self.extras.images.screen_switched();
            self.selection = None;
        }
        self.extras.images.track_modes(sequence);
    }

    /// Texto escrito con un enlace abierto: se anota dónde cae cada
    /// carácter.
    fn print_linked(&mut self, text: &[u8]) {
        let alternate = self.parser.screen().alternate_screen();
        for chunk in text.utf8_chunks() {
            for ch in chunk.valid().chars() {
                let mut buf = [0u8; 4];
                let encoded = ch.encode_utf8(&mut buf).as_bytes();
                if ch.is_control() {
                    self.parser.process(encoded);
                    continue;
                }
                let before = (self.parser.screen().cursor_position(), self.cell_view().top);
                self.parser.process(encoded);
                let after = (self.parser.screen().cursor_position(), self.cell_view().top);
                if let Some(cell) = cells::written_cell(before.0, before.1, after.0, after.1) {
                    self.extras.links.record(alternate, cell, ch);
                }
            }
            if !chunk.invalid().is_empty() {
                self.parser.process(chunk.invalid());
            }
        }
    }

    /// Una OSC que vt100 no llega a ver.
    fn intercepted_osc(&mut self, payload: &[u8]) {
        match payload.split(|b| *b == b';').next() {
            Some(b"52") => self.server_clipboard(osc::parse_clipboard(payload)),
            Some(b"8") => {
                // Los enlaces sí quedan en la grabación.
                let mut again = b"\x1b]".to_vec();
                again.extend_from_slice(payload);
                again.extend_from_slice(b"\x1b\\");
                self.record_cast(&again);
                match osc::parse_link(payload) {
                    LinkCommand::Open { uri, id } => {
                        let alternate = self.parser.screen().alternate_screen();
                        self.extras.links.open(uri, id, alternate);
                    }
                    LinkCommand::Close | LinkCommand::Rejected => self.extras.links.close(),
                }
            }
            // Imágenes de iTerm2.
            Some(b"1337") => self.iterm_osc(payload),
            _ => {}
        }
    }

    /// El servidor quiere copiar (o leer) el portapapeles.
    fn server_clipboard(&mut self, request: ClipboardRequest) {
        // Una grabación que se reproduce no toca el portapapeles.
        if self.viewer {
            return;
        }
        #[cfg(test)]
        let policy = self.extras.policy.unwrap_or_else(clipboard_policy);
        #[cfg(not(test))]
        let policy = clipboard_policy();
        match request {
            ClipboardRequest::Write(text) => match policy {
                ClipboardPolicy::Allow => {
                    self.extras.info(osc::copied_notice(&text));
                    self.extras.clipboard = Some(text);
                }
                // Si pregunta otra vez antes de contestar, vale la última.
                ClipboardPolicy::Ask => self.extras.asking = Some(text),
                ClipboardPolicy::Deny => {
                    if !std::mem::replace(&mut self.extras.denied_told, true) {
                        self.extras.info(
                            tr(
                                "El servidor ha intentado copiar algo al portapapeles; en los \
                                ajustes no está permitido",
                            )
                            .to_string(),
                        );
                    }
                }
            },
            ClipboardRequest::TooBig => self.notices.push(
                tr(
                    "El servidor ha intentado copiar más de 1 MiB al portapapeles: no se ha \
                    copiado",
                )
                .to_string(),
            ),
            // Leer el portapapeles no se le deja nunca, y lo mal formado se
            // descarta.
            ClipboardRequest::Read | ClipboardRequest::Invalid => {}
        }
    }

    /// Texto para el portapapeles de este equipo, si lo hay: lo que ha
    /// copiado el servidor o lo que el usuario ha pedido copiar desde el
    /// menú o la paleta. La aplicación lo recoge en cada fotograma y lo
    /// pone en el portapapeles (así las pruebas pueden verlo).
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.extras.clipboard.take()
    }

    /// Avisos para la barra de estado que no son errores.
    pub fn take_infos(&mut self) -> Vec<String> {
        std::mem::take(&mut self.extras.infos)
    }

    /// Lo que el servidor quiere copiar, si se está esperando a que el
    /// usuario diga si le deja.
    pub fn clipboard_question(&self) -> Option<&str> {
        self.extras.asking.as_deref()
    }

    /// Contesta a esa pregunta.
    pub fn answer_clipboard(&mut self, allow: bool) {
        if let Some(text) = self.extras.asking.take()
            && allow
        {
            self.extras.info(osc::copied_notice(&text));
            self.extras.clipboard = Some(text);
        }
    }

    /// Borra el historial (botón del menú): lo que hubiera en él se olvida.
    pub(super) fn clear_history(&mut self) {
        if !self.parser.screen().alternate_screen() {
            let lines = self.parser.screen().scrollback_len() as u64;
            self.parser.callbacks_mut().scrolled.main += lines;
        }
        self.parser.screen_mut().clear_scrollback();
        self.generation += 1;
        // Las imágenes que estaban en el historial, también, y lo que
        // hubiera seleccionado en él.
        let scrolled = self.parser.callbacks().scrolled;
        self.extras.images.forget(scrolled);
        self.forget_lost_selection();
    }

    /// La shell marca sus órdenes (OSC 133).
    pub fn shell_marks_known(&self) -> bool {
        self.parser.callbacks().prompts.is_known()
    }

    /// Desplaza el historial hasta el indicador anterior o el siguiente
    /// (el anterior: el más cercano por encima de lo que se ve arriba).
    /// Devuelve si se ha movido.
    pub fn jump_to_prompt(&mut self, older: bool) -> bool {
        if self.parser.screen().alternate_screen() {
            return false;
        }
        let view = self.cell_view();
        let prompts = &self.parser.callbacks().prompts;
        let target = if older {
            prompts.previous(view.view_top(), view.first)
        } else {
            prompts.next(view.view_top())
        };
        let Some(row) = target else {
            return false;
        };
        let offset = view.top.saturating_sub(row) as usize;
        if offset == view.offset {
            return false;
        }
        // (La selección, atada a su texto, se queda.)
        self.parser.screen_mut().set_scrollback(offset);
        true
    }

    /// El atajo de saltar entre indicadores: sin marcas de la shell, se
    /// explica cómo tenerlas.
    pub fn prompt_shortcut(&mut self, older: bool) {
        if self.shell_marks_known() {
            self.jump_to_prompt(older);
        } else {
            self.extras.info(integration_help().to_string());
        }
    }

    /// Códigos con los que terminaron las órdenes que se recuerdan (las que
    /// se sabe), de la más antigua a la última.
    pub fn command_results(&self) -> Vec<i32> {
        self.parser
            .callbacks()
            .prompts
            .between(0, u64::MAX)
            .filter_map(|block| block.result())
            .collect()
    }

    /// La salida de la última orden que ha terminado, si se sabe.
    pub fn last_output(&mut self) -> Option<String> {
        let (from, to) = self.parser.callbacks().prompts.last_output()?;
        Some(self.text_between(from, to))
    }

    /// La salida de la orden a la que pertenece la fila absoluta `row`.
    fn output_at(&mut self, row: u64) -> Option<String> {
        let (from, to) = self
            .parser
            .callbacks()
            .prompts
            .block_at(row)?
            .output_range()?;
        Some(self.text_between(from, to))
    }

    /// Copia al portapapeles la salida de la última orden (o lo explica, si
    /// no se puede). Devuelve si ha copiado algo.
    pub fn copy_last_output(&mut self) -> bool {
        if !self.shell_marks_known() {
            self.extras.info(integration_help().to_string());
            return false;
        }
        match self.last_output() {
            Some(text) => {
                self.copy_output(text);
                true
            }
            None => {
                self.extras
                    .info(tr("Aún no ha terminado ninguna orden en este terminal").to_string());
                false
            }
        }
    }

    fn copy_output(&mut self, text: String) {
        let lines = if text.is_empty() {
            0
        } else {
            text.lines().count()
        };
        self.extras.info(match lines {
            0 => tr("La orden no escribió nada").to_string(),
            1 => tr("Copiada la salida de la orden (1 línea)").to_string(),
            n => trf!("Copiada la salida de la orden ({n} líneas)", n),
        });
        if !text.is_empty() {
            self.extras.clipboard = Some(text);
        }
    }

    /// El texto entre dos posiciones (filas absolutas de la pantalla normal),
    /// con las líneas que no cabían en una fila juntadas. Lo que ya se haya
    /// caído del historial no está.
    pub(super) fn text_between(&mut self, from: Pos, to: Pos) -> String {
        if self.cell_view().alternate {
            return String::new();
        }
        self.read_text(from, to)
    }

    /// El texto entre dos posiciones (filas absolutas de la pantalla en
    /// uso; `to.col` es la columna siguiente a la última), con las líneas
    /// que no cabían en una fila juntadas. Se leen solo esas filas, página a
    /// página. Lo que ya se haya caído del historial no está.
    pub(super) fn read_text(&mut self, from: Pos, to: Pos) -> String {
        let view = self.cell_view();
        if to.row < view.first {
            return String::new();
        }
        let (first, first_col) = if from.row < view.first {
            (view.first, 0)
        } else {
            (from.row, from.col)
        };
        let screen = self.parser.screen_mut();
        let saved = screen.scrollback();
        let mut out = String::new();
        let mut row = first;
        while row <= to.row {
            // Una página del historial con `row` arriba (o la pantalla).
            screen.set_scrollback(view.top.saturating_sub(row) as usize);
            let page_top = view.top - screen.scrollback() as u64;
            let Some(from_visible) = row.checked_sub(page_top).filter(|r| *r < view.rows as u64)
            else {
                break;
            };
            for visible in from_visible as u16..view.rows {
                let absolute = page_top + visible as u64;
                if absolute > to.row {
                    break;
                }
                let start = if absolute == first { first_col } else { 0 };
                let end = if absolute == to.row {
                    to.col
                } else {
                    view.cols
                };
                let mut line = String::new();
                for col in start..end.min(view.cols) {
                    let Some(cell) = screen.cell(visible, col) else {
                        continue;
                    };
                    if cell.is_wide_continuation() {
                        continue;
                    }
                    match cell.contents() {
                        "" => line.push(' '),
                        text => line.push_str(text),
                    }
                }
                let wrapped = screen.row_wrapped(visible) && absolute < to.row;
                if wrapped {
                    out.push_str(&line);
                } else {
                    out.push_str(line.trim_end());
                    out.push('\n');
                }
            }
            row = page_top + view.rows as u64;
        }
        screen.set_scrollback(saved);
        out.trim_end_matches(['\n', ' ']).to_string()
    }

    /// Entradas del menú contextual del terminal: saltar entre indicadores y
    /// copiar salidas.
    pub(super) fn integration_menu(&mut self, ui: &mut egui::Ui) {
        let known = self.shell_marks_known();
        let normal = !self.parser.screen().alternate_screen();
        let help = integration_help();
        ui.separator();
        let jump = |ui: &mut egui::Ui, label: &str, keys: &str| {
            ui.add_enabled(
                known && normal,
                egui::Button::new(label).shortcut_text(keys),
            )
            .on_disabled_hover_text(if known {
                tr("Solo en la pantalla normal, no en la de un programa como vim o less")
            } else {
                help
            })
            .clicked()
        };
        // Con el atajo que tengan asignado.
        let keymap = crate::keymap::current();
        let (previous, next) = (
            keymap.first(crate::keymap::Action::PreviousPrompt),
            keymap.first(crate::keymap::Action::NextPrompt),
        );
        if jump(ui, tr("⬆ Ir al indicador anterior"), &previous) {
            self.jump_to_prompt(true);
            ui.close();
        }
        if jump(ui, tr("⬇ Ir al indicador siguiente"), &next) {
            self.jump_to_prompt(false);
            ui.close();
        }
        // La de la orden sobre la que se ha pulsado, si se sabe.
        let here = self
            .extras
            .menu_row
            .filter(|_| known && normal)
            .and_then(|row| {
                self.parser
                    .callbacks()
                    .prompts
                    .block_at(row)
                    .and_then(|block| block.output_range())
                    .map(|_| row)
            });
        if let Some(row) = here
            && ui.button(tr("Copiar la salida de esta orden")).clicked()
        {
            if let Some(text) = self.output_at(row) {
                self.copy_output(text);
            }
            ui.close();
        }
        let last = known && self.parser.callbacks().prompts.last_output().is_some();
        if ui
            .add_enabled(
                last,
                egui::Button::new(tr("Copiar la salida de la última orden")),
            )
            .on_disabled_hover_text(if known {
                tr("Aún no ha terminado ninguna orden en este terminal")
            } else {
                help
            })
            .clicked()
        {
            self.copy_last_output();
            ui.close();
        }
    }

    /// Marcas del margen: dónde va cada una y con qué código terminó su
    /// orden. `still_there(fila, texto)` dice si esa fila visible sigue
    /// empezando por ese texto (el indicador).
    fn result_marks(&self) -> Vec<(u16, i32)> {
        if !RESULT_MARKS.load(Ordering::Relaxed) {
            return vec![];
        }
        let screen = self.parser.screen();
        let view = self.cell_view();
        if view.alternate {
            return vec![];
        }
        let top = view.view_top();
        self.parser
            .callbacks()
            .prompts
            .between(top, top + view.rows as u64)
            .filter_map(|block| {
                let code = block.result()?;
                let row = view.visible(block.prompt.row)?;
                // Si se ve la fila del indicador, tiene que seguir igual.
                if let Some(input) = block.input
                    && let Some(input_row) = view.visible(input.row)
                {
                    let mut text = String::new();
                    for col in 0..input.col.min(view.cols) {
                        let cell = screen.cell(input_row, col)?;
                        if cell.is_wide_continuation() {
                            continue;
                        }
                        match cell.contents() {
                            "" => text.push(' '),
                            t => text.push_str(t),
                        }
                    }
                    if text.trim_end() != block.prompt_text.trim_end() {
                        return None;
                    }
                }
                Some((row, code))
            })
            .collect()
    }

    /// Pinta en el margen izquierdo una marca por cada orden que se ve y de
    /// la que se sabe cómo terminó: verde si con código 0, roja si no.
    /// Devuelve el código de la que está bajo el puntero, si hay alguna.
    pub(super) fn paint_result_marks(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        origin: Pos2,
        cell_h: f32,
        pointer: Option<Pos2>,
    ) -> Option<i32> {
        let width = 3.0;
        let x = rect.left() + ((origin.x - rect.left() - width) / 2.0).max(0.0);
        let mut hovered = None;
        for (row, code) in self.result_marks() {
            let y = origin.y + row as f32 * cell_h;
            let mark = Rect::from_min_size(
                Pos2::new(x, y + 2.0),
                Vec2::new(width, (cell_h - 4.0).max(2.0)),
            );
            let color = if code == 0 {
                crate::theme::ok_color()
            } else {
                crate::theme::error_color()
            };
            painter.rect_filled(mark, 1.0, color);
            // Al pasar por el margen, a la altura de la marca.
            if let Some(pointer) = pointer
                && pointer.x <= origin.x + 2.0
                && (y..y + cell_h).contains(&pointer.y)
            {
                hovered = Some(code);
            }
        }
        hovered
    }
}

/// Texto emergente de una marca del margen.
pub fn result_text(code: i32) -> String {
    if code == 0 {
        tr("La orden terminó bien (código 0)").to_string()
    } else {
        trf!("La orden terminó con error (código {code})", code)
    }
}

impl TerminalView {
    /// Añade a lo que se ve los enlaces del servidor (OSC 8), por delante de
    /// los reconocidos solos: donde se pisan, vale el del servidor (y su
    /// texto emergente dice adónde lleva de verdad).
    pub(super) fn explicit_links(&self, decor: &mut super::Decor) {
        let view = self.cell_view();
        let screen = self.parser.screen();
        let shown = self.extras.links.shown(&view, |row, col, ch| {
            screen
                .cell(row, col)
                .is_some_and(|cell| cell.contents().starts_with(ch))
        });
        if shown.is_empty() {
            return;
        }
        let overlaps = |spans: &[(u16, u16, u16)]| {
            spans.iter().any(|(row, start, end)| {
                shown
                    .iter()
                    .flat_map(|s| &s.spans)
                    .any(|(r, s, e)| r == row && s < end && start < e)
            })
        };
        decor.links.retain(|link| !overlaps(&link.spans));
        let explicit = shown.iter().map(|s| super::Link {
            url: s.uri.clone(),
            spans: s.spans.clone(),
            explicit: Some(osc::misleading(&s.text, &s.uri)),
        });
        decor.links.splice(0..0, explicit);
    }

    /// Los enlaces con texto propio (OSC 8) que se ven ahora: su dirección y
    /// lo que dice su texto.
    pub fn visible_links(&self) -> Vec<(String, String)> {
        let view = self.cell_view();
        let screen = self.parser.screen();
        self.extras
            .links
            .shown(&view, |row, col, ch| {
                screen
                    .cell(row, col)
                    .is_some_and(|cell| cell.contents().starts_with(ch))
            })
            .into_iter()
            .map(|shown| (shown.uri, shown.text))
            .collect()
    }
}

#[cfg(test)]
mod tests;
