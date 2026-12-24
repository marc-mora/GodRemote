//! La pestaña de «📜 Seguir»: un fichero del que se va viendo lo que se le
//! añade, con los colores de las reglas de resaltado del terminal
//! ([`crate::highlight`]), un filtro por texto y la pausa.
//!
//! Lo de leer el fichero (y volver a conectar cuando se corta) es de
//! [`crate::sftp::follow`]; aquí solo se guarda lo recibido y se pinta.
//!
//! Cada fichero va en **su propia pestaña**, como el terminal o el
//! explorador: así se renombra, se desacopla en su ventana, entra en un
//! espacio de trabajo y vuelve con `Ctrl+Mayús+Z` como cualquier otra. Al
//! cerrar la pestaña se corta su conexión (lo hace `FollowClient` al
//! soltarse).

use std::collections::HashMap;
use std::ops::Range;

use egui::text::LayoutJob;
use egui::{Color32, FontId, RichText, TextFormat};

use super::sftp_view::FileRef;
use super::{App, TabKind, root_files};
use crate::highlight::{Clock, Compiled, HlColor, Watch};
use crate::i18n::tr;
use crate::model::Session;
use crate::sftp::follow::{self, Buffer, FollowClient, FollowEvent, LineKind};
use crate::sftp::root::PaneLink;
use crate::theme::TermPalette;
use crate::trf;

/// Un fichero que se está siguiendo, con lo recibido de él.
pub struct FollowView {
    /// Ruta del fichero, tal cual (con ella se vuelve a abrir la pestaña).
    path: String,
    /// «equipo · /ruta», o la ruta sola si es de este equipo.
    detail: String,
    /// Se lee como root, y el panel del explorador del que le viene.
    root: Option<PaneLink>,
    /// Es de un equipo: si se deja de seguir, se puede volver a conectar.
    remote: bool,
    /// Se ha pedido volver a seguirlo: lo recoge la aplicación.
    resume: bool,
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
    /// Han llegado líneas desde la última vez que se preguntó (para marcar
    /// la pestaña cuando no se ve).
    news: bool,
    /// Lo que cuenta la conexión de sus algoritmos SSH (lo pone la app).
    pub algorithms: crate::old_algorithms::Notes,
    /// Secretos que se ha pedido guardar en el baúl al conectar.
    pub secrets_to_save: Vec<(String, String)>,
    /// Lo que pintan las reglas en las líneas a la vista.
    painted: LineColors,
}

impl FollowView {
    pub fn new(path: String, detail: String, client: FollowClient, max: u32) -> Self {
        Self {
            client: Some(client),
            ..Self::idle(path, detail, max)
        }
    }

    /// Una vista sin tarea detrás.
    fn idle(path: String, detail: String, max: u32) -> Self {
        Self {
            path,
            detail,
            root: None,
            remote: false,
            resume: false,
            client: None,
            buffer: Buffer::new(max),
            filter: String::new(),
            paused: false,
            frozen_at: 0,
            closed: None,
            notice: None,
            tail: true,
            news: false,
            algorithms: Default::default(),
            secrets_to_save: vec![],
            painted: LineColors::default(),
        }
    }

    /// Su tarea lo lee como root: la pestaña lo dice siempre.
    pub fn as_root(mut self, pane: PaneLink) -> Self {
        self.root = Some(pane);
        self
    }

    /// Un fichero que se seguía como root la última vez. Vuelve parado: nada se
    /// eleva por su cuenta, así que hay que pedirlo.
    pub fn root_on_hold(path: String, detail: String, max: u32) -> Self {
        let mut view = Self::idle(path, detail, max).as_root(PaneLink::default());
        view.closed = Some(String::new());
        view.buffer.note(tr(
            "Este fichero se seguía como root, y eso no se reabre solo. Pulsa «▶ Seguir como \
             root» cuando lo necesites.",
        ));
        view
    }

    /// Se lee como root.
    pub fn is_root(&self) -> bool {
        self.root.is_some()
    }

    /// Ruta del fichero que se sigue (para guardar la pestaña).
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Equipo y ruta, para el texto al pasar el ratón por la pestaña.
    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub fn tab_hint(&self) -> String {
        root_files::tab_hint(self.is_root(), &self.detail)
    }

    /// Se sigue leyendo el fichero.
    pub fn is_following(&self) -> bool {
        self.closed.is_none()
    }

    /// Por qué se dejó de seguir, si fue un fallo (si sigue, o lo paró el
    /// usuario, `None`).
    pub fn trouble(&self) -> Option<&str> {
        self.closed.as_deref().filter(|error| !error.is_empty())
    }

    /// Corta la conexión; lo recibido se queda a la vista. (La tarea se para
    /// al soltar su `FollowClient`.)
    pub fn stop(&mut self) {
        if self.closed.is_none() {
            self.client = None;
            self.closed = Some(String::new());
            self.buffer.note(tr("Se ha dejado de seguir el fichero."));
        }
    }

    /// Vuelve a seguir el fichero con una conexión nueva, conservando lo
    /// que ya se había recibido («🔄 Reconectar»).
    pub fn restart(&mut self, client: FollowClient, max: u32) {
        self.client = Some(client);
        self.closed = None;
        self.buffer.set_max(max);
        self.buffer.note(tr("Se vuelve a seguir el fichero."));
    }

    /// Una vista sin tarea detrás, para las pruebas de las pestañas.
    #[cfg(test)]
    pub(super) fn without_task(path: &str, detail: &str) -> Self {
        Self::idle(path.into(), detail.into(), follow::DEFAULT_LINES)
    }

    /// Icono de la pestaña, con la marca de root.
    pub fn tab_icon(&self) -> &'static str {
        if self.is_root() {
            "⚠ root 📜"
        } else {
            "📜"
        }
    }

    /// Color del punto de estado: siguiendo, cortado por el usuario o con
    /// un fallo.
    pub fn tab_color(&self, visuals: &egui::Visuals) -> Color32 {
        match &self.closed {
            None => crate::theme::ok_color(),
            Some(error) if error.is_empty() => visuals.weak_text_color(),
            Some(_) => visuals.error_fg_color,
        }
    }

    /// Líneas que se enseñan ahora (en pausa, las de hasta entonces).
    fn shown(&self) -> usize {
        let all = self.buffer.lines().len();
        if !self.paused {
            return all;
        }
        let front = self.buffer.front();
        self.frozen_at.saturating_sub(front).min(all as u64) as usize
    }

    /// Han llegado líneas desde la última vez que se preguntó (para marcar
    /// la pestaña mientras no se ve).
    pub fn take_activity(&mut self) -> bool {
        std::mem::take(&mut self.news)
    }

    /// Líneas que han llegado mientras estaba en pausa.
    fn waiting(&self) -> u64 {
        if self.paused {
            self.buffer.pushed().saturating_sub(self.frozen_at)
        } else {
            0
        }
    }

    /// Recoge lo que ha mandado la tarea. `true` si ha llegado algo.
    pub fn poll(&mut self, max: u32) -> bool {
        if self.buffer.max() != max.clamp(follow::MIN_LINES, follow::MAX_LINES) as usize {
            self.buffer.set_max(max);
        }
        let Some(client) = &self.client else {
            return false;
        };
        let mut news = false;
        while let Ok(event) = client.events.try_recv() {
            news |= !matches!(event, FollowEvent::SaveSecrets(_));
            match event {
                FollowEvent::Text(text) => self.buffer.push_text(&text),
                // Un corte o una rotación se cuentan y se sigue, como hace
                // `tail -F`: no se borra lo que ya se vio.
                FollowEvent::Note(text) | FollowEvent::Restart(text) => {
                    self.buffer.note(text);
                }
                FollowEvent::SaveSecrets(secrets) => self.secrets_to_save.extend(secrets),
                FollowEvent::Closed(error) => {
                    self.closed = Some(error.unwrap_or_default());
                    self.buffer.note(tr("Se ha dejado de seguir el fichero."));
                }
            }
        }
        if self.closed.is_some() {
            self.client = None;
        }
        self.news |= news;
        news
    }

    /// El contenido de la pestaña.
    pub fn ui(&mut self, ui: &mut egui::Ui, palette: &TermPalette) {
        let mut stop = false;
        ui.horizontal(|ui| {
            if self.is_root() {
                root_files::badge(ui);
            }
            // Primero los botones; lo que dejen, para el nombre, que se corta
            // si no cabe. (El equipo, tapado con el modo presentación; la ruta
            // del fichero, no: véase `crate::mask`.)
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.is_root() && !self.is_following() {
                    if ui
                        .button(tr("▶ Seguir como root"))
                        .on_hover_text(tr(
                            "Vuelve a leer el fichero con sudo, que quizá pida la contraseña",
                        ))
                        .clicked()
                    {
                        self.resume = true;
                        ui.ctx().request_repaint();
                    }
                } else if self.remote && !self.is_following() {
                    if ui
                        .button(tr("🔄 Reconectar"))
                        .on_hover_text(tr(
                            "Vuelve a conectar y a leer el fichero desde su final, sin perder lo \
                             recibido",
                        ))
                        .clicked()
                    {
                        self.resume = true;
                        ui.ctx().request_repaint();
                    }
                } else if ui
                    .add_enabled(
                        self.is_following(),
                        egui::Button::new(tr("✖ Dejar de seguir")),
                    )
                    .on_hover_text(tr("Cierra la conexión de este fichero"))
                    .clicked()
                {
                    stop = true;
                }
                if self.is_following() {
                    super::old_algorithms_view::badge(ui, &self.algorithms);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let detail = crate::mask::names(&self.detail);
                    ui.add(egui::Label::new(RichText::new(detail).monospace().strong()).truncate());
                });
            });
        });
        if stop {
            self.stop();
        }
        controls_ui(ui, self);
        ui.separator();
        lines_ui(ui, self, palette);
        if let Some((text, error)) = &self.notice {
            let color = if *error {
                ui.visuals().error_fg_color
            } else {
                ui.visuals().weak_text_color()
            };
            ui.colored_label(color, crate::mask::message(text));
        }
    }
}

/// El filtro, la pausa, el recuento y los botones de copiar y guardar.
fn controls_ui(ui: &mut egui::Ui, file: &mut FollowView) {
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
        let filter = ui.add(
            egui::TextEdit::singleline(&mut file.filter)
                .hint_text(tr("Filtrar por texto…"))
                .desired_width(200.0),
        );
        super::util::hover_unless_typing(
            filter,
            tr(
                "Solo se ven las líneas que lo contienen; al quitarlo vuelven todas (nada se pierde)",
            ),
        );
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
            trf!(
                "Se ha dejado de seguir: {error}",
                error = crate::mask::message(error)
            ),
        );
    }
}

/// Guarda lo que se ve en un fichero de este equipo.
fn save_as(file: &mut FollowView) {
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
fn lines_ui(ui: &mut egui::Ui, file: &mut FollowView, palette: &TermPalette) {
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
    let painted = &mut file.painted;
    painted.start(&rules);
    let mut clock = None;
    egui::ScrollArea::both()
        .id_salt("follow_lines")
        .auto_shrink([false, false])
        .stick_to_bottom(file.tail)
        .show_rows(ui, row_height, visible.len(), |ui, range| {
            for line in &visible[range] {
                let job = match line.kind {
                    // (Las líneas son el contenido del fichero; los avisos, de
                    // GodRemote, y pueden llevar un error con el equipo.)
                    LineKind::Notice => plain(
                        &crate::mask::message(&line.text),
                        notice_color,
                        font.clone(),
                    ),
                    LineKind::Data => {
                        let spans = painted.spans(&line.text, &rules, &mut clock);
                        colored(&line.text, spans, text_color, font.clone(), palette)
                    }
                };
                ui.label(job);
            }
        });
    if painted.finish(&rules, clock) {
        // Lo que falta por resaltar, en el fotograma siguiente.
        ui.ctx().request_repaint();
    }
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
// Lo que pone la aplicación: la conexión y la pestaña
// ----------------------------------------------------------------------

impl App {
    /// «📜 Seguir»: empieza a seguir ese fichero en su pestaña. El equipo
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
        let root = self.root_link(tab, &file);
        self.start_follow(session, file.path(), root);
    }

    /// Abre la pestaña que sigue `path` (de `session`, o de este equipo si
    /// no hay ninguna), como root si se da el panel del que le viene (`root`).
    /// Si ya hay una pestaña con ese mismo fichero y los mismos permisos, se va
    /// a ella.
    pub(super) fn start_follow(
        &mut self,
        session: Option<Session>,
        path: String,
        root: Option<PaneLink>,
    ) {
        if let Some(index) = self.follow_tab(session.as_ref(), &path, root.is_some()) {
            // (La de root puede estar parada, y se acaba de pedir otra vez.)
            if root.is_some()
                && let Some(session) = &session
                && matches!(&self.tabs[index].kind, TabKind::Follow(view) if !view.is_following())
            {
                self.restart_follow(index, session);
            }
            self.show_tab(index);
            return;
        }
        let name = path
            .rsplit(['/', '\\'])
            .find(|part| !part.is_empty())
            .unwrap_or(path.as_str())
            .to_string();
        let lines = self.settings.follow_lines;
        let waker = self.prompter.waker();
        let algorithms = Default::default();
        let (title, detail, client) = match session.clone() {
            None => (
                name,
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
                let client = match self.follow_remote(&session, &path, root.as_ref(), &algorithms) {
                    Ok(client) => client,
                    Err(e) => return self.notify(e, true),
                };
                (
                    format!("{name} · {}", session.display_name()),
                    format!("{} · {path}", session.display_name()),
                    client,
                )
            }
        };
        let mut view = FollowView::new(path, detail, client, lines);
        if let Some(pane) = root {
            view = view.as_root(pane);
        }
        view.remote = session.is_some();
        view.algorithms = algorithms;
        self.push_tab(title, session, TabKind::Follow(Box::new(view)));
    }

    /// La pestaña que sigue ese fichero, si hay alguna, con esos permisos.
    fn follow_tab(&self, session: Option<&Session>, path: &str, as_root: bool) -> Option<usize> {
        let host = session.map(|s| s.id);
        self.tabs.iter().position(|tab| {
            tab.session.as_ref().map(|s| s.id) == host
                && matches!(&tab.kind, TabKind::Follow(view)
                    if view.path() == path && view.is_root() == as_root)
        })
    }

    /// Vuelve a abrir la pestaña de un fichero que se seguía como root, parada
    /// hasta que se pida (véase [`FollowView::root_on_hold`]).
    pub(super) fn hold_root_follow(&mut self, session: Session, path: String) {
        if let Some(index) = self.follow_tab(Some(&session), &path, true) {
            return self.show_tab(index);
        }
        let name = path.rsplit('/').find(|part| !part.is_empty());
        let host = session.display_name();
        let title = format!("{} · {host}", name.unwrap_or(&path));
        let detail = format!("{host} · {path}");
        let view = FollowView::root_on_hold(path, detail, self.settings.follow_lines);
        self.push_tab(title, Some(session), TabKind::Follow(Box::new(view)));
    }

    /// La tarea que sigue un fichero de un servidor, como root si se da el
    /// panel del que le viene.
    fn follow_remote(
        &self,
        session: &Session,
        path: &str,
        root: Option<&PaneLink>,
        algorithms: &crate::old_algorithms::Notes,
    ) -> Result<FollowClient, String> {
        let (path, prompter) = (path.to_string(), self.asker().noting(algorithms));
        let (rt, tail, waker) = (self.rt.handle(), follow::TAIL_BYTES, prompter.waker());
        Ok(match root {
            Some(pane) => {
                let access = self.root_access(pane.clone(), session, &path);
                let source = follow::RootSource::new(path, access, prompter);
                follow::spawn(rt, source, tail, waker)
            }
            None => {
                let endpoint = Box::new(self.endpoint_for(session)?);
                let source = follow::RemoteSource::new(path, endpoint, prompter);
                follow::spawn(rt, source, tail, waker)
            }
        })
    }

    /// «Dejar de seguir» en el menú de la pestaña `index`: corta su
    /// conexión sin cerrarla (lo recibido se queda a la vista).
    pub(super) fn stop_follow(&mut self, index: usize) {
        if let Some(TabKind::Follow(view)) = self.tabs.get_mut(index).map(|tab| &mut tab.kind) {
            view.stop();
        }
    }

    /// «🔄 Reconectar» en una pestaña de seguir: vuelve a leer el fichero
    /// desde su final, con una conexión nueva y sin perder lo recibido.
    pub(super) fn restart_follow(&mut self, index: usize, session: &Session) {
        let Some(TabKind::Follow(view)) = self.tabs.get(index).map(|tab| &tab.kind) else {
            return;
        };
        let path = view.path().to_string();
        if !session.protocol.is_ssh() {
            return self.notify(
                tr("Seguir un fichero necesita SFTP: esta conexión no lo es"),
                true,
            );
        }
        // (Como root, por el explorador de ese equipo que tenga ahora el modo
        // sudo encendido, si hay alguno: así no se vuelve a preguntar.)
        let root = view.root.as_ref().map(|pane| {
            let elevated = self.elevated_pane(session.id);
            elevated.unwrap_or_else(|| pane.clone())
        });
        let algorithms = Default::default();
        let client = match self.follow_remote(session, &path, root.as_ref(), &algorithms) {
            Ok(client) => client,
            Err(e) => return self.notify(e, true),
        };
        let lines = self.settings.follow_lines;
        if let Some(TabKind::Follow(view)) = self.tabs.get_mut(index).map(|tab| &mut tab.kind) {
            view.root = root;
            view.restart(client, lines);
            view.algorithms = algorithms;
        }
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
        // Y los que se ha pedido volver a seguir.
        for index in 0..self.tabs.len() {
            let tab = &mut self.tabs[index];
            let asked = match &mut tab.kind {
                TabKind::Follow(view) => std::mem::take(&mut view.resume),
                _ => false,
            };
            if let Some(session) = tab.session.clone().filter(|_| asked) {
                self.restart_follow(index, &session);
            }
        }
    }
}

fn plain(text: &str, color: Color32, font: FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(text, 0.0, TextFormat::simple(font, color));
    job
}

/// Lo que pintan las reglas de resaltado en cada línea a la vista. La lista
/// se pinta en cada fotograma, y buscarlo todo cada vez sobra: se guarda por
/// el texto de la línea (la última puede ir creciendo) mientras siga a la
/// vista y las reglas sean las mismas.
#[derive(Default)]
struct LineColors {
    /// Las reglas con las que se calculó.
    stamp: u64,
    lines: HashMap<String, LineSpans>,
    /// Veces seguidas que las expresiones no han dado tiempo.
    overruns: Watch,
}

struct LineSpans {
    /// Los tramos, en bytes.
    spans: Vec<(Range<usize>, HlColor)>,
    /// Dio tiempo a buscar todas las expresiones.
    done: bool,
    /// Se ha pintado en este fotograma.
    seen: bool,
}

impl LineColors {
    /// Empieza un fotograma: lo calculado con otras reglas no vale.
    fn start(&mut self, rules: &Compiled) {
        if self.stamp != rules.stamp() {
            self.stamp = rules.stamp();
            self.lines.clear();
        }
    }

    /// Los tramos de `text`: los guardados o, si faltan, recién buscados.
    /// `clock` es el tiempo del fotograma, si ya ha hecho falta.
    fn spans(
        &mut self,
        text: &str,
        rules: &Compiled,
        clock: &mut Option<Clock>,
    ) -> &[(Range<usize>, HlColor)] {
        if !self.lines.get(text).is_some_and(|line| line.done) {
            let clock = clock.get_or_insert_default();
            let chars: Vec<char> = text.chars().collect();
            let mut spans = rules.spans(&chars, &[], clock);
            crate::highlight::to_bytes(text, &mut spans);
            let line = LineSpans {
                spans,
                done: !clock.is_cut(),
                seen: true,
            };
            self.lines.insert(text.to_string(), line);
        }
        self.lines.get_mut(text).map_or(&[], |line| {
            line.seen = true;
            &line.spans
        })
    }

    /// Acaba el fotograma: se olvida lo que ya no está a la vista. `true` si
    /// ha quedado algo por buscar.
    fn finish(&mut self, rules: &Compiled, clock: Option<Clock>) -> bool {
        self.lines
            .retain(|_, line| std::mem::replace(&mut line.seen, false));
        let Some(clock) = clock else {
            return false;
        };
        self.overruns.note(rules, &clock);
        clock.is_cut()
    }
}

/// La línea con los tramos (en bytes) que pintan las reglas de resaltado.
pub(super) fn colored(
    text: &str,
    spans: &[(Range<usize>, HlColor)],
    base: Color32,
    font: FontId,
    palette: &TermPalette,
) -> LayoutJob {
    if spans.is_empty() {
        return plain(text, base, font);
    }
    let mut job = LayoutJob::default();
    let mut at = 0;
    for (range, color) in spans {
        if at < range.start {
            job.append(
                &text[at..range.start],
                0.0,
                TextFormat::simple(font.clone(), base),
            );
        }
        job.append(
            &text[range.clone()],
            0.0,
            TextFormat::simple(font.clone(), color.resolve(palette)),
        );
        at = range.end;
    }
    if at < text.len() {
        job.append(&text[at..], 0.0, TextFormat::simple(font, base));
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La pestaña dice de qué fichero es, con qué icono y en qué estado.
    #[test]
    fn the_tab_shows_the_file_and_its_state() {
        let visuals = egui::Visuals::dark();
        let mut view = FollowView::without_task("/var/log/syslog", "web-01 · /var/log/syslog");
        assert_eq!(view.path(), "/var/log/syslog");
        assert_eq!(view.detail(), "web-01 · /var/log/syslog");
        assert_eq!(view.tab_icon(), "📜");
        // Recién abierta se está siguiendo: punto verde.
        assert!(view.is_following());
        assert_eq!(view.tab_color(&visuals), crate::theme::ok_color());
        // Cortado por el usuario: apagado, no es un fallo.
        view.stop();
        assert!(!view.is_following());
        assert_eq!(view.tab_color(&visuals), visuals.weak_text_color());
        // Con un fallo: en rojo.
        view.closed = Some("se perdió la conexión".into());
        assert_eq!(view.tab_color(&visuals), visuals.error_fg_color);
    }

    /// La contraseña que se pide guardar al conectar llega a quien la guarda
    /// en el baúl, una vez, y no cuenta como algo nuevo del fichero.
    #[test]
    fn a_password_to_save_reaches_the_vault() {
        struct Asking(Vec<(String, String)>);
        impl follow::Source for Asking {
            async fn size(&mut self) -> anyhow::Result<Option<u64>> {
                Ok(Some(0))
            }
            async fn read_at(&mut self, _: u64, _: usize) -> anyhow::Result<Vec<u8>> {
                Ok(vec![])
            }
            fn take_secrets(&mut self) -> Vec<(String, String)> {
                std::mem::take(&mut self.0)
            }
        }
        let secret = ("id/password".to_string(), "la clave".to_string());
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let waker = std::sync::Arc::new(move || {
            let _ = tx.send(());
        });
        let source = Asking(vec![secret.clone()]);
        let client = follow::spawn(rt.handle(), source, 0, waker);
        let mut view = FollowView::without_task("/tmp/x.log", "web-01 · /tmp/x.log");
        view.client = Some(client);
        rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
        assert!(!view.poll(follow::DEFAULT_LINES));
        assert_eq!(std::mem::take(&mut view.secrets_to_save), [secret]);
        assert!(view.buffer.lines().is_empty(), "no se enseña");
        view.poll(follow::DEFAULT_LINES);
        assert!(view.secrets_to_save.is_empty());
    }

    /// Dejar de seguir corta la conexión, lo dice una sola vez y deja a la
    /// vista lo que ya había llegado.
    #[test]
    fn stopping_keeps_what_had_arrived() {
        let mut view = FollowView::without_task("/tmp/x.log", "/tmp/x.log");
        view.buffer.push_text("una\ndos\n");
        view.stop();
        assert_eq!(view.buffer.lines().len(), 3, "las dos líneas y el aviso");
        assert!(
            view.buffer
                .lines()
                .iter()
                .any(|line| line.text.contains("dejado de seguir"))
        );
        // Dos veces no añade otro aviso.
        view.stop();
        assert_eq!(view.buffer.lines().len(), 3);
    }

    /// Los colores de una línea se buscan una vez y se guardan mientras
    /// siga a la vista y las reglas sean las mismas.
    #[test]
    fn the_colors_of_a_line_are_kept_while_it_is_on_screen() {
        use crate::highlight::{Highlight, Rule};
        let compiled = |words: &str| {
            Compiled::new(&Highlight {
                rules: vec![
                    Rule::new(words, HlColor::Cyan),
                    Rule::new("{{regex}}ñ+", HlColor::Blue),
                ],
                ..Default::default()
            })
        };
        // Pinta un fotograma con `lines`: lo que sale de cada una, si ha
        // habido que buscar y si ha quedado algo por hacer.
        let frame = |colors: &mut LineColors, rules: &Compiled, lines: &[&str], first| {
            colors.start(rules);
            let mut clock: Option<Clock> = first;
            let mut out = vec![];
            for text in lines {
                let spans = colors.spans(text, rules, &mut clock);
                out.push(
                    spans
                        .iter()
                        .map(|(range, color)| (text[range.clone()].to_string(), *color))
                        .collect::<Vec<_>>(),
                );
            }
            let searched = clock.is_some();
            (out, searched, colors.finish(rules, clock))
        };
        crate::mask::plain_mode(|| {
            let rules = compiled("{{ip}}");
            let mut colors = LineColors::default();
            let lines = ["año 10.0.0.7 ññ", "nada", ""];
            let (out, searched, left) = frame(&mut colors, &rules, &lines, None);
            // Los tramos están en bytes, también detrás de una «ñ».
            assert_eq!(
                out[0],
                [
                    ("ñ".to_string(), HlColor::Blue),
                    ("10.0.0.7".to_string(), HlColor::Cyan),
                    ("ññ".to_string(), HlColor::Blue),
                ]
            );
            assert!(out[1].is_empty() && out[2].is_empty());
            assert!(searched && !left);
            // Lo mismo otra vez: no se busca nada.
            let (again, searched, left) = frame(&mut colors, &rules, &lines, None);
            assert_eq!(again, out);
            assert!(!searched && !left);
            // Llega una línea, y se olvida la que ya no se ve.
            let (_, searched, _) = frame(&mut colors, &rules, &["nada", "", "otra"], None);
            assert!(searched);
            assert_eq!(colors.lines.len(), 3);
            assert!(!colors.lines.contains_key(lines[0]));
            // Con otras reglas no vale lo guardado.
            let other = compiled("otra");
            let (out, searched, _) = frame(&mut colors, &other, &["otra"], None);
            assert_eq!(out[0], [("otra".to_string(), HlColor::Cyan)]);
            assert!(searched);

            // Sin tiempo, la línea sale con lo que hay y se vuelve a buscar.
            let mut colors = LineColors::default();
            let none = Some(Clock::new(std::time::Duration::ZERO));
            let (out, _, left) = frame(&mut colors, &rules, &lines[..1], none);
            assert_eq!(out[0], [("10.0.0.7".to_string(), HlColor::Cyan)]);
            assert!(left);
            let (out, searched, left) = frame(&mut colors, &rules, &lines[..1], None);
            assert_eq!(out[0].len(), 3);
            assert!(searched && !left);
        });
    }

    /// Una ruta larga se corta donde empiezan los botones de su cabecera, que
    /// se ven enteros.
    #[test]
    fn a_long_path_gives_way_to_the_button() {
        use crate::ui::host_combo::tests::Screen;
        const PATH: &str = "web-01 · /var/lib/docker/containers/3f1c2a9d/registro-de-la-tienda.log";
        for (width, whole) in [(1200.0, true), (420.0, false)] {
            let view = FollowView::without_task(PATH, PATH);
            let palette = crate::theme::terminal_palette();
            let screen = Screen::sized(egui::vec2(width, 300.0), view, move |view, ui| {
                view.ui(ui, &palette);
            });
            let (path, button) = (screen.rect_of(PATH), screen.rect_of("✖ Dejar de seguir"));
            assert!(path.right() < button.left(), "{width}: {path} {button}");
            assert!(button.right() < width, "{width}: {button}");
            assert_eq!(path.width() > 400.0, whole, "{width}: {path}");
        }
    }

    /// Uno de root se reabre parado, y así se guarda; las versiones de antes,
    /// que no conocen el campo, lo siguen con el usuario.
    #[test]
    fn a_root_file_comes_back_stopped() {
        use super::super::SavedTab;
        let view = FollowView::root_on_hold(
            "/var/log/auth.log".into(),
            "web-01 · /var/log/auth.log".into(),
            follow::DEFAULT_LINES,
        );
        assert!(view.is_root() && !view.is_following());
        assert_eq!(view.trouble(), None, "no es un fallo");
        assert_eq!(view.tab_icon(), "⚠ root 📜");
        assert_eq!(view.tab_hint(), "Como root: web-01 · /var/log/auth.log");
        assert!(view.buffer.text("").contains("no se reabre solo"));

        let old = r#"{"sesion":null,"tipo":"seguir","ruta":"/var/log/syslog"}"#;
        let saved: SavedTab = serde_json::from_str(old).unwrap();
        assert!(!saved.as_root);
        assert!(!serde_json::to_string(&saved).unwrap().contains("root"));
        let root = SavedTab {
            as_root: true,
            ..saved
        };
        let text = serde_json::to_string(&root).unwrap();
        assert!(text.contains(r#""como_root":true"#), "{text}");
        assert_eq!(serde_json::from_str::<SavedTab>(&text).unwrap(), root);
    }

    /// En pausa se dejan de enseñar las líneas nuevas, pero se guardan.
    #[test]
    fn pausing_keeps_the_new_lines_out_of_sight_but_not_lost() {
        let mut view = FollowView::without_task("/tmp/x.log", "/tmp/x.log");
        view.buffer.push_text("una\ndos\n");
        assert_eq!(view.shown(), 2);
        view.paused = true;
        view.frozen_at = view.buffer.pushed();
        view.buffer.push_text("tres\n");
        assert_eq!(view.shown(), 2, "la nueva no se ve");
        assert_eq!(view.waiting(), 1);
        assert_eq!(view.buffer.lines().len(), 3, "pero está guardada");
        view.paused = false;
        assert_eq!(view.shown(), 3);
        assert_eq!(view.waiting(), 0);
    }
}
