//! Ficheros por el portapapeles en la pestaña de un escritorio remoto (hoy,
//! RDP): los botones de la cabecera, el progreso de la descarga, la
//! pregunta por los ficheros que ya existen y soltar ficheros sobre la
//! imagen. También los avisos que da la sesión mientras dura.

use std::path::PathBuf;
use std::time::Duration;

use egui::RichText;

use super::{Baseline, DesktopState, DesktopView, trace};
use crate::desktop::DesktopInput;
use crate::desktop::files::{FileEvent, FileOrder, Progress, RemoteFiles};
use crate::i18n::tr;
use crate::mask;
use crate::trf;
use crate::ui::modal;
use crate::ui::util::format_size;

/// Lo que se enseña un aviso en la cabecera (en segundos).
const NOTICE_SECONDS: f64 = 15.0;
/// Lo que se espera, como mucho, a saber el texto del portapapeles local
/// antes de ofrecer ficheros (menos que el margen con el que [`super::KeyRelay`]
/// distingue un «pegar» pedido de un Ctrl+V).
const BASELINE_WAIT: f64 = 0.45;
/// Nombres que se enseñan, como mucho, en una lista.
const SHOWN_NAMES: usize = 8;

/// Estado de los ficheros de una pestaña.
#[derive(Default)]
pub(super) struct FileTransfers {
    /// El servidor admite ficheros en el portapapeles.
    available: bool,
    /// El servidor ha dicho si los admite (solo RDP lo dice).
    negotiated: bool,
    /// Lo copiado en el remoto, si son ficheros.
    remote: Option<RemoteFiles>,
    /// Descarga en curso.
    progress: Option<Progress>,
    notice: Option<Notice>,
    /// Guardar en una carpeta donde ya existen algunos: falta decidir qué
    /// hacer con ellos.
    confirm: Option<Confirm>,
    /// Esa pregunta estaba a la vista: al quitarse, el teclado vuelve al
    /// escritorio.
    asking: bool,
    /// Ficheros que se ofrecerán en cuanto se sepa el texto del
    /// portapapeles local (y hasta cuándo se espera a saberlo).
    pending_offer: Option<(Vec<PathBuf>, f64)>,
}

struct Notice {
    text: String,
    error: bool,
    /// Desde cuándo se enseña (se fija al pintarlo por primera vez).
    since: Option<f64>,
}

struct Confirm {
    list: u64,
    folder: PathBuf,
    existing: Vec<PathBuf>,
}

impl FileTransfers {
    pub(super) fn on_event(&mut self, event: FileEvent) {
        match event {
            FileEvent::Available(available) => {
                self.available = available;
                self.negotiated = true;
            }
            FileEvent::Remote(files) => {
                self.remote = files.filter(|files| !files.entries.is_empty());
                // Lo que se iba a guardar ya no es lo copiado.
                if self
                    .confirm
                    .as_ref()
                    .is_some_and(|c| self.remote.as_ref().is_none_or(|r| r.id != c.list))
                {
                    self.confirm = None;
                }
            }
            FileEvent::Progress(progress) => self.progress = progress,
            FileEvent::Notice { text, error } => {
                self.notice = Some(Notice {
                    text,
                    error,
                    since: None,
                });
            }
        }
    }

    /// Quita el aviso, sin esperar a que pase su rato.
    pub(super) fn dismiss_notice(&mut self) {
        self.notice = None;
    }

    /// La sesión ha terminado.
    pub(super) fn closed(&mut self) {
        self.available = false;
        self.negotiated = false;
        self.remote = None;
        self.progress = None;
        self.confirm = None;
        self.pending_offer = None;
    }
}

/// Lista corta de rutas, para un texto de ayuda o una pregunta. (Con el modo
/// presentación, sin los nombres que se conocen: véase `crate::mask`.)
fn short_list<'a>(paths: impl ExactSizeIterator<Item = &'a std::path::Path>) -> String {
    let total = paths.len();
    let mut lines: Vec<String> = paths
        .take(SHOWN_NAMES)
        .map(|path| format!("• {}", mask::names(&path.display().to_string())))
        .collect();
    if total > SHOWN_NAMES {
        lines.push(trf!("…y {n} más", n = total - SHOWN_NAMES));
    }
    lines.join("\n")
}

impl DesktopView {
    /// Lo que la sesión añade a la cabecera de la pestaña: los controles de
    /// ficheros (si el servidor los admite en el portapapeles) y el último
    /// aviso de la sesión.
    pub fn header_extras(&mut self, ui: &mut egui::Ui) {
        if self.state != DesktopState::Connected {
            return;
        }
        if self.files.available {
            self.file_controls(ui);
        }
        self.notice_ui(ui);
        self.confirm_ui(&ui.ctx().clone());
    }

    /// Controles de ficheros por el portapapeles.
    fn file_controls(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some(progress) = &self.files.progress {
            let fraction = if progress.total_bytes > 0 {
                progress.done_bytes as f32 / progress.total_bytes as f32
            } else {
                0.0
            };
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_width(160.0)
                    .text(trf!(
                        "⬇ {done} de {total}",
                        done = format_size(progress.done_bytes),
                        total = format_size(progress.total_bytes)
                    )),
            )
            .on_hover_text(trf!(
                "Fichero {n} de {count}: {name}",
                n = (progress.files_done + 1).min(progress.files.max(1)),
                count = progress.files,
                name = mask::names(&progress.current)
            ));
            if ui
                .button(tr("⏹ Cancelar"))
                .on_hover_text(tr(
                    "Cancela la descarga (el fichero que esté a medias se borra)",
                ))
                .clicked()
            {
                self.send(DesktopInput::Files(FileOrder::Cancel));
            }
        }
        // Los textos completos de los botones; si no caben en lo que queda
        // de cabecera, van abreviados (y enteros en la ayuda). La cabecera
        // nunca pasa a dos líneas: cambiaría el tamaño de la pestaña y, con
        // él, el del escritorio remoto.
        let upload_full = tr("⬆ Copiar ficheros al portapapeles remoto…").to_string();
        let save = self
            .files
            .remote
            .as_ref()
            .filter(|_| self.files.progress.is_none())
            .map(|remote| {
                let full = match remote.file_count() {
                    0 => tr("⬇ Guardar las carpetas copiadas en el equipo remoto…").to_string(),
                    1 => tr("⬇ Guardar el fichero copiado en el equipo remoto…").to_string(),
                    n => trf!(
                        "⬇ Guardar los {n} ficheros copiados en el equipo remoto…",
                        n
                    ),
                };
                let short = match remote.file_count() {
                    0 => tr("⬇ Guardar las carpetas…").to_string(),
                    1 => tr("⬇ Guardar el fichero…").to_string(),
                    n => trf!("⬇ Guardar {n} ficheros…", n),
                };
                let mut help = trf!(
                    "{size} en total. Elige la carpeta de destino: nada se sobrescribe sin \
                     preguntar.",
                    size = format_size(remote.total_size())
                );
                help.push_str("\n\n");
                help.push_str(&short_list(remote.entries.iter().map(|e| e.path.as_path())));
                match remote.renamed {
                    0 => {}
                    1 => {
                        help.push_str("\n\n");
                        help.push_str(tr("Se ha cambiado 1 nombre que no valía en este equipo."));
                    }
                    n => {
                        help.push_str("\n\n");
                        help.push_str(&trf!(
                            "Se han cambiado {n} nombres que no valían en este equipo.",
                            n
                        ));
                    }
                }
                (full, short, help)
            });
        let width = |ui: &egui::Ui, text: &str| {
            let font = egui::TextStyle::Button.resolve(ui.style());
            let galley = ui
                .painter()
                .layout_no_wrap(text.to_string(), font, egui::Color32::WHITE);
            galley.size().x + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x
        };
        let needed =
            save.as_ref().map_or(0.0, |(full, ..)| width(ui, full)) + width(ui, &upload_full);
        // (Algo de sitio para el aviso que pueda venir detrás.)
        let compact = ui.available_width() < needed + 60.0;
        if let Some((full, short, mut help)) = save {
            let label = if compact {
                help = format!("{full}\n\n{help}");
                short
            } else {
                full
            };
            if ui.button(label).on_hover_text(help).clicked()
                && let Some(folder) = rfd::FileDialog::new()
                    .set_title(tr("Carpeta donde guardar los ficheros"))
                    .pick_folder()
            {
                self.save_remote(folder);
            }
        }
        let upload_help = tr(
            "Elige ficheros de este equipo para pegarlos en el remoto con Ctrl+V (por \
             ejemplo, en el Explorador de Windows). También puedes soltarlos sobre el \
             escritorio remoto.",
        );
        let (upload_label, upload_help) = if compact {
            (
                tr("⬆ Copiar ficheros…").to_string(),
                format!("{upload_full}\n\n{upload_help}"),
            )
        } else {
            (upload_full, upload_help.to_string())
        };
        if ui.button(upload_label).on_hover_text(upload_help).clicked()
            && let Some(paths) = rfd::FileDialog::new()
                .set_title(tr("Ficheros que copiar al portapapeles remoto"))
                .pick_files()
        {
            self.begin_offer(paths, &ctx);
        }
    }

    /// El último aviso, durante un rato.
    fn notice_ui(&mut self, ui: &mut egui::Ui) {
        let Some(notice) = &mut self.files.notice else {
            return;
        };
        let now = ui.input(|i| i.time);
        let since = *notice.since.get_or_insert(now);
        if now - since > NOTICE_SECONDS {
            self.files.notice = None;
            return;
        }
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(NOTICE_SECONDS - (now - since)));
        let notice_text = mask::foreign(&notice.text).into_owned();
        let text = RichText::new(&notice_text);
        let text = if notice.error {
            text.color(ui.visuals().error_fg_color)
        } else {
            text.weak()
        };
        let font = egui::TextStyle::Body.resolve(ui.style());
        let whole = ui
            .painter()
            .layout_no_wrap(notice_text, font, egui::Color32::WHITE);
        // (Si no cabe, egui enseña el texto entero al pasar el ratón.)
        let shown = ui.add(egui::Label::new(text).truncate());
        self.header.missing = (whole.size().x - shown.rect.width()).max(0.0);
    }

    /// Guardar lo copiado en el remoto en `folder`, preguntando antes si
    /// algo ya existe.
    fn save_remote(&mut self, folder: PathBuf) {
        let Some(remote) = &self.files.remote else {
            return;
        };
        let existing = remote.existing_in(&folder);
        if existing.is_empty() {
            self.send(DesktopInput::Files(FileOrder::Save {
                list: remote.id,
                folder,
                overwrite: false,
            }));
        } else {
            self.files.confirm = Some(Confirm {
                list: remote.id,
                folder,
                existing,
            });
        }
    }

    /// ¿Qué hacer con los ficheros que ya existen?
    fn confirm_ui(&mut self, ctx: &egui::Context) {
        let Some(confirm) = &self.files.confirm else {
            // (También se quita sola, si en el remoto se copia otra cosa.)
            if std::mem::take(&mut self.files.asking) {
                self.request_focus();
            }
            return;
        };
        let id = egui::Id::unique("rdp_files_confirm");
        if !modal::turn(ctx, id) {
            return;
        }
        self.files.asking = true;
        // `Some(None)`: cancelar; `Some(Some(sobrescribir))`: guardar.
        let mut answer: Option<Option<bool>> = None;
        egui::Modal::new(id).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(460.0);
            ui.heading(tr("Algunos ficheros ya existen"));
            let shown: Vec<_> = confirm
                .existing
                .iter()
                .map(|path| path.strip_prefix(&confirm.folder).unwrap_or(path))
                .collect();
            let folder = confirm.folder.display().to_string();
            let folder = mask::names(&folder);
            ui.label(match shown.len() {
                1 => trf!(
                    "En {folder} ya hay un fichero con el mismo nombre que uno de los copiados:",
                    folder
                ),
                n => trf!(
                    "En {folder} ya hay {n} ficheros con el mismo nombre que los copiados:",
                    folder,
                    n
                ),
            });
            ui.add(
                egui::Label::new(RichText::new(short_list(shown.into_iter())).monospace()).wrap(),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .button(tr("Sustituir"))
                    .on_hover_text(tr(
                        "Los ficheros que ya existen se sustituyen por los copiados",
                    ))
                    .clicked()
                {
                    answer = Some(Some(true));
                }
                if ui
                    .button(tr("Omitir"))
                    .on_hover_text(tr(
                        "Se guardan solo los que no existen; los demás no se tocan",
                    ))
                    .clicked()
                {
                    answer = Some(Some(false));
                }
                if ui.button(tr("Cancelar")).clicked() {
                    answer = Some(None);
                }
            });
            if answer.is_none() && modal::pressed(ui, egui::Key::Escape) {
                answer = Some(None);
            }
        });
        let Some(answer) = answer else {
            return;
        };
        let Some(confirm) = self.files.confirm.take() else {
            return;
        };
        ctx.request_repaint();
        if let Some(overwrite) = answer {
            self.send(DesktopInput::Files(FileOrder::Save {
                list: confirm.list,
                folder: confirm.folder,
                overwrite,
            }));
        }
    }

    /// Ofrece ficheros al remoto. Antes se averigua el texto del
    /// portapapeles local: el Ctrl+V con que se pegarán en el remoto lo
    /// entregará también, y la sesión debe reconocerlo para no sustituir con
    /// él a los ficheros. Viaja con la oferta (`local_text`).
    fn begin_offer(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        if paths.is_empty() {
            return;
        }
        trace(format_args!(
            "se ofrecen {} rutas elegidas o soltadas",
            paths.len()
        ));
        if self.clipboard {
            let now = ctx.input(|i| i.time);
            self.keys.clipboard_requested = Some(now);
            self.keys.baseline = Baseline::Waiting;
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            self.files.pending_offer = Some((paths, now + BASELINE_WAIT));
            // (Para pegarlos luego con Ctrl+V, el foco a la imagen.)
            self.want_focus = true;
            ctx.request_repaint();
        } else {
            self.send(DesktopInput::Files(FileOrder::Offer {
                paths,
                local_text: None,
            }));
        }
    }

    /// Envía la oferta pendiente en cuanto se sabe el texto del portapapeles
    /// local (o se ha esperado bastante: sin texto, el sistema no contesta).
    pub(super) fn flush_pending_offer(&mut self, ui: &egui::Ui) {
        let Some((_, deadline)) = &self.files.pending_offer else {
            return;
        };
        let now = ui.input(|i| i.time);
        let known = matches!(self.keys.baseline, Baseline::Got(_));
        if !known && now < *deadline {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
            return;
        }
        if let Some((paths, _)) = self.files.pending_offer.take() {
            self.keys.clipboard_requested = None;
            let local_text = match std::mem::take(&mut self.keys.baseline) {
                Baseline::Got(text) => text,
                _ => {
                    trace(format_args!(
                        "el portapapeles local no tenía texto (o no contestó a tiempo)"
                    ));
                    None
                }
            };
            self.send(DesktopInput::Files(FileOrder::Offer { paths, local_text }));
            // El Ctrl+V pulsado mientras se esperaba: ahora (la sesión lo
            // retiene hasta que el remoto acepte los ficheros).
            if std::mem::take(&mut self.keys.paste_after_offer) {
                let mut send = self.sender();
                self.keys.ctrl_shortcut(b'v', &mut send);
            }
        }
    }

    /// Atiende lo que se suelta sobre la pestaña: lo ofrece al portapapeles
    /// remoto. Devuelve `true` mientras haya algo encima, para indicarlo.
    pub(super) fn accept_dropped_files(&mut self, ui: &egui::Ui) -> bool {
        if !self.files.available {
            // Un servidor RDP que no admite ficheros: que no parezca que
            // se ha copiado algo.
            if self.files.negotiated && ui.input(|i| !i.raw.dropped_files.is_empty()) {
                self.files.on_event(FileEvent::Notice {
                    text: tr("Este servidor no admite ficheros en el portapapeles").into(),
                    error: true,
                });
            }
            return false;
        }
        let (hovering, dropped) =
            ui.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
        if !hovering && dropped.is_empty() {
            return false;
        }
        // Con un diálogo encima, lo que se suelta es para él.
        let covered = self.files.confirm.is_some()
            || ui.ctx().memory(|m| {
                m.top_modal_layer().is_some()
                    || m.areas()
                        .visible_layer_ids()
                        .iter()
                        .any(|layer| layer.order == egui::Order::Middle)
            });
        if covered {
            return false;
        }
        let paths: Vec<PathBuf> = dropped
            .iter()
            .map(|file| file.path().to_path_buf())
            .filter(|path| !path.as_os_str().is_empty())
            .collect();
        if !paths.is_empty() {
            let ctx = ui.ctx().clone();
            self.begin_offer(paths, &ctx);
        }
        hovering
    }

    /// Indicación de que lo que se arrastra se copiará al portapapeles
    /// remoto al soltarlo.
    pub(super) fn drop_hint(ui: &egui::Ui, rect: egui::Rect) {
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("rdp_drop_hint"),
        ));
        let visuals = ui.visuals();
        painter.rect_filled(rect, 0.0, visuals.extreme_bg_color.gamma_multiply(0.85));
        painter.rect_stroke(
            rect.shrink(10.0),
            8.0,
            egui::Stroke::new(2.0, visuals.selection.bg_fill),
            egui::StrokeKind::Inside,
        );
        let color = visuals.strong_text_color();
        let galley = painter.layout(
            tr("⬆ Suelta los ficheros para copiarlos al portapapeles remoto; después, pégalos allí con Ctrl+V")
                .to_string(),
            egui::FontId::proportional(20.0),
            color,
            rect.width() - 60.0,
        );
        painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::files::RemoteEntry;
    use crate::desktop::{DesktopBackend, DesktopEvent, Framebuffer};
    use crate::ui::host_combo::tests::Screen;

    /// Al irse la pregunta por los ficheros que ya existen, se conteste lo
    /// que se conteste (o se quite sola), el teclado vuelve al escritorio.
    #[test]
    fn the_keyboard_comes_back_after_the_question() {
        const QUESTION: &str = "Algunos ficheros ya existen";
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("notas.txt"), "").unwrap();
        let copied = |id| {
            DesktopEvent::Files(FileEvent::Remote(Some(RemoteFiles {
                id,
                entries: vec![RemoteEntry {
                    path: "notas.txt".into(),
                    is_dir: false,
                    size: Some(1),
                }],
                renamed: 0,
            })))
        };
        let (input, mut orders) = tokio::sync::mpsc::unbounded_channel();
        let (session, events) = std::sync::mpsc::channel();
        let view = DesktopView::new(
            DesktopBackend {
                input,
                events,
                frame: Framebuffer::shared(800, 500),
            },
            true,
        );
        session.send(DesktopEvent::Connected).unwrap();
        let mut screen = Screen::new(view, |view, ui| {
            view.header(ui, |ui, view| view.header_extras(ui));
            view.ui(ui);
        });
        let mut typed = |screen: &mut Screen<DesktopView>| {
            while orders.try_recv().is_ok() {}
            screen.write("a");
            let mut sent = std::iter::from_fn(|| orders.try_recv().ok());
            sent.any(|order| order == DesktopInput::Text("a".into()))
        };
        screen.state.request_focus();
        screen.settle();
        assert!(typed(&mut screen));
        for answer in ["Sustituir", "Omitir", "Cancelar", "Escape", "otra copia"] {
            session.send(copied(1)).unwrap();
            screen.settle();
            screen.state.save_remote(folder.path().to_owned());
            screen.settle();
            assert!(screen.sees(QUESTION));
            assert!(!typed(&mut screen), "con la pregunta delante");
            match answer {
                "Escape" => screen.key(egui::Key::Escape),
                "otra copia" => session.send(copied(2)).unwrap(),
                button => screen.click(button),
            }
            screen.settle();
            assert!(!screen.sees(QUESTION));
            assert!(typed(&mut screen), "{answer}");
        }
    }
}
