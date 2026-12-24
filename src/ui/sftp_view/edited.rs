//! Los ficheros del servidor que se editan con un programa de este equipo
//! («📝 Editar»): se bajan a una carpeta de trabajo, se abren y se suben cada
//! vez que se guardan. Quien baja y sube es la tarea de la conexión
//! ([`crate::sftp::edit`]); aquí se vigila la copia y se pregunta.
//!
//! Hay dos cosas que no pasan sin que lo diga el usuario: pisar en el servidor
//! algo que ha cambiado mientras se editaba, y perder lo que se ha guardado
//! aquí. Con la conexión caída la copia se sigue vigilando, y lo guardado
//! entretanto se sube al volver.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use egui::RichText;

use super::sudo::Sudo;
use super::{FileRef, Notice, SftpState, SftpView};
use crate::i18n::tr;
use crate::sftp::edit::{Failure, Saved, Stamp};
use crate::sftp::{SftpCmd, join_remote};
use crate::trf;
use crate::ui::modal;
use crate::ui::util::{format_size, format_time};

/// Cada cuánto se mira si se ha guardado algo.
pub(super) const CHECK_EVERY: Duration = Duration::from_millis(700);
/// Cuánto se espera para repetir lo que ha cortado la red sin que la conexión
/// se haya dado por caída (en FTP nadie se entera).
const TRY_AGAIN: Duration = Duration::from_secs(15);

/// Fecha y tamaño de la copia de este equipo: al guardar, cambian.
type LocalStamp = (SystemTime, u64);

fn file_stamp(path: &Path) -> Option<LocalStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Lo que se le ha pedido a la conexión para un fichero.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Job {
    None,
    Fetch(u64),
    /// Subir la copia, que en ese momento era esa.
    Save(u64, LocalStamp),
}

/// El fichero del servidor ya no es el que se bajó.
struct Clash {
    /// Cómo está ahora; `None` si ya no está.
    there: Option<Stamp>,
    /// La pregunta está a la vista (si no, se ha dejado para luego).
    asking: bool,
    /// Se ha copiado algo desde «Comparar»: puede que ya sean iguales.
    look_again: bool,
}

/// Un fichero del servidor que se está editando aquí.
pub(super) struct Edited {
    name: String,
    remote: String,
    pub(super) local: PathBuf,
    /// Cómo estaba la copia la última vez que se miró.
    seen: Cell<Option<LocalStamp>>,
    /// Se abrió con el modo sudo: sin él no se podrá subir.
    root: bool,
    job: Job,
    /// Cómo eran la copia y el del servidor la última vez que tenían lo
    /// mismo. `None`: aún no se ha bajado.
    same: Option<(LocalStamp, Stamp)>,
    /// Una subida se cortó: en el servidor puede haber solo un trozo.
    half: bool,
    /// Lo que el servidor no ha querido: no se repite hasta que se guarde
    /// otra vez.
    refused: Option<LocalStamp>,
    /// Cuándo repetir lo que ha cortado la red.
    again: Option<Instant>,
    clash: Option<Clash>,
    status: String,
    failed: bool,
}

/// Lo que se decide sobre un fichero que ha cambiado en los dos lados.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Decision {
    /// Subir la copia de aquí, esté como esté el del servidor.
    Mine,
    /// Sustituir la copia de aquí por el del servidor.
    Theirs,
    Compare,
    Later,
}

/// Un fichero que se cierra con cambios que no han llegado al servidor.
#[derive(Debug, Clone, PartialEq)]
pub struct Unsent {
    pub name: String,
    /// La copia de este equipo, que se queda donde está.
    pub copy: PathBuf,
}

impl Edited {
    fn say(&mut self, status: String, failed: bool) {
        self.status = status;
        self.failed = failed;
    }

    /// Mira en el disco cómo está la copia. (Lo que se pinta sale de lo que se
    /// vio la última vez: el disco no se lee en cada fotograma.)
    fn look(&self) -> Option<LocalStamp> {
        self.seen.set(file_stamp(&self.local));
        self.seen.get()
    }

    /// Lo que hay guardado en la copia, según se vio, y el servidor no tiene.
    fn unsent(&self) -> Option<LocalStamp> {
        let (here, _) = self.same.as_ref()?;
        self.seen.get().filter(|now| now != here)
    }
}

impl SftpView {
    /// Descarga un fichero remoto a una carpeta de trabajo para abrirlo con
    /// el editor de este equipo.
    pub(super) fn edit_remote(&mut self, name: &str) {
        if self.state != SftpState::Ready {
            return self.offline_notice();
        }
        let remote = join_remote(&self.remote.path, name);
        if let Some(index) = self.edited.iter().position(|e| e.remote == remote) {
            let edited = &mut self.edited[index];
            match (edited.job, &edited.same) {
                (Job::Fetch(_), _) => {}
                // Ya está abierto: se vuelve a mostrar en el editor.
                (_, Some(_)) => {
                    let _ = crate::paths::open_in_editor(&self.editor, &edited.local);
                }
                // No se pudo descargar: otra vez.
                (_, None) => self.fetch_edited(index),
            }
            return;
        }
        // Una carpeta por fichero: conserva su nombre (y su extensión) sin
        // chocar con otros que se llamen igual.
        let dir = crate::paths::edit_dir().join(uuid::Uuid::new_v4().to_string());
        self.edited.push(Edited {
            name: name.to_string(),
            local: dir.join(crate::paths::local_name(name)),
            remote,
            seen: Cell::default(),
            root: self.remote.sudo == Sudo::On,
            job: Job::None,
            same: None,
            half: false,
            refused: None,
            again: None,
            clash: None,
            status: String::new(),
            failed: false,
        });
        self.fetch_edited(self.edited.len() - 1);
    }

    fn fetch_edited(&mut self, index: usize) {
        let id = self.new_id();
        let edited = &mut self.edited[index];
        edited.job = Job::Fetch(id);
        edited.again = None;
        edited.say(tr("Descargando…").into(), false);
        let _ = self.remote.client.cmd.send(SftpCmd::EditFetch {
            id,
            remote: edited.remote.clone(),
            local: edited.local.clone(),
        });
    }

    /// Sube la copia. `expected` es cómo tiene que seguir el del servidor
    /// (`None`: da igual, se ha decidido pisarlo).
    fn save_edited(&mut self, index: usize, stamp: LocalStamp, expected: Option<Stamp>) {
        let id = self.new_id();
        let edited = &mut self.edited[index];
        edited.job = Job::Save(id, stamp);
        edited.again = None;
        edited.say(tr("Subiendo los cambios…").into(), false);
        let _ = self.remote.client.cmd.send(SftpCmd::EditSave {
            id,
            local: edited.local.clone(),
            remote: edited.remote.clone(),
            expected,
            half: edited.half,
        });
    }

    pub(super) fn edit_fetched(&mut self, id: u64, result: Result<Stamp, Failure>) {
        let Some(edited) = self.edited.iter_mut().find(|e| e.job == Job::Fetch(id)) else {
            return;
        };
        edited.job = Job::None;
        let there = match result {
            Ok(there) => there,
            Err(failure) => {
                edited.again = failure.connection.then(|| Instant::now() + TRY_AGAIN);
                let error = failure.text;
                edited.say(trf!("No se pudo descargar: {error}", error), true);
                return;
            }
        };
        let first = edited.same.is_none();
        edited.same = edited.look().map(|here| (here, there));
        edited.half = false;
        edited.refused = None;
        if !first {
            let time = chrono::Local::now().format("%H:%M:%S");
            edited.say(
                trf!(
                    "Traído del servidor a las {time}: vuelve a cargarlo en el editor",
                    time
                ),
                false,
            );
            return;
        }
        match crate::paths::open_in_editor(&self.editor, &edited.local) {
            Ok(()) => edited.say(tr("Abierto en el editor: se sube al guardar").into(), false),
            Err(e) => edited.say(trf!("No se pudo abrir el editor: {error}", error = e), true),
        }
    }

    /// Ha acabado una subida. Devuelve si ha cambiado algo en el servidor.
    pub(super) fn edit_saved(&mut self, id: u64, result: Result<Saved, Failure>) -> bool {
        let found = self.edited.iter_mut().find_map(|e| match e.job {
            Job::Save(job, stamp) if job == id => Some((e, stamp)),
            _ => None,
        });
        let Some((edited, sent)) = found else {
            return false;
        };
        edited.job = Job::None;
        match result {
            Ok(Saved::Done(there)) => {
                edited.same = Some((sent, there));
                edited.half = false;
                edited.refused = None;
                edited.clash = None;
                let time = chrono::Local::now().format("%H:%M:%S");
                edited.say(trf!("Subido a las {time}", time), false);
                return true;
            }
            Ok(Saved::Changed(there)) => {
                // (Lo que se dejó para luego no se vuelve a preguntar.)
                let asking = edited.clash.as_ref().is_none_or(|clash| clash.asking);
                edited.clash = Some(Clash {
                    there,
                    asking,
                    look_again: false,
                });
                edited.say(
                    tr("Sin subir: ha cambiado también en el servidor").into(),
                    true,
                );
                self.activity |= asking;
            }
            Err(failure) => {
                // Se ha podido quedar a la mitad.
                edited.half = true;
                if failure.connection {
                    edited.again = Some(Instant::now() + TRY_AGAIN);
                } else {
                    edited.refused = Some(sent);
                }
                let error = failure.text;
                edited.say(trf!("No se pudo subir: {error}", error), true);
            }
        }
        false
    }

    /// Mira si se ha guardado algo de lo que se edita y lo sube.
    pub(super) fn check_edited(&mut self) {
        if self.edited.is_empty() || self.last_edit_check.elapsed() < CHECK_EVERY {
            return;
        }
        self.last_edit_check = Instant::now();
        let ready = self.state == SftpState::Ready;
        let sudo = self.remote.sudo == Sudo::On;
        for index in 0..self.edited.len() {
            let edited = &mut self.edited[index];
            edited.look();
            let waiting = edited.again.is_some_and(|at| Instant::now() < at);
            if edited.job != Job::None || (ready && waiting) {
                continue;
            }
            let Some((_, there)) = edited.same else {
                // La descarga se quedó a medias. (Si el servidor dijo que
                // no, no se repite.)
                match (edited.again, ready) {
                    (None, _) => {}
                    (Some(_), true) => self.fetch_edited(index),
                    (Some(_), false) => {
                        edited.say(tr("Se descargará al volver a conectar").into(), false);
                    }
                }
                continue;
            };
            let Some(now) = edited.unsent() else {
                continue;
            };
            if let Some(clash) = &mut edited.clash {
                // Espera a que se decida. Si desde «Comparar» se han dejado
                // iguales, ya está decidido: lo dice quien sube.
                if clash.look_again && ready && (sudo || !edited.root) {
                    clash.look_again = false;
                    self.save_edited(index, now, Some(there));
                }
            } else if edited.refused == Some(now) {
                // Espera a que se guarde otra vez.
            } else if !ready {
                edited.say(
                    tr("Guardado en este equipo: se subirá al volver a conectar").into(),
                    false,
                );
            } else if edited.root && !sudo {
                edited.say(
                    tr("Guardado en este equipo: para subirlo, enciende otra vez el modo sudo")
                        .into(),
                    true,
                );
            } else {
                self.save_edited(index, now, Some(there));
            }
        }
    }

    /// Se ha copiado algo en una pestaña «Comparar»: los que se dejaron para
    /// luego pueden tener ya lo mismo en los dos lados.
    pub(in crate::ui) fn copied_while_comparing(&mut self) {
        for clash in self.edited.iter_mut().filter_map(|e| e.clash.as_mut()) {
            clash.look_again |= !clash.asking;
        }
    }

    /// La conexión se ha caído con algo a medias: se retoma al volver.
    pub(super) fn edits_interrupted(&mut self) {
        for edited in &mut self.edited {
            edited.half |= matches!(edited.job, Job::Save(..));
            // Lo que faltara por bajar; lo que hay que subir se ve en la
            // copia (y con otra conexión puede que el servidor lo quiera).
            let fetch = matches!(edited.job, Job::Fetch(_)) || edited.again.is_some();
            edited.again = (fetch && edited.same.is_none()).then(Instant::now);
            edited.job = Job::None;
            edited.refused = None;
        }
        // Lo que se ve de cada uno, al momento.
        self.last_edit_check = Instant::now()
            .checked_sub(CHECK_EVERY)
            .unwrap_or_else(Instant::now);
    }

    /// Con sudo se puede subir lo que antes no: se vuelve a intentar.
    pub(super) fn retry_refused_edits(&mut self) {
        for edited in &mut self.edited {
            edited.refused = None;
        }
    }

    /// Lo que se perdería de vista al cerrar: copias con cambios que no han
    /// llegado al servidor. Con `look` se mira ahora mismo; sin él, para
    /// pintarlo, vale lo que se vio la última vez.
    pub(in crate::ui) fn unsent_edits(&self, look: bool) -> Vec<Unsent> {
        if look {
            for edited in &self.edited {
                edited.look();
            }
        }
        self.edited
            .iter()
            .filter(|edited| edited.unsent().is_some())
            .map(|edited| Unsent {
                name: edited.name.clone(),
                copy: edited.local.clone(),
            })
            .collect()
    }

    /// Ficheros remotos abiertos en el editor local, con su estado.
    pub(super) fn edited_ui(&mut self, ui: &mut egui::Ui) {
        if self.edited.is_empty() {
            return;
        }
        // Mientras haya ficheros en edición se vigila si cambian.
        ui.ctx()
            .request_repaint_after(CHECK_EVERY + Duration::from_millis(100));
        ui.strong(tr("En edición"));
        let ready = self.state == SftpState::Ready;
        let mut close = None;
        let mut reopen = None;
        let mut decide = None;
        for (i, edited) in self.edited.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("📝 {}", crate::mask::names(&edited.name)))
                    .on_hover_text(crate::mask::names(&edited.remote));
                let color = if edited.failed {
                    ui.visuals().error_fg_color
                } else {
                    ui.visuals().weak_text_color()
                };
                ui.colored_label(color, crate::mask::message(&edited.status));
                if edited.clash.is_some()
                    && ui
                        .add_enabled(ready, egui::Button::new(tr("Decidir…")).small())
                        .on_hover_text(tr("Elegir con cuál de los dos te quedas"))
                        .clicked()
                {
                    decide = Some(i);
                }
                if edited.same.is_some() && ui.small_button(tr("Abrir")).clicked() {
                    reopen = Some(i);
                }
                if ui
                    .small_button("×")
                    .on_hover_text(tr(
                        "Dejar de vigilarlo y borrar la copia local (si tiene cambios sin subir, \
                         no se borra)",
                    ))
                    .clicked()
                {
                    close = Some(i);
                }
            });
        }
        if let Some(clash) = decide.and_then(|i| self.edited[i].clash.as_mut()) {
            clash.asking = true;
        }
        if let Some(i) = reopen {
            let _ = crate::paths::open_in_editor(&self.editor, &self.edited[i].local);
        }
        if let Some(i) = close {
            let edited = self.edited.remove(i);
            edited.look();
            if edited.unsent().is_some() {
                let text = trf!(
                    "Los cambios de «{name}» no se han subido: la copia se queda en {path}",
                    name = edited.name,
                    path = edited.local.display()
                );
                self.message = Some(Notice::new(text, false));
            } else {
                remove_edit_copy(&edited.local);
            }
        }
    }

    /// Un fichero que se edita aquí ha cambiado también en el servidor: se
    /// pregunta con cuál quedarse, enseñando qué hay en cada lado.
    pub(super) fn clash_ui(&mut self, ctx: &egui::Context) {
        if self.state != SftpState::Ready {
            return;
        }
        let asking = |e: &Edited| e.job == Job::None && e.clash.as_ref().is_some_and(|c| c.asking);
        let Some(index) = self.edited.iter().position(asking) else {
            return;
        };
        let id = egui::Id::unique("sftp_edit_clash");
        if !modal::turn(ctx, id) {
            return;
        }
        let edited = &self.edited[index];
        let (Some(clash), Some((_, before))) = (&edited.clash, edited.same) else {
            return;
        };
        let here = edited.seen.get();
        let compares = self.remote.features.ssh && clash.there.is_some();
        let mut decision = None;
        egui::Modal::new(id).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(500.0);
            let name = crate::mask::names(&edited.name);
            if clash.there.is_some() {
                ui.heading(trf!("«{name}» ha cambiado en el servidor", name));
                ui.label(tr(
                    "Alguien lo ha cambiado mientras lo editabas. Tus cambios no se han subido: \
                     elige con cuál te quedas.",
                ));
            } else {
                ui.heading(trf!("«{name}» ya no está en el servidor", name));
                ui.label(tr(
                    "Alguien lo ha borrado o lo ha cambiado de sitio mientras lo editabas. Tus \
                     cambios no se han subido.",
                ));
            }
            let path = crate::mask::names(&edited.remote);
            ui.add(egui::Label::new(RichText::new(path).monospace().weak()).wrap());
            ui.add_space(6.0);
            sides_ui(
                ui,
                here.map(|(time, size)| (size, seconds(time))),
                clash.there,
                before,
            );
            if edited.half {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(tr(
                        "La última subida se cortó: lo que hay en el servidor puede ser un trozo \
                         de la tuya.",
                    ))
                    .weak(),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .button(tr("Subir la mía"))
                    .on_hover_text(tr("Lo que hay en el servidor se sustituye por tu copia"))
                    .clicked()
                {
                    decision = Some(Decision::Mine);
                }
                if clash.there.is_some()
                    && ui
                        .button(tr("Traer la del servidor"))
                        .on_hover_text(tr(
                            "Tu copia se sustituye por lo que hay en el servidor: lo que has \
                             guardado se pierde",
                        ))
                        .clicked()
                {
                    decision = Some(Decision::Theirs);
                }
                if compares
                    && ui
                        .button(tr("Comparar"))
                        .on_hover_text(tr("Ver las diferencias en otra pestaña y decidir después"))
                        .clicked()
                {
                    decision = Some(Decision::Compare);
                }
                if ui
                    .button(tr("Decidir luego"))
                    .on_hover_text(tr(
                        "No se toca nada: podrás decidirlo desde «En edición», abajo",
                    ))
                    .clicked()
                    || modal::pressed(ui, egui::Key::Escape)
                {
                    decision = Some(Decision::Later);
                }
            });
        });
        if let Some(decision) = decision {
            self.decide_clash(index, decision);
        }
    }

    fn decide_clash(&mut self, index: usize, decision: Decision) {
        let edited = &mut self.edited[index];
        if let Some(clash) = &mut edited.clash {
            clash.asking = false;
        }
        match decision {
            Decision::Later => {}
            Decision::Compare => {
                self.requests.compare = Some((
                    FileRef::Local(edited.local.clone()),
                    FileRef::Tab(edited.remote.clone()),
                ));
            }
            Decision::Mine => {
                // (Lo guardado en este mismo momento también va.)
                let (Some(now), Some((_, before))) = (edited.look(), &mut edited.same) else {
                    return;
                };
                // Lo que se acepta pisar es lo que se ha enseñado: si vuelve a
                // cambiar, se vuelve a preguntar.
                let there = edited.clash.take().and_then(|clash| clash.there);
                *before = there.unwrap_or(*before);
                self.save_edited(index, now, there);
            }
            Decision::Theirs => {
                edited.clash = None;
                self.fetch_edited(index);
            }
        }
    }
}

/// Qué hay en cada lado: tamaño y fecha de la copia de aquí, del fichero del
/// servidor y de como estaba cuando se bajó.
fn sides_ui(
    ui: &mut egui::Ui,
    here: Option<(u64, Option<i64>)>,
    there: Option<Stamp>,
    before: Stamp,
) {
    let stamp = |stamp: Stamp| (stamp.size, stamp.mtime.map(i64::from));
    let rows = [
        (tr("Tu copia"), here, true),
        (tr("En el servidor"), there.map(stamp), true),
        (tr("Como estaba antes"), Some(stamp(before)), false),
    ];
    egui::Grid::new("sftp_edit_sides")
        .num_columns(3)
        .spacing([18.0, 4.0])
        .show(ui, |ui| {
            for (label, side, strong) in rows {
                let text = |text: String| {
                    let text = RichText::new(text);
                    if strong { text } else { text.weak() }
                };
                ui.label(text(label.to_string()));
                match side {
                    Some((size, time)) => {
                        ui.label(text(format_size(size)));
                        ui.label(text(time.map(format_time).unwrap_or_default()));
                    }
                    None => {
                        ui.label(text(tr("no está").to_string()));
                    }
                }
                ui.end_row();
            }
        });
}

fn seconds(time: SystemTime) -> Option<i64> {
    let since = time.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    i64::try_from(since.as_secs()).ok()
}

/// Borra la copia local de un fichero en edición (y su carpeta de trabajo).
fn remove_edit_copy(local: &Path) {
    let _ = std::fs::remove_file(local);
    if let Some(dir) = local.parent() {
        let _ = std::fs::remove_dir(dir);
    }
}

impl Drop for SftpView {
    fn drop(&mut self) {
        // Las copias de los ficheros en edición no se dejan atrás, salvo las
        // que tienen algo que el servidor no ha recibido.
        for edited in &self.edited {
            edited.look();
            if edited.unsent().is_none() {
                remove_edit_copy(&edited.local);
            }
        }
    }
}
