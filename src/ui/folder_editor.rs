//! Editor de una carpeta: su nombre y los valores que da a los equipos que
//! contiene (usuario, autenticación, saltos, fondo del terminal…).

use uuid::Uuid;

use super::backdrop_view::BackdropEditor;
use crate::backdrop::Backdrop;
use crate::i18n::tr;
use crate::keys::KeyInfo;
use crate::mask;
use crate::model::{AuthMethod, Folder, FolderDefaults, Node, Tree};
use crate::trf;
use crate::ui::util::masked_field;
use crate::vault::Vault;

const FIELD_WIDTH: f32 = 320.0;

pub struct FolderEditor {
    /// Carpeta que se edita; `None` si es nueva.
    id: Option<Uuid>,
    parent: Option<Uuid>,
    name: String,
    username: String,
    define_auth: bool,
    auth: AuthMethod,
    key_path: String,
    password: String,
    passphrase: String,
    /// Entrada de KeePass de la que sale la contraseña o la passphrase.
    keepass: Option<crate::keepass::KeePassRef>,
    /// O la de Bitwarden.
    bitwarden: Option<crate::bitwarden::BitwardenRef>,
    keepass_ui: super::bitwarden_view::SourceField,
    define_jumps: bool,
    jumps: Vec<Uuid>,
    hide_bar: bool,
    /// Configuración de la barra del servidor de sus equipos.
    server_bar: Option<crate::monitor::ServerBar>,
    color: Option<crate::theme::Rgb>,
    tags: Vec<String>,
    tags_ui: super::tags_view::TagsField,
    tmux: Option<crate::tmux::Mode>,
    /// Keepalive de sus equipos (sin él, el de los ajustes).
    keepalive: Option<crate::keepalive::Keepalive>,
    /// Si permite a sus equipos los algoritmos SSH antiguos.
    old_algorithms: Option<bool>,
    /// Credencial guardada del baúl de la autenticación que define.
    credential: Option<Uuid>,
    /// «Guardar como credencial del baúl…» y el nombre pedido.
    save_as: super::credentials_view::SaveAs,
    new_credential: Option<String>,
    /// «Guardadas en otros equipos» del selector de la credencial.
    pub(super) reuse: super::credentials_view::ReusePicker,
    define_backdrop: bool,
    backdrop: Backdrop,
    backdrop_ui: BackdropEditor,
    keys: Vec<KeyInfo>,
    error: Option<String>,
    focused: bool,
}

pub enum FolderResult {
    Open,
    Cancelled,
    /// Guardada: identificador de la carpeta.
    Saved(Uuid),
}

impl FolderEditor {
    pub fn new(parent: Option<Uuid>) -> Self {
        Self::build(None, parent, String::new(), &FolderDefaults::default())
    }

    pub fn edit(folder: &Folder, parent: Option<Uuid>) -> Self {
        Self::build(
            Some(folder.id),
            parent,
            folder.name.clone(),
            &folder.defaults,
        )
    }

    fn build(id: Option<Uuid>, parent: Option<Uuid>, name: String, d: &FolderDefaults) -> Self {
        Self {
            id,
            parent,
            name,
            username: d.username.clone(),
            define_auth: d.auth.is_some(),
            auth: d.auth.unwrap_or(AuthMethod::Key),
            key_path: d.key_path.clone(),
            password: String::new(),
            passphrase: String::new(),
            keepass: d.keepass.clone(),
            bitwarden: d.bitwarden.clone(),
            keepass_ui: Default::default(),
            define_jumps: d.jumps.is_some(),
            jumps: d.jumps.clone().unwrap_or_default(),
            hide_bar: d.server_info == Some(false),
            server_bar: d.server_bar.clone(),
            color: d.color,
            tags: d.tags.clone(),
            tags_ui: Default::default(),
            tmux: d.tmux.clone(),
            keepalive: d.keepalive,
            old_algorithms: d.old_algorithms,
            credential: d.credential,
            save_as: Default::default(),
            new_credential: None,
            reuse: Default::default(),
            define_backdrop: d.backdrop.is_some(),
            backdrop: d.backdrop.clone().unwrap_or_default(),
            backdrop_ui: BackdropEditor::default(),
            keys: crate::keys::list(),
            error: None,
            focused: false,
        }
    }

    /// Valores que quedan definidos con lo que hay en el formulario.
    fn defaults(&self) -> FolderDefaults {
        let mut backdrop = self.backdrop.clone();
        backdrop.sanitize();
        // (Con el agente no hay contraseña que leer de KeePass.)
        let mut keepass = self
            .keepass
            .clone()
            .filter(|_| self.define_auth && self.auth != AuthMethod::Agent);
        if let Some(reference) = &mut keepass {
            reference.clean();
        }
        // (Es una u otra: si hay de Bitwarden, la de KeePass sobra.)
        let mut bitwarden = self
            .bitwarden
            .clone()
            .filter(|_| self.define_auth && self.auth != AuthMethod::Agent);
        if let Some(reference) = &mut bitwarden {
            reference.clean();
            keepass = None;
        }
        // (Y una credencial guardada, si no hay ninguna de las dos.)
        let credential = self.credential.filter(|_| {
            self.define_auth
                && self.auth != AuthMethod::Agent
                && keepass.is_none()
                && bitwarden.is_none()
        });
        FolderDefaults {
            keepass,
            bitwarden,
            username: self.username.trim().to_string(),
            auth: self.define_auth.then_some(self.auth),
            key_path: if self.define_auth && self.auth == AuthMethod::Key {
                self.key_path.trim().to_string()
            } else {
                String::new()
            },
            jumps: self.define_jumps.then(|| self.jumps.clone()),
            backdrop: self.define_backdrop.then_some(backdrop),
            server_info: self.hide_bar.then_some(false),
            server_bar: self.server_bar.clone(),
            color: self.color,
            tags: self.tags.clone(),
            tmux: self.tmux.clone(),
            keepalive: self.keepalive,
            old_algorithms: self.old_algorithms,
            credential,
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        tree: &mut Tree,
        vault: &mut Option<Vault>,
    ) -> FolderResult {
        let mut result = FolderResult::Open;
        let mut open = true;
        let title = if self.id.is_some() {
            tr("Editar carpeta")
        } else {
            tr("Nueva carpeta")
        };
        let max_height = (ctx.content_rect().height() - 150.0).max(240.0);
        egui::Window::new(title)
            .id(egui::Id::unique("folder_editor"))
            .frame(super::chrome::window_frame(ctx))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(470.0);
                egui::ScrollArea::vertical()
                    .max_height(max_height)
                    .show(ui, |ui| {
                        self.form(ui, tree, vault.as_ref());
                        if let Some(name) = self.new_credential.take() {
                            self.create_credential(&name, vault.as_mut());
                        }
                        if let Some((purpose, reused)) = self.reuse.apply(tree, vault.as_mut()) {
                            self.use_reused(purpose, reused);
                        }
                    });
                ui.add_space(6.0);
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, mask::message(error));
                }
                ui.separator();
                // (Con una pregunta encima, Intro es para ella.)
                let enter = !super::modal::covered(ui)
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && ui.memory(|m| m.focused().is_none());
                ui.horizontal(|ui| {
                    if ui.button(tr("Guardar")).clicked() || enter {
                        match self.commit(tree, vault) {
                            Ok(id) => result = FolderResult::Saved(id),
                            Err(e) => self.error = Some(e),
                        }
                    }
                    if ui.button(tr("Cancelar")).clicked() {
                        result = FolderResult::Cancelled;
                    }
                });
            });
        if !open {
            result = FolderResult::Cancelled;
        }
        result
    }

    fn form(&mut self, ui: &mut egui::Ui, tree: &Tree, vault: Option<&Vault>) {
        egui::Grid::new("folder_grid")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label(tr("Nombre"));
                let name = masked_field(ui, &mut self.name, mask::folder, |field| {
                    field.desired_width(FIELD_WIDTH)
                });
                // (Con el modo presentación, la de una que ya existe espera
                // a que se pulse: al escribir en él sale el de verdad.)
                if !self.focused && (self.id.is_none() || !mask::on()) {
                    name.request_focus();
                }
                self.focused = true;
                ui.end_row();
            });
        ui.add_space(4.0);
        let defined = !self.defaults().is_empty();
        egui::CollapsingHeader::new(tr("Valores para los equipos de esta carpeta"))
            .id_salt("folder_defaults")
            .default_open(defined)
            .show(ui, |ui| {
                ui.weak(tr(
                    "Lo que definas aquí lo usan los equipos de la carpeta y de sus \
                     subcarpetas. El usuario y el fondo se aplican a los que no tengan el \
                     suyo; la autenticación y los saltos, a los que marquen que los heredan \
                     (los equipos nuevos lo marcan solos).",
                ));
                ui.add_space(4.0);
                egui::Grid::new("folder_defaults_grid")
                    .num_columns(2)
                    .show(ui, |ui| {
                        ui.label(tr("Usuario"));
                        masked_field(ui, &mut self.username, mask::user, |field| {
                            field
                                .hint_text(tr("sin definir"))
                                .desired_width(FIELD_WIDTH)
                        });
                        ui.end_row();
                        ui.label(tr("Etiquetas")).on_hover_text(tr(
                            "Las llevan todos los equipos de la carpeta y de sus subcarpetas, \
                             además de las suyas",
                        ));
                        let (tags, parent) = (&mut self.tags, self.parent);
                        self.tags_ui
                            .ui(ui, tags, tree, parent, "folder", FIELD_WIDTH);
                        ui.end_row();
                    });
                self.auth_ui(ui, tree, vault);
                ui.checkbox(
                    &mut self.define_jumps,
                    tr("Definir los saltos (bastiones SSH)"),
                );
                if self.define_jumps {
                    ui.indent("folder_jumps", |ui| {
                        if self.jumps.is_empty() {
                            ui.weak(tr("Sin saltos: conexión directa."));
                        }
                        super::editor::jump_list_ui(ui, tree, &mut self.jumps, None, "folder");
                    });
                }
                ui.checkbox(
                    &mut self.hide_bar,
                    tr("Sin barra de información del servidor en estos equipos"),
                );
                super::server_bar::folder_section(ui, self.id, &mut self.server_bar);
                super::tmux_view::folder_ui(ui, &mut self.tmux);
                super::keepalive_view::folder_ui(ui, &mut self.keepalive);
                let inherited = tree.inherited(self.parent).old_algorithms;
                super::old_algorithms_view::folder_ui(
                    ui,
                    &mut self.old_algorithms,
                    inherited.as_ref(),
                );
                super::util::tab_color_ui(
                    ui,
                    tr("Marcar con un color las pestañas de estos equipos"),
                    &mut self.color,
                );
                ui.checkbox(
                    &mut self.define_backdrop,
                    tr("Fondo del terminal para estos equipos"),
                )
                .on_hover_text(tr("Lo usan los equipos que no tengan un fondo propio"));
                if self.define_backdrop {
                    ui.indent("folder_backdrop", |ui| {
                        ui.set_max_width(430.0);
                        self.backdrop_ui.show(ui, &mut self.backdrop, "folder");
                    });
                }
            });
    }

    fn auth_ui(&mut self, ui: &mut egui::Ui, tree: &Tree, vault: Option<&Vault>) {
        ui.checkbox(&mut self.define_auth, tr("Definir la autenticación SSH"));
        if !self.define_auth {
            return;
        }
        ui.indent("folder_auth", |ui| {
            ui.horizontal(|ui| {
                for method in AuthMethod::ALL {
                    ui.selectable_value(&mut self.auth, method, tr(method.label()));
                }
            });
            let stored = |suffix: &str| {
                self.id
                    .is_some_and(|id| vault.is_some_and(|v| v.contains(&format!("{id}/{suffix}"))))
            };
            match self.auth {
                AuthMethod::Password => {
                    let reuse = super::credentials_view::ReuseContext {
                        tree,
                        own: self.id,
                        picker: &mut self.reuse,
                    };
                    if self.keepass_ui.ui(
                        ui,
                        &mut self.keepass,
                        &mut self.bitwarden,
                        &mut self.credential,
                        super::keepass_view::Purpose::Password,
                        true,
                        vault,
                        FIELD_WIDTH,
                        reuse,
                    ) {
                        return;
                    }
                    let hint = if stored("password") {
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
                    if vault.is_none() {
                        ui.weak(tr("Baúl bloqueado: la contraseña no se guardará."));
                    } else {
                        let available = !self.password.is_empty() || stored("password");
                        if let Some(name) = self.save_as.ui(ui, available) {
                            self.new_credential = Some(name);
                        }
                    }
                }
                AuthMethod::Key => {
                    ui.horizontal(|ui| {
                        masked_field(ui, &mut self.key_path, mask::names, |field| {
                            field
                                .hint_text("~/.ssh/id_ed25519")
                                .desired_width(FIELD_WIDTH - 86.0)
                        });
                        egui::ComboBox::from_id_salt("folder_key_picker")
                            .selected_text("…")
                            .width(24.0)
                            .show_ui(ui, |ui| {
                                if self.keys.is_empty() {
                                    ui.weak(tr("No se han encontrado claves"));
                                }
                                for k in &self.keys {
                                    let label = super::editor::key_label(k);
                                    if ui.selectable_label(false, label).clicked() {
                                        self.key_path = k.path.display().to_string();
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
                            self.key_path = path.display().to_string();
                        }
                    });
                    let reuse = super::credentials_view::ReuseContext {
                        tree,
                        own: self.id,
                        picker: &mut self.reuse,
                    };
                    if self.keepass_ui.ui(
                        ui,
                        &mut self.keepass,
                        &mut self.bitwarden,
                        &mut self.credential,
                        super::keepass_view::Purpose::Passphrase,
                        true,
                        vault,
                        FIELD_WIDTH,
                        reuse,
                    ) {
                        return;
                    }
                    let hint = if stored("passphrase") {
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
                    if vault.is_none() {
                        ui.weak(tr("Baúl bloqueado: la passphrase no se guardará."));
                    } else {
                        let available = !self.passphrase.is_empty() || stored("passphrase");
                        if let Some(name) = self.save_as.ui(ui, available) {
                            self.new_credential = Some(name);
                        }
                    }
                }
                AuthMethod::Agent => {
                    ui.weak(tr("Se usarán las claves cargadas en ssh-agent / Pageant."));
                }
            }
        });
    }

    /// «Guardar como credencial del baúl…»: crea la credencial con la
    /// contraseña (o la passphrase) escrita o la que la carpeta ya tenía en
    /// el baúl, y la carpeta pasa a usarla.
    fn create_credential(&mut self, name: &str, vault: Option<&mut Vault>) {
        let Some(vault) = vault else {
            return;
        };
        let (typed, suffix) = match self.auth {
            AuthMethod::Key => (&self.passphrase, "passphrase"),
            _ => (&self.password, "password"),
        };
        let stored = match self.id {
            Some(id) => format!("{id}/{suffix}"),
            None => String::new(),
        };
        let created = super::credentials_view::create_from_form(
            vault,
            name,
            self.username.trim(),
            typed,
            &stored,
        );
        match created {
            Ok(id) => {
                self.credential = Some(id);
                self.keepass = None;
                self.bitwarden = None;
                self.password.clear();
                self.passphrase.clear();
                self.save_as.done();
            }
            Err(e) => self.save_as.failed(e),
        }
    }

    /// La contraseña propia de esta carpeta se ha convertido en credencial
    /// desde otra ventana: la ficha abierta pasa a usarla (si no, al
    /// guardarla se quedaría sin ninguna). Salvo que se haya escrito otra.
    pub(super) fn adopt_credential(&mut self, done: &crate::credentials::reuse::Converted) {
        let free = self.credential.is_none() && self.keepass.is_none() && self.bitwarden.is_none();
        let typed = !self.password.is_empty() || !self.passphrase.is_empty();
        if done.folder && self.id == Some(done.owner) && free && !typed {
            self.credential = Some(done.credential);
        }
    }

    /// La contraseña elegida de otro equipo: su credencial (la convertida)
    /// o una copia, que se guarda como propia de la carpeta al guardarla.
    fn use_reused(
        &mut self,
        purpose: super::keepass_view::Purpose,
        reused: super::credentials_view::Reused,
    ) {
        self.keepass = None;
        self.bitwarden = None;
        match reused {
            super::credentials_view::Reused::Credential(id) => self.credential = Some(id),
            super::credentials_view::Reused::Copy(secret) => {
                self.credential = None;
                if purpose == super::keepass_view::Purpose::Passphrase {
                    self.passphrase = secret.to_string();
                } else {
                    self.password = secret.to_string();
                }
            }
        }
    }

    /// Valida y guarda la carpeta (y sus secretos en el baúl).
    fn commit(&mut self, tree: &mut Tree, vault: &mut Option<Vault>) -> Result<Uuid, String> {
        let name = self.name.trim().to_string();
        if name.is_empty() {
            return Err(tr("La carpeta necesita un nombre").into());
        }
        crate::tmux::clean(&mut self.tmux)?;
        let defaults = self.defaults();
        if defaults.auth == Some(AuthMethod::Key) && defaults.key_path.is_empty() {
            return Err(tr("Indica la ruta de la clave privada").into());
        }
        if let Some(reference) = &defaults.keepass {
            reference.validate()?;
        }
        if let Some(reference) = &defaults.bitwarden {
            reference.validate()?;
        }
        super::credentials_view::validate(defaults.credential)?;
        if let Some(jumps) = &defaults.jumps {
            for id in jumps {
                match tree.session(*id) {
                    Some(hop) if hop.protocol.is_ssh() => {}
                    Some(hop) => {
                        return Err(trf!(
                            "El salto «{name}» no es una sesión SSH",
                            name = hop.display_name()
                        ));
                    }
                    None => return Err(tr("Uno de los saltos ya no existe").into()),
                }
            }
        }
        let id = match self.id {
            Some(id) => id,
            None => tree.add_folder(self.parent, &name),
        };
        let Some(Node::Folder(folder)) = tree.find_mut(id) else {
            return Err(tr("La carpeta ya no existe").into());
        };
        folder.name = name;
        folder.defaults = defaults.clone();
        self.id = Some(id);

        if let Some(vault) = vault {
            let password = format!("{id}/password");
            let passphrase = format!("{id}/passphrase");
            let result = (|| -> anyhow::Result<()> {
                // (Lo que sale de KeePass o de Bitwarden no se guarda en el
                // baúl.)
                let external = defaults.keepass.is_some()
                    || defaults.bitwarden.is_some()
                    || defaults.credential.is_some();
                match defaults.auth.filter(|_| !external) {
                    Some(AuthMethod::Password) => {
                        if !self.password.is_empty() {
                            vault.set(&password, &self.password)?;
                        }
                        vault.remove(&passphrase)?;
                    }
                    Some(AuthMethod::Key) => {
                        if !self.passphrase.is_empty() {
                            vault.set(&passphrase, &self.passphrase)?;
                        }
                        vault.remove(&password)?;
                    }
                    _ => {
                        vault.remove(&password)?;
                        vault.remove(&passphrase)?;
                    }
                }
                Ok(())
            })();
            result.map_err(|e| {
                trf!(
                    "No se pudo actualizar el baúl: {error}",
                    error = format!("{e:#}")
                )
            })?;
        }
        Ok(id)
    }
}
