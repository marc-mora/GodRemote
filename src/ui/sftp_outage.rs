//! Los exploradores de ficheros que pierden la conexión: cuándo toca volver a
//! intentarlo (la regla es la misma para los terminales), con qué conexión
//! vuelve cada uno y qué se dice al cerrar uno con cambios sin subir. Cómo se
//! queda la vista mientras tanto está en [`super::sftp_view`] (`outage`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::RichText;

use super::credentials_view::AfterUnlock;
use super::sftp_view::{Place, SftpView, Unsent};
use super::watch_view::{Declined, quiet_prompter};
use super::{App, Reconnect, Tab, TabKind, reconnect_delay, worth_retrying};
use crate::i18n::tr;
use crate::mask;
use crate::model::{Protocol, Session};
use crate::sftp::{SftpClient, SftpSource};
use crate::ssh::SshHandle;
use crate::terminal::ConnState;
use crate::theme::warn_color;
use crate::trf;

/// Cada cuánto se mira si ha vuelto el terminal cuya conexión se comparte.
const FOLLOW_TERMINAL: Duration = Duration::from_secs(1);
/// Cada cuánto se atiende a un explorador que vigila algo sin que haya nada
/// que pintar.
const WATCH_EVERY: Duration = Duration::from_millis(800);

/// Cómo está una conexión que se puede caer: la de un terminal o la de un
/// explorador.
pub(super) enum Line<'a> {
    Connecting,
    Up,
    Lost {
        error: Option<&'a str>,
        /// Llegó a estar lista: que no conecte a la primera no es caerse.
        was_up: bool,
    },
}

impl Reconnect {
    /// Ya no se intenta más (se ha cancelado, o repetirlo no arregla nada).
    pub(super) fn spent() -> Self {
        Self {
            attempt: u32::MAX,
            next: None,
        }
    }

    /// Cómo queda la cuenta después de pedir el intento `attempt`. Si no ha
    /// podido ni empezar (el equipo, o uno de sus saltos, ya no existe) no hay
    /// más: los siguientes darían lo mismo, y sin conexión no hay fallo que los
    /// vaya contando.
    pub(super) fn after<T, E>(attempt: u32, started: &Result<T, E>) -> Self {
        match started {
            Ok(_) => Self {
                attempt,
                next: None,
            },
            Err(_) => Self::spent(),
        }
    }
}

/// Lleva la cuenta de los reintentos de una conexión (`reconnect`), con
/// esperas crecientes, y dice si toca hacer uno ahora y cuál es.
pub(super) fn next_attempt(
    reconnect: &mut Option<Reconnect>,
    line: Line<'_>,
    enabled: bool,
    max: u32,
    ctx: &egui::Context,
) -> Option<u32> {
    let now = Instant::now();
    match line {
        Line::Connecting => {}
        Line::Up => *reconnect = None,
        Line::Lost {
            error: Some(error),
            was_up,
        } if enabled && worth_retrying(error) => match reconnect {
            // Solo se reintenta lo que llegó a estar conectado.
            None if was_up => {
                *reconnect = Some(Reconnect {
                    attempt: 0,
                    next: Some(now + reconnect_delay(0)),
                });
                // Sin actividad no habría otro fotograma.
                ctx.request_repaint_after(reconnect_delay(0));
            }
            None => {}
            Some(r) => match r.next {
                Some(at) if now >= at => return Some(r.attempt + 1),
                // La cuenta atrás de la cabecera va por segundos.
                Some(_) => ctx.request_repaint_after(Duration::from_millis(500)),
                // El intento en curso ha fallado.
                None if r.attempt >= max => {}
                None => r.next = Some(now + reconnect_delay(r.attempt)),
            },
        },
        Line::Lost { .. } => *reconnect = None,
    }
    None
}

/// La cuenta atrás hasta el siguiente intento, con el botón para dejarlo.
/// Devuelve si se ha pulsado.
pub(super) fn countdown_ui(ui: &mut egui::Ui, reconnect: &Reconnect, max: u32) -> bool {
    let Some(at) = reconnect.next else {
        ui.weak(tr("No se pudo reconectar"));
        return false;
    };
    let secs = at.saturating_duration_since(Instant::now()).as_secs() + 1;
    ui.colored_label(
        warn_color(),
        trf!(
            "Reconectando en {secs} s (intento {n} de {max})",
            secs,
            n = reconnect.attempt + 1,
            max
        ),
    );
    ui.small_button(tr("Cancelar")).clicked()
}

/// La conexión del terminal del que salió un explorador.
enum TerminalLink {
    /// Funciona: el explorador va por ella, sin volver a identificarse.
    Up(SshHandle),
    /// Está volviendo: se le espera.
    Returning,
    /// No salió de un terminal, o ese terminal ya no va a volver.
    None,
}

impl App {
    fn explorer(&mut self, index: usize) -> Option<&mut SftpView> {
        match self.tabs.get_mut(index).map(|tab| &mut tab.kind) {
            Some(TabKind::Sftp(view)) => Some(view),
            _ => None,
        }
    }

    fn terminal_link(&self, index: usize) -> TerminalLink {
        let source = self.tabs.get(index).and_then(|tab| tab.follows);
        let Some(tab) = source.and_then(|id| self.tabs.iter().find(|tab| tab.id == id)) else {
            return TerminalLink::None;
        };
        let TabKind::Terminal(term) = &tab.kind else {
            return TerminalLink::None;
        };
        let retrying = tab.reconnect.as_ref().is_some_and(|r| r.next.is_some());
        match (&term.state, &term.ssh) {
            (ConnState::Connected, Some(handle)) if !handle.is_closed() => {
                TerminalLink::Up(handle.clone())
            }
            // (Aún no se ha enterado de que se le ha caído.)
            (ConnState::Connected, Some(_)) | (ConnState::Connecting, _) => TerminalLink::Returning,
            (ConnState::Closed(_), _) if retrying || self.reconnect_waits_for_unlock(tab.id) => {
                TerminalLink::Returning
            }
            _ => TerminalLink::None,
        }
    }

    /// El equipo de un panel de un explorador.
    fn pane_session(&self, index: usize, place: Place) -> Result<Session, String> {
        let gone = || tr("Ese equipo ya no está en el árbol").to_string();
        let tab = self.tabs.get(index).ok_or_else(gone)?;
        match (&tab.kind, place) {
            (TabKind::Sftp(view), Place::Left) => {
                let id = view.left_session().ok_or_else(gone)?;
                let mut session = self.tree.resolved_session(id).ok_or_else(gone)?;
                // (Lo que la pestaña permite solo en ella, también aquí.)
                if let Some(own) = &tab.session {
                    session
                        .old_algorithms_here
                        .clone_from(&own.old_algorithms_here);
                }
                Ok(session)
            }
            _ => tab.session.clone().ok_or_else(gone),
        }
    }

    /// Reconexión automática de los exploradores: los que han perdido la
    /// conexión de la pestaña o la de su panel izquierdo, con las reglas de
    /// los terminales.
    pub(super) fn reconnect_explorers(&mut self, ctx: &egui::Context) {
        let enabled = self.settings.reconnect;
        let mut due = vec![];
        for tab in &mut self.tabs {
            let TabKind::Sftp(view) = &mut tab.kind else {
                continue;
            };
            for place in [Place::Right, Place::Left] {
                if let Some(attempt) = view.retry_due(place, enabled, ctx) {
                    due.push((tab.id, place, attempt));
                }
            }
        }
        for (tab, place, attempt) in due {
            let left = place == Place::Left;
            if self.explorer_waits_for_unlock(tab, left) {
                continue;
            }
            let Some(index) = self.tabs.iter().position(|t| t.id == tab) else {
                continue;
            };
            let link = match place {
                Place::Right => self.terminal_link(index),
                _ => TerminalLink::None,
            };
            match link {
                TerminalLink::Up(_) => {}
                TerminalLink::Returning => {
                    if let Some(view) = self.explorer(index) {
                        view.wait_for_terminal(place, FOLLOW_TERMINAL);
                    }
                    ctx.request_repaint_after(FOLLOW_TERMINAL);
                    continue;
                }
                // Con una credencial guardada y el baúl bloqueado, se espera
                // a que se desbloquee (o se decida seguir sin él).
                TerminalLink::None => {
                    let then = AfterUnlock::Explorer { tab, left, attempt };
                    if let Ok(session) = self.pane_session(index, place)
                        && self.wait_for_unlock(&session, then)
                    {
                        continue;
                    }
                }
            }
            self.retry_explorer(index, place, attempt);
        }
    }

    /// Intento `attempt` de volver a conectar un panel. Va solo, así que no
    /// pregunta nada: si hace falta la contraseña, se deja para el botón.
    pub(super) fn retry_explorer(&mut self, index: usize, place: Place, attempt: u32) {
        // (Mientras se esperaba al baúl ha podido volver con el botón.)
        if !self.explorer(index).is_some_and(|view| view.is_lost(place)) {
            return;
        }
        let retry = match self.by_itself(|app| app.reopen_pane(index, place, true)) {
            Ok(()) => Reconnect {
                attempt,
                next: None,
            },
            Err(e) => {
                self.notify(e, true);
                Reconnect::spent()
            }
        };
        if let Some(view) = self.explorer(index) {
            view.set_retry(place, Some(retry));
        }
    }

    /// Vuelve a conectar el explorador de una pestaña porque se ha pedido en
    /// su menú: con él, el otro servidor del panel izquierdo, si también está
    /// sin conexión.
    pub(super) fn restart_explorer(&mut self, index: usize) {
        let left = |view: &mut SftpView| view.is_lost(Place::Left);
        let both = self.explorer(index).is_some_and(left);
        self.restart_pane(index, Place::Right);
        if both {
            self.restart_pane(index, Place::Left);
        }
    }

    fn restart_pane(&mut self, index: usize, place: Place) {
        match self.reopen_pane(index, place, false) {
            Ok(()) => {
                if let Some(view) = self.explorer(index) {
                    view.set_retry(place, None);
                }
            }
            Err(e) => self.notify(e, true),
        }
    }

    /// Le pone a un panel una conexión nueva; el resto sigue como estaba.
    fn reopen_pane(&mut self, index: usize, place: Place, quiet: bool) -> Result<(), String> {
        let session = self.pane_session(index, place)?;
        // La del terminal solo si se cayó la de antes: si se pide reconectar
        // con ella en pie, es que no va bien, y puede ser esa misma.
        let shared = match (place, self.terminal_link(index)) {
            (Place::Right, TerminalLink::Up(handle)) => self
                .explorer(index)
                .is_some_and(|view| view.is_lost(place))
                .then_some(handle),
            _ => None,
        };
        let declined = quiet.then(|| Arc::new(Declined::default()));
        let client = self.explorer_client(&session, shared, declined.clone())?;
        if let Some(view) = self.explorer(index) {
            view.reconnect(place, client, declined);
        }
        Ok(())
    }

    /// Una conexión para un explorador: por la de un terminal (`shared`) o
    /// una propia. Con `declined`, no pregunta nada y lo anota ahí.
    pub(super) fn explorer_client(
        &self,
        session: &Session,
        shared: Option<SshHandle>,
        declined: Option<Arc<Declined>>,
    ) -> Result<SftpClient, String> {
        if session.protocol == Protocol::Ftp {
            return self.ftp_client(session);
        }
        let source = match shared {
            Some(handle) => SftpSource::Existing(handle),
            None => SftpSource::Connect(Box::new(self.endpoint_for(session)?)),
        };
        let connect = match declined {
            Some(declined) => quiet_prompter(declined, self.waker.clone()),
            None => self.asker(),
        };
        // (Lo que se haga después en la pestaña lo pide el usuario.)
        Ok(crate::sftp::spawn_asking(
            self.rt.handle(),
            source,
            connect,
            self.prompter.attended(),
        ))
    }

    /// Pestañas que han pedido volver a conectar con su botón.
    pub(super) fn serve_reconnect_requests(&mut self) {
        for index in 0..self.tabs.len() {
            let asked = self
                .explorer(index)
                .is_some_and(|view| std::mem::take(&mut view.requests.reconnect));
            if asked {
                self.restart_pane(index, Place::Right);
            }
        }
    }

    /// Hay algún explorador esperando o vigilando algo: se le atiende aunque
    /// no haya nada que pintar.
    pub(super) fn keep_explorers_awake(&self, ctx: &egui::Context) {
        let busy = |tab: &Tab| match &tab.kind {
            TabKind::Sftp(view) => view.is_retrying() || view.is_watching(),
            _ => false,
        };
        if self.tabs.iter().any(busy) {
            ctx.request_repaint_after(WATCH_EVERY);
        }
    }

    // --- Al cerrar con cambios sin subir --------------------------------------

    /// Lo que se ha guardado aquí y no ha llegado al servidor, en estas
    /// pestañas (`look`: véase [`SftpView::unsent_edits`]).
    pub(super) fn unsent_edits<'a>(
        tabs: impl IntoIterator<Item = &'a Tab>,
        look: bool,
    ) -> Vec<Unsent> {
        tabs.into_iter()
            .filter_map(|tab| match &tab.kind {
                TabKind::Sftp(view) => Some(view.unsent_edits(look)),
                _ => None,
            })
            .flatten()
            .collect()
    }

    /// Una pestaña se ha cerrado con cambios sin subir: se dice dónde quedan.
    pub(super) fn tell_unsent(&mut self, closed: &Tab) {
        let unsent = Self::unsent_edits([closed], true);
        if let Some(Unsent { name, copy }) = unsent.first() {
            self.notify(unsent_text(name, copy), true);
        }
    }
}

/// «Los cambios de «x» no se han subido: la copia se queda en …».
pub(super) fn unsent_text(name: &str, copy: &std::path::Path) -> String {
    trf!(
        "Los cambios de «{name}» no se han subido: la copia se queda en {path}",
        name,
        path = copy.display()
    )
}

/// En la pregunta antes de cerrar: los ficheros con cambios que no han llegado
/// al servidor y dónde se quedan.
pub(super) fn unsent_ui(ui: &mut egui::Ui, unsent: &[Unsent]) {
    if unsent.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.colored_label(
        warn_color(),
        match unsent.len() {
            1 => tr(
                "Hay un fichero con cambios que no se han subido al servidor. Se queda guardado \
                 en este equipo:",
            )
            .to_string(),
            n => trf!(
                "Hay {n} ficheros con cambios que no se han subido al servidor. Se quedan \
                 guardados en este equipo:",
                n
            ),
        },
    );
    egui::ScrollArea::vertical()
        .max_height(220.0)
        .show(ui, |ui| {
            for Unsent { name, copy } in unsent {
                ui.horizontal(|ui| {
                    ui.label(format!("📝 {}", mask::names(name)));
                    if ui
                        .small_button(tr("📂 Abrir la carpeta"))
                        .on_hover_text(tr("Abre la carpeta en la que está la copia"))
                        .clicked()
                        && let Some(folder) = copy.parent()
                    {
                        let _ = crate::paths::open_with_system(folder);
                    }
                });
                let path = copy.display().to_string();
                let path = RichText::new(mask::names(&path)).monospace().weak();
                ui.add(egui::Label::new(path).wrap());
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, translate};

    const LOST: &str = "Se perdió la conexión con el servidor";

    fn lost(error: &str, was_up: bool) -> Line<'_> {
        Line::Lost {
            error: Some(error),
            was_up,
        }
    }

    /// Lo que se cae se reintenta con esperas, hasta el tope; lo que no llegó
    /// a conectar o no se arregla repitiéndolo, no.
    #[test]
    fn only_what_dropped_is_retried_and_only_so_many_times() {
        let ctx = egui::Context::default();
        let due =
            |r: &mut Option<Reconnect>, line, enabled| next_attempt(r, line, enabled, 2, &ctx);
        let mut r = None;
        assert_eq!(due(&mut r, lost(LOST, false), true), None);
        assert!(r.is_none(), "no llegó a conectar");
        assert_eq!(due(&mut r, lost(LOST, true), false), None);
        assert!(r.is_none(), "los ajustes dicen que no");

        assert_eq!(due(&mut r, lost(LOST, true), true), None);
        let waiting = r.as_ref().unwrap();
        assert_eq!((waiting.attempt, waiting.next.is_some()), (0, true));
        // Todavía no toca; al cumplirse la espera, sí.
        assert_eq!(due(&mut r, lost(LOST, true), true), None);
        r.as_mut().unwrap().next = Some(Instant::now());
        assert_eq!(due(&mut r, lost(LOST, true), true), Some(1));
        // En marcha no cuenta; si falla, a esperar otra vez, y con el tope ya
        // no.
        r = Some(Reconnect {
            attempt: 1,
            next: None,
        });
        assert_eq!(due(&mut r, Line::Connecting, true), None);
        assert!(r.as_ref().unwrap().next.is_none());
        assert_eq!(due(&mut r, lost(LOST, false), true), None);
        assert!(r.as_ref().unwrap().next.is_some());
        r = Some(Reconnect {
            attempt: 2,
            next: None,
        });
        assert_eq!(due(&mut r, lost(LOST, false), true), None);
        assert!(r.as_ref().unwrap().next.is_none());
        // Cancelado: tampoco.
        r = Some(Reconnect::spent());
        assert_eq!(due(&mut r, lost(LOST, true), true), None);
        assert!(r.as_ref().unwrap().next.is_none());
        // Y al volver se olvida.
        assert_eq!(due(&mut r, Line::Up, true), None);
        assert!(r.is_none());
    }

    /// Un intento que no puede ni empezar (se ha borrado su salto) es el
    /// último: la pestaña sigue como estaba, y a los dos segundos volvería a
    /// tocar el primero.
    #[test]
    fn an_attempt_that_cannot_start_is_the_last_one() {
        let ctx = egui::Context::default();
        let mut r = Some(Reconnect {
            attempt: 0,
            next: Some(Instant::now()),
        });
        let due = |r: &mut _| next_attempt(r, lost(LOST, true), true, 6, &ctx);
        assert_eq!(due(&mut r), Some(1));
        let started: Result<(), &str> = Err("El salto ya no existe");
        r = Some(Reconnect::after(1, &started));
        for _ in 0..3 {
            assert_eq!(due(&mut r), None);
            assert!(r.as_ref().unwrap().next.is_none());
        }
        // El que sí empieza y luego falla cuenta como siempre.
        let started: Result<(), &str> = Ok(());
        r = Some(Reconnect::after(1, &started));
        assert_eq!(due(&mut r), None);
        assert!(r.as_ref().unwrap().next.is_some());
    }

    /// Lo que se guarda de cada pestaña lo entiende la versión anterior, y al
    /// revés: las carpetas son de más, y solo salen si las hay.
    #[test]
    fn saved_tabs_can_go_back_and_forth_between_versions() {
        /// Como en la 0.15, con sus mismas reglas.
        #[derive(serde::Deserialize)]
        #[allow(dead_code)]
        struct Before {
            sesion: Option<uuid::Uuid>,
            tipo: String,
            #[serde(default)]
            ruta: Option<String>,
            #[serde(default)]
            titulo: Option<String>,
            #[serde(default)]
            panel_izquierdo: Option<uuid::Uuid>,
            #[serde(default)]
            suelta: bool,
        }
        let id = uuid::Uuid::from_u128(5);
        let old = format!(r#"{{"sesion":"{id}","tipo":"sftp","panel_izquierdo":"{id}"}}"#);
        let mut tab: super::super::SavedTab = serde_json::from_str(&old).unwrap();
        assert_eq!(
            (&tab.path, &tab.local_path, &tab.left_path),
            (&None, &None, &None)
        );
        assert_eq!(serde_json::to_string(&tab).unwrap(), old);

        tab.path = Some("/srv/datos".into());
        tab.local_path = Some("~/proyecto".into());
        tab.left_path = Some("/copias".into());
        let text = serde_json::to_string(&tab).unwrap();
        let before: Before = serde_json::from_str(&text).unwrap();
        assert_eq!((before.sesion, before.tipo.as_str()), (Some(id), "sftp"));
        assert_eq!(before.panel_izquierdo, Some(id));
        assert_eq!(
            serde_json::from_str::<super::super::SavedTab>(&text).unwrap(),
            tab
        );
    }

    /// Las palabras con las que se explica que falta algo que preguntar son de
    /// las que no se reintentan solas, en los dos idiomas.
    #[test]
    fn what_needs_the_user_is_not_retried() {
        let ctx = egui::Context::default();
        for error in [
            "Hace falta escribir la contraseña o el código: pulsa «Reconectar»",
            "La clave del servidor no es la que se conoce: pulsa «Reconectar» para verla y decidir",
        ] {
            let english = translate(Lang::En, error);
            assert_ne!(english, error);
            for text in [error, english] {
                let mut r = Some(Reconnect {
                    attempt: 1,
                    next: None,
                });
                assert_eq!(next_attempt(&mut r, lost(text, true), true, 6, &ctx), None);
                assert!(r.is_none(), "{text}");
            }
        }
        assert!(worth_retrying(LOST) && worth_retrying(translate(Lang::En, LOST)));
    }
}
