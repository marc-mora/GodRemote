//! Lo que se ve de la actualización (véase [`crate::updater`]): la línea de
//! la barra de estado, la ventana que sale al pulsarla, su fila en el panel
//! de actividad y su parte de los ajustes. Y lo que le toca hacer a la
//! ventana principal: al cerrarse, dejar encargado lo que haya que instalar,
//! y al volver a abrirse, recuperar las pestañas que había.
//!
//! Nada de esto le sale al paso a nadie: la ventana solo se abre al
//! pulsar el aviso. La excepción es haber pedido «Actualizar y volver a
//! abrir» y que no haya podido ser: se cuenta al volver.
//!
//! En la edición sin aviso de versiones hay una fachada vacía en su lugar
//! (`updater_view/none.rs`).

use std::time::{Duration, Instant};

use egui::RichText;

use super::update_view::{self, RUNNING};
use super::{App, SavedTabs, util};
use crate::activity::{Item, Source};
use crate::i18n::tr;
use crate::theme::{Settings, warn_color};
use crate::trf;
use crate::update_check::{RELEASES_URL, Waker};
use crate::updater::{
    self, ByHand, Obstacle, Phase, Problem, Status, Support, Updater, changes_url, store::now,
};

/// Tras pedir «Actualizar y volver a abrir», lo que puede tardar la ventana
/// en cerrarse o en preguntar algo. Pasado esto, es que se ha cancelado.
const LEAVING: Duration = Duration::from_secs(3);

/// Lo de la actualización, mientras GodRemote está abierto.
pub(super) struct UpdateUi {
    updater: Updater,
    /// La ventana está abierta.
    window: bool,
    /// Se pidió actualizar y no ha salido bien: falta contarlo.
    tell: bool,
    /// Y, si es cosa del usuario terminarla, abrirle la imagen de disco.
    open_image: bool,
    /// Las pestañas del arranque son las que había antes de actualizar.
    came_back: bool,
    /// Se ha pedido «Actualizar y volver a abrir».
    leaving: Leaving,
    /// Se pidió, pero hay otra ventana de GodRemote abierta.
    blocked: bool,
    /// Su fila en el panel de actividad ([`activity_row`]).
    row: Option<Item>,
}

impl UpdateUi {
    /// La pone en marcha. Devuelve también las pestañas que había al pulsar
    /// «Actualizar y volver a abrir», si se viene de ahí.
    pub(super) fn start(
        rt: &tokio::runtime::Handle,
        settings: &Settings,
        waker: Waker,
    ) -> (Self, Option<SavedTabs>) {
        // Con la prueba de arranque no se toca nada.
        let allowed = std::env::var_os(super::probe::ENV).is_none();
        let auto = settings.check_updates && settings.install_updates;
        let (updater, welcome) = Updater::start(rt, auto, allowed, waker);
        let tabs = welcome
            .tabs
            .and_then(|tabs| serde_json::from_value::<SavedTabs>(tabs).ok());
        let update = Self {
            updater,
            window: false,
            tell: welcome.failed,
            open_image: welcome.failed,
            came_back: tabs.is_some(),
            leaving: Leaving::default(),
            blocked: false,
            row: None,
        };
        (update, tabs)
    }

    /// Las pestañas del arranque son las que había antes de actualizar: se
    /// abren ellas, y no el espacio de trabajo de siempre.
    pub(super) fn came_back(&self) -> bool {
        self.came_back
    }
}

/// Lo que se pide desde la ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    /// «Actualizar y volver a abrir».
    Reopen,
    /// «Descargar y actualizar» o «Volver a intentarlo».
    Download,
    Stop,
    Skip,
    /// La página con los cambios de esa versión.
    Changes,
    /// La página de descargas.
    Downloads,
    /// Un terminal con la orden que la instala.
    Terminal,
    /// La imagen de disco de macOS.
    Image,
}

/// Lo que dice la barra de estado, y lo que se lee al pasar el ratón.
fn notice(status: &Status) -> (String, String) {
    let version = &status.version;
    let text = match status.phase {
        Phase::Downloading { total: 0, .. } => trf!("Descargando la {version}…", version),
        Phase::Downloading { done, total } => trf!(
            "Descargando la {version}… {percent}",
            version,
            percent = util::percent(done as f32 / total as f32 * 100.0)
        ),
        Phase::Publishing => trf!("⬆ Versión {version}, publicándose", version),
        Phase::Ready => trf!("⬆ Versión {version} lista", version),
        Phase::Installing => trf!("⬆ Instalando la {version}…", version),
        Phase::Installed => trf!("⬆ Versión {version} instalada", version),
        Phase::Offered | Phase::Elsewhere => trf!("⬆ Versión {version} disponible", version),
    };
    let hint = if status.obstacle.is_some() {
        tr("Abre la página de descargas en el navegador").to_string()
    } else if let Some(problem) = &status.problem {
        what_failed(problem)
    } else if status.phase == Phase::Ready && status.by_hand.is_none() {
        tr("Se instala al cerrar GodRemote. Pulsa para actualizar ahora o ver los cambios")
            .to_string()
    } else {
        explain(status)
    };
    (text, hint)
}

/// En qué punto está, en una frase o dos.
fn explain(status: &Status) -> String {
    let text = match status.phase {
        Phase::Offered => tr(
            "Se descarga de GitHub y, antes de instalarla, se comprueba que la firma es la \
                de GodRemote.",
        ),
        Phase::Publishing => tr(
            "Se acaba de publicar y sus paquetes se están subiendo todavía. GodRemote mira \
                cada poco si ya están.",
        ),
        Phase::Downloading { .. } => {
            tr("Se está descargando. Puedes seguir trabajando: GodRemote no se cierra solo.")
        }
        Phase::Elsewhere => tr("La está descargando otra ventana de GodRemote."),
        Phase::Installing => {
            tr("El instalador está en marcha. Cierra GodRemote para que pueda seguir.")
        }
        Phase::Installed => tr(
            "Ya está instalada: lo ha hecho otra ventana de GodRemote al cerrarse. Se usará \
                la próxima vez que lo abras.",
        ),
        Phase::Ready => match status.by_hand {
            None => tr("Ya está descargada y comprobada. Se instala al cerrar GodRemote."),
            Some(ByHand::Administrator) => tr(
                "Ya está descargada y comprobada. Instalarla necesita permisos de \
                    administrador: abre un terminal con la orden escrita, léela y pulsa Intro. \
                    Cuando acabe, cierra GodRemote y vuelve a abrirlo.",
            ),
            Some(why) => {
                return trf!(
                    "Ya está descargada y comprobada. {why} Abre la imagen de disco, cierra \
                     GodRemote y arrástralo a Aplicaciones.",
                    why = by_hand(why)
                );
            }
        },
    };
    text.to_string()
}

/// Por qué el último paso no lo puede dar GodRemote.
fn by_hand(why: ByHand) -> &'static str {
    match why {
        ByHand::Administrator => tr(
            "Esta copia viene del paquete .deb: la versión nueva se descarga sola, pero \
                instalarla necesita permisos de administrador. GodRemote te deja la orden \
                escrita en un terminal.",
        ),
        ByHand::Translocated => {
            tr("macOS está usando una copia temporal de GodRemote, que no se puede cambiar.")
        }
        ByHand::Volume => {
            tr("GodRemote se ha abierto desde una imagen de disco, donde no se puede cambiar.")
        }
        ByHand::ReadOnly => tr("macOS no deja que GodRemote se cambie solo donde está."),
    }
}

fn what_failed(problem: &Problem) -> String {
    let reason = problem.failure.trouble.describe();
    if problem.installing {
        trf!("No se ha podido instalar: {reason}.", reason)
    } else {
        trf!("No se ha podido descargar: {reason}.", reason)
    }
}

/// Lo que no ha salido bien, si algo no ha salido bien.
fn problem_ui(ui: &mut egui::Ui, status: &Status, now: u64) {
    let Some(problem) = &status.problem else {
        return;
    };
    ui.add_space(4.0);
    ui.add(egui::Label::new(RichText::new(what_failed(problem)).color(warn_color())).wrap());
    let detail = crate::mask::foreign(&problem.failure.detail);
    if !detail.is_empty() {
        let detail = trf!("Detalle: {detail}", detail);
        ui.add(egui::Label::new(RichText::new(detail).weak()).wrap());
    }
    if let Some(retry) = problem.retry.filter(|retry| *retry > now) {
        ui.weak(trf!(
            "Se vuelve a intentar {when}.",
            when = update_view::when(retry, now)
        ));
    } else if problem.installing {
        ui.weak(trf!(
            "GodRemote sigue como estaba, en la {version}.",
            version = RUNNING
        ));
    }
}

/// Lo que cuenta la ventana y lo que se puede hacer desde ella.
fn window_body(ui: &mut egui::Ui, status: &Status, blocked: bool, now: u64) -> Option<Action> {
    let mut action = None;
    ui.set_width(430.0);
    ui.heading(trf!("GodRemote {version}", version = status.version));
    ui.weak(trf!("Tienes la {version}.", version = RUNNING));
    ui.add_space(6.0);
    ui.add(egui::Label::new(explain(status)).wrap());
    if let Phase::Downloading { done, total } = status.phase {
        ui.add_space(4.0);
        // (Mientras no se sabe cuánto mide se está comprobando la firma.)
        let (fraction, text) = match total {
            0 => (0.0, String::new()),
            _ => (
                done as f32 / total as f32,
                format!("{} / {}", util::format_size(done), util::format_size(total)),
            ),
        };
        ui.add(egui::ProgressBar::new(fraction).text(text));
    }
    let installs = status.phase == Phase::Ready && status.by_hand.is_none();
    if installs {
        ui.weak(tr(
            "Si la actualizas ahora, GodRemote se cierra y se vuelve a abrir con tus pestañas, \
             menos las de conexiones sin guardar, contenedores, comparaciones y ficheros \
             abiertos en el editor.",
        ));
    }
    problem_ui(ui, status, now);
    if blocked && installs {
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(tr(
                    "Hay otra ventana de GodRemote abierta. La versión nueva se instala al \
                     cerrar la última.",
                ))
                .color(warn_color()),
            )
            .wrap(),
        );
    }
    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        // Lo que toca hacer ahora, si toca algo.
        let main = match (status.phase, status.by_hand) {
            (Phase::Ready, None) => Some((tr("Actualizar y volver a abrir"), Action::Reopen)),
            (Phase::Ready, Some(ByHand::Administrator)) => {
                Some((tr("Abrir un terminal"), Action::Terminal))
            }
            (Phase::Ready, Some(_)) => Some((tr("Abrir la imagen de disco"), Action::Image)),
            (Phase::Installed, _) => Some((tr("Cerrar y volver a abrir"), Action::Reopen)),
            (Phase::Downloading { .. }, _) => Some((tr("Parar"), Action::Stop)),
            (Phase::Offered, _) if status.problem.is_some() => {
                Some((tr("Volver a intentarlo"), Action::Download))
            }
            (Phase::Offered, _) => Some((tr("Descargar y actualizar"), Action::Download)),
            (Phase::Publishing | Phase::Elsewhere | Phase::Installing, _) => None,
        };
        if let Some((text, what)) = main
            && ui.button(text).clicked()
        {
            action = Some(what);
        }
        if ui
            .button(tr("Ver los cambios"))
            .on_hover_text(tr("Abre la página de esa versión en el navegador"))
            .clicked()
        {
            action = Some(Action::Changes);
        }
        // (Con la que ya está puesta, o poniéndose, no hay nada que saltar.)
        if !matches!(status.phase, Phase::Installed | Phase::Installing)
            && ui
                .button(tr("Saltar esta versión"))
                .on_hover_text(tr(
                    "No se vuelve a hablar de ella hasta que haya otra. Se puede cambiar de \
                     idea en los ajustes",
                ))
                .clicked()
        {
            action = Some(Action::Skip);
        }
    });
    if status.problem.is_some()
        && ui
            .link(tr("Abrir la página de descargas"))
            .on_hover_text(RELEASES_URL)
            .clicked()
    {
        action = Some(Action::Downloads);
    }
    action
}

/// La orden que instala un `.deb`, para escribirla en un terminal.
fn deb_command(package: &std::path::Path) -> Option<String> {
    // (Sin una ruta entera, apt lo buscaría en sus repositorios.)
    let package = std::path::absolute(package).ok()?;
    let package = package.to_str().filter(|p| !p.contains(char::is_control))?;
    Some(format!(
        "sudo apt install {}",
        crate::sftp::compare::shell_quote(package)
    ))
}

impl App {
    /// En cada vuelta de la aplicación (también minimizada): si hay una
    /// versión nueva y qué dicen los ajustes.
    pub(super) fn update_sync(&mut self) {
        let told = self.updates.notice(self.settings.check_updates);
        let auto = self.settings.check_updates && self.settings.install_updates;
        // Con el aviso apagado puede haberse buscado a mano: no se baja
        // sola ni sale en la barra de estado, pero se puede pedir.
        let newer = told.or_else(|| self.updates.status().newer);
        self.update.updater.sync(newer.as_deref(), auto);

        let status = self.update.updater.status();
        let before = self.update.row.take();
        let was_there = before.is_some();
        self.update.row = activity_row(status.as_ref(), before);
        if was_there && self.update.row.is_none() && !status.as_ref().is_some_and(arrived) {
            // El panel de actividad daría por terminada una descarga que no
            // lo está.
            self.activity.withdraw(Source::Update);
        }

        if self.update.tell && status.as_ref().is_some_and(to_tell) && self.startup_settled() {
            self.update.tell = false;
            self.update.window = true;
        }
        if self.update.open_image
            && self.update.window
            && let Some(status) = &status
            && status.phase == Phase::Ready
        {
            self.update.open_image = false;
            if status
                .by_hand
                .is_some_and(|why| why != ByHand::Administrator)
            {
                self.update_action(Action::Image, &status.version);
            }
        }
    }

    /// El aviso de la barra de estado, discreto.
    pub(super) fn update_notice(&mut self, ui: &mut egui::Ui) {
        let Some(status) = self.update.updater.status() else {
            return;
        };
        // Con el aviso apagado, solo si se ha pedido.
        if !self.settings.check_updates && !status.requested {
            return;
        }
        let (text, hint) = notice(&status);
        ui.separator();
        if !ui.link(text).on_hover_text(hint).clicked() {
            return;
        }
        if status.obstacle.is_some() {
            // (Si el navegador no se abre, la dirección está en los
            // ajustes.)
            let _ = crate::paths::open_url(RELEASES_URL);
        } else {
            self.show_update();
        }
    }

    pub(super) fn show_update(&mut self) {
        self.update.updater.look();
        self.update.window = true;
    }

    /// La ventana, en cada fotograma.
    pub(super) fn update_window_ui(&mut self, ctx: &egui::Context) {
        self.update_leaving(ctx);
        if !self.update.window {
            return;
        }
        // (Se acaba de saltar, o ya no hay aviso.)
        let Some(status) = self.update.updater.status() else {
            self.close_update_window();
            return;
        };
        if status.problem.as_ref().is_some_and(|p| p.installing) {
            self.update.updater.told();
        }
        let mut open = true;
        let mut action = None;
        egui::Window::new(tr("Versión nueva"))
            .id(egui::Id::unique("update_window"))
            .frame(super::chrome::window_frame(ctx))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                action = window_body(ui, &status, self.update.blocked, now());
            });
        if let Some(action) = action {
            self.update_action(action, &status.version);
            if action == Action::Reopen && !self.update.blocked {
                self.update.leaving.at = Some(Instant::now());
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if !open {
            self.close_update_window();
        }
    }

    fn close_update_window(&mut self) {
        self.update.window = false;
        self.update.blocked = false;
        self.focus_active_terminal();
    }

    fn update_action(&mut self, action: Action, version: &str) {
        let opened = match action {
            Action::Reopen => {
                // (Con el instalador de Windows no se puede con otra ventana
                // abierta; se dice en lugar de cerrar esta para nada.)
                self.update.blocked = self.update.updater.blocked();
                return;
            }
            Action::Download => return self.update.updater.download(),
            Action::Stop => return self.update.updater.stop(),
            Action::Skip => return self.update.updater.skip(),
            Action::Changes => crate::paths::open_url(&changes_url(version)),
            Action::Downloads => crate::paths::open_url(RELEASES_URL),
            Action::Terminal => return self.install_deb(),
            Action::Image => match self.update_package() {
                Some(image) => crate::paths::open_with_system(&image),
                None => return,
            },
        };
        if let Err(error) = opened {
            self.notify(trf!("No se pudo abrir: {error}", error), true);
        }
    }

    /// El paquete que tiene que instalar el usuario. Si se ha estropeado
    /// desde que se bajó, lo dice.
    fn update_package(&mut self) -> Option<std::path::PathBuf> {
        match self.update.updater.package() {
            Ok(package) => package,
            Err(failure) => {
                let problem = Problem {
                    failure,
                    installing: true,
                    retry: None,
                };
                self.notify(what_failed(&problem), true);
                None
            }
        }
    }

    /// Un terminal local con la orden que instala el `.deb` escrita, sin
    /// ejecutar: pide permisos de administrador, y eso lo decide el usuario.
    fn install_deb(&mut self) {
        let package = self.update_package();
        let Some(command) = package.and_then(|package| deb_command(&package)) else {
            return;
        };
        let before = self.tabs.len();
        let shell = self.settings.local_shell.clone();
        self.open_local_shell(tr("Actualizar GodRemote"), &shell);
        if self.tabs.len() > before
            && let Some(super::TabKind::Terminal(view)) =
                self.tabs.last_mut().map(|tab| &mut tab.kind)
        {
            view.set_on_connect(command.into_bytes());
            self.close_update_window();
        }
    }

    /// Olvida «Actualizar y volver a abrir» si se ha contestado que no a la
    /// pregunta de salir: la versión nueva se queda para cuando se cierre.
    fn update_leaving(&mut self, ctx: &egui::Context) {
        let closing = ctx.input(|i| i.viewport().close_requested());
        let asking = self.pending_quit.is_some()
            || self.quit_confirmed
            || self.editors.quit_after_save
            || self.editors.asking();
        self.update.leaving.frame(asking, closing, Instant::now());
    }

    /// La ventana se ha cerrado: deja encargado instalar lo que haya listo
    /// y, si se ha pedido, volver a abrir GodRemote con estas pestañas.
    pub(super) fn update_leave(&mut self) {
        let back = self
            .update
            .leaving
            .left(self.quit_confirmed, Instant::now());
        let tabs = back
            .then(|| serde_json::to_value(self.tabs_snapshot()).ok())
            .flatten();
        self.update.updater.leave(tabs);
        // En macOS, con «Salir de GodRemote» (⌘Q) el sistema termina el
        // proceso al volver de aquí, y `main` no llega a seguir. (Si se
        // sigue, el encargo ya está hecho y no se repite.)
        if cfg!(target_os = "macos") {
            updater::finish(std::process::id());
        }
    }

    /// Su fila en el panel de actividad, si la hay.
    pub(super) fn update_items(&self, items: &mut Vec<Item>) {
        items.extend(self.update.row.clone());
    }

    pub(super) fn stop_update(&mut self) {
        self.update.updater.stop();
    }
}

/// Se pidió actualizar y no ha salido: ¿hay ya algo que contar? Puede que el
/// instalador siga en marcha (y que esté esperando a que se cierre esta
/// ventana). Y si entretanto ha salido otra versión, lo que pasara con
/// aquella ya no viene a cuento.
fn to_tell(status: &Status) -> bool {
    status.phase == Phase::Installing || status.problem.as_ref().is_some_and(|p| p.installing)
}

/// Ya se ha bajado entera.
fn arrived(status: &Status) -> bool {
    matches!(
        status.phase,
        Phase::Ready | Phase::Installing | Phase::Installed
    )
}

/// Su fila en el panel de actividad: mientras se descarga y, si se para, cómo
/// se quedó. `before` es la de la vuelta anterior.
fn activity_row(status: Option<&Status>, before: Option<Item>) -> Option<Item> {
    if let Some(status) = status
        && let Phase::Downloading { done, total } = status.phase
    {
        let what = trf!("GodRemote {version}", version = status.version);
        let item = Item::new(Source::Update, what).stoppable();
        return Some(if total > 0 {
            item.bytes(done, total)
        } else {
            item
        });
    }
    let before = before?;
    if !before.how.is_running() {
        return Some(before);
    }
    // (Lo que falla se cuenta en la barra de estado, y se vuelve a intentar.)
    let stopped = status.is_none_or(|status| {
        let failed = status.problem.as_ref().is_some_and(|p| !p.installing);
        status.phase == Phase::Offered && !failed
    });
    stopped.then(|| before.detail(tr("Parado")).done())
}

/// «Actualizar y volver a abrir», desde que se pulsa hasta que la ventana
/// acaba de cerrarse.
#[derive(Debug, Default)]
struct Leaving {
    /// La última vez que se vio que la ventana se estaba cerrando o
    /// preguntando algo.
    at: Option<Instant>,
    /// Se está cerrando ya: nadie se ha arrepentido.
    closing: bool,
}

impl Leaving {
    /// En cada fotograma. `closing`: se está cerrando en este. (Si aún hay
    /// algo que preguntar, el cierre se cancela en el mismo fotograma, y en
    /// el siguiente ya no consta.)
    fn frame(&mut self, asking: bool, closing: bool, now: Instant) {
        self.at = still_leaving(self.at, asking, now);
        self.closing = closing;
    }

    /// Con la ventana ya cerrada: ¿hay que volver a abrirla?
    fn left(&self, confirmed: bool, now: Instant) -> bool {
        // Desde que empieza a cerrarse hasta aquí pueden pasar varios
        // segundos: se espera a que terminen los navegadores de las
        // conexiones temporales, para borrar su perfil.
        still_leaving(self.at, confirmed || self.closing, now).is_some()
    }
}

/// ¿Se sigue cerrando la ventana para actualizar? `asking`: hay una pregunta
/// en pantalla, ya se ha contestado que sí o se está cerrando.
fn still_leaving(leaving: Option<Instant>, asking: bool, now: Instant) -> Option<Instant> {
    let at = leaving?;
    if asking {
        Some(now)
    } else {
        (now.saturating_duration_since(at) < LEAVING).then_some(at)
    }
}

// --- Los ajustes -------------------------------------------------------------------

/// La casilla «Descargarla e instalarla sola», debajo de la del aviso.
pub(super) fn settings_part(ui: &mut egui::Ui, settings: &mut Settings) {
    let label = tr("Descargarla e instalarla sola");
    let updater = updater::current();
    let support = updater.as_ref().and_then(Updater::support);
    if let Some(Support::None(obstacle)) = support {
        ui.add_enabled(false, egui::Checkbox::new(&mut false, label));
        ui.indent("update_obstacle", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.weak(cannot(obstacle));
                // (Si hay una versión nueva, el enlace sale debajo, con
                // ella.)
                if updater.and_then(|updater| updater.status()).is_none() {
                    update_view::downloads_link(ui);
                }
            });
        });
        return;
    }
    ui.add_enabled(
        settings.check_updates,
        egui::Checkbox::new(&mut settings.install_updates, label),
    )
    .on_hover_text(tr(
        "Descarga el paquete de esta copia, comprueba que lo ha firmado quien publica \
         GodRemote y lo instala al cerrar la aplicación. GodRemote no se cierra ni se reinicia \
         por su cuenta",
    ))
    .on_disabled_hover_text(tr("Solo con el aviso de arriba activado"));
    if let Some(Support::ByHand(_, why)) = support {
        ui.indent("update_by_hand", |ui| {
            ui.add(egui::Label::new(RichText::new(by_hand(why)).weak()).wrap());
        });
    }
}

/// Por qué esta copia no se actualiza sola.
fn cannot(obstacle: Obstacle) -> String {
    trf!(
        "Esta copia no se puede actualizar sola. {why}",
        why = obstacle.describe()
    )
}

/// Debajo de «Hay una versión nueva» (en los ajustes y en «Acerca de»): cómo
/// va, y lo que se puede hacer con ella.
pub(super) fn news_ui(ui: &mut egui::Ui) {
    let Some(updater) = updater::current() else {
        return;
    };
    if let Some(version) = updater.skipped() {
        ui.horizontal_wrapped(|ui| {
            ui.label(trf!("Pediste saltar la {version}.", version));
            if ui.small_button(tr("Volver a ofrecerla")).clicked() {
                updater.offer_again();
            }
        });
        return;
    }
    let Some(status) = updater.status().filter(|status| status.obstacle.is_none()) else {
        return;
    };
    let mut text = explain(&status);
    if let Phase::Downloading { done, total } = status.phase
        && total > 0
    {
        text = notice(&status).0;
        let (done, total) = (util::format_size(done), util::format_size(total));
        text = format!("{text} ({done} / {total})");
    }
    ui.add(egui::Label::new(text).wrap());
    problem_ui(ui, &status, now());
    if status.phase == Phase::Offered {
        let text = if status.problem.is_some() {
            tr("Volver a intentarlo")
        } else {
            tr("Descargar y actualizar")
        };
        if ui.button(text).clicked() {
            updater.download();
        }
    }
    if matches!(status.phase, Phase::Downloading { .. }) && ui.button(tr("Parar")).clicked() {
        updater.stop();
    }
}

#[cfg(test)]
mod tests;
