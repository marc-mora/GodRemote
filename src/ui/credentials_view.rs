//! Credenciales guardadas del baúl en la interfaz (véase
//! [`crate::credentials`]):
//!
//! - en la ficha del equipo o de la carpeta, elegir la credencial
//!   («Contraseña ➡ Credencial del baúl»), o la contraseña ya guardada de
//!   otro equipo (véase [`reuse`]), o guardar la contraseña del equipo como
//!   credencial nueva;
//! - en el visor del baúl, crearlas, renombrarlas, cambiarlas, ver qué
//!   equipos las usan y borrarlas avisando de quién se queda sin ella;
//! - al conectar (o reconectar) un equipo que usa una, con el baúl
//!   bloqueado, pedir antes que se desbloquee.

use std::collections::BTreeSet;

use uuid::Uuid;
use zeroize::Zeroizing;

use super::keepass_view::Purpose;
use super::sftp_view::Place;
use super::{App, VaultDialog};
use crate::credentials::{self, Change, Credential};
use crate::i18n::tr;
use crate::mask;
use crate::model::{Protocol, Session, Tree};
use crate::theme::{error_color, ok_color, warn_color};
use crate::trf;
use crate::vault::Vault;

mod reuse;

pub(super) use reuse::adopt;
pub use reuse::{ConvertPanel, ReuseContext, ReusePicker, Reused};

/// Cómo se nombra una credencial en las listas.
fn label(credential: &Credential) -> String {
    let name = mask::credential(&credential.name);
    if credential.private_key {
        trf!("{name} (clave privada)", name)
    } else if credential.username.is_empty() {
        name.into_owned()
    } else {
        trf!(
            "{name} (usuario {user})",
            name,
            user = mask::user(&credential.username)
        )
    }
}

// ----------------------------------------------------------------------
// En la ficha: elegir la credencial
// ----------------------------------------------------------------------

/// El selector de la credencial, cuando la contraseña sale de una: las
/// credenciales con nombre y, debajo, las contraseñas ya guardadas de otros
/// equipos (véase [`reuse`]). `credential` es `Some(nil)` mientras no se ha
/// elegido ninguna.
pub fn picker_ui(
    ui: &mut egui::Ui,
    credential: &mut Option<Uuid>,
    purpose: Purpose,
    vault: Option<&Vault>,
    width: f32,
    context: ReuseContext<'_>,
) {
    let chosen = credential.filter(|id| !id.is_nil());
    let Some(vault) = vault else {
        ui.colored_label(
            warn_color(),
            tr("Baúl bloqueado: desbloquéalo para ver o elegir la credencial."),
        );
        if chosen.is_some() {
            ui.weak(tr(
                "Se usará la credencial elegida; al conectar se pedirá desbloquear el baúl.",
            ));
        }
        return;
    };
    // Las de clave pegada se eligen en su propio desplegable, no aquí.
    let mut list = credentials::list(vault);
    list.retain(|c| !c.private_key);
    let selected = match chosen {
        Some(id) => match list.iter().find(|c| c.id == id) {
            Some(c) => label(c),
            None => tr("(credencial borrada: elige otra)").to_string(),
        },
        None => tr("(sin elegir)").to_string(),
    };
    let salt = match purpose {
        Purpose::Password => "credential_picker_password",
        Purpose::Passphrase => "credential_picker_passphrase",
    };
    let ReuseContext { tree, own, picker } = context;
    egui::ComboBox::from_id_salt(salt)
        .selected_text(selected)
        .width(width)
        .height(reuse::POPUP_HEIGHT)
        // (Con el buscador dentro: no se cierra al pulsar en él.)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ui.set_min_width(width.max(320.0));
            let others = reuse::others(tree, vault, own);
            if let Some(id) = picker.popup_ui(ui, tree, &list, others, chosen, label) {
                *credential = Some(id);
            }
        });
    picker.below_ui(ui, purpose, width);
    ui.scope(|ui| {
        ui.set_max_width(width);
        ui.weak(match purpose {
            Purpose::Password => tr(
                "Al conectar se usa la contraseña de la credencial y, si aquí no hay usuario, el \
                 suyo. Cambiarla en 🔐 Baúl ➡ Ver lo guardado… la cambia en todos los equipos que \
                 la usan.",
            ),
            Purpose::Passphrase => tr(
                "Al conectar se usa la contraseña de la credencial como passphrase de la clave. \
                 Cambiarla en 🔐 Baúl ➡ Ver lo guardado… la cambia en todos los equipos que la \
                 usan.",
            ),
        });
    });
}

/// Comprueba la credencial elegida al guardar la ficha.
pub fn validate(credential: Option<Uuid>) -> Result<(), String> {
    match credential {
        Some(id) if id.is_nil() => Err(tr("Elige la credencial del baúl").into()),
        _ => Ok(()),
    }
}

// ----------------------------------------------------------------------
// En la ficha: guardar la de este equipo como credencial
// ----------------------------------------------------------------------

/// «Guardar como credencial del baúl…»: el botón y su formulario.
#[derive(Default)]
pub struct SaveAs {
    open: bool,
    name: String,
    error: Option<String>,
}

impl SaveAs {
    /// `available`: hay un secreto que guardar (escrito o ya en el baúl).
    /// Devuelve el nombre elegido cuando se pulsa «Crear».
    pub fn ui(&mut self, ui: &mut egui::Ui, available: bool) -> Option<String> {
        let mut chosen = None;
        if !self.open {
            if ui
                .add_enabled(
                    available,
                    egui::Button::new(tr("Guardar como credencial del baúl…")).small(),
                )
                .on_hover_text(tr(
                    "Crea en el baúl una credencial con nombre con esta contraseña, para \
                     elegirla en otros equipos; este equipo pasa a usarla",
                ))
                .on_disabled_hover_text(tr("Escribe la contraseña (o guárdala antes en el baúl)"))
                .clicked()
            {
                self.open = true;
                self.error = None;
            }
            return None;
        }
        ui.horizontal(|ui| {
            ui.label(tr("Nombre de la credencial"));
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text(tr("p. ej. root producción"))
                    .desired_width(160.0),
            );
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button(tr("Crear")).clicked() || enter {
                chosen = Some(self.name.clone());
            }
            if ui.button(tr("Cancelar")).clicked() {
                *self = Self::default();
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(error_color(), error);
        }
        chosen
    }

    /// No se ha podido crear: el formulario sigue abierto con el motivo.
    pub fn failed(&mut self, error: String) {
        self.error = Some(error);
    }

    /// Creada: se cierra.
    pub fn done(&mut self) {
        *self = Self::default();
    }
}

/// Crea la credencial pedida desde una ficha, con el secreto escrito o, si
/// no hay, el que el equipo ya tenía en el baúl.
pub fn create_from_form(
    vault: &mut Vault,
    name: &str,
    username: &str,
    typed: &str,
    stored_key: &str,
) -> Result<Uuid, String> {
    let secret = if typed.is_empty() {
        vault.get(stored_key).map(|s| Zeroizing::new(s.to_string()))
    } else {
        Some(Zeroizing::new(typed.to_string()))
    };
    let Some(secret) = secret else {
        return Err(tr("No hay contraseña que guardar").into());
    };
    credentials::create(vault, name, username, &secret).map_err(|e| format!("{e:#}"))
}

// ----------------------------------------------------------------------
// En el visor del baúl
// ----------------------------------------------------------------------

/// Lo que se está escribiendo para crear o cambiar una credencial.
#[derive(Default)]
struct Draft {
    name: String,
    username: String,
    secret: Zeroizing<String>,
    repeat: Zeroizing<String>,
    /// Es (o va a ser) una credencial con una clave privada pegada: aquí va
    /// su texto (vacío al cambiarla: no se toca).
    is_key: bool,
    key: Zeroizing<String>,
    /// Quitarle la passphrase guardada (la clave ya no la tiene).
    forget_secret: bool,
}

impl Draft {
    /// Borrador para pegar una clave privada nueva.
    fn pasted_key() -> Self {
        Self {
            is_key: true,
            ..Default::default()
        }
    }
}

/// Apartado «Credenciales guardadas» del visor del baúl.
#[derive(Default)]
pub struct CredentialsPanel {
    /// Creando una nueva.
    creating: Option<Draft>,
    /// Cambiando una (nombre, usuario o contraseña).
    editing: Option<(Uuid, Draft)>,
    /// Pendiente de confirmar el borrado.
    deleting: Option<Uuid>,
    /// Con la lista de equipos que la usan a la vista.
    showing_users: BTreeSet<Uuid>,
    /// Con la contraseña a la vista.
    revealed: BTreeSet<Uuid>,
    message: Option<(String, bool)>,
    /// Borradas en este fotograma: la aplicación se las quita a los equipos
    /// que las usaban.
    deleted: Vec<Uuid>,
}

impl CredentialsPanel {
    /// Las credenciales borradas desde la última vez.
    pub fn take_deleted(&mut self) -> Vec<Uuid> {
        std::mem::take(&mut self.deleted)
    }

    /// `verified`: se ha repetido la contraseña maestra (se pueden ver y
    /// copiar los valores).
    pub fn ui(&mut self, ui: &mut egui::Ui, vault: &mut Vault, tree: &Tree, verified: bool) {
        let list = credentials::list(vault);
        ui.horizontal(|ui| {
            ui.strong(trf!("Credenciales guardadas ({n})", n = list.len()));
            if self.creating.is_none()
                && ui
                    .button(tr("➕ Nueva credencial…"))
                    .on_hover_text(tr(
                        "Una contraseña con nombre (y, si quieres, su usuario) que eliges en la \
                         ficha de varios equipos o carpetas: «Contraseña ➡ Credencial del baúl»",
                    ))
                    .clicked()
            {
                self.creating = Some(Draft::default());
                self.editing = None;
            }
            if self.creating.is_none()
                && ui
                    .button(tr("🔑 Pegar una clave privada…"))
                    .on_hover_text(tr(
                        "Guarda en el baúl el texto de una clave privada, sin dejar ningún \
                         fichero suelto: la eliges en la ficha de los equipos («Clave privada ➡ \
                         Pegada en el baúl»)",
                    ))
                    .clicked()
            {
                self.creating = Some(Draft::pasted_key());
                self.editing = None;
            }
        });
        if list.is_empty() && self.creating.is_none() {
            ui.weak(tr(
                "Ninguna todavía. Sirven para usar la misma contraseña en varios equipos y \
                 cambiarla en un solo sitio.",
            ));
            ui.weak(tr(
                "También puedes pegar aquí una clave privada y elegirla en varios equipos.",
            ));
        }
        if let Some(draft) = &mut self.creating {
            let mut close = false;
            match draft_ui(ui, draft, true) {
                Some(true) => {
                    let result = if draft.is_key {
                        credentials::create_key(vault, &draft.name, &draft.key, &draft.secret)
                            .map(|(id, _)| id)
                            .map_err(|e| format!("{e:#}"))
                    } else if draft.secret.as_str() != draft.repeat.as_str() {
                        Err(tr("Las contraseñas no coinciden").to_string())
                    } else {
                        credentials::create(vault, &draft.name, &draft.username, &draft.secret)
                            .map_err(|e| format!("{e:#}"))
                    };
                    match result {
                        Ok(_) => {
                            let done = if draft.is_key {
                                tr("Clave privada guardada en el baúl")
                            } else {
                                tr("Credencial creada en el baúl")
                            };
                            self.message = Some((done.into(), false));
                            close = true;
                        }
                        Err(e) => self.message = Some((e, true)),
                    }
                }
                Some(false) => close = true,
                None => {}
            }
            if close {
                self.creating = None;
            }
        }
        egui::ScrollArea::vertical()
            .id_salt("vault_credentials")
            .max_height(220.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for credential in &list {
                    self.row_ui(ui, vault, tree, credential, verified);
                }
            });
        if let Some((message, is_error)) = &self.message {
            let color = if *is_error { error_color() } else { ok_color() };
            ui.colored_label(color, mask::message(message));
        }
    }

    fn row_ui(
        &mut self,
        ui: &mut egui::Ui,
        vault: &mut Vault,
        tree: &Tree,
        credential: &Credential,
        verified: bool,
    ) {
        let id = credential.id;
        let users = credentials::users(tree, id);
        let key_info = credential
            .private_key
            .then(|| credentials::private_key(vault, id))
            .flatten()
            .and_then(|text| crate::keys::inspect_text(text).ok());
        ui.horizontal(|ui| {
            ui.label(format!("🔑 {}", mask::credential(&credential.name)));
            if credential.private_key {
                let what = match &key_info {
                    Some(info) => trf!("clave privada: {what}", what = info.describe()),
                    None => tr("clave privada").to_string(),
                };
                ui.weak(what);
            }
            if !credential.username.is_empty() {
                ui.weak(trf!(
                    "usuario {user}",
                    user = mask::user(&credential.username)
                ));
            }
            let shown = self.revealed.contains(&id);
            match (shown, credentials::secret(vault, id)) {
                (true, Some(value)) => {
                    ui.add(egui::Label::new(egui::RichText::new(value).monospace()));
                }
                // Una clave pegada sin passphrase no tiene nada que tapar.
                _ if credential.private_key && !credentials::has_secret(vault, id) => {
                    ui.weak(tr("sin passphrase"));
                }
                _ => {
                    ui.weak("••••••••");
                }
            }
            let used = match users.len() {
                0 => tr("sin usar").to_string(),
                1 => tr("1 equipo o carpeta").to_string(),
                n => trf!("{n} equipos o carpetas", n),
            };
            if ui
                .selectable_label(self.showing_users.contains(&id), used)
                .on_hover_text(tr("Ver qué equipos y carpetas la usan"))
                .clicked()
                && !self.showing_users.remove(&id)
            {
                self.showing_users.insert(id);
            }
            ui.add_enabled_ui(verified, |ui| {
                let label = if shown { tr("Ocultar") } else { tr("Mostrar") };
                if ui.small_button(label).clicked() && !self.revealed.remove(&id) {
                    self.revealed.insert(id);
                }
                let copy = if credential.private_key {
                    ui.small_button(tr("Copiar la clave"))
                        .on_hover_text(tr("El texto de la clave privada, tal como se pegó"))
                        .clicked()
                        .then(|| credentials::private_key(vault, id))
                } else {
                    ui.small_button(tr("Copiar"))
                        .clicked()
                        .then(|| credentials::secret(vault, id))
                };
                if let Some(Some(value)) = copy {
                    ui.ctx().copy_text(value.to_string());
                    let message = tr("Copiado al portapapeles: bórralo de él cuando termines");
                    self.message = Some((message.into(), false));
                }
            });
            if ui
                .small_button("✏")
                .on_hover_text(if credential.private_key {
                    tr("Renombrar, cambiar la clave o su passphrase")
                } else {
                    tr("Renombrar, cambiar el usuario o la contraseña")
                })
                .clicked()
            {
                self.editing = Some((
                    id,
                    Draft {
                        name: credential.name.clone(),
                        username: credential.username.clone(),
                        is_key: credential.private_key,
                        ..Default::default()
                    },
                ));
                self.creating = None;
            }
            if ui
                .small_button("🗑")
                .on_hover_text(tr("Borrar la credencial del baúl"))
                .clicked()
            {
                self.deleting = Some(id);
            }
        });
        // El texto de la clave privada, a la vista: es largo, va debajo.
        if self.revealed.contains(&id)
            && verified
            && let Some(text) = credentials::private_key(vault, id)
        {
            ui.indent(("credential_key", id), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("credential_key_text", id))
                    .max_height(120.0)
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(text).monospace()));
                    });
            });
        }
        if self.showing_users.contains(&id) {
            ui.indent(("credential_users", id), |ui| {
                if users.is_empty() {
                    ui.weak(tr("Ningún equipo ni carpeta la usa."));
                }
                for user in &users {
                    let path = mask::names(&user.path);
                    if user.folder {
                        ui.label(trf!("📁 Carpeta «{path}»", path));
                    } else {
                        ui.label(format!("🖥 {path}"));
                    }
                }
            });
        }
        if let Some((editing, draft)) = &mut self.editing
            && *editing == id
        {
            let mut close = false;
            match draft_ui(ui, draft, false) {
                Some(true) => {
                    let result = if draft.secret.as_str() != draft.repeat.as_str() {
                        Err(tr("Las contraseñas no coinciden").to_string())
                    } else {
                        let change = Change {
                            name: Some(&draft.name),
                            username: Some(&draft.username),
                            secret: (!draft.secret.is_empty()).then_some(draft.secret.as_str()),
                            private_key: (!draft.key.trim().is_empty())
                                .then_some(draft.key.as_str()),
                            // Una clave pegada puede quedarse sin passphrase.
                            forget_secret: credential.private_key
                                && draft.secret.is_empty()
                                && draft.forget_secret,
                        };
                        credentials::update(vault, id, change).map_err(|e| format!("{e:#}"))
                    };
                    match result {
                        Ok(()) => {
                            let message = match users.len() {
                                0 => tr("Credencial cambiada").to_string(),
                                1 => {
                                    tr("Credencial cambiada: vale ya para quien la usa").to_string()
                                }
                                n => trf!(
                                    "Credencial cambiada: vale ya para sus {n} equipos o carpetas",
                                    n
                                ),
                            };
                            self.message = Some((message, false));
                            close = true;
                        }
                        Err(e) => self.message = Some((e, true)),
                    }
                }
                Some(false) => close = true,
                None => {}
            }
            if close {
                self.editing = None;
            }
        }
        if self.deleting == Some(id) {
            ui.indent(("credential_delete", id), |ui| {
                if users.is_empty() {
                    ui.colored_label(
                        warn_color(),
                        trf!(
                            "¿Borrar «{name}» del baúl?",
                            name = mask::credential(&credential.name)
                        ),
                    );
                } else {
                    let names: Vec<&str> = users.iter().map(|u| u.path.as_str()).collect();
                    ui.colored_label(
                        warn_color(),
                        trf!(
                            "La usan: {names}. Si la borras, se quedan sin ella: pedirán la \
                             contraseña al conectar hasta que les elijas otra.",
                            names = mask::names(&names.join(", "))
                        ),
                    );
                }
                ui.horizontal(|ui| {
                    if ui.button(tr("Sí, borrar")).clicked() {
                        match credentials::delete(vault, id) {
                            Ok(()) => {
                                self.deleted.push(id);
                                self.revealed.remove(&id);
                                self.message = Some((
                                    trf!("Credencial «{name}» borrada", name = credential.name),
                                    false,
                                ));
                            }
                            Err(e) => {
                                self.message = Some((
                                    trf!("No se pudo borrar: {error}", error = format!("{e:#}")),
                                    true,
                                ))
                            }
                        }
                        self.deleting = None;
                    }
                    if ui.button(tr("No")).clicked() {
                        self.deleting = None;
                    }
                });
            });
        }
    }
}

/// Las filas de una credencial con clave privada pegada: el texto de la
/// clave, qué clave es y su passphrase.
fn key_draft_rows(ui: &mut egui::Ui, draft: &mut Draft, new: bool) {
    ui.label(tr("Clave privada"));
    ui.vertical(|ui| {
        ui.add(
            egui::TextEdit::multiline(&mut *draft.key)
                .font(egui::TextStyle::Monospace)
                .desired_rows(5)
                .desired_width(380.0)
                .hint_text(if new {
                    tr("pega aquí el texto de la clave (-----BEGIN …)")
                } else {
                    tr("vacío: se queda la clave que ya tiene")
                }),
        );
        if draft.key.trim().is_empty() {
            if new {
                ui.weak(tr(
                    "OpenSSH, PEM o PuTTY (.ppk). Se guarda cifrada en el baúl: no se deja \
                     ningún fichero.",
                ));
            }
        } else {
            // Qué clave es, mientras se escribe.
            match crate::keys::inspect_text(&draft.key) {
                Ok(info) => {
                    ui.colored_label(ok_color(), info.describe());
                    if !info.fingerprint.is_empty() {
                        super::pasted_key::weak_wrapped(ui, &info.fingerprint, 380.0);
                    }
                    if !info.comment.is_empty() {
                        // (Suele ser `ana@portatil`.)
                        let comment = mask::foreign(&info.comment);
                        super::pasted_key::weak_wrapped(ui, &comment, 380.0);
                    }
                }
                Err(e) => {
                    ui.colored_label(error_color(), format!("{e:#}"));
                }
            }
        }
    });
    ui.end_row();
    ui.label(tr("Passphrase"));
    ui.vertical(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut *draft.secret)
                .password(true)
                .hint_text(tr("si la clave está cifrada"))
                .desired_width(260.0),
        );
        if !new {
            ui.checkbox(
                &mut draft.forget_secret,
                tr("La clave ya no tiene passphrase: olvidar la guardada"),
            );
        }
    });
    ui.end_row();
}

/// Formulario de una credencial. `new`: es nueva (la contraseña es
/// obligatoria). Devuelve `Some(true)` al guardar y `Some(false)` al
/// cancelar.
fn draft_ui(ui: &mut egui::Ui, draft: &mut Draft, new: bool) -> Option<bool> {
    let mut outcome = None;
    egui::Frame::group(ui.style()).show(ui, |ui| {
        egui::Grid::new(("credential_draft", new))
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                ui.label(tr("Nombre"));
                ui.add(
                    egui::TextEdit::singleline(&mut draft.name)
                        .hint_text(if draft.is_key {
                            tr("p. ej. clave de producción")
                        } else {
                            tr("p. ej. Administrador del dominio")
                        })
                        .desired_width(260.0),
                );
                ui.end_row();
                if draft.is_key {
                    key_draft_rows(ui, draft, new);
                    return;
                }
                ui.label(tr("Usuario"));
                ui.add(
                    egui::TextEdit::singleline(&mut draft.username)
                        .hint_text(tr("opcional"))
                        .desired_width(260.0),
                );
                ui.end_row();
                ui.label(if new {
                    tr("Contraseña")
                } else {
                    tr("Nueva contraseña")
                });
                ui.add(
                    egui::TextEdit::singleline(&mut *draft.secret)
                        .password(true)
                        .hint_text(if new {
                            tr("o passphrase de una clave")
                        } else {
                            tr("vacía: no se cambia")
                        })
                        .desired_width(260.0),
                );
                ui.end_row();
                ui.label(tr("Repetir"));
                ui.add(
                    egui::TextEdit::singleline(&mut *draft.repeat)
                        .password(true)
                        .desired_width(260.0),
                );
                ui.end_row();
            });
        ui.horizontal(|ui| {
            if ui.button(tr("Guardar")).clicked() {
                outcome = Some(true);
            }
            if ui.button(tr("Cancelar")).clicked() {
                outcome = Some(false);
            }
        });
    });
    outcome
}

// ----------------------------------------------------------------------
// Al conectar
// ----------------------------------------------------------------------

/// Lo que queda pendiente de que se desbloquee el baúl (o se decida seguir
/// sin él).
pub(super) enum AfterUnlock {
    Connect(Box<Session>, Option<Protocol>),
    /// Teclear en esta pestaña la contraseña de su equipo.
    TypePassword(u64),
    /// Intento `attempt` de reconexión de la pestaña.
    Reconnect {
        tab: u64,
        attempt: u32,
    },
    /// Lo mismo con un explorador: su conexión o la de su panel izquierdo.
    Explorer {
        tab: u64,
        left: bool,
        attempt: u32,
    },
}

impl App {
    /// El equipo, o alguno de sus saltos, usa una credencial guardada.
    fn uses_credential(&self, session: &Session) -> bool {
        let needs = |s: &Session| s.credential.is_some() || s.key_credential.is_some();
        needs(session)
            || self
                .tree
                .jump_path(session)
                .is_ok_and(|hops| hops.iter().any(needs))
    }

    /// Si para conectar `session` hace falta el baúl (usa una credencial) y
    /// está bloqueado, pide desbloquearlo y deja `then` para después.
    /// Devuelve si hay que esperar.
    pub(super) fn wait_for_unlock(&mut self, session: &Session, then: AfterUnlock) -> bool {
        if self.vault.is_some()
            || !Vault::exists(&crate::paths::vault_file())
            || !self.uses_credential(session)
        {
            return false;
        }
        if self.vault_dialog.is_none() {
            self.vault_dialog = Some(VaultDialog::Unlock {
                password: String::new(),
                error: Some(
                    tr("Para conectar con una credencial guardada, desbloquea el baúl.").into(),
                ),
                focus: true,
            });
        }
        self.after_unlock.push(then);
        true
    }

    /// Una reconexión de esta pestaña ya espera al baúl.
    pub(super) fn reconnect_waits_for_unlock(&self, tab: u64) -> bool {
        self.after_unlock
            .iter()
            .any(|a| matches!(a, AfterUnlock::Reconnect { tab: t, .. } if *t == tab))
    }

    /// Y la de este explorador (o la de su panel izquierdo).
    pub(super) fn explorer_waits_for_unlock(&self, tab: u64, left: bool) -> bool {
        self.after_unlock.iter().any(|a| {
            matches!(a, AfterUnlock::Explorer { tab: t, left: l, .. } if (*t, *l) == (tab, left))
        })
    }

    /// Cerrado el diálogo del baúl (desbloqueado o no), se hace lo que
    /// esperaba: con el baúl, sale la credencial; sin él, se pregunta.
    pub(super) fn after_unlock_tick(&mut self) {
        if self.after_unlock.is_empty() || self.vault_dialog.is_some() {
            return;
        }
        for pending in std::mem::take(&mut self.after_unlock) {
            match pending {
                // (Sin volver a pedir el baúl: si se ha seguido sin él, se
                // pregunta la contraseña.)
                AfterUnlock::Connect(session, protocol) => self.connect_now(*session, protocol),
                AfterUnlock::TypePassword(tab) => self.type_password_after_unlock(tab),
                AfterUnlock::Reconnect { tab, attempt } => {
                    if let Some(index) = self.tabs.iter().position(|t| t.id == tab) {
                        self.reconnect_tab(index, attempt);
                    }
                }
                AfterUnlock::Explorer { tab, left, attempt } => {
                    if let Some(index) = self.tabs.iter().position(|t| t.id == tab) {
                        let place = if left { Place::Left } else { Place::Right };
                        self.retry_explorer(index, place, attempt);
                    }
                }
            }
        }
    }

    /// Las credenciales borradas en el visor del baúl ya no las usa nadie.
    pub(super) fn forget_deleted_credentials(&mut self, deleted: Vec<Uuid>) {
        let mut changed = 0;
        for id in deleted {
            changed += credentials::forget_references(&mut self.tree, id);
        }
        if changed > 0 {
            self.save_tree();
        }
    }

    /// Contraseñas de equipos o carpetas convertidas en credencial desde una
    /// ficha o desde el visor del baúl: las pestañas abiertas de esos
    /// equipos pasan a usarla también (al reconectar, su copia propia ya no
    /// está), y la ficha abierta del de origen, si la hay. El árbol ya lo ha
    /// guardado la conversión.
    pub(super) fn credentials_reuse_tick(&mut self) {
        let mut converted = vec![];
        if let Some(editor) = &mut self.editor {
            converted.extend(editor.reuse.take_converted());
        }
        if let Some(editor) = &mut self.folder_editor {
            converted.extend(editor.reuse.take_converted());
        }
        if let Some(window) = &mut self.vault_window {
            converted.extend(window.convert.take_converted());
        }
        for done in converted {
            for session in self.tabs.iter_mut().filter_map(|t| t.session.as_mut()) {
                reuse::adopt(session, &done);
            }
            if let Some(editor) = &mut self.editor {
                editor.adopt_credential(&done);
            }
            if let Some(editor) = &mut self.folder_editor {
                editor.adopt_credential(&done);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_credential_is_required() {
        assert!(validate(Some(Uuid::nil())).is_err());
        assert!(validate(Some(Uuid::new_v4())).is_ok());
        assert!(validate(None).is_ok());
    }

    #[test]
    fn saving_from_the_form_uses_the_typed_or_the_stored_secret() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = Vault::create(&dir.path().join("vault.json"), "m").unwrap();
        vault.set("equipo/password", "guardada").unwrap();
        let typed = create_from_form(&mut vault, "a", "", "escrita", "equipo/password").unwrap();
        assert_eq!(credentials::secret(&vault, typed), Some("escrita"));
        let stored = create_from_form(&mut vault, "b", "root", "", "equipo/password").unwrap();
        assert_eq!(credentials::secret(&vault, stored), Some("guardada"));
        assert_eq!(credentials::get(&vault, stored).unwrap().username, "root");
        assert!(create_from_form(&mut vault, "c", "", "", "otro/password").is_err());
    }

    #[test]
    fn labels_say_the_user() {
        let c = Credential {
            id: Uuid::new_v4(),
            name: "root producción".into(),
            username: String::new(),
            private_key: false,
        };
        assert_eq!(label(&c), "root producción");
        let c = Credential {
            username: "root".into(),
            ..c
        };
        assert_eq!(label(&c), "root producción (usuario root)");
        // Una clave pegada se distingue de una contraseña.
        let c = Credential {
            private_key: true,
            ..c
        };
        assert_eq!(label(&c), "root producción (clave privada)");
    }
}
