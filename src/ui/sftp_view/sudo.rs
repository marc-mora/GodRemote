//! El modo sudo en el explorador: su interruptor y cómo se ve que está
//! encendido (es peligroso: con él se toca lo que el usuario normalmente no
//! puede). Lo de debajo está en [`crate::sftp::sudo`].

use egui::RichText;

use super::panes::Place;
use super::{Notice, SftpView};
use crate::i18n::tr;
use crate::sftp::SftpCmd;

/// Cómo está el modo sudo de un panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Sudo {
    #[default]
    Off,
    /// Se ha pedido encenderlo: se está probando sudo (y quizá
    /// preguntando la contraseña).
    Starting,
    On,
}

/// Qué pone el interruptor y qué explica.
fn hint() -> String {
    tr(
        "Ver y tocar el servidor con permisos de root: se abre otro \
        sftp-server con sudo por la misma conexión. Mientras está encendido, \
        TODO lo que haga este panel (listar, leer, escribir, borrar, \
        renombrar, permisos y las transferencias) va con sudo, y lo que abras \
        desde él para editarlo aquí, seguirlo o compararlo se abre como root.",
    )
    .to_string()
}

impl SftpView {
    /// El interruptor del modo sudo de un panel con servidor. Solo en SFTP:
    /// hace falta el canal de órdenes de SSH.
    pub(super) fn sudo_button(&mut self, ui: &mut egui::Ui, place: Place) {
        let Some(pane) = self.pane(place) else {
            return;
        };
        if !pane.features.ssh {
            return;
        }
        let state = pane.sudo;
        if state == Sudo::Starting {
            ui.spinner();
        }
        let on = state == Sudo::On;
        let text = if on {
            RichText::new(tr("⚠ sudo"))
                .color(crate::theme::warn_color())
                .strong()
        } else {
            RichText::new(tr("sudo"))
        };
        let clicked = ui
            .add_enabled(state != Sudo::Starting, egui::Button::selectable(on, text))
            .on_hover_text(if on {
                tr("Apagar el modo sudo").to_string()
            } else {
                hint()
            })
            .on_disabled_hover_text(tr("Preguntando a sudo…"))
            .clicked();
        if clicked {
            self.set_sudo(place, !on);
        }
    }

    /// Pide encender o apagar el modo.
    fn set_sudo(&mut self, place: Place, on: bool) {
        let host = self.place_name(place);
        let Some(pane) = self.pane_mut(place) else {
            return;
        };
        pane.sudo = if on { Sudo::Starting } else { Sudo::Off };
        let _ = pane.client.cmd.send(SftpCmd::Sudo { on, host });
    }

    /// Ha contestado la tarea: queda encendido o apagado, y si no se ha
    /// podido se dice por qué.
    pub(super) fn sudo_answered(&mut self, place: Place, on: bool, error: Option<String>) {
        if let Some(pane) = self.pane_mut(place) {
            pane.sudo = if on { Sudo::On } else { Sudo::Off };
            if on {
                pane.root.renew(&pane.client);
            }
        }
        if on && place == Place::Right {
            self.retry_refused_edits();
        }
        // Lo que se dijo de un intento anterior ya no viene a cuento.
        let failed = crate::trf!("No se ha podido usar sudo: {error}", error = "");
        if on && matches!(&self.message, Some(told) if told.text.starts_with(&failed)) {
            self.message = None;
        }
        match error {
            Some(error) => {
                self.message = Some(Notice::new(
                    crate::trf!("No se ha podido usar sudo: {error}", error),
                    true,
                ));
            }
            // Lo que se ve cambia: lo de root puede ser otra cosa.
            None => self.refresh_place(place),
        }
    }
}

/// El aviso de que está encendido, al lado del nombre del servidor.
pub(super) fn badge(ui: &mut egui::Ui, state: Sudo) {
    if state != Sudo::On {
        return;
    }
    ui.label(
        RichText::new(tr("⚠ con sudo"))
            .color(crate::theme::warn_color())
            .strong(),
    )
    .on_hover_text(tr(
        "Este panel está viendo el servidor como root: cuidado con lo que se borra o se cambia.",
    ));
}
