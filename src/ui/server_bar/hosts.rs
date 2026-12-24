//! Configuración de la barra: la ventana para cambiarla (la general, desde
//! ⚙ Ajustes, o la de un equipo, desde el botón ⚙ de su barra), y las
//! secciones de la ficha de un equipo y de la de una carpeta.
//!
//! Desde la barra de un equipo, lo que se cambia se guarda por defecto solo
//! para ese equipo; también se puede guardar para su carpeta o aplicar a
//! todos (es decir, escribirlo en la general, que usan los equipos sin la
//! suya propia).

use egui::Id;
use uuid::Uuid;

use super::BarRequest;
use crate::i18n::tr;
use crate::model::{Session, Tree};
use crate::monitor::hosts::{self, Source};
use crate::monitor::{BarItem, ServerBar, parse_disks};
use crate::theme;
use crate::trf;
use crate::ui::number::Number;
use crate::ui::{App, util};

/// El equipo desde cuya barra se abrió la ventana.
struct HostTarget {
    id: Uuid,
    name: String,
    /// De dónde sale ahora su configuración.
    source: Source,
    /// La carpeta en la que se guardaría «para la carpeta», si se puede.
    folder: Option<(Uuid, String)>,
    /// La carpeta cuya configuración usaría si quitara la suya.
    inherited: Option<String>,
    /// Es de una carpeta compartida o lo ha puesto un inventario: lo suyo
    /// no se puede cambiar.
    read_only: bool,
}

/// Dónde se guarda lo editado para un equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Save {
    /// Solo para este equipo.
    Host,
    /// Para los equipos de su carpeta.
    Folder,
    /// En la general (para todos los equipos sin la suya).
    All,
    /// Quitar la suya: vuelve a la de su carpeta o a la general.
    Inherited,
}

/// Ventana de la configuración de la barra.
pub struct ServerBarWindow {
    /// Equipo desde cuya barra se abrió; sin él, la configuración general,
    /// que se cambia sobre la marcha.
    host: Option<HostTarget>,
    /// Lo que se edita para un equipo (se guarda al pulsar un botón).
    draft: ServerBar,
}

impl ServerBarWindow {
    /// La de la configuración general (⚙ Ajustes).
    pub fn general() -> Self {
        Self {
            host: None,
            draft: ServerBar::default(),
        }
    }

    /// La de la barra de un equipo, empezando por la que usa ahora.
    fn for_host(tree: &Tree, general: &ServerBar, session: &Session) -> Self {
        let (config, source) = hosts::for_session(tree, general, session);
        let draft = config.clone();
        let editable = |id: Uuid| {
            !crate::share::is_shared(id)
                && !crate::inventory::origin(tree, id).is_some_and(|o| o.generated)
        };
        let in_tree = tree.session(session.id).is_some();
        let folder = hosts::folder_of(tree, session.id).filter(|(id, _)| editable(*id));
        Self {
            host: Some(HostTarget {
                id: session.id,
                name: session.display_name(),
                source,
                folder,
                inherited: tree
                    .inherited(tree.parent_of(session.id))
                    .server_bar
                    .map(|(name, _)| name),
                read_only: !in_tree || !editable(session.id),
            }),
            draft,
        }
    }

    /// Devuelve si sigue abierta y lo que haya que guardar.
    fn show(
        &mut self,
        ctx: &egui::Context,
        general: &mut ServerBar,
        tree: &Tree,
    ) -> (bool, Option<Outcome>) {
        let mut open = true;
        let mut outcome = None;
        egui::Window::new(tr("Barra de información del servidor"))
            .id(Id::unique("server_bar_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([300.0, 70.0])
            .show(ctx, |ui| {
                ui.set_width(470.0);
                outcome = match &self.host {
                    None => general_ui(ui, general, tree),
                    Some(host) => host_ui(ui, host, &mut self.draft),
                };
            });
        if matches!(outcome, Some(Outcome::Host(_) | Outcome::Cancel)) {
            open = false;
        }
        (open, outcome)
    }
}

/// Lo que hay que hacer tras una vuelta de la ventana.
enum Outcome {
    /// Ha cambiado la configuración general.
    General,
    /// Guardar lo editado para un equipo, así (y cerrar).
    Host(Save),
    /// Cerrar sin guardar.
    Cancel,
}

/// La configuración general, que se cambia sobre la marcha.
fn general_ui(ui: &mut egui::Ui, config: &mut ServerBar, tree: &Tree) -> Option<Outcome> {
    let before = config.clone();
    ui.checkbox(
        &mut config.enabled,
        tr("Mostrar la barra bajo los terminales SSH"),
    );
    ui.weak(tr(
        "Los datos se piden por un canal aparte de la misma conexión, sin escribir \
         nada en tu terminal. Hace falta que el servidor tenga una shell POSIX; el \
         uso de CPU, memoria y red sale de /proc (Linux). Cada equipo puede \
         desactivarla en su ficha.",
    ));
    ui.add_space(4.0);
    ui.label(tr(
        "Esta es la configuración general: la usan los equipos que no tienen la suya \
         propia. Para cambiar solo la de un equipo, pulsa ⚙ en su barra o abre su ficha.",
    ));
    let (hosts, folders) = hosts::count_custom(tree);
    if hosts + folders > 0 {
        ui.weak(trf!(
            "Con configuración propia: {equipos} equipo(s) y {carpetas} carpeta(s).",
            equipos = hosts,
            carpetas = folders
        ));
    }
    ui.add_space(6.0);
    ui.add_enabled_ui(config.enabled, |ui| {
        config_ui(ui, Id::unique("server_bar_general"), config);
    });
    ui.add_space(6.0);
    if ui.button(tr("Restablecer")).clicked() {
        *config = ServerBar::default();
    }
    (*config != before).then_some(Outcome::General)
}

/// La de un equipo: se edita una copia y se guarda con los botones.
fn host_ui(ui: &mut egui::Ui, host: &HostTarget, draft: &mut ServerBar) -> Option<Outcome> {
    // (Con el modo presentación, tapados: véase `crate::mask`.)
    ui.strong(crate::mask::names(&host.name).into_owned());
    ui.label(match &host.source {
        Source::General => tr("Ahora usa la configuración general.").to_string(),
        Source::Host => tr("Ahora usa su configuración propia.").to_string(),
        Source::Folder { name, .. } => {
            let name = crate::mask::folder(name);
            trf!("Ahora usa la de la carpeta «{carpeta}».", carpeta = name)
        }
    });
    if host.read_only {
        ui.colored_label(
            theme::warn_color(),
            tr(
                "La configuración propia de este equipo no se puede cambiar (es de una carpeta \
                 compartida o de un inventario, o ya no está en el árbol); la general, sí.",
            ),
        );
    } else {
        ui.weak(tr(
            "Lo que cambies aquí se guarda solo para este equipo, salvo que lo apliques a todos.",
        ));
    }
    ui.add_space(6.0);
    config_ui(ui, Id::unique(("server_bar_host", host.id)), draft);
    ui.add_space(6.0);
    ui.separator();
    let mut save = None;
    let mut cancel = false;
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                !host.read_only,
                egui::Button::new(tr("Guardar solo para este equipo")),
            )
            .on_hover_text(tr("Los demás equipos no cambian"))
            .clicked()
        {
            save = Some(Save::Host);
        }
        if let Some((_, folder)) = &host.folder
            && ui
                .button(trf!(
                    "Guardar para la carpeta «{carpeta}»",
                    carpeta = crate::mask::folder(folder)
                ))
                .on_hover_text(tr(
                    "La usan los equipos de la carpeta y de sus subcarpetas que no tengan la \
                     suya propia (este, también)",
                ))
                .clicked()
        {
            save = Some(Save::Folder);
        }
        let all_hint = match (&host.source, &host.inherited) {
            (Source::Folder { name, .. }, _) => trf!(
                "Lo guarda como configuración general (⚙ Ajustes), la que usan los equipos \
                 sin la suya propia. Este equipo seguirá usando la de la carpeta «{carpeta}».",
                carpeta = crate::mask::folder(name)
            ),
            (Source::Host, Some(folder)) if !host.read_only => trf!(
                "Lo guarda como configuración general (⚙ Ajustes), la que usan los equipos \
                 sin la suya propia. Este equipo deja la suya y pasa a usar la de la carpeta \
                 «{carpeta}».",
                carpeta = crate::mask::folder(folder)
            ),
            _ => tr(
                "Lo guarda como configuración general (⚙ Ajustes), la que usan los equipos \
                 sin la suya propia; este equipo vuelve a usarla",
            )
            .to_string(),
        };
        if ui
            .button(tr("Aplicar a todos los equipos"))
            .on_hover_text(all_hint)
            .clicked()
        {
            save = Some(Save::All);
        }
    });
    ui.horizontal(|ui| {
        if host.source == Source::Host && !host.read_only {
            let label = match &host.inherited {
                Some(folder) => trf!(
                    "Volver a la de la carpeta «{carpeta}»",
                    carpeta = crate::mask::folder(folder)
                ),
                None => tr("Volver a la general").to_string(),
            };
            if ui
                .button(label)
                .on_hover_text(tr("Quita la configuración propia de este equipo"))
                .clicked()
            {
                save = Some(Save::Inherited);
            }
        }
        if ui.button(tr("Cancelar")).clicked() {
            cancel = true;
        }
    });
    match save {
        Some(save) => Some(Outcome::Host(save)),
        None => cancel.then_some(Outcome::Cancel),
    }
}

/// Lo que se puede cambiar de una configuración de la barra: cada cuánto,
/// qué rutas, los umbrales, los avisos y qué datos se ven. `id` distingue
/// cada sitio donde se edita.
fn config_ui(ui: &mut egui::Ui, id: Id, config: &mut ServerBar) {
    let disks_id = id.with("discos");
    let mut field = ui
        .data(|d| d.get_temp::<DisksField>(disks_id))
        .filter(|f| f.matches(config))
        .unwrap_or_else(|| DisksField::new(config));
    egui::Grid::new(id.with("rejilla"))
        .num_columns(2)
        .show(ui, |ui| {
            ui.label(tr("Actualizar cada"));
            ui.add(
                Number::new(&mut config.interval)
                    .range(1..=3600)
                    .suffix(" s"),
            );
            ui.end_row();
            ui.label(tr("Discos"));
            let response = ui
                .add(
                    egui::TextEdit::singleline(&mut field.text)
                        .id(id.with("discos_texto"))
                        .desired_width(260.0)
                        .hint_text("/, /home, /var"),
                )
                .on_hover_text(tr("Rutas del servidor cuyo espacio libre se muestra, \
                     separadas por comas"));
            if response.changed() {
                let (good, bad) = parse_disks(&field.text);
                field.rejected = bad;
                config.disks = or_root(good);
            }
            ui.end_row();
            ui.label(tr("Barritas de uso"));
            ui.checkbox(&mut config.gauges, tr("Junto a CPU, memoria y disco"));
            ui.end_row();
            ui.label(tr("Color de aviso desde"));
            ui.add(
                egui::Slider::new(&mut config.warn, 1.0..=100.0)
                    .suffix(tr(" %"))
                    .max_decimals(0),
            );
            ui.end_row();
            ui.label(tr("Color de error desde"));
            ui.add(
                egui::Slider::new(&mut config.critical, 1.0..=100.0)
                    .suffix(tr(" %"))
                    .max_decimals(0),
            );
            ui.end_row();
            ui.label(tr("Avisos a la vista"));
            ui.checkbox(&mut config.alerts, tr("Resumirlos al final de la barra"))
                .on_hover_text(tr(
                    "Lo que pase del color de aviso o del de error (discos, CPU, memoria, \
                     carga…) se ve al final de la barra, a la derecha: los dos más graves y \
                     «+N» por los demás",
                ));
            ui.end_row();
            ui.label("");
            ui.add_enabled(
                config.alerts,
                egui::Checkbox::new(
                    &mut config.other_disks,
                    tr("También de los demás discos montados"),
                ),
            )
            .on_hover_text(tr(
                "Aunque no estén en la lista de rutas. Se repasan todos más o menos una vez \
                 por minuto, sin contar lo que no son discos (tmpfs, overlay, squashfs, los \
                 de solo lectura…)",
            ));
            ui.end_row();
        });
    if !field.rejected.is_empty() {
        ui.colored_label(
            theme::error_color(),
            trf!(
                "Rutas no admitidas (solo letras, números y / _ . -): {rutas}",
                rutas = field.rejected.join(" ")
            ),
        );
    }
    ui.data_mut(|d| d.insert_temp(disks_id, field));
    ui.add_space(6.0);
    ui.strong(tr("Qué se muestra, y en qué orden"));
    items_ui(ui, id, config);
    config.critical = config.critical.max(config.warn);
}

/// La lista de rutas tal como se escribe (con lo que no se admite).
#[derive(Debug, Clone, Default)]
struct DisksField {
    text: String,
    rejected: Vec<String>,
}

impl DisksField {
    fn new(config: &ServerBar) -> Self {
        Self {
            text: config.disks.join(", "),
            rejected: vec![],
        }
    }

    /// `true` si lo escrito es lo que hay (si no, ha cambiado por otro lado:
    /// se vuelve a escribir).
    fn matches(&self, config: &ServerBar) -> bool {
        or_root(parse_disks(&self.text).0) == config.disks
    }
}

/// Sin ninguna ruta válida se vigila la raíz.
fn or_root(disks: Vec<String>) -> Vec<String> {
    if disks.is_empty() {
        vec!["/".into()]
    } else {
        disks
    }
}

/// Lista de elementos: primero los visibles, en su orden, y después el resto.
fn items_ui(ui: &mut egui::Ui, id: Id, config: &mut ServerBar) {
    enum Action {
        Hide(usize),
        Show(BarItem),
        Up(usize),
        Down(usize),
    }
    let mut action = None;
    let count = config.items.len();
    egui::ScrollArea::vertical()
        .id_salt(id.with("elementos"))
        .max_height(250.0)
        .show(ui, |ui| {
            egui::Grid::new(id.with("elementos_rejilla"))
                .num_columns(2)
                .show(ui, |ui| {
                    for (i, item) in config.items.iter().enumerate() {
                        let mut visible = true;
                        if ui.checkbox(&mut visible, tr(item.label())).changed() {
                            action = Some(Action::Hide(i));
                        }
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(i > 0, egui::Button::new("⬆").small())
                                .on_hover_text(tr("Antes"))
                                .clicked()
                            {
                                action = Some(Action::Up(i));
                            }
                            if ui
                                .add_enabled(i + 1 < count, egui::Button::new("⬇").small())
                                .on_hover_text(tr("Después"))
                                .clicked()
                            {
                                action = Some(Action::Down(i));
                            }
                        });
                        ui.end_row();
                    }
                    for item in BarItem::ALL {
                        if config.items.contains(&item) {
                            continue;
                        }
                        let mut visible = false;
                        if ui.checkbox(&mut visible, tr(item.label())).changed() {
                            action = Some(Action::Show(item));
                        }
                        ui.end_row();
                    }
                });
        });
    match action {
        Some(Action::Hide(i)) => {
            config.items.remove(i);
        }
        Some(Action::Show(item)) => config.items.push(item),
        Some(Action::Up(i)) => config.items.swap(i, i - 1),
        Some(Action::Down(i)) => config.items.swap(i, i + 1),
        None => {}
    }
}

/// Resumen de una configuración en una línea.
fn describe(config: &ServerBar) -> String {
    trf!(
        "Discos: {discos} · cada {n} s · aviso desde {aviso}, error desde {error}",
        discos = crate::mask::names(&config.disks.join(", ")),
        n = config.interval,
        aviso = util::percent(config.warn),
        error = util::percent(config.critical)
    )
}

/// Sección «Barra del servidor» de la ficha de un equipo SSH: usar la
/// general (o la de su carpeta) o una propia.
pub fn host_section(
    ui: &mut egui::Ui,
    session: Uuid,
    own: &mut Option<ServerBar>,
    inherited: Option<&(String, ServerBar)>,
) {
    egui::CollapsingHeader::new(tr("Barra del servidor"))
        .id_salt("host_server_bar")
        .default_open(own.is_some())
        .show(ui, |ui| {
            let inherited_label = match inherited {
                Some((folder, _)) => trf!(
                    "Usar la de la carpeta «{carpeta}»",
                    carpeta = crate::mask::folder(folder)
                ),
                None => tr("Usar la general").to_string(),
            };
            let mut custom = own.is_some();
            ui.horizontal(|ui| {
                ui.radio_value(&mut custom, false, inherited_label);
                ui.radio_value(&mut custom, true, tr("Propia de este equipo"));
            });
            match (custom, own.is_some()) {
                (true, false) => {
                    *own = Some(
                        inherited
                            .map(|(_, bar)| bar.clone())
                            .unwrap_or_else(crate::monitor::general),
                    )
                }
                (false, true) => *own = None,
                _ => {}
            }
            match own {
                Some(config) => {
                    ui.weak(tr(
                        "Rutas, datos y umbrales solo para este equipo (también se cambian \
                         con ⚙ en su barra).",
                    ));
                    config_ui(ui, Id::unique(("server_bar_host", session)), config);
                }
                None => {
                    let config = inherited
                        .map(|(_, bar)| bar.clone())
                        .unwrap_or_else(crate::monitor::general);
                    ui.weak(describe(&config));
                }
            }
        });
}

/// En la ficha de una carpeta: configuración de la barra para sus equipos.
pub fn folder_section(ui: &mut egui::Ui, folder: Option<Uuid>, value: &mut Option<ServerBar>) {
    let mut defined = value.is_some();
    ui.checkbox(
        &mut defined,
        tr("Configuración de la barra del servidor para estos equipos"),
    )
    .on_hover_text(tr(
        "Rutas vigiladas, datos y umbrales de la barra de los equipos de la carpeta y de sus \
         subcarpetas que no tengan la suya propia; sin ella, la general de ⚙ Ajustes",
    ));
    match (defined, value.is_some()) {
        (true, false) => *value = Some(crate::monitor::general()),
        (false, true) => *value = None,
        _ => {}
    }
    if let Some(config) = value {
        ui.indent("folder_server_bar", |ui| {
            config_ui(ui, Id::unique(("server_bar_folder", folder)), config);
        });
    }
}

impl App {
    /// En cada vuelta: anota la configuración general en vigor y atiende la
    /// ventana de la barra, si está abierta.
    pub(in crate::ui) fn server_bar_tick(&mut self, ctx: &egui::Context) {
        crate::monitor::set_general(&self.settings.server_bar);
        let Some(win) = &mut self.server_bar_window else {
            return;
        };
        let (open, outcome) = win.show(ctx, &mut self.settings.server_bar, &self.tree);
        match outcome {
            Some(Outcome::General) => {
                self.settings.server_bar.sanitize();
                self.save_server_bar_settings();
            }
            Some(Outcome::Host(save)) => {
                if let Some(window) = self.server_bar_window.take()
                    && let Some(host) = window.host
                {
                    self.save_host_bar(&host, window.draft, save);
                }
            }
            Some(Outcome::Cancel) | None => {}
        }
        if !open {
            self.server_bar_window = None;
            self.focus_active_terminal();
        }
    }

    /// Lo que se pide desde la barra de un equipo.
    pub(in crate::ui) fn server_bar_request(&mut self, session: &Session, request: BarRequest) {
        match request {
            BarRequest::Configure => {
                self.server_bar_window = Some(ServerBarWindow::for_host(
                    &self.tree,
                    &self.settings.server_bar,
                    session,
                ));
            }
            BarRequest::General => self.server_bar_window = Some(ServerBarWindow::general()),
            BarRequest::UseInherited => {
                let window =
                    ServerBarWindow::for_host(&self.tree, &self.settings.server_bar, session);
                if let Some(host) = window.host.filter(|h| !h.read_only) {
                    self.save_host_bar(&host, window.draft, Save::Inherited);
                }
            }
        }
    }

    fn save_server_bar_settings(&mut self) {
        if let Err(e) = self.settings.save(&crate::paths::settings_file()) {
            self.notify(
                trf!(
                    "No se pudieron guardar las preferencias: {error}",
                    error = format!("{e:#}")
                ),
                true,
            );
        }
    }

    /// Guarda lo editado para la barra de un equipo. Las barras abiertas lo
    /// toman en la siguiente vuelta (y relanzan su consulta si hace falta).
    fn save_host_bar(&mut self, host: &HostTarget, draft: ServerBar, save: Save) {
        let name = &host.name;
        // Quitar la suya, si la tiene y se puede.
        let own = host.source == Source::Host && !host.read_only;
        let mut tree_changed = true;
        let notice = match save {
            Save::Host if !host.read_only => {
                hosts::set_host(&mut self.tree, host.id, Some(draft));
                trf!(
                    "Barra de «{equipo}» guardada solo para este equipo",
                    equipo = name
                )
            }
            Save::Folder => {
                let Some((folder, folder_name)) = &host.folder else {
                    return;
                };
                hosts::set_folder(&mut self.tree, *folder, Some(draft));
                if own {
                    hosts::set_host(&mut self.tree, host.id, None);
                }
                trf!(
                    "Barra guardada para los equipos de la carpeta «{carpeta}»",
                    carpeta = folder_name
                )
            }
            Save::All => {
                let enabled = self.settings.server_bar.enabled;
                self.settings.server_bar = ServerBar { enabled, ..draft };
                self.settings.server_bar.sanitize();
                self.save_server_bar_settings();
                if own {
                    hosts::set_host(&mut self.tree, host.id, None);
                }
                tree_changed = own;
                tr(
                    "Barra guardada como configuración general (para todos los equipos sin la \
                    suya propia)",
                )
                .to_string()
            }
            Save::Inherited if own => {
                hosts::set_host(&mut self.tree, host.id, None);
                match &host.inherited {
                    Some(folder) => trf!(
                        "«{equipo}» vuelve a usar la barra de la carpeta «{carpeta}»",
                        equipo = name,
                        carpeta = folder
                    ),
                    None => trf!(
                        "«{equipo}» vuelve a usar la configuración general de la barra",
                        equipo = name
                    ),
                }
            }
            Save::Host | Save::Inherited => return,
        };
        if tree_changed {
            self.save_tree();
        }
        self.notify(notice, false);
    }
}
