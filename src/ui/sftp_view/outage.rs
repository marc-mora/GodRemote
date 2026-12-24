//! Quedarse sin conexión y volver sin perder el sitio.
//!
//! Con la conexión caída, su panel se queda como estaba, en gris, con una
//! franja que lo dice y el botón para volver a conectar. Al volver solo cambia
//! la conexión: las carpetas, el orden, la selección y los ficheros que se
//! editan fuera (véase [`super::edited`]) siguen donde estaban. Cuándo se
//! reintenta, y con qué conexión, lo decide la aplicación
//! (`crate::ui::sftp_outage`).
//!
//! También está aquí volver a las carpetas de la última vez al reabrir la
//! pestaña: por el camino es lo mismo.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use egui::RichText;

use super::panes::{Place, RemotePane};
use super::sudo::Sudo;
use super::{
    Dialog, LocalEntry, Notice, SftpState, SftpView, TransferKind, TransferRow, TransferState,
    read_local,
};
use crate::i18n::tr;
use crate::sftp::SftpClient;
use crate::theme::warn_color;
use crate::trf;
use crate::ui::sftp_outage::{Line, countdown_ui, next_attempt};
use crate::ui::watch_view::Declined;
use crate::ui::{Reconnect, diagnostics_view, status_dot};

/// Una carpeta de este equipo a la que se quiere volver. Se lee aparte: si es
/// de una unidad de red que no contesta, la ventana no debe pararse.
pub(super) struct LocalReturn {
    wanted: PathBuf,
    /// Como estaba escrita: hasta llegar a ella, se sigue recordando así.
    kept: String,
    found: std::sync::mpsc::Receiver<LocalFound>,
}

/// Lo que se ha encontrado: la carpeta (o la más cercana que exista) con su
/// contenido y, si no es la que se pedía, por qué.
struct LocalFound {
    folder: Option<(PathBuf, Vec<LocalEntry>)>,
    why: Option<String>,
}

impl RemotePane {
    /// Ya se ha visto alguna carpeta: merece la pena seguir enseñándola.
    pub(super) fn known(&self) -> bool {
        !self.path.is_empty()
    }

    /// Lo que un intento automático ha dejado sin contestar, que es por lo que
    /// no ha conectado. (Con estas palabras no se vuelve a intentar solo:
    /// véase [`crate::ssh::worth_retrying`].)
    fn unanswered(&self) -> Option<String> {
        let declined = self.declined.as_ref()?;
        if declined.host_key.load(Ordering::Relaxed) {
            return Some(
                tr(
                    "La clave del servidor no es la que se conoce: pulsa «Reconectar» para verla y \
                    decidir",
                )
                .to_string(),
            );
        }
        declined.secret.load(Ordering::Relaxed).then(|| {
            tr("Hace falta escribir la contraseña o el código: pulsa «Reconectar»").to_string()
        })
    }
}

/// Cómo se explica que la carpeta que se quería ya no es la que se enseña.
fn moved_text(wanted: &str, shown: &str, error: &str) -> String {
    trf!(
        "Ya no se puede abrir {wanted} ({error}): se enseña {shown}, la más cercana.",
        wanted,
        error,
        shown
    )
}

fn no_sudo_text() -> &'static str {
    tr("Al volver a conectar, el modo sudo se queda apagado: enciéndelo otra vez si lo necesitas.")
}

impl SftpView {
    pub(super) fn place_state(&self, place: Place) -> Option<&SftpState> {
        match place {
            Place::Right => Some(&self.state),
            Place::Left => self.left.as_ref().map(|left| &left.state),
            Place::Local => None,
        }
    }

    pub(super) fn set_state(&mut self, place: Place, state: SftpState) {
        match place {
            Place::Right => self.state = state,
            Place::Left => {
                if let Some(left) = &mut self.left {
                    left.state = state;
                }
            }
            Place::Local => {}
        }
    }

    /// La tarea de una conexión ha terminado: se ha caído, o no ha llegado a
    /// conectar.
    pub(super) fn closed(&mut self, place: Place, error: Option<String>) {
        self.connection_lost(place);
        let unanswered = self.pane(place).and_then(RemotePane::unanswered);
        self.set_state(place, SftpState::Closed(unanswered.or(error)));
    }

    /// Lo que estaba en marcha con la conexión de un panel se queda a medias:
    /// nadie va a decir ya cómo ha acabado.
    fn connection_lost(&mut self, place: Place) {
        let why = tr("Se perdió la conexión con el servidor");
        let mut cut = HashSet::new();
        let mut downloads = false;
        for t in &mut self.transfers {
            if t.runner == place && matches!(t.state, TransferState::Running) {
                t.state = TransferState::Failed(why.to_string());
                downloads |= matches!(t.kind, TransferKind::Download | TransferKind::Sync);
                cut.insert(t.id);
            }
        }
        // (Ni sus preguntas tienen ya a quién contestar.)
        self.conflicts.retain(|c| !cut.contains(&c.id));
        let running: HashSet<u64> = self
            .transfers
            .iter()
            .filter(|t| matches!(t.state, TransferState::Running))
            .map(|t| t.batch)
            .collect();
        self.batches.retain(|batch, _| running.contains(batch));
        if downloads {
            self.refresh_local();
        }
        if place == Place::Right {
            if let Some(Dialog::Sync(sync)) = &mut self.dialog
                && sync.scan.is_none()
                && sync.error.is_none()
            {
                sync.error = Some(why.to_string());
            }
            if let Some(compare) = &mut self.compare {
                compare.interrupted(&cut, why);
            }
            self.edits_interrupted();
        }
        let connected = self.place_ready(place);
        let Some(pane) = self.pane_mut(place) else {
            return;
        };
        pane.loading = false;
        pane.edit = pane.path.clone();
        pane.plain_warning = None;
        if connected {
            pane.sudo_lost = pane.sudo == Sudo::On;
        }
        pane.sudo = Sudo::Off;
    }

    /// Otra conexión para el mismo panel; todo lo demás sigue como estaba.
    /// `declined` recoge lo que el intento habría preguntado, si va solo.
    pub(in crate::ui) fn reconnect(
        &mut self,
        place: Place,
        client: SftpClient,
        declined: Option<Arc<Declined>>,
    ) {
        self.connection_lost(place);
        self.set_state(place, SftpState::Connecting(tr("Conectando…").into()));
        if let Some(pane) = self.pane_mut(place) {
            pane.client = client;
            pane.was_ready = false;
            pane.declined = declined;
        }
    }

    /// Una conexión está lista: si es la de antes, que vuelve, lo que no ha
    /// vuelto con ella se dice.
    pub(super) fn connected(&mut self, place: Place, home: String) {
        self.set_state(place, SftpState::Ready);
        let Some(pane) = self.pane_mut(place) else {
            return;
        };
        pane.ready(home);
        if pane.sudo_lost {
            // (Lo que se abrió como root pedirá permiso por esta, al guardarlo.)
            pane.root.renew(&pane.client);
            self.message = Some(Notice::new(no_sudo_text().to_string(), false));
        }
    }

    /// La carpeta a la que se volvía ya no se puede abrir y se enseña otra.
    pub(super) fn moved(&mut self, place: Place, wanted: &str, shown: &str, error: &str) {
        let mut text = moved_text(wanted, shown, error);
        // (Puede ser justo por eso: se veía con sudo.)
        if self.pane(place).is_some_and(|pane| pane.sudo_lost) {
            text = format!("{text} {}", no_sudo_text());
        }
        self.message = Some(Notice::new(text, true));
    }

    /// Lo que se iba a hacer necesita al servidor y no hay conexión.
    pub(super) fn offline_notice(&mut self) {
        self.message = Some(Notice::new(
            tr("No hay conexión con el servidor: inténtalo otra vez cuando vuelva").to_string(),
            true,
        ));
    }

    /// Toca intentar volver a conectar ese panel, y por qué intento va: lo
    /// mismo que con un terminal.
    pub(in crate::ui) fn retry_due(
        &mut self,
        place: Place,
        enabled: bool,
        ctx: &egui::Context,
    ) -> Option<u32> {
        let max = self.max_attempts;
        let (state, pane) = match place {
            Place::Right => (&self.state, &mut self.remote),
            Place::Left => {
                let left = self.left.as_deref_mut()?;
                (&left.state, &mut left.pane)
            }
            Place::Local => return None,
        };
        let line = match state {
            SftpState::Connecting(_) => Line::Connecting,
            SftpState::Ready => Line::Up,
            SftpState::Closed(error) => Line::Lost {
                error: error.as_deref(),
                was_up: pane.was_ready,
            },
        };
        // (En FTP no se sabe si se ha caído hasta que se usa, y entonces ya se
        // abre otra: lo que llega aquí cerrado es que no ha podido.)
        let enabled = enabled && pane.features.ssh;
        let due = next_attempt(&mut pane.reconnect, line, enabled, max, ctx);
        if due.is_some() {
            pane.after_terminal = false;
        }
        due
    }

    /// Cómo va la reconexión automática de un panel.
    pub(in crate::ui) fn set_retry(&mut self, place: Place, retry: Option<Reconnect>) {
        if let Some(pane) = self.pane_mut(place) {
            pane.reconnect = retry;
        }
    }

    /// El terminal del que salió está volviendo: se deja el intento que tocaba
    /// para un poco después, sin contarlo.
    pub(in crate::ui) fn wait_for_terminal(&mut self, place: Place, wait: Duration) {
        let Some(pane) = self.pane_mut(place) else {
            return;
        };
        if let Some(retry) = &mut pane.reconnect {
            retry.next = Some(Instant::now() + wait);
            pane.after_terminal = true;
        }
    }

    /// Algún panel está esperando para volver a conectar.
    pub(in crate::ui) fn is_retrying(&self) -> bool {
        [Place::Right, Place::Left].into_iter().any(|place| {
            self.pane(place)
                .is_some_and(|pane| pane.reconnect.as_ref().is_some_and(|r| r.next.is_some()))
        })
    }

    /// Ese panel está sin conexión: se ha caído, o no ha llegado a tenerla.
    pub(in crate::ui) fn is_lost(&self, place: Place) -> bool {
        matches!(self.place_state(place), Some(SftpState::Closed(_)))
    }

    /// La conexión de la pestaña estaba lista y se ha caído.
    pub(in crate::ui) fn has_dropped(&self) -> bool {
        self.remote.was_ready && matches!(self.state, SftpState::Closed(Some(_)))
    }

    /// Hay que seguir mirando aunque no pase nada en la pantalla: si se ha
    /// guardado algo de lo que se edita fuera, si ha contestado una unidad de
    /// red…
    pub(in crate::ui) fn is_watching(&self) -> bool {
        !self.edited.is_empty() || self.local_return.is_some()
    }

    // --- Volver a las carpetas de la última vez ------------------------------

    /// Vuelve a las carpetas de la última vez en cuanto se pueda (la de un
    /// servidor, al conectar) o, si ya no están, a la más cercana que exista.
    pub(in crate::ui) fn return_to(&mut self, place: Place, written: &str) {
        if written.trim().is_empty() {
            return;
        }
        if let Some(pane) = self.pane_mut(place) {
            pane.back_to = Some(written.to_string());
            return;
        }
        let wanted = crate::paths::expand_tilde(written);
        // (La de otro sistema, en un espacio de trabajo sincronizado, no dice
        // nada aquí.)
        if place != Place::Local || !wanted.is_absolute() || wanted == self.local_path {
            return;
        }
        let (send, found) = std::sync::mpsc::channel();
        let dir = wanted.clone();
        std::thread::spawn(move || {
            let _ = send.send(nearest_local(&dir));
        });
        self.local_return = Some(LocalReturn {
            wanted,
            kept: written.to_string(),
            found,
        });
    }

    /// Ha contestado el disco con la carpeta a la que se volvía.
    pub(super) fn poll_local_return(&mut self) {
        let Some(waiting) = &self.local_return else {
            return;
        };
        let Ok(found) = waiting.found.try_recv() else {
            return;
        };
        let wanted = waiting.wanted.display().to_string();
        self.local_return = None;
        if let Some((folder, entries)) = found.folder {
            self.show_local(folder, entries);
        }
        if let Some(why) = found.why {
            let shown = self.local_path.display().to_string();
            self.message = Some(Notice::new(moved_text(&wanted, &shown, &why), true));
        }
    }

    /// La carpeta de un panel que hay que recordar para volver a ella: la que
    /// se ve o, si aún no se ha llegado, aquella a la que se iba.
    pub(in crate::ui) fn folder_to_keep(&self, place: Place) -> Option<String> {
        if place != Place::Local {
            let pane = self.pane(place)?;
            let folder = pane.back_to.as_deref().unwrap_or(&pane.path);
            return (!folder.is_empty()).then(|| folder.to_string());
        }
        match &self.local_return {
            Some(waiting) => Some(waiting.kept.clone()),
            None => self.local_kept.clone(),
        }
    }

    // --- En la pantalla ------------------------------------------------------

    /// La pestaña antes de haber visto nada del servidor: conectando, o sin
    /// haber podido.
    pub(super) fn first_connection_ui(&mut self, ui: &mut egui::Ui) {
        let error = match &self.state {
            SftpState::Ready => return,
            SftpState::Connecting(msg) => {
                ui.centered_and_justified(|ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(crate::mask::message(msg));
                    });
                });
                self.plain_warning_ui(ui.ctx(), Place::Right);
                return;
            }
            SftpState::Closed(error) => error.clone(),
        };
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            match &error {
                Some(e) => {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        trf!("Conexión cerrada: {error}", error = crate::mask::message(e)),
                    );
                }
                None if self.remote.features.ssh => {
                    ui.label(tr("Conexión SFTP cerrada."));
                }
                None => {
                    ui.label(tr("Conexión FTP cerrada."));
                }
            }
            // (Sin equipo detrás no hay a dónde volver a conectar.)
            if self.right_session.is_none() {
                return;
            }
            ui.add_space(8.0);
            if ui.button(tr("⟳ Reconectar")).clicked() {
                self.requests.reconnect = true;
            }
            if let Some(error) = error
                && diagnostics_view::diagnose_button(ui)
            {
                self.requests.diagnose = Some(error);
            }
        });
    }

    /// La franja de un panel que se ha quedado sin conexión: qué ha pasado,
    /// cuándo se vuelve a intentar y el botón para hacerlo ya.
    pub(super) fn outage_ui(&mut self, ui: &mut egui::Ui, place: Place) {
        let max = self.max_attempts;
        let right = place == Place::Right;
        let (Some(state), Some(pane)) = (self.place_state(place), self.pane(place)) else {
            return;
        };
        let mut again = false;
        let mut give_up = false;
        let mut leave = false;
        let mut diagnose = None;
        ui.horizontal_wrapped(|ui| match state {
            SftpState::Ready => {}
            SftpState::Connecting(status) => {
                ui.spinner();
                ui.label(tr("Reconectando…"));
                if status != tr("Conectando…") {
                    ui.weak(crate::mask::message(status));
                }
            }
            SftpState::Closed(error) => {
                let color = ui.visuals().error_fg_color;
                status_dot(ui, color);
                ui.colored_label(color, tr("Desconectado"));
                if let Some(retry) = &pane.reconnect {
                    give_up = if pane.after_terminal && retry.next.is_some() {
                        // (Quien lleva la cuenta es él.)
                        ui.colored_label(warn_color(), tr("Esperando a que vuelva su terminal"));
                        ui.small_button(tr("Cancelar")).clicked()
                    } else {
                        countdown_ui(ui, retry, max)
                    };
                }
                again = ui.button(tr("⟳ Reconectar")).clicked();
                if !right {
                    let text = format!("🖥 {}", tr("Volver a este equipo"));
                    leave = ui.button(text).clicked();
                }
                if let Some(error) = error {
                    if right && diagnostics_view::diagnose_button(ui) {
                        diagnose = Some(error.clone());
                    }
                    let error = crate::mask::message(error);
                    ui.label(RichText::new(error).color(color));
                }
            }
        });
        if give_up {
            self.set_retry(place, Some(Reconnect::spent()));
        }
        if again {
            match self.left_session() {
                Some(id) if !right => self.requests.open_left = Some(id),
                _ => self.requests.reconnect = true,
            }
        }
        if diagnose.is_some() {
            self.requests.diagnose = diagnose;
        }
        if leave {
            self.close_left();
        }
    }

    /// El diálogo abierto necesita una conexión que no hay: se guarda para
    /// cuando vuelva.
    pub(super) fn dialog_waits(&self) -> bool {
        self.dialog
            .as_ref()
            .and_then(Dialog::place)
            .is_some_and(|place| !self.place_ready(place))
    }

    /// Repite las transferencias que fallaron (las que cortó la caída, por
    /// ejemplo). Preguntan como la primera vez: lo que se quedó a medias en
    /// el destino se puede reanudar.
    pub(super) fn repeat_transfers(&mut self, ids: &[u64]) {
        if self.state != SftpState::Ready {
            return self.offline_notice();
        }
        let (mut uploads, mut downloads) = (vec![], vec![]);
        self.transfers.retain(|t| {
            let Some((local, remote)) = t.repeatable().filter(|_| ids.contains(&t.id)) else {
                return true;
            };
            let item = (local.clone(), remote.clone(), t.label.clone());
            match t.kind {
                TransferKind::Upload => uploads.push(item),
                _ => downloads.push(item),
            }
            false
        });
        self.start_transfers(true, uploads);
        self.start_transfers(false, downloads);
    }
}

impl TransferRow {
    /// Qué volver a pedir para repetirla, si falló y es de un solo elemento
    /// (una sincronización o una copia entre servidores se vuelven a
    /// preparar en su sitio).
    pub(super) fn repeatable(&self) -> Option<&(PathBuf, String)> {
        self.item
            .as_ref()
            .filter(|_| matches!(self.state, TransferState::Failed(_)))
    }
}

/// Lee una carpeta de este equipo o, si no se puede, la más cercana de las que
/// la contienen (sin llegar a la raíz: para eso, mejor la personal).
fn nearest_local(wanted: &Path) -> LocalFound {
    let mut why = None;
    for dir in wanted.ancestors() {
        if dir != wanted && dir.parent().is_none() {
            break;
        }
        match read_local(dir) {
            Ok(entries) => {
                return LocalFound {
                    folder: Some((dir.to_path_buf(), entries)),
                    why,
                };
            }
            Err(e) => why = why.or(Some(e.to_string())),
        }
    }
    LocalFound { folder: None, why }
}

/// Cómo se recuerda una carpeta de este equipo: con `~` si está dentro de la
/// personal (así vale en otro equipo, donde el usuario puede llamarse de otra
/// forma) y, si es la personal, de ninguna: por ella se empieza siempre.
pub(super) fn kept_local(folder: &Path, home: &Path) -> Option<String> {
    // (La que se ve puede ser la de verdad: sin los enlaces que haya por medio
    // y, en Windows, con `\\?\` delante.)
    let real = home.canonicalize();
    let rest = folder.strip_prefix(home).ok().or_else(|| {
        let real = real.as_deref().ok()?;
        folder.strip_prefix(real).ok()
    });
    let Some(rest) = rest else {
        return Some(folder.display().to_string());
    };
    let kept = rest.components().fold("~".to_string(), |all, part| {
        format!("{all}/{}", part.as_os_str().to_string_lossy())
    });
    (kept != "~").then_some(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_folder_gives_way_to_the_nearest_one_but_never_to_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let there = dir.path().join("hay");
        std::fs::create_dir(&there).unwrap();
        std::fs::write(there.join("nota.txt"), "x").unwrap();
        let shown = |found: &LocalFound| found.folder.as_ref().map(|(path, _)| path.clone());

        let found = nearest_local(&there);
        assert_eq!(shown(&found), Some(there.clone()));
        assert!(found.why.is_none() && found.folder.unwrap().1.len() == 1);
        // (Un fichero tampoco es una carpeta que enseñar.)
        for gone in ["no/hay", "nota.txt"] {
            let found = nearest_local(&there.join(gone));
            assert_eq!(shown(&found), Some(there.clone()), "{gone}");
            assert!(found.why.is_some());
        }
        let root = there.ancestors().last().unwrap();
        let found = nearest_local(&root.join("esto-no-existe").join("ni-esto"));
        assert!(found.folder.is_none() && found.why.is_some());
        // Si es la raíz lo que se veía, esa sí.
        assert_eq!(shown(&nearest_local(root)), Some(root.to_path_buf()));
    }

    #[test]
    fn folders_of_the_home_are_kept_with_a_tilde() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("ana");
        std::fs::create_dir(&home).unwrap();
        let web = |home: &Path| home.join("proyecto").join("web");
        // La que se ve al ir a ella es la de verdad: sin los enlaces que haya
        // por medio y, en Windows, escrita de otra forma.
        let link = dir.path().join("enlace");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&home, &link).unwrap();
        #[cfg(not(unix))]
        std::fs::create_dir(&link).unwrap();
        for home in [&home, &link] {
            for folder in [home, &home.canonicalize().unwrap()] {
                let kept = kept_local(&web(folder), home);
                assert_eq!(kept.as_deref(), Some("~/proyecto/web"));
                assert_eq!(kept_local(folder, home), None);
            }
        }
        // (La de otro que empieza igual no es la suya.)
        let other = dir.path().join("anabel");
        assert_eq!(kept_local(&other, &home), Some(other.display().to_string()));
        // Y se entiende al volver.
        let back = crate::paths::expand_tilde("~/proyecto/web");
        assert_eq!(back, web(&crate::paths::home_dir()));
    }
}
