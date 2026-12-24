//! Árbol de equipos: el cuadrado de color de las carpetas y el punto de los
//! equipos, las marcas de protocolo y de salto, el menú «Color ▶» y
//! arrastrar equipos y carpetas a otra carpeta (o a la raíz). La lógica
//! está en [`crate::tree_look`].
//!
//! Soltar pasa por las mismas comprobaciones que «Mover a» (las carpetas
//! compartidas y las de inventario, en [`App::share_guard`]), y se guarda y
//! sincroniza igual. Con la búsqueda activa no se arrastra: las filas son
//! resultados sueltos, sin carpetas donde soltar.
//!
//! Lo que se calcula del árbol para pintarlo se guarda mientras no cambia
//! ([`publish`]), y con ello lo que se busca en él y las notas de sus
//! equipos, que otras partes de la ventana miran en cada fotograma.

use std::collections::HashMap;
use std::sync::Arc;

use egui::collapsing_header::{CollapsingState, paint_default_icon};
use egui::{
    Atom, AtomExt as _, Atoms, Color32, CursorIcon, DragAndDrop, Id, IdSalt, Pos2, Rect, RichText,
    Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use uuid::Uuid;

use super::main_window::MainWindow;
use super::{App, TreeAction, notes_view};
use crate::i18n::tr;
use crate::model::{Folder, Node, Session, Tree};
use crate::tags::{Finder, Found, Scope};
use crate::theme::Rgb;
use crate::tree_look::{self, Look, Refusal, RowKind, Spot};
use crate::trf;
use crate::views::View;

/// Lo que se pide desde el árbol.
pub(super) enum Action {
    /// Soltar un nodo en una carpeta (o en la raíz), en esa posición.
    Place {
        id: Uuid,
        parent: Option<Uuid>,
        index: usize,
    },
    /// Poner (o quitar, con `None`) el color propio de una carpeta o de un
    /// equipo.
    Color(Uuid, Option<Rgb>),
}

// ----------------------------------------------------------------------
// Lo que necesitan las filas
// ----------------------------------------------------------------------

/// Lo calculado para pintar el árbol. Se rehace solo cuando el árbol (o el
/// idioma, por los textos de los saltos) cambia.
struct Cached {
    tree: Tree,
    lang: crate::i18n::Lang,
    look: Look,
    /// Las notas de los equipos que las tienen (véase `notes_view`).
    notes: HashMap<Uuid, Arc<str>>,
    /// Lo que se ha buscado en él.
    finder: Finder,
}

#[derive(Clone)]
struct Published {
    cached: Arc<Cached>,
    /// Enseñar las marcas de protocolo y de salto.
    marks: bool,
}

fn published_id() -> Id {
    Id::unique("godremote_tree_look")
}

/// Deja a mano, para este fotograma, los colores y los saltos de cada
/// nodo: las filas del árbol (y las de favoritos, recientes, vistas y
/// resultados de búsqueda) los leen al pintarse.
pub(super) fn publish(ctx: &egui::Context, tree: &Tree, marks: bool) {
    let lang = crate::i18n::current();
    let old = ctx.data(|d| d.get_temp::<Published>(published_id()));
    let cached = match old {
        Some(old) if old.cached.lang == lang && old.cached.tree == *tree => old.cached,
        _ => Arc::new(Cached {
            tree: tree.clone(),
            lang,
            look: Look::build(tree),
            notes: notes_view::of_tree(tree),
            finder: Finder::default(),
        }),
    };
    ctx.data_mut(|d| d.insert_temp(published_id(), Published { cached, marks }));
}

fn published(ctx: &egui::Context) -> Option<Published> {
    ctx.data(|d| d.get_temp::<Published>(published_id()))
}

/// Los equipos que cumplen una búsqueda, para quien la pinta en cada
/// fotograma: se busca una vez, y otra cuando cambia lo escrito o el árbol.
/// Es el árbol de [`publish`]: lo que se cambie en él después se ve en el
/// fotograma siguiente. `None` si aún no se ha pintado.
pub(super) fn searched(ctx: &egui::Context, text: &str) -> Option<Arc<Found>> {
    searched_in(ctx, text, Scope::Everything)
}

/// Lo mismo, con las palabras solo donde diga `scope`.
pub(super) fn searched_in(ctx: &egui::Context, text: &str, scope: Scope) -> Option<Arc<Found>> {
    let cached = published(ctx)?.cached;
    Some(cached.finder.find(&cached.tree, text, scope))
}

/// Los equipos de una vista guardada, como [`searched`].
pub(super) fn of_view(ctx: &egui::Context, view: &View) -> Option<Arc<Found>> {
    searched_in(ctx, &view.query, view.scope())
}

/// Las notas de un equipo del árbol, si las tiene, para quien las mira en
/// cada fotograma. (Como en [`searched`], las del árbol de [`publish`].)
pub(super) fn notes(ctx: &egui::Context, id: Uuid) -> Option<Arc<str>> {
    published(ctx)?.cached.notes.get(&id).cloned()
}

// ----------------------------------------------------------------------
// Filas
// ----------------------------------------------------------------------

/// Punto del color de un equipo (vacío si no tiene: deja el hueco para que
/// los nombres queden alineados).
fn dot<'a>(color: Option<Rgb>) -> Atom<'a> {
    Atom::paint(vec2(10.0, 10.0), move |ui, args| {
        if let Some(color) = color {
            ui.painter()
                .circle_filled(args.rect.center(), 4.0, color.color32());
        }
    })
}

/// Cuadrado del color de una carpeta: lleno si es suyo, hueco si lo
/// hereda de una de arriba.
fn square<'a>(shade: tree_look::Shade) -> Atom<'a> {
    Atom::paint(vec2(12.0, 12.0), move |ui, args| {
        let rect = Rect::from_center_size(args.rect.center(), vec2(10.0, 10.0));
        let color = shade.color.color32();
        if shade.own {
            ui.painter().rect_filled(rect, 2.0, color);
        } else {
            ui.painter()
                .rect_stroke(rect, 2.0, Stroke::new(1.5, color), StrokeKind::Inside);
        }
    })
}

/// Etiqueta pequeña con borde (la marca de protocolo o de salto).
fn badge<'a>(ui: &Ui, text: &str, color: Color32) -> Atom<'a> {
    // (Algo menor que el nombre, pero legible.)
    let size = egui::TextStyle::Button.resolve(ui.style()).size;
    let font = egui::FontId::proportional((size * 0.8).max(10.0));
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, color));
    let pad = vec2(3.0, 0.0);
    let size = galley.size() + 2.0 * pad;
    Atom::paint(size, move |ui, args| {
        let rect = Rect::from_center_size(args.rect.center(), size);
        ui.painter().rect_stroke(
            rect,
            3.0,
            Stroke::new(1.0, color.gamma_multiply(0.7)),
            StrokeKind::Inside,
        );
        ui.painter().galley(rect.min + pad, galley.clone(), color);
    })
}

/// Lo que ocuparía un nombre sin cortar.
fn natural_width(ui: &Ui, text: RichText) -> f32 {
    egui::WidgetText::from(text)
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Button,
        )
        .size()
        .x
}

/// Una fila de equipo del árbol: el punto de su color, su icono, las
/// marcas de protocolo y de salto y su nombre, cortado si no cabe (entero
/// en el texto emergente). `hover` es lo que se enseña al pasar el ratón,
/// con el principio de sus notas detrás. `in_notes`: ha salido en una
/// búsqueda solo por sus notas, y se dice. Con `dnd`, la fila se puede
/// arrastrar.
pub(super) fn host_row(
    ui: &mut Ui,
    s: &Session,
    selected: bool,
    name: RichText,
    hover: String,
    in_notes: bool,
    dnd: Option<&mut Dnd>,
) -> egui::Response {
    let published = published(ui.ctx());
    let look = published.as_ref().map(|p| &p.cached.look);
    let marks = published.as_ref().is_some_and(|p| p.marks);
    let route = look.and_then(|look| look.route(s.id));

    let mut atoms = Atoms::default();
    if look.is_some_and(Look::hosts_colored) {
        atoms.push_right(dot(look.and_then(|l| l.shade(s.id)).map(|s| s.color)));
    }
    atoms.push_right(s.protocol.icon());
    if marks {
        if let Some(label) = tree_look::protocol_mark(s.protocol) {
            atoms.push_right(badge(ui, label, ui.visuals().weak_text_color()));
        }
        if route.is_some() {
            atoms.push_right(badge(
                ui,
                tree_look::JUMP_MARK,
                ui.visuals().hyperlink_color,
            ));
        }
    }
    let name_id = IdSalt::new("name");
    atoms.push_right(name.clone().atom_shrink(true).atom_id(name_id));
    if in_notes {
        atoms.push_right(notes_view::found_here().small());
    }
    let draggable = dnd.as_ref().is_some_and(|d| d.enabled);
    let sense = if draggable {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let row = egui::Button::selectable(selected, atoms)
        .sense(sense)
        .truncate()
        .atom_ui(ui);

    // El nombre entero, si no cabía; y por dónde conecta.
    let cut = row
        .rect(name_id)
        .is_some_and(|r| r.width() + 0.5 < natural_width(ui, name));
    let mut text = if cut {
        format!("{}\n{hover}", crate::mask::names(&s.display_name()))
    } else {
        hover
    };
    if let Some(route) = route {
        text.push('\n');
        // (Los saltos llevan nombres de equipos.)
        text.push_str(&crate::mask::names(&route.describe()));
    }
    // (Lo mismo que `on_hover_text`, pero las notas solo se miran si se
    // tienen que enseñar.)
    let response = row.response.on_hover_ui(|ui| {
        ui.set_max_width(ui.spacing().tooltip_width);
        if let Some(notes) = notes_view::hover(&s.notes) {
            text.push('\n');
            text.push_str(&notes);
        }
        ui.label(text);
    });
    if let Some(dnd) = dnd {
        dnd.start(&response, s.id);
        dnd.rows.push(Row {
            id: s.id,
            rect: response.rect,
            kind: Kind::Host,
        });
    }
    response
}

/// Cabecera plegable de una carpeta del árbol: la flecha, el cuadrado de
/// su color y su nombre; debajo, si está abierta, `body`. Un clic en el
/// nombre la abre o la cierra, como siempre. Se puede arrastrar y recibe
/// lo que se suelte. Devuelve la respuesta del nombre (para seleccionarla,
/// su menú y su texto emergente).
pub(super) fn folder(
    ui: &mut Ui,
    f: &Folder,
    title: RichText,
    dnd: &mut Dnd,
    body: impl FnOnce(&mut Ui, &mut Dnd),
) -> egui::Response {
    let state_id = ui.make_persistent_id(f.id);
    // La primera vez que se pinta, como se dejó.
    let open = !dnd.window.is_folded(f.id);
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), state_id, open);
    let shade = published(ui.ctx()).and_then(|p| p.cached.look.shade(f.id));
    let sense = if dnd.enabled {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let name_id = IdSalt::new("name");
    let header = ui.horizontal(|ui| {
        // (La flecha ocupa toda la sangría, como en las cabeceras de egui.)
        ui.spacing_mut().item_spacing.x = 0.0;
        state.show_toggle_button(ui, paint_default_icon);
        let mut atoms = Atoms::default();
        if let Some(shade) = shade {
            atoms.push_right(square(shade));
        }
        atoms.push_right(title.clone().atom_shrink(true).atom_id(name_id));
        egui::Button::new(atoms)
            .frame(false)
            .sense(sense)
            .truncate()
            .atom_ui(ui)
    });
    // Un nombre que no cabe sale entero al pasar el ratón.
    let mut label = header.inner.response.clone();
    if header
        .inner
        .rect(name_id)
        .is_some_and(|r| r.width() + 0.5 < natural_width(ui, title))
    {
        label = label.on_hover_text(crate::mask::folder(&f.name).into_owned());
    }
    if label.clicked() {
        state.toggle(ui);
    }
    dnd.window.note_folder(f.id, state.is_open());
    dnd.start(&label, f.id);
    dnd.rows.push(Row {
        id: f.id,
        rect: header.response.rect,
        kind: Kind::Folder {
            open: state.is_open(),
            state: state_id,
        },
    });
    state.show_body_indented(&header.response, ui, |ui| body(ui, dnd));
    label
}

// ----------------------------------------------------------------------
// Arrastrar y soltar
// ----------------------------------------------------------------------

/// Lo que se lleva arrastrando: un nodo del árbol.
struct Payload(Uuid);

/// Una fila del árbol, tal como ha quedado en pantalla.
struct Row {
    id: Uuid,
    rect: Rect,
    kind: Kind,
}

enum Kind {
    Host,
    /// La cabecera de una carpeta.
    Folder {
        open: bool,
        /// Dónde guarda egui si está abierta.
        state: Id,
    },
    /// El «(vacía)» de una carpeta sin nada (`id` es la carpeta).
    Empty,
}

/// Lo que hace falta para arrastrar en el árbol durante un fotograma: las
/// filas se apuntan al pintarse y, al final, [`Dnd::finish`] decide dónde
/// caería lo que se arrastra, lo enseña y, al soltar, pide moverlo.
pub(super) struct Dnd<'a> {
    /// Se puede arrastrar: es el árbol entero (sin búsqueda).
    enabled: bool,
    rows: Vec<Row>,
    /// Recuerda qué carpetas están plegadas.
    window: &'a mut MainWindow,
}

/// Desde dónde, cerca del borde de arriba o de abajo, el árbol se desplaza
/// solo mientras se arrastra.
const SCROLL_EDGE: f32 = 32.0;
/// Velocidad del desplazamiento en el mismo borde (puntos por segundo).
const SCROLL_SPEED: f32 = 700.0;
/// Lo que hay que esperar encima de una carpeta cerrada para que se abra.
const OPEN_AFTER: f64 = 0.7;

fn hover_id() -> Id {
    Id::unique("godremote_tree_drop_hover")
}

impl<'a> Dnd<'a> {
    pub(super) fn new(enabled: bool, window: &'a mut MainWindow) -> Self {
        Self {
            enabled,
            rows: vec![],
            window,
        }
    }

    /// Al empezar a arrastrar una fila, se toma su nodo.
    fn start(&self, response: &egui::Response, id: Uuid) {
        if self.enabled {
            response.dnd_set_drag_payload(Payload(id));
        }
    }

    /// El «(vacía)» de una carpeta sin nada: soltar ahí es meterlo dentro.
    pub(super) fn empty(&mut self, response: &egui::Response, folder: Uuid) {
        self.rows.push(Row {
            id: folder,
            rect: response.rect,
            kind: Kind::Empty,
        });
    }

    /// El sitio que corresponde a la fila que el puntero tiene debajo.
    fn spot(&self, ui: &Ui, pointer: Pos2) -> Option<(Spot, &Row)> {
        // (Entre fila y fila queda un pequeño hueco: cuenta como de las dos.)
        let gap = ui.spacing().item_spacing.y / 2.0 + 0.5;
        let row = self
            .rows
            .iter()
            .find(|r| r.rect.expand2(vec2(0.0, gap)).y_range().contains(pointer.y))?;
        let t = (pointer.y - row.rect.top()) / row.rect.height().max(1.0);
        let kind = match row.kind {
            Kind::Host => RowKind::Host,
            Kind::Folder { open, .. } => RowKind::Folder { open },
            Kind::Empty => RowKind::Empty,
        };
        Some((tree_look::spot_in_row(row.id, kind, t), row))
    }

    /// Al final del árbol: dónde caería lo que se arrastra (resaltando la
    /// carpeta o con una línea de inserción), el texto que acompaña al
    /// puntero, abrir la carpeta cerrada tras un momento encima, desplazar
    /// el árbol cerca de los bordes y, al soltar, la petición de moverlo.
    /// `end` es el hueco libre bajo el árbol (soltar ahí: al final de la
    /// raíz).
    pub(super) fn finish(self, ui: &mut Ui, tree: &Tree, end: Rect, actions: &mut Vec<TreeAction>) {
        let ctx = ui.ctx().clone();
        let payload = DragAndDrop::payload::<Payload>(&ctx);
        let (Some(payload), true) = (payload, self.enabled) else {
            ctx.data_mut(|d| d.remove::<(Uuid, f64)>(hover_id()));
            return;
        };
        let dragged = payload.0;
        let Some(pointer) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let clip = ui.clip_rect();
        if clip.x_range().contains(pointer.x) {
            autoscroll(ui, clip, pointer);
        }

        // Dónde caería, y si se puede. (Fuera de lo que se ve del árbol, en
        // ninguna parte: por encima o por debajo solo se desplaza.)
        let found = if !clip.contains(pointer) {
            None
        } else if end.y_range().contains(pointer.y) || pointer.y > end.bottom() {
            Some((Spot::Into(None), None))
        } else {
            self.spot(ui, pointer).map(|(spot, row)| (spot, Some(row)))
        };
        let movable = |id: Uuid| {
            !crate::share::is_shared(id)
                && !crate::inventory::origin(tree, id).is_some_and(|o| o.generated)
        };
        let accepts = |folder: Uuid| {
            !crate::share::is_shared(folder) && !crate::inventory::is_closed(tree, folder)
        };
        let verdict = found.and_then(|(spot, row)| {
            let place = spot.place(tree)?;
            let check = tree_look::check(tree, dragged, place.parent, movable, accepts);
            Some((spot, row, place, check))
        });

        // Lo que se ve.
        // (El color de los enlaces se ve bien en los temas claros y en los
        // oscuros; el del texto seleccionado, no siempre.)
        let accent = ui.visuals().hyperlink_color;
        let line = |y: f32, left: f32| {
            let painter = ui.painter();
            let right = clip.right() - 2.0;
            // (Que no la corte el borde, en la primera o la última fila.)
            let y = y.clamp(clip.top() + 3.0, clip.bottom() - 3.0);
            painter.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(2.0, accent));
            painter.circle_stroke(pos2(left + 3.0, y), 3.0, Stroke::new(1.5, accent));
        };
        let gap = ui.spacing().item_spacing.y / 2.0;
        let mut open_later = None;
        match &verdict {
            Some((spot, row, _, Ok(()))) => {
                ctx.set_cursor_icon(CursorIcon::Grabbing);
                let indent = ui.spacing().indent;
                match (spot, row) {
                    (Spot::Before(_), Some(row)) => line(row.rect.top() - gap, row.rect.left()),
                    (Spot::After(_), Some(row)) => line(row.rect.bottom() + gap, row.rect.left()),
                    (Spot::First(_), Some(row)) => {
                        line(row.rect.bottom() + gap, row.rect.left() + indent);
                    }
                    (Spot::Into(Some(folder)), _) => {
                        // La cabecera de la carpeta (aunque el puntero esté
                        // en su «(vacía)»).
                        if let Some(header) = self
                            .rows
                            .iter()
                            .find(|r| r.id == *folder && matches!(r.kind, Kind::Folder { .. }))
                        {
                            let rect = Rect::from_min_max(
                                header.rect.min,
                                pos2(clip.right() - 2.0, header.rect.max.y),
                            )
                            .expand(1.0);
                            ui.painter().rect(
                                rect,
                                3.0,
                                ui.visuals().selection.bg_fill.gamma_multiply(0.35),
                                Stroke::new(1.5, accent),
                                StrokeKind::Inside,
                            );
                            if let Kind::Folder { open: false, state } = header.kind {
                                open_later = Some((*folder, state));
                            }
                        }
                    }
                    (Spot::Into(None), _) => line(end.top() + 1.0, end.left()),
                    _ => {}
                }
            }
            _ => ctx.set_cursor_icon(CursorIcon::NoDrop),
        }
        if let Some(label) = tree_look::drag_label(tree, dragged) {
            egui::Area::new(Id::unique("godremote_tree_drag"))
                .order(egui::Order::Tooltip)
                .fixed_pos(pointer + vec2(16.0, 8.0))
                .interactable(false)
                .show(&ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        let label = crate::mask::names(&label);
                        ui.add(egui::Label::new(label).extend());
                    });
                });
        }

        // Una carpeta cerrada se abre si se espera un momento encima.
        let now = ui.input(|i| i.time);
        match open_later {
            Some((folder, state)) => {
                let since = ctx
                    .data(|d| d.get_temp::<(Uuid, f64)>(hover_id()))
                    .filter(|(id, _)| *id == folder)
                    .map_or(now, |(_, since)| since);
                if now - since >= OPEN_AFTER {
                    let mut state = CollapsingState::load_with_default_open(&ctx, state, true);
                    state.set_open(true);
                    state.store(&ctx);
                    ctx.data_mut(|d| d.remove::<(Uuid, f64)>(hover_id()));
                    ctx.request_repaint();
                } else {
                    ctx.data_mut(|d| d.insert_temp(hover_id(), (folder, since)));
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                        OPEN_AFTER - (now - since) + 0.02,
                    ));
                }
            }
            None => ctx.data_mut(|d| d.remove::<(Uuid, f64)>(hover_id())),
        }

        // Al soltar.
        if ui.input(|i| i.pointer.any_released()) {
            DragAndDrop::clear_payload(&ctx);
            ctx.data_mut(|d| d.remove::<(Uuid, f64)>(hover_id()));
            // (Si no se puede por una carpeta compartida o de inventario,
            // quien lo comprueba al mover lo explica.)
            if let Some((_, _, place, Ok(()) | Err(Refusal::Locked | Refusal::Closed))) = verdict {
                actions.push(TreeAction::Look(Action::Place {
                    id: dragged,
                    parent: place.parent,
                    index: place.index,
                }));
            }
        }
    }
}

/// Cerca del borde de arriba o de abajo (o fuera, por encima o por debajo),
/// el árbol se desplaza solo, más deprisa cuanto más cerca.
fn autoscroll(ui: &mut Ui, clip: Rect, pointer: Pos2) {
    let push = if pointer.y < clip.top() + SCROLL_EDGE {
        (clip.top() + SCROLL_EDGE - pointer.y) / SCROLL_EDGE
    } else if pointer.y > clip.bottom() - SCROLL_EDGE {
        -(pointer.y - (clip.bottom() - SCROLL_EDGE)) / SCROLL_EDGE
    } else {
        return;
    };
    let dt = ui.input(|i| i.stable_dt).min(0.1);
    ui.scroll_with_delta(vec2(0.0, push.clamp(-1.5, 1.5) * SCROLL_SPEED * dt));
    ui.ctx().request_repaint();
}

// ----------------------------------------------------------------------
// Menús, ficha y ajustes
// ----------------------------------------------------------------------

/// «Color ▶» del menú contextual de una carpeta o de un equipo: la paleta
/// corta y «Sin color». No sale en las carpetas compartidas, que son de
/// quien las publica.
pub(super) fn color_menu(
    ui: &mut Ui,
    id: Uuid,
    current: Option<Rgb>,
    actions: &mut Vec<TreeAction>,
) {
    if crate::share::is_shared(id) {
        return;
    }
    ui.menu_button(tr("Color"), |ui| {
        for (name, value) in super::util::TAB_COLORS {
            let color = Rgb::hex(value);
            let swatch = Atom::paint(vec2(14.0, 14.0), move |ui, args| {
                let rect = Rect::from_center_size(args.rect.center(), vec2(12.0, 12.0));
                ui.painter().rect_filled(rect, 2.0, color.color32());
            });
            if ui
                .add(egui::Button::selectable(
                    current == Some(color),
                    (swatch, tr(name)),
                ))
                .clicked()
            {
                actions.push(TreeAction::Look(Action::Color(id, Some(color))));
                ui.close();
            }
        }
        ui.separator();
        if ui
            .add(egui::Button::selectable(current.is_none(), tr("Sin color")))
            .on_hover_text(tr(
                "Sin color propio, un equipo toma el de su carpeta (la más cercana que tenga uno)",
            ))
            .clicked()
        {
            actions.push(TreeAction::Look(Action::Color(id, None)));
            ui.close();
        }
    });
}

/// En la ficha de un equipo sin terminal (RDP, VNC, SFTP, FTP), su color:
/// marca su pestaña y su fila del árbol. (Los de terminal lo eligen con el
/// resto del aspecto del terminal.)
pub(super) fn session_color_ui(
    ui: &mut Ui,
    tree: &Tree,
    session: &mut Session,
    parent: Option<Uuid>,
) {
    let inherited = tree.inherited(parent).color;
    egui::CollapsingHeader::new(tr("Color"))
        .id_salt("session_color")
        .default_open(session.color.is_some())
        .show(ui, |ui| {
            super::util::tab_color_ui(ui, tr("Color propio para su pestaña"), &mut session.color);
            if let Some((folder, _)) = &inherited
                && session.color.is_none()
            {
                ui.weak(trf!(
                    "Sin color propio se usa el de la carpeta «{folder}».",
                    folder
                ));
            }
        });
}

/// Sección de ⚙ Ajustes: enseñar o no las marcas del árbol.
pub(super) fn settings_section(ui: &mut Ui, marks: &mut bool) {
    ui.strong(tr("Árbol de equipos"));
    ui.checkbox(
        marks,
        tr("Marcar en el árbol el protocolo y los equipos que conectan por salto"),
    )
    .on_hover_text(tr(
        "Una etiqueta pequeña (RDP, VNC, FTP…) delante de los equipos que no son SSH, y una \
         marca en los que conectan a través de saltos, propios o de su carpeta. El color de \
         carpetas y equipos se ve siempre",
    ));
}

impl App {
    /// Lo que se pide desde el árbol: soltar algo arrastrado, o un color.
    pub(super) fn tree_look_action(&mut self, action: Action) {
        match action {
            Action::Place { id, parent, index } => {
                // Las mismas comprobaciones (y avisos) que «Mover a».
                if self.share_guard(TreeAction::Move(id, parent)).is_none() {
                    return;
                }
                match tree_look::move_to(&mut self.tree, id, parent, index) {
                    Ok(true) => {
                        self.selected = Some(id);
                        self.save_tree();
                        // (Puede haber cambiado el color que hereda.)
                        self.refresh_tab_colors();
                    }
                    Ok(false) => {}
                    Err(refusal) => self.notify(tr(refusal.message()), true),
                }
            }
            Action::Color(id, color) => {
                // (El menú no sale en lo compartido ni en lo generado por
                // una carpeta de inventario.)
                if crate::share::is_shared(id)
                    || crate::inventory::origin(&self.tree, id).is_some_and(|o| o.generated)
                {
                    return;
                }
                match self.tree.find_mut(id) {
                    Some(Node::Folder(f)) => f.defaults.color = color,
                    Some(Node::Session(s)) => s.color = color,
                    None => return,
                }
                self.save_tree();
                self.refresh_tab_colors();
            }
        }
    }

    /// Las pestañas abiertas toman el color que tiene ahora su equipo (el
    /// suyo o el de su carpeta).
    pub(super) fn refresh_tab_colors(&mut self) {
        for tab in &mut self.tabs {
            if let Some(open) = tab.session.as_mut()
                && let Some(session) = self.tree.resolved_session(open.id)
            {
                open.color = session.color;
            }
        }
    }
}
