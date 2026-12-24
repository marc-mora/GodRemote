//! Enganche de los avisos del sistema operativo con la aplicación (véase
//! [`crate::system_notice`]): su parte de los ajustes, lo que se mira en
//! cada fotograma (conexiones perdidas y transferencias terminadas) y qué
//! se hace cuando el usuario pulsa un aviso.

use std::collections::HashSet;

use super::sftp_view::SftpState;
use super::{App, TabKind};
use crate::dashboard::AlertEvent;
use crate::i18n::tr;
use crate::system_notice::{self, Event};
use crate::terminal::ConnState;
use crate::theme::Settings;
use crate::trf;

/// Lo que hay que recordar entre fotogramas para no repetirse.
#[derive(Default)]
pub(super) struct NoticesUi {
    /// Pestañas de las que ya se ha avisado que perdieron la conexión.
    lost: HashSet<u64>,
    /// Pestañas del explorador que tenían transferencias en marcha.
    transferring: HashSet<u64>,
}

impl App {
    /// En cada fotograma: pasarle al avisador los ajustes y el foco, mirar
    /// lo que solo se ve desde aquí y recoger el aviso que se haya pulsado.
    /// Con la ventana sin pintar (`shown` es falso) el foco que se sabe es el
    /// del último fotograma, y ya no vale.
    pub(super) fn os_notices_poll(&mut self, ctx: &egui::Context, shown: bool) {
        let focused = shown && ctx.input(|i| i.focused);
        system_notice::configure(&self.settings.system_notices, focused);
        self.watch_tabs();
        let Some(activation) = system_notice::take_activation() else {
            return;
        };
        // Se ha pulsado un aviso: GodRemote al frente y, si se sabe de qué
        // pestaña era, a esa pestaña. Si va suelta basta con su ventana, que la
        // principal taparía; pero con todo minimizado hay que empezar por esta,
        // porque las sueltas se traen al pintarla.
        let index = activation
            .tab
            .and_then(|id| self.tabs.iter().position(|tab| tab.id == id));
        let loose = index.is_some_and(|index| self.detach.has(self.tabs[index].id));
        if !(shown && loose) {
            super::bring_to_front(ctx);
        }
        if let Some(index) = index {
            self.show_tab(index);
        }
    }

    /// Conexiones perdidas y transferencias terminadas: aquí se ven los
    /// cambios de estado de todas las pestañas, también las de atrás.
    fn watch_tabs(&mut self) {
        let notices = &mut self.os_notices;
        let live: HashSet<u64> = self.tabs.iter().map(|tab| tab.id).collect();
        for tab in &self.tabs {
            match &tab.kind {
                TabKind::Terminal(term) => match &term.state {
                    ConnState::Connected => {
                        notices.lost.remove(&tab.id);
                    }
                    // Solo lo que llegó a estar conectado: que no conecte a
                    // la primera no es haber perdido nada.
                    ConnState::Closed(Some(_))
                        if term.was_connected && notices.lost.insert(tab.id) =>
                    {
                        system_notice::post(
                            Event::Disconnected,
                            &tab.title,
                            tr("Se ha perdido la conexión"),
                            Some(tab.id),
                        );
                    }
                    _ => {}
                },
                TabKind::Sftp(view) => {
                    if view.is_transferring() {
                        notices.transferring.insert(tab.id);
                    }
                    if view.state == SftpState::Ready {
                        notices.lost.remove(&tab.id);
                    } else if view.has_dropped() && notices.lost.insert(tab.id) {
                        // Las copias que se han cortado no han terminado.
                        notices.transferring.remove(&tab.id);
                        // (El que va por la conexión de un terminal no lo
                        // repite: ya lo dice el terminal.)
                        if !tab.follows.is_some_and(|id| live.contains(&id)) {
                            system_notice::post(
                                Event::Disconnected,
                                &tab.title,
                                tr("Se ha perdido la conexión"),
                                Some(tab.id),
                            );
                        }
                    }
                    if !view.is_transferring() && notices.transferring.remove(&tab.id) {
                        system_notice::post(
                            Event::TransferDone,
                            &tab.title,
                            tr("Han terminado las transferencias de ficheros"),
                            Some(tab.id),
                        );
                    }
                }
                _ => {}
            }
        }
        // Las pestañas cerradas no se recuerdan.
        notices.lost.retain(|id| live.contains(id));
        notices.transferring.retain(|id| live.contains(id));
    }
}

/// Aviso del sistema por las alertas del panel de estado. Va solo el
/// equipo y de qué es la alerta: el detalle puede traer una línea de la
/// salida de la comprobación, y eso no sale de GodRemote.
pub(super) fn alerts_notice(news: &[AlertEvent]) {
    let raised: Vec<&AlertEvent> = news.iter().filter(|event| event.raised).collect();
    let body = match raised[..] {
        [] => return,
        [one] => trf!(
            "Alerta en {equipo}: {que}",
            equipo = one.name,
            que = one.what()
        ),
        _ => trf!("{n} alertas nuevas", n = raised.len()),
    };
    system_notice::post(Event::CheckFailed, tr("Panel de estado"), &body, None);
}

/// Su apartado de ⚙ Ajustes ➡ General.
pub(super) fn settings_section(ui: &mut egui::Ui, settings: &mut Settings) {
    let notices = &mut settings.system_notices;
    ui.strong(tr("Avisos del sistema operativo"));
    ui.checkbox(
        &mut notices.enabled,
        tr("Avisar también fuera de la ventana, con el escritorio"),
    )
    .on_hover_text(tr(
        "Una notificación del sistema cuando pasa algo que merece contarse, para enterarte con \
         GodRemote minimizado o detrás de otra ventana",
    ));
    ui.add_enabled_ui(notices.enabled, |ui| {
        ui.indent("system_notices", |ui| {
            ui.checkbox(
                &mut notices.only_unfocused,
                tr("Solo cuando la ventana de GodRemote no está delante"),
            )
            .on_hover_text(tr(
                "Mientras estás delante ya lo cuenta la barra de estado: así no se avisa dos veces",
            ));
            ui.label(tr("Avisar de:"));
            for event in Event::ALL {
                ui.checkbox(notices.wants_mut(event), tr(event.label()));
            }
            if ui
                .button(tr("🔔 Probar el aviso"))
                .on_hover_text(tr(
                    "Enseña un aviso de ejemplo, para ver cómo lo pinta este escritorio",
                ))
                .clicked()
            {
                system_notice::test(
                    system_notice::APP_NAME,
                    tr("Así se ven los avisos del sistema operativo."),
                );
            }
        });
    });
    ui.weak(tr(
        "El aviso lleva el nombre de la pestaña y qué ha pasado, y nada más: nunca contraseñas, \
         órdenes ni lo que muestra el terminal. El escritorio puede guardarlo en su historial.",
    ));
    if !system_notice::available() {
        ui.colored_label(
            crate::theme::warn_color(),
            tr(
                "Este equipo no tiene con qué enseñarlos: hace falta un escritorio que muestre \
                avisos (en Linux, el programa «notify-send» o «gdbus» y una sesión de \
                escritorio).",
            ),
        );
    }
}
