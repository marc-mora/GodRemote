//! Las notas de un equipo a la vista, sin abrir su ficha: el principio al
//! pasar el ratón por él en el árbol, y enteras tras un icono en la cabecera
//! de su pestaña y en la ventana de «Ver notas». (Esa ventana es la forma de
//! leer las de los equipos que no se editan: los de una carpeta compartida o
//! de inventario.)
//!
//! Son siempre las del árbol, no las que tuviera el equipo al abrir su
//! pestaña: si se cambian, se leen ya las nuevas. Las deja a mano
//! [`super::tree_look_view`].
//!
//! Hay quien apunta contraseñas en ellas, así que el modo presentación no
//! las tapa: no se enseñan en ningún sitio, tampoco en la ficha mientras no
//! se pida. Solo se dice que las hay. (Copiarlas sí se puede: véase
//! [`crate::mask`].)

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{
    Align, Key, Label, Layout, Modifiers, Popup, RectAlign, RichText, ScrollArea, TextStyle, Ui,
    UiBuilder, vec2,
};
use uuid::Uuid;

use super::{App, TreeAction, tree_look_view};
use crate::i18n::tr;
use crate::mask;
use crate::model::{Node, Session, Tree};
use crate::trf;

/// El icono de las notas en la cabecera de una pestaña.
const ICON: &str = "📃";

/// Lo que se enseña de unas notas al pasar el ratón por su equipo: estas
/// filas, de estos caracteres como mucho.
const EXCERPT_ROWS: usize = 2;
const EXCERPT_COLUMNS: usize = 60;

/// Ancho del desplegable de una pestaña y alto máximo de su texto; las
/// notas más largas se desplazan.
const POPUP_WIDTH: f32 = 380.0;
const POPUP_HEIGHT: f32 = 300.0;
/// Lo que sigue abierto un desplegable que se abrió solo cuando el ratón
/// sale de él: lo justo para pasar del icono al texto.
const GRACE: f64 = 0.3;

// ----------------------------------------------------------------------
// Las notas
// ----------------------------------------------------------------------

/// Las notas de un equipo sin las líneas vacías de los extremos; `None` si
/// no dicen nada.
fn written(session: &Session) -> Option<&str> {
    let notes = session.notes.trim_end();
    // (La sangría de la primera línea se conserva: puede ser una lista.)
    let blank = notes.len() - notes.trim_start().len();
    let start = notes[..blank].rfind('\n').map_or(0, |at| at + 1);
    (!notes.is_empty()).then(|| &notes[start..])
}

/// Las de todos los equipos del árbol que las tienen.
pub(super) fn of_tree(tree: &Tree) -> HashMap<Uuid, Arc<str>> {
    fn go(nodes: &[Node], out: &mut HashMap<Uuid, Arc<str>>) {
        for node in nodes {
            match node {
                Node::Folder(folder) => go(&folder.children, out),
                Node::Session(session) => {
                    out.extend(written(session).map(|notes| (session.id, notes.into())));
                }
            }
        }
    }
    let mut out = HashMap::new();
    go(&tree.nodes, &mut out);
    out
}

/// El principio de unas notas, para donde solo hay sitio para un par de
/// filas: se respetan sus saltos de línea, no se gastan filas en las vacías
/// y lo que no cabe se corta entre palabras y acaba en «…». `None` si no
/// dicen nada. Solo recorre lo que enseña: las notas pueden ser muy largas.
fn excerpt(notes: &str) -> Option<String> {
    let mut out = String::new();
    let (mut rows, mut width) = (0, 0);
    for line in notes.lines() {
        for (n, word) in line.split_whitespace().enumerate() {
            // Una palabra que no cabe ni en una fila entera (una dirección
            // larga) se corta, y ahí se acaba.
            let cut = word.char_indices().nth(EXCERPT_COLUMNS).map(|(at, _)| at);
            let word = &word[..cut.unwrap_or(word.len())];
            let length = word.chars().count();
            if n > 0 && width + 1 + length <= EXCERPT_COLUMNS {
                out.push(' ');
                width += 1 + length;
            } else if rows == EXCERPT_ROWS {
                out.push('…');
                return Some(out);
            } else {
                // Otra fila: empieza una línea, o no cabe en la suya (y
                // entonces basta un espacio: ya la parte quien la pinta).
                if rows > 0 {
                    out.push(if n > 0 { ' ' } else { '\n' });
                }
                rows += 1;
                width = length;
            }
            out.push_str(word);
            if cut.is_some() {
                out.push('…');
                return Some(out);
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Lo que se dice de las notas de un equipo al pasar el ratón por él; `None`
/// si no tiene.
pub(super) fn hover(notes: &str) -> Option<String> {
    let text = excerpt(notes)?;
    Some(if mask::on() {
        tr("Tiene notas").to_string()
    } else {
        trf!("Notas: {text}", text)
    })
}

/// Lo que se dice detrás de su nombre, en cualquier lista, de un equipo que
/// ha salido en una búsqueda solo por sus notas
/// ([`crate::tags::Query::only_in_notes`]); de los demás, nada.
pub(super) fn found_by_notes(in_notes: bool) -> &'static str {
    if in_notes { tr("en las notas") } else { "" }
}

/// Lo mismo, para ponerlo detrás de una fila entera.
pub(super) fn found_here() -> RichText {
    RichText::new(found_by_notes(true)).weak()
}

/// «Copiar», que durante un momento dice que ya lo ha hecho.
fn copy_button(ui: &mut Ui, notes: &str) {
    let copied = ui.scope_id().with("copied");
    let recent = ui
        .data(|d| d.get_temp::<Instant>(copied))
        .is_some_and(|at| at.elapsed() < Duration::from_millis(1500));
    let label = if recent {
        tr("✔ Copiado")
    } else {
        tr("📋 Copiar")
    };
    if ui.button(label).clicked() {
        ui.ctx().copy_text(notes.to_string());
        ui.data_mut(|d| d.insert_temp(copied, Instant::now()));
        ui.ctx().request_repaint_after(Duration::from_millis(1600));
    }
}

/// Las notas enteras de un equipo, con desplazamiento si no caben en `area`.
fn text_ui(ui: &mut Ui, host: Uuid, notes: &str, area: ScrollArea) {
    if mask::on() {
        ui.weak(tr("Con el modo presentación no se enseñan."));
        return;
    }
    area.id_salt(("notes_text", host)).show(ui, |ui| {
        // (La barra de desplazamiento se pinta encima: con su sitio aparte
        // no tapa el final de las filas.)
        ui.set_max_width(ui.available_width() - ui.spacing().scroll.bar_width - 2.0);
        ui.add(Label::new(notes).wrap());
    });
}

// ----------------------------------------------------------------------
// En la cabecera de una pestaña
// ----------------------------------------------------------------------

/// Cómo está el desplegable de las notas de una pestaña.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Peek {
    #[default]
    Closed,
    /// El ratón está en el icono desde esa hora: si se queda, se abre.
    Waiting(f64),
    /// Abierto mientras el ratón siga en el icono o en el texto; `Some`: se
    /// ha ido a esa hora.
    Hovered(Option<f64>),
    /// Abierto porque se ha pulsado el icono, o el texto (para copiar un
    /// trozo): se queda hasta que se pulsa otra vez el icono, se pulsa fuera
    /// o se da a Escape.
    Pinned,
    /// Se ha cerrado con el ratón en el icono: no vuelve a abrirse solo
    /// hasta que salga de él.
    Dismissed,
}

/// Lo que ha pasado en un fotograma.
struct Seen {
    now: f64,
    /// El ratón está en el icono.
    on_icon: bool,
    /// El ratón está en el texto.
    on_notes: bool,
    /// Se ha pulsado el icono.
    clicked: bool,
    /// Se ha pulsado un botón del ratón, donde sea.
    pressed: bool,
    /// Hay un botón del ratón pulsado: se está arrastrando algo, y pasar por
    /// encima no quiere decir nada.
    held: bool,
    escape: bool,
}

impl Seen {
    /// Se ha pulsado en otra cosa.
    fn pressed_away(&self) -> bool {
        self.pressed && !self.on_icon && !self.on_notes
    }
}

impl Peek {
    fn is_open(self) -> bool {
        matches!(self, Peek::Hovered(_) | Peek::Pinned)
    }

    /// Cómo queda tras un fotograma. `delay`: lo que tarda en abrirse solo.
    fn next(self, seen: &Seen, delay: f64) -> Self {
        let closed = if seen.on_icon {
            Peek::Dismissed
        } else {
            Peek::Closed
        };
        if seen.clicked {
            return if self == Peek::Pinned {
                closed
            } else {
                Peek::Pinned
            };
        }
        match self {
            Peek::Closed if seen.on_icon && !seen.held => Peek::Waiting(seen.now),
            Peek::Waiting(_) | Peek::Dismissed if !seen.on_icon => Peek::Closed,
            Peek::Waiting(since) if seen.now - since >= delay => Peek::Hovered(None),
            Peek::Hovered(_) | Peek::Pinned if seen.pressed_away() || seen.escape => closed,
            Peek::Hovered(_) if seen.pressed && seen.on_notes => Peek::Pinned,
            Peek::Hovered(_) if seen.on_icon || seen.on_notes => Peek::Hovered(None),
            Peek::Hovered(None) => Peek::Hovered(Some(seen.now)),
            Peek::Hovered(Some(left)) if seen.now - left >= GRACE => Peek::Closed,
            as_it_was => as_it_was,
        }
    }

    /// Dentro de cuánto cambia él solo, sin que nadie mueva el ratón.
    fn wakes_in(self, now: f64, delay: f64) -> Option<Duration> {
        let at = match self {
            Peek::Waiting(since) => since + delay,
            Peek::Hovered(Some(left)) => left + GRACE,
            _ => return None,
        };
        Some(Duration::from_secs_f64((at - now).max(0.0) + 0.02))
    }
}

/// El icono de las notas de un equipo, en la cabecera de su pestaña (en la
/// ventana principal, en el mosaico o suelta); no sale si no las tiene. Al
/// pasar el ratón por él, o al pulsarlo, se leen enteras debajo.
///
/// Devuelve si el teclado tiene que volver a la pestaña, que lo pierde al
/// pulsar en otra cosa: con las notas delante se sigue escribiendo en ella.
pub(super) fn tab_button(ui: &mut Ui, host: Option<Uuid>) -> bool {
    let ctx = ui.ctx().clone();
    let Some((host, notes)) = host.and_then(|id| Some((id, tree_look_view::notes(&ctx, id)?)))
    else {
        return false;
    };
    // (Con su propio identificador: el que le tocara por su sitio cambiaría
    // al salir y quitarse otros botones de la cabecera.)
    let id = ui.make_persistent_id(("notes", host));
    let popup = id.with("popup");
    let own = UiBuilder::new().scope_id(id.with("icon"));
    let icon = ui.scope_builder(own, |ui| {
        // (Estrecho: la cabecera de un terminal va justa de sitio.)
        ui.spacing_mut().button_padding.x *= 0.4;
        ui.small_button(ICON)
    });
    let icon = icon.inner;

    let delay = f64::from(ui.style().interaction.tooltip_delay);
    // (Fuera de `input`, que se quedaría esperándose a sí mismo.)
    let (on_icon, clicked) = (icon.contains_pointer(), icon.clicked());
    let on_notes = ctx
        .read_response(popup)
        .is_some_and(|r| r.contains_pointer());
    // (Con una pregunta delante, Escape es para ella.)
    let asking = ctx.memory(|m| m.top_modal_layer().is_some());
    let seen = ctx.input(|i| Seen {
        now: i.time,
        on_icon,
        on_notes,
        clicked,
        pressed: i.pointer.any_pressed(),
        held: i.pointer.any_down(),
        escape: !asking && i.key_pressed(Key::Escape),
    });
    // (Si no se pintó la vez anterior, se había cambiado de pestaña: lo que
    // se quedara abierto ya no lo está.)
    let pass = ctx.cumulative_pass_nr();
    let was = ui
        .data(|d| d.get_temp::<(Peek, u64)>(id))
        .filter(|(_, last)| pass.saturating_sub(*last) <= 1)
        .map(|(peek, _)| peek)
        .unwrap_or_default();
    let peek = was.next(&seen, delay);
    ui.data_mut(|d| d.insert_temp(id, (peek, pass)));
    // (Ese Escape era para ellas: a la pestaña, que se pinta después, no le
    // llega. Si solo se estaban mirando, sí: puede ser para un editor.)
    let escaped = was == Peek::Pinned && seen.escape;
    if escaped {
        ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    }
    if let Some(wait) = peek.wakes_in(seen.now, delay) {
        ctx.request_repaint_after(wait);
    }

    // Hacia el lado en el que hay sitio: en el mosaico, los botones van a la
    // derecha.
    let align = if ui.layout().prefer_right_to_left() {
        RectAlign::BOTTOM_END
    } else {
        RectAlign::BOTTOM_START
    };
    let screen = ctx.content_rect();
    let width = (screen.width() - 40.0).clamp(120.0, POPUP_WIDTH);
    let below = screen.bottom() - icon.rect.bottom() - 70.0;
    Popup::from_response(&icon)
        .id(popup)
        .open(peek.is_open())
        .align(align)
        .gap(4.0)
        .width(width)
        .accessible_name(tr("Notas"))
        .show(|ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                ui.strong(tr("Notas"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    copy_button(ui, &notes);
                });
            });
            let area = ScrollArea::vertical()
                .max_height(below.clamp(80.0, POPUP_HEIGHT))
                .auto_shrink([false, true]);
            text_ui(ui, host, &notes, area);
        });
    clicked || escaped
}

// ----------------------------------------------------------------------
// «Ver notas»
// ----------------------------------------------------------------------

/// «Ver notas», en el menú de un equipo del árbol; solo sale si las tiene.
pub(super) fn menu_entry(ui: &mut Ui, session: &Session, actions: &mut Vec<TreeAction>) {
    if written(session).is_some() && ui.button(tr("📃 Ver notas")).clicked() {
        actions.push(TreeAction::Notes(session.id));
        ui.close();
    }
}

/// La ventana con las notas de un equipo, para leerlas.
pub(super) struct NotesWindow {
    host: Uuid,
    /// Su ficha se puede cambiar: no es de una carpeta compartida ni lo ha
    /// generado una de inventario.
    editable: bool,
    /// Las filas que se ven de entrada.
    rows: usize,
}

/// Las filas con las que se abre la ventana de unas notas: las que ocupan,
/// más o menos, sin que por muchas que sean deje de ser pequeña.
fn window_rows(notes: &str) -> usize {
    const MOST: usize = 20;
    let rows = |line: &str| 1 + line.len() / 64;
    let rows: usize = notes.lines().take(MOST).map(rows).sum();
    rows.clamp(4, MOST)
}

/// Lo que se ha pedido en la ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Close,
    Edit,
}

impl NotesWindow {
    /// `is_shared`: si un equipo es de una carpeta compartida
    /// ([`crate::share::is_shared`]).
    fn new(tree: &Tree, host: Uuid, is_shared: impl Fn(Uuid) -> bool) -> Self {
        let generated = crate::inventory::origin(tree, host).is_some_and(|o| o.generated);
        let notes = tree.session(host).and_then(written);
        Self {
            host,
            editable: !generated && !is_shared(host),
            rows: window_rows(notes.filter(|_| !mask::on()).unwrap_or_default()),
        }
    }

    fn show(&self, ctx: &egui::Context, tree: &Tree) -> Option<Asked> {
        // Se ha borrado el equipo, o se ha quedado sin notas.
        let Some(session) = tree.session(self.host) else {
            return Some(Asked::Close);
        };
        let Some(notes) = written(session) else {
            return Some(Asked::Close);
        };
        let mut open = true;
        let mut edit = false;
        let font = TextStyle::Body.resolve(&ctx.global_style());
        let row = ctx.fonts_mut(|fonts| fonts.row_height(&font));
        let screen = ctx.content_rect();
        // (El título y la fila de los botones son como otras seis y media.)
        let height = (row * (self.rows as f32 + 6.5)).min(screen.height() - 120.0);
        let size = vec2(440.0, height);
        egui::Window::new(trf!(
            "Notas de {name}",
            name = mask::names(&session.display_name())
        ))
        // (Cada equipo con la suya: recuerda el tamaño que se le deje.)
        .id(egui::Id::unique(("notes_window", self.host)))
        .frame(super::chrome::window_frame(ctx))
        .open(&mut open)
        .collapsible(false)
        .default_size(size)
        .min_size([260.0, 120.0])
        .default_pos(screen.center() - size / 2.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    copy_button(ui, notes);
                    edit = self.editable && ui.button(tr("✏ Editar…")).clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let target = mask::target(&session.target()).into_owned();
                        ui.add(Label::new(RichText::new(target).weak()).truncate());
                    });
                });
            });
            ui.separator();
            let area = ScrollArea::vertical().auto_shrink(false);
            text_ui(ui, self.host, notes, area);
        });
        if edit {
            Some(Asked::Edit)
        } else {
            (!open).then_some(Asked::Close)
        }
    }
}

impl App {
    /// Lo pedido con «Ver notas».
    pub(super) fn open_notes(&mut self, host: Uuid) {
        let window = NotesWindow::new(&self.tree, host, crate::share::is_shared);
        self.notes_window = Some(window);
    }

    /// La ventana de las notas, si está abierta.
    pub(super) fn notes_window_ui(&mut self, ctx: &egui::Context) {
        let Some(window) = &self.notes_window else {
            return;
        };
        let host = window.host;
        if let Some(asked) = window.show(ctx, &self.tree) {
            self.notes_window = None;
            if asked == Asked::Edit {
                self.apply_tree_actions(ctx, vec![TreeAction::Edit(host)]);
            }
        }
    }
}

// ----------------------------------------------------------------------
// En la ficha
// ----------------------------------------------------------------------

/// El campo de las notas en la ficha de un equipo. Con el modo presentación,
/// las que ya tenía no se enseñan hasta que se pide; `shown` recuerda que se
/// ha pedido, o que se han empezado a escribir ahora.
pub(super) fn field(ui: &mut Ui, notes: &mut String, shown: &mut bool, width: f32) {
    if !mask::on() {
        *shown = false;
    } else if notes.trim().is_empty() {
        *shown = true;
    } else if !*shown {
        ui.horizontal(|ui| {
            ui.weak(tr("Con el modo presentación no se enseñan."));
            *shown = ui.button(tr("Mostrar")).clicked();
        });
        return;
    }
    ui.add(
        egui::TextEdit::multiline(notes)
            .desired_rows(2)
            .desired_width(width),
    );
}

#[cfg(test)]
mod tests;
