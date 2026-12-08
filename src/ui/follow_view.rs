//! La ventana de «📜 Seguir»: los ficheros que se están siguiendo, cada uno
//! con lo que va llegando, con los colores de las reglas de resaltado del
//! terminal ([`crate::highlight`]), un filtro por texto y la pausa.
//!
//! Lo de leer el fichero (y volver a conectar cuando se corta) es de
//! [`crate::sftp::follow`]; aquí solo se guarda lo recibido y se pinta.

use egui::text::LayoutJob;
use egui::{Color32, FontId, RichText, TextFormat};

use super::sftp_view::FileRef;
use super::{App, TabKind};
use crate::i18n::tr;
use crate::model::Session;
use crate::sftp::follow::{self, Buffer, FollowClient, FollowEvent, LineKind};
use crate::theme::TermPalette;
use crate::trf;

/// Un fichero que se está siguiendo.
struct Followed {
    /// Nombre corto, para la pestañita de arriba.
    name: String,
    /// Equipo y ruta completa.
    detail: String,
    client: Option<FollowClient>,
    buffer: Buffer,
    filter: String,
    paused: bool,
    /// Líneas que había cuando se pausó: lo que llega después se guarda,
    /// pero no se ve hasta seguir.
    frozen_at: u64,
    /// La tarea ha terminado, con el motivo si fue un fallo.
    closed: Option<String>,
    /// Aviso de la barra de abajo (lo copiado, lo guardado, un fallo).
    notice: Option<(String, bool)>,
    /// Ir al final en cuanto lleguen líneas nuevas.
    tail: bool,
}

impl Followed {
    /// Líneas que se enseñan ahora (en pausa, las de hasta entonces).
    fn shown(&self) -> usize {
        let all = self.buffer.lines().len();
        if !self.paused {
            return all;
        }
        let front = self.buffer.front();
        self.frozen_at.saturating_sub(front).min(all as u64) as usize
    }

    /// Líneas que han llegado mientras estaba en pausa.
    fn waiting(&self) -> u64 {
        if self.paused {
            self.buffer.pushed().saturating_sub(self.frozen_at)
        } else {
            0
        }
    }
}

/// La ventana con todos los ficheros que se siguen.
#[derive(Default)]
pub struct FollowWindow {
    files: Vec<Followed>,
    current: usize,
}

impl FollowWindow {
    /// Añade un fichero a la ventana (o se va al que ya estaba).
    pub fn add(&mut self, name: String, detail: String, client: FollowClient, max: u32) {
        if let Some(index) = self.files.iter().position(|f| f.detail == detail) {
            self.current = index;
            return;
        }
        self.files.push(Followed {
            name,
            detail,
            client: Some(client),
            buffer: Buffer::new(max),
            filter: String::new(),
            paused: false,
            frozen_at: 0,
            closed: None,
            notice: None,
            tail: true,
        });
        self.current = self.files.len() - 1;
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Recoge lo que han mandado las tareas. `true` si ha llegado algo.
    pub fn poll(&mut self, max: u32) -> bool {
        let mut news = false;
        for file in &mut self.files {
            if file.buffer.max() != max.clamp(follow::MIN_LINES, follow::MAX_LINES) as usize {
                file.buffer.set_max(max);
            }
            let Some(client) = &file.client else {
                continue;
            };
            while let Ok(event) = client.events.try_recv() {
                news = true;
                match event {
                    FollowEvent::Text(text) => file.buffer.push_text(&text),
                    // Un corte o una rotación se cuentan y se sigue, como
                    // hace `tail -F`: no se borra lo que ya se vio.
                    FollowEvent::Note(text) | FollowEvent::Restart(text) => {
                        file.buffer.note(text);
                    }
                    FollowEvent::Closed(error) => {
                        file.closed = Some(error.unwrap_or_default());
                        file.buffer.note(tr("Se ha dejado de seguir el fichero."));
                    }
                }
            }
            if file.closed.is_some() {
                file.client = None;
            }
        }
        news
    }

    pub fn show(&mut self, ctx: &egui::Context, palette: &TermPalette) -> bool {
        let mut open = true;
        egui::Window::new(tr("📜 Seguir ficheros"))
            .id(egui::Id::unique("follow_window"))
            .open(&mut open)
            .default_size([760.0, 460.0])
            .show(ctx, |ui| self.ui(ui, palette));
        open && !self.files.is_empty()
    }

    fn ui(&mut self, ui: &mut egui::Ui, palette: &TermPalette) {
        self.current = self.current.min(self.files.len().saturating_sub(1));
        if self.files.len() > 1 {
            let mut close = None;
            ui.horizontal_wrapped(|ui| {
                for (index, file) in self.files.iter().enumerate() {
                    let waiting = file.waiting();
                    let label = if waiting > 0 {
                        format!("{} ⏸", file.name)
                    } else {
                        file.name.clone()
                    };
                    if ui
                        .selectable_label(index == self.current, label)
                        .on_hover_text(&file.detail)
                        .clicked()
                    {
                        self.current = index;
                    }
                    if ui
                        .small_button("✖")
                        .on_hover_text(tr("Dejar de seguir"))
                        .clicked()
                    {
                        close = Some(index);
                    }
                    ui.separator();
                }
            });
            if let Some(index) = close {
                self.files.remove(index);
                self.current = self.current.min(self.files.len().saturating_sub(1));
            }
            ui.separator();
        }
        let Some(file) = self.files.get_mut(self.current) else {
            return;
        };
        let mut close = false;
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(RichText::new(&file.detail).monospace().strong()).truncate());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(tr("✖ Dejar de seguir"))
                    .on_hover_text(tr("Cierra la conexión de este fichero"))
                    .clicked()
                {
                    close = true;
                }
            });
        });
        controls_ui(ui, file);
        ui.separator();
        lines_ui(ui, file, palette);
        if let Some((text, error)) = &file.notice {
            let color = if *error {
                ui.visuals().error_fg_color
            } else {
                ui.visuals().weak_text_color()
            };
            ui.colored_label(color, text);
        }
        if close {
            self.files.remove(self.current);
        }
    }
}

/// El filtro, la pausa, el recuento y los botones de copiar y guardar.
fn controls_ui(ui: &mut egui::Ui, file: &mut Followed) {
    ui.horizontal_wrapped(|ui| {
        let pause = if file.paused {
            tr("▶ Seguir")
        } else {
            tr("⏸ Pausa")
        };
        if ui
            .button(pause)
            .on_hover_text(tr(
                "En pausa se deja de mover, pero lo que llega se sigue guardando",
            ))
            .clicked()
        {
            file.paused = !file.paused;
            file.frozen_at = file.buffer.pushed();
            file.tail = !file.paused;
        }
        ui.add(
            egui::TextEdit::singleline(&mut file.filter)
                .hint_text(tr("Filtrar por texto…"))
                .desired_width(200.0),
        )
        .on_hover_text(tr(
            "Solo se ven las líneas que lo contienen; al quitarlo vuelven todas (nada se pierde)",
        ));
        if !file.filter.is_empty() && ui.small_button("✖").clicked() {
            file.filter.clear();
        }
        if ui
            .button(tr("📋 Copiar"))
            .on_hover_text(tr("Copia al portapapeles las líneas que se ven"))
            .clicked()
        {
            ui.ctx().copy_text(file.buffer.text(&file.filter));
            file.notice = Some((tr("Copiado al portapapeles").to_string(), false));
        }
        if ui
            .button(tr("💾 Guardar…"))
            .on_hover_text(tr(
                "Guarda en un fichero de este equipo las líneas que se ven",
            ))
            .clicked()
        {
            save_as(file);
        }
        if ui
            .button(tr("🗑 Vaciar"))
            .on_hover_text(tr("Olvida lo recibido hasta ahora; se sigue leyendo"))
            .clicked()
        {
            file.buffer.clear();
            file.frozen_at = file.buffer.pushed();
        }
    });
    ui.horizontal_wrapped(|ui| {
        let shown = file.shown();
        let total = file.buffer.received();
        ui.weak(trf!(
            "{n} líneas ({total} desde el principio); tope: {max}",
            n = shown,
            total,
            max = file.buffer.max()
        ));
        if file.buffer.dropped() > 0 {
            ui.weak(trf!(
                "· se han olvidado las {n} más viejas",
                n = file.buffer.dropped()
            ));
        }
        let waiting = file.waiting();
        if waiting > 0 {
            ui.colored_label(
                crate::theme::warn_color(),
                trf!("· {n} líneas nuevas esperando", n = waiting),
            );
        }
        ui.checkbox(&mut file.tail, tr("Ir al final"));
    });
    if let Some(error) = &file.closed
        && !error.is_empty()
    {
        ui.colored_label(
            ui.visuals().error_fg_color,
            trf!("Se ha dejado de seguir: {error}", error),
        );
    }
}

/// Guarda lo que se ve en un fichero de este equipo.
fn save_as(file: &mut Followed) {
    let name = file
        .detail
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("registro")
        .to_string();
    let Some(path) = rfd::FileDialog::new()
        .set_title(tr("Guardar lo que se ve"))
        .set_file_name(format!("{name}.txt"))
        .save_file()
    else {
        return;
    };
    let text = file.buffer.text(&file.filter);
    file.notice = Some(match std::fs::write(&path, text) {
        Ok(()) => (trf!("Guardado en {path}", path = path.display()), false),
        Err(e) => (
            trf!(
                "No se pudo guardar en {path}: {error}",
                path = path.display(),
                error = e.to_string()
            ),
            true,
        ),
    });
}

/// Las líneas, con los colores de las reglas de resaltado.
fn lines_ui(ui: &mut egui::Ui, file: &mut Followed, palette: &TermPalette) {
    let rules = crate::highlight::current();
    let font = FontId::monospace(palette.font_size.clamp(9.0, 24.0));
    let row_height = ui.ctx().fonts_mut(|f| f.row_height(&font));
    let shown = file.shown();
    let visible: Vec<&follow::Line> = file
        .buffer
        .lines()
        .iter()
        .take(shown)
        .filter(|line| passes(line, &file.filter))
        .collect();
    let notice_color = crate::theme::warn_color();
    let text_color = ui.visuals().text_color();
    egui::ScrollArea::both()
        .id_salt("follow_lines")
        .auto_shrink([false, false])
        .stick_to_bottom(file.tail)
        .show_rows(ui, row_height, visible.len(), |ui, range| {
            for line in &visible[range] {
                let job = match line.kind {
                    LineKind::Notice => plain(&line.text, notice_color, font.clone()),
                    LineKind::Data => {
                        colored(&line.text, text_color, font.clone(), &rules, palette)
                    }
                };
                ui.label(job);
            }
        });
    if visible.is_empty() {
        // (El hueco de la lista ya está ocupado: el aviso va debajo.)
        ui.weak(if file.buffer.lines().is_empty() {
            tr("Esperando líneas nuevas…")
        } else {
            tr("Ninguna línea contiene el filtro.")
        });
    }
}

fn passes(line: &follow::Line, filter: &str) -> bool {
    let needle = crate::palette::normalize(filter.trim());
    needle.is_empty()
        || line.kind == LineKind::Notice
        || crate::palette::normalize(&line.text).contains(&needle)
}

// ----------------------------------------------------------------------
// Lo que pone la aplicación: la conexión y la ventana
// ----------------------------------------------------------------------

impl App {
    /// La ventana de los ficheros que se siguen, en cada fotograma.
    pub(super) fn follow_ui(&mut self, ctx: &egui::Context) {
        let Some(window) = &mut self.follow_window else {
            return;
        };
        window.poll(self.settings.follow_lines);
        let palette = crate::theme::terminal_palette();
        if !window.show(ctx, &palette) {
            self.follow_window = None;
            self.focus_active_terminal();
        }
    }

    /// «📜 Seguir»: empieza a seguir ese fichero en su ventana. El equipo
    /// sale de la pestaña (el panel derecho) o del árbol (el izquierdo); un
    /// fichero de este equipo se lee sin conexión.
    pub(super) fn open_follow(&mut self, tab: u64, file: FileRef) {
        let session: Option<Session> = match &file {
            FileRef::Local(_) => None,
            FileRef::Tab(_) => match self.tabs.iter().find(|t| t.id == tab) {
                Some(tab) => match &tab.session {
                    Some(session) => Some(session.clone()),
                    None => {
                        return self.notify(
                            tr("Solo se pueden seguir ficheros de un equipo guardado"),
                            true,
                        );
                    }
                },
                None => return,
            },
            FileRef::Host { id, .. } => match self.tree.resolved_session(*id) {
                Some(session) => Some(session),
                None => return self.notify(tr("Ese equipo ya no está en el árbol"), true),
            },
        };
        let path = file.path();
        let lines = self.settings.follow_lines;
        let waker = self.prompter.waker();
        let (detail, client) = match session {
            None => (
                path.clone(),
                follow::spawn(
                    self.rt.handle(),
                    follow::LocalSource {
                        path: std::path::PathBuf::from(&path),
                    },
                    follow::TAIL_BYTES,
                    waker,
                ),
            ),
            Some(session) if !session.protocol.is_ssh() => {
                return self.notify(
                    tr("Seguir un fichero necesita SFTP: esta conexión no lo es"),
                    true,
                );
            }
            Some(session) => {
                let endpoint = match self.endpoint_for(&session) {
                    Ok(endpoint) => endpoint,
                    Err(e) => return self.notify(e, true),
                };
                let source = follow::RemoteSource::new(
                    path.clone(),
                    Box::new(endpoint),
                    self.prompter.clone(),
                );
                (
                    format!("{} · {path}", session.display_name()),
                    follow::spawn(self.rt.handle(), source, follow::TAIL_BYTES, waker),
                )
            }
        };
        self.follow_window.get_or_insert_with(Default::default).add(
            file.name(),
            detail,
            client,
            lines,
        );
    }

    /// Ficheros que las pestañas del explorador han pedido seguir.
    pub(super) fn serve_follow_requests(&mut self) {
        let mut asked = vec![];
        for tab in &mut self.tabs {
            if let TabKind::Sftp(view) = &mut tab.kind
                && let Some(file) = view.requests.follow.take()
            {
                asked.push((tab.id, file));
            }
        }
        for (tab, file) in asked {
            self.open_follow(tab, file);
        }
    }
}

fn plain(text: &str, color: Color32, font: FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(text, 0.0, TextFormat::simple(font, color));
    job
}

/// La línea con los tramos que pintan las reglas de resaltado.
fn colored(
    text: &str,
    base: Color32,
    font: FontId,
    rules: &crate::highlight::Compiled,
    palette: &TermPalette,
) -> LayoutJob {
    let chars: Vec<char> = text.chars().collect();
    let spans = rules.spans(&chars);
    if spans.is_empty() {
        return plain(text, base, font);
    }
    // Los tramos vienen en índices de carácter: se pasan a bytes.
    let mut offsets: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    offsets.push(text.len());
    let mut job = LayoutJob::default();
    let mut at = 0;
    for (range, color) in spans {
        let (start, end) = (offsets[range.start], offsets[range.end]);
        if at < start {
            job.append(
                &text[at..start],
                0.0,
                TextFormat::simple(font.clone(), base),
            );
        }
        job.append(
            &text[start..end],
            0.0,
            TextFormat::simple(font.clone(), color.resolve(palette)),
        );
        at = end;
    }
    if at < text.len() {
        job.append(&text[at..], 0.0, TextFormat::simple(font, base));
    }
    job
}
