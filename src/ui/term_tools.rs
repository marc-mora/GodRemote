//! Herramientas de los terminales que viven fuera de cada pestaña: los
//! disparadores, el aviso de fin de orden larga, las grabaciones y el
//! historial de órdenes. Aquí está su enganche con la aplicación (qué se
//! mira en cada fotograma, sus ventanas y su menú).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::cast_view::PlayerWindow;
use super::history_view::{HistoryRequest, HistoryWindow, Hosts};
use super::palette_view::{PaletteAction, PaletteItem};
use super::triggers_view::TriggersWindow;
use super::{App, Tab, TabKind};
use crate::cmd_history::{HistoryStore, LOCAL_KEY};
use crate::i18n::tr;
use crate::mask;
use crate::model::{Session, Tree};
use crate::session_log::LogSettings;
use crate::shell_marks::{Finished, human_duration};
use crate::terminal::{Signal, TermInput, TerminalView};
use crate::triggers::{Compiled, Fired, Scope, TriggerSettings};
use crate::{mark, trf};

/// Grabaciones recientes que se ofrecen en el menú.
const RECENT_CASTS: usize = 8;
/// Cada cuánto se vuelve a mirar la carpeta de las grabaciones.
const RECENT_TTL: Duration = Duration::from_secs(2);
/// Ficheros de la carpeta que se miran como mucho para buscarlas.
const MAX_SCANNED: usize = 20_000;
/// El historial de órdenes se guarda, como mucho, cada este tiempo.
const HISTORY_SAVE_EVERY: Duration = Duration::from_secs(2);
/// Órdenes del historial que se ofrecen en la paleta.
const PALETTE_HISTORY: usize = 40;
/// Nombre del historial que comparten los terminales locales. Sin traducir
/// es también el que se guarda con él; se traduce al enseñarlo.
pub(super) const LOCAL_NAME: &str = mark!("Terminales locales");

/// Marca de una pestaña en la que ha saltado un disparador (o ha terminado
/// una orden larga) mientras no se miraba.
pub(super) struct TabAlert {
    /// Qué ha pasado, para mostrarlo al pasar el ratón.
    pub text: String,
    /// Con campana.
    pub bell: bool,
}

impl Tab {
    /// Signo que precede al título: la campana del terminal o la marca de
    /// un disparador.
    pub(super) fn mark(&self) -> &'static str {
        match &self.alert {
            _ if self.rang => "🔔 ",
            Some(alert) if alert.bell => "🔔 ",
            Some(_) => "❗ ",
            // Una conexión temporal se ve que lo es.
            None if self.is_temporary() => "⌛ ",
            None => "",
        }
    }

    /// Pide el teclado, si es de las que lo usan.
    pub(super) fn request_focus(&mut self) {
        match &mut self.kind {
            TabKind::Terminal(view) => view.request_focus(),
            TabKind::Desktop(view) => view.request_focus(),
            TabKind::Editor(view) => view.request_focus(),
            TabKind::Sftp(_) | TabKind::Follow(_) | TabKind::Diff(_) | TabKind::WhatsNew(_) => {}
        }
    }

    /// `true` si la pestaña es de una conexión temporal (véase
    /// [`crate::temporary`]).
    pub(super) fn is_temporary(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.temporary)
    }
}

pub(super) struct TermTools {
    /// Reglas preparadas para aplicarlas y los ajustes de los que salieron.
    rules: Arc<Compiled>,
    applied: TriggerSettings,
    triggers_window: Option<TriggersWindow>,
    /// Reproductores de grabaciones abiertos.
    players: Vec<PlayerWindow>,
    next_player: u64,
    /// Últimas grabaciones de la carpeta de registros y cuándo se miró.
    recent: Option<(Instant, Vec<PathBuf>)>,
    /// Órdenes ejecutadas en cada equipo.
    history: HistoryStore,
    /// Cuándo se guardó el historial por última vez.
    history_saved: Instant,
    /// El último intento de guardarlo falló (para avisar una sola vez).
    history_failed: bool,
    history_window: Option<HistoryWindow>,
    /// Se ha pedido abrir el historial desde la cabecera de un terminal.
    pub open_history: bool,
}

impl TermTools {
    pub(super) fn new(settings: &crate::theme::Settings, tree: &Tree) -> Self {
        let mut history =
            crate::damaged::open(&crate::cmd_history::history_file(), HistoryStore::read);
        forget_gone_hosts(&mut history, tree, &crate::paths::sessions_file());
        Self {
            history,
            history_saved: Instant::now(),
            history_failed: false,
            history_window: None,
            open_history: false,
            rules: Arc::new(Compiled::new(&settings.triggers)),
            applied: settings.triggers.clone(),
            triggers_window: None,
            players: vec![],
            next_player: 1,
            recent: None,
        }
    }
}

impl Drop for TermTools {
    fn drop(&mut self) {
        // Lo último que se haya ejecutado, antes de salir.
        if self.history.is_dirty() {
            let _ = self.history.save(&crate::cmd_history::history_file());
        }
    }
}

/// `true` si un disparador con ese ámbito vale para una pestaña. Una
/// conexión temporal no está en el árbol: le valen los de la carpeta con
/// cuyos ajustes se abrió, como a los equipos que están en ella.
fn trigger_applies(scope: &Scope, session: Option<&Session>, tree: &Tree) -> bool {
    match scope {
        Scope::All => true,
        Scope::Session(id) => session.is_some_and(|s| s.id == *id),
        Scope::Folder(id) => session
            .map(|s| s.temporary_folder.unwrap_or(s.id))
            .is_some_and(|place| tree.is_inside(*id, place)),
    }
}

/// Clave del historial de órdenes de una pestaña: la de su equipo si está
/// en el árbol, la común de los terminales locales, o ninguna (una conexión
/// rápida, que no se guarda en ningún sitio).
fn history_key(session: Option<&Session>, tree: &Tree) -> Option<String> {
    match session {
        None => Some(LOCAL_KEY.to_string()),
        Some(session) => tree
            .session(session.id)
            .map(|session| session.id.to_string()),
    }
}

/// El equipo de esa clave sigue existiendo.
fn host_exists(key: &str, tree: &Tree) -> bool {
    key == LOCAL_KEY || uuid::Uuid::parse_str(key).is_ok_and(|id| tree.session(id).is_some())
}

/// Olvida el historial de los equipos que ya no existen. No si el árbol llega
/// vacío ni si pueden volver: los de un `sessions.json` que no se pudo leer, o
/// que se apartó, no se han borrado.
fn forget_gone_hosts(history: &mut HistoryStore, tree: &Tree, sessions: &Path) {
    if !tree.nodes.is_empty() && !crate::damaged::may_come_back(sessions) {
        history.retain_hosts(|key| host_exists(key, tree));
    }
}

/// Las grabaciones (`.cast`) más recientes de una carpeta, de la más nueva
/// a la más antigua.
fn recent_casts(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = entries
        .take(MAX_SCANNED)
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(crate::cast::EXTENSION))
        })
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            meta.is_file().then(|| {
                (
                    meta.modified().unwrap_or(std::time::UNIX_EPOCH),
                    entry.path(),
                )
            })
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found
        .into_iter()
        .take(RECENT_CASTS)
        .map(|(_, path)| path)
        .collect()
}

/// Botones de la cabecera de un terminal: empezar o terminar su grabación
/// y abrir el historial de órdenes de su equipo.
pub(super) fn header_buttons(
    ui: &mut egui::Ui,
    term: &mut TerminalView,
    title: &str,
    settings: &LogSettings,
    notice: &mut Option<(String, bool)>,
    tools: &mut TermTools,
) {
    if ui
        .small_button("🕘")
        .on_hover_text(tr("Historial de órdenes de este equipo"))
        .clicked()
    {
        tools.open_history = true;
    }
    let (label, hover) = match &term.cast {
        Some(cast) => (
            egui::RichText::new(tr("🎬 Grabando")).color(ui.visuals().error_fg_color),
            trf!(
                "Grabando esta sesión, con sus tiempos, en\n{ruta}\nPulsa para terminar la \
                 grabación.",
                ruta = mask::session_file(cast.path())
            ),
        ),
        None => (
            egui::RichText::new(tr("🎬 Grabar")),
            tr("Grabar esta sesión con sus tiempos (asciicast, .cast) para reproducirla después")
                .to_string(),
        ),
    };
    if ui.small_button(label).on_hover_text(hover).clicked() {
        *notice = Some(toggle_cast(term, title, settings));
    }
}

/// Empieza a grabar un terminal o, si ya se graba, termina. Devuelve el
/// aviso que corresponde.
fn toggle_cast(term: &mut TerminalView, title: &str, settings: &LogSettings) -> (String, bool) {
    match term.stop_cast() {
        Some(path) => (
            trf!(
                "Grabación guardada en {ruta} (se reproduce desde «Herramientas»)",
                ruta = mask::session_file(&path)
            ),
            false,
        ),
        None => match term.start_cast(&settings.dir(), title) {
            Ok(path) => (
                trf!("Grabando en {ruta}", ruta = mask::session_file(&path)),
                false,
            ),
            Err(e) => (
                trf!(
                    "No se pudo grabar la sesión: {error}",
                    error = format!("{e:#}")
                ),
                true,
            ),
        },
    }
}

/// Texto del aviso de un disparador y si es un problema.
fn describe_fired(tab: &str, fired: &Fired) -> (String, bool) {
    if fired.paused {
        return (
            trf!(
                "{tab}: el disparador «{nombre}» se ha disparado demasiadas veces seguidas y \
                 queda en pausa en esta pestaña",
                tab,
                nombre = fired.name
            ),
            true,
        );
    }
    let text = match (&fired.send, fired.notify) {
        (Some(_), _) => trf!(
            "⚠ {tab}: el disparador «{nombre}» ha contestado a «{linea}»",
            tab,
            nombre = fired.name,
            linea = fired.line
        ),
        (None, _) => trf!(
            "🔔 {tab}: {nombre} — «{linea}»",
            tab,
            nombre = fired.name,
            linea = fired.line
        ),
    };
    (text, false)
}

/// Texto del aviso del sistema al terminar una orden larga. Lo ve el
/// escritorio: va sin la orden y sin nada de la salida.
fn system_done_text(done: &Finished) -> String {
    let time = human_duration(done.duration);
    match (done.exact, done.exit_code) {
        (true, Some(code)) if code != 0 => trf!(
            "La orden ha terminado con error (código {code}) tras {time}",
            code,
            time
        ),
        (true, _) => trf!("La orden ha terminado tras {time}", time),
        (false, _) => trf!("Parece que la orden ha terminado tras {time}", time),
    }
}

/// Texto del aviso de fin de orden larga.
fn describe_done(tab: &str, done: &Finished) -> String {
    let time = human_duration(done.duration);
    match (done.exact, done.exit_code) {
        (true, Some(code)) if code != 0 => trf!(
            "{tab}: la orden ha terminado con error (código {code}) tras {time}",
            tab,
            code,
            time
        ),
        (true, _) => trf!("{tab}: la orden ha terminado tras {time}", tab, time),
        (false, _) => trf!(
            "{tab}: parece que la orden ha terminado (o espera una respuesta) tras {time}",
            tab,
            time
        ),
    }
}

impl App {
    /// Lo que hay que mirar en cada fotograma, una vez procesados los
    /// eventos de las pestañas: qué disparadores saltan, qué órdenes largas
    /// han terminado, las grabaciones automáticas y las órdenes que hay que
    /// anotar en el historial. Con la ventana sin pintar (`shown` es falso)
    /// no se está mirando ninguna.
    pub(super) fn term_tools_poll(&mut self, ctx: &egui::Context, shown: bool) {
        let tools = &mut self.term_tools;
        if tools.applied != self.settings.triggers {
            tools.applied = self.settings.triggers.clone();
            tools.rules = Arc::new(Compiled::new(&tools.applied));
        }
        let rules = tools.rules.clone();
        let record_always = self.settings.log.record_always;
        let cast_dir = self.settings.log.dir();
        let now = chrono::Utc::now().timestamp();
        let tiles = self.split_tiles();
        let history = &self.settings.history;
        let store = &mut self.term_tools.history;
        let split_visible = tiles.len() >= 2 && tiles.contains(&self.active);
        let focused = shown && ctx.input(|i| i.focused);
        let tree = &self.tree;
        let mut notices: Vec<(String, bool)> = vec![];
        let mut attention = false;
        let mut wake: Option<Duration> = None;
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            // Se está mirando: la pestaña se ve y la ventana está delante
            // (la suya, si va suelta).
            let watched = (focused
                && (index == self.active || (split_visible && tiles.contains(&index))))
                || (shown && self.detach.is_focused(tab.id));
            if watched {
                tab.alert = None;
            }
            let TabKind::Terminal(term) = &mut tab.kind else {
                continue;
            };
            // Grabación: la automática de los terminales nuevos, y los
            // problemas de las que están en curso.
            if !std::mem::replace(&mut term.cast_offered, true)
                && record_always
                && term.cast.is_none()
                && let Err(e) = term.start_cast(&cast_dir, &tab.title)
            {
                notices.push((
                    trf!(
                        "No se pudo grabar la sesión: {error}",
                        error = format!("{e:#}")
                    ),
                    true,
                ));
            }
            if let Some(error) = term.cast.as_mut().and_then(|c| c.error.take()) {
                // Disco lleno, carpeta borrada…: se deja de grabar.
                notices.push((error, true));
                term.cast = None;
            }
            // Historial: se siguen las órdenes de los equipos que lo quieran.
            let history_key =
                history_key(tab.session.as_ref(), tree).filter(|key| history.records(key));
            term.set_command_capture(history_key.is_some());
            let session = tab.session.as_ref();
            let fired = term.run_triggers(&rules, &|scope| trigger_applies(scope, session, tree));
            for fired in fired {
                let (text, is_error) = describe_fired(&tab.title, &fired);
                if !watched {
                    tab.alert = Some(TabAlert {
                        text: text.clone(),
                        bell: fired.bell,
                    });
                }
                attention |= fired.bell;
                // Al escritorio solo el nombre del disparador: la línea que
                // lo hizo saltar es salida del servidor.
                crate::system_notice::post(
                    crate::system_notice::Event::Trigger,
                    &tab.title,
                    &trf!("Ha saltado el disparador «{nombre}»", nombre = fired.name),
                    Some(tab.id),
                );
                notices.push((text, is_error));
            }
            for signal in std::mem::take(&mut term.signals) {
                match signal {
                    // De lo que se está mirando no hace falta avisar.
                    Signal::CommandDone(done) if !watched => {
                        let text = describe_done(&tab.title, &done);
                        let bell = rules.long_command.bell;
                        tab.alert = Some(TabAlert {
                            text: text.clone(),
                            bell,
                        });
                        attention |= bell;
                        crate::system_notice::post(
                            crate::system_notice::Event::CommandDone,
                            &tab.title,
                            &system_done_text(&done),
                            Some(tab.id),
                        );
                        notices.push((text, false));
                    }
                    Signal::CommandDone(_) => {}
                    Signal::Command(command) => {
                        if let Some(key) = &history_key {
                            let name = match &tab.session {
                                Some(session) => session.display_name(),
                                None => LOCAL_NAME.to_string(),
                            };
                            store.record(key, &name, &command, now, history.max_per_host);
                        }
                    }
                }
            }
            if let Some(time) = term.next_wake() {
                wake = Some(wake.map_or(time, |w| w.min(time)));
            }
        }
        // Solo cabe un aviso: el último, y antes que nada los problemas.
        notices.sort_by_key(|(_, is_error)| *is_error);
        if let Some((text, is_error)) = notices.pop() {
            self.notify(text, is_error);
        }
        if attention && !focused {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }
        if let Some(time) = wake {
            // Sin salida nueva no habría otro fotograma en el que mirarlo.
            ctx.request_repaint_after(time + Duration::from_millis(15));
        }
        // El historial se guarda poco después de cada orden, no en cada una.
        let tools = &mut self.term_tools;
        if tools.history.is_dirty() {
            if tools.history_saved.elapsed() >= HISTORY_SAVE_EVERY {
                tools.history_saved = Instant::now();
                let result = tools.history.save(&crate::cmd_history::history_file());
                // Si no se puede escribir se seguirá intentando, pero se
                // dice una sola vez.
                let already_failed = std::mem::replace(&mut tools.history_failed, result.is_err());
                if let Err(e) = result {
                    if !already_failed {
                        self.notify(
                            trf!(
                                "No se pudo guardar el historial de órdenes: {error}",
                                error = format!("{e:#}")
                            ),
                            true,
                        );
                    }
                    ctx.request_repaint_after(HISTORY_SAVE_EVERY);
                }
            } else {
                ctx.request_repaint_after(HISTORY_SAVE_EVERY);
            }
        }
    }

    /// Ventanas de estas herramientas.
    pub(super) fn term_tools_windows(&mut self, ctx: &egui::Context) {
        if let Some(window) = &mut self.term_tools.triggers_window {
            let (open, changed) = window.show(ctx, &mut self.settings.triggers, &self.tree);
            if changed {
                self.settings_changed();
            }
            if !open {
                self.term_tools.triggers_window = None;
                self.focus_active_terminal();
            }
        }
        let before = self.term_tools.players.len();
        let mut links = vec![];
        self.term_tools.players.retain_mut(|player| {
            let open = player.show(ctx);
            links.append(&mut player.take_links());
            open
        });
        if self.term_tools.players.len() != before {
            self.focus_active_terminal();
        }
        // De una grabación ya no hay ningún servidor detrás: sus enlaces se
        // abren siempre con el navegador del sistema.
        for url in links {
            self.open_with_system(&url);
        }
        if std::mem::take(&mut self.term_tools.open_history) {
            self.open_history_window();
        }
        self.history_window_ui(ctx);
    }

    /// Clave y nombre del equipo de la pestaña activa, para su historial.
    fn active_history_host(&self) -> Option<String> {
        let tab = self.tabs.get(self.active)?;
        matches!(tab.kind, TabKind::Terminal(_))
            .then(|| history_key(tab.session.as_ref(), &self.tree))
            .flatten()
    }

    /// Abre el historial de órdenes por el equipo de la pestaña activa.
    pub(super) fn open_history_window(&mut self) {
        let host = self
            .active_history_host()
            .or_else(|| {
                self.term_tools
                    .history
                    .hosts()
                    .next()
                    .map(|(key, _)| key.to_string())
            })
            .unwrap_or_else(|| LOCAL_KEY.to_string());
        match &mut self.term_tools.history_window {
            Some(window) => window.set_host(host),
            None => self.term_tools.history_window = Some(HistoryWindow::new(host)),
        }
    }

    fn history_window_ui(&mut self, ctx: &egui::Context) {
        let Some(mut window) = self.term_tools.history_window.take() else {
            return;
        };
        let active = self.active_history_host();
        let hosts = Hosts {
            tree: &self.tree,
            active: active.as_deref(),
        };
        let target = match self.tabs.get(self.active) {
            Some(tab) if matches!(&tab.kind, TabKind::Terminal(t) if t.is_connected()) => {
                Some(tab.title.clone())
            }
            _ => None,
        };
        let (open, changed, request) = window.show(
            ctx,
            &mut self.term_tools.history,
            &mut self.settings.history,
            &hosts,
            target.as_deref(),
        );
        if changed {
            self.settings.history.sanitize();
            self.settings_changed();
        }
        // Enviada una orden, la ventana se quita de en medio: lo que sigue
        // pasa en el terminal.
        let sent = match request {
            HistoryRequest::None => false,
            HistoryRequest::Type(command) => {
                self.type_in_terminal(&command, false);
                true
            }
            HistoryRequest::Run(command) => {
                self.type_in_terminal(&command, true);
                true
            }
        };
        if open && !sent {
            self.term_tools.history_window = Some(window);
        } else {
            self.focus_active_terminal();
        }
    }

    /// Escribe una orden en el terminal activo, como si se pegara, y si se
    /// pide pulsa Intro.
    pub(super) fn type_in_terminal(&mut self, command: &str, run: bool) {
        let Some(term) = self.active_terminal() else {
            return self.notify(
                tr("Abre un terminal conectado para enviarle la orden"),
                true,
            );
        };
        term.apply_input(&TermInput::Paste(command.to_string()));
        if run {
            term.apply_input(&TermInput::Key(egui::Key::Enter, egui::Modifiers::NONE));
        }
        term.request_focus();
    }

    /// Las últimas órdenes del equipo de la pestaña activa, para la paleta:
    /// elegir una la deja escrita en el terminal.
    pub(super) fn history_palette_items(&self, items: &mut Vec<PaletteItem>) {
        let Some(key) = self.active_history_host() else {
            return;
        };
        for entry in self
            .term_tools
            .history
            .entries(&key)
            .iter()
            .take(PALETTE_HISTORY)
        {
            let mut label: String = entry.command.chars().take(90).collect();
            if label.len() < entry.command.len() {
                label.push('…');
            }
            items.push(PaletteItem {
                kind: mark!("Historial"),
                label,
                detail: match entry.count {
                    0 | 1 => String::new(),
                    n => format!("×{n}"),
                },
                action: PaletteAction::TypeCommand(entry.command.clone()),
            });
        }
    }

    /// Abre una grabación en un reproductor.
    pub(super) fn open_cast(&mut self, path: &Path) {
        if self.term_tools.players.iter().any(|p| p.path() == path) {
            return;
        }
        let id = self.term_tools.next_player;
        self.term_tools.next_player += 1;
        match PlayerWindow::open(path, id) {
            Ok(player) => self.term_tools.players.push(player),
            Err(e) => self.notify(format!("{e:#}"), true),
        }
    }

    /// Pide un fichero `.cast` y lo abre en un reproductor.
    pub(super) fn pick_cast(&mut self) {
        let dir = self.settings.log.dir();
        let mut dialog = rfd::FileDialog::new()
            .set_title(tr("Reproducir una grabación"))
            .add_filter(
                tr("Grabaciones de terminal (asciicast)"),
                &[crate::cast::EXTENSION],
            )
            .add_filter(tr("Todos los ficheros"), &["*"]);
        if dir.is_dir() {
            dialog = dialog.set_directory(&dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.open_cast(&path);
        }
    }

    /// Empieza o termina la grabación del terminal de la pestaña activa.
    pub(super) fn toggle_active_cast(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let TabKind::Terminal(term) = &mut tab.kind else {
            return;
        };
        let (text, is_error) = toggle_cast(term, &tab.title, &self.settings.log);
        self.term_tools.recent = None;
        self.notify(text, is_error);
    }

    /// `Some(true)` si el terminal de la pestaña activa se está grabando;
    /// `None` si la pestaña activa no es un terminal.
    pub(super) fn active_cast(&self) -> Option<bool> {
        match self.tabs.get(self.active).map(|t| &t.kind) {
            Some(TabKind::Terminal(term)) => Some(term.cast.is_some()),
            _ => None,
        }
    }

    pub(super) fn open_triggers_window(&mut self) {
        self.term_tools.triggers_window = Some(TriggersWindow::new(&self.settings.triggers));
    }

    /// Menú de la barra de herramientas.
    pub(super) fn term_tools_menu(&mut self, ui: &mut egui::Ui) {
        enum Chosen {
            Triggers,
            History,
            ToggleCast,
            PickCast,
            Play(PathBuf),
            Folder,
            Containers,
            Watched,
            Activity,
        }
        let rules = self
            .settings
            .triggers
            .rules
            .iter()
            .filter(|rule| rule.enabled)
            .count();
        let recording = self.active_cast();
        let containers = self.active_tab_has_containers();
        let mut chosen = None;
        let running = self.activity.running();
        let menu = ui.menu_button(tr("🛠 Herramientas"), |ui| {
            ui.set_min_width(300.0);
            // Lo primero: lo que está pasando ahora mismo, que es lo que
            // se viene a buscar aquí (véase `activity_view`).
            let actividad = match running {
                0 => tr("⏱ Actividad…").to_string(),
                1 => tr("⏱ Actividad… (1 en marcha)").to_string(),
                n => trf!("⏱ Actividad… ({n} en marcha)", n),
            };
            if ui
                .button(actividad)
                .on_hover_text(tr(
                    "Todo lo que GodRemote tiene en marcha en segundo plano, en una sola lista: \
                     transferencias, túneles, ficheros seguidos y vigilados, copias programadas, \
                     comprobaciones y navegadores",
                ))
                .clicked()
            {
                chosen = Some(Chosen::Activity);
            }
            ui.separator();
            let triggers = match rules {
                0 => tr("🔔 Disparadores…").to_string(),
                1 => tr("🔔 Disparadores… (1 activo)").to_string(),
                n => trf!("🔔 Disparadores… ({n} activos)", n),
            };
            if ui
                .button(triggers)
                .on_hover_text(tr(
                    "Avisar o contestar cuando aparezca un texto en un terminal, y avisar \
                     cuando termine una orden larga",
                ))
                .clicked()
            {
                chosen = Some(Chosen::Triggers);
            }
            if ui
                .button(tr("🕘 Historial de órdenes…"))
                .on_hover_text(tr(
                    "Las órdenes ejecutadas en cada equipo, para buscarlas y volver a \
                     enviarlas",
                ))
                .clicked()
            {
                chosen = Some(Chosen::History);
            }
            if ui
                .add_enabled(containers, egui::Button::new(tr("🐳 Contenedores…")))
                .on_hover_text(tr(
                    "Docker, Podman y Kubernetes del equipo de este terminal: shell, registro, \
                     arrancar y parar",
                ))
                .on_disabled_hover_text(tr("Abre un terminal SSH o local"))
                .clicked()
            {
                chosen = Some(Chosen::Containers);
            }
            // Los ficheros vigilados no son cosa de un terminal, pero aquí
            // es donde la gente busca las tareas que corren en segundo plano.
            let vigilados = match self.watched.files.len() {
                0 => tr("👁 Ficheros vigilados…").to_string(),
                1 => tr("👁 Ficheros vigilados… (1)").to_string(),
                n => trf!("👁 Ficheros vigilados… ({n})", n),
            };
            if ui
                .button(vigilados)
                .on_hover_text(tr(
                    "Mirar cada cierto tiempo un fichero del servidor y avisar si cambia",
                ))
                .clicked()
            {
                chosen = Some(Chosen::Watched);
            }
            ui.separator();
            let label = if recording == Some(true) {
                tr("⏹ Terminar la grabación de esta sesión")
            } else {
                tr("🎬 Grabar esta sesión (.cast)")
            };
            if ui
                .add_enabled(recording.is_some(), egui::Button::new(label))
                .on_disabled_hover_text(tr("Abre un terminal"))
                .clicked()
            {
                chosen = Some(Chosen::ToggleCast);
            }
            if ui.button(tr("▶ Reproducir una grabación…")).clicked() {
                chosen = Some(Chosen::PickCast);
            }
            // Las últimas de la carpeta de registros, a un clic.
            let dir = self.settings.log.dir();
            let stale = self
                .term_tools
                .recent
                .as_ref()
                .is_none_or(|(at, _)| at.elapsed() > RECENT_TTL);
            if stale {
                self.term_tools.recent = Some((Instant::now(), recent_casts(&dir)));
            }
            let recent = self
                .term_tools
                .recent
                .as_ref()
                .map(|(_, list)| list.as_slice())
                .unwrap_or_default();
            if !recent.is_empty() {
                ui.weak(tr("Últimas grabaciones"));
            }
            for path in recent {
                let name = path
                    .file_name()
                    .map(|n| mask::session_file(Path::new(n)))
                    .unwrap_or_default();
                if ui
                    .add(egui::Button::new(format!("▶ {name}")).truncate())
                    .on_hover_text(mask::session_file(path))
                    .clicked()
                {
                    chosen = Some(Chosen::Play(path.clone()));
                }
            }
            if ui
                .button(tr("📂 Abrir la carpeta de las grabaciones"))
                .clicked()
            {
                chosen = Some(Chosen::Folder);
            }
            if chosen.is_some() {
                ui.close();
            }
        });
        menu.response.on_hover_text(tr(
            "Disparadores, historial de órdenes y grabaciones de los terminales",
        ));
        match chosen {
            None => {}
            Some(Chosen::Triggers) => self.open_triggers_window(),
            Some(Chosen::History) => self.open_history_window(),
            Some(Chosen::ToggleCast) => self.toggle_active_cast(),
            Some(Chosen::PickCast) => self.pick_cast(),
            Some(Chosen::Play(path)) => self.open_cast(&path),
            Some(Chosen::Containers) => self.open_containers_for_active_tab(),
            Some(Chosen::Watched) => self.open_watched(),
            Some(Chosen::Activity) => self.open_activity(),
            Some(Chosen::Folder) => {
                let dir = self.settings.log.dir();
                let _ = std::fs::create_dir_all(&dir);
                if let Err(e) = crate::paths::open_with_system(&dir) {
                    self.notify(
                        trf!(
                            "No se pudo abrir {ruta}: {error}",
                            ruta = dir.display(),
                            error = e
                        ),
                        true,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Los disparadores de una carpeta valen para sus equipos y para las
    /// conexiones temporales que se abren con los ajustes de ella.
    #[test]
    fn folder_triggers_reach_its_temporary_connections() {
        let mut tree = Tree::default();
        let clients = tree.add_folder(None, "Clientes");
        let acme = tree.add_folder(Some(clients), "Acme");
        let other = tree.add_folder(None, "Otros");
        let host = Session::default();
        tree.upsert_session(Some(acme), host.clone());
        let applies =
            |scope: Scope, session: &Session| trigger_applies(&scope, Some(session), &tree);
        assert!(applies(Scope::Folder(acme), &host));

        let temporary = Session {
            temporary: true,
            temporary_folder: Some(acme),
            ..Default::default()
        };
        assert!(applies(Scope::Folder(acme), &temporary));
        assert!(applies(Scope::Folder(clients), &temporary), "la de encima");
        assert!(!applies(Scope::Folder(other), &temporary));
        assert!(applies(Scope::All, &temporary));
        // Los de un equipo son solo de ese equipo.
        assert!(applies(Scope::Session(host.id), &host));
        assert!(!applies(Scope::Session(host.id), &temporary));

        // Sin carpeta (o si se ha borrado), ninguno de carpeta.
        let loose = Session {
            temporary: true,
            ..Default::default()
        };
        let orphan = Session {
            temporary_folder: Some(uuid::Uuid::new_v4()),
            ..loose.clone()
        };
        for session in [&loose, &orphan] {
            assert!(!applies(Scope::Folder(acme), session));
        }
        // Un terminal local no tiene equipo.
        assert!(trigger_applies(&Scope::All, None, &tree));
        assert!(!trigger_applies(&Scope::Folder(acme), None, &tree));
    }

    /// El historial de un equipo borrado se olvida, pero no el de los que
    /// estaban en un fichero que se apartó: se puede recuperar.
    #[test]
    fn the_history_of_a_damaged_tree_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = dir.path().join("sessions.json");
        let gone = uuid::Uuid::new_v4().to_string();
        let forgets = |tree: &Tree| {
            let mut history = HistoryStore::default();
            history.record(&gone, "bd", "systemctl status", 1, 500);
            forget_gone_hosts(&mut history, tree, &sessions);
            history.entries(&gone).is_empty()
        };
        std::fs::write(&sessions, "{ a medias").unwrap();
        let mut tree = crate::damaged::open(&sessions, Tree::load);
        assert!(!forgets(&tree));
        // Se guarda otro equipo, y el fichero dañado se aparta.
        tree.upsert_session(None, Session::default());
        assert!(!forgets(&tree));
        tree.save(&sessions).unwrap();
        assert!(!forgets(&tree));
        // Sin copias, lo que falta es que se ha borrado.
        for copy in crate::damaged::copies(dir.path()) {
            std::fs::remove_file(dir.path().join(copy)).unwrap();
        }
        assert!(forgets(&tree));
        assert!(!forgets(&Tree::default()));
    }

    #[test]
    fn notices_say_what_happened() {
        let fired = Fired {
            rule: uuid::Uuid::new_v4(),
            name: "Disco".into(),
            line: "ERROR: disco lleno".into(),
            notify: true,
            bell: false,
            send: None,
            paused: false,
        };
        assert_eq!(
            describe_fired("web-01", &fired),
            ("🔔 web-01: Disco — «ERROR: disco lleno»".to_string(), false)
        );
        // Que una regla ha escrito en el terminal se dice siempre.
        let sent = Fired {
            send: Some(b"y\r".to_vec()),
            notify: false,
            ..fired.clone()
        };
        let (text, is_error) = describe_fired("web-01", &sent);
        assert!(text.contains("ha contestado") && !is_error, "{text}");
        let paused = Fired {
            paused: true,
            ..fired
        };
        let (text, is_error) = describe_fired("web-01", &paused);
        assert!(text.contains("en pausa") && is_error, "{text}");

        let done = |secs, exit_code, exact| Finished {
            duration: Duration::from_secs(secs),
            exit_code,
            exact,
        };
        assert_eq!(
            describe_done("bd", &done(125, Some(0), true)),
            "bd: la orden ha terminado tras 2 min 5 s"
        );
        assert_eq!(
            describe_done("bd", &done(40, Some(2), true)),
            "bd: la orden ha terminado con error (código 2) tras 40 s"
        );
        assert_eq!(
            describe_done("bd", &done(40, None, true)),
            "bd: la orden ha terminado tras 40 s"
        );
        assert!(describe_done("bd", &done(40, None, false)).contains("parece"));
    }

    #[test]
    fn history_keys_follow_the_tree() {
        let mut tree = Tree::default();
        let saved = Session {
            name: "web".into(),
            ..Default::default()
        };
        tree.insert(None, crate::model::Node::Session(saved.clone()));
        // Un equipo del árbol tiene su historial; los terminales locales
        // comparten uno; una conexión rápida no tiene dónde guardarlo.
        assert_eq!(history_key(Some(&saved), &tree), Some(saved.id.to_string()));
        assert_eq!(history_key(None, &tree).as_deref(), Some(LOCAL_KEY));
        let quick = Session::default();
        assert_eq!(history_key(Some(&quick), &tree), None);
        // Al borrar un equipo, su historial deja de tener dueño.
        assert!(host_exists(LOCAL_KEY, &tree));
        assert!(host_exists(&saved.id.to_string(), &tree));
        assert!(!host_exists(&quick.id.to_string(), &tree));
        assert!(!host_exists("basura", &tree));
        tree.remove(saved.id);
        assert!(!host_exists(&saved.id.to_string(), &tree));
    }

    #[test]
    fn recent_recordings_are_listed_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        assert!(recent_casts(&dir.path().join("no-existe")).is_empty());
        assert!(recent_casts(dir.path()).is_empty());
        let now = std::time::SystemTime::now();
        for n in 0..RECENT_CASTS + 3 {
            let path = dir.path().join(format!("sesion-{n:02}.cast"));
            let file = std::fs::File::create(&path).unwrap();
            file.set_modified(now - Duration::from_secs(1000 - n as u64 * 10))
                .unwrap();
        }
        // Lo que no es una grabación no cuenta.
        std::fs::write(dir.path().join("sesion.log"), "texto").unwrap();
        std::fs::create_dir(dir.path().join("carpeta.cast")).unwrap();
        std::fs::write(dir.path().join("MAYUS.CAST"), "{}").unwrap();
        let names: Vec<String> = recent_casts(dir.path())
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names.len(), RECENT_CASTS);
        assert_eq!(names[0], "MAYUS.CAST");
        assert_eq!(names[1], "sesion-10.cast");
        assert_eq!(names[2], "sesion-09.cast");
    }
}
