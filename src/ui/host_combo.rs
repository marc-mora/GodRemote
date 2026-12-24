//! El desplegable de equipos con buscador, el mismo en todos los sitios en
//! los que se elige un equipo: los saltos, los túneles, las copias
//! programadas, los ficheros vigilados, los disparadores, el historial y el
//! nodo de Proxmox.
//!
//! Se escribe nada más abrirlo, y a la vista queda lo que cumple la
//! búsqueda, que es la del buscador del árbol ([`crate::tags::Query`]): por
//! nombre, dirección, usuario, carpeta, etiqueta o notas, y en el orden del
//! árbol. Las flechas mueven la marca, Intro elige y Escape lo cierra, y
//! ninguna de las tres llega a la ventana que está debajo.
//!
//! La lista se prepara al abrirlo y se guarda mientras siga abierto, y solo
//! se pintan las filas a la vista: hay quien tiene miles de equipos.

use std::hash::Hash;
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use uuid::Uuid;

use super::{chrome, notes_view, tags_view};
use crate::i18n::tr;
use crate::mask;
use crate::model::{Node, Protocol, Session, Tree};
use crate::tags::{self, Entry, Index, Query, Searchable};

#[cfg(test)]
pub(super) mod tests;

/// Ancho de la lista como poco: el botón puede ser más estrecho, pero en
/// cada fila tienen que caber el nombre y de dónde es.
const MIN_WIDTH: f32 = 440.0;
/// Filas a la vista; el resto, desplazando.
const MAX_ROWS: usize = 12;

/// Algo que se puede elegir. Lleva los nombres de verdad, que es por los que
/// se busca; con el modo presentación se tapan al pintarlos (véase
/// [`crate::mask`]).
#[derive(Debug, Clone)]
pub(super) struct Choice<K> {
    key: K,
    name: String,
    /// Tras el nombre y en tenue: la carpeta en la que está («Clientes /
    /// Acme»), `usuario@equipo` y las etiquetas, suyas y heredadas.
    folder: String,
    target: String,
    tags: Vec<String>,
    search: Searchable,
    /// Está siempre a la vista, se escriba lo que se escriba.
    fixed: bool,
}

impl<K> Choice<K> {
    /// Lo que solo tiene nombre, porque no es un equipo del árbol («Terminal
    /// local»).
    pub(super) fn named(key: K, name: &str) -> Self {
        Self {
            key,
            name: name.to_string(),
            folder: String::new(),
            target: String::new(),
            tags: vec![],
            search: Searchable::new([name], []),
            fixed: false,
        }
    }

    /// Lo que se puede elegir se escriba lo que se escriba («Todos los
    /// terminales»).
    pub(super) fn always(self) -> Self {
        Self {
            fixed: true,
            ..self
        }
    }

    /// Lo mismo con otra clave.
    pub(super) fn map<J>(self, key: impl FnOnce(K) -> J) -> Choice<J> {
        Choice {
            key: key(self.key),
            name: self.name,
            folder: self.folder,
            target: self.target,
            tags: self.tags,
            search: self.search,
            fixed: self.fixed,
        }
    }

    pub(super) fn key(&self) -> &K {
        &self.key
    }
}

impl Choice<Uuid> {
    fn host(entry: &Entry<'_>) -> Self {
        let name = entry.session.display_name();
        let target = target(entry);
        // Lo que se lee en la fila se encuentra, también escrito seguido
        // («ana@web-01»).
        let mut search = entry.search.clone();
        search.add_field(&target);
        Self {
            key: entry.session.id,
            // (Un equipo sin nombre ya se llama como su destino.)
            target: if target == name {
                String::new()
            } else {
                target
            },
            name,
            folder: entry.folder.clone(),
            tags: entry.tags().map(str::to_string).collect(),
            search,
            fixed: false,
        }
    }
}

/// `usuario@equipo`, con el usuario que le toque. El puerto, solo si no es el
/// de siempre: distingue a dos equipos que están tras la misma dirección.
fn target(entry: &Entry<'_>) -> String {
    let session = Session {
        username: entry.username.to_string(),
        ..entry.session.clone()
    };
    let target = session.target();
    let usual = match session.protocol {
        Protocol::Serial => return target,
        Protocol::Ftp => session.ftp.security.default_port(),
        other => other.default_port(),
    };
    match target.strip_suffix(&format!(":{usual}")) {
        Some(short) => short.to_string(),
        None => target,
    }
}

/// Los que tienen SSH (también los que se abren por SFTP): sirven de salto,
/// de túnel y de nodo.
pub(super) fn has_ssh(session: &Session) -> bool {
    session.protocol.is_ssh()
}

/// Un equipo ya elegido, para leerlo con el desplegable cerrado o en una
/// lista: su nombre, tapado si toca. `None` si no hay ninguno, si ya no está
/// en el árbol o si ha dejado de valer (ahora es de otro protocolo).
pub(super) fn name(
    tree: &Tree,
    id: Option<Uuid>,
    wanted: impl FnOnce(&Session) -> bool,
) -> Option<String> {
    let session = tree.resolved_session(id?).filter(wanted)?;
    Some(mask::names(&session.display_name()).into_owned())
}

/// Lo mismo con su destino: «web-01 (ana@10.0.0.1:22)».
pub(super) fn label(
    tree: &Tree,
    id: Option<Uuid>,
    wanted: impl FnOnce(&Session) -> bool,
) -> Option<String> {
    let session = tree.resolved_session(id?).filter(wanted)?;
    Some(format!(
        "{} ({})",
        mask::names(&session.display_name()),
        mask::target(&session.target())
    ))
}

/// Un equipo o una carpeta con las carpetas en las que está («Clientes /
/// Acme / web-01»), para leer cuál es el elegido. `None` si ya no está.
pub(super) fn path(tree: &Tree, id: Uuid) -> Option<String> {
    let name = match tree.find(id)? {
        Node::Folder(folder) => folder.name.clone(),
        Node::Session(session) => session.display_name(),
    };
    let above = tree.ancestors(tree.parent_of(id));
    let mut names: Vec<&str> = above.iter().rev().map(|f| f.name.as_str()).collect();
    names.push(&name);
    Some(names.join(" / "))
}

/// Los equipos del árbol que valen, en su orden.
pub(super) fn hosts(tree: &Tree, wanted: impl Fn(&Session) -> bool) -> Vec<Choice<Uuid>> {
    Index::build(tree)
        .entries
        .iter()
        .filter(|entry| wanted(entry.session))
        .map(Choice::host)
        .collect()
}

/// Las carpetas del árbol, en su orden, cada una con las etiquetas que llevan
/// sus equipos por estar en ella (las que da y las de las de encima).
pub(super) fn folders(tree: &Tree) -> Vec<Choice<Uuid>> {
    fn go(nodes: &[Node], path: &str, given: &[String], out: &mut Vec<Choice<Uuid>>) {
        for node in nodes {
            let Node::Folder(folder) = node else {
                continue;
            };
            let path = if path.is_empty() {
                folder.name.clone()
            } else {
                format!("{path} / {}", folder.name)
            };
            let mut tags = folder.defaults.tags.clone();
            tags::merge(&mut tags, given);
            out.push(Choice {
                key: folder.id,
                name: format!("📁 {path}"),
                folder: String::new(),
                target: String::new(),
                search: Searchable::new([path.as_str()], tags.iter().map(String::as_str)),
                tags: tags.clone(),
                fixed: false,
            });
            go(&folder.children, &path, &tags, out);
        }
    }
    let mut out = vec![];
    go(&tree.nodes, "", &[], &mut out);
    out
}

/// El desplegable, a falta de pintarlo.
pub(super) struct HostCombo<'a, S, K> {
    salt: S,
    width: f32,
    text: String,
    current: Option<&'a K>,
    empty: &'a str,
}

impl<'a, S, K> HostCombo<'a, S, K>
where
    S: Hash + std::fmt::Debug + Copy,
    K: Clone + PartialEq + Send + Sync + 'static,
{
    /// `text` es lo que se lee con él cerrado (ya tapado, si toca).
    pub(super) fn new(salt: S, width: f32, text: impl Into<String>) -> Self {
        Self {
            salt,
            width,
            text: text.into(),
            current: None,
            empty: tr("No hay equipos que elegir"),
        }
    }

    /// Lo que está elegido: al abrirlo, la marca empieza ahí.
    pub(super) fn current(self, current: Option<&'a K>) -> Self {
        Self { current, ..self }
    }

    /// Qué decir si no hay nada que elegir.
    pub(super) fn empty(self, empty: &'a str) -> Self {
        Self { empty, ..self }
    }

    /// Lo pinta y devuelve lo que se acabe de elegir. `choices` solo se
    /// pregunta al abrirlo.
    pub(super) fn show(
        self,
        ui: &mut egui::Ui,
        choices: impl FnOnce() -> Vec<Choice<K>>,
    ) -> Option<K> {
        let id = ui.make_persistent_id(self.salt).with("host_combo");
        swallow_held_key(ui, id);
        let popup = egui::ComboBox::from_id_salt(self.salt)
            .selected_text(self.text)
            .width(self.width)
            // (Cabe todo lo de dentro: lo que se desplaza es la lista, y el
            // campo no se va de la vista.)
            .height((MAX_ROWS + 4) as f32 * row_step(ui))
            // El de siempre se cierra con cualquier clic, también en el campo.
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| popup_ui(ui, id, self.current, self.empty, choices));
        match popup.inner {
            Some(picked) => {
                // Con el teclado, de vuelta al botón: se puede seguir desde
                // ahí (y otro Intro lo abre, no guarda la ficha).
                if held_key(ui, id).is_some() {
                    popup.response.request_focus();
                }
                picked
            }
            None => {
                ui.data_mut(|data| data.remove::<Open<K>>(id));
                None
            }
        }
    }
}

/// Alto de una fila con su separación.
fn row_step(ui: &egui::Ui) -> f32 {
    chrome::button_height(ui) + ui.spacing().item_spacing.y
}

/// La tecla con la que se acaba de cerrar, mientras siga pulsada.
fn held_key(ui: &egui::Ui, id: egui::Id) -> Option<egui::Key> {
    ui.data(|data| data.get_temp(id))
}

/// La tecla que lo cerró puede seguir pulsada, y repitiéndose: esas
/// repeticiones tampoco son para la ventana de debajo.
fn swallow_held_key(ui: &egui::Ui, id: egui::Id) {
    let Some(key) = held_key(ui, id) else {
        return;
    };
    if ui.input(|i| i.key_down(key)) {
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
    } else {
        ui.data_mut(|data| data.remove::<egui::Key>(id));
    }
}

/// Lo que se recuerda mientras está abierto.
#[derive(Clone)]
struct Open<K> {
    text: String,
    choices: Arc<Vec<Choice<K>>>,
    /// Las etiquetas de la lista, para ofrecerlas al escribir una.
    known: Arc<Vec<String>>,
    /// Dónde está lo ya elegido.
    current: Option<usize>,
    /// Lo que está a la vista: lo que cumple la búsqueda (y si es solo por
    /// sus notas, que hay que decirlo) y lo que está siempre.
    shown: Arc<Vec<(usize, bool)>>,
    /// Nada cumple la búsqueda.
    nothing: bool,
    /// La fila que elige Intro (de las que están a la vista).
    marked: Option<usize>,
    /// Hay que llevar la lista hasta la marcada.
    reveal: bool,
    /// Aún no se ha visto: el campo tiene que coger el foco.
    fresh: bool,
}

impl<K: Clone + PartialEq> Open<K> {
    fn new(choices: Vec<Choice<K>>, current: Option<&K>) -> Self {
        let known = tags::distinct(
            choices
                .iter()
                .flat_map(|choice| choice.tags.iter().map(String::as_str)),
        );
        let mut open = Self {
            text: String::new(),
            known: Arc::new(known),
            current: choices.iter().position(|c| Some(&c.key) == current),
            choices: Arc::new(choices),
            shown: Arc::default(),
            nothing: false,
            marked: None,
            reveal: false,
            fresh: true,
        };
        open.filter();
        open
    }

    /// Se queda con lo que cumple lo escrito y marca lo primero; sin nada
    /// escrito, lo que ya estuviera elegido.
    fn filter(&mut self) {
        let query = Query::parse(&self.text);
        let (mut shown, mut first) = (vec![], None);
        for (index, choice) in self.choices.iter().enumerate() {
            let found = query.finds(&choice.search);
            if found && first.is_none() {
                first = Some(shown.len());
            }
            if found || choice.fixed {
                shown.push((index, query.only_in_notes(&choice.search)));
            }
        }
        self.nothing = first.is_none();
        self.marked = if query.is_empty() {
            self.current
        } else {
            first
        };
        self.shown = Arc::new(shown);
        self.reveal = true;
    }

    fn step(&mut self, down: bool) {
        let last = self.shown.len().checked_sub(1);
        self.marked = match (self.marked, last) {
            (_, None) => None,
            (None, Some(last)) => Some(if down { 0 } else { last }),
            (Some(row), Some(last)) if down => Some((row + 1).min(last)),
            (Some(row), Some(_)) => Some(row.saturating_sub(1)),
        };
        self.reveal = true;
    }

    fn choice(&self, row: usize) -> Option<&Choice<K>> {
        self.choices.get(self.shown.get(row)?.0)
    }
}

fn popup_ui<K>(
    ui: &mut egui::Ui,
    id: egui::Id,
    current: Option<&K>,
    empty: &str,
    choices: impl FnOnce() -> Vec<Choice<K>>,
) -> Option<K>
where
    K: Clone + PartialEq + Send + Sync + 'static,
{
    // El primer fotograma es para medir: no se ve ni atiende a nada, y es
    // donde se prepara la lista.
    let measuring = ui.is_sizing_pass();
    let kept = (!measuring)
        .then(|| ui.data(|data| data.get_temp::<Open<K>>(id)))
        .flatten();
    let mut open = kept.unwrap_or_else(|| Open::new(choices(), current));
    let screen = ui.ctx().content_rect().width();
    ui.set_width(ui.available_width().max(MIN_WIDTH).min(screen - 32.0));

    // Las teclas se cogen antes de pintar el campo, que con Intro soltaría el
    // foco (la ficha de una carpeta lo tomaría por «Guardar»), y se atienden
    // después, cuando la lista ya es la de lo escrito. Con el foco en una de
    // las etiquetas que se ofrecen, Intro es para ella.
    let field = id.with("field");
    let ours = !measuring
        && ui
            .memory(|m| m.focused())
            .is_none_or(|focus| focus == field);
    let pressed = |key| {
        if ours {
            ui.input_mut(|i| i.count_and_consume_key(egui::Modifiers::NONE, key))
        } else {
            0
        }
    };
    let (down, up) = (pressed(egui::Key::ArrowDown), pressed(egui::Key::ArrowUp));
    let (enter, escape) = (pressed(egui::Key::Enter), pressed(egui::Key::Escape));

    let edit = ui.add(
        egui::TextEdit::singleline(&mut open.text)
            .id(field)
            .hint_text(tr("🔍 Equipo o #etiqueta…"))
            .desired_width(f32::INFINITY),
    );
    if !measuring && (open.fresh || ui.memory(|m| m.focused().is_none())) {
        edit.request_focus();
    }
    let top = ui.cursor().top();
    let known = open.known.clone();
    let completed = tags_view::completions_ui(ui, field, &mut open.text, || known.as_ref().clone());
    let taken = ui.cursor().top() - top;
    if edit.changed() || completed {
        open.filter();
    }
    for _ in 0..down {
        open.step(true);
    }
    for _ in 0..up {
        open.step(false);
    }
    let marked = open.marked.filter(|_| enter > 0);
    if escape > 0 || marked.is_some() {
        let key = if escape > 0 {
            egui::Key::Escape
        } else {
            egui::Key::Enter
        };
        ui.data_mut(|data| data.insert_temp(id, key));
        ui.close();
    }

    ui.add_space(2.0);
    let clicked = list_ui(ui, &mut open, taken, empty, measuring);
    if clicked.is_some() {
        ui.close();
    }
    let picked = clicked
        .or(marked.filter(|_| escape == 0))
        .and_then(|row| open.choice(row))
        .map(|choice| choice.key.clone());
    open.fresh &= measuring;
    ui.data_mut(|data| data.insert_temp(id, open));
    picked
}

/// La lista, con su propio desplazamiento. `taken` es lo que ocupan las
/// etiquetas que se ofrecen encima. Devuelve la fila que se pulse.
fn list_ui<K: Clone + PartialEq>(
    ui: &mut egui::Ui,
    open: &mut Open<K>,
    taken: f32,
    empty: &str,
    measuring: bool,
) -> Option<usize> {
    let spacing = ui.spacing().item_spacing.y;
    let row_height = chrome::button_height(ui);
    let step = row_height + spacing;
    // Siempre lo que ocupa la lista entera, menos lo que tenga encima: si
    // encogiera al escribir, egui no la dejaría volver a crecer y, si se abre
    // hacia arriba, el campo se movería de sitio.
    let rows = open.choices.len().clamp(1, MAX_ROWS) as f32;
    let screen = ui.ctx().content_rect().height();
    let height = (rows * step)
        .min(screen / 2.0)
        .max(rows.min(3.0) * step + taken)
        - taken
        - spacing;
    let size = egui::vec2(ui.available_width(), height);
    // Si no hay nada, se dice en una fila más.
    let total = open.shown.len() + usize::from(open.nothing);
    let mut clicked = None;
    ui.allocate_ui(size, |ui| {
        let mut area = egui::ScrollArea::vertical()
            .id_salt("choices")
            .max_height(height)
            .auto_shrink([false, false])
            .animated(false);
        if open.fresh {
            // Empieza en lo ya elegido, y no donde se quedó la vez anterior.
            let middle = open.marked.unwrap_or(0) as f32 * step - (height - row_height) / 2.0;
            let last = total as f32 * step - spacing - height;
            area = area.vertical_scroll_offset(middle.min(last).max(0.0));
        }
        area.show_rows(ui, row_height, total, |ui, visible| {
            let top = ui.max_rect().top() - visible.start as f32 * step;
            for row in visible {
                let shown = open.shown.get(row).copied();
                let Some((choice, (index, in_notes))) = open.choice(row).zip(shown) else {
                    ui.weak(if open.choices.is_empty() {
                        empty
                    } else {
                        tr("Nada coincide con lo escrito.")
                    });
                    continue;
                };
                let current = open.current == Some(index);
                let button = egui::Button::selectable(
                    open.marked == Some(row),
                    row_text(ui, choice, current, in_notes),
                )
                // (El tabulador no pasa por cada una de las filas.)
                .sense(egui::Sense::CLICK)
                .truncate();
                if ui.add(button).clicked() {
                    clicked = Some(row);
                }
            }
            if let Some(row) = open.marked.filter(|_| open.reveal && !measuring) {
                let corner = egui::pos2(ui.max_rect().left(), top + row as f32 * step);
                let rect = egui::Rect::from_min_size(corner, egui::vec2(1.0, row_height));
                ui.scroll_to_rect(rect, None);
            }
        });
    });
    open.reveal &= measuring;
    clicked
}

/// Una fila: el nombre y, en tenue, lo que dice cuál es. `in_notes`: ha
/// salido solo por sus notas, y es lo primero que se dice (lo del final se
/// puede cortar).
fn row_text<K>(ui: &egui::Ui, choice: &Choice<K>, current: bool, in_notes: bool) -> LayoutJob {
    let visuals = ui.visuals();
    let format = |color| TextFormat {
        font_id: egui::TextStyle::Button.resolve(ui.style()),
        color,
        ..Default::default()
    };
    let mut text = LayoutJob::default();
    let color = if current {
        visuals.strong_text_color()
    } else {
        visuals.text_color()
    };
    text.append(&mask::names(&choice.name), 0.0, format(color));
    let mut detail: Vec<String> = vec![
        notes_view::found_by_notes(in_notes).to_string(),
        mask::names(&choice.folder).into_owned(),
        mask::target(&choice.target).into_owned(),
    ];
    // (Una etiqueta puede llevar el nombre de un cliente, y no hay con qué
    // taparla: con el modo presentación no se enseña.)
    if !mask::on() {
        detail.push(tags::label(&choice.tags));
    }
    detail.retain(|part| !part.is_empty());
    if !detail.is_empty() {
        text.append(&detail.join(" · "), 10.0, format(visuals.weak_text_color()));
    }
    text
}
