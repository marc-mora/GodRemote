//! Editor de ficheros remotos en una pestaña: el texto con su resaltado y
//! sus números de línea, buscar e ir a una línea, guardar (con la pregunta
//! si el fichero ha cambiado en el servidor) y lo que la aplicación necesita
//! para abrirlo y para no cerrarlo con cambios sin guardar.
//!
//! El texto se edita con el `TextEdit` de egui. Lo que se hace aquí para
//! que aguante ficheros grandes es maquetar cada línea por separado y
//! guardarla: al escribir solo se rehacen las líneas que cambian.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use egui::text::{
    ByteIndex, CCursor, CCursorRange, CharIndex, LayoutJob, LayoutSection, TextFormat, TextWrapping,
};
use egui::{Color32, FontId, Galley, Key, Modifiers, RichText, TextBuffer};

use super::text_highlight::{Carry, Span, Token, highlight_line};
use super::{App, TabKind};
use crate::i18n::tr;
use crate::model::Session;
use crate::remote_edit::{
    self, EditClient, EditCmd, EditEvent, EditSource, Failure, Indent, LineEnding, Stamp, Syntax,
    TextFormat as FileFormat, human_size,
};
use crate::theme::{TermPalette, warn_color};
use crate::trf;

// --- El texto ---------------------------------------------------------------

/// El texto que se edita. Cuenta sus cambios y adapta lo que se teclea al
/// fichero: el tabulador inserta su sangría e Intro conserva la de la línea.
pub struct EditBuffer {
    text: String,
    /// Sube con cada cambio.
    version: u64,
    indent: Indent,
    /// Solo hay ASCII: las posiciones en caracteres y en bytes coinciden (y
    /// no hace falta recorrer el texto para pasar de unas a otras).
    ascii: bool,
    /// Los `\r\n` que lleguen (al pegar) se dejan en `\n`.
    normalize_eol: bool,
}

impl EditBuffer {
    fn new(text: String, indent: Indent, normalize_eol: bool) -> Self {
        Self {
            ascii: text.is_ascii(),
            text,
            version: 0,
            indent,
            normalize_eol,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn byte_of(&self, char_index: usize) -> usize {
        self.byte_index_from_char_index(CharIndex(char_index)).0
    }

    fn char_of(&self, byte_index: usize) -> usize {
        self.char_index_from_byte_index(ByteIndex(byte_index)).0
    }

    /// Sustituye un tramo (en bytes) por otro texto.
    fn replace_range(&mut self, range: Range<usize>, with: &str) {
        self.text.replace_range(range, with);
        self.ascii = self.ascii && with.is_ascii();
        self.version += 1;
    }

    fn line_start(&self, byte: usize) -> usize {
        self.text.as_bytes()[..byte]
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |at| at + 1)
    }
}

impl TextBuffer for EditBuffer {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        &self.text
    }

    fn insert_text(&mut self, text: &str, char_index: CharIndex) -> usize {
        let at = self.byte_of(char_index.0);
        let owned;
        let text = match text {
            "\t" => match self.indent {
                Indent::Tabs => "\t",
                Indent::Spaces(width) => {
                    // Hasta la siguiente parada de tabulación.
                    let width = usize::from(width.max(1));
                    let column = self.text[self.line_start(at)..at].chars().count();
                    owned = " ".repeat(width - column % width);
                    owned.as_str()
                }
            },
            "\n" => {
                // La línea nueva empieza con la sangría de la que se deja.
                let start = self.line_start(at);
                let indent = self.text.as_bytes()[start..at]
                    .iter()
                    .take_while(|b| **b == b' ' || **b == b'\t')
                    .count();
                owned = format!("\n{}", &self.text[start..start + indent]);
                owned.as_str()
            }
            _ if self.normalize_eol && text.contains('\r') => {
                owned = text.replace("\r\n", "\n").replace('\r', "\n");
                owned.as_str()
            }
            _ => text,
        };
        self.text.insert_str(at, text);
        self.ascii = self.ascii && text.is_ascii();
        self.version += 1;
        text.chars().count()
    }

    fn delete_char_range(&mut self, char_range: Range<CharIndex>) {
        let start = self.byte_of(char_range.start.0);
        let end = self.byte_of(char_range.end.0);
        if start < end {
            self.text.drain(start..end);
            self.version += 1;
        }
    }

    fn byte_index_from_char_index(&self, char_index: CharIndex) -> ByteIndex {
        if self.ascii {
            return ByteIndex(char_index.0.min(self.text.len()));
        }
        egui::text_selection::text_cursor_state::byte_index_from_char_index(&self.text, char_index)
    }

    fn char_index_from_byte_index(&self, byte_index: ByteIndex) -> CharIndex {
        if self.ascii {
            return CharIndex(byte_index.0.min(self.text.len()));
        }
        egui::text_selection::text_cursor_state::char_index_from_byte_index(&self.text, byte_index)
    }

    fn clear(&mut self) {
        self.text.clear();
        self.ascii = true;
        self.version += 1;
    }

    fn replace_with(&mut self, text: &str) {
        // (Deshacer y rehacer pasan por aquí.)
        text.clone_into(&mut self.text);
        self.ascii = text.is_ascii();
        self.version += 1;
    }

    fn take(&mut self) -> String {
        self.ascii = true;
        self.version += 1;
        std::mem::take(&mut self.text)
    }

    fn decrease_indentation(&mut self, ccursor: &mut CCursor) {
        let at = self.byte_of(ccursor.index.0);
        let start = self.line_start(at);
        let line = &self.text.as_bytes()[start..];
        let remove = match (line.first(), self.indent) {
            (Some(b'\t'), _) => 1,
            (Some(b' '), indent) => {
                let width = match indent {
                    Indent::Spaces(width) => usize::from(width.max(1)),
                    Indent::Tabs => 4,
                };
                line.iter().take(width).take_while(|b| **b == b' ').count()
            }
            _ => 0,
        };
        if remove == 0 {
            return;
        }
        self.text.drain(start..start + remove);
        self.version += 1;
        // El cursor se queda en su sitio del texto (o al principio de la
        // línea, si estaba dentro de lo que se quita).
        let moved = remove.min(at - start);
        ccursor.index = CharIndex(ccursor.index.0 - moved);
    }

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Self>()
    }
}

// --- Maquetado por líneas ----------------------------------------------------

/// Con qué se pinta el texto: si algo de esto cambia, se rehace entero.
#[derive(Clone, PartialEq)]
struct Style {
    font: FontId,
    row_height: f32,
    /// Color de cada tipo de trozo (véase [`token_index`]).
    colors: [Color32; 6],
    syntax: Syntax,
    pixels_per_point: f32,
}

fn token_index(token: Token) -> usize {
    match token {
        Token::Plain => 0,
        Token::Comment => 1,
        Token::String => 2,
        Token::Number => 3,
        Token::Key => 4,
        Token::Keyword => 5,
    }
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let channel = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(
        channel(a.r(), b.r()),
        channel(a.g(), b.g()),
        channel(a.b(), b.b()),
    )
}

impl Style {
    /// El del tema activo: la letra y los colores del terminal.
    fn current(ui: &egui::Ui, palette: &TermPalette, syntax: Syntax) -> Self {
        use crate::highlight::HlColor;
        let font = FontId::monospace(palette.font_size);
        let pixels_per_point = ui.pixels_per_point();
        let row_height = ui.fonts_mut(|f| f.row_height(&font));
        // A píxeles enteros: las líneas quedan todas a la misma distancia.
        let row_height = (row_height * pixels_per_point).round() / pixels_per_point;
        Self {
            font,
            row_height,
            colors: [
                palette.foreground,
                // Los comentarios, a medio camino del fondo: se leen con
                // cualquier tema.
                mix(palette.foreground, palette.background, 0.45),
                HlColor::Green.resolve(palette),
                HlColor::Magenta.resolve(palette),
                HlColor::Cyan.resolve(palette),
                HlColor::Yellow.resolve(palette),
            ],
            syntax,
            pixels_per_point,
        }
    }

    fn format(&self, token: Token) -> TextFormat {
        TextFormat {
            font_id: self.font.clone(),
            color: self.colors[token_index(token)],
            line_height: Some(self.row_height),
            ..Default::default()
        }
    }
}

struct Line {
    /// Byte en el que empieza.
    start: usize,
    /// Lo que le llegó abierto de la línea anterior al resaltarla.
    carry_in: Carry,
    galley: Arc<Galley>,
}

fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    // A trozos, que comparar de golpe es mucho más rápido que byte a byte.
    const CHUNK: usize = 256;
    let mut at = 0;
    for (x, y) in a.chunks(CHUNK).zip(b.chunks(CHUNK)) {
        if x != y {
            return at + x.iter().zip(y).take_while(|(p, q)| p == q).count();
        }
        at += x.len();
    }
    at.min(a.len()).min(b.len())
}

fn common_suffix(a: &[u8], b: &[u8]) -> usize {
    const CHUNK: usize = 256;
    let mut at = 0;
    for (x, y) in a.rchunks(CHUNK).zip(b.rchunks(CHUNK)) {
        if x != y {
            return at
                + x.iter()
                    .rev()
                    .zip(y.iter().rev())
                    .take_while(|(p, q)| p == q)
                    .count();
        }
        at += x.len();
    }
    at.min(a.len()).min(b.len())
}

/// El texto maquetado, línea a línea. Cada línea guarda su trozo ya
/// resaltado y medido; cuando el texto cambia solo se rehacen las líneas
/// distintas, y el conjunto se vuelve a unir (que es barato).
#[derive(Default)]
pub struct LayoutCache {
    style: Option<Style>,
    lines: Vec<Line>,
    galley: Option<Arc<Galley>>,
    /// La línea vacía, que es siempre la misma.
    empty: Option<Arc<Galley>>,
    /// Líneas rehechas la última vez que cambió algo.
    relaid: usize,
}

impl LayoutCache {
    fn layout_line(
        &mut self,
        ui: &egui::Ui,
        line: &str,
        spans: &[Span],
        style: &Style,
    ) -> Arc<Galley> {
        if line.is_empty()
            && let Some(empty) = &self.empty
        {
            return empty.clone();
        }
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
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        if line.is_empty() {
            self.empty = Some(galley.clone());
        }
        galley
    }

    /// El texto maquetado con `style`. Si no ha cambiado nada, es el mismo
    /// de la última vez.
    fn galley(&mut self, ui: &egui::Ui, text: &str, style: &Style) -> Arc<Galley> {
        if self.style.as_ref() != Some(style) {
            *self = Self {
                style: Some(style.clone()),
                ..Default::default()
            };
        }
        if let Some(galley) = &self.galley
            && galley.job.text == text
        {
            return galley.clone();
        }
        self.update(ui, text, style)
    }

    fn update(&mut self, ui: &egui::Ui, text: &str, style: &Style) -> Arc<Galley> {
        let old = self.galley.take();
        let old_text = old.as_ref().map_or("", |galley| galley.job.text.as_str());
        let old_lines = std::mem::take(&mut self.lines);
        let mut lines: Vec<Line> = Vec::with_capacity(old_lines.len() + 8);

        // Qué líneas de las de antes siguen valiendo: las anteriores a la
        // primera que cambia (`head`) y las que empiezan después del último
        // byte que cambia (`tail`).
        let (head, tail) = if old_lines.is_empty() {
            (0, 0)
        } else {
            let prefix = common_prefix(old_text.as_bytes(), text.as_bytes());
            let suffix = common_suffix(&old_text.as_bytes()[prefix..], &text.as_bytes()[prefix..]);
            let old_end = old_text.len() - suffix;
            (
                old_lines.partition_point(|line| line.start <= prefix) - 1,
                old_lines.partition_point(|line| line.start <= old_end),
            )
        };
        let shift = text.len() as isize - old_text.len() as isize;
        let moved = |start: usize| (start as isize + shift) as usize;
        let mut old_lines = old_lines.into_iter();
        lines.extend(old_lines.by_ref().take(head));
        let first_changed = {
            let mut changed = old_lines.by_ref().take(tail - head);
            let first = changed.next();
            changed.for_each(drop);
            first
        };
        let mut tail_lines = old_lines.peekable();
        let (mut start, mut carry) =
            first_changed.map_or((0, Carry::None), |line| (line.start, line.carry_in));
        // Dónde empieza, en el texto nuevo, lo que no ha cambiado.
        let stop = tail_lines.peek().map(|line| moved(line.start));
        let mut spans = Vec::new();
        let mut relaid = 0;
        let mut redo = |cache: &mut Self, start: usize, end: usize, carry: Carry| {
            let line = &text[start..end];
            spans.clear();
            let out = highlight_line(style.syntax, line, carry, &mut spans);
            relaid += 1;
            let galley = cache.layout_line(ui, line, &spans, style);
            (
                Line {
                    start,
                    carry_in: carry,
                    galley,
                },
                out,
            )
        };

        // Las líneas del tramo que ha cambiado.
        loop {
            let limit = stop.unwrap_or(text.len());
            if stop.is_some() && start >= limit {
                break;
            }
            let end = text.as_bytes()[start..limit]
                .iter()
                .position(|b| *b == b'\n')
                .map_or(limit, |at| start + at);
            let (line, out) = redo(self, start, end, carry);
            lines.push(line);
            carry = out;
            if end >= text.len() {
                break;
            }
            start = end + 1;
        }
        // Las de después valen tal cual, salvo que ahora les llegue abierta
        // (o cerrada) una cadena o un comentario: esas se vuelven a mirar.
        while let Some(line) = tail_lines.next() {
            let start = moved(line.start);
            if line.carry_in == carry {
                lines.push(Line { start, ..line });
                lines.extend(tail_lines.map(|line| Line {
                    start: moved(line.start),
                    ..line
                }));
                break;
            }
            let end = tail_lines
                .peek()
                .map_or(text.len(), |next| moved(next.start) - 1);
            let (line, out) = redo(self, start, end, carry);
            lines.push(line);
            carry = out;
        }

        let galleys: Vec<Arc<Galley>> = lines.iter().map(|line| line.galley.clone()).collect();
        // (De las secciones ya no depende nada: basta con una.)
        let job = LayoutJob {
            text: text.to_owned(),
            sections: vec![LayoutSection {
                leading_space: 0.0,
                byte_range: ByteIndex(0)..ByteIndex(text.len()),
                format: style.format(Token::Plain),
            }],
            wrap: TextWrapping::no_max_width(),
            keep_trailing_whitespace: true,
            ..Default::default()
        };
        let galley = Arc::new(Galley::concat(
            Arc::new(job),
            &galleys,
            style.pixels_per_point,
        ));
        self.lines = lines;
        self.relaid = relaid;
        self.galley = Some(galley.clone());
        galley
    }

    fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Tramo (en bytes, sin el salto) de la línea `index`.
    fn line_range(&self, index: usize, text_len: usize) -> Range<usize> {
        let start = self.lines.get(index).map_or(text_len, |line| line.start);
        let end = self
            .lines
            .get(index + 1)
            .map_or(text_len, |next| next.start - 1);
        start..end.max(start)
    }
}

// --- La vista ---------------------------------------------------------------

/// Estado de la carga.
#[derive(Debug, Clone, PartialEq)]
pub enum EditorState {
    /// Con el último mensaje de progreso.
    Loading(String),
    Ready,
    /// No se pudo cargar.
    Failed(Failure),
}

enum Saving {
    Idle,
    /// Guardado en curso: su número y el texto que se envió.
    Sent {
        id: u64,
        text: String,
    },
    /// El fichero ha cambiado en el servidor: se pregunta qué hacer.
    Conflict {
        remote: Option<Stamp>,
        /// «Cancelar» ya tiene el foco.
        focused: bool,
    },
    /// Falló; el texto sigue en el editor.
    Failed(Failure),
}

#[derive(Default)]
struct Search {
    open: bool,
    query: String,
    replacement: String,
    replace: bool,
    case_sensitive: bool,
    /// Hay que dar el foco al campo de búsqueda.
    focus: bool,
    /// Coincidencias (en bytes) y de qué texto y búsqueda salieron.
    matches: Vec<Range<usize>>,
    computed: Option<(u64, String, bool)>,
    /// La coincidencia en la que se está.
    current: Option<usize>,
}

static NEXT_UID: AtomicU64 = AtomicU64::new(1);

/// Lo que se le pide a la vista desde sus botones (se atiende al terminar
/// de pintar).
enum Action {
    Save,
    Reload,
    Search,
    Goto,
    LocalCopy,
    Retry,
}

pub struct TextEditorView {
    client: EditClient,
    /// La ruta pedida y, una vez cargado, la real.
    path: String,
    /// La ruta tal como se pidió (`~/…`, un enlace…).
    opened_as: String,
    /// Sesión de la que es el fichero.
    session: uuid::Uuid,
    /// «usuario@equipo», para enseñarlo.
    target: String,
    pub state: EditorState,
    buffer: EditBuffer,
    /// El texto tal como está guardado en el servidor.
    saved: String,
    /// Si el texto difiere del guardado, y con qué versión se miró.
    modified: bool,
    compared: u64,
    format: FileFormat,
    stamp: Option<Stamp>,
    syntax: Syntax,
    /// El resaltado lo ha elegido el usuario: una recarga no lo cambia.
    syntax_chosen: bool,
    layout: LayoutCache,
    saving: Saving,
    next_save: u64,
    /// Hora del último guardado.
    saved_at: Option<String>,
    /// Se está volviendo a cargar (con el texto anterior aún a la vista).
    reloading: bool,
    /// Aviso bajo la cabecera y si es un error.
    notice: Option<(String, bool)>,
    search: Search,
    /// Campo de «ir a línea», si está abierto, y si ya tiene el foco.
    goto: Option<(String, bool)>,
    /// Línea y columna del cursor, y selección (en caracteres).
    cursor: (usize, usize),
    selection: Range<usize>,
    /// Tramo (en caracteres) al que hay que llevar el cursor y la vista.
    jump: Option<Range<usize>>,
    want_focus: bool,
    /// El texto acaba de llegar: historial de deshacer nuevo y cursor arriba.
    fresh: bool,
    ask_reload: bool,
    /// Cerrar la pestaña en cuanto termine de guardarse.
    close_when_saved: bool,
    /// La pestaña pide cerrarse.
    pub close_requested: bool,
    /// El usuario ha renunciado a los cambios: no cuentan al cerrar.
    discarded: bool,
    /// Secretos que la aplicación debe guardar en el baúl.
    pub secrets_to_save: Vec<(String, String)>,
    uid: u64,
}

impl TextEditorView {
    /// Crea la vista y pide la carga del fichero.
    pub fn new(client: EditClient, path: String, session: &Session) -> Self {
        let _ = client.cmd.send(EditCmd::Load);
        Self {
            client,
            opened_as: path.clone(),
            path,
            session: session.id,
            target: session.target(),
            state: EditorState::Loading(tr("Conectando…").into()),
            buffer: EditBuffer::new(String::new(), Indent::Spaces(4), true),
            saved: String::new(),
            modified: false,
            compared: 0,
            format: FileFormat {
                bom: false,
                eol: LineEnding::Lf,
            },
            stamp: None,
            syntax: Syntax::Generic,
            syntax_chosen: false,
            layout: LayoutCache::default(),
            saving: Saving::Idle,
            next_save: 1,
            saved_at: None,
            reloading: false,
            notice: None,
            search: Search::default(),
            goto: None,
            cursor: (1, 1),
            selection: 0..0,
            jump: None,
            want_focus: true,
            fresh: false,
            ask_reload: false,
            close_when_saved: false,
            close_requested: false,
            discarded: false,
            secrets_to_save: vec![],
            uid: NEXT_UID.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// Ruta completa del fichero.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Nombre del fichero, sin su carpeta.
    pub fn file_name(&self) -> &str {
        self.path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.path)
    }

    /// El texto, tal como está en el editor.
    pub fn text(&self) -> &str {
        self.buffer.text()
    }

    pub fn format(&self) -> FileFormat {
        self.format
    }

    pub fn syntax(&self) -> Syntax {
        self.syntax
    }

    pub fn indent(&self) -> Indent {
        self.buffer.indent
    }

    /// Es el editor de ese fichero de esa sesión.
    fn is_file(&self, session: uuid::Uuid, path: &str) -> bool {
        self.session == session && (self.path == path || self.opened_as == path)
    }

    /// Hay cambios sin guardar (a los que no se ha renunciado).
    pub fn is_modified(&self) -> bool {
        self.modified && !self.discarded && self.state == EditorState::Ready
    }

    pub fn is_saving(&self) -> bool {
        matches!(self.saving, Saving::Sent { .. })
    }

    /// El último guardado no se pudo hacer (el texto sigue en el editor).
    pub fn save_error(&self) -> Option<&Failure> {
        match &self.saving {
            Saving::Failed(failure) => Some(failure),
            _ => None,
        }
    }

    /// Se está preguntando qué hacer porque el fichero cambió en el servidor.
    pub fn has_conflict(&self) -> bool {
        matches!(self.saving, Saving::Conflict { .. })
    }

    /// Aviso que hay a la vista y si es un error.
    pub fn notice(&self) -> Option<(&str, bool)> {
        self.notice
            .as_ref()
            .map(|(text, is_error)| (text.as_str(), *is_error))
    }

    pub fn request_focus(&mut self) {
        self.want_focus = true;
    }

    /// Color del punto de estado de la pestaña: conectando, listo o sin
    /// conexión (no se pudo cargar o el último guardado perdió la conexión).
    pub fn tab_color(&self, visuals: &egui::Visuals) -> Color32 {
        match &self.state {
            EditorState::Loading(_) => warn_color(),
            EditorState::Failed(_) => visuals.error_fg_color,
            EditorState::Ready if self.save_error().is_some_and(|f| f.connection) => {
                visuals.error_fg_color
            }
            EditorState::Ready => crate::theme::ok_color(),
        }
    }

    /// Icono de la pestaña, con la marca de «modificado».
    pub fn tab_icon(&self) -> &'static str {
        if self.is_modified() {
            "📝 •"
        } else {
            "📝"
        }
    }

    /// Sustituye el texto entero (como si se tecleara).
    pub fn set_text(&mut self, text: &str) {
        self.buffer.replace_with(text);
        self.refresh_modified();
    }

    fn refresh_modified(&mut self) {
        if self.compared != self.buffer.version {
            self.compared = self.buffer.version;
            self.modified = self.buffer.text != self.saved;
            if self.modified {
                self.discarded = false;
            }
        }
    }

    /// Renuncia a los cambios sin guardar: la pestaña se puede cerrar.
    fn discard(&mut self) {
        self.discarded = true;
        self.close_when_saved = false;
    }

    /// Guarda el fichero, si tiene cambios.
    pub fn save(&mut self) {
        // (Mientras se recarga, lo que se escriba se va a sustituir.)
        if self.state != EditorState::Ready || self.is_saving() || self.reloading {
            return;
        }
        self.refresh_modified();
        if !self.modified && !matches!(self.saving, Saving::Failed(_)) {
            self.notice = Some((tr("No hay cambios que guardar").into(), false));
            return;
        }
        self.send_save(false);
    }

    fn send_save(&mut self, overwrite: bool) {
        let id = self.next_save;
        self.next_save += 1;
        let text = self.buffer.text.clone();
        let data = remote_edit::encode(&text, self.format);
        let _ = self.client.cmd.send(EditCmd::Save {
            id,
            data,
            expected: self.stamp,
            overwrite,
        });
        self.saving = Saving::Sent { id, text };
        self.notice = None;
    }

    /// Guarda y, si sale bien, pide cerrar la pestaña.
    fn save_and_close(&mut self) {
        self.close_when_saved = true;
        self.save();
        if !self.is_saving() {
            // No había nada que guardar.
            self.close_when_saved = false;
            self.close_requested = true;
        }
    }

    /// Contesta a la pregunta de «el fichero ha cambiado en el servidor».
    pub fn resolve_conflict(&mut self, choice: ConflictChoice) {
        if !self.has_conflict() {
            return;
        }
        self.saving = Saving::Idle;
        // El teclado vuelve al texto.
        self.want_focus = true;
        match choice {
            ConflictChoice::Overwrite => self.send_save(true),
            ConflictChoice::Reload => self.reload(),
            ConflictChoice::Cancel => {}
        }
    }

    /// Vuelve a leer el fichero del servidor; lo que hubiera sin guardar se
    /// pierde.
    pub fn reload(&mut self) {
        self.reloading = true;
        self.notice = None;
        let _ = self.client.cmd.send(EditCmd::Load);
    }

    fn loaded(&mut self, loaded: remote_edit::Loaded) {
        let first = self.state != EditorState::Ready;
        self.path = loaded.path;
        self.format = loaded.format;
        self.stamp = Some(loaded.stamp);
        if !self.syntax_chosen {
            self.syntax = Syntax::detect(&self.path, &loaded.text);
        }
        let indent = remote_edit::detect_indent(&loaded.text)
            .unwrap_or_else(|| self.syntax.default_indent(&self.path));
        let version = self.buffer.version + 1;
        self.buffer = EditBuffer::new(
            loaded.text.clone(),
            indent,
            self.format.eol != LineEnding::Mixed,
        );
        self.buffer.version = version;
        self.saved = loaded.text;
        self.compared = version;
        self.modified = false;
        self.discarded = false;
        self.state = EditorState::Ready;
        self.saving = Saving::Idle;
        self.search.computed = None;
        self.search.current = None;
        self.fresh = true;
        self.want_focus = true;
        self.cursor = (1, 1);
        self.selection = 0..0;
        if self.reloading {
            self.notice = Some((tr("Recargado del servidor").into(), false));
        } else if first && self.format.eol == LineEnding::Mixed {
            self.notice = Some((
                tr("El fichero mezcla finales de línea LF y CRLF: se conservan como están").into(),
                false,
            ));
        }
        self.reloading = false;
    }

    /// Atiende lo que llega de la tarea de fondo. Se llama en cada
    /// fotograma, también con la pestaña en segundo plano.
    pub fn poll(&mut self) {
        while let Ok(event) = self.client.events.try_recv() {
            match event {
                EditEvent::Status(status) => {
                    if let EditorState::Loading(_) = self.state {
                        self.state = EditorState::Loading(status);
                    }
                }
                EditEvent::Loaded(loaded) => self.loaded(*loaded),
                EditEvent::LoadFailed(failure) => {
                    if self.reloading {
                        self.reloading = false;
                        self.notice = Some((
                            trf!("No se pudo recargar: {error}", error = failure.message),
                            true,
                        ));
                    } else {
                        self.state = EditorState::Failed(failure);
                    }
                }
                EditEvent::Saved {
                    id,
                    stamp,
                    in_place,
                } => {
                    let Saving::Sent { id: sent, text } = &mut self.saving else {
                        continue;
                    };
                    if *sent != id {
                        continue;
                    }
                    self.saved = std::mem::take(text);
                    self.saving = Saving::Idle;
                    self.stamp = Some(stamp);
                    self.compared = self.buffer.version;
                    self.modified = self.buffer.text != self.saved;
                    self.saved_at = Some(chrono::Local::now().format("%H:%M:%S").to_string());
                    self.notice = in_place.map(|why| {
                        (
                            trf!(
                                "Guardado sobrescribiendo el fichero, sin sustituirlo por uno \
                                 nuevo: {why}",
                                why
                            ),
                            false,
                        )
                    });
                    if self.close_when_saved && !self.modified {
                        self.close_requested = true;
                    }
                    self.close_when_saved = false;
                }
                EditEvent::Changed { id, remote } => {
                    if matches!(&self.saving, Saving::Sent { id: sent, .. } if *sent == id) {
                        self.saving = Saving::Conflict {
                            remote,
                            focused: false,
                        };
                        self.close_when_saved = false;
                    }
                }
                EditEvent::SaveFailed { id, failure } => {
                    if matches!(&self.saving, Saving::Sent { id: sent, .. } if *sent == id) {
                        self.saving = Saving::Failed(failure);
                        self.close_when_saved = false;
                    }
                }
                EditEvent::SaveSecrets(secrets) => self.secrets_to_save.extend(secrets),
            }
        }
        self.refresh_modified();
    }

    fn text_id(&self) -> egui::Id {
        egui::Id::unique(("remote_editor_text", self.uid))
    }

    fn search_id(&self) -> egui::Id {
        egui::Id::unique(("remote_editor_search", self.uid))
    }

    // --- Buscar e ir a línea ------------------------------------------------

    fn open_search(&mut self) {
        // Con algo seleccionado en una sola línea, se busca eso.
        if !self.selection.is_empty() {
            let start = self.buffer.byte_of(self.selection.start);
            let end = self.buffer.byte_of(self.selection.end);
            let selected = &self.buffer.text[start..end];
            if selected.len() <= 200 && !selected.contains('\n') {
                self.search.query = selected.to_string();
            }
        }
        self.search.open = true;
        self.search.focus = true;
        self.goto = None;
    }

    fn close_bars(&mut self) {
        // Lo encontrado queda seleccionado en el texto.
        let fresh = self.search.computed.as_ref().map(|(version, ..)| *version)
            == Some(self.buffer.version);
        if self.search.open
            && fresh
            && let Some(found) = self
                .search
                .current
                .and_then(|current| self.search.matches.get(current))
                .cloned()
        {
            let start = self.buffer.char_of(found.start);
            let end = start + self.buffer.text[found].chars().count();
            self.jump = Some(start..end);
        }
        self.search.open = false;
        self.goto = None;
        self.want_focus = true;
    }

    fn refresh_matches(&mut self) {
        let key = (
            self.buffer.version,
            self.search.query.clone(),
            self.search.case_sensitive,
        );
        if self.search.computed.as_ref() == Some(&key) {
            return;
        }
        self.search.matches = remote_edit::find_all(
            &self.buffer.text,
            &self.search.query,
            self.search.case_sensitive,
        );
        self.search.current = None;
        self.search.computed = Some(key);
    }

    /// Va a la coincidencia siguiente (o anterior) a partir del cursor,
    /// dando la vuelta al llegar al final.
    pub fn find(&mut self, forward: bool) {
        self.refresh_matches();
        let matches = &self.search.matches;
        if matches.is_empty() {
            self.search.current = None;
            return;
        }
        let index = match self.search.current {
            Some(current) if forward => (current + 1) % matches.len(),
            Some(current) => (current + matches.len() - 1) % matches.len(),
            None if forward => {
                let from = self.buffer.byte_of(self.selection.start);
                let next = matches.partition_point(|m| m.start < from);
                next % matches.len()
            }
            None => {
                let from = self.buffer.byte_of(self.selection.start);
                let before = matches.partition_point(|m| m.start < from);
                (before + matches.len() - 1) % matches.len()
            }
        };
        self.search.current = Some(index);
        let found = matches[index].clone();
        let start = self.buffer.char_of(found.start);
        let end = start + self.buffer.text[found].chars().count();
        self.jump = Some(start..end);
    }

    /// Sustituye la coincidencia actual y pasa a la siguiente.
    fn replace_current(&mut self) {
        self.refresh_matches();
        let Some(current) = self.search.current else {
            self.find(true);
            return;
        };
        let range = self.search.matches[current].clone();
        let replacement = self.search.replacement.clone();
        let after = range.start + replacement.len();
        self.buffer.replace_range(range, &replacement);
        self.refresh_matches();
        // La siguiente, desde donde acaba lo que se ha puesto.
        let next = self.search.matches.partition_point(|m| m.start < after);
        if self.search.matches.is_empty() {
            let at = self.buffer.char_of(after);
            self.jump = Some(at..at);
        } else {
            let index = next % self.search.matches.len();
            self.search.current = Some(index);
            let found = self.search.matches[index].clone();
            let start = self.buffer.char_of(found.start);
            let end = start + self.buffer.text[found].chars().count();
            self.jump = Some(start..end);
        }
    }

    /// Sustituye todas las coincidencias. Devuelve cuántas.
    fn replace_all(&mut self) -> usize {
        self.refresh_matches();
        let count = self.search.matches.len();
        if count == 0 {
            return 0;
        }
        let mut text = String::with_capacity(self.buffer.text.len());
        let mut from = 0;
        for found in &self.search.matches {
            text.push_str(&self.buffer.text[from..found.start]);
            text.push_str(&self.search.replacement);
            from = found.end;
        }
        text.push_str(&self.buffer.text[from..]);
        self.buffer.replace_with(&text);
        self.refresh_matches();
        count
    }

    /// Lleva el cursor a una línea (desde 1) y, si se da, a una columna.
    pub fn go_to_line(&mut self, line: usize, column: usize) {
        let text = &self.buffer.text;
        let mut start = 0;
        for _ in 1..line.max(1) {
            match text[start..].find('\n') {
                Some(at) => start += at + 1,
                None => break,
            }
        }
        let line_text = text[start..].split('\n').next().unwrap_or("");
        let offset: usize = line_text
            .chars()
            .take(column.saturating_sub(1))
            .map(char::len_utf8)
            .sum();
        let at = self.buffer.char_of(start + offset);
        self.jump = Some(at..at);
        self.want_focus = true;
    }

    // --- Pintado ------------------------------------------------------------

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.poll();
        match &self.state {
            EditorState::Loading(status) => {
                let status = status.clone();
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.spinner();
                    ui.label(status);
                    ui.weak(format!("{} · {}", self.path, self.target));
                });
                return;
            }
            EditorState::Failed(failure) => {
                let failure = failure.clone();
                let mut retry = false;
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.heading(trf!("No se pudo abrir {path}", path = self.path));
                    ui.weak(&self.target);
                    ui.add_space(6.0);
                    ui.colored_label(ui.visuals().error_fg_color, &failure.message);
                    ui.add_space(6.0);
                    if !failure.rejected && ui.button(tr("⟳ Reintentar")).clicked() {
                        retry = true;
                    }
                });
                if retry {
                    self.state = EditorState::Loading(tr("Conectando…").into());
                    let _ = self.client.cmd.send(EditCmd::Load);
                }
                return;
            }
            EditorState::Ready => {}
        }

        let asking = self.has_conflict() || self.ask_reload;
        let mut action = if asking { None } else { self.keys(ui) };
        egui::Panel::top("remote_editor_header").show(ui, |ui| {
            ui.add_space(2.0);
            if let Some(clicked) = self.header(ui) {
                action = Some(clicked);
            }
            ui.add_space(2.0);
        });
        if self.search.open || self.goto.is_some() {
            egui::Panel::top("remote_editor_search").show(ui, |ui| {
                ui.add_space(2.0);
                self.bars(ui);
                ui.add_space(2.0);
            });
        }
        if self.notice.is_some() || self.save_error().is_some() {
            egui::Panel::top("remote_editor_notice").show(ui, |ui| {
                if let Some(clicked) = self.notice_bar(ui) {
                    action = Some(clicked);
                }
            });
        }
        egui::Panel::bottom("remote_editor_status").show(ui, |ui| self.status_bar(ui));
        egui::CentralPanel::no_frame().show(ui, |ui| self.text_area(ui));
        self.dialogs(ui.ctx());

        match action {
            Some(Action::Save | Action::Retry) => {
                self.save();
                // (Tras pulsar un botón, el teclado vuelve al texto.)
                self.want_focus = true;
            }
            Some(Action::Reload) => {
                self.refresh_modified();
                if self.modified {
                    self.ask_reload = true;
                } else {
                    self.reload();
                }
            }
            Some(Action::Search) => self.open_search(),
            Some(Action::Goto) => {
                self.goto = Some((String::new(), false));
                self.search.open = false;
            }
            Some(Action::LocalCopy) => {
                self.local_copy();
                self.want_focus = true;
            }
            None => {}
        }
        self.refresh_modified();
    }

    /// Atajos del editor. Se miran antes de pintar el texto, para que no
    /// lleguen a él.
    fn keys(&mut self, ui: &egui::Ui) -> Option<Action> {
        let mut action = None;
        let search_focused = ui.memory(|m| m.has_focus(self.search_id()));
        // (`consume_key` sin Mayús también acepta la tecla con Mayús: primero
        // se mira la combinación con ella.)
        let (save, search, goto, previous, next, escape) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::S),
                i.consume_key(Modifiers::COMMAND, Key::F),
                i.consume_key(Modifiers::COMMAND, Key::G),
                i.consume_key(Modifiers::SHIFT, Key::F3),
                i.consume_key(Modifiers::NONE, Key::F3),
                (self.search.open || self.goto.is_some())
                    && i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        if save {
            action = Some(Action::Save);
        }
        if search {
            action = Some(Action::Search);
        }
        if goto {
            action = Some(Action::Goto);
        }
        if escape {
            self.close_bars();
        }
        if search_focused {
            // Intro en el campo de búsqueda: siguiente; con Mayús, anterior.
            let (back, forward) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::SHIFT, Key::Enter),
                    i.consume_key(Modifiers::NONE, Key::Enter),
                )
            });
            if back {
                self.find(false);
            } else if forward {
                self.find(true);
            }
        }
        if previous {
            self.find(false);
        } else if next {
            self.find(true);
        }
        action
    }

    fn header(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        let shortcut = |ui: &egui::Ui, key: Key| {
            ui.ctx()
                .format_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, key))
        };
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(tr("Guardar una copia en este equipo…"))
                    .on_hover_text(tr(
                        "Escribe el texto, tal como está ahora, en un fichero de este equipo",
                    ))
                    .clicked()
                {
                    action = Some(Action::LocalCopy);
                }
                if ui
                    .button(tr("Ir a línea…"))
                    .on_hover_text(shortcut(ui, Key::G))
                    .clicked()
                {
                    action = Some(Action::Goto);
                }
                if ui
                    .button(tr("🔍 Buscar"))
                    .on_hover_text(shortcut(ui, Key::F))
                    .clicked()
                {
                    action = Some(Action::Search);
                }
                if ui
                    .add_enabled(
                        !self.reloading && !self.is_saving(),
                        egui::Button::new(tr("⟳ Recargar")),
                    )
                    .on_hover_text(tr("Volver a leer el fichero del servidor"))
                    .clicked()
                {
                    action = Some(Action::Reload);
                }
                if ui
                    .add_enabled(
                        !self.is_saving() && !self.reloading,
                        egui::Button::new(tr("💾 Guardar")),
                    )
                    .on_hover_text(shortcut(ui, Key::S))
                    .clicked()
                {
                    action = Some(Action::Save);
                }
                if self.is_saving() {
                    ui.label(tr("Guardando…"));
                    ui.spinner();
                } else if self.reloading {
                    ui.label(tr("Recargando…"));
                    ui.spinner();
                } else if self.modified {
                    ui.colored_label(warn_color(), tr("Modificado"));
                } else if let Some(time) = &self.saved_at {
                    ui.weak(trf!("Guardado a las {time}", time));
                } else {
                    ui.weak(tr("Sin cambios"));
                }
                // Lo que queda, para la ruta (recortada si no cabe).
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(format!("📝 {}", self.path)).strong())
                            .truncate(),
                    )
                    .on_hover_text(format!("{} · {}", self.path, self.target));
                });
            });
        });
        action
    }

    /// Barra de búsqueda (y de reemplazo) o la de «ir a línea».
    fn bars(&mut self, ui: &mut egui::Ui) {
        if let Some((line, focused)) = &mut self.goto {
            let mut go = None;
            let mut close = false;
            ui.horizontal(|ui| {
                ui.label(tr("Ir a la línea:"));
                let field = ui.add(
                    egui::TextEdit::singleline(line)
                        .desired_width(140.0)
                        .hint_text(tr("línea[:columna]")),
                );
                if !*focused {
                    field.request_focus();
                    *focused = true;
                }
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if enter || ui.button(tr("Ir")).clicked() {
                    let mut parts = line
                        .split([':', ','])
                        .map(|part| part.trim().parse::<usize>());
                    if let Some(Ok(line)) = parts.next() {
                        go = Some((line, parts.next().and_then(Result::ok).unwrap_or(1)));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text(tr("Cerrar")).clicked() {
                        close = true;
                    }
                });
            });
            if let Some((line, column)) = go {
                self.go_to_line(line, column);
                self.goto = None;
            } else if close {
                self.close_bars();
            }
            return;
        }

        self.refresh_matches();
        let mut find = None;
        let mut replace_one = false;
        let mut replace_all = false;
        let mut close = false;
        let id = self.search_id();
        ui.horizontal(|ui| {
            ui.label(tr("Buscar:"));
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.search.query)
                    .id(id)
                    .desired_width(220.0),
            );
            if self.search.focus {
                field.request_focus();
                self.search.focus = false;
            }
            if ui
                .button("⬆")
                .on_hover_text(tr("Anterior (Mayús+Intro)"))
                .clicked()
            {
                find = Some(false);
            }
            if ui
                .button("⬇")
                .on_hover_text(tr("Siguiente (Intro)"))
                .clicked()
            {
                find = Some(true);
            }
            let total = self.search.matches.len();
            let more = total >= remote_edit::MAX_MATCHES;
            let count = match (self.search.query.is_empty(), self.search.current, total) {
                (true, ..) => String::new(),
                (_, _, 0) => tr("Sin coincidencias").to_string(),
                (_, Some(current), _) if more => {
                    trf!("{n} de más de {total}", n = current + 1, total)
                }
                (_, Some(current), _) => trf!("{n} de {total}", n = current + 1, total),
                (_, None, _) if more => trf!("más de {total} coincidencias", total),
                (_, None, 1) => tr("1 coincidencia").to_string(),
                (_, None, _) => trf!("{total} coincidencias", total),
            };
            if total == 0 && !self.search.query.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, count);
            } else {
                ui.weak(count);
            }
            ui.checkbox(&mut self.search.case_sensitive, tr("Mayúsculas"))
                .on_hover_text(tr("Distinguir mayúsculas de minúsculas"));
            ui.checkbox(&mut self.search.replace, tr("Reemplazar"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").on_hover_text(tr("Cerrar")).clicked() {
                    close = true;
                }
            });
        });
        if self.search.replace {
            ui.horizontal(|ui| {
                ui.label(tr("Reemplazar por:"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.search.replacement).desired_width(220.0),
                );
                let any = !self.search.matches.is_empty();
                if ui
                    .add_enabled(any, egui::Button::new(tr("Reemplazar")))
                    .on_hover_text(tr("Sustituye la coincidencia actual y pasa a la siguiente"))
                    .clicked()
                {
                    replace_one = true;
                }
                if ui
                    .add_enabled(any, egui::Button::new(tr("Reemplazar todo")))
                    .clicked()
                {
                    replace_all = true;
                }
            });
        }
        if let Some(forward) = find {
            self.find(forward);
        }
        if replace_one {
            self.replace_current();
        }
        if replace_all {
            let count = self.replace_all();
            self.notice = Some((
                match count {
                    1 => tr("1 coincidencia reemplazada").to_string(),
                    n => trf!("{n} coincidencias reemplazadas", n),
                },
                false,
            ));
        }
        if close {
            self.close_bars();
        }
    }

    fn notice_bar(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        let mut dismiss = false;
        if let Saving::Failed(failure) = &self.saving {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    trf!("No se pudo guardar: {error}", error = failure.message),
                );
                if failure.connection {
                    ui.label(tr(
                        "El texto sigue aquí: se puede reintentar (se volverá a conectar) o \
                         guardar una copia en este equipo.",
                    ));
                }
                if ui.button(tr("⟳ Reintentar")).clicked() {
                    action = Some(Action::Retry);
                }
                if ui.button(tr("Guardar una copia en este equipo…")).clicked() {
                    action = Some(Action::LocalCopy);
                }
            });
        }
        if let Some((text, is_error)) = &self.notice {
            ui.horizontal_wrapped(|ui| {
                let color = if *is_error {
                    ui.visuals().error_fg_color
                } else {
                    ui.visuals().weak_text_color()
                };
                ui.colored_label(color, text);
                if ui.small_button("×").clicked() {
                    dismiss = true;
                }
            });
        }
        if dismiss {
            self.notice = None;
        }
        action
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (line, column) = self.cursor;
            ui.label(trf!("Lín. {line}, col. {column}", line, column));
            ui.separator();
            let lines = self.layout.line_count().max(1);
            ui.weak(match lines {
                1 => tr("1 línea").to_string(),
                n => trf!("{n} líneas", n),
            });
            // Lo que ocupará guardado: con su BOM y sus `\r`.
            let mut size = self.buffer.text.len();
            if self.format.bom {
                size += 3;
            }
            if self.format.eol == LineEnding::Crlf {
                size += lines - 1;
            }
            ui.weak(human_size(size as u64));
            ui.separator();
            ui.weak(if self.format.bom {
                tr("UTF-8 con BOM")
            } else {
                "UTF-8"
            });
            let eol = ui.weak(self.format.eol.label());
            if self.format.eol == LineEnding::Mixed {
                eol.on_hover_text(tr(
                    "Los finales de línea se conservan como están; las líneas nuevas llevan LF",
                ));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let before = self.syntax;
                egui::ComboBox::from_id_salt("remote_editor_syntax")
                    .selected_text(tr(self.syntax.label()))
                    .show_ui(ui, |ui| {
                        for syntax in Syntax::ALL {
                            ui.selectable_value(&mut self.syntax, syntax, tr(syntax.label()));
                        }
                    });
                if self.syntax != before {
                    self.syntax_chosen = true;
                }
                ui.weak(tr("Resaltado:"));
                egui::ComboBox::from_id_salt("remote_editor_indent")
                    .selected_text(self.buffer.indent.label())
                    .show_ui(ui, |ui| {
                        for indent in [
                            Indent::Tabs,
                            Indent::Spaces(2),
                            Indent::Spaces(4),
                            Indent::Spaces(8),
                        ] {
                            ui.selectable_value(&mut self.buffer.indent, indent, indent.label());
                        }
                    })
                    .response
                    .on_hover_text(tr("Lo que inserta la tecla Tab"));
                ui.weak(tr("Sangría:"));
            });
        });
    }

    fn text_area(&mut self, ui: &mut egui::Ui) {
        let palette = crate::theme::terminal_palette();
        let style = Style::current(ui, &palette, self.syntax);
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0.0, palette.background);

        // Los números de línea, en una franja fija a la izquierda.
        let galley = self.layout.galley(ui, &self.buffer.text, &style);
        let digits = self.layout.line_count().max(1).to_string().len().max(3);
        let char_width = ui.fonts_mut(|f| f.glyph_width(&style.font, '0'));
        let gutter_width = ((digits as f32 + 1.5) * char_width).ceil();
        let mut gutter = area;
        gutter.max.x = (area.min.x + gutter_width).min(area.max.x);
        let mut text_rect = area;
        text_rect.min.x = gutter.max.x;

        let id = self.text_id();
        if self.fresh {
            // Texto nuevo: sin historial de deshacer anterior (que, además,
            // guarda copias enteras: con un fichero grande, pocas) y con el
            // cursor al principio.
            self.fresh = false;
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let copies = (32 * 1024 * 1024 / self.buffer.text.len().max(1)).clamp(10, 100);
            state.set_undoer(egui::util::undoer::Undoer::with_settings(
                egui::util::undoer::Settings {
                    max_undos: copies,
                    ..Default::default()
                },
            ));
            state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(0))));
            state.store(ui.ctx(), id);
        }
        let jump = self.jump.take();
        if let Some(range) = &jump {
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            // El cursor, al final de lo seleccionado.
            state.cursor.set_char_range(Some(CCursorRange::two(
                CCursor::new(range.start),
                CCursor::new(range.end),
            )));
            state.store(ui.ctx(), id);
        }
        if self.search.open {
            self.refresh_matches();
        }

        let margin = egui::Margin::symmetric(4, 2);
        let content_width = galley.size().x + f32::from(margin.left + margin.right) + char_width;
        let row_height = style.row_height;
        let want_focus = std::mem::take(&mut self.want_focus);
        let output = ui.scope_builder(egui::UiBuilder::new().max_rect(text_rect), |ui| {
            egui::ScrollArea::both()
                // (Cada editor, con su desplazamiento.)
                .id_salt(("remote_editor_scroll", self.uid))
                .auto_shrink([false, false])
                .show_viewport(ui, |ui, viewport| {
                    // Hueco, bajo el texto, para marcar lo que se busca.
                    let marks = ui.painter().add(egui::Shape::Noop);
                    let width = content_width.max(viewport.width());
                    let layout = &mut self.layout;
                    let mut layouter = |ui: &egui::Ui, text: &dyn TextBuffer, _wrap: f32| {
                        layout.galley(ui, text.as_str(), &style)
                    };
                    let output = egui::TextEdit::multiline(&mut self.buffer)
                        .id(id)
                        .font(style.font.clone())
                        .text_color(palette.foreground)
                        .frame(egui::Frame::NONE.inner_margin(margin))
                        .desired_width(width)
                        .min_size(egui::vec2(width, viewport.height()))
                        .cursor_at_end(false)
                        .event_filter(egui::EventFilter {
                            tab: true,
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            escape: true,
                        })
                        .layouter(&mut layouter)
                        .show(ui);
                    // El foco se da después de pintar el texto, para que no
                    // le llegue la tecla con la que se pidió (Intro en «ir a
                    // línea»). Pero egui deshace la selección de un texto sin
                    // foco: se vuelve a poner, y en el fotograma siguiente,
                    // ya con el foco, se queda.
                    if want_focus {
                        output.response.request_focus();
                        if let Some(range) = &jump {
                            let mut state = output.state.clone();
                            state.cursor.set_char_range(Some(CCursorRange::two(
                                CCursor::new(range.start),
                                CCursor::new(range.end),
                            )));
                            state.store(ui.ctx(), id);
                        }
                    }
                    let origin = output.galley_pos.to_vec2();
                    if let Some(range) = &jump {
                        // A la vista, con algo de margen alrededor.
                        let from = output.galley.pos_from_cursor(CCursor::new(range.start));
                        let to = output.galley.pos_from_cursor(CCursor::new(range.end));
                        let target = from
                            .union(to)
                            .translate(origin)
                            .expand2(egui::vec2(8.0 * char_width, 3.0 * row_height));
                        // De golpe: recorrer miles de líneas con animación marea.
                        ui.scroll_to_rect_animation(
                            target,
                            Some(egui::Align::Center),
                            egui::style::ScrollAnimation::none(),
                        );
                    }
                    (output, marks)
                })
                .inner
        });
        let (edit, marks) = output.inner;
        let galley = edit.galley.clone();
        let origin = edit.galley_pos.to_vec2();

        // Dónde está el cursor. (Sin el foco en el texto —se está en la
        // barra de búsqueda— el editor no lo dice: vale adonde se le llevó.)
        let cursor_range = edit.cursor_range.or_else(|| {
            let range = jump.as_ref()?;
            Some(CCursorRange::two(
                CCursor::new(range.start),
                CCursor::new(range.end),
            ))
        });
        if let Some(range) = cursor_range {
            let sorted = range.as_sorted_char_range();
            self.selection = sorted.start.0..sorted.end.0;
            let at = galley.layout_from_cursor(range.primary);
            self.cursor = (at.row + 1, at.column.0 + 1);
        }

        // Líneas a la vista.
        let visible = text_rect.intersect(ui.clip_rect());
        let rows = galley.rows.len();
        let first = (((visible.top() - origin.y) / row_height).floor().max(0.0) as usize).min(rows);
        let last = ((((visible.bottom() - origin.y) / row_height).ceil().max(0.0)) as usize)
            .min(rows)
            .max(first);

        // Lo que se busca, marcado bajo el texto.
        if self.search.open && !self.search.matches.is_empty() {
            let text = &self.buffer.text;
            let weak = mix(palette.background, warn_color(), 0.35);
            let strong = mix(palette.background, warn_color(), 0.75);
            let mut shapes = vec![];
            for row_index in first..last {
                let line = self.layout.line_range(row_index, text.len());
                let row = &galley.rows[row_index];
                let from = self.search.matches.partition_point(|m| m.end <= line.start);
                for (index, found) in self.search.matches.iter().enumerate().skip(from) {
                    if found.start >= line.end {
                        break;
                    }
                    let start = found.start.max(line.start);
                    let end = found.end.min(line.end);
                    let column = text[line.start..start].chars().count();
                    let length = text[start..end].chars().count();
                    let left = row.x_offset(CharIndex(column));
                    let right = row.x_offset(CharIndex(column + length));
                    let rect = egui::Rect::from_min_max(
                        egui::pos2(row.pos.x + left, row.pos.y),
                        egui::pos2(row.pos.x + right, row.pos.y + row.height()),
                    )
                    .translate(origin);
                    let color = if self.search.current == Some(index) {
                        strong
                    } else {
                        weak
                    };
                    shapes.push(egui::Shape::rect_filled(rect, 2.0, color));
                }
            }
            ui.painter()
                .with_clip_rect(visible)
                .set(marks, egui::Shape::Vec(shapes));
        }

        // Números de línea.
        let painter = ui.painter_at(gutter);
        painter.rect_filled(
            gutter,
            0.0,
            mix(palette.background, palette.foreground, 0.06),
        );
        let dim = mix(palette.foreground, palette.background, 0.55);
        for row_index in first..last {
            let row = &galley.rows[row_index];
            let current = row_index + 1 == self.cursor.0;
            painter.text(
                egui::pos2(
                    gutter.max.x - 0.75 * char_width,
                    origin.y + row.pos.y + row.height() / 2.0,
                ),
                egui::Align2::RIGHT_CENTER,
                row_index + 1,
                style.font.clone(),
                if current { palette.foreground } else { dim },
            );
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Saving::Conflict { remote, focused } = &mut self.saving {
            let mut choice = None;
            let loaded = self.stamp;
            let describe = |stamp: &Stamp| match stamp.mtime {
                Some(time) => trf!(
                    "{size}, del {date}",
                    size = human_size(stamp.size),
                    date = super::util::format_time(i64::from(time))
                ),
                None => human_size(stamp.size),
            };
            egui::Modal::new(egui::Id::unique(("remote_editor_conflict", self.uid))).show(
                ctx,
                |ui| {
                    ui.set_width(460.0);
                    ui.heading(tr("El fichero ha cambiado en el servidor"));
                    ui.label(&self.path);
                    ui.add_space(4.0);
                    match remote {
                        Some(now) => {
                            ui.label(tr(
                                "Ya no es el que se cargó: alguien lo ha modificado mientras lo \
                             editabas.",
                            ));
                            ui.weak(trf!("Ahora: {now}", now = describe(now)));
                            if let Some(loaded) = &loaded {
                                ui.weak(trf!("Al cargarlo: {then}", then = describe(loaded)));
                            }
                        }
                        None => {
                            ui.label(tr(
                                "Ya no existe: lo han borrado o le han cambiado el nombre.",
                            ));
                        }
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui
                            .button(tr("Sobrescribir"))
                            .on_hover_text(tr(
                                "Guardar mi texto encima de lo que hay en el servidor",
                            ))
                            .clicked()
                        {
                            choice = Some(ConflictChoice::Overwrite);
                        }
                        if ui
                            .button(tr("Recargar"))
                            .on_hover_text(tr(
                                "Cargar lo que hay en el servidor; mis cambios se pierden",
                            ))
                            .clicked()
                        {
                            choice = Some(ConflictChoice::Reload);
                        }
                        let cancel = ui.button(tr("Cancelar"));
                        if !*focused {
                            cancel.request_focus();
                            *focused = true;
                        }
                        if cancel.clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            choice = Some(ConflictChoice::Cancel);
                        }
                    });
                },
            );
            if let Some(choice) = choice {
                self.resolve_conflict(choice);
            }
        }
        if self.ask_reload {
            let mut decision = None;
            egui::Modal::new(egui::Id::unique(("remote_editor_reload", self.uid))).show(
                ctx,
                |ui| {
                    ui.set_width(400.0);
                    ui.heading(trf!("¿Recargar «{name}»?", name = self.file_name()));
                    ui.label(tr(
                        "Se volverá a leer del servidor y se perderán los cambios que no has \
                     guardado.",
                    ));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(tr("Recargar")).clicked() {
                            decision = Some(true);
                        }
                        if ui.button(tr("Cancelar")).clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            decision = Some(false);
                        }
                    });
                },
            );
            if let Some(reload) = decision {
                self.ask_reload = false;
                if reload {
                    self.reload();
                } else {
                    self.want_focus = true;
                }
            }
        }
    }

    /// Pregunta dónde y guarda una copia del texto en este equipo.
    fn local_copy(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title(tr("Guardar una copia en este equipo"))
            .set_file_name(self.file_name())
            .save_file()
        else {
            return;
        };
        self.save_copy_to(&path);
    }

    /// Guarda una copia del texto (con su formato de origen) en un fichero
    /// de este equipo.
    pub fn save_copy_to(&mut self, path: &std::path::Path) {
        let data = remote_edit::encode(&self.buffer.text, self.format);
        self.notice = Some(match remote_edit::save_local_copy(path, &data) {
            Ok(()) => (
                trf!("Copia guardada en {path}", path = path.display()),
                false,
            ),
            Err(e) => (
                trf!(
                    "No se pudo guardar la copia en {path}: {error}",
                    path = path.display(),
                    error = e
                ),
                true,
            ),
        });
    }
}

/// Respuesta a «el fichero ha cambiado en el servidor».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    /// Guardar encima de lo que haya.
    Overwrite,
    /// Cargar lo del servidor, perdiendo lo local.
    Reload,
    Cancel,
}

// --- Enganches con la aplicación ---------------------------------------------

/// Pregunta de «¿qué fichero?» de la orden de la paleta.
struct PathPrompt {
    /// Pestaña de la que sale la conexión.
    origin: u64,
    target: String,
    path: String,
}

/// Pestañas que se quieren cerrar (o la aplicación entera) con ficheros sin
/// guardar: se pregunta qué hacer con ellos.
struct UnsavedClose {
    /// Todas las pestañas que se pidió cerrar.
    ids: Vec<u64>,
    /// Las que tienen cambios, con su título.
    unsaved: Vec<(u64, String)>,
    /// Se estaba cerrando la aplicación.
    quit: bool,
    focused: bool,
}

/// Lo que la aplicación guarda para los editores de ficheros remotos.
#[derive(Default)]
pub(super) struct EditorUi {
    prompt: Option<PathPrompt>,
    closing: Option<UnsavedClose>,
    /// Se está saliendo: cuando terminen de guardarse los ficheros, se
    /// vuelve a pedir el cierre de la ventana.
    quit_after_save: bool,
}

impl EditorUi {
    /// Hay una pregunta suya en pantalla.
    pub(super) fn asking(&self) -> bool {
        self.prompt.is_some() || self.closing.is_some()
    }
}

impl App {
    fn unsaved_among(&self, ids: Option<&[u64]>) -> Vec<(u64, String)> {
        self.tabs
            .iter()
            .filter(|tab| ids.is_none_or(|ids| ids.contains(&tab.id)))
            .filter(|tab| matches!(&tab.kind, TabKind::Editor(view) if view.is_modified()))
            .map(|tab| (tab.id, tab.title.clone()))
            .collect()
    }

    /// La pestaña activa da una conexión con la que editar un fichero: es
    /// un terminal SSH o un explorador SFTP.
    pub(super) fn can_edit_remote(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|tab| {
            let ssh = tab.session.as_ref().is_some_and(|s| s.protocol.is_ssh());
            match &tab.kind {
                TabKind::Terminal(_) => ssh,
                // (Una pestaña FTP no tiene SSH debajo.)
                TabKind::Sftp(view) => tab.session.is_some() && view.features().ssh,
                _ => false,
            }
        })
    }

    /// Orden «Editar un fichero remoto…»: pregunta la ruta.
    pub(super) fn ask_remote_file(&mut self) {
        if !self.can_edit_remote() {
            return;
        }
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        // Se propone la carpeta en la que está el terminal, si se sabe.
        let folder = match &tab.kind {
            TabKind::Terminal(term) => term.working_dir(),
            _ => None,
        };
        let path = match folder {
            Some(dir) if dir.ends_with('/') => dir,
            Some(dir) => format!("{dir}/"),
            None => String::new(),
        };
        self.editors.prompt = Some(PathPrompt {
            origin: tab.id,
            target: tab.session.as_ref().map(|s| s.target()).unwrap_or_default(),
            path,
        });
    }

    /// Abre `path` del equipo de la pestaña `origin` en una pestaña de
    /// editor, sobre la conexión de esa pestaña si se puede.
    pub(super) fn open_remote_editor(&mut self, origin: u64, path: String) {
        let path = path.trim().to_string();
        let Some(tab) = self.tabs.iter().find(|tab| tab.id == origin) else {
            return;
        };
        let Some(session) = tab.session.clone() else {
            return;
        };
        if path.is_empty() || path.ends_with('/') {
            return self.notify(tr("Escribe la ruta de un fichero"), true);
        }
        // Si ya está abierto, se enseña su pestaña.
        if let Some(index) = self.tabs.iter().position(
            |tab| matches!(&tab.kind, TabKind::Editor(view) if view.is_file(session.id, &path)),
        ) {
            self.active = index;
            self.focus_active_terminal();
            return;
        }
        let mut source = EditSource {
            endpoint: self.endpoint_for(&session).ok().map(Box::new),
            ..Default::default()
        };
        match &tab.kind {
            TabKind::Terminal(term) => source.shared = term.ssh.clone(),
            TabKind::Sftp(view) => source.pending = view.share_connection(),
            _ => {}
        }
        let client = remote_edit::spawn(
            self.rt.handle(),
            path.clone(),
            source,
            self.prompter.clone(),
        );
        let view = TextEditorView::new(client, path, &session);
        let title = format!("{} · {}", view.file_name(), session.display_name());
        self.push_tab(title, Some(session), TabKind::Editor(Box::new(view)));
    }

    /// Si entre las pestañas que se van a cerrar hay ficheros sin guardar,
    /// pregunta qué hacer con ellos y devuelve `true`: el cierre espera.
    pub(super) fn unsaved_guard(&mut self, indices: &[usize]) -> bool {
        let ids: Vec<u64> = indices
            .iter()
            .filter_map(|index| self.tabs.get(*index))
            .map(|tab| tab.id)
            .collect();
        let unsaved = self.unsaved_among(Some(&ids));
        if unsaved.is_empty() {
            return false;
        }
        self.editors.closing = Some(UnsavedClose {
            ids,
            unsaved,
            quit: false,
            focused: false,
        });
        true
    }

    /// Al cerrar la ventana con ficheros sin guardar, lo impide y pregunta.
    /// Devuelve `true` si se ha hecho cargo de la petición de cierre.
    pub(super) fn unsaved_quit_guard(&mut self, ctx: &egui::Context) -> bool {
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit_confirmed {
            let unsaved = self.unsaved_among(None);
            if !unsaved.is_empty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.editors.quit_after_save = false;
                // (Si se estaba preguntando por cerrar unas pestañas, la
                // pregunta pasa a ser la de salir, con todos los ficheros.)
                if !self.editors.closing.as_ref().is_some_and(|c| c.quit) {
                    self.editors.closing = Some(UnsavedClose {
                        ids: vec![],
                        unsaved,
                        quit: true,
                        focused: false,
                    });
                }
                return true;
            }
        }
        if self.editors.quit_after_save {
            let editors = || {
                self.tabs.iter().filter_map(|tab| match &tab.kind {
                    TabKind::Editor(view) => Some(view),
                    _ => None,
                })
            };
            if editors().any(|view| view.is_saving()) {
                // Aún se está guardando.
            } else {
                self.editors.quit_after_save = false;
                // Si algo no se pudo guardar, la aplicación sigue abierta
                // con el aviso de ese fichero a la vista.
                if !editors().any(|view| view.is_modified()) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        false
    }

    /// Preguntas de los editores y cierre de los que lo han pedido. Se
    /// llama en cada fotograma.
    pub(super) fn editor_dialogs_ui(&mut self, ctx: &egui::Context) {
        // Pestañas que se guardaron para cerrarse.
        let mut done = vec![];
        for tab in &mut self.tabs {
            if let TabKind::Editor(view) = &mut tab.kind
                && std::mem::take(&mut view.close_requested)
            {
                done.push(tab.id);
            }
        }
        if !done.is_empty() {
            self.close_tabs(&done);
        }
        self.path_prompt_ui(ctx);
        self.unsaved_close_ui(ctx);
    }

    fn path_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(prompt) = &mut self.editors.prompt else {
            return;
        };
        let mut decision = None;
        egui::Modal::new(egui::Id::unique("remote_editor_path")).show(ctx, |ui| {
            ui.set_width(480.0);
            ui.heading(tr("Editar un fichero remoto"));
            ui.weak(&prompt.target);
            ui.add_space(4.0);
            let field = ui.add(
                egui::TextEdit::singleline(&mut prompt.path)
                    .desired_width(f32::INFINITY)
                    .hint_text("/etc/nginx/nginx.conf"),
            );
            ui.weak(tr(
                "Ruta completa del fichero, o relativa a la carpeta personal (~/…).",
            ));
            ui.add_space(8.0);
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let (open, cancel) = ui
                .horizontal(|ui| (ui.button(tr("Abrir")), ui.button(tr("Cancelar"))))
                .inner;
            if open.clicked() || enter {
                decision = Some(true);
            }
            if cancel.clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                decision = Some(false);
            }
            // El teclado, al campo: la pestaña de la que se viene (un
            // terminal, al cerrarse la paleta) puede quitárselo al pintarse.
            // Se le devuelve mientras no lo tenga algo de esta ventana.
            let focused = ui.memory(|m| m.focused());
            if ![field.id, open.id, cancel.id].map(Some).contains(&focused) {
                field.request_focus();
                ui.ctx().request_repaint();
            }
        });
        match decision {
            Some(true) => {
                if let Some(prompt) = self.editors.prompt.take() {
                    self.open_remote_editor(prompt.origin, prompt.path);
                }
            }
            Some(false) => {
                self.editors.prompt = None;
                self.focus_active_terminal();
            }
            None => {}
        }
    }

    fn unsaved_close_ui(&mut self, ctx: &egui::Context) {
        let Some(closing) = &mut self.editors.closing else {
            return;
        };
        // (Lo que entretanto se haya guardado ya no cuenta.)
        let mut decision = None;
        egui::Modal::new(egui::Id::unique("remote_editor_unsaved")).show(ctx, |ui| {
            ui.set_width(440.0);
            match closing.unsaved.as_slice() {
                [(_, title)] => {
                    ui.heading(trf!("«{title}» tiene cambios sin guardar", title));
                    ui.label(tr("Si no los guardas, se perderán."));
                }
                unsaved => {
                    ui.heading(trf!(
                        "Hay {n} ficheros con cambios sin guardar",
                        n = unsaved.len()
                    ));
                    for (_, title) in unsaved.iter().take(8) {
                        ui.label(format!("  • {title}"));
                    }
                    if unsaved.len() > 8 {
                        ui.weak(trf!("  … y {n} más", n = unsaved.len() - 8));
                    }
                    ui.label(tr("Si no los guardas, se perderán."));
                }
            }
            ui.add_space(8.0);
            let many = closing.unsaved.len() > 1;
            ui.horizontal(|ui| {
                let save = ui.button(if many {
                    tr("Guardar todos")
                } else {
                    tr("Guardar")
                });
                if !closing.focused {
                    save.request_focus();
                    closing.focused = true;
                }
                if save.clicked() {
                    decision = Some(Some(true));
                }
                if ui
                    .button(if many {
                        tr("Descartar todos")
                    } else {
                        tr("Descartar")
                    })
                    .on_hover_text(tr("Cerrar sin guardar"))
                    .clicked()
                {
                    decision = Some(Some(false));
                }
                if ui.button(tr("Cancelar")).clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    decision = Some(None);
                }
            });
        });
        let Some(decision) = decision else {
            return;
        };
        let Some(closing) = self.editors.closing.take() else {
            return;
        };
        let Some(save) = decision else {
            self.focus_active_terminal();
            return;
        };
        for tab in &mut self.tabs {
            let TabKind::Editor(view) = &mut tab.kind else {
                continue;
            };
            if !closing.unsaved.iter().any(|(id, _)| *id == tab.id) {
                continue;
            }
            match (save, closing.quit) {
                (true, true) => view.save(),
                (true, false) => view.save_and_close(),
                (false, _) => view.discard(),
            }
        }
        if closing.quit {
            if save {
                // Se sale cuando acaben de guardarse.
                self.editors.quit_after_save = true;
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        // El resto de las pestañas pedidas se cierra ya (con su propia
        // pregunta si tienen sesiones vivas); las que se están guardando
        // se cerrarán al terminar.
        let rest: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| closing.ids.contains(&tab.id))
            .filter(|(_, tab)| !save || !closing.unsaved.iter().any(|(id, _)| *id == tab.id))
            .map(|(index, _)| index)
            .collect();
        self.request_close(&rest);
        self.focus_active_terminal();
    }
}

#[cfg(test)]
mod tests;
