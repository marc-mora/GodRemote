//! «🔍 Comparar con el otro panel…»: dos ficheros lado a lado, con las
//! líneas que cambian marcadas, y la posibilidad de copiar de un lado al
//! otro (el fichero entero o un bloque suelto).
//!
//! Los dos ficheros se leen con lo que ya hay para el editor integrado
//! ([`crate::remote_edit`]): sus límites (4 MB, nada de binarios), su forma
//! de guardar sin dejar el fichero a medias y su aviso de «ha cambiado en el
//! servidor desde que se cargó». El cálculo de las diferencias es
//! [`crate::sftp::filediff`].

use std::path::PathBuf;

use egui::RichText;

use super::sftp_view::FileRef;
use super::{App, TabKind};
use crate::i18n::tr;
use crate::model::Session;
use crate::remote_edit::{
    self, EditClient, EditCmd, EditEvent, EditSource, LineEnding, Loaded, Stamp,
};
use crate::sftp::filediff::{self, Change, Diff};
use crate::trf;

/// Uno de los dos ficheros que se comparan.
struct Side {
    file: FileRef,
    /// «equipo · /ruta» o la ruta, para enseñarla.
    title: String,
    /// La conexión del editor (en un fichero de este equipo no hace falta).
    client: Option<EditClient>,
    loaded: Option<Loaded>,
    error: Option<String>,
    /// Guardado en marcha.
    saving: Option<u64>,
    /// Estado de la conexión mientras carga.
    status: String,
}

impl Side {
    fn new(file: FileRef, title: String, client: Option<EditClient>) -> Self {
        Self {
            file,
            title,
            client,
            loaded: None,
            error: None,
            saving: None,
            status: tr("Conectando…").to_string(),
        }
    }

    fn lines(&self) -> Vec<&str> {
        self.loaded
            .as_ref()
            .map(|l| filediff::lines(&l.text))
            .unwrap_or_default()
    }

    fn line(&self, index: Option<usize>) -> &str {
        let (Some(index), Some(loaded)) = (index, &self.loaded) else {
            return "";
        };
        filediff::lines(&loaded.text)
            .get(index)
            .copied()
            .unwrap_or_default()
    }

    /// Carga (o vuelve a cargar) el fichero.
    fn load(&mut self) {
        self.loaded = None;
        self.error = None;
        match &self.client {
            Some(client) => {
                let _ = client.cmd.send(EditCmd::Load);
            }
            None => self.load_local(),
        }
    }

    /// Un fichero de este equipo se lee aquí mismo, con los mismos límites
    /// que el editor.
    fn load_local(&mut self) {
        let FileRef::Local(path) = &self.file else {
            return;
        };
        let read = std::fs::metadata(path)
            .and_then(|meta| {
                if meta.len() > remote_edit::MAX_FILE_SIZE as u64 {
                    return Err(std::io::Error::other(
                        remote_edit::Rejected::TooLarge(Some(meta.len())).message(),
                    ));
                }
                let bytes = std::fs::read(path)?;
                Ok((bytes, meta))
            })
            .map_err(|e| e.to_string())
            .and_then(|(bytes, meta)| {
                let size = bytes.len() as u64;
                remote_edit::decode(&bytes)
                    .map(|(text, format)| Loaded {
                        path: path.display().to_string(),
                        text,
                        format,
                        stamp: Stamp {
                            size,
                            mtime: meta
                                .modified()
                                .ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| d.as_secs() as u32),
                        },
                    })
                    .map_err(|rejected| rejected.message())
            });
        match read {
            Ok(loaded) => self.loaded = Some(loaded),
            Err(e) => self.error = Some(e),
        }
    }

    /// Recoge lo que mande su tarea; `true` si hay que rehacer el cálculo.
    fn poll(&mut self, notice: &mut Option<(String, bool)>) -> bool {
        let Some(client) = &self.client else {
            return false;
        };
        let mut events = vec![];
        while let Ok(event) = client.events.try_recv() {
            events.push(event);
        }
        let mut changed = false;
        let mut reload = false;
        for event in events {
            match event {
                EditEvent::Status(text) => self.status = text,
                EditEvent::Loaded(loaded) => {
                    self.loaded = Some(*loaded);
                    self.error = None;
                    changed = true;
                }
                EditEvent::LoadFailed(failure) => {
                    self.error = Some(failure.message);
                    changed = true;
                }
                EditEvent::Saved { .. } => {
                    self.saving = None;
                    *notice = Some((tr("Copiado.").to_string(), false));
                    reload = true;
                }
                EditEvent::Changed { .. } => {
                    self.saving = None;
                    *notice = Some((
                        tr(
                            "No se ha copiado: el fichero de destino ha cambiado en el servidor \
                            desde que se leyó. Vuelve a comparar.",
                        )
                        .to_string(),
                        true,
                    ));
                }
                EditEvent::SaveFailed { failure, .. } => {
                    self.saving = None;
                    *notice = Some((
                        trf!("No se pudo copiar: {error}", error = failure.message),
                        true,
                    ));
                }
                EditEvent::SaveSecrets(_) => {}
            }
        }
        if reload {
            self.load();
        }
        changed
    }
}

/// Lo que la ventana le pide a la aplicación.
pub(super) enum DiffRequest {
    /// Guardar en un fichero de este equipo (el otro lado no tiene tarea).
    SaveLocal { path: PathBuf, data: Vec<u8> },
}

pub struct DiffWindow {
    left: Side,
    right: Side,
    diff: Diff,
    /// Fila elegida (para copiar su bloque).
    selected: Option<usize>,
    notice: Option<(String, bool)>,
    dirty: bool,
}

impl DiffWindow {
    fn new(left: Side, right: Side) -> Self {
        Self {
            left,
            right,
            diff: Diff::default(),
            selected: None,
            notice: None,
            dirty: true,
        }
    }

    fn recompute(&mut self) {
        let (left, right) = (self.left.lines(), self.right.lines());
        self.diff = filediff::diff(&left, &right);
        self.selected = None;
        self.dirty = false;
    }

    fn ready(&self) -> bool {
        self.left.loaded.is_some() && self.right.loaded.is_some()
    }

    pub(super) fn poll(&mut self) {
        let mut notice = None;
        let mut changed = self.left.poll(&mut notice);
        changed |= self.right.poll(&mut notice);
        if notice.is_some() {
            self.notice = notice;
        }
        if changed {
            self.dirty = true;
        }
        if self.dirty && self.ready() {
            self.recompute();
        }
    }

    pub(super) fn show(&mut self, ctx: &egui::Context) -> (bool, Option<DiffRequest>) {
        let mut open = true;
        let mut request = None;
        egui::Window::new(tr("🔍 Comparar ficheros"))
            .id(egui::Id::unique("file_diff_window"))
            .open(&mut open)
            .default_size([900.0, 520.0])
            .show(ctx, |ui| request = self.ui(ui));
        (open, request)
    }

    fn ui(&mut self, ui: &mut egui::Ui) -> Option<DiffRequest> {
        let mut request = None;
        egui::Grid::new("file_diff_paths")
            .num_columns(2)
            .spacing([14.0, 2.0])
            .show(ui, |ui| {
                for (label, side) in [
                    (tr("Izquierda:"), &self.left),
                    (tr("Derecha:"), &self.right),
                ] {
                    ui.label(label);
                    ui.add(egui::Label::new(RichText::new(&side.title).monospace()).truncate());
                    ui.end_row();
                }
            });
        for side in [&self.left, &self.right] {
            if let Some(error) = &side.error {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    trf!(
                        "{path}: {error}",
                        path = side.file.name(),
                        error = error.clone()
                    ),
                );
            }
        }
        if self.left.error.is_some() || self.right.error.is_some() {
            return None;
        }
        if !self.ready() {
            ui.horizontal(|ui| {
                ui.spinner();
                let status = if self.left.loaded.is_none() {
                    &self.left.status
                } else {
                    &self.right.status
                };
                ui.label(tr("Leyendo los dos ficheros…"));
                ui.weak(status.as_str());
            });
            return None;
        }
        ui.separator();
        self.summary_ui(ui);
        self.buttons_ui(ui, &mut request);
        if let Some((text, error)) = &self.notice {
            let color = if *error {
                ui.visuals().error_fg_color
            } else {
                crate::theme::ok_color()
            };
            ui.colored_label(color, text);
        }
        ui.separator();
        self.rows_ui(ui);
        request
    }

    fn summary_ui(&self, ui: &mut egui::Ui) {
        let (changed, only_left, only_right) = self.diff.counts();
        if self.diff.same() {
            ui.colored_label(
                crate::theme::ok_color(),
                tr("Los dos ficheros tienen el mismo texto."),
            );
        } else {
            ui.label(trf!(
                "Líneas distintas: {changed} · solo a la izquierda: {only_left} · solo a la \
                 derecha: {only_right}",
                changed,
                only_left,
                only_right
            ));
        }
        if !self.diff.aligned {
            ui.colored_label(
                crate::theme::warn_color(),
                tr(
                    "Los dos ficheros son demasiado grandes y distintos para emparejar sus \
                     líneas: se enseñan enteros, uno frente a otro.",
                ),
            );
        }
        let eol = |side: &Side| side.loaded.as_ref().map(|l| l.format.eol);
        if let (Some(left), Some(right)) = (eol(&self.left), eol(&self.right))
            && left != right
        {
            ui.colored_label(
                ui.visuals().weak_text_color(),
                trf!(
                    "Los finales de línea son distintos ({izquierda} y {derecha}); no cuentan \
                     como diferencia.",
                    izquierda = tr(eol_name(left)),
                    derecha = tr(eol_name(right))
                ),
            );
        }
    }

    fn buttons_ui(&mut self, ui: &mut egui::Ui, request: &mut Option<DiffRequest>) {
        let busy = self.left.saving.is_some() || self.right.saving.is_some();
        let hunk = self
            .selected
            .and_then(|row| self.diff.hunk_of(row))
            .cloned();
        ui.horizontal_wrapped(|ui| {
            for to_right in [true, false] {
                let label = if to_right {
                    tr("➡ Copiar el fichero entero a la derecha")
                } else {
                    tr("⬅ Copiar el fichero entero a la izquierda")
                };
                if ui
                    .add_enabled(!busy && !self.diff.same(), egui::Button::new(label))
                    .on_hover_text(tr(
                        "Deja el fichero de destino igual que el de origen, con sus mismos \
                         bytes",
                    ))
                    .clicked()
                {
                    self.copy_whole(to_right, request);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for to_right in [true, false] {
                let label = if to_right {
                    tr("➡ Copiar este bloque a la derecha")
                } else {
                    tr("⬅ Copiar este bloque a la izquierda")
                };
                let button = ui.add_enabled(
                    !busy && hunk.is_some() && self.diff.aligned,
                    egui::Button::new(label),
                );
                if hunk.is_none() {
                    button.clone().on_disabled_hover_text(tr(
                        "Elige una línea distinta de la lista para copiar su bloque",
                    ));
                }
                if button.clicked()
                    && let Some(hunk) = &hunk
                {
                    self.copy_hunk(hunk, to_right, request);
                }
            }
            if busy {
                ui.spinner();
            }
        });
    }

    /// El fichero entero: los mismos bytes del origen.
    fn copy_whole(&mut self, to_right: bool, request: &mut Option<DiffRequest>) {
        let (from, _) = self.sides(to_right);
        let Some(loaded) = &from.loaded else {
            return;
        };
        let data = remote_edit::encode(&loaded.text, loaded.format);
        self.write(to_right, data, request);
    }

    /// Un bloque: el texto de destino con ese tramo cambiado, escrito como
    /// estaba escrito el de destino.
    fn copy_hunk(
        &mut self,
        hunk: &filediff::Hunk,
        to_right: bool,
        request: &mut Option<DiffRequest>,
    ) {
        let (from, into) = self.sides(to_right);
        let (Some(source), Some(target)) = (&from.loaded, &into.loaded) else {
            return;
        };
        let text = filediff::apply(
            &filediff::lines(&target.text),
            &filediff::lines(&source.text),
            hunk,
            to_right,
            target.text.ends_with('\n'),
        );
        let data = remote_edit::encode(&text, target.format);
        self.write(to_right, data, request);
    }

    fn sides(&self, to_right: bool) -> (&Side, &Side) {
        if to_right {
            (&self.left, &self.right)
        } else {
            (&self.right, &self.left)
        }
    }

    /// Guarda `data` en el fichero de destino.
    fn write(&mut self, to_right: bool, data: Vec<u8>, request: &mut Option<DiffRequest>) {
        let into = if to_right {
            &mut self.right
        } else {
            &mut self.left
        };
        let Some(loaded) = &into.loaded else {
            return;
        };
        match (&into.client, &into.file) {
            (Some(client), _) => {
                let id = loaded.stamp.size.wrapping_add(1);
                into.saving = Some(id);
                let _ = client.cmd.send(EditCmd::Save {
                    id,
                    data,
                    expected: Some(loaded.stamp),
                    overwrite: false,
                });
            }
            (None, FileRef::Local(path)) => {
                *request = Some(DiffRequest::SaveLocal {
                    path: path.clone(),
                    data,
                });
            }
            (None, _) => {}
        }
    }

    /// Ha terminado el guardado de un fichero de este equipo.
    pub(super) fn local_saved(&mut self, result: Result<(), String>) {
        self.notice = Some(match result {
            Ok(()) => (tr("Copiado.").to_string(), false),
            Err(e) => (trf!("No se pudo copiar: {error}", error = e), true),
        });
        self.left.load();
        self.right.load();
        self.dirty = true;
    }

    fn rows_ui(&mut self, ui: &mut egui::Ui) {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let row_height = ui.text_style_height(&egui::TextStyle::Monospace) + 2.0;
        let list_id = ui.scope_id().with("file_diff_rows");
        let rows = self.diff.rows.len();
        let mut select = None;
        let hunk = self
            .selected
            .and_then(|row| self.diff.hunk_of(row))
            .cloned();
        egui::ScrollArea::vertical()
            .id_salt("file_diff_rows")
            .auto_shrink([false, false])
            .show_rows(ui, row_height, rows, |ui, range| {
                for index in range {
                    let row = self.diff.rows[index];
                    let width = ui.available_width();
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(width, row_height), egui::Sense::hover());
                    let response = ui.interact(rect, list_id.with(index), egui::Sense::click());
                    let half = (rect.width() - 8.0) / 2.0;
                    let in_hunk = hunk.as_ref().is_some_and(|h| h.rows.contains(&index));
                    if in_hunk {
                        ui.painter().rect_filled(
                            rect,
                            0.0,
                            ui.visuals().selection.bg_fill.gamma_multiply(0.5),
                        );
                    } else if response.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            0.0,
                            ui.visuals().widgets.hovered.weak_bg_fill,
                        );
                    }
                    for side_index in 0..2 {
                        let (number, text) = if side_index == 0 {
                            (row.left, self.left.line(row.left))
                        } else {
                            (row.right, self.right.line(row.right))
                        };
                        let x = rect.min.x + side_index as f32 * (half + 8.0);
                        let side_rect = egui::Rect::from_min_size(
                            egui::pos2(x, rect.min.y),
                            egui::vec2(half, rect.height()),
                        );
                        let mine = (side_index == 0 && row.change == Change::OnlyLeft)
                            || (side_index == 1 && row.change == Change::OnlyRight);
                        let color = match row.change {
                            Change::Equal => None,
                            Change::Changed => Some(crate::theme::warn_color()),
                            _ if mine => Some(crate::theme::ok_color()),
                            _ => None,
                        };
                        if let Some(color) = color {
                            ui.painter()
                                .rect_filled(side_rect, 0.0, color.gamma_multiply(0.22));
                        } else if number.is_none() {
                            // Sin línea enfrente: hueco.
                            ui.painter()
                                .rect_filled(side_rect, 0.0, ui.visuals().faint_bg_color);
                        }
                        let numbers = egui::pos2(x + 42.0, rect.center().y);
                        if let Some(number) = number {
                            ui.painter().text(
                                numbers,
                                egui::Align2::RIGHT_CENTER,
                                (number + 1).to_string(),
                                egui::FontId::monospace(font.size - 2.0),
                                ui.visuals().weak_text_color(),
                            );
                        }
                        let text_rect = egui::Rect::from_min_max(
                            egui::pos2(x + 48.0, rect.min.y),
                            egui::pos2(x + half, rect.max.y),
                        );
                        ui.painter().with_clip_rect(text_rect).text(
                            egui::pos2(text_rect.min.x, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            text,
                            font.clone(),
                            ui.visuals().text_color(),
                        );
                    }
                    if response.clicked() && !row.change.is_equal() {
                        select = Some(index);
                    }
                }
            });
        if let Some(index) = select {
            self.selected = Some(index);
        }
    }
}

/// Nombre de un final de línea (se traduce al pintarlo).
fn eol_name(eol: LineEnding) -> &'static str {
    match eol {
        LineEnding::Lf => "LF (Unix)",
        LineEnding::Crlf => "CRLF (Windows)",
        LineEnding::Mixed => crate::mark!("mezclados"),
    }
}

// ----------------------------------------------------------------------
// Lo que pone la aplicación
// ----------------------------------------------------------------------

impl App {
    /// La ventana de comparar ficheros, en cada fotograma.
    pub(super) fn file_diff_ui(&mut self, ctx: &egui::Context) {
        let Some(window) = &mut self.diff_window else {
            return;
        };
        window.poll();
        let (open, request) = window.show(ctx);
        if let Some(DiffRequest::SaveLocal { path, data }) = request {
            let result = remote_edit::save_local_copy(&path, &data).map_err(|e| e.to_string());
            if let Some(window) = &mut self.diff_window {
                window.local_saved(result);
            }
        }
        if !open {
            self.diff_window = None;
            self.focus_active_terminal();
        }
    }

    /// Abre la comparación de dos ficheros.
    pub(super) fn open_file_diff(&mut self, tab: u64, left: FileRef, right: FileRef) {
        let left = match self.diff_side(tab, left) {
            Ok(side) => side,
            Err(e) => return self.notify(e, true),
        };
        let right = match self.diff_side(tab, right) {
            Ok(side) => side,
            Err(e) => return self.notify(e, true),
        };
        let mut window = DiffWindow::new(left, right);
        window.left.load();
        window.right.load();
        self.diff_window = Some(window);
    }

    /// Prepara un lado: su nombre y, si es de un servidor, su conexión.
    fn diff_side(&mut self, tab: u64, file: FileRef) -> Result<Side, String> {
        let session: Option<Session> = match &file {
            FileRef::Local(_) => None,
            FileRef::Tab(_) => Some(
                self.tabs
                    .iter()
                    .find(|t| t.id == tab)
                    .and_then(|t| t.session.clone())
                    .ok_or_else(|| {
                        tr("Solo se pueden comparar ficheros de un equipo guardado").to_string()
                    })?,
            ),
            FileRef::Host { id, .. } => Some(
                self.tree
                    .resolved_session(*id)
                    .ok_or_else(|| tr("Ese equipo ya no está en el árbol").to_string())?,
            ),
        };
        let path = file.path();
        let Some(session) = session else {
            return Ok(Side::new(file, path, None));
        };
        if !session.protocol.is_ssh() {
            return Err(tr("Comparar ficheros necesita SFTP: esta conexión no lo es").to_string());
        }
        let source = EditSource {
            endpoint: Some(Box::new(self.endpoint_for(&session)?)),
            ..Default::default()
        };
        let client = remote_edit::spawn(
            self.rt.handle(),
            path.clone(),
            source,
            self.prompter.clone(),
        );
        let title = format!("{} · {path}", session.display_name());
        Ok(Side::new(file, title, Some(client)))
    }

    /// Comparaciones que han pedido las pestañas del explorador.
    pub(super) fn serve_compare_requests(&mut self) {
        let mut asked = None;
        for tab in &mut self.tabs {
            if let TabKind::Sftp(view) = &mut tab.kind
                && let Some((left, right)) = view.requests.compare.take()
            {
                asked = Some((tab.id, left, right));
            }
        }
        if let Some((tab, left, right)) = asked {
            self.open_file_diff(tab, left, right);
        }
    }
}
