//! Elegir en la ficha la contraseña ya guardada de otro equipo o carpeta
//! (véase [`crate::credentials::reuse`]):
//!
//! - en el selector «Credencial del baúl», debajo de las credenciales con
//!   nombre, la sección «Guardadas en otros equipos», con buscador;
//! - al elegir una, se decide: convertirla en credencial con nombre
//!   compartida (lo de fábrica) o copiar solo la contraseña;
//! - en el visor del baúl, «Convertir en credencial…» en la fila de la
//!   contraseña de un equipo o carpeta.
//!
//! Nunca se enseña el secreto. Lo que convierte se guarda en el baúl y en el
//! árbol en el momento (no al guardar la ficha), en el orden que explica
//! [`crate::credentials::reuse`].

use std::collections::BTreeMap;

use uuid::Uuid;
use zeroize::Zeroizing;

use super::super::keepass_view::Purpose;
use super::super::tags_view::completions_ui;
use super::super::{notes_view, tree_look_view};
use crate::credentials::reuse::{self, Candidate, Converted};
use crate::credentials::{self, Credential};
use crate::i18n::tr;
use crate::mask;
use crate::model::{Session, Tree};
use crate::tags::{self, Query, Searchable};
use crate::theme::{error_color, ok_color, warn_color};
use crate::trf;
use crate::vault::Vault;

/// A partir de cuántas entradas el selector lleva buscador.
const SEARCH_FROM: usize = 8;

/// Lo más alto que se hace el selector.
pub(super) const POPUP_HEIGHT: f32 = 380.0;

/// Guarda el árbol donde lo guarda la aplicación.
fn save_tree(tree: &Tree) -> anyhow::Result<()> {
    tree.save(&crate::paths::sessions_file())
}

/// Lo de otros equipos que se puede elegir.
pub(super) fn others(tree: &Tree, vault: &Vault, own: Option<Uuid>) -> Vec<Candidate> {
    reuse::candidates(tree, vault, own, crate::share::is_shared)
}

/// Una fila del selector: el nombre y, más tenue, de qué es.
fn row_text(ui: &egui::Ui, name: &str, detail: &str) -> egui::WidgetText {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let mut job = egui::text::LayoutJob::default();
    job.append(
        name,
        0.0,
        egui::TextFormat::simple(font.clone(), ui.visuals().text_color()),
    );
    if !detail.is_empty() {
        job.append(
            detail,
            10.0,
            egui::TextFormat::simple(font, ui.visuals().weak_text_color()),
        );
    }
    job.into()
}

/// De qué es una contraseña de otro equipo, en pocas palabras.
fn detail(candidate: &Candidate) -> String {
    let what = if candidate.folder {
        match candidate.heirs.len() {
            0 => tr("carpeta").to_string(),
            1 => tr("carpeta; la hereda 1 equipo").to_string(),
            n => trf!("carpeta; la heredan {n} equipos", n),
        }
    } else if candidate.target == candidate.name {
        // (Sin nombre: ya se nombra por `usuario@host`.)
        String::new()
    } else {
        mask::target(&candidate.target).into_owned()
    };
    match (candidate.passphrase, what.is_empty()) {
        (false, _) => what,
        (true, true) => tr("passphrase de la clave").to_string(),
        (true, false) => trf!("{what} · passphrase de la clave", what),
    }
}

fn icon(candidate: &Candidate) -> &'static str {
    if candidate.folder { "📁" } else { "🖥" }
}

/// La elegida, con el nombre y el usuario de la credencial que se crearía.
struct Choice {
    candidate: Candidate,
    name: String,
    username: String,
    error: Option<String>,
}

impl Choice {
    fn new(candidate: Candidate) -> Self {
        Self {
            name: candidate.proposed.clone(),
            username: candidate.username.clone(),
            candidate,
            error: None,
        }
    }

    /// «Contraseña de «web-01»».
    fn heading(&self) -> String {
        let name = mask::names(&self.candidate.name);
        match (self.candidate.folder, self.candidate.passphrase) {
            (false, false) => trf!("Contraseña de «{name}»", name),
            (false, true) => trf!("Passphrase de «{name}»", name),
            (true, false) => trf!("Contraseña de la carpeta «{name}»", name),
            (true, true) => trf!("Passphrase de la carpeta «{name}»", name),
        }
    }

    /// Nombre y usuario de la credencial.
    fn fields_ui(&mut self, ui: &mut egui::Ui, salt: &str) {
        egui::Grid::new(("credential_reuse_fields", salt))
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.label(tr("Nombre de la credencial"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .char_limit(credentials::MAX_NAME)
                        .desired_width(170.0),
                );
                ui.end_row();
                ui.label(tr("Usuario"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.username)
                        .char_limit(credentials::MAX_NAME)
                        .hint_text(tr("opcional"))
                        .desired_width(170.0),
                );
                ui.end_row();
            });
    }
}

/// Lo pedido en la ficha, que se hace con el baúl y el árbol.
enum Action {
    Convert,
    Copy,
}

/// Lo que la ficha hace con lo elegido.
pub enum Reused {
    /// Usar esta credencial (la de siempre o la recién convertida).
    Credential(Uuid),
    /// Guardar esta copia como contraseña (o passphrase) propia.
    Copy(Zeroizing<String>),
}

/// Para el selector de la ficha: el árbol, de quién es la ficha y el estado.
pub struct ReuseContext<'a> {
    pub tree: &'a Tree,
    /// El equipo o la carpeta de la ficha (`None`: una carpeta nueva).
    pub own: Option<Uuid>,
    pub picker: &'a mut ReusePicker,
}

/// «Guardadas en otros equipos» en la ficha de un equipo o de una carpeta.
#[derive(Default)]
pub struct ReusePicker {
    /// Lo que se busca en el selector.
    filter: String,
    /// Lo que ocupa el selector sin buscar nada.
    height: f32,
    /// La elegida, pendiente de convertir o copiar.
    chosen: Option<Choice>,
    /// Lo pedido, para quien tiene el baúl y el árbol ([`Self::apply`]).
    requested: Option<(Action, Purpose)>,
    /// Resultado de lo último (texto, es error).
    message: Option<(String, bool)>,
    /// La copia hecha (de quién y el valor), para decirlo junto al campo
    /// mientras siga ahí.
    copied: Option<(String, Zeroizing<String>)>,
    /// Conversiones hechas: la aplicación pone al día las pestañas abiertas.
    converted: Vec<Converted>,
}

impl ReusePicker {
    /// El contenido del desplegable: credenciales con nombre y, debajo, las
    /// contraseñas de otros equipos. Devuelve la credencial elegida.
    pub(super) fn popup_ui(
        &mut self,
        ui: &mut egui::Ui,
        tree: &Tree,
        list: &[Credential],
        others: Vec<Candidate>,
        chosen: Option<Uuid>,
        label: impl Fn(&Credential) -> String,
    ) -> Option<Uuid> {
        let mut picked = None;
        if list.len() + others.len() >= SEARCH_FROM {
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text(tr("🔍 Nombre o #etiqueta…"))
                    .desired_width(f32::INFINITY),
            );
            if ui.memory(|m| m.focused().is_none()) {
                search.request_focus();
            }
            completions_ui(ui, search.id, &mut self.filter, || {
                let given = reuse::credential_tags(tree);
                let named = list.iter().filter_map(|c| given.get(&c.id)).flatten();
                let theirs = others.iter().flat_map(|c| &c.tags);
                tags::distinct(named.chain(theirs).map(String::as_str))
            });
        }
        let query = Query::parse(&self.filter);
        // Una credencial con nombre no tiene etiquetas: valen las de quien la
        // usa.
        let given = if query.is_empty() {
            BTreeMap::new()
        } else {
            reuse::credential_tags(tree)
        };
        if list.is_empty() && others.is_empty() {
            ui.weak(tr(
                "No hay credenciales: créalas en 🔐 Baúl ➡ Ver lo guardado…, o guarda \
                 aquí la de un equipo",
            ));
            return None;
        }
        let named: Vec<&Credential> = list
            .iter()
            .filter(|c| {
                let tags = given.get(&c.id).into_iter().flatten();
                query.finds(&Searchable::new(
                    [c.name.as_str(), &c.username],
                    tags.map(String::as_str),
                ))
            })
            .collect();
        // (Con títulos solo si hay de las dos clases.)
        let titled = !others.is_empty();
        // Los equipos se encuentran también por sus notas. (Aquí se busca en
        // cada fotograma, y las notas no se pueden recorrer tanto.)
        let noted = tree_look_view::searched(ui.ctx(), &self.filter).unwrap_or_default();
        let others: Vec<(Candidate, bool)> = others
            .into_iter()
            .filter_map(|candidate| {
                let found = candidate.matches(&query);
                let in_notes = !found && noted.only_in_notes(candidate.owner);
                (found || in_notes).then_some((candidate, in_notes))
            })
            .collect();
        if titled && (!named.is_empty() || (list.is_empty() && query.is_empty())) {
            ui.label(
                egui::RichText::new(tr("Credenciales con nombre"))
                    .small()
                    .strong(),
            );
            if list.is_empty() {
                ui.weak(tr("Ninguna todavía"));
            }
        }
        let shown = named.len() + others.len();
        for c in named {
            if ui
                .selectable_label(chosen == Some(c.id), label(c))
                .clicked()
            {
                picked = Some(c.id);
                self.message = None;
                self.chosen = None;
                self.filter.clear();
                ui.close();
            }
        }
        if !others.is_empty() {
            if shown > others.len() || (list.is_empty() && query.is_empty()) {
                ui.separator();
            }
            ui.label(
                egui::RichText::new(tr("Guardadas en otros equipos"))
                    .small()
                    .strong(),
            )
            .on_hover_text(tr(
                "Contraseñas que ya guardaste en el baúl para otros equipos o carpetas. Al \
                     elegir una puedes convertirla en una credencial con nombre que usen los \
                     dos, o copiarla",
            ));
            for (candidate, in_notes) in others {
                let name = format!("{} {}", icon(&candidate), mask::names(&candidate.name));
                let mut about = vec![
                    notes_view::found_by_notes(in_notes).to_string(),
                    detail(&candidate),
                ];
                about.retain(|part| !part.is_empty());
                let text = row_text(ui, &name, &about.join(" · "));
                if ui
                    .selectable_label(false, text)
                    .on_hover_text(mask::names(&candidate.path))
                    .clicked()
                {
                    self.message = None;
                    self.chosen = Some(Choice::new(candidate));
                    self.filter.clear();
                    ui.close();
                }
            }
        }
        if shown == 0 {
            ui.weak(trf!(
                "Nada coincide con «{filter}»",
                filter = self.filter.trim()
            ));
        }
        // Al buscar no encoge: egui no lo dejaría volver a crecer, y lo que se
        // encontrara después (al acabar de escribir una etiqueta, por
        // ejemplo) quedaría escondido.
        if self.filter.is_empty() {
            self.height = ui.min_rect().height().min(POPUP_HEIGHT);
        } else {
            ui.set_min_height(self.height);
        }
        picked
    }

    /// Bajo el selector: qué hacer con la elegida, y el resultado.
    pub(super) fn below_ui(&mut self, ui: &mut egui::Ui, purpose: Purpose, width: f32) {
        if let Some(choice) = &mut self.chosen {
            let mut close = false;
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_max_width(width);
                ui.strong(choice.heading());
                let read_only = choice.candidate.read_only;
                if read_only {
                    ui.colored_label(
                        warn_color(),
                        tr(
                            "Es de una carpeta compartida o de inventario, que no se puede \
                            cambiar: solo se puede copiar su contraseña",
                        ),
                    );
                } else {
                    choice.fields_ui(ui, "picker");
                    let name = mask::names(&choice.candidate.name);
                    ui.weak(if choice.candidate.folder {
                        trf!(
                            "Pasa a ser una credencial con nombre que usarán esta ficha y la \
                             carpeta «{name}» (con los equipos que heredan de ella): cambiarla \
                             después la cambia en todos.",
                            name
                        )
                    } else {
                        trf!(
                            "Pasa a ser una credencial con nombre que usarán esta ficha y \
                             «{name}»: cambiarla después la cambia en los dos.",
                            name
                        )
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            !read_only,
                            egui::Button::new(tr("Convertir en credencial compartida")),
                        )
                        .on_hover_text(tr(
                            "Crea la credencial ahora, con este nombre, y el otro equipo pasa a \
                             usarla (su copia propia se borra del baúl)",
                        ))
                        .clicked()
                    {
                        self.requested = Some((Action::Convert, purpose));
                    }
                    if ui
                        .button(tr("Copiar solo la contraseña"))
                        .on_hover_text(tr(
                            "Esta ficha guarda su propia copia, independiente: cambiar una no \
                             cambia la otra",
                        ))
                        .clicked()
                    {
                        self.requested = Some((Action::Copy, purpose));
                    }
                    if ui.button(tr("Cancelar")).clicked() {
                        close = true;
                    }
                });
                if let Some(error) = &choice.error {
                    ui.colored_label(error_color(), mask::message(error));
                }
            });
            if close {
                self.chosen = None;
                self.requested = None;
            }
        }
        if let Some((message, is_error)) = &self.message {
            ui.scope(|ui| {
                ui.set_max_width(width);
                let color = if *is_error { error_color() } else { ok_color() };
                ui.colored_label(color, mask::message(message));
            });
        }
    }

    /// Hace lo pedido en la ficha (convertir o copiar) y dice a la ficha
    /// qué usar. Lo llama la ficha tras pintarse, con el baúl y el árbol.
    pub fn apply(
        &mut self,
        tree: &mut Tree,
        vault: Option<&mut Vault>,
    ) -> Option<(Purpose, Reused)> {
        self.apply_with(tree, vault, save_tree)
    }

    fn apply_with(
        &mut self,
        tree: &mut Tree,
        vault: Option<&mut Vault>,
        save: impl FnOnce(&Tree) -> anyhow::Result<()>,
    ) -> Option<(Purpose, Reused)> {
        let (action, purpose) = self.requested.take()?;
        let choice = self.chosen.as_mut()?;
        let Some(vault) = vault else {
            choice.error =
                Some(tr("Baúl bloqueado: desbloquéalo para ver o elegir la credencial.").into());
            return None;
        };
        let origin = choice.candidate.name.clone();
        let reused = match action {
            Action::Convert => {
                let key = &choice.candidate.key;
                let result = reuse::convert(
                    vault,
                    tree,
                    key,
                    &choice.name,
                    &choice.username,
                    crate::share::is_shared,
                    save,
                );
                let done = match result {
                    Ok(done) => done,
                    Err(e) => {
                        choice.error = Some(format!("{e:#}"));
                        return None;
                    }
                };
                let name = credentials::get(vault, done.credential)
                    .map(|c| c.name)
                    .unwrap_or_default();
                let mut message = if done.created {
                    trf!(
                        "Credencial «{name}» creada: ya la usa «{origin}», y esta ficha la usará \
                         al guardarla.",
                        name,
                        origin
                    )
                } else {
                    trf!(
                        "«{origin}» ya usaba la credencial «{name}»: esta ficha la usará al \
                         guardarla.",
                        origin,
                        name
                    )
                };
                if done.leftover {
                    message.push(' ');
                    message.push_str(tr(LEFTOVER));
                }
                self.message = Some((message, done.leftover));
                self.converted.push(done);
                self.copied = None;
                Reused::Credential(done.credential)
            }
            Action::Copy => {
                let Some(secret) = reuse::copy(vault, &choice.candidate.key) else {
                    choice.error = Some(tr("Esa contraseña ya no está en el baúl").into());
                    return None;
                };
                self.message = None;
                self.copied = Some((origin, secret.clone()));
                Reused::Copy(secret)
            }
        };
        self.chosen = None;
        self.filter.clear();
        Some((purpose, reused))
    }

    /// Junto al campo de la contraseña, tras «Copiar solo la contraseña»:
    /// de quién es la copia, mientras el campo la tenga.
    pub fn copied_ui(&self, ui: &mut egui::Ui, field: &str, width: f32) {
        if let Some((origin, value)) = &self.copied
            && !field.is_empty()
            && value.as_str() == field
        {
            ui.scope(|ui| {
                ui.set_max_width(width);
                ui.colored_label(
                    ok_color(),
                    trf!(
                        "Copiada la de «{origin}»: esta ficha la guardará como suya \
                         (independiente) al guardarla.",
                        origin = mask::names(origin)
                    ),
                );
            });
        }
    }

    /// Las conversiones hechas desde la última vez.
    pub fn take_converted(&mut self) -> Vec<Converted> {
        std::mem::take(&mut self.converted)
    }
}

/// Mensaje si no se ha podido borrar la copia propia del de origen.
const LEFTOVER: &str = crate::mark!(
    "No se pudo borrar del baúl su copia antigua, que ya no se usa: se puede borrar en 🔐 Baúl \
     ➡ Ver lo guardado…"
);

// ----------------------------------------------------------------------
// En el visor del baúl
// ----------------------------------------------------------------------

/// «Convertir en credencial…» del visor del baúl.
#[derive(Default)]
pub struct ConvertPanel {
    open: Option<Choice>,
    message: Option<(String, bool)>,
    converted: Vec<Converted>,
}

impl ConvertPanel {
    /// Las contraseñas del visor que se pueden convertir, por su nombre en el
    /// baúl (las de lo compartido o lo generado por un inventario no: no se
    /// pueden cambiar).
    pub fn convertible(tree: &Tree, vault: &Vault) -> BTreeMap<String, Candidate> {
        others(tree, vault, None)
            .into_iter()
            .filter(|c| !c.read_only)
            .map(|c| (c.key.clone(), c))
            .collect()
    }

    /// El botón de la fila de una contraseña que se puede convertir.
    pub fn button_ui(&mut self, ui: &mut egui::Ui, candidate: &Candidate) {
        let open = self
            .open
            .as_ref()
            .is_some_and(|c| c.candidate.key == candidate.key);
        let button = egui::Button::new(tr("Convertir en credencial…"))
            .small()
            .selected(open);
        if ui
            .add(button)
            .on_hover_text(tr(
                "La convierte en una credencial con nombre que este equipo usa y que puedes \
                 elegir en otros: cambiarla después la cambia en todos",
            ))
            .clicked()
        {
            self.open = (!open).then(|| Choice::new(candidate.clone()));
            self.message = None;
        }
    }

    /// El formulario, si se ha pedido, y el resultado.
    pub fn form_ui(&mut self, ui: &mut egui::Ui, vault: &mut Vault, tree: &mut Tree) {
        let mut convert = false;
        if let Some(choice) = &mut self.open {
            let mut close = false;
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.strong(trf!(
                    "Convertir en credencial: {what}",
                    what = choice.heading()
                ));
                choice.fields_ui(ui, "vault");
                ui.weak(trf!(
                    "«{name}» pasará a usar la credencial y su copia propia se borrará; podrás \
                     elegirla en otros equipos, y cambiarla después la cambiará en todos.",
                    name = mask::names(&choice.candidate.name)
                ));
                ui.horizontal(|ui| {
                    if ui.button(tr("Convertir")).clicked() {
                        convert = true;
                    }
                    if ui.button(tr("Cancelar")).clicked() {
                        close = true;
                    }
                });
                if let Some(error) = &choice.error {
                    ui.colored_label(error_color(), mask::message(error));
                }
            });
            if close {
                self.open = None;
            }
        }
        if convert {
            self.convert_with(vault, tree, save_tree);
        }
        if let Some((message, is_error)) = &self.message {
            let color = if *is_error { error_color() } else { ok_color() };
            ui.colored_label(color, mask::message(message));
        }
    }

    fn convert_with(
        &mut self,
        vault: &mut Vault,
        tree: &mut Tree,
        save: impl FnOnce(&Tree) -> anyhow::Result<()>,
    ) {
        let Some(choice) = &mut self.open else {
            return;
        };
        let result = reuse::convert(
            vault,
            tree,
            &choice.candidate.key,
            &choice.name,
            &choice.username,
            crate::share::is_shared,
            save,
        );
        match result {
            Ok(done) => {
                let name = credentials::get(vault, done.credential)
                    .map(|c| c.name)
                    .unwrap_or_default();
                let mut message = trf!(
                    "Credencial «{name}» creada: la usa «{origin}», y ya puedes elegirla en \
                     otros equipos.",
                    name,
                    origin = choice.candidate.name
                );
                if done.leftover {
                    message.push(' ');
                    message.push_str(tr(LEFTOVER));
                }
                self.message = Some((message, done.leftover));
                self.converted.push(done);
                self.open = None;
            }
            Err(e) => choice.error = Some(format!("{e:#}")),
        }
    }

    /// Las conversiones hechas desde la última vez.
    pub fn take_converted(&mut self) -> Vec<Converted> {
        std::mem::take(&mut self.converted)
    }
}

/// La pestaña abierta de un equipo convertido pasa a usar la credencial
/// (al reconectar, su copia propia ya no está). Devuelve si era suya.
pub(in crate::ui) fn adopt(session: &mut Session, done: &Converted) -> bool {
    let theirs = if done.folder {
        session.secret_owner == Some(done.owner)
    } else {
        session.id == done.owner && session.secret_owner.is_none()
    };
    let free =
        session.credential.is_none() && session.keepass.is_none() && session.bitwarden.is_none();
    if theirs && free {
        session.credential = Some(done.credential);
    }
    theirs && free
}

#[cfg(test)]
mod tests;
