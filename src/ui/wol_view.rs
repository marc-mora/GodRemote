//! Wake-on-LAN en la interfaz (véase [`crate::wol`]): el apartado de la
//! ficha del equipo donde se pone su dirección MAC y la entrada
//! «💡 Encender (Wake-on-LAN)» de su menú.

use std::time::Duration;

use uuid::Uuid;

use crate::i18n::tr;
use crate::model::Session;
use crate::theme::{error_color, warn_color};
use crate::trf;
use crate::ui::number::Number;
use crate::ui::{App, TreeAction};
use crate::wol::{self, Wol};

/// Cada cuánto se prueba si el equipo ya contesta, y cuánto se espera
/// (arrancar y levantar el servicio puede llevar un par de minutos).
const PROBE_EVERY: Duration = Duration::from_secs(5);
const PROBE_FOR: Duration = Duration::from_secs(180);

/// Apartado «Encendido (Wake-on-LAN)» de la ficha del equipo.
pub(super) fn host_section(ui: &mut egui::Ui, wol: &mut Option<Wol>, width: f32) {
    let configured = wol.as_ref().is_some_and(|w| !w.is_empty());
    let header = match wol.as_ref().filter(|w| !w.mac.trim().is_empty()) {
        Some(w) if !crate::mask::on() => {
            trf!("Encendido (Wake-on-LAN): {mac}", mac = w.mac.clone())
        }
        _ => tr("Encendido (Wake-on-LAN)").to_string(),
    };
    egui::CollapsingHeader::new(header)
        .id_salt("session_wol")
        .default_open(configured)
        .show(ui, |ui| {
            ui.weak(tr(
                "Con la dirección MAC del equipo, su menú del árbol ofrece «💡 Encender \
                 (Wake-on-LAN)»: manda el paquete mágico a la difusión de la red local. El \
                 equipo tiene que admitirlo y tenerlo activado en su BIOS.",
            ));
            let value = wol.get_or_insert_with(Wol::default);
            egui::Grid::new("session_wol_grid")
                .num_columns(2)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    ui.label(tr("Dirección MAC"));
                    ui.add(
                        egui::TextEdit::singleline(&mut value.mac)
                            .hint_text(tr("opcional, p. ej. 00:11:22:33:44:55"))
                            .desired_width(width),
                    );
                    ui.end_row();
                    ui.label(tr("Dirección de destino"));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut value.broadcast)
                                .hint_text(wol::DEFAULT_BROADCAST)
                                .desired_width(width - 110.0),
                        )
                        .on_hover_text(tr(
                            "Vacío: la difusión general de la red local. Solo se admiten \
                             direcciones de difusión o de la red local",
                        ));
                        ui.label(tr("Puerto"));
                        let mut port = value.port;
                        ui.add(Number::new(&mut port).range(0..=65535).speed(1))
                            .on_hover_text(trf!(
                                "0: el de fábrica ({port})",
                                port = wol::DEFAULT_PORT
                            ));
                        value.port = port;
                    });
                    ui.end_row();
                });
            if !value.mac.trim().is_empty() {
                match value.validate() {
                    Ok(()) => {
                        ui.weak(trf!(
                            "Se mandará a {target}",
                            target = crate::mask::names(&value.target())
                        ));
                    }
                    Err(e) => {
                        ui.colored_label(error_color(), e);
                    }
                }
            }
            ui.colored_label(
                warn_color(),
                tr(
                    "No hay respuesta: que el paquete salga no quiere decir que el equipo \
                    arranque.",
                ),
            );
        });
    // Vacío no se guarda: así los equipos de siempre no cambian.
    if wol.as_ref().is_some_and(|w| w.is_empty()) {
        *wol = None;
    }
}

/// Entrada «💡 Encender (Wake-on-LAN)» del menú del equipo. Sin dirección
/// MAC sale desactivada y dice por qué.
pub(super) fn menu_entry(ui: &mut egui::Ui, session: &Session, actions: &mut Vec<TreeAction>) {
    let mac = session
        .wol
        .as_ref()
        .map(|w| w.mac.trim())
        .unwrap_or_default();
    if mac.is_empty() {
        ui.add_enabled(false, egui::Button::new(tr("💡 Encender (Wake-on-LAN)")))
            .on_disabled_hover_text(tr(
                "Hace falta la dirección MAC del equipo: ponla en su ficha, en «Encendido \
                 (Wake-on-LAN)»",
            ));
        return;
    }
    if ui
        .button(tr("💡 Encender (Wake-on-LAN)"))
        .on_hover_text(tr(
            "Manda el paquete mágico a la difusión de la red local. No hay respuesta: solo se \
             puede decir que se ha enviado",
        ))
        .clicked()
    {
        actions.push(TreeAction::WakeOnLan(session.id));
        ui.close();
    }
}

impl App {
    /// «💡 Encender (Wake-on-LAN)»: manda el paquete mágico y dice si se ha
    /// mandado (nunca si el equipo se ha encendido: no hay respuesta). Si el
    /// equipo tiene dirección, se queda esperando a que conteste en el
    /// puerto de su protocolo y avisa al llegar o al rendirse.
    pub(super) fn wake_on_lan(&mut self, id: Uuid) {
        let Some(session) = self.tree.session(id).cloned() else {
            return;
        };
        let name = session.display_name();
        let Some(wol) = session.wol.clone().filter(|w| !w.mac.trim().is_empty()) else {
            self.notify(
                trf!(
                    "«{name}» no tiene dirección MAC: ponla en su ficha, en «Encendido \
                     (Wake-on-LAN)»",
                    name
                ),
                true,
            );
            return;
        };
        match wol::send(&wol) {
            Ok(target) => {
                self.notify(
                    trf!(
                        "Paquete de encendido enviado a {target} para {name} (no hay respuesta: \
                         no se sabe si arrancará)",
                        target = target.written.clone(),
                        name
                    ),
                    false,
                );
                self.wait_for_wake(&session);
            }
            Err(e) => self.notify(
                trf!(
                    "No se pudo mandar el paquete de encendido: {error}",
                    error = e
                ),
                true,
            ),
        }
    }

    /// Espera en segundo plano a que el equipo conteste en su puerto.
    fn wait_for_wake(&mut self, session: &Session) {
        let host = session.host.trim().to_string();
        let port = session.port;
        if host.is_empty() || port == 0 || !session.protocol.uses_network() {
            return;
        }
        let name = session.display_name();
        let tx = self.notice_tx.clone();
        let waker = self.waker.clone();
        self.rt.spawn(async move {
            let up = wol::wait_until_up(&host, port, PROBE_EVERY, PROBE_FOR).await;
            let message = if up {
                trf!("{name} ya contesta en el puerto {port}", name, port)
            } else {
                trf!(
                    "{name} sigue sin contestar en el puerto {port} tres minutos después del \
                     paquete de encendido",
                    name,
                    port
                )
            };
            let _ = tx.send((message, !up));
            waker();
        });
    }
}
