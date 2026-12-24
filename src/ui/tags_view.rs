//! Lo que hay sobre el árbol de equipos para tenerlos a mano: el buscador
//! (por texto y por `#etiqueta`), los favoritos, los recientes y las vistas
//! guardadas («carpetas dinámicas»). Y el campo con el que la ficha de un
//! equipo o de una carpeta edita sus etiquetas.
//!
//! La lógica está en [`crate::tags`], [`crate::views`] y [`crate::recents`].

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use uuid::Uuid;

use super::{App, TreeAction, modal, tree_look_view};
use crate::damaged;
use crate::i18n::tr;
use crate::mask;
use crate::model::{Node, Session, Tree};
use crate::recents::{QuickHost, Recent, Recents};
use crate::tags::{self, Query, Scope};
use crate::ui::util::{masked_edit, masked_field};
use crate::views::{View, ViewStore};
use crate::{mark, trf};

/// Cómo se busca: tras el «?» que hay junto al buscador y en la ficha de una
/// vista.
const SEARCH_HELP: &str = mark!(
    "Palabras sueltas: se buscan en el nombre, la dirección, el usuario, la carpeta, las \
     etiquetas y las notas.\n\
     #etiqueta: solo los equipos que la tienen, suya o de su carpeta.\n\
     Varias condiciones se suman: deben cumplirse todas.\n\
     Ejemplo: #producción web"
);

/// Lo mismo, en una vista que no busca en las carpetas ni en las notas.
const SEARCH_HELP_OWN: &str = mark!(
    "Palabras sueltas: se buscan en el nombre, la dirección, el usuario y las etiquetas.\n\
     #etiqueta: solo los equipos que la tienen, suya o de su carpeta.\n\
     Varias condiciones se suman: deben cumplirse todas.\n\
     Ejemplo: #producción web"
);

/// Sugerencias de etiquetas que se ofrecen a la vez.
const MAX_SUGGESTIONS: usize = 10;

// Secciones de arriba del árbol (claves con las que se recuerda si están
// plegadas; las de las vistas son su identificador).
const FAVORITES: &str = "favoritos";
const RECENTS: &str = "recientes";

// ----------------------------------------------------------------------
// Etiquetas en las fichas
// ----------------------------------------------------------------------

/// Campo para editar las etiquetas de un equipo o de una carpeta: se
/// escriben seguidas, y debajo se ofrecen las que ya se usan en el árbol.
#[derive(Default)]
pub struct TagsField {
    text: String,
    /// Etiquetas a las que corresponde `text`.
    shown: Option<Vec<String>>,
}

impl TagsField {
    /// `parent`: la carpeta de la que hereda (para decir qué recibe de ella).
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        current: &mut Vec<String>,
        tree: &Tree,
        parent: Option<Uuid>,
        salt: &str,
        width: f32,
    ) {
        if self.shown.as_ref() != Some(current) {
            self.text = tags::join(current);
            self.shown = Some(current.clone());
        }
        ui.vertical(|ui| {
            ui.set_max_width(width);
            let id = ui.make_persistent_id((salt, "tags_field"));
            // Con el modo presentación, las que ya tiene no se enseñan hasta que
            // se pulsa el campo para cambiarlas: una etiqueta puede llevar el
            // nombre de un cliente, y no hay con qué taparla.
            let hidden =
                mask::on() && !self.text.trim().is_empty() && !ui.memory(|m| m.has_focus(id));
            let hint = if hidden {
                tr("Con el modo presentación no se enseñan.")
            } else {
                tr("producción, bbdd… (con comas o espacios)")
            };
            let edit = masked_edit(ui, id, &mut self.text, nothing, |ui, text| {
                let field = egui::TextEdit::singleline(text).id(id);
                ui.add(field.hint_text(hint).desired_width(width))
            });
            if edit.changed() {
                *current = tags::parse(&self.text);
                self.shown = Some(current.clone());
            }
            if edit.lost_focus() {
                // Queda escrito como se guarda.
                self.text = tags::rewrite(&self.text, current);
            }
            // (Tampoco las de los demás equipos ni las que le llegan de sus
            // carpetas.)
            if mask::on() {
                return;
            }
            // Las que ya se usan: las que completan la que se está
            // escribiendo o, si no, todas las que aún no tiene (tampoco por
            // sus carpetas).
            let from_folders = tags::inherited(tree, parent);
            let mut taken = current.clone();
            taken.extend(from_folders.iter().map(|(_, tag)| tag.clone()));
            let known = tags::known(tree);
            let (offered, replaces) = tags::suggestions(&self.text, &taken, &known);
            if !offered.is_empty() && current.len() < tags::MAX_TAGS {
                let mut chosen = None;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 2.0);
                    for tag in offered.iter().take(MAX_SUGGESTIONS) {
                        if ui
                            .small_button(format!("#{tag}"))
                            .on_hover_text(tr("Ya se usa en otros equipos: clic para ponérsela"))
                            .clicked()
                        {
                            chosen = Some(tag.to_string());
                        }
                    }
                    if offered.len() > MAX_SUGGESTIONS {
                        ui.weak("…");
                    }
                });
                if let Some(tag) = chosen {
                    tags::accept(&self.text, current, &tag, replaces);
                    self.text = format!("{}, ", tags::join(current));
                    self.shown = Some(current.clone());
                    caret_to_end(ui.ctx(), id, &self.text);
                }
            }
            // Lo que le llega de sus carpetas, agrupado por carpeta.
            let mut inherited: Vec<(String, Vec<String>)> = vec![];
            for (folder, tag) in from_folders {
                match inherited.iter_mut().find(|(known, _)| *known == folder) {
                    Some((_, list)) => list.push(tag),
                    None => inherited.push((folder, vec![tag])),
                }
            }
            for (folder, list) in inherited {
                ui.weak(trf!(
                    "De la carpeta «{folder}»: {tags}",
                    folder,
                    tags = tags::label(&list)
                ));
            }
        });
    }
}

/// Las filas de la ficha de un equipo: sus etiquetas y si es favorito. Va
/// dentro de la rejilla de dos columnas del formulario.
pub fn session_rows(
    ui: &mut egui::Ui,
    field: &mut TagsField,
    session: &mut Session,
    tree: &Tree,
    parent: Option<Uuid>,
    width: f32,
) {
    ui.label(tr("Etiquetas")).on_hover_text(tr(
        "Texto libre para buscar y agrupar equipos: en el buscador del árbol, #etiqueta \
         encuentra los que la llevan",
    ));
    field.ui(ui, &mut session.tags, tree, parent, "session", width);
    ui.end_row();
    ui.label("");
    ui.checkbox(&mut session.favorite, tr("⭐ Favorito"))
        .on_hover_text(tr(
            "Los favoritos se enseñan también arriba del árbol, siempre a mano",
        ));
    ui.end_row();
}

/// Lo que enseña el campo con las etiquetas tapadas.
fn nothing(_: &str) -> std::borrow::Cow<'_, str> {
    "".into()
}

/// Lleva el cursor de un campo de texto al final y le da el foco.
fn caret_to_end(ctx: &egui::Context, id: egui::Id, text: &str) {
    ctx.memory_mut(|memory| memory.request_focus(id));
    if let Some(mut state) = egui::TextEdit::load_state(ctx, id) {
        let end = egui::text::CCursor::new(text.chars().count());
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(end)));
        state.store(ctx, id);
    }
}

// ----------------------------------------------------------------------
// Etiquetas en los buscadores
// ----------------------------------------------------------------------

/// Bajo un buscador, las etiquetas que completan la que se está escribiendo
/// tras un «#»: pulsar una la pone. `field` es el campo, `text` lo escrito y
/// `known` las etiquetas que hay donde se busca (solo se pregunta si se está
/// escribiendo una). Devuelve si se ha puesto alguna. Con el modo
/// presentación no se ofrecen: pueden llevar el nombre de un cliente.
pub(super) fn completions_ui(
    ui: &mut egui::Ui,
    field: egui::Id,
    text: &mut String,
    known: impl FnOnce() -> Vec<String>,
) -> bool {
    if mask::on() || tags::fragment(text).is_none() {
        return false;
    }
    let known = known();
    let offered = tags::completions(text, &known);
    if offered.is_empty() {
        return false;
    }
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 2.0);
        for tag in offered.into_iter().take(MAX_SUGGESTIONS) {
            if ui.small_button(format!("#{tag}")).clicked() {
                chosen = Some(tag.to_string());
            }
        }
    });
    let Some(tag) = chosen else {
        return false;
    };
    *text = tags::complete(text, &tag);
    caret_to_end(ui.ctx(), field, text);
    true
}

/// El buscador del árbol, con su ayuda, las etiquetas que completan la que se
/// está escribiendo y, si se está buscando algo, el botón para guardar la
/// búsqueda como vista. Devuelve si se ha pulsado ese botón.
fn search_ui(ui: &mut egui::Ui, text: &mut String, known: impl FnOnce() -> Vec<String>) -> bool {
    let id = egui::Id::unique("tree_filter");
    let searching = !text.trim().is_empty();
    let mut save = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            search_help(ui);
            save = searching
                && ui
                    .button("💾")
                    .on_hover_text(tr(
                        "Guardar esta búsqueda como vista: una carpeta virtual, arriba \
                         del árbol, que se rellena sola con los equipos que la cumplan",
                    ))
                    .clicked();
            // (Sin leyenda al pasar el ratón: taparía lo encontrado.)
            // (Con el modo presentación, lo buscado se tapa al salir
            // del campo: suele ser el nombre de un cliente.)
            masked_edit(ui, id, text, mask::names, |ui, text| {
                ui.add(
                    egui::TextEdit::singleline(text)
                        .id(id)
                        .hint_text(tr("🔍 Equipo o #etiqueta…"))
                        .desired_width(f32::INFINITY),
                )
            });
        });
    });
    completions_ui(ui, id, text, known);
    save
}

/// El «?» que hay junto al buscador del árbol: al pulsarlo dice cómo se
/// busca, a un lado para no tapar lo encontrado, y se quita al pulsar fuera.
fn search_help(ui: &mut egui::Ui) {
    let button = ui.button("?");
    egui::Popup::from_toggle_button_response(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::RIGHT_START)
        .width(340.0)
        .show(|ui| {
            for line in tr(SEARCH_HELP).lines() {
                ui.label(line);
            }
        });
}

/// En el árbol, cuando nada cumple lo escrito (`query`).
pub(super) fn no_results(ui: &mut egui::Ui, query: &str) {
    ui.weak(tr("Sin resultados."));
    ui.weak(if Query::parse(query).tags.is_empty() {
        tr("También puedes buscar por #etiqueta.")
    } else {
        tr("Una #etiqueta tiene que estar escrita entera.")
    });
}

// ----------------------------------------------------------------------
// Etiquetas y favorito en las filas del árbol
// ----------------------------------------------------------------------

type Labels = Arc<HashMap<Uuid, String>>;

fn labels_id() -> egui::Id {
    egui::Id::unique("godremote_tag_labels")
}

/// Deja a mano, para este fotograma, las etiquetas de cada equipo (con las
/// de sus carpetas): las filas del árbol las enseñan al pasar el ratón.
fn publish_labels(ctx: &egui::Context, tree: &Tree) {
    let labels: Labels = Arc::new(tags::labels(tree));
    ctx.data_mut(|data| data.insert_temp(labels_id(), labels));
}

/// Línea con las etiquetas de un equipo para el texto que sale al pasar el
/// ratón por su fila; vacía si no tiene (o con el modo presentación, que no
/// las enseña).
pub(super) fn hover_tags(ui: &egui::Ui, id: Uuid) -> String {
    if mask::on() {
        return String::new();
    }
    ui.data(|data| data.get_temp::<Labels>(labels_id()))
        .and_then(|labels| labels.get(&id).cloned())
        .map(|tags| format!("\n{}", trf!("Etiquetas: {tags}", tags)))
        .unwrap_or_default()
}

/// Al pasar el ratón por una carpeta del árbol, las etiquetas que da a sus
/// equipos (si da alguna, y sin el modo presentación).
pub(super) fn folder_hover(header: &egui::Response, folder: &crate::model::Folder) {
    if !folder.defaults.tags.is_empty() && !mask::on() {
        header.clone().on_hover_text(trf!(
            "Etiquetas para sus equipos: {tags}",
            tags = tags::label(&folder.defaults.tags)
        ));
    }
}

/// Marca discreta, tras el nombre, de los equipos favoritos.
pub(super) fn star(session: &Session) -> &'static str {
    if session.favorite { " ⭐" } else { "" }
}

/// Las etiquetas de un equipo como remate de su línea en la paleta de
/// órdenes (« · #web #producción»), donde también se busca por ellas.
pub(super) fn palette_suffix(labels: &HashMap<Uuid, String>, id: Uuid) -> String {
    labels
        .get(&id)
        .map(|tags| format!(" · {tags}"))
        .unwrap_or_default()
}

/// Esa misma línea sin el remate: con el modo presentación se sigue buscando
/// por las etiquetas, pero no se enseñan (pueden llevar el nombre de un
/// cliente).
pub(super) fn without_palette_suffix(detail: &str) -> &str {
    detail.rfind(" · #").map_or(detail, |at| &detail[..at])
}

/// Entrada del menú contextual de un equipo para hacerlo favorito o dejar
/// de serlo.
pub(super) fn favorite_entry(ui: &mut egui::Ui, session: &Session, actions: &mut Vec<TreeAction>) {
    let label = if session.favorite {
        tr("Quitar de favoritos")
    } else {
        tr("⭐ Añadir a favoritos")
    };
    if ui.button(label).clicked() {
        actions.push(TreeAction::Organizer(Action::ToggleFavorite(session.id)));
        ui.close();
    }
}

/// Entrada del menú del hueco libre del árbol para crear una vista.
pub(super) fn new_view_entry(ui: &mut egui::Ui, actions: &mut Vec<TreeAction>) {
    if ui
        .button(tr("🔎 Nueva vista…"))
        .on_hover_text(tr(
            "Una búsqueda guardada con nombre: una carpeta virtual que se rellena sola con \
             los equipos que la cumplan",
        ))
        .clicked()
    {
        actions.push(TreeAction::Organizer(Action::NewView(String::new())));
        ui.close();
    }
}

// ----------------------------------------------------------------------
// Estado
// ----------------------------------------------------------------------

/// Lo que se pide desde las secciones de arriba del árbol o desde el menú
/// de un equipo.
pub(super) enum Action {
    ToggleFavorite(Uuid),
    /// Crear una vista, partiendo de esta búsqueda.
    NewView(String),
    EditView(Uuid),
    DeleteView(Uuid),
    /// Ejecutar una orden en los equipos de una vista.
    RunOnView(Uuid),
    /// Conectar con todos los equipos de una vista.
    ConnectAllOfView(Uuid),
    /// Abrir el panel de estado de los equipos de una vista.
    DashboardOfView(Uuid),
    /// Volver a abrir una conexión rápida reciente.
    ConnectQuick(QuickHost),
    /// Guardar en el árbol el destino de una conexión rápida.
    SaveQuick(QuickHost),
    ForgetRecent(Recent),
    ClearRecents,
}

/// Editor de una vista: su nombre y su búsqueda.
struct ViewEditor {
    /// Vista que se edita; `None` si es nueva.
    id: Option<Uuid>,
    name: String,
    query: String,
    /// Buscar también en las carpetas y en las notas ([`View::wide`]).
    wide: bool,
    focused: bool,
    error: Option<String>,
}

impl ViewEditor {
    /// Para crear una con esta búsqueda.
    fn new(query: String) -> Self {
        Self {
            id: None,
            name: String::new(),
            query,
            wide: true,
            focused: false,
            error: None,
        }
    }

    /// Para cambiar una que ya hay.
    fn of(view: &View) -> Self {
        Self {
            id: Some(view.id),
            name: view.name.clone(),
            wide: view.wide,
            ..Self::new(view.query.clone())
        }
    }

    /// La vista, como está ahora en el editor.
    fn view(&self) -> View {
        View {
            id: self.id.unwrap_or_else(Uuid::new_v4),
            name: self.name.clone(),
            query: self.query.clone(),
            wide: self.wide,
        }
    }
}

/// Vistas guardadas, recientes y lo que está abierto para editarlas.
pub(super) struct Organizer {
    views: ViewStore,
    /// Recientes y secciones plegadas: estado de este equipo.
    local: Recents,
    /// Hay recientes que faltan del árbol y pueden volver: ya no se olvidan
    /// hasta la próxima vez que se abra.
    keep_gone: bool,
    editor: Option<ViewEditor>,
    confirm_delete: Option<Uuid>,
    /// Se están reabriendo las pestañas de la última vez: no cuenta como
    /// conectarse ahora.
    pub(super) restoring: bool,
}

impl Organizer {
    pub(super) fn load() -> Self {
        let dir = crate::paths::data_dir();
        Self {
            views: damaged::open(&ViewStore::file(&dir), ViewStore::load),
            local: Recents::load(&Recents::file(&dir)),
            keep_gone: false,
            editor: None,
            confirm_delete: None,
            restoring: false,
        }
    }

    /// Olvida los recientes que ya no están en el árbol (borrados aquí o en
    /// otro equipo). Devuelve si había alguno. No los toca con el árbol vacío
    /// ni si pueden volver: los de un `sessions.json` que no se pudo leer, o
    /// que se apartó, no se han borrado.
    fn forget_gone(&mut self, tree: &Tree, sessions: &Path) -> bool {
        let gone = |id: Uuid| tree.session(id).is_none();
        let mut hosts = self.local.entries.iter().filter_map(|entry| match entry {
            Recent::Host(id) => Some(*id),
            Recent::Quick(_) => None,
        });
        if tree.nodes.is_empty() || self.keep_gone || !hosts.any(gone) {
            return false;
        }
        // (Solo se mira la carpeta si falta alguno: esto va en cada fotograma.)
        self.keep_gone = damaged::may_come_back(sessions);
        !self.keep_gone && self.local.prune(|id| !gone(id))
    }

    /// Con el modo presentación, apunta los nombres que solo están aquí: los
    /// de las vistas y los destinos de las conexiones rápidas.
    pub(super) fn learn_names(&self) {
        for view in &self.views.views {
            mask::learn_name(mask::Kind::View, view.title());
        }
        for entry in &self.local.entries {
            if let Recent::Quick(quick) = entry {
                mask::learn_name(mask::Kind::Host, &quick.host);
                mask::learn_name(mask::Kind::User, &quick.username);
            }
        }
    }

    /// Vuelve a leer las vistas del disco (las ha cambiado la
    /// sincronización o se ha restaurado una copia de seguridad).
    pub(super) fn reload_views(&mut self) {
        let file = ViewStore::file(&crate::paths::data_dir());
        if let Ok(views) = damaged::read(&file, ViewStore::load) {
            self.views = views;
        }
        self.confirm_delete = None;
    }

    /// Hay una vista a medio editar.
    pub(super) fn is_editing(&self) -> bool {
        self.editor.is_some()
    }

    /// Los equipos del árbol a los que se ha conectado últimamente, el más
    /// reciente primero (para el selector del explorador de ficheros).
    pub(super) fn recent_hosts(&self) -> Vec<Uuid> {
        self.local
            .entries
            .iter()
            .filter_map(|entry| match entry {
                Recent::Host(id) => Some(*id),
                Recent::Quick(_) => None,
            })
            .collect()
    }

    fn save_local(&self) {
        // Es una comodidad: si no se puede guardar, se pierde al salir.
        let _ = self.local.save(&Recents::file(&crate::paths::data_dir()));
    }

    fn save_views(&self) -> Result<(), String> {
        self.views
            .save(&ViewStore::file(&crate::paths::data_dir()))
            .map_err(|e| {
                trf!(
                    "No se pudieron guardar las vistas: {error}",
                    error = format!("{e:#}")
                )
            })
    }
}

// ----------------------------------------------------------------------
// Secciones de arriba del árbol
// ----------------------------------------------------------------------

/// Una sección plegable. Si está abierta lo decide quien llama (para
/// recordarlo): un clic en su cabecera se le devuelve en la respuesta.
fn section(
    ui: &mut egui::Ui,
    key: &str,
    open: bool,
    title: impl Into<egui::WidgetText>,
    body: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    egui::CollapsingHeader::new(title)
        .id_salt(("tree_section", key))
        .open(Some(open))
        .show(ui, body)
        .header_response
}

/// Fila de una conexión rápida reciente (no es un equipo del árbol).
fn quick_row(ui: &mut egui::Ui, quick: &QuickHost, actions: &mut Vec<TreeAction>) {
    let target = quick.target();
    let label = format!("{} {}", quick.protocol.icon(), mask::target(&target));
    let response = ui.selectable_label(false, label).on_hover_text(trf!(
        "Conexión rápida · {protocol}",
        protocol = quick.protocol.label()
    ));
    if response.double_clicked() {
        actions.push(TreeAction::Organizer(Action::ConnectQuick(quick.clone())));
    }
    response.context_menu(|ui| {
        if ui.button(tr("Conectar")).clicked() {
            actions.push(TreeAction::Organizer(Action::ConnectQuick(quick.clone())));
            ui.close();
        }
        if ui.button(tr("➕ Guardar como equipo…")).clicked() {
            actions.push(TreeAction::Organizer(Action::SaveQuick(quick.clone())));
            ui.close();
        }
        ui.separator();
        if ui.button(tr("Quitar de recientes")).clicked() {
            actions.push(TreeAction::Organizer(Action::ForgetRecent(Recent::Quick(
                quick.clone(),
            ))));
            ui.close();
        }
    });
}

/// Favoritos, recientes y vistas guardadas, encima del árbol. Las filas son
/// las mismas del árbol (doble clic conecta; el mismo menú).
pub(super) fn sections(
    ui: &mut egui::Ui,
    organizer: &mut Organizer,
    tree: &Tree,
    selected: Option<Uuid>,
    folders: &[(Uuid, String)],
    actions: &mut Vec<TreeAction>,
) {
    let mut changed = false;
    let mut any = false;

    let favorites = tags::favorites(tree);
    if !favorites.is_empty() {
        any = true;
        let open = organizer.local.is_open(FAVORITES, true);
        let header = section(ui, FAVORITES, open, tr("⭐ Favoritos"), |ui| {
            for session in &favorites {
                super::session_row(ui, session, selected, folders, actions);
            }
        });
        if header.clicked() {
            changed |= organizer.local.set_open(FAVORITES, !open, true);
        }
    }

    changed |= organizer.forget_gone(tree, &crate::paths::sessions_file());
    // (Los que faltan del árbol y pueden volver no se enseñan.)
    let shown: Vec<&Recent> = organizer
        .local
        .entries
        .iter()
        .filter(|entry| match entry {
            Recent::Host(id) => tree.session(*id).is_some(),
            Recent::Quick(_) => true,
        })
        .collect();
    if !shown.is_empty() {
        any = true;
        let open = organizer.local.is_open(RECENTS, true);
        let header = section(ui, RECENTS, open, tr("🕘 Recientes"), |ui| {
            for entry in shown {
                match entry {
                    Recent::Host(id) => {
                        if let Some(session) = tree.session(*id) {
                            super::session_row(ui, session, selected, folders, actions);
                        }
                    }
                    Recent::Quick(quick) => quick_row(ui, quick, actions),
                }
            }
        });
        header.context_menu(|ui| {
            if ui.button(tr("Vaciar la lista de recientes")).clicked() {
                actions.push(TreeAction::Organizer(Action::ClearRecents));
                ui.close();
            }
        });
        if header.clicked() {
            changed |= organizer.local.set_open(RECENTS, !open, true);
        }
    }

    if !organizer.views.views.is_empty() {
        any = true;
        for view in &organizer.views.views {
            let found = tree_look_view::of_view(ui.ctx(), view).unwrap_or_default();
            let key = view.id.to_string();
            let open = organizer.local.is_open(&key, false);
            let title = format!("🔎 {} ({})", mask::view(view.title()), found.len());
            let header = section(ui, &key, open, title, |ui| {
                if found.is_empty() {
                    ui.weak(tr("Ningún equipo cumple su búsqueda."));
                }
                for session in found.sessions(tree) {
                    super::found_row(ui, session, selected, folders, actions, &found);
                }
            });
            if header.clicked() {
                changed |= organizer.local.set_open(&key, !open, false);
            }
            header
                .on_hover_text(view_hover(view))
                .context_menu(|ui| view_menu(ui, view.id, found.len(), actions));
        }
    }

    if changed {
        organizer.save_local();
        ui.ctx().request_repaint();
    }
    if any {
        ui.separator();
    }
}

/// Al pasar el ratón por una vista, qué es y qué busca (menos con el modo
/// presentación: se busca por nombres y por etiquetas).
fn view_hover(view: &View) -> String {
    let mut text = if mask::on() {
        tr(
            "Vista guardada: enseña los equipos que cumplen su búsqueda, estén en la carpeta \
             que estén",
        )
        .to_string()
    } else {
        trf!(
            "Vista guardada: enseña los equipos que cumplen «{query}», estén en la \
             carpeta que estén",
            query = view.query
        )
    };
    // Con lo mismo en el buscador del árbol pueden salir más.
    if !view.wide {
        text.push('\n');
        text.push_str(tr(
            "No busca en las carpetas ni en las notas (se cambia en «Editar vista…»)",
        ));
    }
    text
}

/// Menú de una vista: las acciones de carpeta que tienen sentido en ella.
/// `hosts`: cuántos equipos la cumplen.
fn view_menu(ui: &mut egui::Ui, id: Uuid, hosts: usize, actions: &mut Vec<TreeAction>) {
    let mut push = |ui: &mut egui::Ui, action: Action| {
        actions.push(TreeAction::Organizer(action));
        ui.close();
    };
    if super::connect_all_view::menu_entry(ui, hosts) {
        push(ui, Action::ConnectAllOfView(id));
    }
    if ui
        .button(tr("▶ Ejecutar una orden en sus equipos…"))
        .on_hover_text(tr(
            "Lanza la misma orden en todos sus equipos SSH y recoge lo que \
             contesta cada uno",
        ))
        .clicked()
    {
        push(ui, Action::RunOnView(id));
    }
    if ui
        .button(tr("📊 Panel de estado"))
        .on_hover_text(tr(
            "Vigila a la vez todos sus equipos SSH: conexión, CPU, memoria, \
             disco y alertas",
        ))
        .clicked()
    {
        push(ui, Action::DashboardOfView(id));
    }
    ui.separator();
    if ui.button(tr("✏ Editar vista…")).clicked() {
        push(ui, Action::EditView(id));
    }
    if ui.button(tr("🗑 Eliminar vista…")).clicked() {
        push(ui, Action::DeleteView(id));
    }
}

// ----------------------------------------------------------------------
// Enganches con la aplicación
// ----------------------------------------------------------------------

impl App {
    /// El buscador del árbol (véase [`search_ui`]). También pinta los
    /// diálogos de las vistas.
    pub(super) fn organizer_top(&mut self, ui: &mut egui::Ui) {
        publish_labels(ui.ctx(), &self.tree);
        let tree = &self.tree;
        if search_ui(ui, &mut self.filter, || tags::known(tree)) {
            let put = self.net_filter.as_ref();
            let scope = super::net_profile_view::filter_scope(&self.filter, put);
            // La que se guarda reúne lo que se está viendo.
            self.org.editor = Some(ViewEditor {
                wide: scope == Scope::Everything,
                ..ViewEditor::new(self.filter.trim().to_string())
            });
        }
        self.view_editor_ui(ui.ctx());
        self.view_delete_ui(ui.ctx());
    }

    /// Hace lo que se ha pedido desde arriba del árbol o desde el menú de
    /// un equipo.
    pub(super) fn organizer_action(&mut self, action: Action) {
        match action {
            Action::ToggleFavorite(id) => {
                if let Some(Node::Session(session)) = self.tree.find_mut(id) {
                    session.favorite = !session.favorite;
                    self.save_tree();
                }
            }
            Action::NewView(query) => {
                self.org.editor = Some(ViewEditor::new(query));
            }
            Action::EditView(id) => {
                if let Some(view) = self.org.views.get(id) {
                    self.org.editor = Some(ViewEditor::of(view));
                }
            }
            Action::DeleteView(id) => self.org.confirm_delete = Some(id),
            Action::RunOnView(id) => {
                if let Some(view) = self.org.views.get(id) {
                    self.fleet_window = Some(super::FleetWindow::for_view(view.clone()));
                }
            }
            Action::ConnectAllOfView(id) => {
                if let Some(view) = self.org.views.get(id).cloned() {
                    self.open_connect_all(crate::connect_all::Source::View(view));
                }
            }
            Action::DashboardOfView(id) => {
                if let Some(view) = self.org.views.get(id) {
                    self.dashboard_window = Some(super::dashboard_view::DashboardWindow::for_view(
                        view.clone(),
                    ));
                }
            }
            Action::ConnectQuick(quick) => self.connect(quick.session(), None),
            Action::SaveQuick(quick) => {
                let mut editor = self.new_session(None);
                editor.session = quick.session();
                self.editor = Some(editor);
            }
            Action::ForgetRecent(entry) => {
                if self.org.local.remove(&entry) {
                    self.org.save_local();
                }
            }
            Action::ClearRecents => {
                if self.org.local.clear() {
                    self.org.save_local();
                }
            }
        }
    }

    /// Anota en los recientes el equipo al que se va a conectar: el del
    /// árbol o, si no está en él, el destino de la conexión rápida.
    pub(super) fn note_recent(&mut self, session: &Session) {
        if self.org.restoring {
            return;
        }
        let entry = if self.tree.session(session.id).is_some() {
            Recent::Host(session.id)
        } else if let Some(quick) = QuickHost::of(session) {
            Recent::Quick(quick)
        } else {
            return;
        };
        if self.org.local.note(entry) {
            self.org.save_local();
        }
    }

    /// Los equipos que se acaban de borrar del árbol dejan de estar entre
    /// los recientes (de los favoritos salen solos: iba en su ficha).
    pub(super) fn forget_recents(&mut self, ids: &[Uuid]) {
        if self.org.local.forget(ids) {
            self.org.save_local();
        }
    }

    fn view_editor_ui(&mut self, ctx: &egui::Context) {
        let Some(editor) = &mut self.org.editor else {
            return;
        };
        let mut save = false;
        let mut cancel = false;
        let title = if editor.id.is_some() {
            tr("Editar vista")
        } else {
            tr("Nueva vista")
        };
        let matching = tree_look_view::of_view(ctx, &editor.view()).map_or(0, |found| found.len());
        egui::Modal::new(egui::Id::unique("view_editor")).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(440.0);
            ui.heading(title);
            ui.add_space(4.0);
            egui::Grid::new("view_editor_grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label(tr("Nombre"));
                    let name = masked_field(ui, &mut editor.name, mask::view, |field| {
                        field
                            .hint_text(tr("p. ej. Todo producción"))
                            .desired_width(340.0)
                    });
                    if !editor.focused {
                        // (El nombre de una que ya existe no se destapa solo.)
                        if editor.id.is_none() || !mask::on() {
                            name.request_focus();
                        }
                        editor.focused = true;
                    }
                    ui.end_row();
                    ui.label(tr("Búsqueda"));
                    masked_field(ui, &mut editor.query, mask::names, |field| {
                        field
                            .hint_text(tr("p. ej. #producción web"))
                            .desired_width(340.0)
                    });
                    ui.end_row();
                });
            ui.add_space(4.0);
            ui.checkbox(
                &mut editor.wide,
                tr("Buscar también en las carpetas y en las notas"),
            )
            .on_hover_text(tr(
                "En el nombre de la carpeta de cada equipo, en el usuario que le da y en sus \
                 notas. Las vistas guardadas con la 0.15 no miraban ahí, y siguen igual \
                 mientras no lo marques.",
            ));
            ui.add_space(4.0);
            ui.weak(tr(if editor.wide {
                SEARCH_HELP
            } else {
                SEARCH_HELP_OWN
            }));
            ui.add_space(4.0);
            if !Query::parse(&editor.query).is_empty() {
                ui.label(trf!("Ahora la cumplen {n} equipo(s).", n = matching));
            }
            ui.weak(tr(
                "La vista solo enseña los equipos: siguen en sus carpetas, y entran o salen \
                 de ella solos cuando cambian.",
            ));
            if let Some(error) = &editor.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.separator();
            let enter = modal::pressed(ui, egui::Key::Enter);
            ui.horizontal(|ui| {
                if ui.button(tr("Guardar")).clicked() || enter {
                    save = true;
                }
                if ui.button(tr("Cancelar")).clicked() || modal::pressed(ui, egui::Key::Escape) {
                    cancel = true;
                }
            });
        });
        if save {
            if Query::parse(&editor.query).is_empty() {
                editor.error = Some(tr("Escribe qué busca la vista: palabras o #etiquetas").into());
                return;
            }
            let view = editor.view();
            let (id, is_new) = (view.id, editor.id.is_none());
            if !self.org.views.upsert(view) {
                editor.error = Some(trf!(
                    "No caben más vistas (máximo {max})",
                    max = crate::views::MAX_VIEWS
                ));
                return;
            }
            self.org.editor = None;
            match self.org.save_views() {
                Ok(()) => {
                    let name = self
                        .org
                        .views
                        .get(id)
                        .map(|view| mask::view(view.title()).into_owned())
                        .unwrap_or_default();
                    self.notify(trf!("Vista «{name}» guardada", name), false);
                }
                Err(e) => self.notify(e, true),
            }
            if is_new {
                // Que se vea: sin búsqueda en curso y con la vista abierta.
                self.filter.clear();
                self.org.local.set_open(&id.to_string(), true, false);
                self.org.save_local();
            }
        } else if cancel {
            self.org.editor = None;
        }
    }

    fn view_delete_ui(&mut self, ctx: &egui::Context) {
        let Some(id) = self.org.confirm_delete else {
            return;
        };
        let Some(view) = self.org.views.get(id) else {
            self.org.confirm_delete = None;
            return;
        };
        let name = mask::view(view.title()).into_owned();
        let mut delete = false;
        let mut close = false;
        egui::Modal::new(egui::Id::unique("confirm_delete_view")).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(400.0);
            ui.heading(tr("Eliminar vista"));
            ui.label(trf!(
                "Se eliminará la vista «{name}». Sus equipos no se tocan: la vista solo los \
                 enseñaba.",
                name
            ));
            ui.horizontal(|ui| {
                if ui
                    .button(egui::RichText::new(tr("Eliminar")).color(ui.visuals().error_fg_color))
                    .clicked()
                {
                    delete = true;
                }
                if ui.button(tr("Cancelar")).clicked() || modal::pressed(ui, egui::Key::Escape) {
                    close = true;
                }
            });
        });
        if delete {
            self.org.views.remove(id);
            self.org.confirm_delete = None;
            if let Err(e) = self.org.save_views() {
                self.notify(e, true);
            }
            // Ya no hay sección cuyo plegado recordar.
            if self.org.local.set_open(&id.to_string(), false, false) {
                self.org.save_local();
            }
        } else if close {
            self.org.confirm_delete = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::host_combo::tests::Screen;

    const HINT: &str = "🔍 Equipo o #etiqueta…";
    /// Con lo que empieza la ayuda.
    const HELP: &str = "Palabras sueltas";
    const LEGEND: &str = "Guardar esta búsqueda como vista";

    /// Lo que un perfil de red pone en el buscador con su vista se busca
    /// donde lo busca ella; en cuanto el usuario escribe, en todo.
    #[test]
    fn what_a_network_profile_puts_is_searched_like_its_view() {
        use crate::ui::net_profile_view::filter_scope;
        let put = ("prod".to_string(), Scope::Own);
        assert_eq!(filter_scope("prod", Some(&put)), Scope::Own);
        assert_eq!(filter_scope("prod web", Some(&put)), Scope::Everything);
        assert_eq!(filter_scope("prod", None), Scope::Everything);
    }

    /// El buscador en un panel de este ancho, con lo escrito y las veces que
    /// se ha pedido guardarlo como vista.
    fn searcher(width: f32) -> Screen<(String, usize)> {
        let state = (String::new(), 0);
        Screen::sized(egui::vec2(800.0, 500.0), state, move |(text, saved), ui| {
            ui.set_width(width);
            let known = || vec!["preproducción".into(), "producción".into(), "web".into()];
            *saved += usize::from(search_ui(ui, text, known));
            ui.label("lo encontrado");
        })
    }

    /// La leyenda del buscador tapaba lo que se estaba buscando.
    #[test]
    fn nothing_covers_what_is_being_searched() {
        let mut screen = searcher(220.0);
        let field = screen.rect_of(HINT).center();
        screen.rest_on(field);
        assert_eq!(screen.texts(), ["?", HINT, "lo encontrado"]);
        screen.click_at(field);
        screen.write("correo");
        screen.rest_on(field);
        assert_eq!(screen.texts(), ["?", "💾", "correo", "lo encontrado"]);
        // (La de un botón sí sale: el puntero lleva quieto lo que hace falta.)
        screen.rest_on(screen.rect_of("💾").center());
        assert!(screen.sees(LEGEND));
    }

    #[test]
    fn the_help_is_behind_its_button_and_to_one_side() {
        let mut screen = searcher(220.0);
        screen.click("?");
        // A la derecha del panel: ni tapa el buscador ni lo que hay debajo.
        assert!(screen.rect_of(HELP).left() > 220.0);
        for line in ["#etiqueta: ", "Varias condiciones", "Ejemplo: "] {
            assert!(screen.sees(line), "{line}");
        }
        // Pulsar en ella no la quita; fuera, sí.
        screen.click(HELP);
        assert!(screen.sees(HELP));
        screen.click("lo encontrado");
        assert!(!screen.sees(HELP));
        // Y el mismo botón, o Escape, también.
        screen.click("?");
        screen.click("?");
        assert!(!screen.sees(HELP));
        screen.click("?");
        screen.key(egui::Key::Escape);
        assert!(!screen.sees(HELP));
    }

    #[test]
    fn a_tag_half_typed_is_completed_in_the_search() {
        let mut screen = searcher(220.0);
        let help = screen.rect_of("?");
        screen.click(HINT);
        screen.write("web #pro");
        assert!(screen.sees("#producción") && !screen.sees("#web"));
        screen.click("#producción");
        // Y se sigue escribiendo a continuación.
        screen.write("correo");
        assert_eq!(screen.state, ("web #producción correo".to_string(), 0));
        // El de guardarla como vista sale al lado, y el «?» no se mueve.
        assert_eq!(screen.rect_of("?"), help);
        screen.click("💾");
        assert_eq!(screen.state.1, 1);
    }

    /// Con el panel tan estrecho como deja ponerlo la aplicación, cabe todo.
    #[test]
    fn the_search_fits_in_a_narrow_panel() {
        let mut screen = searcher(160.0);
        screen.click(HINT);
        screen.write("un nombre muy largo que no cabe en el campo ni de lejos #pr");
        for text in ["?", "💾", "#producción", "#preproducción"] {
            let rect = screen.rect_of(text);
            assert!(
                rect.left() >= 0.0 && rect.right() <= 160.0,
                "{text}: {rect}"
            );
        }
    }

    #[test]
    fn without_results_the_tags_are_remembered() {
        let says = |query: &'static str| {
            let screen = Screen::new((), move |_, ui| no_results(ui, query));
            screen.texts().join("\n")
        };
        assert_eq!(
            says("corro"),
            "Sin resultados.\nTambién puedes buscar por #etiqueta."
        );
        // (Ya la está buscando: a medias no la lleva nadie.)
        assert_eq!(
            says("correo #produ"),
            "Sin resultados.\nUna #etiqueta tiene que estar escrita entera."
        );
    }

    /// Los recientes de un equipo borrado se olvidan, pero no los de un
    /// fichero que se apartó: se puede recuperar.
    #[test]
    fn the_recents_of_a_damaged_tree_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = dir.path().join("sessions.json");
        let open = || Organizer {
            views: ViewStore::default(),
            local: Recents {
                entries: vec![Recent::Host(Uuid::new_v4())],
                ..Default::default()
            },
            keep_gone: false,
            editor: None,
            confirm_delete: None,
            restoring: false,
        };
        std::fs::write(&sessions, "{ a medias").unwrap();
        let mut tree = damaged::open(&sessions, Tree::load);
        let mut organizer = open();
        assert!(!organizer.forget_gone(&tree, &sessions));
        // Se guarda otro equipo, y el fichero dañado se aparta.
        tree.upsert_session(None, Session::default());
        tree.save(&sessions).unwrap();
        for organizer in [&mut organizer, &mut open()] {
            assert!(!organizer.forget_gone(&tree, &sessions));
            assert_eq!(organizer.local.entries.len(), 1);
        }
        // Sin copias, lo que falta es que se ha borrado.
        for copy in damaged::copies(dir.path()) {
            std::fs::remove_file(dir.path().join(copy)).unwrap();
        }
        let mut organizer = open();
        assert!(!organizer.forget_gone(&Tree::default(), &sessions));
        assert!(organizer.forget_gone(&tree, &sessions));
        assert!(organizer.local.entries.is_empty());
        assert!(!organizer.forget_gone(&tree, &sessions));
    }

    /// Una vista guardada enseña también lo que solo está en las notas, y
    /// dice cuál es.
    #[test]
    fn a_saved_view_says_who_is_there_only_by_its_notes() {
        use crate::ui::host_combo::tests::{note, sample};

        crate::mask::plain_mode(|| {
            let mut tree = sample();
            note(&mut tree, "correo", "Está detrás de la tienda de Acme");
            let view = View::new("Acme", "acme");
            let mut local = Recents::default();
            local.set_open(&view.id.to_string(), true, false);
            let organizer = Organizer {
                views: ViewStore { views: vec![view] },
                local,
                keep_gone: false,
                editor: None,
                confirm_delete: None,
                restoring: false,
            };
            let screen = Screen::new((organizer, tree, vec![]), |state, ui| {
                let (organizer, tree, actions) = state;
                tree_look_view::publish(ui.ctx(), tree, false);
                sections(ui, organizer, tree, None, &[], actions);
            });
            assert!(screen.sees("🔎 Acme (3)"), "{:?}", screen.texts());
            for name in ["tienda", "mostrador", "correo"] {
                assert!(screen.sees(name), "{name}");
            }
            // Solo uno, y es el del correo.
            let texts = screen.texts();
            assert_eq!(texts.iter().filter(|t| **t == "en las notas").count(), 1);
            let mark = screen.rect_of("en las notas").center().y;
            assert!(screen.rect_of("correo").y_range().contains(mark));
        });
    }

    /// Una vista de la 0.15 reúne lo de siempre, aunque lo mismo en el
    /// buscador del árbol dé más, y lo dice al pasar el ratón.
    #[test]
    fn a_view_from_0_15_shows_its_hosts_and_says_where_it_looks() {
        use crate::ui::host_combo::tests::sample;

        crate::mask::plain_mode(|| {
            let old = View {
                wide: false,
                ..View::new("Web", "acme")
            };
            let new = View::new("Web nueva", "acme");
            let organizer = Organizer {
                views: ViewStore {
                    views: vec![old.clone(), new],
                },
                local: Recents::default(),
                keep_gone: false,
                editor: None,
                confirm_delete: None,
                restoring: false,
            };
            let state = (organizer, sample(), vec![]);
            let mut screen = Screen::new(state, |state, ui| {
                let (organizer, tree, actions) = state;
                tree_look_view::publish(ui.ctx(), tree, false);
                sections(ui, organizer, tree, None, &[], actions);
            });
            // «Acme» es una carpeta: la 0.15 no miraba ahí.
            assert!(screen.sees("🔎 Web (0)"), "{:?}", screen.texts());
            assert!(screen.sees("🔎 Web nueva (2)"), "{:?}", screen.texts());
            const NOTE: &str = "No busca en las carpetas ni en las notas";
            screen.rest_on(screen.rect_of("🔎 Web (0)").center());
            assert!(screen.texts().iter().any(|text| text.contains(NOTE)));
            screen.rest_on(screen.rect_of("🔎 Web nueva (2)").center());
            assert!(!screen.texts().iter().any(|text| text.contains(NOTE)));

            // Cambiarle solo el nombre la deja como estaba.
            let mut editor = ViewEditor::of(&old);
            assert_eq!(editor.view(), old);
            editor.name = "Otro nombre".into();
            assert_eq!(
                editor.view(),
                View {
                    name: "Otro nombre".into(),
                    ..old
                }
            );
            // Las que se crean buscan donde lo hace el árbol.
            assert!(ViewEditor::new("acme".into()).view().wide);
        });
    }

    #[test]
    fn palette_lines_carry_the_tags() {
        let id = Uuid::new_v4();
        let labels = HashMap::from([(id, "#web #producción".to_string())]);
        assert_eq!(palette_suffix(&labels, id), " · #web #producción");
        assert_eq!(palette_suffix(&labels, Uuid::new_v4()), "");
        // La paleta busca en esa línea: `#etiqueta` exige la etiqueta entera.
        let line = format!(
            "Producción / web-01 SSH · u@h:22{}",
            palette_suffix(&labels, id)
        );
        assert!(crate::palette::score("#producción", &line).is_some());
        assert!(crate::palette::score("#web web-01", &line).is_some());
        assert!(crate::palette::score("#prod", &line).is_none());
        assert!(crate::palette::score("produ", &line).is_some());
    }

    #[test]
    fn favorites_show_a_discreet_mark() {
        let mut session = Session::default();
        assert_eq!(star(&session), "");
        session.favorite = true;
        assert_eq!(star(&session), " ⭐");
    }
}
