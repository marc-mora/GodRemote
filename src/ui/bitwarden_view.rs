//! Bitwarden en la interfaz: de dónde sale la contraseña en las fichas
//! (baúl, KeePass o Bitwarden), el selector de entradas de Bitwarden
//! («Credenciales de Bitwarden»), su apartado de los ajustes y lo que la
//! aplicación hace cada fotograma: bloquear Bitwarden cuando se bloquea el
//! baúl de GodRemote (también por inactividad) y al cerrar.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use uuid::Uuid;
use zeroize::Zeroizing;

use super::App;
use super::keepass_view::{KeePassField, Purpose};
use crate::bitwarden::{self, BitwardenRef, BwError, Item, Listing, Status, VaultState};
use crate::i18n::tr;
use crate::keepass::KeePassRef;
use crate::mask;
use crate::model::Session;
use crate::theme::{Settings, error_color, ok_color, warn_color};
use crate::trf;

/// Hace `work` en otro hilo y despierta la interfaz al terminar.
fn background<T: Send + 'static>(
    ctx: &egui::Context,
    work: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    rx
}

/// Con mayúscula inicial y punto: los motivos se redactan para ir tras dos
/// puntos.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect::<String>() + ".",
        None => String::new(),
    }
}

/// Al guardar la ficha de un equipo: quita la referencia a Bitwarden si ya
/// no viene a cuento (y la de KeePass si la hay: es una u otra) y comprueba
/// que la que queda está completa. `own_auth`: la autenticación es la del
/// equipo y no la de su carpeta.
pub fn commit(session: &mut Session, own_auth: bool) -> Result<(), String> {
    if !super::keepass_view::can_use(session) {
        session.bitwarden = None;
    }
    if let Some(reference) = &mut session.bitwarden {
        session.keepass = None;
        session.credential = None;
        reference.clean();
        if own_auth {
            reference.validate()?;
        }
    }
    // Una credencial guardada, lo mismo: solo donde hay contraseña, sola
    // (KeePass y Bitwarden mandan, como al elegir) y elegida.
    if !super::keepass_view::can_use(session) || session.keepass.is_some() {
        session.credential = None;
    }
    if own_auth {
        super::credentials_view::validate(session.credential)?;
    }
    Ok(())
}

// ----------------------------------------------------------------------
// De dónde sale la contraseña
// ----------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Vault,
    /// Una credencial guardada del baúl (véase `credentials_view`).
    Credential,
    KeePass,
    Bitwarden,
}

/// Campo «de dónde sale la contraseña» de la ficha de un equipo o de una
/// carpeta: del baúl (o se pregunta), de una credencial guardada del baúl,
/// de una entrada de KeePass o de una de Bitwarden.
#[derive(Default)]
pub struct SourceField {
    keepass: KeePassField,
    bitwarden: BitwardenField,
}

impl SourceField {
    /// Dibuja la elección del origen y, si es KeePass o Bitwarden, sus
    /// campos. Devuelve `true` si la contraseña sale de uno de ellos:
    /// entonces no hay que pintar el campo de la que se guarda en el baúl.
    ///
    /// `second_factor`: el equipo puede usar el TOTP de la entrada (SSH).
    /// `reuse`: para ofrecer también las contraseñas guardadas de otros
    /// equipos en el selector de la credencial del baúl.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        keepass: &mut Option<KeePassRef>,
        bitwarden: &mut Option<BitwardenRef>,
        credential: &mut Option<Uuid>,
        purpose: Purpose,
        second_factor: bool,
        vault: Option<&crate::vault::Vault>,
        width: f32,
        reuse: super::credentials_view::ReuseContext<'_>,
    ) -> bool {
        let vault_open = vault.is_some();
        let current = if bitwarden.is_some() {
            Source::Bitwarden
        } else if keepass.is_some() {
            Source::KeePass
        } else if credential.is_some() {
            Source::Credential
        } else {
            Source::Vault
        };
        let mut chosen = current;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut chosen, Source::Vault, tr("Baúl o preguntar"))
                .on_hover_text(match purpose {
                    Purpose::Password => tr(
                        "La contraseña se guarda en el baúl de GodRemote o, si no se guarda, se \
                         pregunta al conectar",
                    ),
                    Purpose::Passphrase => tr(
                        "La passphrase se guarda en el baúl de GodRemote o, si no se guarda, se \
                         pregunta al conectar",
                    ),
                });
            ui.selectable_value(&mut chosen, Source::Credential, tr("Credencial del baúl"))
                .on_hover_text(tr(
                    "Una credencial guardada en el baúl con nombre, que pueden usar varios \
                     equipos: cambiarla la cambia en todos",
                ));
            ui.selectable_value(&mut chosen, Source::KeePass, tr("De KeePass"))
                .on_hover_text(tr(
                    "Se lee, al conectar, de una entrada de una base de KeePass (.kdbx). \
                     GodRemote solo lee la base: nunca la modifica",
                ));
            ui.selectable_value(&mut chosen, Source::Bitwarden, tr("De Bitwarden"))
                .on_hover_text(tr(
                    "Se lee, al conectar, de una entrada de Bitwarden (o de un servidor propio, \
                     como Vaultwarden) con su herramienta oficial «bw». GodRemote solo la lee: \
                     nunca modifica el baúl de Bitwarden",
                ));
        });
        if chosen != current {
            *keepass = (chosen == Source::KeePass).then(KeePassRef::default);
            *bitwarden = (chosen == Source::Bitwarden).then(BitwardenRef::default);
            *credential = (chosen == Source::Credential).then(Uuid::nil);
            self.keepass.reset();
            self.bitwarden.picker = None;
        }
        if let Some(reference) = bitwarden {
            self.bitwarden
                .body(ui, reference, purpose, second_factor, width);
            return true;
        }
        if let Some(reference) = keepass {
            self.keepass
                .body(ui, reference, purpose, second_factor, vault_open, width);
            return true;
        }
        if credential.is_some() {
            super::credentials_view::picker_ui(ui, credential, purpose, vault, width, reuse);
            return true;
        }
        false
    }
}

/// Los campos de la referencia a Bitwarden, con su selector de entradas.
#[derive(Default)]
struct BitwardenField {
    picker: Option<Picker>,
}

impl BitwardenField {
    fn body(
        &mut self,
        ui: &mut egui::Ui,
        reference: &mut BitwardenRef,
        purpose: Purpose,
        second_factor: bool,
        width: f32,
    ) {
        // La entrada a la izquierda (recortada si no cabe) y el botón, a la
        // derecha, en el ancho de los demás campos.
        ui.allocate_ui_with_layout(
            egui::vec2(width, 20.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                if ui
                    .button(tr("Elegir entrada…"))
                    .on_hover_text(tr("Buscar la entrada en Bitwarden"))
                    .clicked()
                {
                    self.picker = Some(Picker::open(reference, ui.ctx()));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if reference.item.is_nil() {
                        ui.weak(tr("(entrada sin elegir)"));
                    } else {
                        let label = reference.label();
                        ui.add(egui::Label::new(format!("🔑 {}", mask::entry(&label))).truncate())
                            .on_hover_text(trf!(
                                "Entrada {id} de Bitwarden. Se localiza por este identificador: \
                                 puedes renombrarla o moverla de carpeta en Bitwarden",
                                id = reference.item
                            ));
                    }
                });
            },
        );
        if bitwarden::store().is_unlocked() {
            ui.colored_label(ok_color(), tr("Bitwarden desbloqueado en esta sesión"));
        }
        if second_factor {
            let mut use_totp = !reference.no_totp;
            ui.checkbox(
                &mut use_totp,
                tr("Si la entrada trae TOTP, usarlo como segundo factor"),
            )
            .on_hover_text(tr(
                "Cuando el servidor pida un código de verificación se contesta con el de la \
                 entrada de Bitwarden (lo calcula GodRemote con su clave TOTP), salvo que el \
                 equipo tenga su propio secreto en «Segundo factor»",
            ));
            reference.no_totp = !use_totp;
        }
        ui.scope(|ui| {
            ui.set_max_width(width);
            ui.weak(match purpose {
                Purpose::Password => tr(
                    "Al conectar se lee la entrada con «bw» (si Bitwarden está bloqueado se pide \
                     su contraseña maestra, que no se guarda) y se usa su contraseña; también su \
                     usuario, si aquí no hay.",
                ),
                Purpose::Passphrase => tr(
                    "Al conectar se lee la entrada con «bw» (si Bitwarden está bloqueado se pide \
                     su contraseña maestra, que no se guarda) y se usa su contraseña como \
                     passphrase de la clave.",
                ),
            });
        });

        if let Some(picker) = &mut self.picker {
            match picker.show(ui.ctx(), reference) {
                Picked::Open => {}
                Picked::Closed => self.picker = None,
                Picked::Item(id, name) => {
                    reference.item = id;
                    reference.name = name;
                    self.picker = None;
                }
            }
        }
    }
}

// ----------------------------------------------------------------------
// Selector de entradas
// ----------------------------------------------------------------------

/// En qué punto está el selector.
enum Step {
    /// Mirando el estado de `bw`.
    Checking(Receiver<Result<Status, BwError>>),
    /// `bw` no tiene sesión iniciada; con el servidor configurado.
    NoLogin(String),
    /// Bloqueado: hace falta la contraseña maestra (con el motivo, si lo
    /// hay).
    Locked(Option<String>),
    /// Desbloqueando (y sincronizando): da el aviso de la sincronización, si
    /// ha fallado.
    Unlocking(Receiver<Result<Option<String>, BwError>>),
    Ready,
    /// No se puede seguir: no está `bw`, no contesta…
    Failed(String),
}

struct Picker {
    step: Step,
    /// La contraseña maestra que se está escribiendo (se pone a cero al
    /// soltarla).
    master: Zeroizing<String>,
    focus: bool,
    filter: String,
    /// Cuándo cambió el texto de la búsqueda: se busca al dejar de teclear.
    edited: Option<Instant>,
    /// Búsqueda en marcha.
    searching: Option<Receiver<Result<Listing, BwError>>>,
    /// Lo que se buscó la última vez y lo que salió.
    listing: Option<(String, Result<Listing, String>)>,
    syncing: Option<Receiver<Result<(), BwError>>>,
    /// Aviso bajo la búsqueda (la sincronización): (texto, es un error).
    notice: Option<(String, bool)>,
}

enum Picked {
    Open,
    Closed,
    /// Identificador y nombre de la entrada elegida.
    Item(Uuid, String),
}

/// Lo que se espera desde la última tecla antes de buscar (cada búsqueda
/// arranca `bw`, que tarda).
const TYPING_PAUSE: Duration = Duration::from_millis(450);
/// Filas que se pintan como mucho.
const MAX_ROWS: usize = 500;

fn check(ctx: &egui::Context) -> Step {
    Step::Checking(background(ctx, || bitwarden::store().status()))
}

impl Picker {
    fn open(reference: &BitwardenRef, ctx: &egui::Context) -> Self {
        super::modal::leave_for_window(ctx);
        Self {
            step: check(ctx),
            master: Zeroizing::new(String::new()),
            focus: true,
            // Con lo elegido antes: así sale en la lista.
            filter: reference.name.clone(),
            edited: None,
            searching: None,
            listing: None,
            syncing: None,
            notice: None,
        }
    }

    fn search(&mut self, ctx: &egui::Context) {
        let term = self.filter.trim().to_string();
        self.edited = None;
        self.listing = Some((term.clone(), Ok(Listing::default())));
        self.searching = Some(background(ctx, move || bitwarden::store().search(&term)));
    }

    /// Lo que han terminado los hilos de fondo.
    fn poll(&mut self, ctx: &egui::Context) {
        if let Step::Checking(rx) = &self.step {
            match rx.try_recv() {
                Ok(Ok(status)) => {
                    self.step = match status.state {
                        VaultState::Unauthenticated => Step::NoLogin(status.server),
                        VaultState::Locked => Step::Locked(None),
                        VaultState::Unlocked => Step::Ready,
                    };
                    self.focus = true;
                    if matches!(self.step, Step::Ready) {
                        self.search(ctx);
                    }
                }
                Ok(Err(e)) => self.step = Step::Failed(sentence(&e.to_string())),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.step = Step::Failed(sentence(&BwError::Malformed.to_string()));
                }
            }
        }
        if let Step::Unlocking(rx) = &self.step {
            match rx.try_recv() {
                Ok(Ok(warning)) => {
                    self.notice = warning.map(|w| (w, true));
                    self.step = Step::Ready;
                    self.focus = true;
                    self.search(ctx);
                }
                Ok(Err(BwError::WrongPassword)) => {
                    self.step =
                        Step::Locked(Some(tr("La contraseña maestra no es correcta.").into()));
                    self.focus = true;
                }
                Ok(Err(BwError::NotLoggedIn)) => self.step = Step::NoLogin(String::new()),
                Ok(Err(e)) => self.step = Step::Failed(sentence(&e.to_string())),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.step = Step::Failed(sentence(&BwError::Malformed.to_string()));
                }
            }
        }
        if let Some(rx) = &self.searching {
            match rx.try_recv() {
                Ok(result) => {
                    self.searching = None;
                    match result {
                        // Se ha bloqueado mientras tanto (el baúl de
                        // GodRemote, o alguien desde un terminal).
                        Err(BwError::Locked) => {
                            self.step = Step::Locked(Some(
                                tr("Bitwarden se ha bloqueado: vuelve a desbloquearlo.").into(),
                            ));
                            self.focus = true;
                        }
                        result => {
                            let term = self
                                .listing
                                .take()
                                .map(|(term, _)| term)
                                .unwrap_or_default();
                            self.listing =
                                Some((term, result.map_err(|e| sentence(&e.to_string()))));
                        }
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.searching = None,
            }
        }
        if let Some(rx) = &self.syncing {
            match rx.try_recv() {
                Ok(result) => {
                    self.syncing = None;
                    self.notice = Some(match result {
                        Ok(()) => (tr("Sincronizado con el servidor.").into(), false),
                        Err(e) => (
                            trf!(
                                "No se ha podido sincronizar: {reason}.",
                                reason = e.to_string()
                            ),
                            true,
                        ),
                    });
                    self.search(ctx);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.syncing = None,
            }
        }
        // Se busca al dejar de teclear.
        if let Some(edited) = self.edited
            && matches!(self.step, Step::Ready)
            && self.searching.is_none()
        {
            let waited = edited.elapsed();
            if waited >= TYPING_PAUSE {
                self.search(ctx);
            } else {
                ctx.request_repaint_after(TYPING_PAUSE - waited);
            }
        }
    }

    fn show(&mut self, ctx: &egui::Context, reference: &BitwardenRef) -> Picked {
        self.poll(ctx);
        let mut result = Picked::Open;
        let mut open = true;
        let mut next = None;
        let id = egui::Id::unique("bitwarden_picker");
        egui::Window::new(tr("Credenciales de Bitwarden"))
            .id(id)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_width(480.0);
                match &self.step {
                    Step::Checking(_) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr("Consultando Bitwarden…"));
                        });
                    }
                    Step::Unlocking(_) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(tr("Desbloqueando Bitwarden…"));
                        });
                    }
                    Step::Failed(problem) => {
                        ui.colored_label(error_color(), mask::foreign(problem));
                        if ui.button(tr("Reintentar")).clicked() {
                            next = Some(check(ctx));
                        }
                    }
                    Step::NoLogin(server) => {
                        ui.label(tr("No hay ninguna sesión iniciada en Bitwarden."));
                        ui.weak(tr(
                            "GodRemote no inicia la sesión (puede pedir la verificación en dos \
                             pasos): hazlo una vez en un terminal con «bw login». Con un servidor \
                             propio (Vaultwarden, por ejemplo), antes: «bw config server \
                             https://tu-servidor».",
                        ));
                        if !server.is_empty() {
                            ui.weak(trf!(
                                "Servidor configurado: {server}",
                                server = mask::foreign(server)
                            ));
                        }
                        ui.horizontal(|ui| {
                            if ui
                                .button(tr("Abrir un terminal con «bw login»"))
                                .on_hover_text(tr(
                                    "Se abre en una pestaña de terminal local. Cuando termines, \
                                     vuelve aquí y pulsa «Reintentar»",
                                ))
                                .clicked()
                            {
                                request_login();
                            }
                            if ui.button(tr("Reintentar")).clicked() {
                                next = Some(check(ctx));
                            }
                        });
                    }
                    Step::Locked(problem) => {
                        let email = bitwarden::store().email();
                        ui.label(if email.is_empty() {
                            tr("Contraseña maestra de Bitwarden").to_string()
                        } else {
                            trf!(
                                "Contraseña maestra de Bitwarden ({cuenta})",
                                cuenta = mask::user(&email)
                            )
                        });
                        let field = ui.add(
                            egui::TextEdit::singleline(&mut *self.master)
                                .password(true)
                                .hint_text(tr("contraseña maestra"))
                                .desired_width(f32::INFINITY),
                        );
                        super::modal::ask_keyboard(ui, &field, &mut self.focus);
                        if let Some(problem) = problem {
                            ui.colored_label(warn_color(), mask::foreign(problem));
                        }
                        ui.weak(tr(
                            "No se guarda en ningún sitio. GodRemote vuelve a bloquear Bitwarden \
                             cuando se bloquea su baúl y al cerrarse.",
                        ));
                        let enter =
                            field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui.button(tr("Desbloquear")).clicked() || enter {
                            let master = std::mem::take(&mut self.master);
                            next = Some(Step::Unlocking(background(ctx, move || {
                                let store = bitwarden::store();
                                store.unlock(&master)?;
                                Ok(store.sync().err().map(|e| {
                                    trf!(
                                        "No se ha podido sincronizar ({reason}): se ve lo que ya \
                                         tenía bw.",
                                        reason = e.to_string()
                                    )
                                }))
                            })));
                        }
                    }
                    Step::Ready => {
                        if let Some(picked) = self.ready_ui(ui, reference) {
                            result = picked;
                        }
                    }
                }
            });
        if let Some(step) = next {
            self.step = step;
        }
        // (Con una pregunta encima, Escape es para ella.)
        let ours = !super::modal::another(ctx, id);
        if !open || ours && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            return Picked::Closed;
        }
        result
    }

    /// La búsqueda y sus resultados. Devuelve la entrada elegida.
    fn ready_ui(&mut self, ui: &mut egui::Ui, reference: &BitwardenRef) -> Option<Picked> {
        let mut picked = None;
        let mut search_now = false;
        ui.horizontal(|ui| {
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text(tr("🔍 Buscar por nombre, usuario o dirección"))
                    .desired_width(ui.available_width() - 36.0),
            );
            super::modal::ask_keyboard(ui, &search, &mut self.focus);
            if search.changed() {
                self.edited = Some(Instant::now());
            }
            if search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                search_now = true;
            }
            if ui
                .add_enabled(self.syncing.is_none(), egui::Button::new("🔄"))
                .on_hover_text(tr("Traer lo último del servidor de Bitwarden (bw sync)"))
                .clicked()
            {
                self.notice = None;
                self.syncing = Some(background(ui.ctx(), || bitwarden::store().sync()));
            }
        });
        // (Con una búsqueda en marcha, la siguiente sale al terminar esta.)
        if search_now {
            if self.searching.is_none() {
                self.search(ui.ctx());
            } else {
                self.edited = Some(Instant::now());
            }
        }
        if self.syncing.is_some() || self.searching.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(if self.syncing.is_some() {
                    tr("Sincronizando Bitwarden…")
                } else {
                    tr("Buscando…")
                });
            });
        }
        if let Some((notice, is_error)) = &self.notice {
            let color = if *is_error { warn_color() } else { ok_color() };
            ui.colored_label(color, mask::foreign(notice));
        }
        let Some((term, listing)) = &self.listing else {
            return None;
        };
        let listing = match listing {
            Ok(listing) => listing,
            Err(problem) => {
                ui.colored_label(error_color(), mask::foreign(problem));
                return None;
            }
        };
        egui::ScrollArea::vertical()
            .max_height(300.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if listing.items.is_empty() && self.searching.is_none() {
                    ui.weak(if term.is_empty() {
                        tr("No hay entradas de inicio de sesión.")
                    } else {
                        tr("Ninguna entrada coincide.")
                    });
                }
                for item in listing.items.iter().take(MAX_ROWS) {
                    if item_row(ui, item, item.id == reference.item) {
                        picked = Some(Picked::Item(item.id, item.name.clone()));
                    }
                }
            });
        ui.separator();
        let total = listing.items.len();
        let shown = total.min(MAX_ROWS);
        let mut summary = if shown < total {
            trf!(
                "Se muestran {shown} de {total} entradas: afina la búsqueda",
                shown,
                total
            )
        } else {
            trf!("{n} entrada(s)", n = total)
        };
        if listing.truncated {
            summary.push_str(tr(" · hay más: afina la búsqueda"));
        }
        ui.weak(summary);
        picked
    }
}

/// Una entrada del selector: nombre, usuario y direcciones (nunca la
/// contraseña). Devuelve si se ha elegido.
fn item_row(ui: &mut egui::Ui, item: &Item, current: bool) -> bool {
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
    let name = if item.name.is_empty() {
        tr("(sin nombre)")
    } else {
        &item.name
    };
    text.append(&mask::entry(name), 0.0, strong);
    if !item.username.is_empty() {
        let user = mask::user(&item.username);
        text.append(&format!("   {user}"), 0.0, weak.clone());
    }
    // (Las direcciones web dicen de quién es la entrada: con el modo
    // presentación, no salen.)
    let uris: &[String] = if mask::on() { &[] } else { &item.uris };
    if let Some(uri) = uris.first() {
        text.append(&format!("   {uri}"), 0.0, weak.clone());
    }
    if item.totp {
        text.append("   TOTP", 0.0, weak.clone());
    }
    if !item.password {
        text.append(tr("   (sin contraseña)"), 0.0, weak);
    }
    // Una sola línea, recortada, y alineada a la izquierda en todo el ancho.
    text.wrap.max_rows = 1;
    text.wrap.break_anywhere = true;
    text.wrap.max_width = (ui.available_width() - 2.0 * ui.spacing().button_padding.x).max(0.0);
    text.wrap.overflow_character = Some('…');
    let response = ui
        .with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
            ui.add(egui::Button::selectable(current, text))
        })
        .inner;
    let response = if uris.is_empty() {
        response
    } else {
        response.on_hover_text(uris.join("\n"))
    };
    response.clicked()
}

// ----------------------------------------------------------------------
// Ajustes
// ----------------------------------------------------------------------

/// Lo que se ha visto al comprobar `bw` desde los ajustes.
struct Checked {
    version: Result<String, String>,
    status: Result<Status, String>,
}

/// El apartado de Bitwarden de la ventana de ajustes.
#[derive(Default)]
pub struct SettingsPart {
    checking: Option<Receiver<Checked>>,
    checked: Option<Checked>,
    locking: Option<Receiver<()>>,
}

impl SettingsPart {
    pub fn ui(&mut self, ui: &mut egui::Ui, settings: &mut Settings) {
        if let Some(rx) = &self.checking
            && let Ok(checked) = rx.try_recv()
        {
            self.checked = Some(checked);
            self.checking = None;
        }
        if let Some(rx) = &self.locking
            && rx.try_recv().is_ok()
        {
            self.locking = None;
            self.checked = None;
        }
        ui.strong("Bitwarden");
        ui.horizontal(|ui| {
            ui.label(tr("Herramienta bw"));
            ui.add(
                egui::TextEdit::singleline(&mut settings.bitwarden_cli)
                    .desired_width(250.0)
                    .hint_text(tr("la que haya en el PATH")),
            )
            .on_hover_text(tr(
                "Ruta del programa «bw», la herramienta oficial de línea de órdenes de \
                 Bitwarden (o su nombre, si está en el PATH). Es de este equipo: no se \
                 sincroniza",
            ));
            if ui
                .button("📂")
                .on_hover_text(tr("Elegir el programa bw"))
                .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .set_title(tr("Herramienta de Bitwarden (bw)"))
                    .pick_file()
            {
                settings.bitwarden_cli = path.display().to_string();
            }
            if ui
                .add_enabled(self.checking.is_none(), egui::Button::new(tr("Comprobar")))
                .on_hover_text(tr(
                    "Ver la versión de bw, su servidor y si hay sesión iniciada",
                ))
                .clicked()
            {
                bitwarden::set_program(&settings.bitwarden_cli);
                self.checking = Some(background(ui.ctx(), || {
                    let store = bitwarden::store();
                    Checked {
                        version: store.version().map_err(|e| sentence(&e.to_string())),
                        status: store.status().map_err(|e| sentence(&e.to_string())),
                    }
                }));
            }
        });
        if self.checking.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr("Consultando Bitwarden…"));
            });
        }
        if let Some(checked) = &self.checked {
            match (&checked.version, &checked.status) {
                (Err(problem), _) | (_, Err(problem)) => {
                    ui.colored_label(error_color(), mask::foreign(problem));
                }
                (Ok(version), Ok(status)) => {
                    let server = if status.server.is_empty() {
                        tr("servidor de Bitwarden").to_string()
                    } else {
                        mask::foreign(&status.server).into_owned()
                    };
                    let account = mask::user(&status.email);
                    let state = match status.state {
                        VaultState::Unauthenticated => tr("sin sesión iniciada").to_string(),
                        VaultState::Locked => {
                            trf!("{cuenta}, bloqueado", cuenta = account)
                        }
                        VaultState::Unlocked if bitwarden::store().is_unlocked() => {
                            trf!("{cuenta}, desbloqueado por GodRemote", cuenta = account)
                        }
                        // (`bw` desbloqueado por su cuenta, sin llave de
                        // GodRemote: no lo bloquea GodRemote.)
                        VaultState::Unlocked => {
                            trf!("{cuenta}, desbloqueado", cuenta = account)
                        }
                    };
                    let color = match status.state {
                        VaultState::Unauthenticated => warn_color(),
                        _ => ok_color(),
                    };
                    ui.colored_label(
                        color,
                        trf!("bw {version} · {server} · {state}", version, server, state),
                    );
                    if status.state == VaultState::Unauthenticated
                        && ui.button(tr("Abrir un terminal con «bw login»")).clicked()
                    {
                        request_login();
                    }
                    if status.state == VaultState::Unlocked
                        && bitwarden::store().is_unlocked()
                        && ui
                            .add_enabled(
                                self.locking.is_none(),
                                egui::Button::new(tr("Bloquear Bitwarden")),
                            )
                            .clicked()
                    {
                        self.locking = Some(background(ui.ctx(), || {
                            bitwarden::store().lock();
                        }));
                    }
                }
            }
        }
        ui.weak(tr(
            "Para sacar las contraseñas de Bitwarden (o de Vaultwarden) instala su herramienta \
             «bw» (npm install -g @bitwarden/cli) e inicia sesión una vez en un terminal con «bw \
             login» (con un servidor propio, antes «bw config server https://…»). Después, en la \
             ficha de cada equipo: Contraseña ➡ De Bitwarden. La contraseña maestra se pide al \
             conectar y no se guarda; Bitwarden se vuelve a bloquear cuando se bloquea el baúl de \
             GodRemote y al cerrar.",
        ));
    }
}

// ----------------------------------------------------------------------
// Lo que hace la aplicación
// ----------------------------------------------------------------------

/// Se ha pedido abrir un terminal con `bw login`.
static LOGIN: AtomicBool = AtomicBool::new(false);

fn request_login() {
    LOGIN.store(true, Ordering::SeqCst);
}

/// Estado de Bitwarden en la aplicación.
#[derive(Default)]
pub(super) struct BitwardenUi {
    /// El baúl de GodRemote estaba abierto en el fotograma anterior.
    vault_was_open: bool,
}

impl Drop for BitwardenUi {
    /// Al cerrar la aplicación, Bitwarden queda bloqueado (si lo había
    /// desbloqueado GodRemote).
    fn drop(&mut self) {
        bitwarden::store().lock();
    }
}

impl App {
    /// Se llama en cada fotograma: pasa a las llamadas a `bw` el programa
    /// de los ajustes, bloquea Bitwarden cuando se bloquea el baúl de
    /// GodRemote (o tras el mismo rato de inactividad, si no hay baúl
    /// abierto) y abre el terminal de `bw login` si se ha pedido.
    pub(super) fn bitwarden_poll(&mut self, ctx: &egui::Context) {
        bitwarden::set_program(&self.settings.bitwarden_cli);
        let store = bitwarden::store();
        let vault_open = self.vault.is_some();
        if self.bitwarden.vault_was_open && !vault_open && store.lock_in_background() {
            self.notify(
                tr("Bitwarden bloqueado (se ha bloqueado el baúl de GodRemote)"),
                false,
            );
        }
        self.bitwarden.vault_was_open = vault_open;

        // Sin baúl abierto no hay bloqueo que seguir: vale el mismo plazo.
        let minutes = self.settings.vault_autolock;
        if minutes > 0 && !vault_open && store.is_unlocked() {
            let limit = Duration::from_secs(u64::from(minutes) * 60);
            let idle = self.last_activity.elapsed();
            if idle >= limit {
                if store.lock_in_background() {
                    self.notify(tr("Bitwarden bloqueado por inactividad"), false);
                }
            } else {
                ctx.request_repaint_after((limit - idle).min(Duration::from_secs(30)));
            }
        }

        if LOGIN.swap(false, Ordering::SeqCst) {
            match bitwarden::program() {
                Ok(program) => {
                    let command = format!("\"{}\" login", program.display());
                    self.open_local_shell("Bitwarden: bw login", &command);
                }
                Err(e) => self.notify(sentence(&e.to_string()), true),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AuthMethod, Protocol};
    use crate::ui::modal::tests::press;

    /// La contraseña maestra a medio escribir no se pierde al cancelar la
    /// pregunta de otra conexión, y su campo pide el teclado cuando ella se va.
    #[test]
    fn the_keyboard_is_for_the_question_on_top() {
        let reference = BitwardenRef {
            item: Uuid::new_v4(),
            name: "web-01".into(),
            no_totp: false,
        };
        let press = |question| {
            let mut picker = Picker {
                step: Step::Locked(None),
                master: Zeroizing::new("a medias".into()),
                focus: false,
                filter: String::new(),
                edited: None,
                searching: None,
                listing: None,
                syncing: None,
                notice: None,
            };
            let mut frame = 0;
            let picked = press(egui::Key::Escape, question, |ctx| {
                // (No era la buena: vuelve a pedirla, con la pregunta ya encima.)
                frame += 1;
                picker.focus |= frame == 3;
                picker.show(ctx, &reference)
            });
            (matches!(picked, Picked::Closed), picker.focus)
        };
        assert_eq!(press(false), (true, false));
        assert_eq!(press(true), (false, true));
    }

    #[test]
    fn the_reference_is_dropped_where_it_makes_no_sense() {
        let complete = BitwardenRef {
            item: Uuid::new_v4(),
            name: " web-01\n".into(),
            no_totp: false,
        };
        // SSH con contraseña o con clave, RDP y VNC: se conserva, ya limpia,
        // y la de KeePass se quita (es una u otra).
        for (protocol, auth) in [
            (Protocol::Ssh, AuthMethod::Password),
            (Protocol::Sftp, AuthMethod::Key),
            (Protocol::Rdp, AuthMethod::Password),
            (Protocol::Vnc, AuthMethod::Password),
        ] {
            let mut session = Session {
                protocol,
                auth,
                bitwarden: Some(complete.clone()),
                keepass: Some(KeePassRef::default()),
                ..Default::default()
            };
            commit(&mut session, true).unwrap();
            assert_eq!(session.bitwarden.unwrap().name, "web-01");
            assert!(session.keepass.is_none());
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
                bitwarden: Some(complete.clone()),
                ..Default::default()
            };
            commit(&mut session, true).unwrap();
            assert!(session.bitwarden.is_none());
        }
        // Sin entrada elegida no se guarda… salvo que mande la carpeta.
        let mut session = Session {
            bitwarden: Some(BitwardenRef::default()),
            ..Default::default()
        };
        assert!(commit(&mut session, true).unwrap_err().contains("entrada"));
        assert!(commit(&mut session, false).is_ok());
        // Un equipo SSH con Bitwarden puede no tener usuario (lo pone la
        // entrada).
        let session = Session {
            host: "h".into(),
            bitwarden: Some(complete),
            ..Default::default()
        };
        assert!(session.validate().is_ok());
        assert!(
            Session {
                bitwarden: None,
                ..session
            }
            .validate()
            .is_err()
        );
        assert_eq!(sentence("no está"), "No está.");
    }

    #[test]
    fn folders_hand_their_bitwarden_entry_to_their_hosts() {
        use crate::model::{Node, Tree};
        let mut tree = Tree::default();
        let folder = tree.add_folder(None, "Producción");
        let entry = BitwardenRef {
            item: Uuid::new_v4(),
            name: "root de producción".into(),
            no_totp: false,
        };
        if let Some(Node::Folder(f)) = tree.find_mut(folder) {
            f.defaults.auth = Some(AuthMethod::Password);
            f.defaults.bitwarden = Some(entry.clone());
        }
        let mut own = Session {
            host: "web".into(),
            username: "ana".into(),
            bitwarden: Some(BitwardenRef {
                item: Uuid::new_v4(),
                ..Default::default()
            }),
            ..Default::default()
        };
        tree.upsert_session(Some(folder), own.clone());
        // Sin heredar, la suya.
        let resolved = tree.resolved_session(own.id).unwrap();
        assert_eq!(resolved.bitwarden, own.bitwarden);
        // Heredando la autenticación, la de la carpeta.
        own.inherit_auth = true;
        tree.upsert_session(Some(folder), own.clone());
        let resolved = tree.resolved_session(own.id).unwrap();
        assert_eq!(resolved.bitwarden, Some(entry));
        assert_eq!(resolved.secret_owner, Some(folder));
    }
}
