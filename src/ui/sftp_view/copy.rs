//! «Copiar a otro servidor…»: lo seleccionado en el panel remoto va a otra
//! pestaña SFTP abierta o a un equipo guardado (que se conecta para ello).
//! La vista no conoce las demás pestañas ni el árbol: pide a la aplicación
//! los destinos posibles ([`super::Requests::copy_targets`]), enseña este
//! diálogo y, confirmado, la aplicación le da la conexión de destino
//! ([`SftpView::start_remote_copy`]).

use egui::RichText;
use uuid::Uuid;

use super::{SftpState, SftpView, TransferKind, TransferRow};
use crate::i18n::tr;
use crate::sftp::bookmarks::Bookmark;
use crate::sftp::{OnConflict, RemoteTarget, SftpCmd, join_remote};
use crate::trf;

/// Adónde se puede copiar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// Otra pestaña SFTP abierta (su identificador).
    Tab(u64),
    /// Un equipo guardado en el árbol.
    Session(Uuid),
}

/// Un destino posible, como se enseña.
#[derive(Debug, Clone, PartialEq)]
pub struct CopyTarget {
    pub kind: TargetKind,
    /// Título de la pestaña o nombre del equipo.
    pub name: String,
    /// `usuario@equipo:puerto` y, en los guardados, su carpeta del árbol.
    pub detail: String,
    /// Carpeta que se propone: la que muestra la pestaña, o `~`.
    pub folder: String,
    /// Marcadores del equipo, para elegir la carpeta de destino.
    pub bookmarks: Vec<Bookmark>,
}

/// Una copia confirmada en el diálogo.
#[derive(Debug, Clone, PartialEq)]
pub struct CopyRequest {
    /// Rutas del servidor de esta pestaña, con si son carpetas.
    pub sources: Vec<(String, bool)>,
    pub target: TargetKind,
    /// Carpeta del destino (puede empezar por `~`).
    pub dest_dir: String,
}

pub(super) struct CopyDialog {
    sources: Vec<(String, bool)>,
    targets: Vec<CopyTarget>,
    filter: String,
    chosen: Option<usize>,
    dest_dir: String,
    focused: bool,
}

impl CopyDialog {
    pub(super) fn new(sources: Vec<(String, bool)>, targets: Vec<CopyTarget>) -> Self {
        // Con un solo destino posible, ya está elegido.
        let chosen = (targets.len() == 1).then_some(0);
        let dest_dir = chosen.map_or_else(String::new, |i| targets[i].folder.clone());
        Self {
            sources,
            targets,
            filter: String::new(),
            chosen,
            dest_dir,
            focused: false,
        }
    }

    #[cfg(test)]
    pub(super) fn dest_dir(&self) -> &str {
        &self.dest_dir
    }

    /// Pinta el diálogo. `Some(Some(..))` al confirmar y `Some(None)` al
    /// cancelar.
    pub(super) fn ui(&mut self, ui: &mut egui::Ui) -> Option<Option<CopyRequest>> {
        ui.heading(tr("Copiar a otro servidor"));
        let names: Vec<&str> = self
            .sources
            .iter()
            .map(|(path, _)| path.rsplit('/').next().unwrap_or(path))
            .collect();
        let shown = match names.len() {
            1 => names[0].to_string(),
            n if n <= 3 => names.join(", "),
            n => trf!(
                "{first}, {second} y {rest} más",
                first = names[0],
                second = names[1],
                rest = n - 2
            ),
        };
        ui.add(egui::Label::new(RichText::new(shown).monospace()).truncate());
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.label(tr("Destino:"));
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text(tr("Buscar equipo o pestaña…"))
                    .desired_width(f32::INFINITY),
            );
            if !self.focused {
                resp.request_focus();
                self.focused = true;
            }
        });
        let needle = crate::palette::normalize(self.filter.trim());
        let matches = |target: &CopyTarget| {
            needle.is_empty()
                || crate::palette::normalize(&format!("{} {}", target.name, target.detail))
                    .contains(&needle)
        };
        let mut picked = None;
        egui::ScrollArea::vertical()
            .id_salt("sftp_copy_targets")
            .max_height(230.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let tabs = self
                    .targets
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| matches!(t.kind, TargetKind::Tab(_)) && matches(t));
                let saved = self
                    .targets
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| matches!(t.kind, TargetKind::Session(_)) && matches(t));
                for (title, icon, list) in [
                    (tr("Pestañas SFTP abiertas"), "📂", tabs.collect::<Vec<_>>()),
                    (
                        tr("Equipos guardados (se conecta para la copia)"),
                        "🖧",
                        saved.collect(),
                    ),
                ] {
                    if list.is_empty() {
                        continue;
                    }
                    ui.label(RichText::new(title).strong());
                    for (index, target) in list {
                        let selected = self.chosen == Some(index);
                        let text = format!("{icon} {}", target.name);
                        let resp = ui
                            .horizontal(|ui| {
                                let resp = ui.selectable_label(selected, text);
                                ui.add(
                                    egui::Label::new(RichText::new(&target.detail).weak())
                                        .truncate(),
                                );
                                resp
                            })
                            .inner;
                        if resp.clicked() {
                            picked = Some(index);
                        }
                    }
                }
                if self.targets.is_empty() {
                    ui.label(
                        RichText::new(tr(
                            "No hay otras pestañas SFTP abiertas ni equipos SSH guardados.",
                        ))
                        .weak(),
                    );
                }
            });
        if let Some(index) = picked {
            self.chosen = Some(index);
            self.dest_dir = self.targets[index].folder.clone();
        }
        ui.separator();

        let target = self.chosen.and_then(|i| self.targets.get(i));
        ui.horizontal(|ui| {
            ui.label(tr("Carpeta de destino:"));
            let marks = target.map_or(&[][..], |t| &t.bookmarks[..]);
            // De derecha a izquierda: el menú de marcadores y, en lo que
            // queda, la carpeta.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !marks.is_empty() {
                    ui.menu_button("🔖", |ui| {
                        for mark in marks {
                            if ui.button(mark.label()).on_hover_text(&mark.path).clicked() {
                                self.dest_dir = mark.path.clone();
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_hover_text(tr("Marcadores del destino"));
                }
                let edit = egui::TextEdit::singleline(&mut self.dest_dir)
                    .desired_width(ui.available_width());
                ui.add_enabled(target.is_some(), edit);
            });
        });
        if let Some(target) = target {
            let note = match target.kind {
                TargetKind::Tab(_) => tr(
                    "Los datos pasan por este equipo en flujo, sin guardarse en el disco, sobre \
                     la conexión que ya tiene esa pestaña.",
                ),
                TargetKind::Session(_) => tr(
                    "Se conectará a ese equipo solo para la copia. Los datos pasan por este \
                     equipo en flujo, sin guardarse en el disco.",
                ),
            };
            ui.label(RichText::new(note).weak());
        }

        let mut outcome = None;
        let valid = target.is_some() && !self.dest_dir.trim().is_empty();
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.horizontal(|ui| {
            if ui
                .add_enabled(valid, egui::Button::new(tr("Copiar")))
                .clicked()
                || (enter && valid)
            {
                outcome = Some(Some(CopyRequest {
                    sources: self.sources.clone(),
                    target: self.targets[self.chosen.unwrap_or_default()].kind,
                    dest_dir: self.dest_dir.trim().to_string(),
                }));
            }
            if ui.button(tr("Cancelar")).clicked() {
                outcome = Some(None);
            }
        });
        outcome
    }
}

impl SftpView {
    /// Pide a la aplicación adónde se puede copiar lo seleccionado.
    pub(super) fn ask_copy_targets(&mut self) {
        if self.state != SftpState::Ready || self.remote_sel.is_empty() {
            return;
        }
        let sources = self
            .remote_entries
            .iter()
            .filter(|e| self.remote_sel.contains(&e.name))
            .map(|e| (join_remote(&self.remote_path, &e.name), e.is_dir))
            .collect();
        self.requests.copy_targets = Some(sources);
    }

    /// Enseña el diálogo para elegir el destino de una copia (la respuesta
    /// de la aplicación a [`super::Requests::copy_targets`]).
    pub fn open_copy_dialog(&mut self, sources: Vec<(String, bool)>, targets: Vec<CopyTarget>) {
        if sources.is_empty() || self.dialog.is_some() {
            return;
        }
        self.dialog = Some(super::Dialog::Copy(Box::new(CopyDialog::new(
            sources, targets,
        ))));
    }

    /// Lanza una copia confirmada, con la conexión de destino que pone la
    /// aplicación. `host` es como se nombra el destino.
    pub fn start_remote_copy(&mut self, request: CopyRequest, target: RemoteTarget, host: String) {
        if self.state != SftpState::Ready || request.sources.is_empty() {
            return;
        }
        let id = self.new_id();
        let label = match &request.sources[..] {
            [(path, _)] => trf!(
                "{name} ➡ {host}",
                name = path.rsplit('/').next().unwrap_or(path),
                host
            ),
            many => trf!("{n} elementos ➡ {host}", n = many.len(), host),
        };
        let mut row = TransferRow::new(id, TransferKind::Copy, label, id);
        if let TargetKind::Tab(tab) = request.target {
            row.dest_tab = Some(tab);
        }
        self.transfers.push(row);
        let _ = self.client.cmd.send(SftpCmd::CopyRemote {
            id,
            sources: request.sources.into_iter().map(|(path, _)| path).collect(),
            target,
            dest_dir: request.dest_dir,
            host,
            on_conflict: OnConflict::Ask,
        });
    }
}
