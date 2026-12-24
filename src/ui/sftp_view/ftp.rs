//! Lo propio de las pestañas FTP en el explorador: el aviso antes de
//! enviar la contraseña sin cifrar.

use egui::RichText;
use tokio::sync::oneshot;

use super::{Place, SftpView, modal};
use crate::i18n::tr;
use crate::trf;

/// Pregunta en curso: el servidor no cifra y está a punto de recibir la
/// contraseña.
pub(super) struct PlainPrompt {
    pub host: String,
    pub reply: oneshot::Sender<bool>,
    /// «No volver a avisar para este equipo».
    pub dont_warn: bool,
}

impl SftpView {
    /// La conexión de la pestaña está parada hasta que se conteste al aviso
    /// de FTP sin cifrar (que solo se ve en la propia pestaña).
    pub(in crate::ui) fn asks_to_go_on_unencrypted(&self) -> bool {
        self.remote.plain_warning.is_some()
    }

    /// El aviso de FTP sin cifrar de la conexión de un panel, si lo hay.
    pub(super) fn plain_warning_ui(&mut self, ctx: &egui::Context, place: Place) {
        let Some(prompt) = self
            .pane_mut(place)
            .and_then(|pane| pane.plain_warning.as_mut())
        else {
            return;
        };
        let id = egui::Id::unique("ftp_plain_warning");
        if !modal::turn(ctx, id) {
            return;
        }
        let mut answer = None;
        egui::Modal::new(id).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(460.0);
            ui.heading(tr("FTP sin cifrar"));
            ui.label(trf!(
                "La conexión con {host} no está cifrada: la contraseña y los ficheros \
                 viajarán en claro y cualquiera en la red puede leerlos o cambiarlos.",
                host = crate::mask::host(&prompt.host)
            ));
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr(
                    "Si el servidor admite FTPS, cambia «Cifrado» en la ficha del equipo a \
                     «FTPS explícito (AUTH TLS)».",
                ))
                .weak(),
            );
            ui.add_space(4.0);
            ui.checkbox(
                &mut prompt.dont_warn,
                tr("No volver a avisar para este equipo"),
            );
            ui.add_space(6.0);
            let escape = modal::pressed(ui, egui::Key::Escape);
            ui.horizontal(|ui| {
                if ui
                    .button(
                        RichText::new(tr("Conectar sin cifrar")).color(crate::theme::warn_color()),
                    )
                    .clicked()
                {
                    answer = Some(true);
                }
                if ui.button(tr("Cancelar")).clicked() || escape {
                    answer = Some(false);
                }
            });
        });
        let Some(go) = answer else {
            return;
        };
        let Some(prompt) = self
            .pane_mut(place)
            .and_then(|pane| pane.plain_warning.take())
        else {
            return;
        };
        if go && prompt.dont_warn {
            match place {
                Place::Left => self.requests.left_plain_ok = true,
                _ => self.requests.plain_ok = true,
            }
        }
        let _ = prompt.reply.send(go);
    }
}
