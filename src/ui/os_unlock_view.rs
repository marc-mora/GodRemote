//! Desbloquear el baúl con el sistema, en la interfaz: la opción de los
//! ajustes (con la contraseña maestra para activarla), lo que se enseña en
//! el diálogo «Desbloquear baúl» y lo que hace la aplicación cada fotograma
//! (pedir al sistema que abra el baúl cuando aparece ese diálogo).

use std::sync::mpsc::Receiver;

use zeroize::{Zeroize, Zeroizing};

use super::{App, VaultDialog};
use crate::i18n::tr;
use crate::os_unlock::{self, Outcome, PLATFORM, Status, Unlocker};
use crate::theme::warn_color;
use crate::trf;

/// Lo que la ventana de ajustes pide a la aplicación.
pub enum Order {
    /// Activar el desbloqueo con esta contraseña maestra.
    Enable(Zeroizing<String>),
    /// Olvidar lo guardado en este equipo.
    Forget,
}

/// Texto «experimental» junto a la opción, en los sistemas en que no se ha
/// visto funcionar.
fn experimental_tag(ui: &mut egui::Ui) {
    if PLATFORM.experimental {
        ui.colored_label(warn_color(), tr("experimental"))
            .on_hover_text(tr(
                "Solo se ha compilado para este sistema: no se ha visto funcionar todavía. Si \
                 falla, se pide la contraseña maestra como siempre",
            ));
    }
}

// ----------------------------------------------------------------------
// En la ventana de ajustes
// ----------------------------------------------------------------------

/// La opción «Desbloquear el baúl con …» de los ajustes (Windows Hello,
/// Touch ID o el llavero del escritorio, según el sistema).
#[derive(Default)]
pub struct SettingsPart {
    /// Si el almacén funciona aquí: se mira al abrir la ventana.
    probe: Option<Receiver<Result<(), String>>>,
    available: Option<Result<(), String>>,
    /// Se ha marcado la casilla: falta la contraseña maestra.
    confirming: bool,
    /// Llevar el foco a su campo (una vez).
    focus: bool,
    master: String,
}

impl Drop for SettingsPart {
    fn drop(&mut self) {
        self.master.zeroize();
    }
}

impl SettingsPart {
    fn check(&mut self, ctx: &egui::Context) {
        if self.available.is_none() && self.probe.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let store = os_unlock::system_store(&crate::paths::vault_file());
                let _ = tx.send(store.probe());
                ctx.request_repaint();
            });
            self.probe = Some(rx);
        }
        if let Some(rx) = &self.probe
            && let Ok(result) = rx.try_recv()
        {
            self.available = Some(result);
            self.probe = None;
        }
    }

    fn cancel(&mut self) {
        self.confirming = false;
        self.master.zeroize();
    }

    /// Pinta la opción. `enabled`: está activada; `vault_open`: el baúl está
    /// abierto (hace falta para activarla).
    pub fn ui(&mut self, ui: &mut egui::Ui, enabled: bool, vault_open: bool) -> Option<Order> {
        self.check(ui.ctx());
        let mut order = None;
        let problem = match &self.available {
            Some(Err(reason)) => Some(reason.clone()),
            _ => None,
        };
        // Sin almacén no se ofrece (salvo para olvidar lo que hubiera).
        let offered = enabled || matches!(self.available, Some(Ok(())));
        ui.horizontal(|ui| {
            let mut on = enabled || self.confirming;
            let response = ui.add_enabled(
                offered && (vault_open || enabled),
                egui::Checkbox::new(&mut on, tr(PLATFORM.option)),
            );
            let response = match (&problem, vault_open) {
                (Some(reason), _) => response
                    .on_disabled_hover_text(trf!("No disponible en este equipo: {reason}", reason)),
                (None, false) => {
                    response.on_disabled_hover_text(tr("Desbloquea el baúl para activarlo"))
                }
                (None, true) => response,
            };
            if response.changed() {
                if on {
                    self.confirming = true;
                    self.focus = true;
                } else if enabled {
                    order = Some(Order::Forget);
                } else {
                    self.cancel();
                }
            }
            experimental_tag(ui);
            if self.available.is_none() {
                ui.spinner();
            }
        });
        ui.indent("os_unlock_explanation", |ui| {
            match &problem {
                Some(reason) if !enabled => {
                    ui.weak(trf!("No disponible en este equipo: {reason}.", reason));
                }
                _ => {
                    ui.weak(tr(PLATFORM.explanation));
                    ui.weak(tr("Es un ajuste de este equipo: no se sincroniza."));
                }
            }
            if self.confirming && !enabled {
                ui.horizontal(|ui| {
                    ui.label(tr("Contraseña maestra"));
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.master)
                            .password(true)
                            .hint_text(tr("contraseña maestra"))
                            .desired_width(180.0),
                    );
                    if std::mem::take(&mut self.focus) {
                        field.request_focus();
                    }
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (ui.button(tr("Activar")).clicked() || enter) && !self.master.is_empty() {
                        order = Some(Order::Enable(Zeroizing::new(std::mem::take(
                            &mut self.master,
                        ))));
                        self.cancel();
                    }
                    if ui.button(tr("Cancelar")).clicked() {
                        self.cancel();
                    }
                });
                ui.weak(tr(
                    "Se comprueba que abre el baúl y se guarda en el almacén del sistema.",
                ));
            }
            if enabled && ui.button(tr("Olvidar en este equipo")).clicked() {
                order = Some(Order::Forget);
            }
        });
        if !vault_open && self.confirming {
            self.cancel();
        }
        order
    }
}

// ----------------------------------------------------------------------
// En la aplicación
// ----------------------------------------------------------------------

/// Estado del desbloqueo con el sistema en la aplicación.
pub(super) struct OsUnlockUi {
    unlocker: Unlocker,
    /// El diálogo «Desbloquear baúl» estaba abierto en el fotograma anterior.
    unlock_shown: bool,
    /// Hay que pedir al sistema que abra el baúl en cuanto se pueda (en
    /// Windows, cuando la ventana tenga el foco: si no, Hello no sale).
    auto_pending: bool,
    /// Si el almacén funciona aquí (se mira la primera vez que hace falta),
    /// para ofrecerlo en los diálogos del baúl.
    probe: Option<Receiver<Result<(), String>>>,
    available: Option<bool>,
    /// La casilla «Usar … la próxima vez» de esos diálogos.
    remember: bool,
}

impl OsUnlockUi {
    pub(super) fn new(ctx: &egui::Context) -> Self {
        let ctx = ctx.clone();
        let waker: crate::ssh::Waker = std::sync::Arc::new(move || ctx.request_repaint());
        let vault = crate::paths::vault_file();
        Self {
            unlocker: Unlocker::new(os_unlock::system_store(&vault), vault, waker),
            unlock_shown: false,
            auto_pending: false,
            probe: None,
            available: None,
            remember: false,
        }
    }

    /// Mira (una vez, sin bloquear) si el almacén del sistema funciona aquí.
    fn check(&mut self, ctx: &egui::Context) -> bool {
        if self.available.is_none() && self.probe.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let store = os_unlock::system_store(&crate::paths::vault_file());
                let _ = tx.send(store.probe());
                ctx.request_repaint();
            });
            self.probe = Some(rx);
        }
        if let Some(rx) = &self.probe
            && let Ok(result) = rx.try_recv()
        {
            self.available = Some(result.is_ok());
            self.probe = None;
        }
        self.available == Some(true)
    }

    /// En los diálogos de desbloquear y crear el baúl, si aún no está
    /// activado y el sistema lo permite: la casilla para activarlo con la
    /// contraseña que se escriba.
    pub(super) fn offer_ui(&mut self, ui: &mut egui::Ui, enabled: bool) {
        if enabled || !self.check(ui.ctx()) {
            return;
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.remember, tr(PLATFORM.next_time))
                .on_hover_text(tr(PLATFORM.explanation));
            experimental_tag(ui);
        });
    }

    /// Se ha creado el baúl con `master`: si se marcó la casilla, se activa.
    pub(super) fn created(&mut self, enabled: bool, master: &str) {
        if !enabled && std::mem::take(&mut self.remember) {
            self.unlocker.enable(Zeroizing::new(master.to_string()));
        }
    }

    /// Dentro del diálogo «Desbloquear baúl»: en qué está el sistema y, si
    /// no ha salido, por qué y cómo reintentarlo.
    pub(super) fn unlock_dialog_ui(&mut self, ui: &mut egui::Ui, enabled: bool) {
        if !enabled {
            return;
        }
        match self.unlocker.status().clone() {
            Status::Waiting => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr(PLATFORM.waiting));
                });
                return;
            }
            Status::Failed(problem) => {
                ui.colored_label(warn_color(), problem);
            }
            Status::Idle => {}
        }
        ui.horizontal(|ui| {
            if ui.button(tr(PLATFORM.button)).clicked() {
                self.unlocker.start_unlock();
            }
            experimental_tag(ui);
        });
    }

    /// Se ha abierto el baúl escribiendo `master` (si se marcó la casilla,
    /// se activa el desbloqueo con el sistema).
    pub(super) fn typed(&mut self, enabled: bool, master: &str) {
        self.unlocker.typed(enabled, master);
        if !enabled && std::mem::take(&mut self.remember) {
            self.unlocker.enable(Zeroizing::new(master.to_string()));
        }
    }

    /// La contraseña maestra ha cambiado a `master`.
    pub(super) fn master_changed(&mut self, enabled: bool, master: &str) {
        self.unlocker.master_changed(enabled, master);
    }
}

impl App {
    /// Se llama en cada fotograma: al aparecer el diálogo «Desbloquear
    /// baúl» (al arrancar, tras el bloqueo por inactividad…) se pide al
    /// sistema que lo abra, y se recoge lo que termine.
    pub(super) fn os_unlock_poll(&mut self, ctx: &egui::Context) {
        let showing = matches!(self.vault_dialog, Some(VaultDialog::Unlock { .. }));
        if showing != self.os_unlock.unlock_shown {
            self.os_unlock.unlock_shown = showing;
            self.os_unlock.auto_pending = showing;
            if !showing {
                self.os_unlock.unlocker.reset();
            }
        }
        // En Windows, Hello solo sale delante de una ventana con el foco: al
        // arrancar, el diálogo aparece antes de que la ventana lo tenga.
        let focused = !cfg!(windows) || ctx.input(|i| i.viewport().focused) != Some(false);
        if self.os_unlock.auto_pending && focused {
            self.os_unlock.auto_pending = false;
            if showing && self.settings.vault_os_unlock && self.vault.is_none() {
                self.os_unlock.unlocker.start_unlock();
            }
        }
        for outcome in self.os_unlock.unlocker.poll() {
            match outcome {
                Outcome::Opened(vault) => {
                    // (Si entretanto se ha escrito la contraseña, o se ha
                    // cerrado el diálogo, este sobra.)
                    if showing && self.vault.is_none() {
                        self.vault = Some(vault);
                        self.vault_dialog = None;
                        self.notify(tr("Baúl desbloqueado con este equipo"), false);
                    }
                }
                Outcome::Enabled => {
                    self.set_os_unlock(true);
                    self.notify(tr("Desbloqueo con este equipo activado"), false);
                }
                Outcome::Disabled(text, error) => {
                    self.set_os_unlock(false);
                    self.notify(text, error);
                }
                Outcome::Notice(text, error) => self.notify(text, error),
            }
        }
    }

    /// Lo que pide la ventana de ajustes.
    pub(super) fn os_unlock_order(&mut self, order: Order) {
        match order {
            Order::Enable(master) => self.os_unlock.unlocker.enable(master),
            Order::Forget => self.os_unlock.unlocker.forget(),
        }
    }

    fn set_os_unlock(&mut self, on: bool) {
        if self.settings.vault_os_unlock == on {
            return;
        }
        self.settings.vault_os_unlock = on;
        if let Err(e) = self.settings.save(&crate::paths::settings_file()) {
            self.notify(
                trf!(
                    "No se pudieron guardar las preferencias: {error}",
                    error = format!("{e:#}")
                ),
                true,
            );
        }
    }
}
