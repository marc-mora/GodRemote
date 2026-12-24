//! El panel de actividad: una sola ventana con todo lo que GodRemote está
//! haciendo ahora mismo, lo que acabó y lo que falló, con poder pararlo e
//! ir a donde está.
//!
//! Aquí se recorren las fuentes —cada una sigue siendo la dueña de lo
//! suyo— y se le pasan al registro ([`crate::activity`]), que es quien
//! junta las filas y recuerda lo terminado un rato. Esto se hace en cada
//! fotograma, con el panel abierto o cerrado, porque el contador de la
//! barra de estado también lo necesita: se leen estados que ya están
//! calculados, no se pregunta nada por la red.
//!
//! La ventana es de las que no dependen de ninguna pestaña, como el gestor
//! de túneles o el panel de estado.

use std::time::{Duration, Instant};

use egui::RichText;
use uuid::Uuid;

use super::{App, TabKind, TunnelsWindow, util};
use crate::activity::{self, Entry, How, Item, Progress, Source};
use crate::browser::BrowserState;
use crate::i18n::tr;
use crate::theme::{error_color, ok_color};
use crate::tunnel_manager::RunState;
use crate::{mark, trf};

/// Lo que se pide desde una fila del panel.
enum Action {
    Stop(Source),
    Go(Source),
    Forget(Source),
    ClearFinished,
}

/// A dónde lleva «➡ Ir» (sin traducir: `tr` al pintarlo). `None`: no hay
/// donde ir.
fn goto_label(source: Source) -> Option<&'static str> {
    Some(match source {
        Source::Transfer { .. }
        | Source::Dropped { .. }
        | Source::Follow { .. }
        | Source::ConnectAll(_) => mark!("Ir a su pestaña"),
        Source::Tunnel(_) | Source::Browser(_) => mark!("Abrir el gestor de túneles"),
        Source::Watch(_) => mark!("Abrir los ficheros vigilados"),
        Source::Copy(_) => mark!("Abrir las copias programadas"),
        Source::Checks => mark!("Abrir el panel de estado"),
        Source::Update => mark!("Ver la versión nueva"),
        // La orden en varios equipos ya tiene su ventana abierta, y la
        // difusión no está en ningún sitio al que ir.
        Source::Fleet | Source::Broadcast => return None,
    })
}

/// Qué hace «⏹ Parar» en esta fila (sin traducir).
fn stop_label(source: Source) -> &'static str {
    match source {
        Source::Transfer { .. } | Source::Dropped { .. } => mark!("Cancelar la transferencia"),
        Source::Tunnel(_) => mark!("Detener el túnel"),
        Source::Browser(_) => mark!("Cerrar el navegador"),
        Source::Follow { .. } => mark!("Dejar de seguir el fichero"),
        Source::Copy(_) => mark!("Cancelar esta pasada"),
        Source::Checks => mark!("Dejar de vigilar"),
        Source::Fleet => mark!("Interrumpir lo que quede"),
        Source::ConnectAll(_) => super::connect_all_view::STOP_HINT,
        Source::Broadcast => mark!("Apagar la difusión"),
        Source::Update => mark!("Dejar de descargarla"),
        Source::Watch(_) => mark!("Pararlo"),
    }
}

/// El color del punto de estado de una fila.
fn state_color(ui: &egui::Ui, entry: &Entry) -> egui::Color32 {
    match &entry.item.how {
        How::Running => ok_color(),
        How::Done => ui.visuals().weak_text_color(),
        How::Failed(_) => error_color(),
    }
}

#[derive(Default)]
pub struct ActivityWindow {
    /// Enseñar solo lo que está en marcha (no se guarda: es de esta vez).
    only_running: bool,
}

impl ActivityWindow {
    /// Devuelve si la ventana sigue abierta y lo que haya que hacer.
    fn show(
        &mut self,
        ctx: &egui::Context,
        registry: &activity::Registry,
        now: Instant,
    ) -> (bool, Vec<Action>) {
        let mut open = true;
        let mut actions = vec![];
        egui::Window::new(tr("⏱ Actividad"))
            .id(egui::Id::unique("activity_window"))
            .open(&mut open)
            .default_size([680.0, 420.0])
            .default_pos([200.0, 70.0])
            .show(ctx, |ui| self.ui(ui, registry, now, &mut actions));
        (open, actions)
    }

    fn ui(
        &mut self,
        ui: &mut egui::Ui,
        registry: &activity::Registry,
        now: Instant,
        actions: &mut Vec<Action>,
    ) {
        ui.horizontal(|ui| {
            let running = registry.running();
            let text = match running {
                0 => RichText::new(tr("Nada en marcha ahora mismo")).weak(),
                1 => RichText::new(tr("1 cosa en marcha")).color(ok_color()),
                n => RichText::new(trf!("{n} cosas en marcha", n)).color(ok_color()),
            };
            ui.label(text);
            match registry.failed() {
                0 => {}
                failed => {
                    ui.weak("·");
                    let text = if failed == 1 {
                        tr("1 ha fallado").to_string()
                    } else {
                        trf!("{n} han fallado", n = failed)
                    };
                    ui.colored_label(error_color(), text);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        registry.has_finished(),
                        egui::Button::new(tr("🗑 Limpiar lo terminado")),
                    )
                    .on_hover_text(tr("Quita de la lista lo que ya acabó y lo que falló"))
                    .clicked()
                {
                    actions.push(Action::ClearFinished);
                }
                ui.checkbox(&mut self.only_running, tr("Solo lo que corre"));
            });
        });
        ui.weak(tr(
            "Todo lo que GodRemote tiene en marcha en segundo plano: transferencias del \
             explorador, túneles, ficheros seguidos y vigilados, copias programadas, el panel de \
             estado y los navegadores. Lo que acaba bien se va de la lista al minuto; lo que \
             falla se queda hasta que lo quites. Nada de esto se guarda al cerrar.",
        ));
        ui.separator();
        let rows: Vec<&Entry> = registry
            .rows()
            .into_iter()
            .filter(|entry| !self.only_running || entry.item.how.is_running())
            .collect();
        if rows.is_empty() {
            ui.add_space(8.0);
            ui.weak(tr("No hay nada que contar."));
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("activity_list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for entry in rows {
                    row_ui(ui, entry, now, actions);
                    ui.separator();
                }
            });
    }
}

/// Lo que se cuenta en una fila, tapado con el modo presentación. En una
/// tanda de «Conectar con todos» son los nombres de sus equipos.
fn masked(source: Source, text: &str) -> std::borrow::Cow<'_, str> {
    match source {
        Source::ConnectAll(_) => crate::mask::names(text),
        _ => crate::mask::message(text),
    }
}

/// Una fila: lo que es y cómo va, con lo que se puede hacer con ella.
fn row_ui(ui: &mut egui::Ui, entry: &Entry, now: Instant, actions: &mut Vec<Action>) {
    let item = &entry.item;
    let source = item.source;
    ui.horizontal(|ui| {
        super::status_dot(ui, state_color(ui, entry));
        // El nombre se recorta si no cabe: entero, al pasar el ratón. Con
        // el modo presentación, tapado (véase `crate::mask`): esta ventana
        // también se ve en la pantalla que se está compartiendo.
        let name = format!("{} {}", item.icon, crate::mask::names(&item.what));
        let hover = if item.count > 1 {
            trf!(
                "{nombre} · {n} en total",
                nombre = name.clone(),
                n = item.count
            )
        } else {
            name.clone()
        };
        ui.add(egui::Label::new(RichText::new(name).strong()).truncate())
            .on_hover_text(hover);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !item.how.is_running()
                && ui
                    .small_button("🗙")
                    .on_hover_text(tr("Quitarlo de la lista"))
                    .clicked()
            {
                actions.push(Action::Forget(source));
            }
            if let Some(goto) = goto_label(source)
                && ui
                    .small_button(tr("➡ Ir"))
                    .on_hover_text(tr(goto))
                    .clicked()
            {
                actions.push(Action::Go(source));
            }
            if item.can_stop
                && ui
                    .small_button(tr("⏹ Parar"))
                    .on_hover_text(tr(stop_label(source)))
                    .clicked()
            {
                actions.push(Action::Stop(source));
            }
        });
    });
    // De qué es y desde cuándo.
    let mut about = vec![tr(source.kind()).to_string()];
    if item.host == tr("este equipo") {
        about.push(item.host.clone());
    } else if !item.host.is_empty() {
        about.push(crate::mask::host(&item.host).into_owned());
    }
    about.push(activity::elapsed_label(entry.elapsed(now)));
    ui.weak(about.join(" · "));
    ui.horizontal(|ui| {
        if let Some(progress) = item.progress
            && let Some(fraction) = progress.fraction()
        {
            let text = match progress {
                Progress::Bytes { done, total } => {
                    format!("{} / {}", util::format_size(done), util::format_size(total))
                }
                Progress::Steps { done, total } => format!("{done} / {total}"),
            };
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_width(200.0)
                    .text(text),
            );
        }
        match &item.how {
            How::Running if !item.detail.is_empty() => {
                ui.add(
                    egui::Label::new(RichText::new(masked(source, &item.detail)).weak()).truncate(),
                );
            }
            How::Running => {}
            How::Done => {
                let text = match item.detail.as_str() {
                    "" => tr("Ha terminado").into(),
                    how => masked(source, how),
                };
                ui.colored_label(ui.visuals().weak_text_color(), text);
            }
            How::Failed(why) => {
                ui.add(
                    egui::Label::new(
                        RichText::new(trf!(
                            "Falló: {motivo}",
                            motivo = masked(source, why).into_owned()
                        ))
                        .color(error_color()),
                    )
                    .truncate(),
                );
            }
        }
    });
}

impl App {
    /// Anota en el registro lo que las fuentes tienen ahora mismo. Se hace
    /// en cada fotograma, esté el panel abierto o cerrado.
    pub(super) fn activity_tick(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let items = self.activity_items();
        self.activity.update(items, now);
        // Lo que acabó bien se va solo: hay que volver a pintar a su hora.
        if let Some(after) = self.activity.next_repaint(now) {
            ctx.request_repaint_after(after);
        }
        // Y con el panel a la vista, los segundos de cada fila corren.
        if self.activity_window.is_some() && self.activity.running() > 0 {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    /// La ventana del panel, en cada fotograma.
    pub(super) fn activity_ui(&mut self, ctx: &egui::Context) {
        let Some(mut window) = self.activity_window.take() else {
            return;
        };
        let (open, actions) = window.show(ctx, &self.activity, Instant::now());
        if open {
            self.activity_window = Some(window);
        } else {
            self.focus_active_terminal();
        }
        for action in actions {
            match action {
                Action::Stop(source) => self.stop_activity(source),
                Action::Go(source) => self.go_to_activity(source),
                Action::Forget(source) => self.activity.forget(source),
                Action::ClearFinished => self.activity.clear_finished(),
            }
        }
    }

    /// Abre el panel de actividad (si ya está abierto, no se pierde nada de
    /// lo que esté elegido en él).
    pub(super) fn open_activity(&mut self) {
        if self.activity_window.is_none() {
            self.activity_window = Some(ActivityWindow::default());
        }
    }

    /// El contador de la barra de estado: lo que hay en marcha y, si algo
    /// ha fallado, que lo hay. Al pulsarlo se abre el panel.
    pub(super) fn activity_status(&mut self, ui: &mut egui::Ui) {
        let (running, failed) = (self.activity.running(), self.activity.failed());
        if running == 0 && failed == 0 {
            return;
        }
        // Frases enteras: cada idioma las ordena a su manera.
        let (text, color) = match (running, failed) {
            (0, 1) => (tr("⏱ 1 con fallo").to_string(), error_color()),
            (0, n) => (trf!("⏱ {n} con fallo", n), error_color()),
            (1, 0) => (tr("⏱ 1 en marcha").to_string(), ok_color()),
            (n, 0) => (trf!("⏱ {n} en marcha", n), ok_color()),
            (n, f) => (trf!("⏱ {n} en marcha · {f} con fallo", n, f), error_color()),
        };
        ui.separator();
        let hover = match running {
            0 => tr("Pulsa para abrir el panel de actividad").to_string(),
            1 => tr("1 cosa en marcha. Pulsa para abrir el panel de actividad").to_string(),
            n => trf!(
                "{n} cosas en marcha. Pulsa para abrir el panel de actividad",
                n
            ),
        };
        let label = ui
            .add(
                egui::Label::new(RichText::new(text).color(color))
                    .truncate()
                    .sense(egui::Sense::click()),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(hover);
        if label.clicked() {
            self.open_activity();
        }
    }

    /// Para lo que se pueda parar de una fila, por el mismo camino que su
    /// propia ventana (una transferencia a medias queda como la deja el
    /// explorador).
    fn stop_activity(&mut self, source: Source) {
        match source {
            Source::Transfer { tab, batch } => {
                let Some(TabKind::Sftp(view)) =
                    self.tabs.iter().find(|t| t.id == tab).map(|t| &t.kind)
                else {
                    return;
                };
                for group in view.transfer_groups() {
                    if group.batch != batch {
                        continue;
                    }
                    for id in group.running {
                        view.cancel_transfer(id);
                    }
                }
            }
            Source::Dropped { tab } => self.uploads.cancel(tab),
            Source::Tunnel(id) => self.stop_tunnel(id),
            Source::Browser(id) => self.stop_browser(id),
            Source::Follow { tab } => {
                if let Some(index) = self.tabs.iter().position(|t| t.id == tab) {
                    self.stop_follow(index);
                }
            }
            Source::Copy(id) => self.cancel_copy(id),
            Source::Checks => {
                // (Al soltarlo se cierran sus conexiones.)
                self.dashboard_window = None;
            }
            Source::Fleet => {
                if let Some(run) = self.fleet_window.as_ref().and_then(|w| w.run.as_ref()) {
                    run.cancel();
                }
            }
            Source::ConnectAll(_) => self.stop_connect_all(),
            Source::Broadcast => self.broadcast.enabled = false,
            Source::Update => self.stop_update(),
            // Una mirada a un fichero vigilado dura un momento y no se
            // puede cortar: su fila no ofrece pararla.
            Source::Watch(_) => {}
        }
    }

    /// Lleva a donde está lo de una fila: su pestaña, su ventana o su
    /// ajuste.
    fn go_to_activity(&mut self, source: Source) {
        match source {
            Source::Transfer { tab, .. } | Source::Dropped { tab } | Source::Follow { tab } => {
                if let Some(index) = self.tabs.iter().position(|t| t.id == tab) {
                    self.show_tab(index);
                }
            }
            Source::Tunnel(_) | Source::Browser(_) => {
                if self.tunnels_window.is_none() {
                    self.tunnels_window = Some(TunnelsWindow::new(&self.tunnel_store));
                }
            }
            Source::Watch(_) => self.open_watched(),
            Source::Copy(_) => self.open_copy_tasks(),
            Source::Checks => self.show_dashboard(),
            Source::ConnectAll(number) => self.show_connect_all(number),
            Source::Update => self.show_update(),
            Source::Fleet | Source::Broadcast => {}
        }
    }

    /// El nombre del equipo de una pestaña, para la columna del equipo.
    fn tab_host(&self, tab: u64) -> String {
        match self.tabs.iter().find(|t| t.id == tab) {
            Some(tab) => match &tab.session {
                Some(session) => session.display_name(),
                None => tr("este equipo").to_string(),
            },
            None => String::new(),
        }
    }

    /// El nombre de un equipo del árbol (vacío si ya no está).
    fn host_name(&self, id: Option<Uuid>) -> String {
        id.and_then(|id| self.tree.session(id))
            .map(|session| session.display_name())
            .unwrap_or_default()
    }

    /// Todo lo que las fuentes tienen que contar en este fotograma. Solo se
    /// leen estados ya calculados: nada de red ni de disco.
    fn activity_items(&self) -> Vec<Item> {
        let mut items = vec![];
        self.transfer_items(&mut items);
        self.tunnel_items(&mut items);
        self.file_items(&mut items);
        self.scheduled_items(&mut items);
        self.command_items(&mut items);
        self.connect_all_items(&mut items);
        self.update_items(&mut items);
        items
    }

    /// Las transferencias del explorador (SFTP y FTP, también las de
    /// servidor a servidor y las sincronizaciones) y lo que se ha soltado
    /// sobre la pestaña de un terminal.
    fn transfer_items(&self, items: &mut Vec<Item>) {
        for tab in &self.tabs {
            let TabKind::Sftp(view) = &tab.kind else {
                continue;
            };
            for group in view.transfer_groups() {
                let source = Source::Transfer {
                    tab: tab.id,
                    batch: group.batch,
                };
                let what = if group.files > 1 {
                    trf!("{n} ficheros", n = group.files)
                } else {
                    group.label.clone()
                };
                let mut item = Item::new(source, what)
                    .icon(group.icon)
                    .host(&view.host)
                    .count(group.files);
                if group.total > 0 {
                    item = item.bytes(group.done, group.total);
                }
                items.push(if !group.running.is_empty() {
                    item.detail(&group.current).stoppable()
                } else if let Some(error) = &group.error {
                    item.failed(error)
                } else if group.failed_files > 0 {
                    item.failed(trf!(
                        "{n} fichero(s) no se pudieron copiar",
                        n = group.failed_files
                    ))
                } else {
                    item.done()
                });
            }
        }
        for drop in self.uploads.activity() {
            let what = if drop.files > 1 {
                trf!("{n} ficheros", n = drop.files)
            } else {
                drop.name.clone()
            };
            let mut item = Item::new(Source::Dropped { tab: drop.tab }, what)
                .host(self.tab_host(drop.tab))
                .count(drop.files)
                .detail(&drop.dir)
                .stoppable();
            if drop.total > 0 {
                item = item.bytes(drop.done, drop.total);
            }
            items.push(item);
        }
    }

    /// Los túneles del gestor y los navegadores tunelizados.
    fn tunnel_items(&self, items: &mut Vec<Item>) {
        for (id, run) in &self.tunnel_runs {
            let Some(tunnel) = self.tunnel_store.get(*id) else {
                continue;
            };
            let item = Item::new(Source::Tunnel(*id), tunnel.display_name())
                .host(self.host_name(tunnel.session));
            items.push(if run.retrying() {
                item.detail(tr("Reconectando…")).stoppable()
            } else {
                match &run.running.state {
                    RunState::Connecting(_) => item.detail(tr("Iniciando…")).stoppable(),
                    RunState::Active => item.detail(tunnel.tunnel.describe()).stoppable(),
                    RunState::Stopped => item.done(),
                    RunState::Failed(error) => item.failed(error),
                }
            });
        }
        for (id, run) in &self.browsers {
            let item = Item::new(Source::Browser(*id), tr("Navegador tunelizado")).host(&run.name);
            items.push(match &run.running.state {
                BrowserState::Starting(_) => item.detail(tr("Abriendo el navegador…")).stoppable(),
                BrowserState::Open(port) => item
                    .detail(trf!("SOCKS5 en 127.0.0.1:{puerto}", puerto = port))
                    .stoppable(),
                BrowserState::Closed => item.done(),
                BrowserState::Failed(error) => item.failed(error),
            });
        }
    }

    /// Los ficheros que se están siguiendo y las miradas a los vigilados.
    fn file_items(&self, items: &mut Vec<Item>) {
        for tab in &self.tabs {
            let TabKind::Follow(view) = &tab.kind else {
                continue;
            };
            let item =
                Item::new(Source::Follow { tab: tab.id }, view.path()).host(self.tab_host(tab.id));
            items.push(match (view.is_following(), view.trouble()) {
                (true, _) => item.stoppable(),
                (false, Some(error)) => item.failed(error),
                (false, None) => item.done(),
            });
        }
        // Una mirada en marcha, y el último problema de cada fichero
        // vigilado (que es lo que hay que ver aunque no se esté mirando).
        let looking: Vec<Uuid> = self.watch_runs.values().map(|run| run.file()).collect();
        for file in &self.watched.files {
            let item =
                Item::new(Source::Watch(file.id), file.name()).host(self.host_name(file.host));
            if looking.contains(&file.id) {
                items.push(item.detail(tr("Mirando el fichero…")));
            } else if let Some(trouble) = &file.trouble {
                items.push(item.failed(trouble));
            }
        }
    }

    /// Las pasadas de las copias programadas y el panel de estado con sus
    /// comprobaciones.
    fn scheduled_items(&self, items: &mut Vec<Item>) {
        for task in &self.settings.copy_tasks {
            let item = Item::new(Source::Copy(task.id), &task.name).host(self.host_name(task.host));
            match self.copy_runs.values().find(|run| run.task() == task.id) {
                Some(run) => {
                    let (done, total, what) = run.activity();
                    let mut item = item.detail(what).stoppable();
                    if total > 0 {
                        item = item.bytes(done, total);
                    }
                    items.push(item);
                }
                // Lo que falló la última vez, hasta que se vea.
                None => {
                    if let Some(outcome) = &task.last_result
                        && !outcome.ok
                    {
                        items.push(item.failed(&outcome.detail));
                    }
                }
            }
        }
        if let Some((hosts, failing, alerting)) = self.dashboard_activity() {
            let item =
                Item::new(Source::Checks, trf!("Vigilando {n} equipo(s)", n = hosts)).stoppable();
            items.push(match (failing, alerting) {
                (0, 0) => item,
                (0, n) => item.detail(trf!("{n} equipo(s) con alertas", n)),
                (n, _) => item.detail(trf!("{n} comprobación(es) en fallo", n)),
            });
        }
    }

    /// La orden en los equipos de una carpeta y la difusión del terminal.
    fn command_items(&self, items: &mut Vec<Item>) {
        if let Some(run) = self.fleet_window.as_ref().and_then(|w| w.run.as_ref()) {
            let total = run.hosts.len();
            let (ok, bad, left) = run.summary();
            // (La orden no se enseña: puede llevar una contraseña.)
            let item = Item::new(Source::Fleet, trf!("Orden en {n} equipo(s)", n = total))
                .count(total)
                .steps((total - left) as u64, total as u64);
            items.push(if left > 0 {
                item.detail(trf!("{ok} bien, {bad} con error", ok, bad))
                    .stoppable()
            } else if bad > 0 {
                item.failed(trf!("{bad} equipo(s) con error", bad))
            } else {
                item.done()
            });
        }
        if self.broadcast.enabled {
            let receivers = self
                .tabs
                .iter()
                .filter(|tab| {
                    matches!(tab.kind, TabKind::Terminal(_)) && self.broadcast.includes(tab.id)
                })
                .count();
            let what = trf!("Escribiendo en {n} terminal(es)", n = receivers);
            items.push(Item::new(Source::Broadcast, what).stoppable());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Registry;

    /// Pinta la ventana de verdad con egui, lee los textos que quedan en
    /// pantalla y pulsa sobre ellos (como en `workspaces_view::tests`).
    struct Harness {
        ctx: egui::Context,
        window: ActivityWindow,
        registry: Registry,
        now: Instant,
        actions: Vec<Action>,
        texts: Vec<(String, egui::Rect)>,
        time: f64,
    }

    impl Harness {
        fn new(registry: Registry) -> Self {
            let mut h = Self {
                ctx: egui::Context::default(),
                window: ActivityWindow::default(),
                registry,
                now: Instant::now(),
                actions: vec![],
                texts: vec![],
                time: 0.0,
            };
            h.settle();
            h
        }

        fn frame_with(&mut self, events: Vec<egui::Event>) {
            self.time += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 900.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let (window, registry, now) = (&mut self.window, &self.registry, self.now);
            let mut actions = vec![];
            let mut output = self.ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                let (_, mut found) = window.show(&ctx, registry, now);
                actions.append(&mut found);
            });
            output.textures_delta.clear();
            self.actions.append(&mut actions);
            fn collect(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        let rect = text.galley.rect.translate(text.pos.to_vec2());
                        out.push((text.galley.text().to_string(), rect));
                    }
                    egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
                    _ => {}
                }
            }
            self.texts.clear();
            for clipped in &output.shapes {
                collect(&clipped.shape, &mut self.texts);
            }
        }

        fn settle(&mut self) {
            for _ in 0..4 {
                self.frame_with(vec![]);
            }
        }

        fn sees(&self, text: &str) -> bool {
            self.texts.iter().any(|(t, _)| t.contains(text))
        }

        fn all_texts(&self) -> Vec<&str> {
            self.texts.iter().map(|(t, _)| t.as_str()).collect()
        }

        /// Pulsa el `n`-ésimo texto igual a `text` (de arriba abajo).
        fn click_nth(&mut self, text: &str, n: usize) {
            let mut found: Vec<egui::Rect> = self
                .texts
                .iter()
                .filter(|(t, _)| t == text)
                .map(|(_, r)| *r)
                .collect();
            found.sort_by(|a, b| a.top().total_cmp(&b.top()));
            let Some(rect) = found.get(n) else {
                panic!("no se ve {text:?} (n.º {n}) entre {:?}", self.all_texts());
            };
            let pos = rect.center();
            self.time += 1.0;
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame_with(vec![egui::Event::PointerMoved(pos)]);
            self.frame_with(vec![press(true)]);
            self.frame_with(vec![press(false)]);
            self.settle();
        }

        fn click(&mut self, text: &str) {
            self.click_nth(text, 0);
        }
    }

    fn tunnel(n: u128) -> Source {
        Source::Tunnel(Uuid::from_u128(n))
    }

    /// Un registro con una transferencia en marcha, un túnel que falló y un
    /// fichero vigilado que no se puede parar.
    fn registry() -> Registry {
        let mut registry = Registry::default();
        let transfer = Source::Transfer { tab: 7, batch: 3 };
        registry.update(
            vec![
                Item::new(transfer, "12 ficheros")
                    .host("web-01")
                    .count(12)
                    .bytes(512 * 1024, 1024 * 1024)
                    .detail("informe.pdf")
                    .stoppable(),
                Item::new(tunnel(1), "Proxmox")
                    .host("madrid")
                    .failed("Se perdió la conexión"),
                Item::new(Source::Watch(Uuid::from_u128(9)), "nginx.conf").host("web-02"),
            ],
            Instant::now(),
        );
        registry
    }

    #[test]
    fn the_panel_shows_what_runs_what_failed_and_how_it_goes() {
        let h = crate::mask::plain_mode(|| Harness::new(registry()));
        assert!(h.sees("⏱ Actividad"));
        // Lo que corre, lo que falló y su cuenta.
        assert!(h.sees("2 cosas en marcha") && h.sees("1 ha fallado"));
        assert!(h.sees("12 ficheros") && h.sees("informe.pdf"));
        assert!(h.sees("Transferencia") && h.sees("web-01"));
        // El progreso, en bytes.
        assert!(h.sees("512.0 KB / 1.0 MB"), "{:?}", h.all_texts());
        assert!(h.sees("Falló: Se perdió la conexión"));
        // Y el fichero vigilado, sin barra ni fallo.
        assert!(h.sees("nginx.conf") && h.sees("Fichero vigilado"));
    }

    #[test]
    fn only_what_can_be_stopped_offers_stopping_it() {
        let mut h = Harness::new(registry());
        // Una transferencia se puede parar; una mirada a un fichero
        // vigilado, no; y lo que ya falló tampoco.
        let stops = h.texts.iter().filter(|(t, _)| t == "⏹ Parar").count();
        assert_eq!(stops, 1, "{:?}", h.all_texts());
        h.click("⏹ Parar");
        assert!(
            matches!(
                h.actions[..],
                [Action::Stop(Source::Transfer { tab: 7, batch: 3 })]
            ),
            "{} acciones",
            h.actions.len()
        );
    }

    #[test]
    fn each_row_leads_to_where_its_thing_is() {
        let mut h = Harness::new(registry());
        h.click("➡ Ir");
        assert!(matches!(
            h.actions[..],
            [Action::Go(Source::Transfer { tab: 7, .. })]
        ));
    }

    #[test]
    fn what_finished_can_be_taken_off_the_list() {
        let mut h = Harness::new(registry());
        // Solo lo terminado se puede quitar a mano: aquí, el túnel fallido.
        assert_eq!(h.texts.iter().filter(|(t, _)| t == "🗙").count(), 1);
        h.click("🗙");
        assert!(matches!(h.actions[..], [Action::Forget(Source::Tunnel(_))]));

        let mut h = Harness::new(registry());
        h.click("🗑 Limpiar lo terminado");
        assert!(matches!(h.actions[..], [Action::ClearFinished]));
    }

    #[test]
    fn the_list_can_show_only_what_is_running() {
        let mut h = Harness::new(registry());
        h.click("Solo lo que corre");
        assert!(h.sees("12 ficheros"));
        assert!(
            !h.sees("Falló: Se perdió la conexión"),
            "{:?}",
            h.all_texts()
        );
        // Sin nada en marcha, lo dice.
        let mut h = Harness::new(Registry::default());
        assert!(h.sees("Nada en marcha ahora mismo") && h.sees("No hay nada que contar."));
        h.click("Solo lo que corre");
        assert!(h.sees("No hay nada que contar."));
    }

    /// Una tanda de «Conectar con todos»: se para, lleva a sus pestañas, y
    /// los nombres de sus equipos se tapan aunque parezcan una palabra.
    #[test]
    fn a_batch_of_connections_stops_leads_to_its_tabs_and_hides_its_names() {
        let batch = Source::ConnectAll(2);
        let row = || Item::new(batch, "8 equipos de «Clientes»").steps(5, 8);
        let registry = |item: Item| {
            let mut registry = Registry::default();
            registry.update(vec![item], Instant::now());
            registry
        };
        crate::mask::plain_mode(|| {
            let running = row().detail("Conectando: Proxmox, web-01").stoppable();
            let mut h = Harness::new(registry(running));
            assert!(h.sees("Conectar con todos") && h.sees("5 / 8"));
            assert!(h.sees("Conectando: Proxmox, web-01"));
            h.click("⏹ Parar");
            h.click("➡ Ir");
            assert!(matches!(
                h.actions[..],
                [Action::Stop(a), Action::Go(b)] if a == batch && b == batch
            ));
            let h = Harness::new(registry(row().failed("Proxmox, web-01 y 1 más")));
            assert!(h.sees("Falló: Proxmox, web-01 y 1 más"));
            // Parada a medias no es lo mismo que terminada.
            let h = Harness::new(registry(row().detail("Parado").done()));
            assert!(h.sees("Parado") && !h.sees("Ha terminado"));
        });
        crate::mask::presenting(|| {
            use crate::mask::Kind;
            crate::mask::learn(&[
                (Kind::Host, "Proxmox".into()),
                (Kind::Folder, "Clientes".into()),
            ]);
            for item in [
                row().detail("Conectando: Proxmox"),
                row().failed("Proxmox (sin respuesta)"),
            ] {
                let h = Harness::new(registry(item));
                assert!(
                    !h.sees("Proxmox") && !h.sees("Clientes"),
                    "{:?}",
                    h.all_texts()
                );
            }
        });
    }

    /// La costura con el modo presentación (véase [`crate::mask`]): esta
    /// ventana también se ve en la pantalla que se está compartiendo, así
    /// que el equipo, el nombre y el motivo del fallo salen tapados.
    #[test]
    fn with_presentation_mode_the_panel_hides_the_names() {
        // Sin el modo, los nombres de verdad.
        crate::mask::plain_mode(|| {
            let h = Harness::new(registry());
            assert!(h.sees("web-01"), "{:?}", h.all_texts());
        });
        crate::mask::presenting(|| {
            // Lo que la aplicación apunta una vez por fotograma antes de
            // pintar: aquí, el equipo al que va el túnel que falló.
            crate::mask::learn(&[(crate::mask::Kind::Host, "web-01".into())]);
            let mut registry = Registry::default();
            registry.update(
                vec![
                    Item::new(tunnel(1), "web-01")
                        .host("web-01")
                        .failed("No se pudo conectar con 10.44.7.12"),
                ],
                Instant::now(),
            );
            let h = Harness::new(registry);
            let texts = h.all_texts().join(" | ");
            // Ni el nombre del equipo, ni su dirección, en ninguna parte:
            // ni en la fila, ni en «de qué es», ni en el motivo del fallo.
            assert!(!texts.contains("web-01"), "{texts}");
            assert!(!texts.contains("10.44.7.12"), "{texts}");
            // Y en su sitio, su marcador (el reparto es de toda la
            // ejecución, así que se pregunta en vez de darlo por hecho).
            let marker = crate::mask::host("web-01").into_owned();
            assert!(h.sees(&marker), "{marker} · {texts}");
            // Una dirección tapada sigue pareciendo una dirección.
            assert!(h.sees("10.0.0."), "{texts}");
        });
    }
}
