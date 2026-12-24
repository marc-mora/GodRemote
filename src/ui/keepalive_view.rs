//! Keepalive en la interfaz: su fila de ⚙ Ajustes → Conexión, la sección de
//! la ficha del equipo y de la carpeta, y lo que hace la aplicación con la
//! ventana oculta (minimizada, o sin pintar) para que las conexiones que se
//! caen se vuelvan a abrir igual y para que lo que va con su reloj, los avisos
//! y el bloqueo del baúl no esperen a que se vuelva a ver.

use std::time::{Duration, Instant};

use super::{App, Tab, TabKind};
use crate::i18n::tr;
use crate::keepalive::{Keepalive, MAX_INTERVAL, MAX_UNANSWERED};
use crate::trf;
use crate::ui::number::Number;

/// Las dos cifras: cada cuántos segundos y tras cuántos sin respuesta.
fn numbers_ui(ui: &mut egui::Ui, keepalive: &mut Keepalive) -> egui::Response {
    // (En dos líneas si no cabe: las fichas son más estrechas que los ajustes.)
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("Mantener viva la conexión: cada"));
        let mut changed = ui
            .add(Number::new(&mut keepalive.interval).range(0..=MAX_INTERVAL))
            .changed();
        ui.label(tr("s; darla por perdida tras"));
        changed |= ui
            .add_enabled(
                keepalive.interval > 0,
                Number::new(&mut keepalive.max).range(0..=MAX_UNANSWERED),
            )
            .changed();
        ui.label(tr("sin respuesta"));
        changed
    })
    .response
    .on_hover_text(tr(
        "Tras ese rato sin recibir nada del servidor se le manda un keepalive; cualquier cosa \
         que llegue pone la cuenta a cero. Si no contesta a tantos seguidos, la conexión se da \
         por perdida y la reconexión automática la vuelve a abrir. 0 segundos: no se manda; 0 \
         sin respuesta: se manda pero nunca se da por perdida (para servidores que no \
         contestan a los keepalives). SSH (también SFTP, saltos, túneles y panel de estado) usa \
         el keepalive del protocolo; Telnet, VNC, RDP y FTP, el de TCP del sistema",
    ))
}

/// En palabras, para cuando se hereda.
pub fn describe(keepalive: Keepalive) -> String {
    match (keepalive.interval, keepalive.max) {
        (0, _) => tr("sin keepalive").into(),
        (secs, 0) => trf!("cada {secs} s, sin darla nunca por perdida", secs),
        (secs, max) => trf!(
            "cada {secs} s; perdida tras {max} sin respuesta (unos {total} s)",
            secs,
            max,
            total = keepalive.gives_up_after().map_or(0, |d| d.as_secs())
        ),
    }
}

/// Fila de ⚙ Ajustes → Conexión.
pub fn settings_ui(ui: &mut egui::Ui, keepalive: &mut Keepalive) {
    numbers_ui(ui, keepalive);
    if !keepalive.is_enabled() {
        ui.weak(tr(
            "Sin keepalive, un cortafuegos o un router puede olvidar una conexión que pasa un \
             rato sin tráfico, y una conexión caída no se nota hasta que se escribe algo.",
        ));
    }
}

/// Sección de la ficha de un equipo: su keepalive propio o el que le toca.
/// `inherited` es el de su carpeta (con el nombre de la carpeta), si lo hay.
pub fn host_section(
    ui: &mut egui::Ui,
    own: &mut Option<Keepalive>,
    inherited: Option<&(String, Keepalive)>,
) {
    egui::CollapsingHeader::new(tr("Conexión: keepalive"))
        .id_salt("host_keepalive")
        .default_open(own.is_some())
        .show(ui, |ui| {
            let mut custom = own.is_some();
            ui.checkbox(&mut custom, tr("Keepalive propio para este equipo"));
            match (custom, own.is_some()) {
                (true, false) => {
                    *own = Some(
                        inherited
                            .map(|(_, k)| *k)
                            .unwrap_or_else(crate::keepalive::current),
                    )
                }
                (false, true) => *own = None,
                _ => {}
            }
            match own {
                Some(keepalive) => {
                    numbers_ui(ui, keepalive);
                }
                None => {
                    ui.weak(match inherited {
                        Some((folder, k)) => trf!(
                            "El de su carpeta «{folder}»: {what}",
                            folder = crate::mask::folder(folder),
                            what = describe(*k)
                        ),
                        None => trf!(
                            "El de ⚙ Ajustes: {what}",
                            what = describe(crate::keepalive::current())
                        ),
                    });
                }
            }
        });
}

/// Fila de la ficha de una carpeta: el keepalive de sus equipos.
pub fn folder_ui(ui: &mut egui::Ui, value: &mut Option<Keepalive>) {
    let mut defined = value.is_some();
    ui.checkbox(&mut defined, tr("Keepalive para estos equipos"))
        .on_hover_text(tr(
            "Lo usan los equipos de la carpeta y de sus subcarpetas que no tengan el suyo; sin \
             él, el de ⚙ Ajustes",
        ));
    match (defined, value.is_some()) {
        (true, false) => *value = Some(crate::keepalive::current()),
        (false, true) => *value = None,
        _ => {}
    }
    if let Some(keepalive) = value {
        ui.indent("folder_keepalive", |ui| {
            numbers_ui(ui, keepalive);
        });
    }
}

/// Sin pintar durante más de esto, la ventana se da por oculta.
const HIDDEN_AFTER: Duration = Duration::from_millis(1500);
/// Y entonces, aunque no pase nada, se mira todo cada tanto.
const HIDDEN_EVERY: Duration = Duration::from_secs(30);

impl App {
    /// Se llama en cada `logic` (también con la ventana oculta): pone en
    /// vigor el keepalive de los ajustes y, si la ventana lleva un rato sin
    /// pintarse (minimizada, en otro escritorio…), atiende los terminales y
    /// los exploradores de ficheros: lee lo que les llega, sube lo que se
    /// guarde de lo que se edita fuera y reintenta las conexiones caídas, que
    /// si no esperarían a que se volviera a ver la ventana.
    pub(super) fn connections_tick(&mut self, ctx: &egui::Context) {
        crate::keepalive::set(self.settings.keepalive);
        // Lo que esperaba al baúl (que se cierra desde la ventana).
        self.after_unlock_tick();
        let hidden = self.unpainted(ctx);
        let quiet = self.painted_at.elapsed();
        if hidden {
            // Cada vuelta sin pintar olvida los despertares pedidos antes: sin
            // pedir otro, no habría más hasta que llegara algo de fuera.
            let next = HIDDEN_AFTER.checked_sub(quiet).unwrap_or(HIDDEN_EVERY);
            ctx.request_repaint_after(next);
        }
        if quiet < HIDDEN_AFTER {
            return;
        }
        // (Al volver a pintar tras un rato quieta también se pasa por aquí, y
        // de lo demás se encarga `ui` en ese mismo fotograma.)
        if hidden {
            // (Primero, en qué red se está: decide por dónde se sale.)
            self.net_detect_tick(ctx);
            self.sync_connecting();
        }
        let mut secrets = vec![];
        for tab in &mut self.tabs {
            match &mut tab.kind {
                TabKind::Terminal(term) => {
                    term.poll();
                    secrets.append(&mut term.secrets_to_save);
                }
                TabKind::Sftp(view) => {
                    view.poll();
                    secrets.append(&mut view.secrets_to_save);
                }
                _ => {}
            }
        }
        if hidden {
            self.poll_tunnels(ctx, &mut secrets);
        }
        self.store_secrets(secrets);
        if hidden {
            self.unseen_tick(ctx);
        }
        self.auto_reconnect(ctx);
        self.keep_explorers_awake(ctx);
        self.connect_all_tick(ctx);
        let waiting = |tab: &Tab| tab.reconnect.as_ref().is_some_and(|r| r.next.is_some());
        if self.tabs.iter().any(waiting) {
            // Las esperas de la reconexión van por tiempo, no por eventos.
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    /// Lo que `ui` hace en cada fotograma y no puede esperar a que se vuelva
    /// a ver la ventana: bloquear el baúl (y, con él, KeePass y Bitwarden),
    /// avisar por el escritorio, y las copias programadas y los ficheros
    /// vigilados a los que les llega su hora. No pinta nada.
    fn unseen_tick(&mut self, ctx: &egui::Context) {
        // (Un equipo que acaba de traer la sincronización, para el modo
        // presentación: su nombre puede salir en un aviso.)
        crate::mask::learn_tree(&self.tree);
        self.vault_autolock(ctx);
        self.keepass_poll(ctx);
        self.bitwarden_poll(ctx);
        self.os_notices_poll(ctx, false);
        self.term_tools_poll(ctx, false);
        self.dashboard_tick(ctx);
        self.copies_tick(ctx);
        self.watch_tick(ctx);
    }

    /// Se da una vuelta sin pintar la ventana (minimizada, tapada del todo…): la
    /// hora de egui es todavía la del último fotograma.
    pub(super) fn unpainted(&self, ctx: &egui::Context) -> bool {
        self.painted_time == Some(ctx.input(|i| i.time))
    }

    /// `ui` acaba de pintar la ventana.
    pub(super) fn painted(&mut self, ctx: &egui::Context) {
        self.painted_at = Instant::now();
        self.painted_time = Some(ctx.input(|i| i.time));
    }
}
