//! ⚙ Ajustes → Menú: el árbol editable de la barra superior
//! ([`crate::menu_layout`]). Cada elemento se arrastra para cambiarlo de
//! sitio o para meterlo en un grupo (o sacarlo); su menú (botón derecho)
//! hace lo mismo sin arrastrar. La casilla de cada uno lo muestra u oculta.
//! Los cambios se ven al momento en la barra.

use std::sync::Arc;

use egui::{
    Align, Button, CursorIcon, DragAndDrop, Id, Key, Layout, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, TextEdit, Ui, pos2, vec2,
};

use super::menu_bar::{self, ActionInfo};
use crate::i18n::tr;
use crate::mask;
use crate::menu_layout::{
    self, Builtin, Entry, Item, MAX_DEPTH, MAX_ENTRIES, MAX_NAME, MenuLayout, Refusal,
};
use crate::theme::{ok_color, warn_color};
use crate::trf;
use crate::ui::util::masked_field;

/// Iconos que se ofrecen para los grupos. Solo salen los que tiene la letra
/// en uso.
pub(super) const ICONS: &[&str] = &[
    "⚙", "🛠", "🔧", "🎨", "📁", "📂", "🗄", "💻", "🖥", "🔑", "🔐", "🔒", "⚡", "🔀", "📑", "📋",
    "📝", "📊", "📌", "⭐", "❤", "🔔", "🕘", "🎬", "🐳", "🌐", "🔍", "💾", "📦", "🚀", "☰", "✨",
    "☁", "🏠", "👤", "👥", "🔗", "📡", "✉", "⏱",
];

/// Lo que se lleva arrastrando: la ruta de un elemento.
struct Dragged(Vec<usize>);

/// Una fila del árbol, tal como ha quedado en pantalla.
struct Row {
    path: Vec<usize>,
    rect: Rect,
    /// Dónde empieza su contenido (con la sangría de su nivel).
    left: f32,
    kind: RowKind,
}

#[derive(Clone, Copy, PartialEq)]
enum RowKind {
    Plain,
    /// La cabecera de un grupo (lo de dentro va debajo).
    Group,
    /// El «(vacío)» de un grupo sin nada (`path` es el grupo).
    Empty,
}

/// Dónde caería lo que se arrastra.
#[derive(Debug, Clone, PartialEq)]
enum Spot {
    Before(Vec<usize>),
    After(Vec<usize>),
    /// Al principio de un grupo.
    First(Vec<usize>),
    /// Al final de un grupo.
    Into(Vec<usize>),
    /// Al final de la barra.
    End,
}

impl Spot {
    /// La lista (ruta del grupo; vacía, la barra) y la posición en ella.
    fn place(&self, entries: &[Entry]) -> Option<(Vec<usize>, usize)> {
        Some(match self {
            Spot::Before(path) | Spot::After(path) => {
                let (index, parent) = path.split_last()?;
                let after = usize::from(matches!(self, Spot::After(_)));
                (parent.to_vec(), index + after)
            }
            Spot::First(group) => (group.clone(), 0),
            Spot::Into(group) => {
                let len = menu_layout::get(entries, group)?.as_group()?.items.len();
                (group.clone(), len)
            }
            Spot::End => (vec![], entries.len()),
        })
    }
}

/// El sitio que corresponde a la altura del puntero en una fila (`t`: 0
/// arriba, 1 abajo): antes o después de un elemento; en un grupo, la franja
/// de en medio es dentro y la de abajo, el principio de dentro.
fn spot_in_row(row: &Row, t: f32) -> Spot {
    let path = row.path.clone();
    match row.kind {
        RowKind::Plain if t < 0.5 => Spot::Before(path),
        RowKind::Plain => Spot::After(path),
        RowKind::Group if t < 0.25 => Spot::Before(path),
        RowKind::Group if t > 0.75 => Spot::First(path),
        RowKind::Group | RowKind::Empty => Spot::Into(path),
    }
}

/// Un cambio pedido desde una fila.
enum Change {
    Move {
        from: Vec<usize>,
        parent: Vec<usize>,
        index: usize,
    },
    Hide(Vec<usize>, bool),
    Remove(Vec<usize>),
    Rename(Vec<usize>),
}

/// El formulario de un grupo: uno nuevo o el que se renombra.
struct GroupForm {
    /// Ruta del grupo que se renombra; `None`, uno nuevo.
    path: Option<Vec<usize>>,
    name: String,
    icon: String,
    focus: bool,
}

#[derive(Default)]
pub struct MenuEditor {
    form: Option<GroupForm>,
    /// El buscador de acciones, abierto, con lo escrito (y si ya tiene el
    /// foco).
    search: Option<(String, bool)>,
    /// Último aviso: texto y si es un error.
    message: Option<(String, bool)>,
}

/// Desde dónde, cerca del borde de arriba o de abajo, los ajustes se
/// desplazan solos mientras se arrastra.
const SCROLL_EDGE: f32 = 32.0;
/// Velocidad de ese desplazamiento en el mismo borde (puntos por segundo).
const SCROLL_SPEED: f32 = 600.0;

impl MenuEditor {
    pub fn ui(&mut self, ui: &mut Ui, layout: &mut MenuLayout) {
        ui.strong(tr("Menú"));
        ui.weak(tr(
            "Los botones de la barra de arriba: su orden, grupos con nombre que se abren como \
             menús (un grupo dentro de otro es un submenú) y los que prefieras no ver. Lo \
             oculto sigue a mano en la paleta de órdenes.",
        ));
        egui::CollapsingHeader::new(tr("Organizar la barra de arriba"))
            .id_salt("menu_editor")
            .show(ui, |ui| self.editor(ui, layout));
    }

    fn editor(&mut self, ui: &mut Ui, layout: &mut MenuLayout) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(tr("➕ Nuevo grupo…"))
                .on_hover_text(tr(
                    "Un menú con nombre en la barra, para meter dentro otros botones",
                ))
                .clicked()
            {
                self.form = Some(GroupForm {
                    path: None,
                    name: String::new(),
                    icon: String::new(),
                    focus: true,
                });
                self.message = None;
            }
            if ui
                .button(tr("➕ Acción…"))
                .on_hover_text(tr(
                    "Una de las acciones de la paleta de órdenes, como botón",
                ))
                .clicked()
            {
                self.search = match self.search {
                    Some(_) => None,
                    None => Some((String::new(), false)),
                };
            }
            if ui
                .button(tr("➕ Separador"))
                .on_hover_text(tr(
                    "Una raya entre botones, o entre las entradas de un grupo",
                ))
                .clicked()
            {
                let result = layout.add(&[], Entry::separator());
                self.report(result.map(|_| {
                    tr("Separador añadido al final de la barra: arrástralo a su sitio.").into()
                }));
            }
            ui.add_enabled_ui(!layout.is_factory(), |ui| {
                ui.menu_button(tr("Restablecer"), |ui| {
                    // (Sin justificar, como el resto del texto.)
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.set_width(280.0);
                        ui.label(tr(
                            "¿Volver a la barra de fábrica? Se pierden los grupos, las acciones \
                             añadidas y lo oculto.",
                        ));
                    });
                    if ui.button(tr("Volver a la de fábrica")).clicked() {
                        layout.reset();
                        self.form = None;
                        self.message =
                            Some((tr("La barra vuelve a ser la de fábrica.").into(), false));
                        ui.close();
                    }
                })
                .response
                .on_hover_text(tr("Volver a la barra de fábrica"));
            });
        });
        self.form_ui(ui, layout);
        self.search_ui(ui, layout);
        if let Some((text, error)) = &self.message {
            let color = if *error { warn_color() } else { ok_color() };
            ui.colored_label(color, mask::message(text));
        }
        if layout.settings_moved_to_end() {
            ui.colored_label(
                warn_color(),
                tr(
                    "⚙ Ajustes está dentro de un grupo oculto: sale al final de la barra, para \
                     que siempre esté a mano.",
                ),
            );
        }
        ui.add_space(4.0);
        self.tree(ui, layout);
        ui.weak(tr(
            "Arrastra cada elemento para cambiarlo de sitio; suéltalo en medio de un grupo para \
             meterlo dentro. Con el botón derecho, más opciones. La casilla lo muestra u oculta.",
        ));
    }

    /// Apunta lo que ha pasado con un cambio.
    fn report(&mut self, result: Result<String, Refusal>) {
        self.message = Some(match result {
            Ok(done) => (done, false),
            Err(refusal) => (refusal_text(refusal), true),
        });
    }

    // ------------------------------------------------------------------
    // Grupo nuevo o renombrado
    // ------------------------------------------------------------------

    fn form_ui(&mut self, ui: &mut Ui, layout: &mut MenuLayout) {
        let Some(form) = &mut self.form else {
            return;
        };
        let mut done = None;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(if form.path.is_some() {
                tr("Cambiar el nombre del grupo")
            } else {
                tr("Nuevo grupo")
            });
            ui.horizontal(|ui| {
                icon_picker(ui, &mut form.icon);
                let edit = masked_field(ui, &mut form.name, mask::names, |field| {
                    field
                        .char_limit(MAX_NAME)
                        .desired_width(200.0)
                        .hint_text(tr("Nombre, p. ej. «Configuraciones»"))
                });
                if std::mem::take(&mut form.focus) {
                    edit.request_focus();
                }
                let valid = !form.name.trim().is_empty();
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let accept = if form.path.is_some() {
                    tr("Aceptar")
                } else {
                    tr("Crear")
                };
                if ui.add_enabled(valid, Button::new(accept)).clicked() || (enter && valid) {
                    done = Some(true);
                }
                if ui.button(tr("Cancelar")).clicked() {
                    done = Some(false);
                }
            });
        });
        let Some(accepted) = done else {
            return;
        };
        let form = self.form.take().expect("formulario abierto");
        if !accepted {
            return;
        }
        let name = menu_layout::clean_name(&form.name);
        let result = match &form.path {
            Some(path) => layout
                .rename_group(path, &name, &form.icon)
                .map(|()| trf!("Grupo «{nombre}» cambiado.", nombre = name)),
            None => layout
                .add(&[], Entry::group(&name, &form.icon, vec![]))
                .map(|_| {
                    trf!(
                        "Grupo «{nombre}» creado al final de la barra: mete dentro lo que \
                         quieras.",
                        nombre = name
                    )
                }),
        };
        self.report(result);
    }

    // ------------------------------------------------------------------
    // Añadir una acción
    // ------------------------------------------------------------------

    fn search_ui(&mut self, ui: &mut Ui, layout: &mut MenuLayout) {
        let Some((query, focused)) = &mut self.search else {
            return;
        };
        let mut chosen: Option<ActionInfo> = None;
        let mut close = false;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            let all = menu_bar::actions();
            let titles: Vec<String> = all.iter().map(ActionInfo::title).collect();
            let enter = ui
                .horizontal(|ui| {
                    let edit = ui.add(
                        TextEdit::singleline(query)
                            .desired_width(300.0)
                            .hint_text(tr("Buscar una acción…")),
                    );
                    if !std::mem::replace(focused, true) {
                        edit.request_focus();
                    }
                    if ui.button(tr("Cerrar")).clicked() {
                        close = true;
                    }
                    edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
                })
                .inner;
            let found = crate::palette::rank(query, titles.iter().map(String::as_str));
            // Intro añade la primera de la lista.
            if enter && let Some(first) = found.first() {
                chosen = Some(all[*first]);
            }
            egui::ScrollArea::vertical()
                .id_salt("menu_editor_actions")
                .max_height(180.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if found.is_empty() {
                        ui.weak(tr("Nada coincide con lo escrito."));
                    }
                    let keymap = crate::keymap::current();
                    for index in found {
                        let info = all[index];
                        let shortcut = info.shortcut().map(|a| keymap.first(a)).unwrap_or_default();
                        let mut button = Button::new(titles[index].as_str());
                        if !shortcut.is_empty() {
                            button = button.shortcut_text(shortcut);
                        }
                        if ui
                            .add(button)
                            .on_hover_text(tr("Añadirla al final de la barra"))
                            .clicked()
                        {
                            chosen = Some(info);
                        }
                    }
                });
            ui.weak(tr(
                "Se añade al final de la barra: arrástrala después a su sitio o a un grupo.",
            ));
        });
        if close {
            self.search = None;
        }
        if let Some(info) = chosen {
            let result = layout.add(&[], Entry::action(info.id)).map(|_| {
                trf!(
                    "«{accion}» añadida al final de la barra.",
                    accion = tr(info.label)
                )
            });
            self.report(result);
        }
    }

    // ------------------------------------------------------------------
    // El árbol
    // ------------------------------------------------------------------

    fn tree(&mut self, ui: &mut Ui, layout: &mut MenuLayout) {
        let entries = layout.entries();
        let mut tree = TreeUi {
            layout,
            groups: group_list(&entries),
            rows: vec![],
            changes: vec![],
        };
        tree.list(ui, &entries, &[], false);
        let TreeUi {
            rows, mut changes, ..
        } = tree;
        // El hueco de debajo: soltar ahí es dejarlo al final de la barra.
        let (end, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
        if let Some(change) = drag_and_drop(ui, layout, &entries, &rows, end) {
            changes.push(change);
        }
        for change in changes {
            self.apply(layout, &entries, change);
        }
    }

    fn apply(&mut self, layout: &mut MenuLayout, entries: &[Entry], change: Change) {
        // (Las rutas de un grupo que se esté renombrando dejan de valer.)
        let structural = !matches!(change, Change::Hide(..) | Change::Rename(_));
        if structural {
            self.form = self.form.take().filter(|f| f.path.is_none());
        }
        match change {
            Change::Move {
                from,
                parent,
                index,
            } => {
                if let Err(refusal) = layout.move_entry(&from, &parent, index) {
                    self.report(Err(refusal));
                } else {
                    self.message = None;
                }
            }
            Change::Hide(path, hidden) => {
                if let Err(refusal) = layout.set_hidden(&path, hidden) {
                    self.report(Err(refusal));
                } else {
                    self.message = None;
                }
            }
            Change::Remove(path) => {
                let was_group =
                    menu_layout::get(entries, &path).is_some_and(|e| e.as_group().is_some());
                let result = layout.remove(&path).map(|()| {
                    if was_group {
                        tr("Grupo borrado: lo que tenía dentro queda en su lugar.").into()
                    } else {
                        tr("Borrado de la barra.").into()
                    }
                });
                self.report(result);
            }
            Change::Rename(path) => {
                if let Some(group) = menu_layout::get(entries, &path).and_then(Entry::as_group) {
                    self.message = None;
                    self.form = Some(GroupForm {
                        path: Some(path),
                        name: group.name.clone(),
                        icon: group.icon.clone(),
                        focus: true,
                    });
                }
            }
        }
    }
}

/// Los grupos, con su ruta y su nombre (con el de los de encima delante):
/// adonde se puede mandar un elemento.
fn group_list(entries: &[Entry]) -> Vec<(Vec<usize>, String)> {
    fn walk(
        items: &[Entry],
        path: &mut Vec<usize>,
        prefix: &str,
        out: &mut Vec<(Vec<usize>, String)>,
    ) {
        for (index, entry) in items.iter().enumerate() {
            if let Some(group) = entry.as_group() {
                path.push(index);
                let title = format!("{prefix}{}", menu_bar::group_title(group));
                out.push((path.clone(), title.clone()));
                walk(&group.items, path, &format!("{title} ➡ "), out);
                path.pop();
            }
        }
    }
    let mut out = vec![];
    walk(entries, &mut vec![], "", &mut out);
    out
}

/// El texto de un elemento en el árbol (y lo que acompaña al puntero al
/// arrastrarlo), y si esta versión lo conoce.
fn entry_title(entry: &Entry) -> (String, bool) {
    match &entry.item {
        Item::Builtin(id) => match Builtin::from_id(id) {
            Some(builtin) => (tr(builtin.label()).to_string(), true),
            None => (format!("❔ {id}"), false),
        },
        Item::Action(id) => match menu_bar::action(id) {
            Some(info) => (info.title(), true),
            None => (format!("❔ {id}"), false),
        },
        Item::Group(group) => (menu_bar::group_title(group), true),
        Item::Separator => (tr("Separador").to_string(), true),
        Item::Unknown(value) => {
            let kind = value.get("tipo").and_then(|t| t.as_str()).unwrap_or("?");
            (format!("❔ {kind}"), false)
        }
    }
}

/// Lo que hace falta para pintar el árbol en un fotograma: las filas se
/// apuntan al pintarse (para arrastrar) y los cambios pedidos, para hacerlos
/// después.
struct TreeUi<'a> {
    layout: &'a MenuLayout,
    /// Los grupos, adonde se puede mandar un elemento.
    groups: Vec<(Vec<usize>, String)>,
    rows: Vec<Row>,
    changes: Vec<Change>,
}

impl TreeUi<'_> {
    /// Las filas de una lista (la barra o un grupo), con lo de dentro de
    /// los grupos debajo de cada uno, sangrado. `dimmed`: está dentro de un
    /// grupo oculto (no se ve aunque tenga la casilla marcada).
    fn list(&mut self, ui: &mut Ui, items: &[Entry], parent: &[usize], dimmed: bool) {
        for (index, entry) in items.iter().enumerate() {
            let mut path = parent.to_vec();
            path.push(index);
            self.row(ui, entry, &path, items.len(), dimmed);
            let Some(group) = entry.as_group() else {
                continue;
            };
            if group.items.is_empty() {
                let indent = ui.spacing().indent * path.len() as f32;
                let response = ui
                    .horizontal(|ui| {
                        ui.add_space(indent + ui.spacing().interact_size.y);
                        ui.weak(tr("(vacío: arrastra algo aquí)"));
                        ui.allocate_space(vec2(ui.available_width(), 0.0));
                    })
                    .response;
                self.rows.push(Row {
                    path: path.clone(),
                    rect: response.rect,
                    left: response.rect.left() + indent,
                    kind: RowKind::Empty,
                });
            }
            self.list(ui, &group.items, &path, dimmed || entry.hidden);
        }
    }

    /// Una fila: la casilla de mostrar, el nombre (se arrastra; con el
    /// botón derecho, su menú), qué es y, a la derecha, cambiar el nombre y
    /// borrar.
    fn row(&mut self, ui: &mut Ui, entry: &Entry, path: &[usize], siblings: usize, dimmed: bool) {
        let depth = path.len() - 1;
        let indent = ui.spacing().indent * depth as f32;
        let (title, known) = entry_title(entry);
        let is_group = entry.as_group().is_some();
        let is_settings = entry.as_builtin() == Some(Builtin::Settings);
        let deletable = entry.as_builtin().is_none();
        let changes = &mut self.changes;
        let response = ui.horizontal(|ui| {
            ui.add_space(indent);
            // La casilla: se ve o no. (Lo desconocido no se pinta igualmente.)
            if known {
                let mut shown = !entry.hidden;
                let checkbox = ui
                    .add_enabled(
                        !is_settings || entry.hidden,
                        egui::Checkbox::without_text(&mut shown),
                    )
                    .on_hover_text(tr("Mostrarlo en la barra"))
                    .on_disabled_hover_text(tr(
                        "⚙ Ajustes no se puede ocultar: es el camino de vuelta a este editor. Sí \
                         se puede meter en un grupo.",
                    ));
                if checkbox.changed() {
                    changes.push(Change::Hide(path.to_vec(), !shown));
                }
            } else {
                ui.add_space(ui.spacing().interact_size.y);
            }
            let mut text = RichText::new(&title);
            if is_group {
                text = text.strong();
            }
            if dimmed || entry.hidden || !known || entry.item == Item::Separator {
                text = text.weak();
            }
            if entry.item == Item::Separator {
                text = text.italics();
            }
            let label = ui.add(
                egui::Label::new(text)
                    .selectable(false)
                    .sense(Sense::click_and_drag()),
            );
            if label.hovered() && DragAndDrop::payload::<Dragged>(ui.ctx()).is_none() {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
            label.dnd_set_drag_payload(Dragged(path.to_vec()));
            // (Doble clic en un grupo: cambiarle el nombre.)
            if is_group && label.double_clicked() {
                changes.push(Change::Rename(path.to_vec()));
            }
            match &entry.item {
                _ if !known => {
                    ui.weak(tr("de otra versión: se conserva, pero no se pinta"));
                }
                Item::Action(_) => {
                    ui.weak(tr("acción"));
                }
                Item::Group(group) => {
                    ui.weak(match group.items.len() {
                        0 => tr("grupo · vacío").to_string(),
                        1 => tr("grupo · 1 elemento").to_string(),
                        n => trf!("grupo · {n} elementos", n),
                    });
                }
                _ => {}
            }
            if entry.hidden && known {
                ui.weak(tr("(oculto)"));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if deletable
                    && ui
                        .small_button("🗑")
                        .on_hover_text(if is_group {
                            tr("Borrar el grupo (lo de dentro queda en su lugar)")
                        } else {
                            tr("Quitarlo de la barra")
                        })
                        .clicked()
                {
                    changes.push(Change::Remove(path.to_vec()));
                }
                if is_group
                    && ui
                        .small_button("✏")
                        .on_hover_text(tr("Cambiar el nombre o el icono"))
                        .clicked()
                {
                    changes.push(Change::Rename(path.to_vec()));
                }
            });
            label
        });
        response
            .inner
            .context_menu(|ui| self.row_menu(ui, entry, path, siblings, known));
        self.rows.push(Row {
            path: path.to_vec(),
            rect: response.response.rect,
            left: response.response.rect.left() + indent,
            kind: if is_group {
                RowKind::Group
            } else {
                RowKind::Plain
            },
        });
    }

    /// El menú de una fila: subir, bajar, sacar del grupo, meter en otro,
    /// ocultar, cambiar el nombre y borrar.
    fn row_menu(
        &mut self,
        ui: &mut Ui,
        entry: &Entry,
        path: &[usize],
        siblings: usize,
        known: bool,
    ) {
        let (index, parent) = path.split_last().expect("ruta no vacía");
        // Los grupos donde cabe (no él mismo ni los suyos, ni donde ya está).
        let layout = self.layout;
        let targets: Vec<(Vec<usize>, String)> = self
            .groups
            .iter()
            .filter(|(group, _)| group != parent && layout.fits(Some(path), group).is_ok())
            .cloned()
            .collect();
        let changes = &mut self.changes;
        let mut pick = |change: Change, ui: &mut Ui| {
            changes.push(change);
            ui.close();
        };
        let to = |parent: &[usize], index: usize| Change::Move {
            from: path.to_vec(),
            parent: parent.to_vec(),
            index,
        };
        if ui
            .add_enabled(*index > 0, Button::new(tr("⬆ Mover arriba")))
            .clicked()
        {
            pick(to(parent, index - 1), ui);
        }
        if ui
            .add_enabled(index + 1 < siblings, Button::new(tr("⬇ Mover abajo")))
            .clicked()
        {
            pick(to(parent, index + 2), ui);
        }
        if let Some((group_index, grandparent)) = parent.split_last()
            && ui.button(tr("Sacar del grupo")).clicked()
        {
            pick(to(grandparent, group_index + 1), ui);
        }
        if !targets.is_empty() {
            ui.menu_button(tr("Meter en"), |ui| {
                for (group, title) in &targets {
                    if ui.button(title).clicked() {
                        pick(to(group, usize::MAX), ui);
                    }
                }
            });
        }
        ui.separator();
        let is_settings = entry.as_builtin() == Some(Builtin::Settings);
        if known && (entry.hidden || !is_settings) {
            let label = if entry.hidden {
                tr("Mostrar")
            } else {
                tr("Ocultar")
            };
            if ui.button(label).clicked() {
                pick(Change::Hide(path.to_vec(), !entry.hidden), ui);
            }
        }
        if entry.as_group().is_some() && ui.button(tr("✏ Cambiar el nombre o el icono…")).clicked()
        {
            pick(Change::Rename(path.to_vec()), ui);
        }
        if entry.as_builtin().is_none() && ui.button(tr("🗑 Borrar")).clicked() {
            pick(Change::Remove(path.to_vec()), ui);
        }
    }
}

/// Mientras se arrastra: dónde caería (una línea entre filas, o el grupo
/// resaltado), el nombre junto al puntero y, cerca de los bordes, los
/// ajustes desplazándose. Al soltar, el cambio de sitio.
fn drag_and_drop(
    ui: &mut Ui,
    layout: &MenuLayout,
    entries: &[Entry],
    rows: &[Row],
    end: Rect,
) -> Option<Change> {
    let ctx = ui.ctx().clone();
    let dragged: Arc<Dragged> = DragAndDrop::payload(&ctx)?;
    let from = dragged.0.clone();
    let pointer = ui.input(|i| i.pointer.latest_pos())?;
    let clip = ui.clip_rect();
    autoscroll(ui, clip, pointer);

    let spot = if !clip.contains(pointer) {
        None
    } else if pointer.y >= end.top() && pointer.y <= end.bottom() + 24.0 {
        Some(Spot::End)
    } else {
        let gap = ui.spacing().item_spacing.y / 2.0 + 0.5;
        rows.iter()
            .find(|r| r.rect.expand2(vec2(0.0, gap)).y_range().contains(pointer.y))
            .map(|row| {
                let t = (pointer.y - row.rect.top()) / row.rect.height().max(1.0);
                spot_in_row(row, t)
            })
    };
    let target = spot.as_ref().and_then(|spot| {
        let (parent, index) = spot.place(entries)?;
        layout.fits(Some(&from), &parent).ok()?;
        Some((parent, index))
    });

    // Lo que se ve.
    let accent = ui.visuals().hyperlink_color;
    let painter = ui.painter().clone();
    let line = |y: f32, left: f32| {
        let y = y.clamp(clip.top() + 3.0, clip.bottom() - 3.0);
        let right = rows.iter().map(|r| r.rect.right()).fold(left, f32::max);
        painter.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(2.0, accent));
        painter.circle_stroke(pos2(left + 3.0, y), 3.0, Stroke::new(1.5, accent));
    };
    let gap = ui.spacing().item_spacing.y / 2.0;
    let row_of =
        |path: &[usize], kind: RowKind| rows.iter().find(|r| r.path == path && r.kind == kind);
    if target.is_some() {
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        match spot.as_ref().expect("hay sitio") {
            Spot::Before(path) => {
                if let Some(row) = rows
                    .iter()
                    .find(|r| r.path == *path && r.kind != RowKind::Empty)
                {
                    line(row.rect.top() - gap, row.left);
                }
            }
            Spot::After(path) => {
                if let Some(row) = row_of(path, RowKind::Plain) {
                    line(row.rect.bottom() + gap, row.left);
                }
            }
            Spot::First(path) => {
                if let Some(row) = row_of(path, RowKind::Group) {
                    line(row.rect.bottom() + gap, row.left + ui.spacing().indent);
                }
            }
            Spot::Into(path) => {
                if let Some(row) = row_of(path, RowKind::Group) {
                    let rect = Rect::from_min_max(pos2(row.left, row.rect.top()), row.rect.max)
                        .expand(1.0);
                    painter.rect(
                        rect,
                        3.0,
                        ui.visuals().selection.bg_fill.gamma_multiply(0.35),
                        Stroke::new(1.5, accent),
                        StrokeKind::Inside,
                    );
                }
            }
            Spot::End => line(end.top() + 1.0, end.left()),
        }
    } else {
        ctx.set_cursor_icon(CursorIcon::NoDrop);
    }
    if let Some(entry) = menu_layout::get(entries, &from) {
        let (title, _) = entry_title(entry);
        egui::Area::new(Id::unique("godremote_menu_editor_drag"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pointer + vec2(16.0, 8.0))
            .interactable(false)
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.add(egui::Label::new(title).extend());
                });
            });
    }

    if !ui.input(|i| i.pointer.any_released()) {
        return None;
    }
    DragAndDrop::clear_payload(&ctx);
    let (parent, index) = target?;
    Some(Change::Move {
        from,
        parent,
        index,
    })
}

/// Cerca del borde de arriba o de abajo, lo de alrededor se desplaza solo,
/// más deprisa cuanto más cerca.
fn autoscroll(ui: &mut Ui, clip: Rect, pointer: Pos2) {
    if !clip.x_range().contains(pointer.x) {
        return;
    }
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

/// El botón del icono de un grupo: abre la rejilla de los que hay en la
/// letra en uso, y «Sin icono».
fn icon_picker(ui: &mut Ui, icon: &mut String) {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let shown = if icon.is_empty() {
        tr("Icono").to_string()
    } else {
        icon.clone()
    };
    let available: Vec<&str> = ICONS
        .iter()
        .copied()
        .filter(|candidate| ui.ctx().fonts_mut(|f| f.has_glyphs(&font, candidate)))
        .collect();
    ui.menu_button(shown, |ui| {
        if ui.button(tr("Sin icono")).clicked() {
            icon.clear();
            ui.close();
        }
        egui::Grid::new("menu_editor_icons").show(ui, |ui| {
            for (n, candidate) in available.iter().enumerate() {
                if ui
                    .selectable_label(icon == candidate, RichText::new(*candidate).size(16.0))
                    .clicked()
                {
                    *icon = candidate.to_string();
                    ui.close();
                }
                if n % 8 == 7 {
                    ui.end_row();
                }
            }
        });
    })
    .response
    .on_hover_text(tr("Un emoji o icono delante del nombre"));
}

/// Por qué no se ha podido hacer un cambio.
fn refusal_text(refusal: Refusal) -> String {
    match refusal {
        Refusal::SettingsStayVisible => tr(
            "⚙ Ajustes no se puede ocultar: es el camino de vuelta a este editor. Sí se puede \
             meter en un grupo.",
        )
        .into(),
        Refusal::BuiltinStays => {
            tr("Los botones de fábrica no se borran: quita su casilla para ocultarlos.").into()
        }
        Refusal::IntoItself => tr("Un grupo no puede ir dentro de sí mismo.").into(),
        Refusal::TooDeep => trf!("Como mucho, {n} niveles de grupos.", n = MAX_DEPTH),
        Refusal::TooMany => trf!("Como mucho, {n} elementos en la barra.", n = MAX_ENTRIES),
        Refusal::Gone => tr("La barra ha cambiado mientras tanto: vuelve a intentarlo.").into(),
    }
}

#[cfg(test)]
mod tests;
