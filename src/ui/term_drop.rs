//! Soltar ficheros y carpetas del explorador del sistema **sobre la
//! pestaña de un terminal SSH**: se suben a la carpeta en la que está el
//! terminal (la misma que se usa para «Seguir al terminal»:
//! [`crate::terminal::TerminalView::working_dir`], que la lee de lo que
//! anuncia la shell con OSC 7 o en el título de la ventana).
//!
//! La subida va por el mismo camino que la del explorador: una sesión SFTP
//! **sobre la conexión SSH que ya tiene abierta el terminal** (no se abre
//! otra conexión) y las mismas órdenes ([`crate::sftp::SftpCmd::Upload`]),
//! con su progreso, su cancelación y su pregunta de qué hacer cuando el
//! destino ya existe. Aquí solo está lo que se ve en la pestaña del
//! terminal.
//!
//! Solo vale por SSH: en un terminal local, en Telnet o en el puerto serie
//! no hay dónde subir, así que no se acepta el arrastre.

use std::collections::HashMap;
use std::path::PathBuf;

use egui::RichText;

use crate::i18n::tr;
use crate::mask;
use crate::sftp::{
    Conflict, ConflictAnswer, ConflictChoice, OnConflict, SftpClient, SftpCmd, SftpEvent,
    SftpSource, join_remote,
};
use crate::ssh::{Prompter, SshHandle};
use crate::trf;
use crate::ui::modal;

/// Transferencias que se recuerdan de cada pestaña (las de antes se
/// olvidan cuando terminan y se avisa).
const MAX_ROWS: usize = 32;

/// A dónde van los ficheros que se suelten en una pestaña.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// La carpeta en la que está el terminal.
    Dir(String),
    /// La shell no dice en qué carpeta está: se ofrecerá la de inicio en
    /// lugar de adivinarla.
    Unknown,
}

/// Qué se enseña mientras se arrastra algo por encima del terminal.
pub fn drop_hint(ui: &egui::Ui, rect: egui::Rect, target: &Target) {
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("godremote_term_drop_hint"),
    ));
    let visuals = ui.visuals();
    painter.rect_filled(rect, 0.0, visuals.extreme_bg_color.gamma_multiply(0.85));
    painter.rect_stroke(
        rect.shrink(10.0),
        8.0,
        egui::Stroke::new(2.0, visuals.selection.bg_fill),
        egui::StrokeKind::Inside,
    );
    let text = match target {
        Target::Dir(dir) => trf!("⬆ Suelta para subir a {path}", path = mask::names(dir)),
        Target::Unknown => {
            tr("⬆ Suelta para subir: no se sabe en qué carpeta está el terminal y se preguntará")
                .to_string()
        }
    };
    // Una ruta larga se parte en varias líneas en vez de salirse.
    let color = visuals.strong_text_color();
    let galley = painter.layout(
        text,
        egui::FontId::proportional(20.0),
        color,
        rect.width() - 60.0,
    );
    painter.galley(rect.center() - galley.size() / 2.0, galley, color);
}

/// Con una ventana o un diálogo encima, lo que se suelta es para ellos.
pub fn covered(ctx: &egui::Context) -> bool {
    ctx.memory(|m| {
        m.top_modal_layer().is_some()
            || m.areas()
                .visible_layer_ids()
                .iter()
                .any(|layer| layer.order == egui::Order::Middle)
    })
}

/// Una transferencia en marcha o terminada, como se enseña.
struct Row {
    id: u64,
    /// Nombre de lo que se sube.
    name: String,
    /// Carpeta remota a la que va.
    dir: String,
    done: u64,
    total: u64,
    running: bool,
}

/// Lo que se sube en una pestaña de terminal.
struct Upload {
    /// Sesión SFTP sobre la conexión del terminal.
    client: SftpClient,
    /// Carpeta de inicio del usuario en el servidor (la dice la sesión al
    /// estar lista).
    home: Option<String>,
    /// Lo que está esperando a que la sesión esté lista, con su destino
    /// (`None`: a la carpeta de inicio, en cuanto se sepa cuál es).
    waiting: Vec<(Vec<PathBuf>, Option<String>)>,
    rows: Vec<Row>,
    next_id: u64,
    /// Avisos para la barra de estado, a la espera de que los recoja
    /// [`Uploads::poll`].
    said: Vec<(String, bool)>,
    /// El destino ya existe: se pregunta qué hacer.
    conflicts: Vec<Conflict>,
    /// La casilla «hacer lo mismo con el resto» de esa pregunta.
    same_for_all: bool,
    /// Respuesta «para todas» ya dada en esta pestaña.
    all: Option<ConflictChoice>,
}

impl Upload {
    fn new(client: SftpClient) -> Self {
        Self {
            client,
            home: None,
            waiting: vec![],
            rows: vec![],
            next_id: 1,
            said: vec![],
            conflicts: vec![],
            same_for_all: false,
            all: None,
        }
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn busy(&self) -> bool {
        self.rows.iter().any(|row| row.running) || !self.waiting.is_empty()
    }

    /// Manda a subir lo que estaba esperando y ya tiene carpeta. Lo que
    /// está a la espera de que el usuario diga si vale la de inicio
    /// (`dir` sin valor) se queda esperando.
    fn send_waiting(&mut self) {
        let Some(home) = self.home.clone() else {
            return;
        };
        let mut keep = vec![];
        for (paths, dir) in std::mem::take(&mut self.waiting) {
            let Some(dir) = dir else {
                keep.push((paths, None));
                continue;
            };
            // `~/…` es la carpeta de inicio de ese usuario en el servidor.
            let dir = match dir.strip_prefix('~') {
                Some(rest) => format!("{}{rest}", home.trim_end_matches('/')),
                None => dir,
            };
            for path in paths {
                let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_string()) else {
                    self.said.push((
                        trf!(
                            "No se puede subir {path}: no tiene nombre",
                            path = path.display()
                        ),
                        true,
                    ));
                    continue;
                };
                let id = self.id();
                let remote = join_remote(&dir, &name);
                self.rows.push(Row {
                    id,
                    name,
                    dir: dir.clone(),
                    done: 0,
                    total: 0,
                    running: true,
                });
                if self.rows.len() > MAX_ROWS {
                    self.rows.remove(0);
                }
                let _ = self.client.cmd.send(SftpCmd::Upload {
                    id,
                    local: path,
                    remote,
                    on_conflict: OnConflict::Ask,
                });
            }
        }
        self.waiting = keep;
    }
}

/// Lo que se está subiendo en una pestaña, para el panel de actividad.
pub struct Dropping {
    pub tab: u64,
    /// Cuántos ficheros van en marcha.
    pub files: usize,
    /// Nombre del primero.
    pub name: String,
    /// Carpeta del servidor a la que va.
    pub dir: String,
    pub done: u64,
    pub total: u64,
}

/// Las subidas de todas las pestañas de terminal.
#[derive(Default)]
pub struct Uploads {
    by_tab: HashMap<u64, Upload>,
}

impl Uploads {
    /// Empieza a subir lo que se ha soltado en la pestaña `tab`, por su
    /// propia conexión SSH. `target` es a dónde va; sin saberse la carpeta,
    /// se preguntará por la de inicio en cuanto se sepa cuál es.
    pub fn start(
        &mut self,
        tab: u64,
        handle: &SshHandle,
        rt: &tokio::runtime::Handle,
        prompter: &Prompter,
        paths: Vec<PathBuf>,
        target: &Target,
    ) {
        if paths.is_empty() {
            return;
        }
        let upload = self.by_tab.entry(tab).or_insert_with(|| {
            Upload::new(crate::sftp::spawn(
                rt,
                SftpSource::Existing(handle.clone()),
                prompter.clone(),
            ))
        });
        let dir = match target {
            Target::Dir(dir) => Some(dir.clone()),
            Target::Unknown => None,
        };
        upload.waiting.push((paths, dir));
        upload.send_waiting();
    }

    /// Lo que se ha soltado y está esperando a que el usuario diga si vale
    /// la carpeta de inicio: esa carpeta y cuántas cosas son.
    pub fn asking_home(&self, tab: u64) -> Option<(String, usize)> {
        let upload = self.by_tab.get(&tab)?;
        let home = upload.home.clone()?;
        let count: usize = upload
            .waiting
            .iter()
            .filter(|(_, dir)| dir.is_none())
            .map(|(paths, _)| paths.len())
            .sum();
        (count > 0).then_some((home, count))
    }

    /// Contesta a esa pregunta: subir a la carpeta de inicio, o no subir.
    pub fn answer_home(&mut self, tab: u64, upload_it: bool) {
        let Some(upload) = self.by_tab.get_mut(&tab) else {
            return;
        };
        if !upload_it {
            upload.waiting.retain(|(_, dir)| dir.is_some());
            return;
        }
        let home = upload.home.clone();
        for (_, dir) in &mut upload.waiting {
            if dir.is_none() {
                *dir = home.clone();
            }
        }
        upload.send_waiting();
    }

    /// Hay algo subiéndose en esa pestaña (cerrarla lo dejaría a medias).
    pub fn busy(&self, tab: u64) -> bool {
        self.by_tab.get(&tab).is_some_and(Upload::busy)
    }

    /// La pestaña se ha cerrado: se suelta su sesión SFTP (y con ella, las
    /// transferencias que quedaran).
    pub fn forget(&mut self, tab: u64) {
        self.by_tab.remove(&tab);
    }

    /// Lo que se está subiendo en cada pestaña, para el panel de actividad
    /// (véase [`crate::activity`]): todas las de una pestaña van en una
    /// sola fila.
    pub fn activity(&self) -> Vec<Dropping> {
        let mut rows = vec![];
        for (tab, upload) in &self.by_tab {
            let running: Vec<&Row> = upload.rows.iter().filter(|row| row.running).collect();
            let Some(first) = running.first() else {
                continue;
            };
            rows.push(Dropping {
                tab: *tab,
                files: running.len(),
                name: first.name.clone(),
                dir: first.dir.clone(),
                done: running.iter().map(|row| row.done).sum(),
                total: running.iter().map(|row| row.total).sum(),
            });
        }
        rows.sort_by_key(|row| row.tab);
        rows
    }

    /// Cancela lo que se esté subiendo en esa pestaña (lo que ya se haya
    /// subido queda como lo deja la cancelación de siempre).
    pub fn cancel(&self, tab: u64) {
        let Some(upload) = self.by_tab.get(&tab) else {
            return;
        };
        for row in upload.rows.iter().filter(|row| row.running) {
            let _ = upload.client.cmd.send(SftpCmd::Cancel(row.id));
        }
    }

    /// Atiende lo que digan las sesiones SFTP. Devuelve los avisos para la
    /// barra de estado.
    pub fn poll(&mut self) -> Vec<(String, bool)> {
        let mut notices = vec![];
        let mut done = vec![];
        for (tab, upload) in &mut self.by_tab {
            let mut closed = false;
            while let Ok(event) = upload.client.events.try_recv() {
                match event {
                    SftpEvent::Ready { home } => {
                        upload.home = Some(home);
                        upload.send_waiting();
                    }
                    SftpEvent::Progress {
                        id, done, total, ..
                    } => {
                        if let Some(row) = upload.rows.iter_mut().find(|row| row.id == id) {
                            row.done = done;
                            row.total = total;
                        }
                    }
                    SftpEvent::Conflict(conflict) => match upload.all {
                        Some(choice) => {
                            let _ = conflict.reply.send(ConflictAnswer { choice, all: true });
                        }
                        None => upload.conflicts.push(conflict),
                    },
                    SftpEvent::TransferFinished { id, error, stats } => {
                        let Some(row) = upload.rows.iter_mut().find(|row| row.id == id) else {
                            continue;
                        };
                        row.running = false;
                        let (name, dir) = (row.name.clone(), row.dir.clone());
                        notices.push(match error {
                            Some(error) => (
                                trf!("No se pudo subir {nombre}: {error}", nombre = name, error),
                                true,
                            ),
                            None if stats.skipped > 0 && stats.copied == 0 => {
                                (trf!("No se ha subido {nombre}", nombre = name), false)
                            }
                            None => (
                                trf!("Subido {nombre} a {carpeta}", nombre = name, carpeta = dir),
                                false,
                            ),
                        });
                    }
                    SftpEvent::FileFailed { path, error, .. } => {
                        notices.push((trf!("No se pudo subir {path}: {error}", path, error), true));
                    }
                    SftpEvent::Error(error) => notices.push((error, true)),
                    SftpEvent::Closed(error) => {
                        if let Some(error) = error {
                            notices.push((
                                trf!("Se ha cortado la subida a este equipo: {error}", error),
                                true,
                            ));
                        }
                        closed = true;
                    }
                    _ => {}
                }
            }
            notices.append(&mut upload.said);
            if closed {
                done.push(*tab);
            }
        }
        for tab in done {
            self.by_tab.remove(&tab);
        }
        notices
    }

    /// La franja con lo que se está subiendo en esa pestaña, bajo la
    /// cabecera del terminal. No ocupa nada si no hay nada.
    pub fn bar(&mut self, ui: &mut egui::Ui, tab: u64) {
        let Some(upload) = self.by_tab.get_mut(&tab) else {
            return;
        };
        let running: Vec<&Row> = upload.rows.iter().filter(|row| row.running).collect();
        if running.is_empty() {
            return;
        }
        let mut cancel = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("⬆ Subiendo")).strong());
            for row in running {
                let text = match row.total {
                    0 => row.name.clone(),
                    total => format!(
                        "{} · {}",
                        row.name,
                        super::util::percent(100.0 * row.done as f32 / total as f32)
                    ),
                };
                ui.label(text).on_hover_text(trf!(
                    "A {carpeta} de este equipo",
                    carpeta = mask::names(&row.dir)
                ));
                if ui
                    .small_button("🗙")
                    .on_hover_text(tr("Cancelar esta subida"))
                    .clicked()
                {
                    cancel = Some(row.id);
                }
            }
        });
        if let Some(id) = cancel {
            let _ = upload.client.cmd.send(SftpCmd::Cancel(id));
        }
    }

    /// La pregunta de qué hacer cuando lo que se sube ya existe en el
    /// servidor, como en el explorador.
    pub fn conflict_ui(&mut self, ctx: &egui::Context, tab: u64) {
        let Some(upload) = self.by_tab.get_mut(&tab) else {
            return;
        };
        let Some(conflict) = upload.conflicts.first() else {
            return;
        };
        let id = egui::Id::unique("godremote_term_drop_conflict");
        if !modal::turn(ctx, id) {
            return;
        }
        let (path, resumable) = (conflict.path.clone(), conflict.can_resume());
        let (source, dest) = (conflict.source_size, conflict.dest_size);
        let multiple = conflict.multiple;
        let mut answer = None;
        let mut all = upload.same_for_all;
        egui::Modal::new(id).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(440.0);
            ui.heading(trf!("«{ruta}» ya existe", ruta = mask::names(&path)));
            ui.label(trf!(
                "En el servidor ocupa {destino} y lo que se sube, {origen}.",
                destino = crate::ui::util::format_size(dest),
                origen = crate::ui::util::format_size(source)
            ));
            if multiple {
                ui.checkbox(&mut all, tr("Hacer lo mismo con el resto de la subida"));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(tr("Sobrescribir")).clicked() {
                    answer = Some(ConflictChoice::Replace);
                }
                if resumable && ui.button(tr("Continuar donde se quedó")).clicked() {
                    answer = Some(ConflictChoice::Resume);
                }
                let skip = ui.button(tr("Omitir"));
                if skip.clicked() || modal::pressed(ui, egui::Key::Escape) {
                    answer = Some(ConflictChoice::Skip);
                }
            });
        });
        upload.same_for_all = all;
        if let Some(choice) = answer {
            let conflict = upload.conflicts.remove(0);
            let _ = conflict.reply.send(ConflictAnswer { choice, all });
            if all {
                upload.all = Some(choice);
            }
            upload.same_for_all = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un cliente SFTP que no habla con nadie, para probar lo de arriba.
    fn client() -> SftpClient {
        let (cmd, _) = tokio::sync::mpsc::unbounded_channel();
        let (_, events) = std::sync::mpsc::channel();
        SftpClient {
            cmd,
            events,
            algorithms: Default::default(),
        }
    }

    /// Lo que se suelta espera a saber la carpeta de inicio, y entonces se
    /// manda a subir con `~` resuelto.
    #[test]
    fn what_is_dropped_waits_for_the_home_folder() {
        let mut upload = Upload::new(client());
        upload
            .waiting
            .push((vec![PathBuf::from("/tmp/informe.pdf")], Some("~/x".into())));
        upload
            .waiting
            .push((vec![PathBuf::from("/tmp/otro")], None));
        // Sin saber la carpeta de inicio no se manda nada.
        upload.send_waiting();
        assert!(upload.rows.is_empty());
        assert!(upload.busy());
        upload.home = Some("/home/ana".into());
        // Lo que espera a que se conteste por la carpeta de inicio sigue
        // esperando; lo demás se manda.
        upload.send_waiting();
        assert_eq!(upload.rows.len(), 1);
        assert_eq!(upload.waiting.len(), 1);
        for (_, dir) in &mut upload.waiting {
            *dir = Some("/home/ana".into());
        }
        upload.send_waiting();
        let went: Vec<(&str, &str)> = upload
            .rows
            .iter()
            .map(|row| (row.name.as_str(), row.dir.as_str()))
            .collect();
        assert_eq!(
            went,
            [("informe.pdf", "/home/ana/x"), ("otro", "/home/ana")]
        );
        assert!(upload.waiting.is_empty());
    }

    /// Lo que no tiene nombre no se sube, y se dice.
    #[test]
    fn something_without_a_name_is_not_uploaded() {
        let mut upload = Upload::new(client());
        upload.home = Some("/home/ana".into());
        upload
            .waiting
            .push((vec![PathBuf::from("/")], Some("/destino".into())));
        upload.send_waiting();
        assert!(upload.rows.is_empty());
        assert_eq!(upload.said.len(), 1);
        assert!(upload.said[0].1);
    }

    /// De las transferencias solo se recuerdan las últimas.
    #[test]
    fn only_the_last_transfers_are_remembered() {
        let mut upload = Upload::new(client());
        upload.home = Some("/h".into());
        let many: Vec<PathBuf> = (0..MAX_ROWS + 10)
            .map(|n| PathBuf::from(format!("/tmp/f{n}")))
            .collect();
        upload.waiting.push((many, Some("/d".into())));
        upload.send_waiting();
        assert_eq!(upload.rows.len(), MAX_ROWS);
        // Las que quedan son las últimas.
        assert_eq!(
            upload.rows.last().unwrap().name,
            format!("f{}", MAX_ROWS + 9)
        );
    }
}
