//! KeePass en la interfaz: el campo de las fichas que elige de dónde sale la
//! contraseña de un equipo, el selector de entradas de una base y lo que la
//! aplicación hace cada fotograma (guardar en el baúl las contraseñas
//! maestras que se le pidan y olvidarlas cuando el baúl se bloquea).

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use super::tags_view::completions_ui;
use super::{App, RdpPrompt};
use crate::i18n::tr;
use crate::keepass::{self, Database, KeePassRef, OpenError};
use crate::mask;
use crate::model::{AuthMethod, Protocol, Session, Tree};
use crate::tags;
use crate::theme::{error_color, ok_color, warn_color};
use crate::trf;

/// Qué secreto es el que sale de KeePass (cambia los textos).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Password,
    /// La passphrase de la clave privada.
    Passphrase,
}

/// `true` si el equipo se autentica con algo que puede salir de KeePass (o
/// de Bitwarden).
pub(super) fn can_use(session: &Session) -> bool {
    match session.protocol {
        Protocol::Rdp | Protocol::Vnc => true,
        Protocol::Ssh | Protocol::Sftp => session.auth != AuthMethod::Agent,
        Protocol::Ftp => !session.ftp.anonymous,
        Protocol::Telnet | Protocol::Serial => false,
    }
}

/// Al guardar la ficha de un equipo: quita la referencia a KeePass si ya no
/// viene a cuento y comprueba que la que queda está completa. `own_auth`:
/// la autenticación es la del equipo y no la de su carpeta.
pub fn commit(session: &mut Session, own_auth: bool) -> Result<(), String> {
    if !can_use(session) {
        session.keepass = None;
    }
    if let Some(reference) = &mut session.keepass {
        reference.clean();
        if own_auth {
            reference.validate()?;
        }
    }
    Ok(())
}

/// Bases de KeePass que usan los equipos del árbol y que no están en este
/// equipo, para avisar tras una sincronización (sus rutas viajan como texto).
pub fn missing_note(tree: &Tree) -> Option<String> {
    let mut missing: Vec<String> = tree
        .session_paths()
        .into_iter()
        .filter_map(|(id, _)| tree.resolved_session(id))
        .filter_map(|session| session.keepass)
        .flat_map(|reference| [reference.file, reference.key_file])
        .map(|path| path.trim().to_string())
        .filter(|path| !path.is_empty() && !crate::paths::expand_tilde(path).is_file())
        .collect();
    missing.sort();
    missing.dedup();
    missing.truncate(8);
    (!missing.is_empty()).then(|| {
        trf!(
            "Bases de KeePass (o ficheros de clave) que no están en este equipo (se avisará al \
             conectar): {lista}",
            lista = missing.join(", ")
        )
    })
}

/// Cómo se enseña en el visor del baúl una contraseña maestra de KeePass
/// guardada: (de quién es, qué es). `None` si la entrada no es de esas.
pub fn vault_entry(key: &str) -> Option<(String, &'static str)> {
    let file = key.strip_prefix(keepass::VAULT_PREFIX)?;
    // Solo el nombre del fichero: la ruta entera ensancharía la ventana.
    let name = std::path::Path::new(file)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| file.to_string());
    Some((
        format!("KeePass: {name}"),
        crate::mark!("Contraseña maestra de KeePass"),
    ))
}

// ----------------------------------------------------------------------
// Campo de las fichas
// ----------------------------------------------------------------------

/// Campo «de dónde sale la contraseña» de la ficha de un equipo o de una
/// carpeta, con su selector de entradas.
#[derive(Default)]
pub struct KeePassField {
    picker: Option<Picker>,
    /// Ruta por la que se preguntó la última vez, cuándo y si estaba.
    seen: Option<(String, Instant, bool)>,
}

/// Cada cuánto se vuelve a mirar si el fichero de la base está.
const RECHECK: Duration = Duration::from_secs(2);

impl KeePassField {
    /// Olvida el selector abierto (el origen de la contraseña ha cambiado).
    pub(super) fn reset(&mut self) {
        self.picker = None;
    }

    /// Dibuja los campos de la referencia a KeePass. La elección del origen
    /// de la contraseña (baúl, KeePass o Bitwarden) la dibuja
    /// [`super::bitwarden_view::SourceField`].
    ///
    /// `second_factor`: el equipo puede usar el TOTP de la entrada (SSH).
    pub(super) fn body(
        &mut self,
        ui: &mut egui::Ui,
        reference: &mut KeePassRef,
        purpose: Purpose,
        second_factor: bool,
        vault_open: bool,
        width: f32,
    ) {
        let before = (reference.file.clone(), reference.key_file.clone());
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut reference.file)
                    .hint_text(tr("base de KeePass: ~/claves.kdbx"))
                    .desired_width(width - 44.0),
            )
            .on_hover_text(tr(
                "Ruta del fichero .kdbx en este equipo. Si sincronizas la configuración, viaja \
                 como texto: en cada equipo tiene que estar en el mismo sitio",
            ));
            if ui
                .button("📂")
                .on_hover_text(tr("Elegir la base de KeePass"))
                .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .set_title(tr("Base de KeePass (.kdbx)"))
                    .add_filter("KeePass", &["kdbx"])
                    .pick_file()
            {
                reference.file = path.display().to_string();
            }
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut reference.key_file)
                    .hint_text(tr("fichero de clave (si la base lo usa)"))
                    .desired_width(width - 44.0),
            );
            if ui
                .button("📂")
                .on_hover_text(tr("Elegir el fichero de clave de KeePass"))
                .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .set_title(tr("Fichero de clave de KeePass"))
                    .pick_file()
            {
                reference.key_file = path.display().to_string();
            }
        });
        // Otra base: el selector abierto era de la anterior.
        if before != (reference.file.clone(), reference.key_file.clone()) {
            self.picker = None;
        }
        self.file_notice(ui, reference);

        // La entrada a la izquierda (recortada si no cabe) y el botón, a la
        // derecha, en el mismo ancho que los campos de arriba.
        ui.allocate_ui_with_layout(
            egui::vec2(width, 20.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let ready = !reference.file.trim().is_empty();
                if ui
                    .add_enabled(ready, egui::Button::new(tr("Elegir entrada…")))
                    .on_disabled_hover_text(tr("Indica primero el fichero de la base"))
                    .clicked()
                {
                    self.picker = Some(Picker::open(reference, ui.ctx()));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if reference.entry.is_nil() {
                        ui.weak(tr("(entrada sin elegir)"));
                    } else {
                        let label = reference.entry_label();
                        ui.add(egui::Label::new(format!("🔑 {}", mask::entry(&label))).truncate())
                            .on_hover_text(trf!(
                                "Entrada {uuid}. Se localiza por este identificador: puedes \
                             renombrarla o moverla de grupo en KeePass",
                                uuid = reference.entry
                            ));
                    }
                });
            },
        );
        if second_factor {
            let mut use_totp = !reference.no_totp;
            ui.checkbox(
                &mut use_totp,
                tr("Si la entrada trae TOTP, usarlo como segundo factor"),
            )
            .on_hover_text(tr(
                "Cuando el servidor pida un código de verificación se contesta con el de la \
                 entrada de KeePass, salvo que el equipo tenga su propio secreto en «Segundo \
                 factor»",
            ));
            reference.no_totp = !use_totp;
        }
        ui.scope(|ui| {
            ui.set_max_width(width);
            ui.weak(match purpose {
                Purpose::Password => tr(
                    "Al conectar se abre la base (su contraseña maestra se pide la primera vez) \
                     y se usa la contraseña de la entrada; también su usuario, si aquí no hay.",
                ),
                Purpose::Passphrase => tr(
                    "Al conectar se abre la base (su contraseña maestra se pide la primera vez) \
                     y se usa la contraseña de la entrada como passphrase de la clave.",
                ),
            });
        });

        if let Some(picker) = &mut self.picker {
            match picker.show(ui.ctx(), reference, vault_open) {
                Picked::Open => {}
                Picked::Closed => self.picker = None,
                Picked::Entry(uuid, path) => {
                    reference.entry = uuid;
                    reference.path = path;
                    self.picker = None;
                }
            }
        }
    }
}

// ----------------------------------------------------------------------
// Selector de entradas
// ----------------------------------------------------------------------

type Opening = Receiver<Result<Arc<Database>, OpenError>>;

enum PickerState {
    /// Se está abriendo la base (derivar su clave tarda).
    Opening(Opening),
    /// Hace falta la contraseña maestra; con el motivo, si lo hay.
    Locked(Option<String>),
    Ready(Arc<Database>),
    /// No se puede abrir: el fichero no está, no es una base…
    Failed(String),
}

struct Picker {
    master: String,
    /// Guardar la contraseña maestra en el baúl de GodRemote.
    save: bool,
    focus: bool,
    filter: String,
    state: PickerState,
}

enum Picked {
    Open,
    Closed,
    /// Identificador y ruta legible de la entrada elegida.
    Entry(uuid::Uuid, String),
}

/// Abre la base en otro hilo y avisa a la interfaz al terminar.
fn open_in_background(
    reference: &KeePassRef,
    master: Option<String>,
    save: bool,
    ctx: &egui::Context,
) -> Opening {
    let (tx, rx) = std::sync::mpsc::channel();
    let (reference, ctx) = (reference.clone(), ctx.clone());
    std::thread::spawn(move || {
        let master = master.map(zeroize::Zeroizing::new);
        let result = keepass::store().open(&reference, master.as_ref().map(|m| m.as_str()), save);
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    rx
}

impl Picker {
    fn open(reference: &KeePassRef, ctx: &egui::Context) -> Self {
        super::modal::leave_for_window(ctx);
        Self {
            master: String::new(),
            // Solo si el usuario lo marca.
            save: false,
            focus: true,
            filter: String::new(),
            // Primero, con lo que ya se sepa: la base abierta en esta sesión
            // o la contraseña maestra guardada en el baúl.
            state: PickerState::Opening(open_in_background(reference, None, false, ctx)),
        }
    }

    fn show(&mut self, ctx: &egui::Context, reference: &KeePassRef, vault_open: bool) -> Picked {
        if let PickerState::Opening(rx) = &self.state {
            match rx.try_recv() {
                Ok(Ok(database)) => {
                    self.state = PickerState::Ready(database);
                    self.focus = true;
                }
                Ok(Err(OpenError::Locked { stale })) => {
                    self.state = PickerState::Locked(stale.then(|| {
                        tr("La contraseña maestra que había guardada ya no vale.").to_string()
                    }));
                    self.focus = true;
                }
                Ok(Err(OpenError::WrongKey)) => {
                    self.state = PickerState::Locked(Some(
                        tr("La contraseña maestra (o el fichero de clave) no es correcta.").into(),
                    ));
                    self.focus = true;
                }
                Ok(Err(other)) => self.state = PickerState::Failed(capitalized(&other.to_string())),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.state = PickerState::Failed(tr("No se ha podido abrir la base.").into());
                }
            }
        }
        let mut result = Picked::Open;
        let mut open = true;
        let mut retry = None;
        let id = egui::Id::unique("keepass_picker");
        egui::Window::new(trf!(
            "Entradas de «{base}»",
            base = mask::names(&reference.file_name())
        ))
        .id(id)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.set_width(460.0);
            match &self.state {
                PickerState::Opening(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(tr("Abriendo la base de KeePass…"));
                    });
                }
                PickerState::Failed(problem) => {
                    ui.colored_label(error_color(), mask::message(problem));
                    if ui.button(tr("Reintentar")).clicked() {
                        retry = Some((None, false));
                    }
                }
                PickerState::Locked(problem) => {
                    ui.label(tr("Contraseña maestra de la base de KeePass"));
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.master)
                            .password(true)
                            .hint_text(tr("contraseña maestra"))
                            .desired_width(f32::INFINITY),
                    );
                    super::modal::ask_keyboard(ui, &field, &mut self.focus);
                    if let Some(problem) = problem {
                        ui.colored_label(warn_color(), problem);
                    }
                    if vault_open {
                        ui.checkbox(&mut self.save, tr("Guardarla en el baúl de GodRemote"))
                            .on_hover_text(tr(
                                "Con el baúl de GodRemote abierto no se volverá a preguntar. \
                                     Sin marcarla se recuerda solo mientras GodRemote siga \
                                     abierto y el baúl no se bloquee",
                            ));
                    } else {
                        ui.weak(tr(
                            "Se recordará mientras GodRemote siga abierto (con el baúl \
                                 bloqueado no se puede guardar).",
                        ));
                    }
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button(tr("Abrir")).clicked() || enter {
                        let master = std::mem::take(&mut self.master);
                        retry = Some((Some(master), self.save && vault_open));
                    }
                }
                PickerState::Ready(database) => {
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.filter)
                            .hint_text(tr("🔍 Título, grupo, usuario o #etiqueta…"))
                            .desired_width(f32::INFINITY),
                    );
                    super::modal::ask_keyboard(ui, &search, &mut self.focus);
                    completions_ui(ui, search.id, &mut self.filter, || {
                        let tags = database.entries().flat_map(|entry| &entry.tags);
                        tags::distinct(tags.map(String::as_str))
                    });
                    let found: Vec<&keepass::Entry> = database.search(&self.filter).collect();
                    egui::ScrollArea::vertical()
                        .max_height(300.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if found.is_empty() {
                                ui.weak(if database.is_empty() {
                                    tr("La base no tiene entradas.")
                                } else {
                                    tr("Ninguna entrada coincide.")
                                });
                            }
                            // (Más filas no se podrían recorrer a ojo.)
                            for entry in found.iter().take(MAX_ROWS) {
                                if entry_row(ui, entry, entry.uuid == reference.entry) {
                                    result = Picked::Entry(entry.uuid, entry.path());
                                }
                            }
                        });
                    ui.separator();
                    let shown = found.len().min(MAX_ROWS);
                    let mut summary = if shown < found.len() {
                        trf!(
                            "Se muestran {shown} de {total} entradas: afina la búsqueda",
                            shown,
                            total = found.len()
                        )
                    } else {
                        trf!("{n} entrada(s)", n = found.len())
                    };
                    if database.truncated {
                        summary.push_str(tr(" · la base es enorme: no se ha leído entera"));
                    }
                    ui.weak(summary);
                }
            }
        });
        if let Some((master, save)) = retry {
            self.state = PickerState::Opening(open_in_background(reference, master, save, ctx));
        }
        // (Con una pregunta encima, Escape es para ella.)
        let ours = !super::modal::another(ctx, id);
        if !open || ours && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return Picked::Closed;
        }
        result
    }
}

/// Filas que se pintan como mucho en el selector.
const MAX_ROWS: usize = 500;

/// Con mayúscula inicial: los motivos se redactan para ir tras dos puntos.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect::<String>() + ".",
        None => String::new(),
    }
}

/// Una entrada del selector. Devuelve si se ha elegido.
fn entry_row(ui: &mut egui::Ui, entry: &keepass::Entry, current: bool) -> bool {
    let mut text = egui::text::LayoutJob::default();
    let style = ui.style();
    let strong = egui::TextFormat {
        font_id: egui::TextStyle::Body.resolve(style),
        color: style.visuals.strong_text_color(),
        ..Default::default()
    };
    let weak = egui::TextFormat {
        font_id: egui::TextStyle::Body.resolve(style),
        color: style.visuals.weak_text_color(),
        ..Default::default()
    };
    let path = entry.path();
    if mask::on() {
        // Con el modo presentación sale como en la ficha, «entrada-3»: el
        // grupo y las etiquetas suelen ser el nombre de un cliente.
        text.append(&mask::entry(&path), 0.0, strong);
    } else {
        if !entry.group.is_empty() {
            text.append(&format!("{} / ", entry.group), 0.0, weak.clone());
        }
        let title = if entry.title.is_empty() {
            tr("(sin título)")
        } else {
            &entry.title
        };
        text.append(title, 0.0, strong);
    }
    if !entry.username.is_empty() {
        let user = mask::user(&entry.username);
        text.append(&format!("   {user}"), 0.0, weak.clone());
    }
    if entry.totp().is_some() {
        text.append("   TOTP", 0.0, weak.clone());
    }
    if !entry.has_password() {
        text.append(tr("   (sin contraseña)"), 0.0, weak.clone());
    }
    if !entry.tags.is_empty() && !mask::on() {
        text.append(&format!("   {}", tags::label(&entry.tags)), 0.0, weak);
    }
    // Una sola línea, recortada, y alineada a la izquierda en todo el ancho.
    text.wrap.max_rows = 1;
    text.wrap.break_anywhere = true;
    text.wrap.max_width = (ui.available_width() - 2.0 * ui.spacing().button_padding.x).max(0.0);
    text.wrap.overflow_character = Some('…');
    ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
        ui.add(egui::Button::selectable(current, text))
    })
    .inner
    .clicked()
}

// ----------------------------------------------------------------------
// Lo que hace la aplicación
// ----------------------------------------------------------------------

/// Lo que devuelve la consulta a KeePass de un RDP con cliente externo: el
/// equipo (con su usuario), la contraseña y, si no ha servido, por qué.
type RdpAnswer = (Session, Option<String>, Option<String>);

/// Estado de KeePass en la aplicación.
#[derive(Default)]
pub(super) struct KeePassUi {
    /// El baúl de GodRemote estaba abierto en el fotograma anterior.
    vault_was_open: bool,
    /// Última vez que se ofrecieron a las bases las contraseñas del baúl.
    offered: Option<Instant>,
    /// Sesiones RDP de cliente externo que esperan su contraseña.
    rdp: Vec<Receiver<RdpAnswer>>,
}

impl KeePassUi {
    /// Se está buscando la contraseña de algún RDP de cliente externo.
    pub(super) fn looking_for_rdp(&self) -> bool {
        !self.rdp.is_empty()
    }
}

/// Cada cuánto se repasa el baúl (puede cambiar por la sincronización).
const OFFER_EVERY: Duration = Duration::from_secs(5);

impl App {
    /// Se llama en cada fotograma. Olvida las bases abiertas cuando el baúl
    /// de GodRemote se bloquea (o tras el mismo rato de inactividad, si no
    /// hay baúl abierto), ofrece a las bases las contraseñas maestras
    /// guardadas en el baúl y guarda en él las que el usuario ha pedido.
    pub(super) fn keepass_poll(&mut self, ctx: &egui::Context) {
        let store = keepass::store();
        let vault_open = self.vault.is_some();
        if self.keepass.vault_was_open && !vault_open {
            store.forget_all();
        }
        let became_open = vault_open && !self.keepass.vault_was_open;
        self.keepass.vault_was_open = vault_open;

        // Sin baúl abierto no hay bloqueo que seguir: vale el mismo plazo.
        let minutes = self.settings.vault_autolock;
        if minutes > 0 && !vault_open && store.open_count() > 0 {
            let limit = Duration::from_secs(u64::from(minutes) * 60);
            let idle = self.last_activity.elapsed();
            if idle >= limit {
                store.forget_all();
                self.notify(
                    tr("Contraseñas maestras de KeePass olvidadas por inactividad"),
                    false,
                );
            } else {
                ctx.request_repaint_after((limit - idle).min(Duration::from_secs(30)));
            }
        }

        // Lo que haya que guardar en el baúl; con él bloqueado no hay dónde.
        let pending = store.take_pending_saves();
        let mut saved = None;
        if let Some(vault) = &mut self.vault {
            let due = self
                .keepass
                .offered
                .is_none_or(|at| at.elapsed() >= OFFER_EVERY);
            if became_open || due {
                self.keepass.offered = Some(Instant::now());
                for (key, master) in vault.entries() {
                    if key.starts_with(keepass::VAULT_PREFIX) {
                        store.offer_master(key, master);
                    }
                }
            }
            for (key, master) in &pending {
                let result = vault.set(key, master).map_err(|e| format!("{e:#}"));
                // (Si alguna falla, es lo que se cuenta.)
                if saved
                    .as_ref()
                    .is_none_or(|earlier: &Result<(), String>| earlier.is_ok())
                {
                    saved = Some(result);
                }
            }
        }
        match saved {
            Some(Ok(())) => self.notify(
                tr("Contraseña maestra de KeePass guardada en el baúl"),
                false,
            ),
            Some(Err(error)) => {
                self.notify(trf!("No se pudo guardar en el baúl: {error}", error), true)
            }
            None => {}
        }

        // Los RDP de cliente externo que esperaban su contraseña.
        let mut answers = vec![];
        self.keepass.rdp.retain(|rx| match rx.try_recv() {
            Ok(answer) => {
                answers.push(answer);
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
        for (session, password, problem) in answers {
            if let Some(problem) = problem {
                self.notify(problem, true);
            }
            match password {
                Some(password) => self.launch_rdp(&session, Some(&password)),
                // Sin contraseña de KeePass se pregunta, como siempre.
                None => {
                    self.rdp_prompt = Some(RdpPrompt {
                        session,
                        password: String::new(),
                        save: false,
                        focused: false,
                    });
                }
            }
        }
    }

    /// Abre con el cliente externo un RDP cuya contraseña sale de KeePass:
    /// primero se consulta la base (puede haber que preguntar su contraseña
    /// maestra) y después se lanza el cliente.
    pub(super) fn open_rdp_keepass(&mut self, session: Session) {
        let (tx, rx) = std::sync::mpsc::channel();
        let prompter = self.prompter.clone();
        self.rt.spawn(async move {
            let (filled, password) =
                keepass::fill_password(&session, None, &prompter, &|_| {}).await;
            let answer = match filled {
                Some(filled) => (filled.session, password, filled.problem),
                None => (session, password, None),
            };
            let _ = tx.send(answer);
            prompter.wake();
        });
        self.keepass.rdp.push(rx);
    }
}

impl KeePassField {
    /// Aviso bajo el campo cuando la base indicada no está en este equipo.
    fn file_notice(&mut self, ui: &mut egui::Ui, reference: &KeePassRef) {
        let file = reference.file.trim();
        if file.is_empty() {
            return;
        }
        let fresh = self
            .seen
            .as_ref()
            .is_some_and(|(seen, at, _)| seen == file && at.elapsed() < RECHECK);
        if !fresh {
            let found = crate::paths::expand_tilde(file).is_file();
            self.seen = Some((file.to_string(), Instant::now(), found));
        }
        if self.seen.as_ref().is_some_and(|(_, _, found)| *found) {
            if keepass::store().is_open(reference) {
                ui.colored_label(ok_color(), tr("Base abierta en esta sesión"));
            }
        } else {
            ui.scope(|ui| {
                ui.set_max_width(320.0);
                ui.colored_label(
                    warn_color(),
                    tr("Ese fichero no está en este equipo: al conectar se pedirá a mano."),
                );
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::modal::tests::press;

    /// La contraseña maestra a medio escribir no se pierde al cancelar la
    /// pregunta de otra conexión, y su campo pide el teclado cuando ella se va.
    #[test]
    fn the_keyboard_is_for_the_question_on_top() {
        let press = |question| {
            let mut picker = Picker {
                master: "a medias".into(),
                save: false,
                focus: false,
                filter: String::new(),
                state: PickerState::Locked(None),
            };
            let mut frame = 0;
            let picked = press(egui::Key::Escape, question, |ctx| {
                // (No era la buena: vuelve a pedirla, con la pregunta ya encima.)
                frame += 1;
                picker.focus |= frame == 3;
                picker.show(ctx, &KeePassRef::default(), false)
            });
            (matches!(picked, Picked::Closed), picker.focus)
        };
        assert_eq!(press(false), (true, false));
        assert_eq!(press(true), (false, true));
    }

    #[test]
    fn the_reference_is_dropped_where_it_makes_no_sense() {
        let complete = KeePassRef {
            file: " ~/claves.kdbx ".into(),
            entry: uuid::Uuid::new_v4(),
            ..Default::default()
        };
        // SSH con contraseña o con clave, RDP y VNC: se conserva, ya limpia.
        for (protocol, auth) in [
            (Protocol::Ssh, AuthMethod::Password),
            (Protocol::Sftp, AuthMethod::Key),
            (Protocol::Rdp, AuthMethod::Password),
            (Protocol::Vnc, AuthMethod::Password),
        ] {
            let mut session = Session {
                protocol,
                auth,
                keepass: Some(complete.clone()),
                ..Default::default()
            };
            commit(&mut session, true).unwrap();
            assert_eq!(session.keepass.unwrap().file, "~/claves.kdbx");
        }
        // Con el agente, Telnet o un puerto serie no hay contraseña que leer.
        for (protocol, auth) in [
            (Protocol::Ssh, AuthMethod::Agent),
            (Protocol::Telnet, AuthMethod::Password),
            (Protocol::Serial, AuthMethod::Password),
        ] {
            let mut session = Session {
                protocol,
                auth,
                keepass: Some(complete.clone()),
                ..Default::default()
            };
            commit(&mut session, true).unwrap();
            assert!(session.keepass.is_none());
        }
        // A medias no se guarda… salvo que mande la carpeta.
        let mut session = Session {
            keepass: Some(KeePassRef {
                file: "~/claves.kdbx".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(commit(&mut session, true).unwrap_err().contains("entrada"));
        assert!(commit(&mut session, false).is_ok());
    }

    #[test]
    fn missing_databases_are_reported_after_a_sync() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().join("aqui.kdbx");
        std::fs::write(&here, b"x").unwrap();
        let mut tree = Tree::default();
        assert_eq!(missing_note(&tree), None);
        let with = |file: &std::path::Path| Session {
            host: "h".into(),
            username: "u".into(),
            keepass: Some(KeePassRef {
                file: file.display().to_string(),
                entry: uuid::Uuid::new_v4(),
                ..Default::default()
            }),
            ..Default::default()
        };
        tree.upsert_session(None, with(&here));
        assert_eq!(missing_note(&tree), None);
        tree.upsert_session(None, with(&dir.path().join("falta.kdbx")));
        let note = missing_note(&tree).unwrap();
        assert!(
            note.contains("falta.kdbx") && !note.contains("aqui.kdbx"),
            "{note}"
        );
    }

    #[test]
    fn stored_master_passwords_are_named_in_the_vault_viewer() {
        let key = keepass::vault_key("~/claves.kdbx");
        let (owner, kind) = vault_entry(&key).unwrap();
        assert_eq!(owner, "KeePass: claves.kdbx");
        assert_eq!(kind, "Contraseña maestra de KeePass");
        assert!(vault_entry("proxy/password").is_none());
        assert_eq!(capitalized("no está"), "No está.");
    }
}
