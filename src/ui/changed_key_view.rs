//! La pregunta de un servidor que no enseña la clave (o el certificado) que se
//! guardó: qué equipo es, las dos huellas, una debajo de otra, y qué puede
//! estar pasando (véase [`crate::changed_key`]).
//!
//! Es la defensa contra que alguien se haga pasar por un servidor, así que
//! aceptarla cuesta lo justo para no hacerlo sin leer: «Cancelar» lleva el
//! foco, Intro cancela esté donde esté el foco, y ni un doble clic ni lo que se
//! venía tecleando cuando sale la ventana pueden pulsar «Sustituir y conectar».

use egui::{Event, Key, PointerButton, RichText};
use tokio::sync::oneshot;

use super::{App, modal};
use crate::changed_key::Change;
use crate::i18n::tr;
use crate::mask;
use crate::ssh::Prompter;
use crate::trf;

/// Lo que tiene que pasar, en segundos, para que «Sustituir y conectar» haga
/// caso: desde que sale la ventana, que puede hacerlo bajo un doble clic (la
/// del destino sale justo detrás de la de su salto), y desde la tecla anterior
/// a la que lo pulsa, que si no es de algo que se está escribiendo.
const PAUSE: f64 = 1.0;

/// Lo que mide de ancho, en puntos: cabe entera la huella más larga, que es la
/// de un certificado.
const WIDTH: f32 = 680.0;

pub(super) struct Question {
    change: Change,
    reply: Option<oneshot::Sender<bool>>,
    /// En qué ventana sale y desde cuándo: va detrás del usuario cuando se
    /// cambia a otra.
    shown: Option<(egui::ViewportId, f64)>,
    /// Cuándo se pulsó la última tecla.
    last_key: f64,
}

impl Question {
    pub(super) fn new(change: Change, reply: oneshot::Sender<bool>) -> Self {
        Self {
            change,
            reply: Some(reply),
            shown: None,
            last_key: f64::NEG_INFINITY,
        }
    }

    /// La conexión que preguntaba ya no existe (p. ej. se cerró la pestaña).
    pub(super) fn abandoned(&self) -> bool {
        self.reply.as_ref().is_none_or(|reply| reply.is_closed())
    }

    /// Es de otra conexión que ha encontrado lo mismo: el mismo equipo (el
    /// salto por el que pasan varios), con la misma clave nueva.
    pub(super) fn is_about(&self, change: &Change) -> bool {
        let Change {
            host,
            port,
            certificate,
            received,
            ..
        } = &self.change;
        (host, port, certificate, received)
            == (
                &change.host,
                &change.port,
                &change.certificate,
                &change.received,
            )
    }

    pub(super) fn answer(&mut self, answer: bool) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(answer);
        }
    }

    /// Enseña la pregunta, con lo que se quiera poner debajo de los botones.
    /// Cuando se ha contestado, dice qué; y si se ha aceptado, el cambio.
    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        below: impl FnOnce(&mut egui::Ui),
    ) -> Option<Option<Change>> {
        // En una ventana suelta pequeña lo de encima de los botones se
        // desplaza: ellos están siempre a la vista.
        let room = ctx.content_rect().size() - egui::vec2(40.0, 80.0);
        let id = egui::Id::unique("changed_key");
        if !modal::turn(ctx, id) {
            return None;
        }
        let answer = egui::Modal::new(id)
            .show(ctx, |ui| {
                modal::stay(ui);
                ui.set_width(WIDTH.min(room.x));
                let now = ui.input(|i| i.time);
                let here = ctx.viewport_id();
                let first = self.shown.is_none_or(|(window, _)| window != here);
                // (Debajo de otra no se está leyendo.)
                let covered = modal::covered(ui);
                if first || covered {
                    self.shown = Some((here, now));
                }
                let left = self.shown.map_or(0.0, |(_, since)| PAUSE - (now - since));
                if left > 0.0 {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
                }
                let typing = self.typing(ui);
                // Se quita antes de pintar los botones: con el foco puesto en
                // uno, egui lo pulsaría.
                let enter = take_key(ui, Key::Enter);
                let escape = take_key(ui, Key::Escape);
                egui::ScrollArea::both()
                    .max_height(room.y)
                    .auto_shrink([false, true])
                    .show(ui, |ui| self.explain(ui));
                ui.add_space(10.0);
                let mut answer = None;
                ui.horizontal(|ui| {
                    let cancel = ui.button(tr("Cancelar"));
                    // (Un clic en cualquier otra parte se lo quitaría.)
                    if first || !covered && ui.memory(|m| m.focused().is_none()) {
                        cancel.request_focus();
                    }
                    if cancel.clicked() || enter || escape {
                        answer = Some(false);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let text = RichText::new(tr("Sustituir y conectar"))
                            .color(ui.visuals().error_fg_color);
                        let replace = ui.add_enabled(left <= 0.0, egui::Button::new(text));
                        let pressed = replace.clicked_by(PointerButton::Primary)
                            || replace.clicked() && !typing;
                        if pressed && answer.is_none() {
                            answer = Some(true);
                        }
                    });
                });
                below(ui);
                answer
            })
            .inner;
        let answer = answer?;
        self.answer(answer);
        Some(answer.then(|| self.change.clone()))
    }

    /// Si las teclas de este fotograma son de algo que se venía escribiendo.
    fn typing(&mut self, ui: &egui::Ui) -> bool {
        let (now, pressed) = ui.input(|i| {
            let pressed =
                |e: &Event| matches!(e, Event::Key { pressed: true, .. } | Event::Text(_));
            (i.time, i.events.iter().any(pressed))
        });
        let last = self.last_key;
        if pressed {
            self.last_key = now;
        }
        now - last < PAUSE
    }

    fn explain(&self, ui: &mut egui::Ui) {
        let Change {
            host,
            port,
            name,
            hop,
            certificate,
            saved,
            received,
        } = &self.change;
        // (Con el modo presentación se tapan el nombre y la dirección; las
        // huellas no dicen de quién son y hay que poder compararlas.)
        let name = mask::names(name);
        ui.heading(if *certificate {
            trf!("Ha cambiado el certificado de «{name}»", name)
        } else {
            trf!("Ha cambiado la clave de «{name}»", name)
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{}:{port}", mask::host(host))).monospace());
            if *hop {
                ui.label(tr("Es un salto: se pasa por él para llegar a otro equipo."));
            }
        });
        ui.add_space(4.0);
        ui.label(tr(
            "La conexión se ha parado antes de enviar ninguna contraseña. Compara las huellas:",
        ));
        ui.add_space(4.0);
        let row = |ui: &mut egui::Ui, title: String, fingerprint: &str| {
            ui.label(title);
            ui.label(RichText::new(fingerprint).monospace().strong());
            ui.end_row();
        };
        egui::Grid::new("changed_key_fingerprints")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                for old in saved {
                    row(ui, titled(tr("Guardada"), &old.kind), &old.fingerprint);
                }
                let title = titled(tr("Recibida"), &received.kind);
                row(ui, title, &received.fingerprint);
            });
        ui.add_space(8.0);
        ui.label(tr("Puede ser por dos cosas:"));
        let cause = |ui: &mut egui::Ui, what: &str, then: &str| {
            ui.horizontal_top(|ui| {
                ui.label("•");
                ui.vertical(|ui| {
                    ui.strong(what);
                    ui.label(then);
                });
            });
        };
        cause(
            ui,
            if *certificate {
                tr("El equipo se ha reinstalado o ha renovado su certificado.")
            } else {
                tr("El equipo se ha reinstalado o ha cambiado de clave.")
            },
            tr(
                "Si lo sabes, o quien lo administra te confirma la huella recibida, puedes \
                 sustituir la guardada.",
            ),
        );
        cause(
            ui,
            tr("Alguien se está haciendo pasar por él."),
            tr(
                "Se quedaría con tu contraseña y vería todo lo que hagas. Si no esperabas este \
                 cambio, cancela y pregunta a quien lo administra.",
            ),
        );
        ui.add_space(4.0);
        ui.weak(if *certificate {
            tr("Al sustituirla, se recuerda el certificado recibido en vez del anterior.")
        } else {
            tr(
                "Al sustituirla dejan de valer todas las claves que hubiera de este equipo en \
                 known_hosts, el fichero que también usa el ssh del sistema. Lo demás no se toca, \
                 y antes se guarda una copia al lado, en known_hosts.old.",
            )
        });
    }
}

/// «Guardada (ssh-ed25519)»; de un certificado, sin tipo.
fn titled(title: &str, kind: &str) -> String {
    if kind.is_empty() {
        title.to_string()
    } else {
        format!("{title} ({kind})")
    }
}

/// Quita una tecla de lo que se ha pulsado, lleve los modificadores que lleve.
fn take_key(ui: &egui::Ui, wanted: Key) -> bool {
    let pressed = modal::pressed(ui, wanted);
    if modal::on_top(ui) {
        ui.input_mut(|i| {
            i.events
                .retain(|e| !matches!(e, Event::Key { key, pressed: true, .. } if *key == wanted));
        });
    }
    pressed
}

impl App {
    /// El canal de las preguntas para una conexión que acaba de pedir el
    /// usuario: si el servidor ha cambiado de clave, se le pregunta. Lo que
    /// conecta la aplicación sola usa `self.prompter`, o va por
    /// [`Self::by_itself`] cuando es lo mismo que se hace a mano.
    pub(super) fn asker(&self) -> Prompter {
        if self.on_its_own {
            self.prompter.clone()
        } else {
            self.prompter.attended()
        }
    }

    /// Hace algo que no ha pedido nadie ahora mismo: una reconexión
    /// automática, los túneles y las pestañas del arranque.
    pub(super) fn by_itself<T>(&mut self, act: impl FnOnce(&mut Self) -> T) -> T {
        let before = std::mem::replace(&mut self.on_its_own, true);
        let out = act(self);
        self.on_its_own = before;
        out
    }
}

#[cfg(test)]
mod tests;
