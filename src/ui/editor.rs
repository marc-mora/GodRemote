//! Diálogo de creación / edición de sesiones.

use uuid::Uuid;

use crate::i18n::tr;
use crate::keys::KeyInfo;
use crate::mask;
use crate::model::{
    AuthMethod, Protocol, SerialFlow, SerialParity, Session, Tree, Tunnel, TunnelKind,
};
use crate::temporary::Secrets;
use crate::trf;
use crate::ui::auth_extras::TotpUse;
use crate::ui::host_combo::{self, HostCombo, has_ssh};
use crate::ui::number::Number;
use crate::ui::util::{masked_field, masked_text};
use crate::vault::Vault;

pub struct SessionEditor {
    pub session: Session,
    pub is_new: bool,
    /// Carpeta destino (`None` = raíz).
    pub parent: Option<Uuid>,
    original_parent: Option<Uuid>,
    password: String,
    passphrase: String,
    save_password: bool,
    forget_password: bool,
    forget_passphrase: bool,
    error: Option<String>,
    keys: Vec<KeyInfo>,
    serial_ports: Vec<String>,
    backdrop: super::backdrop_view::BackdropEditor,
    /// Certificado de la clave privada.
    cert: super::auth_extras::CertField,
    /// Secreto TOTP del segundo factor.
    totp: super::auth_extras::TotpField,
    /// Etiquetas, con las sugerencias de las que ya se usan.
    tags: super::tags_view::TagsField,
    /// Las notas se ven aunque esté puesto el modo presentación, porque se
    /// ha pedido (véase [`super::notes_view::field`]).
    notes_shown: bool,
    /// Contraseña sacada de KeePass o de Bitwarden en vez del baúl.
    keepass: super::bitwarden_view::SourceField,
    /// El cliente RDP integrado está disponible (lo incluye la edición y
    /// no está desactivado en los ajustes). Lo fija la aplicación.
    pub embedded_rdp: bool,
    /// Se ha pulsado «🩺 Probar conexión…» (lo atiende la aplicación).
    pub diagnose: bool,
    /// «Guardar como credencial del baúl…».
    save_as: super::credentials_view::SaveAs,
    /// Nombre de la credencial que se ha pedido crear con la contraseña (o
    /// la passphrase) de este equipo.
    new_credential: Option<String>,
    /// «Guardadas en otros equipos» del selector de la credencial.
    pub(super) reuse: super::credentials_view::ReusePicker,
    /// Lo último que ha contestado el navegador tunelizado (al borrar su
    /// perfil).
    browser_note: Option<String>,
    /// La clave privada, pegada en vez de en un fichero.
    pasted: super::pasted_key::PastedKeyField,
    /// Es la ficha de una conexión temporal: no se guarda en el árbol
    /// (véase [`super::temp_connect`]).
    pub(super) temporary: bool,
}

pub enum EditorResult {
    Open,
    Cancelled,
    /// Guardada; `true` si además hay que conectar.
    Saved {
        connect: bool,
    },
    /// Conectar sin guardar nada, con esta sesión temporal ya lista.
    ConnectTemporary(Box<Session>),
}

const FIELD_WIDTH: f32 = 320.0;
const BAUD_RATES: [u32; 9] = [
    1200, 2400, 4800, 9600, 19_200, 38_400, 57_600, 115_200, 230_400,
];

/// Lista ordenable de saltos: filas con su posición y botones para subir,
/// bajar o quitar, y un desplegable para añadir. `own` es la sesión que se
/// está editando (no puede saltar a través de sí misma).
pub(super) fn jump_list_ui(
    ui: &mut egui::Ui,
    tree: &Tree,
    jumps: &mut Vec<Uuid>,
    own: Option<Uuid>,
    salt: &str,
) {
    let name_of = |id: Uuid| {
        host_combo::label(tree, Some(id), has_ssh)
            .unwrap_or_else(|| tr("(sesión eliminada)").into())
    };
    let mut move_up = None;
    let mut move_down = None;
    let mut remove = None;
    let count = jumps.len();
    for (i, id) in jumps.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(format!("{}.", i + 1));
            ui.allocate_ui_with_layout(
                egui::vec2(FIELD_WIDTH, 18.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(FIELD_WIDTH);
                    ui.add(egui::Label::new(name_of(*id)).truncate());
                },
            );
            if ui
                .add_enabled(i > 0, egui::Button::new("⬆").small())
                .on_hover_text(tr("Antes en el camino"))
                .clicked()
            {
                move_up = Some(i);
            }
            if ui
                .add_enabled(i + 1 < count, egui::Button::new("⬇").small())
                .on_hover_text(tr("Después en el camino"))
                .clicked()
            {
                move_down = Some(i);
            }
            if ui
                .small_button("🗑")
                .on_hover_text(tr("Quitar salto"))
                .clicked()
            {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = move_up {
        jumps.swap(i, i - 1);
    }
    if let Some(i) = move_down {
        jumps.swap(i, i + 1);
    }
    if let Some(i) = remove {
        jumps.remove(i);
    }

    // Añadir: cualquier sesión SSH que no sea la propia ni esté ya.
    let added = HostCombo::new((salt, "jump_add"), FIELD_WIDTH, tr("➕ Añadir salto…"))
        .empty(tr("No hay más sesiones SSH en el árbol"))
        .show(ui, || {
            host_combo::hosts(tree, |s| {
                has_ssh(s) && Some(s.id) != own && !jumps.contains(&s.id)
            })
        });
    if let Some(id) = added {
        jumps.push(id);
    }
}

/// Una clave en el desplegable para elegirla: su ruta y de qué tipo es.
pub(super) fn key_label(key: &KeyInfo) -> String {
    let path = key.path.display().to_string();
    let (path, algorithm) = (mask::names(&path), &key.algorithm);
    if key.encrypted {
        trf!("{path}  ({algorithm}, cifrada)", path, algorithm)
    } else {
        format!("{path}  ({algorithm})")
    }
}

/// `true` si la sesión se autentica con una clave privada (de un fichero o
/// pegada).
fn uses_key(s: &Session) -> bool {
    s.protocol.is_ssh() && s.auth == AuthMethod::Key
}

fn uses_password(s: &Session) -> bool {
    match s.protocol {
        Protocol::Rdp | Protocol::Vnc => true,
        Protocol::Ssh | Protocol::Sftp => s.auth == AuthMethod::Password,
        Protocol::Ftp => !s.ftp.anonymous,
        Protocol::Telnet | Protocol::Serial => false,
    }
}

/// Qué secretos de los que se escriben en la ficha son los que usa la
/// sesión: la contraseña y la passphrase. `own_auth`: se autentica con lo
/// suyo y no con lo de su carpeta.
///
/// Lo que sale de KeePass, de Bitwarden o de una credencial guardada
/// (contraseña o clave pegada) no es un secreto propio del equipo. Es la
/// misma regla para lo que se guarda en el baúl y para lo que lleva consigo
/// una conexión temporal: una contraseña escrita antes de elegir otro método
/// no cuenta en ninguno de los dos sitios.
fn own_secrets(s: &Session, own_auth: bool) -> (bool, bool) {
    let own = own_auth
        && s.keepass.is_none()
        && s.bitwarden.is_none()
        && s.credential.is_none()
        && s.key_credential.is_none();
    (uses_password(s) && own, uses_key(s) && own)
}

impl SessionEditor {
    pub fn new(parent: Option<Uuid>) -> Self {
        Self::build(Session::default(), true, parent)
    }

    pub fn edit(session: Session, parent: Option<Uuid>) -> Self {
        Self::build(session, false, parent)
    }

    fn build(session: Session, is_new: bool, parent: Option<Uuid>) -> Self {
        Self {
            session,
            is_new,
            parent,
            original_parent: parent,
            password: String::new(),
            passphrase: String::new(),
            save_password: true,
            forget_password: false,
            forget_passphrase: false,
            error: None,
            keys: crate::keys::list(),
            serial_ports: crate::serial::available_ports(),
            backdrop: Default::default(),
            cert: Default::default(),
            totp: Default::default(),
            tags: Default::default(),
            notes_shown: false,
            keepass: Default::default(),
            embedded_rdp: crate::HAS_EMBEDDED_RDP,
            diagnose: false,
            save_as: Default::default(),
            new_credential: None,
            reuse: Default::default(),
            browser_note: None,
            pasted: Default::default(),
            temporary: false,
        }
    }

    /// Ficha de una conexión temporal: igual que la de un equipo nuevo,
    /// pero no se guarda en ningún sitio (véase [`super::temp_connect`]).
    pub fn temporary(session: Session) -> Self {
        let mut editor = Self::build(session, true, None);
        editor.temporary = true;
        editor
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        tree: &mut Tree,
        vault: &mut Option<Vault>,
    ) -> EditorResult {
        let mut result = EditorResult::Open;
        let mut open = true;
        let title = if self.is_new {
            tr("Nueva sesión")
        } else {
            tr("Editar sesión")
        };
        let max_height = (ctx.content_rect().height() - 150.0).max(240.0);
        egui::Window::new(title)
            .id(egui::Id::unique("session_editor"))
            .frame(super::chrome::window_frame(ctx))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(max_height)
                    .show(ui, |ui| self.body(ui, tree, vault));
                ui.add_space(6.0);
                if let Some(err) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, mask::message(err));
                }
                ui.separator();
                // (En dos filas si no caben en una.)
                ui.horizontal_wrapped(|ui| {
                    let mut save = None;
                    if ui.button(tr("Guardar")).clicked() {
                        save = Some(false);
                    }
                    if ui.button(tr("Guardar y conectar")).clicked() {
                        save = Some(true);
                    }
                    // Solo al crear: la sesión de un equipo que ya existe
                    // llevaría su identificador, y su pestaña se confundiría
                    // con las de él.
                    if self.is_new
                        && ui
                            .button(tr("⌛ Conexión temporal"))
                            .on_hover_text(tr(
                                "Conecta sin guardar el equipo: no se añade al árbol ni a los \
                                 recientes, y la contraseña que escribas se olvida al cerrar la \
                                 pestaña. De la carpeta elegida solo toma los ajustes",
                            ))
                            .clicked()
                    {
                        match self.temporary_session(tree) {
                            Ok(s) => result = EditorResult::ConnectTemporary(Box::new(s)),
                            Err(e) => self.error = Some(e),
                        }
                    }
                    if ui.button(tr("Cancelar")).clicked() {
                        result = EditorResult::Cancelled;
                    }
                    if super::diagnostics_view::icon_button(ui, tr("🩺 Probar conexión…"))
                        .on_hover_text(tr(
                            "Prueba la conexión con lo que hay en la ficha, sin guardarla",
                        ))
                        .clicked()
                    {
                        self.diagnose = true;
                    }
                    if let Some(connect) = save {
                        match self.commit(tree, vault) {
                            Ok(()) => result = EditorResult::Saved { connect },
                            Err(e) => self.error = Some(e),
                        }
                    }
                });
            });
        if !open {
            result = EditorResult::Cancelled;
        }
        result
    }

    /// El cuerpo de la ficha, sin la ventana ni los botones: lo usan también
    /// las conexiones temporales (véase [`super::temp_connect`]).
    pub(super) fn body(&mut self, ui: &mut egui::Ui, tree: &mut Tree, vault: &mut Option<Vault>) {
        self.form(ui, tree, vault.as_ref());
        if let Some(name) = self.new_credential.take() {
            self.create_credential(&name, vault.as_mut());
        }
        if let Some((purpose, reused)) = self.reuse.apply(tree, vault.as_mut()) {
            self.use_reused(purpose, reused);
        }
        if self.session.protocol.uses_network() {
            self.jumps_ui(ui, tree);
            let inherited = tree.inherited(self.parent);
            super::keepalive_view::host_section(
                ui,
                &mut self.session.keepalive,
                inherited.keepalive.as_ref(),
            );
            if self.session.protocol.is_ssh() {
                super::old_algorithms_view::host_ui(
                    ui,
                    &mut self.session.old_algorithms,
                    inherited.old_algorithms.as_ref(),
                );
            }
            if !self.temporary {
                // Encender un equipo que no está en el árbol no tiene
                // sentido: la entrada del menú es la de su ficha guardada.
                super::wol_view::host_section(ui, &mut self.session.wol, FIELD_WIDTH);
            }
        }
        if self.session.protocol == Protocol::Ssh {
            self.advanced_ssh(ui);
            self.browser_section(ui);
        }
        if self.session.protocol.has_terminal() {
            self.terminal_look(ui, tree);
            if self.session.protocol == Protocol::Ssh && self.session.server_info {
                let inherited = tree.inherited(self.parent).server_bar;
                let s = &mut self.session;
                let bar = &mut s.server_bar;
                super::server_bar::host_section(ui, s.id, bar, inherited.as_ref());
            }
        } else {
            let (session, parent) = (&mut self.session, self.parent);
            super::tree_look_view::session_color_ui(ui, tree, session, parent);
        }
    }

    fn form(&mut self, ui: &mut egui::Ui, tree: &Tree, vault: Option<&Vault>) {
        let embedded_rdp = self.embedded_rdp;
        let inherited = tree.inherited(self.parent);
        // Hereda la autenticación de su carpeta (si esta la define).
        let auth_from_folder =
            self.session.protocol.is_ssh() && self.session.inherit_auth && inherited.auth.is_some();
        let user_hint = match &inherited.username {
            Some((folder, user)) => trf!(
                "{user} (de la carpeta «{folder}»)",
                user = mask::user(user),
                folder = mask::folder(folder)
            ),
            None => String::new(),
        };
        let s = &mut self.session;
        egui::Grid::new("session_form")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(tr("Nombre"));
                masked_field(ui, &mut s.name, mask::host, |field| {
                    field
                        .hint_text(tr("p. ej. web-01 (opcional)"))
                        .desired_width(FIELD_WIDTH)
                });
                ui.end_row();

                ui.label(tr("Protocolo"));
                ui.horizontal(|ui| {
                    for p in Protocol::ALL {
                        if ui
                            .selectable_label(s.protocol == p, tr(p.label()))
                            .clicked()
                            && s.protocol != p
                        {
                            // Si el puerto era el predeterminado, se adapta.
                            if s.port == s.protocol.default_port() || s.port == 0 {
                                s.port = p.default_port();
                            }
                            s.protocol = p;
                        }
                    }
                });
                ui.end_row();

                if s.protocol.uses_network() {
                    ui.label(tr("Host"));
                    ui.horizontal(|ui| {
                        masked_field(ui, &mut s.host, mask::host, |field| {
                            field
                                .hint_text(tr("nombre o IP"))
                                .desired_width(FIELD_WIDTH - 110.0)
                        });
                        ui.label(tr("Puerto"));
                        ui.add(Number::new(&mut s.port).range(1..=65535).speed(1));
                    });
                    ui.end_row();
                }

                match s.protocol {
                    Protocol::Ssh | Protocol::Sftp => {
                        ui.label(tr("Usuario"));
                        masked_field(ui, &mut s.username, mask::user, |field| {
                            field
                                .hint_text(user_hint.as_str())
                                .desired_width(FIELD_WIDTH)
                        });
                        ui.end_row();
                        ui.label(tr("Autenticación"));
                        ui.vertical(|ui| {
                            if let Some((folder, method, key)) = &inherited.auth {
                                let detail = if *method == AuthMethod::Key && !key.is_empty() {
                                    format!("{} {}", tr(method.label()), mask::names(key))
                                } else {
                                    tr(method.label()).to_string()
                                };
                                ui.checkbox(
                                    &mut s.inherit_auth,
                                    trf!(
                                        "La de la carpeta «{folder}» ({detail})",
                                        folder = mask::folder(folder),
                                        detail
                                    ),
                                );
                            } else if s.inherit_auth {
                                ui.weak(tr(
                                    "Su carpeta ya no define la autenticación: se usa esta.",
                                ));
                            }
                            if !auth_from_folder {
                                ui.horizontal(|ui| {
                                    for m in AuthMethod::ALL {
                                        ui.selectable_value(&mut s.auth, m, tr(m.label()));
                                    }
                                });
                            }
                        });
                        ui.end_row();
                    }
                    Protocol::Rdp => {
                        ui.label(tr("Usuario"));
                        masked_field(ui, &mut s.username, mask::user, |field| {
                            field
                                .hint_text(user_hint.as_str())
                                .desired_width(FIELD_WIDTH)
                        });
                        ui.end_row();
                        ui.label(tr("Dominio"));
                        masked_field(ui, &mut s.rdp.domain, mask::user, |field| {
                            field.hint_text(tr("opcional")).desired_width(FIELD_WIDTH)
                        });
                        ui.end_row();
                    }
                    Protocol::Telnet => {
                        ui.label("");
                        ui.colored_label(
                            crate::theme::warn_color(),
                            tr("Telnet no cifra nada: úsalo solo en redes de confianza."),
                        );
                        ui.end_row();
                    }
                    Protocol::Ftp => {
                        super::ftp_ui::session_rows(ui, s, &user_hint, FIELD_WIDTH);
                    }
                    Protocol::Vnc | Protocol::Serial => {}
                }

                if auth_from_folder {
                    // La contraseña o la clave son las de la carpeta.
                } else if uses_password(s) {
                    ui.label(tr("Contraseña"));
                    ui.vertical(|ui| {
                        // Del baúl (lo que sigue) o de una entrada de KeePass.
                        let ssh = s.protocol.is_ssh();
                        let reuse = super::credentials_view::ReuseContext {
                            tree,
                            own: Some(s.id),
                            picker: &mut self.reuse,
                        };
                        if self.keepass.ui(
                            ui,
                            &mut s.keepass,
                            &mut s.bitwarden,
                            &mut s.credential,
                            super::keepass_view::Purpose::Password,
                            ssh,
                            vault,
                            FIELD_WIDTH,
                            reuse,
                        ) {
                            return;
                        }
                        let stored = vault.is_some_and(|v| v.contains(&s.password_key()));
                        let hint = if stored && !self.forget_password {
                            tr("guardada en el baúl (escribe para cambiarla)")
                        } else {
                            tr("se pedirá al conectar si se deja vacía")
                        };
                        ui.add(
                            egui::TextEdit::singleline(&mut self.password)
                                .password(true)
                                .hint_text(hint)
                                .desired_width(FIELD_WIDTH),
                        );
                        self.reuse.copied_ui(ui, &self.password, FIELD_WIDTH);
                        if self.temporary {
                            // No va al baúl: vale mientras dure la pestaña.
                            ui.weak(tr(
                                "Vale solo para esta conexión: se olvida al cerrar la pestaña.",
                            ));
                        } else if vault.is_some() {
                            ui.checkbox(&mut self.save_password, tr("Guardar en el baúl cifrado"));
                            if stored {
                                ui.checkbox(
                                    &mut self.forget_password,
                                    tr("Olvidar la contraseña guardada"),
                                );
                            }
                            let available = !self.password.is_empty() || stored;
                            if let Some(name) = self.save_as.ui(ui, available) {
                                self.new_credential = Some(name);
                            }
                        } else {
                            ui.weak(tr("Baúl bloqueado: la contraseña no se guardará."));
                        }
                        if s.protocol == Protocol::Vnc {
                            ui.weak(tr(
                                "VNC no cifra la sesión y solo usa 8 caracteres de contraseña.",
                            ));
                        }
                    });
                    ui.end_row();
                } else if s.protocol.is_ssh() && s.auth == AuthMethod::Key {
                    ui.label(tr("Clave privada"));
                    ui.vertical(|ui| {
                        // Pegada en el baúl: se encarga ella de la clave y
                        // de su passphrase.
                        if self.pasted.ui(ui, s, vault, FIELD_WIDTH) {
                            return;
                        }
                        ui.horizontal(|ui| {
                            masked_field(ui, &mut s.key_path, mask::names, |field| {
                                field
                                    .hint_text("~/.ssh/id_ed25519")
                                    .desired_width(FIELD_WIDTH - 86.0)
                            });
                            egui::ComboBox::from_id_salt("key_picker")
                                .selected_text("…")
                                .width(24.0)
                                .show_ui(ui, |ui| {
                                    if self.keys.is_empty() {
                                        ui.weak(tr("No se han encontrado claves"));
                                    }
                                    for k in &self.keys {
                                        if ui.selectable_label(false, key_label(k)).clicked() {
                                            s.key_path = k.path.display().to_string();
                                        }
                                    }
                                });
                            if ui
                                .button("📂")
                                .on_hover_text(tr("Elegir el fichero de la clave"))
                                .clicked()
                                && let Some(path) = rfd::FileDialog::new()
                                    .set_title(tr("Clave privada SSH"))
                                    .pick_file()
                            {
                                s.key_path = path.display().to_string();
                            }
                        });
                        self.cert.ui(ui, &s.key_path, &mut s.cert_path, FIELD_WIDTH);
                        // La passphrase: del baúl o de una entrada de KeePass.
                        let reuse = super::credentials_view::ReuseContext {
                            tree,
                            own: Some(s.id),
                            picker: &mut self.reuse,
                        };
                        if self.keepass.ui(
                            ui,
                            &mut s.keepass,
                            &mut s.bitwarden,
                            &mut s.credential,
                            super::keepass_view::Purpose::Passphrase,
                            true,
                            vault,
                            FIELD_WIDTH,
                            reuse,
                        ) {
                            return;
                        }
                        let stored = vault.is_some_and(|v| v.contains(&s.passphrase_key()));
                        let hint = if stored && !self.forget_passphrase {
                            tr("passphrase guardada en el baúl")
                        } else {
                            tr("passphrase (si la clave está cifrada)")
                        };
                        ui.add(
                            egui::TextEdit::singleline(&mut self.passphrase)
                                .password(true)
                                .hint_text(hint)
                                .desired_width(FIELD_WIDTH),
                        );
                        self.reuse.copied_ui(ui, &self.passphrase, FIELD_WIDTH);
                        if self.temporary {
                            ui.weak(tr(
                                "Vale solo para esta conexión: se olvida al cerrar la pestaña.",
                            ));
                        } else if vault.is_some() {
                            if stored {
                                ui.checkbox(
                                    &mut self.forget_passphrase,
                                    tr("Olvidar la passphrase guardada"),
                                );
                            }
                            let available = !self.passphrase.is_empty() || stored;
                            if let Some(name) = self.save_as.ui(ui, available) {
                                self.new_credential = Some(name);
                            }
                        } else {
                            ui.weak(tr("Baúl bloqueado: la passphrase no se guardará."));
                        }
                    });
                    ui.end_row();
                } else if s.protocol.is_ssh() {
                    ui.label("");
                    ui.weak(tr("Se usarán las claves cargadas en ssh-agent / Pageant."));
                    ui.end_row();
                }

                if s.protocol.is_ssh() {
                    ui.label(tr("Segundo factor"));
                    let key = s.totp_key();
                    let usage = if self.temporary {
                        TotpUse::Once
                    } else if self.is_new {
                        TotpUse::SavedOrOnce
                    } else {
                        TotpUse::Saved
                    };
                    let autofill = &mut s.totp_autofill;
                    self.totp.ui(ui, vault, &key, autofill, FIELD_WIDTH, usage);
                    ui.end_row();
                }

                if s.protocol == Protocol::Rdp {
                    ui.label(tr("Cliente"));
                    ui.vertical(|ui| {
                        if embedded_rdp {
                            ui.horizontal(|ui| {
                                ui.selectable_value(
                                    &mut s.rdp.embedded,
                                    true,
                                    tr("Integrado (pestaña)"),
                                );
                                ui.selectable_value(&mut s.rdp.embedded, false, tr("Externo"));
                            });
                        } else if crate::HAS_EMBEDDED_RDP {
                            ui.weak(tr(
                                "Externo: el cliente integrado está desactivado en Ajustes.",
                            ));
                        } else {
                            ui.weak(tr("Externo: esta edición no incluye el cliente integrado."));
                        }
                        if !(s.rdp.embedded && embedded_rdp) {
                            ui.weak(trf!(
                                "Se usará {client}",
                                client = crate::rdp::client_description()
                            ));
                        }
                    });
                    ui.end_row();

                    ui.label(tr("Pantalla"));
                    ui.vertical(|ui| {
                        let fixed_size = if s.rdp.embedded && embedded_rdp {
                            ui.checkbox(&mut s.rdp.fit_window, tr("Usar el tamaño de la pestaña"));
                            // (Depende de la anterior: va sangrada debajo.)
                            ui.add_enabled_ui(s.rdp.fit_window, |ui| {
                                ui.indent("rdp_ajustar_escritorio", |ui| {
                                    ui.checkbox(
                                        &mut s.rdp.dynamic_resize,
                                        tr("Ajustar el escritorio al tamaño de la pestaña"),
                                    )
                                    .on_hover_text(tr(
                                        "Cuando cambia el tamaño de la pestaña se pide al \
                                         servidor otro tamaño de escritorio, sin reconectar. Si \
                                         el servidor no lo admite, la imagen se escala como \
                                         hasta ahora.",
                                    ));
                                });
                            });
                            !s.rdp.fit_window
                        } else {
                            ui.checkbox(&mut s.rdp.fullscreen, tr("Pantalla completa"));
                            !s.rdp.fullscreen
                        };
                        ui.add_enabled_ui(fixed_size, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(Number::new(&mut s.rdp.width).range(640..=7680));
                                ui.label("×");
                                ui.add(Number::new(&mut s.rdp.height).range(480..=4320));
                            });
                        });
                        ui.checkbox(&mut s.rdp.clipboard, tr("Compartir portapapeles"));
                        if s.rdp.embedded && embedded_rdp {
                            ui.checkbox(
                                &mut s.rdp.audio,
                                tr("Reproducir el sonido del equipo remoto"),
                            )
                            .on_hover_text(tr(
                                "Se oye por la salida de audio de este equipo. Si no hay \
                                 ninguna, se avisa y la sesión sigue sin sonido.",
                            ));
                        }
                    });
                    ui.end_row();
                    if s.rdp.embedded && embedded_rdp {
                        crate::ui::desktop_view::keyboard_row(ui, &mut s.rdp.keyboard);
                    }
                }

                if s.protocol == Protocol::Serial {
                    ui.label(tr("Dispositivo"));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut s.serial.device)
                                .hint_text(if cfg!(windows) {
                                    "COM3"
                                } else {
                                    "/dev/ttyUSB0"
                                })
                                .desired_width(FIELD_WIDTH - 60.0),
                        );
                        egui::ComboBox::from_id_salt("serial_ports")
                            .selected_text("…")
                            .width(24.0)
                            .show_ui(ui, |ui| {
                                if self.serial_ports.is_empty() {
                                    ui.weak(tr("No se han detectado puertos serie"));
                                }
                                for port in &self.serial_ports {
                                    if ui.selectable_label(false, port).clicked() {
                                        s.serial.device = port.clone();
                                    }
                                }
                            });
                    });
                    ui.end_row();

                    ui.label(tr("Velocidad"));
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("serial_baud")
                            .selected_text(trf!("{baud} baudios", baud = s.serial.baud))
                            .show_ui(ui, |ui| {
                                for baud in BAUD_RATES {
                                    ui.selectable_value(&mut s.serial.baud, baud, baud.to_string());
                                }
                            });
                        ui.add(
                            Number::new(&mut s.serial.baud)
                                .range(50..=4_000_000)
                                .speed(100),
                        );
                    });
                    ui.end_row();

                    ui.label(tr("Formato"));
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("serial_data")
                            .selected_text(trf!("{bits} bits", bits = s.serial.data_bits))
                            .width(70.0)
                            .show_ui(ui, |ui| {
                                for bits in [5u8, 6, 7, 8] {
                                    ui.selectable_value(
                                        &mut s.serial.data_bits,
                                        bits,
                                        trf!("{bits} bits", bits),
                                    );
                                }
                            });
                        let parity = |p: SerialParity| match p {
                            SerialParity::None => tr("Sin paridad"),
                            SerialParity::Odd => tr("Impar"),
                            SerialParity::Even => tr("Par"),
                        };
                        egui::ComboBox::from_id_salt("serial_parity")
                            .selected_text(parity(s.serial.parity))
                            .width(100.0)
                            .show_ui(ui, |ui| {
                                for p in [SerialParity::None, SerialParity::Odd, SerialParity::Even]
                                {
                                    ui.selectable_value(&mut s.serial.parity, p, parity(p));
                                }
                            });
                        egui::ComboBox::from_id_salt("serial_stop")
                            .selected_text(trf!("{bits} de parada", bits = s.serial.stop_bits))
                            .width(100.0)
                            .show_ui(ui, |ui| {
                                for bits in [1u8, 2] {
                                    ui.selectable_value(
                                        &mut s.serial.stop_bits,
                                        bits,
                                        trf!("{bits} de parada", bits),
                                    );
                                }
                            });
                    });
                    ui.end_row();

                    ui.label(tr("Control de flujo"));
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut s.serial.flow, SerialFlow::None, tr("Ninguno"));
                        ui.selectable_value(&mut s.serial.flow, SerialFlow::Software, "XON/XOFF");
                        ui.selectable_value(&mut s.serial.flow, SerialFlow::Hardware, "RTS/CTS");
                    });
                    ui.end_row();
                }

                // Una conexión temporal no está en ninguna carpeta: la
                // elige su botón «Guardar en el árbol…».
                if !self.temporary {
                    ui.label(tr("Carpeta"));
                    let folders = tree.folder_paths();
                    let current = self
                        .parent
                        .and_then(|id| folders.iter().find(|(fid, _)| *fid == id))
                        .map(|(_, path)| mask::names(path).into_owned())
                        .unwrap_or_else(|| tr("(raíz)").into());
                    egui::ComboBox::from_id_salt("folder_picker")
                        .selected_text(current)
                        .width(FIELD_WIDTH)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.parent, None, tr("(raíz)"));
                            for (id, path) in &folders {
                                let path = mask::names(path);
                                ui.selectable_value(&mut self.parent, Some(*id), path);
                            }
                        });
                    ui.end_row();
                }

                super::tags_view::session_rows(
                    ui,
                    &mut self.tags,
                    s,
                    tree,
                    self.parent,
                    FIELD_WIDTH,
                );

                ui.label(tr("Notas"));
                super::notes_view::field(ui, &mut s.notes, &mut self.notes_shown, FIELD_WIDTH);
                ui.end_row();
            });
    }

    /// Lista ordenada de saltos (bastiones SSH) para llegar al equipo.
    fn jumps_ui(&mut self, ui: &mut egui::Ui, tree: &Tree) {
        let inherited = tree.inherited(self.parent);
        let parent = self.parent;
        let s = &mut self.session;
        // Si ni el equipo ni su carpeta dicen nada, los saltos los pone el
        // perfil de red activo (véase `crate::net_profile`).
        let effective = {
            let mut resolved = tree.resolve(s, parent);
            crate::net_profile::fill(&mut resolved);
            resolved.jumps.len()
        };
        let header = if effective == 0 {
            tr("Saltos (bastiones SSH): conexión directa").to_string()
        } else {
            trf!("Saltos (bastiones SSH): {count}", count = effective)
        };
        egui::CollapsingHeader::new(header)
            .id_salt("session_jumps")
            .default_open(effective > 0)
            .show(ui, |ui| {
                ui.weak(tr(
                    "Se conecta al primero, desde él al segundo, y así hasta el destino. \
                     Cada salto es una sesión SSH del árbol.",
                ));
                if let Some((folder, jumps)) = &inherited.jumps {
                    ui.checkbox(
                        &mut s.inherit_jumps,
                        trf!(
                            "Usar los saltos de la carpeta «{folder}»",
                            folder = mask::folder(folder)
                        ),
                    );
                    if s.inherit_jumps && jumps.is_empty() {
                        ui.weak(tr("La carpeta indica conexión directa, sin saltos."));
                    }
                } else if s.inherit_jumps {
                    ui.weak(tr(
                        "Su carpeta ya no define saltos: se usan los de esta sesión.",
                    ));
                }
                let inheriting = s.inherit_jumps && inherited.jumps.is_some();
                if !inheriting {
                    jump_list_ui(ui, tree, &mut s.jumps, Some(s.id), "session");
                }

                // Camino resultante (incluye los saltos que cada salto
                // necesite a su vez) o el motivo por el que no es válido.
                let mut resolved = tree.resolve(s, parent);
                // De dónde salen, si no es de aquí: el perfil de red.
                if let Some(profile) = crate::net_profile::fill(&mut resolved) {
                    ui.weak(trf!(
                        "Ni el equipo ni su carpeta indican saltos: usa los del perfil de red \
                        «{perfil}». Lo que pongas aquí manda sobre el perfil.",
                        perfil = mask::names(&profile)
                    ));
                }
                if !resolved.jumps.is_empty() {
                    match tree.jump_path(&resolved) {
                        Ok(path) => {
                            let mut route = vec![tr("este equipo").to_string()];
                            route.extend(
                                path.iter()
                                    .map(|hop| mask::names(&hop.display_name()).into_owned()),
                            );
                            // (Sin apuntarlo como un nombre: se puede estar
                            // escribiendo, y se quedaría cada trozo. Lo apunta
                            // su campo, al salir de él.)
                            route.push(if s.protocol.uses_network() && !s.host.trim().is_empty() {
                                mask::names(s.host.trim()).into_owned()
                            } else {
                                tr("destino").to_string()
                            });
                            ui.label(trf!("Camino: {route}", route = route.join("  >  ")));
                        }
                        Err(e) => {
                            ui.colored_label(ui.visuals().error_fg_color, mask::message(&e));
                        }
                    }
                    if s.protocol == Protocol::Rdp && !(s.rdp.embedded && self.embedded_rdp) {
                        ui.colored_label(
                            crate::theme::warn_color(),
                            tr("Los saltos solo funcionan con el cliente RDP integrado."),
                        );
                    }
                }
            });
    }

    /// Reenvío X11 y túneles (solo terminales SSH).
    fn advanced_ssh(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.session;
        let configured = s.x11_forwarding
            || !s.tunnels.is_empty()
            || !s.on_connect.trim().is_empty()
            || s.agent_forwarding
            || s.bypass_proxy;
        egui::CollapsingHeader::new(tr("Avanzado: órdenes al conectar, agente, X11 y túneles"))
            .id_salt("ssh_advanced")
            .default_open(configured)
            .show(ui, |ui| {
                ui.label(tr("Órdenes al conectar"));
                masked_text(ui, &mut s.on_connect, mask::foreign, |field| {
                    field
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(2)
                        .desired_width(430.0)
                        .hint_text(tr("una por línea; por ejemplo: cd /var/log"))
                })
                .on_hover_text(tr(
                    "Se escriben solas en el terminal cuando la shell termina de saludar, \
                     también al reconectar (con tmux, solo al crear la sesión). Admiten las \
                     variables de los snippets: {{host}}, {{usuario}}, {{nombre}}, {{fecha}}…",
                ));
                ui.checkbox(
                    &mut s.agent_forwarding,
                    tr("Reenviar el agente SSH (como ssh -A)"),
                )
                .on_hover_text(tr(
                    "Las claves de tu agente SSH quedan disponibles en este equipo para \
                         saltar desde él a otros. Quien administre ese equipo puede usarlas \
                         mientras dure la sesión: actívalo solo en equipos de confianza",
                ));
                ui.checkbox(
                    &mut s.bypass_proxy,
                    tr("Conectar directamente, sin el proxy de salida de los ajustes"),
                )
                .on_hover_text(match crate::net_profile::current() {
                    // De dónde sale el proxy que se saltaría.
                    Some(active) => trf!(
                        "Ahora el proxy lo pone el perfil de red «{perfil}»; esta casilla lo \
                         salta para este equipo",
                        perfil = mask::names(&active.name)
                    ),
                    None => tr("Vale para el proxy de ⚙ Ajustes ➡ Conexiones").to_string(),
                });
                ui.checkbox(
                    &mut s.containers_sudo,
                    tr("Usar sudo para docker/podman (en «🐳 Contenedores…»)"),
                )
                .on_hover_text(tr(
                    "Para equipos donde el usuario no está en el grupo docker. Se usa «sudo -n»: \
                     si sudo pide contraseña, se dice y no se espera",
                ));
                ui.add_space(4.0);
                ui.checkbox(
                    &mut s.x11_forwarding,
                    tr("Reenviar aplicaciones gráficas (X11)"),
                )
                .on_hover_text(tr("Necesita un servidor X local: el escritorio en Linux, \
                     VcXsrv/Xming en Windows o XQuartz en macOS"));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.strong(tr("Túneles"));
                    if ui.small_button(tr("➕ Añadir")).clicked() {
                        s.tunnels.push(Tunnel::default());
                    }
                });
                let mut remove = None;
                for (i, t) in s.tunnels.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt(("tunnel_kind", i))
                            .selected_text(tr(t.kind.label()))
                            .width(150.0)
                            .show_ui(ui, |ui| {
                                for kind in TunnelKind::ALL {
                                    ui.selectable_value(&mut t.kind, kind, tr(kind.label()));
                                }
                            });
                        masked_field(ui, &mut t.listen_host, mask::host, |field| {
                            field.desired_width(90.0).hint_text(tr("escucha"))
                        })
                        .on_hover_text(match t.kind {
                            TunnelKind::Remote => tr("Dirección de escucha en el servidor"),
                            _ => tr("Dirección de escucha en este equipo"),
                        });
                        ui.add(Number::new(&mut t.listen_port).range(1..=65535));
                        if t.kind != TunnelKind::Dynamic {
                            ui.label(tr("hacia"));
                            masked_field(ui, &mut t.target_host, mask::host, |field| {
                                field.desired_width(110.0).hint_text(tr("destino"))
                            });
                            ui.add(Number::new(&mut t.target_port).range(1..=65535));
                        }
                        if ui
                            .small_button("🗑")
                            .on_hover_text(tr("Quitar túnel"))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    s.tunnels.remove(i);
                }
                if s.tunnels.is_empty() {
                    ui.weak(tr(
                        "Sin túneles. Se abren al conectar el terminal y se cierran con él.",
                    ));
                }
            });
    }

    /// El navegador tunelizado de este equipo: a dónde entra y su perfil
    /// (véase [`crate::browser`]).
    fn browser_section(&mut self, ui: &mut egui::Ui) {
        let configured = !self.session.browser_url.trim().is_empty();
        let id = self.session.id;
        let mut note = None;
        egui::CollapsingHeader::new(tr("Navegador tunelizado"))
            .id_salt("session_browser")
            .default_open(configured)
            .show(ui, |ui| {
                note = super::browser_view::host_section(ui, id, &mut self.session.browser_url);
                if let Some(message) = &self.browser_note {
                    ui.weak(mask::foreign(message));
                }
            });
        if let Some(note) = note {
            self.browser_note = Some(note);
        }
    }

    /// Aspecto del terminal de este equipo: barra de información y fondo.
    fn terminal_look(&mut self, ui: &mut egui::Ui, tree: &Tree) {
        let inherited = tree.inherited(self.parent);
        let s = &mut self.session;
        let configured =
            s.backdrop.is_some() || !s.server_info || s.color.is_some() || s.tmux.is_some();
        egui::CollapsingHeader::new(tr("Terminal: color de la pestaña, barra y fondo"))
            .id_salt("terminal_look")
            .default_open(configured)
            .show(ui, |ui| {
                super::util::tab_color_ui(ui, tr("Color propio para su pestaña"), &mut s.color);
                if let Some((folder, _)) = &inherited.color
                    && s.color.is_none()
                {
                    ui.weak(trf!(
                        "Sin color propio se usa el de la carpeta «{folder}».",
                        folder = mask::folder(folder)
                    ));
                }
                if s.protocol == Protocol::Ssh {
                    ui.checkbox(
                        &mut s.server_info,
                        tr("Mostrar la barra de información del servidor"),
                    )
                    .on_hover_text(tr(
                        "CPU, memoria, disco, red… Se consultan por un canal aparte de la \
                         misma conexión. Desmárcalo en equipos sin shell POSIX (routers, \
                         conmutadores) o donde no quieras órdenes adicionales",
                    ));
                }
                if let Some(folder) = &inherited.server_info_off
                    && s.protocol == Protocol::Ssh
                {
                    ui.weak(trf!(
                        "La carpeta «{folder}» desactiva la barra en sus equipos.",
                        folder = mask::folder(folder)
                    ));
                }
                if s.protocol == Protocol::Ssh {
                    super::tmux_view::session_ui(ui, &mut s.tmux, inherited.tmux.as_ref());
                }
                if let Some(folder) = &inherited.backdrop
                    && s.backdrop.is_none()
                {
                    ui.weak(trf!(
                        "Sin fondo propio se usa el de la carpeta «{folder}».",
                        folder = mask::folder(folder)
                    ));
                }
                let mut own = s.backdrop.is_some();
                if ui
                    .checkbox(&mut own, tr("Fondo propio para este equipo"))
                    .on_hover_text(tr(
                        "Sustituye al fondo del tema: por ejemplo, «PRODUCCIÓN» en rojo \
                         para no confundir servidores",
                    ))
                    .changed()
                {
                    s.backdrop = own.then(Default::default);
                }
                if let Some(backdrop) = &mut s.backdrop {
                    ui.set_max_width(440.0);
                    self.backdrop.show(ui, backdrop, "session");
                }
            });
    }

    /// «Guardar como credencial del baúl…»: crea la credencial con la
    /// contraseña (o la passphrase) escrita o la que ya tenía en el baúl, y
    /// el equipo pasa a usarla.
    fn create_credential(&mut self, name: &str, vault: Option<&mut Vault>) {
        let Some(vault) = vault else {
            return;
        };
        let s = &mut self.session;
        let (typed, stored) = if s.protocol.is_ssh() && s.auth == AuthMethod::Key {
            (&self.passphrase, s.own_passphrase_key())
        } else {
            (&self.password, s.own_password_key())
        };
        let created = super::credentials_view::create_from_form(
            vault,
            name,
            s.username.trim(),
            typed,
            &stored,
        );
        match created {
            Ok(id) => {
                s.credential = Some(id);
                s.keepass = None;
                s.bitwarden = None;
                self.password.clear();
                self.passphrase.clear();
                self.save_as.done();
            }
            Err(e) => self.save_as.failed(e),
        }
    }

    /// La contraseña propia de este equipo se ha convertido en credencial
    /// desde otra ventana: la ficha abierta pasa a usarla (si no, al
    /// guardarla se quedaría sin ninguna). Salvo que se haya escrito otra.
    pub(super) fn adopt_credential(&mut self, done: &crate::credentials::reuse::Converted) {
        if self.password.is_empty() && self.passphrase.is_empty() {
            super::credentials_view::adopt(&mut self.session, done);
        }
    }

    /// La contraseña elegida de otro equipo: su credencial (la convertida)
    /// o una copia, que se guarda como propia al guardar la ficha.
    fn use_reused(
        &mut self,
        purpose: super::keepass_view::Purpose,
        reused: super::credentials_view::Reused,
    ) {
        let s = &mut self.session;
        s.keepass = None;
        s.bitwarden = None;
        match reused {
            super::credentials_view::Reused::Credential(id) => s.credential = Some(id),
            super::credentials_view::Reused::Copy(secret) => {
                s.credential = None;
                if purpose == super::keepass_view::Purpose::Passphrase {
                    self.passphrase = secret.to_string();
                    self.forget_passphrase = false;
                } else {
                    self.password = secret.to_string();
                    self.save_password = true;
                    self.forget_password = false;
                }
            }
        }
    }

    /// Los secretos escritos en la ficha que usa `s` al conectar: para una
    /// conexión temporal, que no los guarda en el baúl (viven en memoria
    /// mientras está abierta). `own_auth`, como en [`own_secrets`].
    fn typed_secrets(&self, s: &Session, own_auth: bool) -> Result<Secrets, String> {
        let (password, passphrase) = own_secrets(s, own_auth);
        let mut secrets = Secrets::default();
        if password {
            secrets.password = self.password.clone();
        }
        // Una clave pegada trae su propia passphrase.
        match self.pasted.pending() {
            Some(pasted) if uses_key(s) && own_auth => {
                secrets.private_key = pasted.text.to_string();
                secrets.passphrase = pasted.passphrase.to_string();
            }
            _ if passphrase => secrets.passphrase = self.passphrase.clone(),
            _ => {}
        }
        // El segundo factor es siempre del equipo, aunque la autenticación
        // sea la de su carpeta.
        if s.protocol.is_ssh() {
            secrets.totp = self.totp.typed()?.filter(|_| s.totp_autofill);
        }
        Ok(secrets)
    }

    /// La sesión de la ficha lista para conectar sin guardarla. Sale como si
    /// se hubiera guardado en la carpeta elegida (usuario, autenticación,
    /// saltos, keepalive, color…) y lleva consigo, solo en memoria, los
    /// secretos que se habrían guardado en el baúl. Es la de «Conexión
    /// temporal» en esta ficha y la de la ventana de
    /// [`super::temp_connect`].
    pub(super) fn temporary_session(&self, tree: &Tree) -> Result<Session, String> {
        let s = self.normalized(tree)?;
        // Lo heredado se deja como sale de aquí, marcas incluidas: así valen
        // la contraseña o la clave de la carpeta (`secret_owner`) y se
        // respeta su «conexión directa» (sin `inherit_jumps`, el perfil de
        // red metería sus saltos: véase `crate::net_profile`).
        let mut session = tree.resolve(&s, self.parent);
        let own_auth = session.secret_owner.is_none();
        let secrets = self.typed_secrets(&s, own_auth)?;
        // Sin secreto no hay con qué rellenar el código.
        session.totp_autofill = secrets.totp.is_some();
        session.secrets = secrets.held();
        session.temporary = true;
        session.temporary_folder = self.parent;
        // Lo que solo tiene sentido en un equipo del árbol.
        session.favorite = false;
        session.wol = None;
        Ok(session)
    }

    /// La ficha tal como está, para «🩺 Probar conexión…»: con los secretos
    /// escritos en ella, que aún no están en el baúl. A medias también se
    /// prueba (el informe dice qué le falta).
    pub(super) fn to_diagnose(&self, tree: &Tree) -> Session {
        let mut raw = self
            .normalized(tree)
            .unwrap_or_else(|_| self.session.clone());
        let own_auth = tree.resolve(&raw, self.parent).secret_owner.is_none();
        let secrets = self.typed_secrets(&raw, own_auth).unwrap_or_default();
        raw.secrets = secrets.held();
        raw
    }

    /// La sesión de la ficha lista para usarse: con el texto recortado, lo
    /// que no corresponde al protocolo quitado y todo comprobado tal como se
    /// va a conectar.
    pub(super) fn normalized(&self, tree: &Tree) -> Result<Session, String> {
        let mut s = self.session.clone();
        // Una clave recién pegada aún no es una credencial del baúl, pero ya
        // es la clave de esta ficha: al guardarla se crea su credencial y,
        // en una conexión temporal, se queda en memoria.
        if let Some(pasted) = self.pasted.pending() {
            s.key_credential = None;
            let mut secrets = Secrets::default();
            secrets.private_key = pasted.text.to_string();
            s.secrets = secrets.held();
        }
        s.name = s.name.trim().to_string();
        s.host = s.host.trim().to_string();
        s.username = s.username.trim().to_string();
        s.key_path = s.key_path.trim().to_string();
        s.cert_path = s.cert_path.trim().to_string();
        s.serial.device = s.serial.device.trim().to_string();
        for t in &mut s.tunnels {
            t.listen_host = t.listen_host.trim().to_string();
            t.target_host = t.target_host.trim().to_string();
        }
        if s.protocol != Protocol::Ssh {
            // Túneles, X11 y tmux solo tienen sentido en un terminal SSH.
            s.tunnels.clear();
            s.x11_forwarding = false;
            s.tmux = None;
            s.server_bar = None;
            s.browser_url.clear();
        }
        // Una clave pegada es de la autenticación con clave privada: con
        // otra, no se usa (y su hueco en el baúl es el de la credencial).
        if !uses_key(&s) {
            s.key_credential = None;
        } else if s.key_credential.is_some() || s.secrets.is_some() {
            // Trae su propia passphrase. Lo que se eligiera antes para la de
            // un fichero ya no se ve en la ficha, y al conectar la de KeePass
            // o la de Bitwarden pisaría la suya.
            s.keepass = None;
            s.bitwarden = None;
            s.credential = None;
        }
        // La página de inicio del navegador: solo http y https.
        s.browser_url = crate::browser::check_url(&s.browser_url)?;
        crate::tmux::clean(&mut s.tmux)?;
        if s.protocol != Protocol::Ftp {
            s.ftp = Default::default();
        }
        if !s.protocol.uses_network() {
            s.jumps.clear();
        }
        if !s.protocol.has_terminal() {
            s.backdrop = None;
        }
        if let Some(backdrop) = &mut s.backdrop {
            backdrop.sanitize();
        }
        // Se valida tal como se conectará: con lo que herede de su carpeta.
        let resolved = tree.resolve(&s, self.parent);
        resolved.validate()?;
        // Los saltos deben formar un camino válido (sin bucles, todos SSH).
        tree.jump_path(&resolved)?;
        let own_auth = !(s.inherit_auth && resolved.secret_owner.is_some());
        super::keepass_view::commit(&mut s, own_auth)?;
        super::bitwarden_view::commit(&mut s, own_auth)?;
        Ok(s)
    }

    /// Valida y guarda la sesión (y sus secretos en el baúl).
    pub(super) fn commit(
        &mut self,
        tree: &mut Tree,
        vault: &mut Option<Vault>,
    ) -> Result<(), String> {
        let mut s = self.normalized(tree)?;
        // La clave recién pegada se guarda en el baúl como credencial, y el
        // equipo pasa a usarla: un equipo del árbol no lleva secretos en
        // memoria (eso es de las conexiones temporales).
        if uses_key(&s) {
            self.pasted.commit(&mut s, vault.as_mut())?;
        }
        s.secrets = None;
        let resolved = tree.resolve(&s, self.parent);
        let own_auth = !(s.inherit_auth && resolved.secret_owner.is_some());
        // Lo que no es un secreto propio del equipo no se guarda (ni se
        // conserva) en el baúl. (Las claves propias: con una credencial,
        // `password_key` es la de la credencial, que la ficha no toca nunca.)
        let (with_password, with_passphrase) = own_secrets(&s, own_auth);

        if let Some(vault) = vault {
            let res = (|| -> anyhow::Result<()> {
                if with_password && !self.password.is_empty() && self.save_password {
                    vault.set(&s.own_password_key(), &self.password)?;
                } else if self.forget_password || !with_password {
                    vault.remove(&s.own_password_key())?;
                }
                if with_passphrase && !self.passphrase.is_empty() {
                    vault.set(&s.own_passphrase_key(), &self.passphrase)?;
                } else if self.forget_passphrase || !with_passphrase {
                    vault.remove(&s.own_passphrase_key())?;
                }
                Ok(())
            })();
            res.map_err(|e| {
                trf!(
                    "No se pudo actualizar el baúl: {error}",
                    error = format!("{e:#}")
                )
            })?;
        }
        self.totp.commit(&mut s, vault.as_mut())?;

        let id = s.id;
        tree.upsert_session(self.parent, s.clone());
        if !self.is_new && self.parent != self.original_parent {
            tree.move_node(id, self.parent);
        }
        self.session = s;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un equipo que entra con la clave de un fichero, y cuya passphrase
    /// sale de KeePass.
    fn with_key_file() -> Session {
        Session {
            name: "web-01".into(),
            host: "10.0.0.9".into(),
            username: "ana".into(),
            auth: AuthMethod::Key,
            key_path: "~/.ssh/id_ed25519".into(),
            keepass: Some(crate::keepass::KeePassRef {
                file: "~/claves.kdbx".into(),
                entry: Uuid::new_v4(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// Con el modo presentación, un nombre a medio escribir no tapa las
    /// palabras de la interfaz («por», al teclear «portal»); entero, sí se tapa.
    #[test]
    fn a_host_being_typed_is_not_learned_piece_by_piece() {
        use crate::ui::host_combo::tests::Screen;
        const PLAIN: &str = "Se sale por aquí";
        mask::presenting(|| {
            let mut tree = Tree::default();
            // (Con un salto, para que salga la línea del camino.)
            let jump = Session {
                host: "zzbastion.lan".into(),
                ..Default::default()
            };
            let session = Session {
                jumps: vec![jump.id],
                ..Default::default()
            };
            tree.upsert_session(None, jump);
            let form = SessionEditor::edit(session, None);
            let mut screen = Screen::new((form, tree), |(form, tree), ui| {
                ui.label(mask::message(PLAIN));
                form.body(ui, tree, &mut None);
            });
            screen.click("nombre o IP");
            for (piece, typed) in [("por", "por"), ("tal.zz", "portal.zz")] {
                screen.write(piece);
                assert_eq!(screen.state.0.session.host, typed);
                assert!(screen.sees(PLAIN), "{:?}", screen.texts());
            }
            screen.key(egui::Key::Tab);
            assert!(!screen.sees("portal.zz"), "{:?}", screen.texts());
        });
    }

    #[test]
    fn a_pasted_key_forgets_where_the_passphrase_of_a_file_came_from() {
        let tree = Tree::default();
        let mut form = SessionEditor::edit(with_key_file(), None);
        assert!(form.normalized(&tree).unwrap().keepass.is_some());
        // Con una clave pegada, KeePass pisaría su passphrase al conectar (y
        // la ficha ya no lo enseña, así que no se podría quitar).
        form.session.key_credential = Some(Uuid::new_v4());
        assert!(form.normalized(&tree).unwrap().keepass.is_none());
        form.session.keepass = None;
        form.session.credential = Some(Uuid::new_v4());
        assert!(form.normalized(&tree).unwrap().credential.is_none());
        // Con contraseña, la clave pegada no cuenta y lo suyo se queda.
        form.session = Session {
            auth: AuthMethod::Password,
            key_credential: Some(Uuid::new_v4()),
            ..with_key_file()
        };
        let saved = form.normalized(&tree).unwrap();
        assert!(saved.keepass.is_some() && saved.key_credential.is_none());
    }

    /// «Probar conexión…» prueba lo que hay en la ficha, sin guardarlo antes.
    #[test]
    fn the_connection_test_uses_what_is_typed() {
        let tree = Tree::default();
        let session = Session {
            host: "10.0.0.1".into(),
            auth: AuthMethod::Password,
            ..Default::default()
        };
        let mut form = SessionEditor::edit(session, None);
        let typed = |form: &SessionEditor| {
            let secrets = form.to_diagnose(&tree).secrets;
            secrets.map(|secrets| secrets.password.clone())
        };
        // Sin escribir nada, vale lo que haya en el baúl.
        assert_eq!(typed(&form), None);
        form.password = "s3creta".into();
        assert_eq!(typed(&form).as_deref(), Some("s3creta"));
        // A medias también se prueba.
        form.session.host.clear();
        assert!(form.normalized(&tree).is_err());
        assert_eq!(typed(&form).as_deref(), Some("s3creta"));
        // Lo escrito antes de elegir otro método no cuenta.
        form.session.auth = AuthMethod::Agent;
        assert_eq!(typed(&form), None);
    }
}
