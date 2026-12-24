//! Ventana del panel de estado: todos los equipos SSH de una carpeta a la
//! vez, con sus alertas y su tendencia.
//!
//! Aquí solo se pinta: los datos los recoge y los calcula
//! [`crate::dashboard`] en segundo plano, y es él quien pide repintar cuando
//! llega algo nuevo.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke};
use uuid::Uuid;

use super::notes_view;
use super::tags_view::completions_ui;
use super::util::percent;
use crate::checks::{self, Check, CheckSpec, Pass};
use crate::dashboard::{
    AlertEvent, AlertKind, CheckRow, CheckStatus, Column, Dashboard, DashboardSettings, HostJob,
    HostRow, Link, Options, State, Thresholds, TrendMetric, TrendPoint, brief, fullest_disk,
    is_real_disk, load_per_core, memory_percent, summarize,
};
use crate::i18n::tr;
use crate::mask;
use crate::model::Tree;
use crate::monitor::{format_kb, format_uptime};
use crate::tags::{self, Found, Query};
use crate::theme::{error_color, ok_color, warn_color};
use crate::ui::number::Number;
use crate::ui::util::{masked_field, masked_text};
use crate::{mark, trf};

/// Lo que la ventana pide a la aplicación.
pub enum DashboardRequest {
    None,
    /// Arrancar (o volver a arrancar) el panel con los equipos de la carpeta.
    Start,
    /// Abrir el terminal de un equipo.
    Open(Uuid),
    /// Reintentar ya la conexión de un equipo, preguntando lo que haga falta.
    Retry(Uuid),
    /// Repetir ya las comprobaciones de un equipo, sin esperar a que toquen.
    CheckNow(Uuid),
}

/// Lo que se elige en la ventana: filtro, orden, qué está desplegado.
struct View {
    filter: String,
    only_problems: bool,
    sort: Column,
    descending: bool,
    selected: Option<Uuid>,
    show_settings: bool,
    show_history: bool,
    /// La ventana de las comprobaciones está abierta.
    show_checks: bool,
    editor: ChecksEditor,
    /// Los que cumplen la vista guardada, si es el panel de una.
    in_view: Option<Found>,
    /// Orden de las filas ya calculado, y para qué estado se calculó. De cada
    /// una, si está ahí solo por sus notas (véase [`by_notes`]).
    order: Option<(OrderKey, Vec<(usize, bool)>)>,
}

type OrderKey = (u64, String, bool, Column, bool);

pub struct DashboardWindow {
    /// Carpeta cuyos equipos se vigilan; `None` son todos.
    folder: Option<Uuid>,
    /// Vista guardada cuyos equipos se vigilan, en lugar de una carpeta.
    saved_view: Option<crate::views::View>,
    /// El panel en marcha.
    run: Option<Dashboard>,
    /// Hay que (volver a) arrancarlo.
    start: bool,
    /// El baúl estaba abierto la última vez que se miró.
    vault_open: bool,
    /// Tope de conexiones con el que arrancó (cambiarlo pide recargar).
    started_connections: u32,
    /// Alertas de las que aún no se ha avisado, y desde cuándo esperan.
    news: Vec<AlertEvent>,
    news_since: Option<Instant>,
    /// La ventana está cerrada, pero el panel sigue vigilando en segundo
    /// plano («Seguir vigilando con la ventana cerrada»).
    hidden: bool,
    /// Las comprobaciones con las que el panel está trabajando. Si los
    /// ajustes traen otras (por la sincronización), no se ejecutan hasta
    /// que el usuario recargue.
    applied_checks: Vec<Check>,
    view: View,
}

/// Lo que se está editando en la ventana de las comprobaciones.
#[derive(Default)]
struct ChecksEditor {
    /// La comprobación a la vista: una guardada con sus cambios, o una
    /// nueva. Nada de lo que se teclea llega a los equipos hasta que se
    /// pulsa «Guardar».
    draft: Option<Check>,
    /// Se ha pulsado «Eliminar» y falta el «sí».
    confirm_delete: bool,
}

/// Lo que se espera antes de avisar de una alerta, por si llegan más: al
/// abrir el panel, o si se cae la red, saltan varias casi a la vez y el
/// aviso de la aplicación solo enseña uno.
const NEWS_DELAY: Duration = Duration::from_millis(1200);

impl DashboardWindow {
    pub fn new(folder: Option<Uuid>) -> Self {
        Self {
            folder,
            saved_view: None,
            run: None,
            start: true,
            vault_open: false,
            started_connections: 0,
            news: vec![],
            news_since: None,
            hidden: false,
            applied_checks: vec![],
            view: View {
                filter: String::new(),
                only_problems: false,
                sort: Column::Name,
                descending: false,
                selected: None,
                show_settings: false,
                show_history: true,
                show_checks: false,
                editor: ChecksEditor::default(),
                in_view: None,
                order: None,
            },
        }
    }

    /// Para los equipos que cumplen una vista guardada, estén donde estén.
    pub fn for_view(view: crate::views::View) -> Self {
        Self {
            saved_view: Some(view),
            ..Self::new(None)
        }
    }

    /// Lo que vigila: su carpeta (`None`, todos los equipos) y, si es el de
    /// una vista guardada, cuál (para los espacios de trabajo).
    pub(super) fn watches(&self) -> (Option<Uuid>, Option<&crate::views::View>) {
        (self.folder, self.saved_view.as_ref())
    }

    /// Equipos SSH de la carpeta elegida (con sus subcarpetas) o de la
    /// vista.
    fn hosts(&mut self, tree: &Tree) -> Vec<Uuid> {
        let saved = self.saved_view.as_ref();
        self.view.in_view = saved.map(|saved| saved.found(tree));
        crate::views::ssh_hosts_among(tree, self.folder, self.view.in_view.as_ref())
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    /// Devuelve si la ventana sigue abierta, si han cambiado las
    /// preferencias y lo que haya que hacer.
    fn show(
        &mut self,
        ctx: &egui::Context,
        tree: &Tree,
        settings: &mut DashboardSettings,
    ) -> (bool, bool, DashboardRequest) {
        let mut open = true;
        let before = settings.clone();
        let mut request = DashboardRequest::None;
        if std::mem::take(&mut self.start) {
            request = DashboardRequest::Start;
        }
        let mut clear_history = false;
        let folders = tree.folder_paths();
        let folder_name = match (&self.saved_view, self.folder) {
            (Some(saved), _) => trf!("la vista «{name}»", name = mask::view(saved.title())),
            (None, None) => tr("todas las carpetas").to_string(),
            (None, Some(id)) => folders
                .iter()
                .find(|(fid, _)| *fid == id)
                .map(|(_, path)| mask::names(path).into_owned())
                .unwrap_or_else(|| tr("(carpeta eliminada)").into()),
        };
        // El estado se coge una vez por fotograma y se suelta al acabar de
        // pintar: mientras tanto, lo que llegue espera.
        let state = self.run.as_ref().map(|run| run.state());
        let view = &mut self.view;
        let folder = &mut self.folder;
        let saved_view = &mut self.saved_view;
        let restart_needed =
            self.run.is_some() && self.started_connections != settings.max_connections;
        let checks_pending = self.run.is_some() && self.applied_checks != settings.checks;
        // La primera vez, tan ancha como pida la tabla con las comprobaciones
        // (si cabe en la pantalla; si no, la tabla se desplaza a lo ancho).
        let screen = ctx.content_rect().width();
        let names = settings.checks.iter().filter(|c| c.enabled);
        let wide = (width_for(names.map(|c| c.name.as_str())) + 40.0)
            .clamp(1040.0, (screen - 20.0).max(1040.0));
        let shown = egui::Window::new(tr("📊 Panel de estado"))
            .id(egui::Id::unique("dashboard_window"))
            .open(&mut open)
            .collapsible(true)
            .resizable(true)
            .default_pos([(screen - wide - 10.0).clamp(10.0, 210.0), 56.0])
            .default_size([wide, 500.0])
            .min_size([980.0, 260.0])
            .show(ctx, |ui| {
                let filter_id = ui.scope_id().with("filter");
                ui.horizontal(|ui| {
                    ui.label(tr("Equipos de"));
                    egui::ComboBox::from_id_salt("dashboard_folder")
                        .selected_text(folder_name)
                        .width(180.0)
                        .show_ui(ui, |ui| {
                            // Elegir una carpeta deja la vista.
                            let mut picked = saved_view.is_none().then_some(*folder);
                            ui.selectable_value(&mut picked, Some(None), tr("todas las carpetas"));
                            for (id, path) in &folders {
                                let path = mask::names(path).into_owned();
                                ui.selectable_value(&mut picked, Some(Some(*id)), path);
                            }
                            if let Some(chosen) = picked
                                && (saved_view.is_some() || chosen != *folder)
                            {
                                *folder = chosen;
                                *saved_view = None;
                                request = DashboardRequest::Start;
                            }
                        });
                    // Lo que pide su pista, si queda sitio para lo de la
                    // derecha.
                    let wide = (ui.available_width() - 520.0).clamp(190.0, 222.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut view.filter)
                            .id(filter_id)
                            .hint_text(tr("🔍 Equipo, estado o #etiqueta…"))
                            .desired_width(wide),
                    );
                    ui.checkbox(&mut view.only_problems, tr("Solo con problemas"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("🔄")
                            .on_hover_text(tr(
                                "Recargar: vuelve a leer los equipos de la carpeta y abre \
                                 las conexiones de nuevo",
                            ))
                            .clicked()
                        {
                            request = DashboardRequest::Start;
                        }
                        ui.toggle_value(&mut view.show_settings, tr("⚙ Refresco y alertas"))
                            .on_hover_text(tr(
                                "Cada cuánto se actualiza y cuándo salta una alerta",
                            ));
                        let label = match settings.checks.len() {
                            0 => tr("☑ Comprobaciones").to_string(),
                            n => trf!("☑ Comprobaciones ({n})", n),
                        };
                        ui.toggle_value(&mut view.show_checks, label)
                            .on_hover_text(tr(
                                "Órdenes propias que se ejecutan cada cierto tiempo en los \
                                 equipos y dicen si algo está bien o mal",
                            ));
                    });
                });
                if let Some(state) = &state {
                    completions_ui(ui, filter_id, &mut view.filter, || {
                        let tags = state.hosts.iter().flat_map(|host| &host.tags);
                        tags::distinct(tags.map(String::as_str))
                    });
                }
                if checks_pending {
                    ui.colored_label(
                        warn_color(),
                        tr(
                            "Las comprobaciones han cambiado desde fuera de este panel (por la \
                            sincronización): las nuevas no se ejecutarán hasta recargar (🔄)",
                        ),
                    );
                }
                if view.show_settings {
                    ui.separator();
                    settings_ui(ui, settings, restart_needed);
                }
                ui.separator();
                // (Aunque no haya tabla, la ventana conserva su tamaño.)
                let Some(state) = &state else {
                    ui.weak(tr("Abriendo las conexiones…"));
                    ui.allocate_space(ui.available_size());
                    return;
                };
                if state.hosts.is_empty() {
                    ui.weak(if saved_view.is_some() {
                        tr("Ningún equipo SSH cumple esta vista.")
                    } else {
                        tr("No hay equipos SSH en esta carpeta.")
                    });
                    ui.allocate_space(ui.available_size());
                    return;
                }
                // Abajo, el historial; la tabla se queda con el resto.
                egui::Panel::bottom("dashboard_history")
                    .resizable(false)
                    .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, 4)))
                    .show(ui, |ui| {
                        clear_history = history(ui, state, &mut view.show_history);
                    });
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    if let Some(wanted) = table(ui, state, view, settings) {
                        request = wanted;
                    }
                });
            });
        drop(state);
        if view.show_checks {
            checks_window(
                ctx,
                &mut view.show_checks,
                settings,
                &folders,
                *folder,
                &mut view.editor,
            );
        }
        if let Some(run) = &self.run {
            // Plegada (o cerrada), los datos nuevos no hacen repintar.
            run.set_watched(shown.is_some_and(|window| window.inner.is_some()));
            if clear_history {
                run.clear_history();
            }
        }
        (open, *settings != before, request)
    }
}

/// Resumen de un vistazo: cuántos equipos están en línea y cuántos tienen
/// alguna alerta. Para una fila que se rellena de derecha a izquierda: se
/// añade al revés de como se lee.
fn summary(ui: &mut egui::Ui, state: &State) {
    let total = state.hosts.len();
    let online = state.online();
    let alerting = state.alerting();
    let failing = state.failing_checks();
    if failing > 0 {
        ui.colored_label(
            error_color(),
            match failing {
                1 => tr("1 comprobación en fallo").to_string(),
                n => trf!("{n} comprobaciones en fallo", n),
            },
        );
        ui.weak("·");
    }
    if alerting > 0 {
        ui.colored_label(
            error_color(),
            match alerting {
                1 => tr("1 equipo con alertas").to_string(),
                n => trf!("{n} equipos con alertas", n),
            },
        );
        ui.weak("·");
    }
    let color = if online == total {
        ok_color()
    } else {
        warn_color()
    };
    ui.colored_label(color, trf!("{online} de {total} en línea", online, total));
}

/// Casilla con su valor para un umbral que, a cero, no se vigila.
fn threshold_ui(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    default: f32,
    widget: impl FnOnce(&mut f32) -> Number<'_, f32>,
) {
    let mut on = *value > 0.0;
    if ui.checkbox(&mut on, label).changed() {
        *value = if on { default } else { 0.0 };
    }
    if on {
        ui.add(widget(value));
    } else {
        ui.weak(tr("no se vigila"));
    }
    ui.end_row();
}

fn settings_ui(ui: &mut egui::Ui, settings: &mut DashboardSettings, restart_needed: bool) {
    let defaults = Thresholds::default();
    let mut reset = false;
    ui.horizontal_top(|ui| {
        egui::Grid::new("dashboard_settings")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label(tr("Actualizar cada"));
                ui.add(
                    Number::new(&mut settings.interval)
                        .range(DashboardSettings::MIN_INTERVAL..=DashboardSettings::MAX_INTERVAL)
                        .suffix(" s"),
                );
                ui.end_row();
                ui.label(tr("Conexiones a la vez, como mucho"))
                    .on_hover_text(tr(
                        "Cada equipo mantiene su conexión abierta entre refrescos. Si la \
                         carpeta tiene más equipos que este tope, se van turnando: cada uno \
                         conecta, da sus datos y cede el sitio al siguiente",
                    ));
                ui.horizontal(|ui| {
                    ui.add(
                        Number::new(&mut settings.max_connections)
                            .range(1..=DashboardSettings::MAX_CONNECTIONS),
                    );
                    if restart_needed {
                        ui.colored_label(warn_color(), tr("se aplica al recargar (🔄)"));
                    }
                });
                ui.end_row();
                ui.label(tr("Minigráfica"));
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("dashboard_trend")
                        .selected_text(tr(settings.trend.label()))
                        .width(110.0)
                        .show_ui(ui, |ui| {
                            for metric in TrendMetric::ALL {
                                ui.selectable_value(
                                    &mut settings.trend,
                                    metric,
                                    tr(metric.label()),
                                );
                            }
                        });
                    ui.label(tr("de los últimos"));
                    ui.add(
                        Number::new(&mut settings.trend_minutes)
                            .range(1..=DashboardSettings::MAX_TREND_MINUTES)
                            .suffix(" min"),
                    );
                });
                ui.end_row();
                ui.label(tr("Avisos"));
                ui.checkbox(
                    &mut settings.notify,
                    tr("Avisar en la aplicación al saltar o resolverse una alerta"),
                );
                ui.end_row();
                ui.label(tr("Segundo plano"));
                ui.checkbox(
                    &mut settings.background,
                    tr("Seguir vigilando con la ventana cerrada"),
                )
                .on_hover_text(tr(BACKGROUND_HELP));
                ui.end_row();
            });
        ui.add_space(24.0);
        let limits = &mut settings.thresholds;
        egui::Grid::new("dashboard_thresholds")
            .num_columns(2)
            .show(ui, |ui| {
                threshold_ui(
                    ui,
                    tr("CPU por encima del"),
                    &mut limits.cpu,
                    defaults.cpu,
                    |v| {
                        Number::new(v)
                            .range(1.0..=100.0)
                            .max_decimals(0)
                            .suffix(tr(" %"))
                    },
                );
                threshold_ui(
                    ui,
                    tr("Carga por núcleo por encima de"),
                    &mut limits.load,
                    defaults.load,
                    |v| {
                        // Con la coma (o el punto) decimal del idioma en uso.
                        Number::new(v)
                            .range(0.1..=100.0)
                            .speed(0.1)
                            .formatter(|n, _| decimal(n as f32, 1))
                            .parser(|text| text.trim().replace(',', ".").parse().ok())
                    },
                );
                ui.label(tr("     …sostenidas durante")).on_hover_text(tr(
                    "La CPU y la carga tienen que seguir altas todas estas muestras \
                         seguidas para que salte la alerta, y otras tantas bajas para darla \
                         por resuelta",
                ));
                ui.add(
                    Number::new(&mut limits.sustained)
                        .range(1..=20)
                        .suffix(tr(" muestras seguidas")),
                );
                ui.end_row();
                threshold_ui(
                    ui,
                    tr("Memoria por encima del"),
                    &mut limits.memory,
                    defaults.memory,
                    |v| {
                        Number::new(v)
                            .range(1.0..=100.0)
                            .max_decimals(0)
                            .suffix(tr(" %"))
                    },
                );
                threshold_ui(
                    ui,
                    tr("Disco más lleno por encima del"),
                    &mut limits.disk,
                    defaults.disk,
                    |v| {
                        Number::new(v)
                            .range(1.0..=100.0)
                            .max_decimals(0)
                            .suffix(tr(" %"))
                    },
                );
                ui.checkbox(
                    &mut limits.unreachable,
                    tr("Equipo inalcanzable o sin acceso"),
                )
                .on_hover_text(tr(
                    "Cuando falla el intento de conectar o de volver a conectar, y cuando \
                         se llega al equipo pero no se puede entrar (falta una credencial, el \
                         servidor la rechaza o ha cambiado su clave)",
                ));
                reset = ui.button(tr("Restablecer")).clicked();
                ui.end_row();
            });
    });
    if reset {
        // (Las comprobaciones no son umbrales: se quedan como están.)
        *settings = DashboardSettings {
            checks: std::mem::take(&mut settings.checks),
            background: settings.background,
            ..Default::default()
        };
    }
}

/// Qué hace «Seguir vigilando con la ventana cerrada», y qué no.
const BACKGROUND_HELP: &str = mark!(
    "Al cerrar la ventana, el panel sigue conectado a los equipos, ejecutando las \
     comprobaciones y avisando, mientras GodRemote siga abierto: un indicador en la barra de \
     estado lo recuerda y vuelve a abrir la ventana. Con GodRemote cerrado no se vigila nada"
);

/// Nombre de la carpeta de una comprobación, como se enseña.
fn folder_label(folders: &[(Uuid, String)], folder: Option<Uuid>) -> String {
    match folder {
        None => tr("todas las carpetas").to_string(),
        Some(id) => folders
            .iter()
            .find(|(fid, _)| *fid == id)
            .map(|(_, path)| mask::names(path).into_owned())
            .unwrap_or_else(|| tr("(carpeta eliminada)").into()),
    }
}

/// Ventana en la que se definen las comprobaciones. `panel_folder` es la
/// carpeta del panel: para ella se crean las nuevas.
fn checks_window(
    ctx: &egui::Context,
    open: &mut bool,
    settings: &mut DashboardSettings,
    folders: &[(Uuid, String)],
    panel_folder: Option<Uuid>,
    editor: &mut ChecksEditor,
) {
    let mut keep_open = *open;
    egui::Window::new(tr("Comprobaciones programadas"))
        .id(egui::Id::unique("dashboard_checks_window"))
        .open(&mut keep_open)
        .collapsible(false)
        .resizable(false)
        .default_pos([300.0, 110.0])
        .show(ctx, |ui| {
            ui.set_width(800.0);
            ui.weak(tr(
                "Órdenes propias que el panel ejecuta cada cierto tiempo en los equipos SSH de \
                 una carpeta y de sus subcarpetas, por la conexión que ya tiene con cada uno, \
                 para saber si algo está bien o mal. Cada una es una columna de la tabla.",
            ));
            ui.separator();
            ui.allocate_ui_with_layout(
                egui::vec2(800.0, 340.0),
                egui::Layout::left_to_right(egui::Align::TOP),
                |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(240.0);
                        checks_list(ui, settings, folders, panel_folder, editor);
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_width(540.0);
                        check_form(ui, settings, folders, editor);
                    });
                },
            );
            ui.separator();
            ui.checkbox(
                &mut settings.background,
                tr("Seguir vigilando con la ventana cerrada"),
            );
            ui.weak(tr(
                "Las comprobaciones se ejecutan mientras el panel de la carpeta esté abierto. \
                 Con esta opción, al cerrar su ventana sigue trabajando en segundo plano \
                 mientras GodRemote siga abierto (un indicador en la barra de estado lo dice y \
                 vuelve a abrirla). Con GodRemote cerrado no se vigila nada.",
            ));
        });
    *open = keep_open;
}

/// La lista de comprobaciones, y los botones para añadir.
fn checks_list(
    ui: &mut egui::Ui,
    settings: &DashboardSettings,
    folders: &[(Uuid, String)],
    panel_folder: Option<Uuid>,
    editor: &mut ChecksEditor,
) {
    ui.strong(trf!("Comprobaciones ({n})", n = settings.checks.len()));
    let chosen = editor.draft.as_ref().map(|draft| draft.id);
    let mut choose = None;
    egui::ScrollArea::vertical()
        .id_salt("dashboard_checks_list")
        .max_height(272.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if settings.checks.is_empty() && editor.draft.is_none() {
                ui.weak(tr("Aún no hay ninguna. Crea una o parte de un ejemplo."));
            }
            for check in &settings.checks {
                let selected = chosen == Some(check.id);
                let folder = folder_label(folders, check.folder);
                let name = RichText::new(mask::names(&check.name));
                let name = if check.enabled { name } else { name.weak() };
                let label = ui
                    .add(egui::Button::selectable(selected, name).truncate())
                    .on_hover_text(format!(
                        "{}\n{}",
                        mask::foreign(&check.command),
                        mask::names(&check.condition_label())
                    ));
                if label.clicked() && !selected {
                    choose = Some(check.clone());
                }
                let place = if check.enabled {
                    folder
                } else {
                    trf!("{carpeta} · desactivada", carpeta = folder)
                };
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    ui.add(egui::Label::new(RichText::new(place).weak().small()).truncate());
                });
            }
            // La nueva, mientras no se guarde.
            if let Some(draft) = &editor.draft
                && !settings.checks.iter().any(|check| check.id == draft.id)
            {
                let name = match draft.name.trim() {
                    "" => tr("(nueva)").into(),
                    name => mask::names(name),
                };
                let _ = ui.add(
                    egui::Button::selectable(true, trf!("{nombre} · sin guardar", nombre = name))
                        .truncate(),
                );
            }
        });
    if let Some(check) = choose {
        editor.draft = Some(check);
        editor.confirm_delete = false;
    }
    let room = settings.checks.len() < checks::MAX_CHECKS;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(room, egui::Button::new(tr("➕ Nueva")))
            .clicked()
        {
            editor.draft = Some(Check::new(panel_folder));
            editor.confirm_delete = false;
        }
        ui.add_enabled_ui(room, |ui| {
            ui.menu_button(tr("Ejemplos"), |ui| {
                for (label, check) in checks::examples(panel_folder) {
                    if ui.button(tr(label)).clicked() {
                        editor.draft = Some(check);
                        editor.confirm_delete = false;
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text(tr(
                "Rellena una comprobación de ejemplo, para retocarla y guardarla",
            ));
        });
    });
}

/// La ficha de la comprobación elegida. Lo que se cambia aquí no tiene
/// efecto (ni se ejecuta en ningún equipo) hasta pulsar «Guardar».
fn check_form(
    ui: &mut egui::Ui,
    settings: &mut DashboardSettings,
    folders: &[(Uuid, String)],
    editor: &mut ChecksEditor,
) {
    let Some(draft) = &mut editor.draft else {
        ui.weak(tr(
            "Elige una comprobación de la lista, crea una nueva o parte de un ejemplo.",
        ));
        return;
    };
    let saved = settings
        .checks
        .iter()
        .position(|check| check.id == draft.id);
    egui::Grid::new("dashboard_check_form")
        .num_columns(2)
        .spacing([10.0, 6.0])
        .show(ui, |ui| {
            ui.label(tr("Nombre"));
            masked_field(ui, &mut draft.name, mask::names, |field| {
                field
                    .desired_width(260.0)
                    .char_limit(checks::MAX_NAME)
                    .hint_text(tr("el título de su columna"))
            });
            ui.end_row();
            ui.label(tr("Equipos de"));
            egui::ComboBox::from_id_salt("dashboard_check_folder")
                .selected_text(folder_label(folders, draft.folder))
                .width(260.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut draft.folder, None, tr("todas las carpetas"));
                    for (id, path) in folders {
                        ui.selectable_value(&mut draft.folder, Some(*id), mask::names(path));
                    }
                });
            ui.end_row();
            ui.label(tr("Orden"));
            masked_text(ui, &mut draft.command, mask::foreign, |field| {
                field
                    .font(egui::TextStyle::Monospace)
                    .desired_rows(3)
                    .desired_width(410.0)
                    .hint_text("systemctl is-active nginx")
            });
            ui.end_row();
            ui.label(tr("Cada"));
            ui.horizontal(|ui| {
                ui.add(
                    Number::new(&mut draft.every)
                        .range(checks::MIN_EVERY..=checks::MAX_EVERY)
                        .suffix(" s"),
                );
                ui.weak(format!("({})", checks::every_label(u64::from(draft.every))));
                ui.add_space(12.0);
                ui.label(tr("Tiempo máximo"));
                ui.add(
                    Number::new(&mut draft.timeout)
                        .range(1..=checks::MAX_TIMEOUT)
                        .suffix(" s"),
                )
                .on_hover_text(tr(
                    "Si la orden no ha terminado en este tiempo, se da por fallida y se para",
                ));
            });
            ui.end_row();
            ui.label(tr("Se da por buena si"));
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("dashboard_check_pass")
                    .selected_text(tr(draft.pass.label()))
                    .width(290.0)
                    .show_ui(ui, |ui| {
                        for pass in Pass::ALL {
                            ui.selectable_value(&mut draft.pass, pass, tr(pass.label()));
                        }
                    });
                if draft.pass.needs_text() {
                    ui.add(
                        egui::TextEdit::singleline(&mut draft.text)
                            .desired_width(110.0)
                            .char_limit(checks::MAX_TEXT),
                    )
                    .on_hover_text(tr(
                        "Se busca tal cual, con sus mayúsculas, en lo que escriba la orden",
                    ));
                } else if draft.pass.needs_value() {
                    ui.add(Number::new(&mut draft.value).speed(1.0))
                        .on_hover_text(tr(
                            "Se compara con el primer número suelto de la salida (con punto o \
                             coma decimal)",
                        ));
                }
            });
            ui.end_row();
            ui.label(tr("Avisar tras"));
            ui.horizontal(|ui| {
                ui.add(Number::new(&mut draft.failures).range(1..=checks::MAX_FAILURES));
                ui.label(tr("fallos seguidos")).on_hover_text(tr(
                    "Un solo fallo puede ser un tropiezo: se ve en la tabla, pero no se \
                         avisa hasta que se repite. Tras un fallo la comprobación se repite \
                         antes (al minuto, como mucho) para confirmarlo",
                ));
                ui.add_space(12.0);
                ui.checkbox(&mut draft.enabled, tr("Activa"));
            });
            ui.end_row();
        });
    ui.add_space(4.0);
    ui.weak(tr(
        "Se ejecuta sola en cada equipo, sin terminal, como «ssh equipo 'orden'»: tiene que \
         terminar por sí misma y no preguntar nada. Lo que escriba se enseña como texto, \
         recortado.",
    ));
    ui.add_space(4.0);
    let dirty = saved.is_none_or(|at| settings.checks[at] != *draft);
    let problem = draft.problem();
    let (mut save, mut discard, mut delete) = (false, false, false);
    ui.horizontal(|ui| {
        save = ui
            .add_enabled(dirty && problem.is_none(), egui::Button::new(tr("Guardar")))
            .on_hover_text(tr(
                "Hasta que no se guarda, la comprobación no se ejecuta en ningún equipo",
            ))
            .clicked();
        if ui
            .add_enabled(dirty, egui::Button::new(tr("Descartar")))
            .clicked()
        {
            discard = true;
        }
        if editor.confirm_delete {
            ui.colored_label(warn_color(), tr("¿Eliminarla?"));
            delete = ui.button(tr("Sí, eliminar")).clicked();
            if ui.button(tr("No")).clicked() {
                editor.confirm_delete = false;
            }
        } else if saved.is_some() && ui.button(tr("🗑 Eliminar")).clicked() {
            editor.confirm_delete = true;
        }
        if let Some(problem) = problem {
            ui.colored_label(warn_color(), tr(problem));
        } else if dirty {
            ui.weak(tr("cambios sin guardar"));
        }
    });
    if save {
        let mut check = draft.clone();
        check.sanitize();
        match saved {
            Some(at) => settings.checks[at] = check.clone(),
            None => settings.checks.push(check.clone()),
        }
        editor.draft = Some(check);
        editor.confirm_delete = false;
    } else if discard {
        editor.draft = saved.map(|at| settings.checks[at].clone());
        editor.confirm_delete = false;
    } else if delete {
        if let Some(at) = saved {
            settings.checks.remove(at);
        }
        editor.draft = None;
        editor.confirm_delete = false;
    }
}

/// Columnas de la tabla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    Name,
    State,
    Latency,
    Cpu,
    Load,
    Memory,
    Disk,
    Uptime,
    Trend,
    Updated,
    /// Una comprobación (su posición en la lista del panel).
    Check(usize),
}

impl Cell {
    /// Columnas, con su título (sin traducir: también las identifica) y su
    /// ancho (0 = lo que sobre).
    const ALL: [(Cell, &'static str, f32); 10] = [
        (Cell::Name, mark!("Equipo"), 0.0),
        (Cell::State, mark!("Estado"), 124.0),
        (Cell::Latency, mark!("Latencia"), 66.0),
        (Cell::Cpu, mark!("CPU"), 82.0),
        (Cell::Load, mark!("Carga"), 54.0),
        (Cell::Memory, mark!("Memoria"), 82.0),
        (Cell::Disk, mark!("Disco más lleno"), 136.0),
        (Cell::Uptime, mark!("Encendido"), 78.0),
        (Cell::Trend, mark!("Tendencia"), 116.0),
        (Cell::Updated, mark!("Actualizado"), 86.0),
    ];

    /// Por qué se ordena al pulsar su título.
    fn sorts_by(self, checks: &[CheckSpec]) -> Option<Column> {
        Some(match self {
            Cell::Check(index) => Column::Check(checks.get(index)?.id),
            Cell::Name => Column::Name,
            Cell::State => Column::State,
            Cell::Latency => Column::Latency,
            Cell::Cpu => Column::Cpu,
            Cell::Load => Column::Load,
            Cell::Memory => Column::Memory,
            Cell::Disk => Column::Disk,
            Cell::Uptime => Column::Uptime,
            Cell::Updated => Column::Updated,
            Cell::Trend => return None,
        })
    }
}

/// Una columna ya colocada.
#[derive(Debug, Clone, PartialEq)]
struct Placed {
    cell: Cell,
    /// Su título, ya traducido (el de una comprobación es su nombre).
    title: String,
    x0: f32,
    x1: f32,
}

/// Lo menos que mide la columna del nombre.
const NAME_MIN: f32 = 130.0;

/// Ancho de la columna de una comprobación: lo que pida su nombre, como se
/// enseña, sin pasarse (uno largo se corta con «…»; entero, al pasar el
/// ratón).
fn check_width(name: &str) -> f32 {
    (mask::names(name).chars().count() as f32 * 7.0 + 22.0).clamp(44.0, 96.0)
}

/// Lo que necesita la tabla, a lo ancho, con comprobaciones de esos nombres.
fn width_for<'a>(names: impl Iterator<Item = &'a str>) -> f32 {
    let fixed: f32 = Cell::ALL.iter().map(|(_, _, w)| w).sum();
    fixed + NAME_MIN + names.map(check_width).sum::<f32>()
}

/// Lo que necesita la tabla, a lo ancho, con estas comprobaciones.
fn needed_width(checks: &[CheckSpec]) -> f32 {
    width_for(checks.iter().map(|c| c.name.as_str()))
}

/// Reparte el ancho entre las columnas: la del nombre se queda lo que
/// sobre. Las comprobaciones van a continuación del estado.
fn layout(left: f32, width: f32, checks: &[CheckSpec]) -> Vec<Placed> {
    let name = (width - needed_width(checks) + NAME_MIN).max(NAME_MIN);
    let mut x = left;
    let mut columns = vec![];
    let mut place = |cell, title: String, w: f32| {
        columns.push(Placed {
            cell,
            title,
            x0: x,
            x1: x + w,
        });
        x += w;
    };
    for (cell, title, w) in Cell::ALL {
        place(cell, tr(title).to_string(), if w == 0.0 { name } else { w });
        if cell == Cell::State {
            for (index, check) in checks.iter().enumerate() {
                place(
                    Cell::Check(index),
                    mask::names(&check.name).into_owned(),
                    check_width(&check.name),
                );
            }
        }
    }
    columns
}

/// Con la coma (o el punto) decimal del idioma en uso.
fn decimal(value: f32, places: usize) -> String {
    crate::i18n::decimal(f64::from(value), places)
}

fn percent_text(value: Option<f32>) -> String {
    value.map(percent).unwrap_or_default()
}

fn latency_text(latency: Option<Duration>) -> String {
    match latency {
        None => String::new(),
        Some(l) if l < Duration::from_millis(1) => "<1 ms".to_string(),
        Some(l) if l < Duration::from_secs(1) => format!("{} ms", l.as_millis()),
        Some(l) => format!("{} s", decimal(l.as_secs_f32(), 1)),
    }
}

/// Texto de una celda. Vacío si el equipo no da ese dato.
fn cell_text(host: &HostRow, cell: Cell) -> String {
    let stats = host.stats.as_ref();
    match cell {
        // (Con el modo presentación, tapado: véase `crate::mask`.)
        Cell::Name => mask::names(&host.name).into_owned(),
        Cell::State => tr(host.state_label()).to_string(),
        Cell::Latency => latency_text(host.latency),
        Cell::Cpu => percent_text(stats.and_then(|s| s.cpu)),
        Cell::Load => stats
            .and_then(|s| s.load)
            .map(|l| decimal(l[0], 2))
            .unwrap_or_default(),
        Cell::Memory => percent_text(stats.and_then(memory_percent)),
        Cell::Disk => stats
            .and_then(fullest_disk)
            .map(|d| {
                let mount = brief(&d.mount, 60);
                format!("{} {}", percent(d.used_percent()), mask::names(&mount))
            })
            .unwrap_or_default(),
        Cell::Uptime => stats
            .and_then(|s| s.uptime_secs)
            .map(format_uptime)
            .unwrap_or_default(),
        Cell::Updated => host
            .updated
            .map(|at| at.format("%H:%M:%S").to_string())
            .unwrap_or_default(),
        // (La gráfica y las comprobaciones se dibujan.)
        Cell::Trend | Cell::Check(_) => String::new(),
    }
}

/// Color del punto y del texto de estado.
fn state_color(host: &HostRow, weak: Color32) -> Color32 {
    match &host.link {
        Link::Online if host.probe_error.is_some() => warn_color(),
        Link::Online => ok_color(),
        Link::Connecting(_) => warn_color(),
        Link::Waiting => weak,
        Link::Down(_) => error_color(),
        Link::NeedsCredential | Link::Rejected(_) => warn_color(),
    }
}

/// Todo lo que se sabe del equipo, para cuando se deja el ratón encima (o
/// para copiarlo: sin tapar, véase `crate::mask`).
fn details(host: &HostRow) -> String {
    let mut lines = vec![host.target.clone()];
    match &host.link {
        Link::Waiting => lines.push(tr("A la espera de turno para conectar").into()),
        Link::Connecting(step) => lines.push(step.clone()),
        Link::Online => {}
        Link::Down(error) => {
            lines.push(trf!("Sin conexión: {error}", error));
            match (&host.step, host.retry_at) {
                (Some(step), _) => lines.push(trf!("Reintentando: {step}", step)),
                (None, Some(at)) => lines.push(trf!(
                    "Intentos fallidos: {n} · próximo intento a las {hora}",
                    n = host.failures,
                    hora = at.format("%H:%M:%S")
                )),
                (None, None) => {}
            }
        }
        Link::NeedsCredential => lines.push(
            tr(
                "Falta una contraseña o passphrase que no está en el baúl. Botón derecho ➡ \
                 Reintentar para escribirla",
            )
            .into(),
        ),
        Link::Rejected(error) => lines.push(trf!(
            "No se reintenta sola: {error}. Botón derecho ➡ Reintentar",
            error
        )),
    }
    if let Some(error) = &host.probe_error {
        lines.push(trf!("Conectado, pero sin datos: {error}", error));
    }
    if let Some(stats) = &host.stats {
        if host.link != Link::Online {
            lines.push(tr("Últimos datos conocidos:").into());
        }
        if let Some(load) = stats.load {
            let [a, b, c] = load.map(|value| decimal(value, 2));
            lines.push(match stats.cores {
                Some(cores) => trf!("Carga: {a} {b} {c} · {cores} núcleo(s)", a, b, c, cores),
                None => trf!("Carga: {a} {b} {c}", a, b, c),
            });
        }
        if let Some((used, total)) = stats.memory {
            lines.push(trf!(
                "Memoria: {usada} de {total}",
                usada = format_kb(used),
                total = format_kb(total)
            ));
        }
        for disk in stats.disks.iter().filter(|d| is_real_disk(d)).take(12) {
            lines.push(trf!(
                "Disco {disco}: {uso} · quedan {libre}",
                disco = brief(&disk.mount, 60),
                uso = percent(disk.used_percent()),
                libre = format_kb(disk.available)
            ));
        }
    }
    for row in &host.checks {
        lines.push(trf!(
            "Comprobación «{nombre}»: {estado}",
            nombre = row.spec.name,
            estado = check_state(host, row)
        ));
    }
    let alerts: Vec<&str> = host.alerts.active().map(|kind| tr(kind.label())).collect();
    if !alerts.is_empty() {
        lines.push(trf!("Alertas: {lista}", lista = alerts.join(", ")));
    }
    lines.push(tr("Doble clic: abrir su terminal").into());
    lines.join("\n")
}

/// Un momento, para una frase: «las 12:03:10» o, si no es de hoy, con su
/// fecha.
fn when(at: Option<chrono::DateTime<chrono::Local>>) -> String {
    match at {
        None => "?".to_string(),
        Some(at) if at.date_naive() == chrono::Local::now().date_naive() => {
            trf!("las {hora}", hora = at.format("%H:%M:%S"))
        }
        Some(at) => trf!(
            "el {fecha} a las {hora}",
            fecha = at.format("%Y-%m-%d"),
            hora = at.format("%H:%M")
        ),
    }
}

/// Cómo está una comprobación en un equipo, en una frase.
fn check_state(host: &HostRow, row: &CheckRow) -> String {
    match host.check_status(row) {
        CheckStatus::Unknown if !host.reachable() => {
            tr("no se sabe (no hay conexión con el equipo)").to_string()
        }
        CheckStatus::Unknown if row.ran.is_none() => tr("aún no se ha ejecutado").to_string(),
        CheckStatus::Unknown => trf!(
            "no se sabe (no se pudo ejecutar: {motivo})",
            motivo = row.detail
        ),
        CheckStatus::Ok => trf!("bien desde {cuando}", cuando = when(row.since)),
        CheckStatus::Failing if row.alerted => {
            trf!("mal desde {cuando}", cuando = when(row.since))
        }
        CheckStatus::Failing => trf!(
            "ha fallado {n} vez/veces seguidas (se avisa al llegar a {m})",
            n = row.streak,
            m = row.spec.failures
        ),
    }
}

/// Cuándo y cómo se ejecuta una comprobación, para quien deja el ratón
/// sobre su columna.
fn check_summary(spec: &CheckSpec) -> String {
    format!(
        "{}\n{}",
        mask::foreign(&brief(&spec.command, 300)),
        trf!(
            "Cada {cada} · tiempo máximo {maximo} s · buena si {condicion}",
            cada = checks::every_label(spec.every.as_secs()),
            maximo = spec.timeout.as_secs().max(1),
            condicion = mask::names(&spec.condition.label())
        )
    )
}

/// Lo que se enseña, como mucho, de la última salida de una comprobación
/// al dejar el ratón encima.
fn output_excerpt(output: &str) -> String {
    let mut lines: Vec<String> = output.lines().take(12).map(|l| brief(l, 160)).collect();
    if output.lines().count() > lines.len() {
        lines.push("…".to_string());
    }
    lines.join("\n")
}

/// Todo lo que se sabe de una comprobación en un equipo.
fn check_tooltip(ui: &mut egui::Ui, host: &HostRow, row: &CheckRow) {
    ui.set_max_width(460.0);
    let state = format!("{}: {}", row.spec.name, check_state(host, row));
    ui.label(RichText::new(mask::foreign(&state)).strong());
    if let Some(ran) = row.ran {
        ui.label(trf!(
            "Última ejecución: {hora} · {detalle}",
            hora = ran.format("%H:%M:%S"),
            detalle = mask::foreign(&row.detail)
        ));
    }
    // (Texto que escribió el servidor: se enseña tal cual, sin más.)
    let output = output_excerpt(&row.output);
    if !output.is_empty() {
        ui.weak(tr("Última salida:"));
        ui.label(RichText::new(output).monospace());
    }
    ui.weak(check_summary(&row.spec));
}

/// Dibuja el estado de una comprobación: una marca si va bien, un aspa si
/// falla (ámbar mientras es un tropiezo, roja cuando ya se ha avisado) y un
/// interrogante si no se sabe.
fn paint_check(
    painter: &egui::Painter,
    center: Pos2,
    status: CheckStatus,
    alerted: bool,
    weak: Color32,
    font: &FontId,
) {
    match status {
        CheckStatus::Ok => {
            painter.line(
                vec![
                    center + egui::vec2(-5.0, 0.5),
                    center + egui::vec2(-1.5, 4.0),
                    center + egui::vec2(5.5, -4.5),
                ],
                Stroke::new(2.0, ok_color()),
            );
        }
        CheckStatus::Failing => {
            let color = if alerted { error_color() } else { warn_color() };
            let stroke = Stroke::new(2.2, color);
            painter.line_segment(
                [
                    center + egui::vec2(-4.5, -4.5),
                    center + egui::vec2(4.5, 4.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(-4.5, 4.5),
                    center + egui::vec2(4.5, -4.5),
                ],
                stroke,
            );
        }
        CheckStatus::Unknown => {
            painter.text(center, Align2::CENTER_CENTER, "?", font.clone(), weak);
        }
    }
}

/// Tramos de la minigráfica: cada uno es una línea seguida, y entre uno y
/// otro hay un hueco sin datos (el equipo estuvo sin conexión). `top` es el
/// valor que queda arriba del todo.
fn trend_lines<'a>(
    points: impl Iterator<Item = &'a TrendPoint>,
    metric: TrendMetric,
    rect: Rect,
    now: Instant,
    window: Duration,
    max_gap: Duration,
    top: f32,
) -> Vec<Vec<Pos2>> {
    let mut lines: Vec<Vec<Pos2>> = vec![];
    let mut last: Option<Instant> = None;
    for point in points {
        let value = match metric {
            TrendMetric::Cpu => point.cpu,
            TrendMetric::Load => point.load,
        };
        let age = now.saturating_duration_since(point.at);
        let Some(value) = value.filter(|_| age <= window) else {
            continue;
        };
        let x = rect.right() - rect.width() * age.as_secs_f32() / window.as_secs_f32().max(1.0);
        let y = rect.bottom() - rect.height() * (value / top.max(0.001)).clamp(0.0, 1.0);
        let pos = Pos2::new(x, y);
        match (lines.last_mut(), last) {
            (Some(line), Some(before)) if point.at.saturating_duration_since(before) <= max_gap => {
                line.push(pos)
            }
            _ => lines.push(vec![pos]),
        }
        last = Some(point.at);
    }
    lines
}

/// Dibuja la minigráfica de un equipo.
fn sparkline(
    painter: &egui::Painter,
    rect: Rect,
    host: &HostRow,
    settings: &DashboardSettings,
    faint: Color32,
) {
    let limits = &settings.thresholds;
    let cores = host
        .stats
        .as_ref()
        .and_then(|s| s.cores)
        .unwrap_or(1)
        .max(1) as f32;
    let (top, limit, kind) = match settings.trend {
        TrendMetric::Cpu => (100.0, limits.cpu, AlertKind::Cpu),
        TrendMetric::Load => {
            // Arriba, lo mayor de: los núcleos, el umbral y lo que se haya visto.
            let seen = host
                .trend
                .points()
                .filter_map(|p| p.load)
                .fold(0.0, f32::max);
            let limit = limits.load * cores;
            (cores.max(limit).max(seen) * 1.1, limit, AlertKind::Load)
        }
    };
    // Entre dos puntos seguidos no hay más que un intervalo (o un tramo, si
    // las muestras se funden): más que eso es un hueco.
    let window = settings.trend_window();
    let step = window / crate::dashboard::TREND_POINTS;
    let max_gap = Duration::from_secs(u64::from(settings.interval) * 3 + 5).max(step * 3);
    let inner = rect.shrink2(egui::vec2(1.0, 2.0));
    let lines = trend_lines(
        host.trend.points(),
        settings.trend,
        inner,
        Instant::now(),
        window,
        max_gap,
        top,
    );
    // Un equipo que no da ese dato no tiene gráfica: la celda queda vacía.
    if lines.is_empty() {
        return;
    }
    painter.rect_filled(rect, 2.0, faint);
    if limit > 0.0 && limit < top {
        let y = rect.bottom() - rect.height() * limit / top;
        painter.hline(
            rect.x_range(),
            y,
            Stroke::new(1.0, warn_color().gamma_multiply(0.45)),
        );
    }
    let color = if host.alerts.is_active(kind) {
        error_color()
    } else {
        ok_color()
    };
    for line in lines {
        match line[..] {
            [only] => {
                painter.circle_filled(only, 1.5, color);
            }
            _ => {
                painter.line(line, Stroke::new(1.3, color));
            }
        }
    }
}

/// Barrita de uso junto a un porcentaje.
fn gauge(painter: &egui::Painter, rect: Rect, percent: f32, color: Color32, back: Color32) {
    painter.rect_filled(rect, 2.0, back);
    let mut fill = rect;
    fill.set_width(rect.width() * percent.clamp(0.0, 100.0) / 100.0);
    painter.rect_filled(fill, 2.0, color);
}

/// La tabla de equipos. Devuelve lo que se pida desde ella.
fn table(
    ui: &mut egui::Ui,
    state: &State,
    view: &mut View,
    settings: &DashboardSettings,
) -> Option<DashboardRequest> {
    // (14 puntos son de la barra de desplazamiento.)
    let needed = needed_width(&state.checks) + 14.0;
    let width = ui.available_width();
    if needed <= width {
        return table_body(ui, state, view, settings, width);
    }
    // Con muchas comprobaciones no cabe: se desplaza a lo ancho.
    egui::ScrollArea::horizontal()
        .id_salt("dashboard_wide")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(needed);
            table_body(ui, state, view, settings, needed)
        })
        .inner
}

/// El equipo está en la tabla solo gracias a sus notas: por ellas cumple el
/// filtro, o la vista guardada de la que es el panel.
fn by_notes(host: &HostRow, query: &Query, in_view: Option<&Found>) -> bool {
    host.only_in_notes(query) || in_view.is_some_and(|found| found.only_in_notes(host.id))
}

fn table_body(
    ui: &mut egui::Ui,
    state: &State,
    view: &mut View,
    settings: &DashboardSettings,
    width: f32,
) -> Option<DashboardRequest> {
    let mut request = None;
    let font = egui::TextStyle::Body.resolve(ui.style());
    let small = FontId::proportional(font.size - 1.0);
    let row_height = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
    let table_id = ui.scope_id().with("dashboard_table");

    // Cabecera: pulsar un título ordena por esa columna; otra vez, al revés.
    let (header, _) = ui.allocate_exact_size(egui::vec2(width, row_height), Sense::hover());
    let columns = layout(header.left(), width - 14.0, &state.checks);
    for (index, column) in columns.iter().enumerate() {
        let Placed {
            cell,
            title,
            x0,
            x1,
            ..
        } = column;
        let rect = Rect::from_min_max(
            Pos2::new(*x0, header.top()),
            Pos2::new(*x1, header.bottom()),
        );
        let sorts_by = cell.sorts_by(&state.checks);
        let sorted = sorts_by == Some(view.sort);
        let arrow = match (sorted, view.descending) {
            (false, _) => "",
            (true, true) => " ⬇",
            (true, false) => " ⬆",
        };
        let mut color = ui.visuals().strong_text_color();
        if let Some(column) = sorts_by {
            let hint = match cell {
                Cell::Check(at) => format!(
                    "{title}\n{}\n{}",
                    check_summary(&state.checks[*at]),
                    tr("Ordenar por esta columna")
                ),
                _ => tr("Ordenar por esta columna").to_string(),
            };
            let response = ui
                .interact(rect, table_id.with(("title", index)), Sense::click())
                .on_hover_text(hint);
            if response.hovered() {
                ui.painter()
                    .rect_filled(rect, 2.0, ui.visuals().widgets.hovered.weak_bg_fill);
            }
            if response.clicked() {
                if sorted {
                    view.descending = !view.descending;
                } else {
                    view.sort = column;
                    // Los números, de mayor a menor: lo que más preocupa, arriba.
                    view.descending =
                        !matches!(column, Column::Name | Column::State | Column::Check(_));
                }
            }
        } else {
            color = ui.visuals().text_color();
            ui.interact(rect, table_id.with(("title", index)), Sense::hover())
                .on_hover_text(trf!(
                    "{dato} en los últimos {minutos} min. La raya marca el umbral de la alerta",
                    dato = tr(settings.trend.label()),
                    minutos = settings.trend_minutes
                ));
        }
        // El título, cortado con «…» si no cabe, y la flecha del orden.
        let painter = ui.painter().with_clip_rect(rect);
        let arrow = painter.layout_no_wrap(arrow.to_string(), font.clone(), color);
        let mut job = egui::text::LayoutJob::simple_singleline(title.clone(), font.clone(), color);
        job.wrap = egui::text::TextWrapping {
            max_width: (rect.width() - 10.0 - arrow.size().x).max(8.0),
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let galley = painter.layout_job(job);
        let at = Pos2::new(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0);
        let after = at + egui::vec2(galley.size().x, 0.0);
        painter.galley(at, galley, color);
        painter.galley(after, arrow, color);
    }

    // El orden solo se recalcula cuando cambian los datos o lo elegido.
    let key: OrderKey = (
        state.revision,
        view.filter.clone(),
        view.only_problems,
        view.sort,
        view.descending,
    );
    if view.order.as_ref().is_none_or(|(k, _)| *k != key) {
        let rows = state.order(&view.filter, view.only_problems, view.sort, view.descending);
        let query = Query::parse(&view.filter);
        let rows = rows
            .into_iter()
            .map(|row| {
                let host = &state.hosts[row];
                (row, by_notes(host, &query, view.in_view.as_ref()))
            })
            .collect();
        view.order = Some((key, rows));
    }
    let rows: &[(usize, bool)] = view.order.as_ref().map(|(_, r)| &r[..]).unwrap_or(&[]);
    if rows.is_empty() {
        ui.add_space(6.0);
        ui.weak(tr("Ningún equipo coincide con el filtro."));
        return request;
    }

    let now = Instant::now();
    let limits = &settings.thresholds;
    let selected = &mut view.selected;
    egui::ScrollArea::vertical()
        .id_salt("dashboard_rows")
        .auto_shrink([false, false])
        .show_rows(ui, row_height, rows.len(), |ui, range| {
            let weak = ui.visuals().weak_text_color();
            let normal = ui.visuals().text_color();
            let back = ui.visuals().widgets.inactive.bg_fill;
            let faint = ui.visuals().faint_bg_color;
            for (index, in_notes) in &rows[range] {
                let host = &state.hosts[*index];
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(width, row_height), Sense::hover());
                let response = ui.interact(rect, table_id.with(host.id), Sense::click());
                // Fondo: la fila con alertas se ve de lejos.
                let alert = if host.alerts.is_active(AlertKind::Unreachable) {
                    Some(error_color())
                } else if host.alerts.any() {
                    Some(warn_color())
                } else {
                    None
                };
                let painter = ui.painter();
                match alert {
                    Some(color) => {
                        let strength = if response.hovered() { 0.26 } else { 0.16 };
                        painter.rect_filled(rect, 3.0, color.gamma_multiply(strength));
                    }
                    None if response.hovered() => {
                        painter.rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
                    }
                    None => {}
                }
                if *selected == Some(host.id) {
                    painter.rect_stroke(
                        rect.shrink(0.5),
                        3.0,
                        Stroke::new(1.0, ui.visuals().selection.bg_fill),
                        egui::StrokeKind::Inside,
                    );
                }
                // Los datos viejos (sin conexión, o sin muestras hace rato)
                // se ven apagados.
                let stale = host.is_stale(now, settings.interval);
                let data_color = if stale { weak } else { normal };
                let stats = host.stats.as_ref();
                for Placed { cell, x0, x1, .. } in &columns {
                    let cell_rect = Rect::from_min_max(
                        Pos2::new(*x0 + 6.0, rect.top()),
                        Pos2::new(*x1 - 4.0, rect.bottom()),
                    );
                    let clipped = painter.with_clip_rect(cell_rect);
                    let text_at = Pos2::new(cell_rect.left(), rect.center().y);
                    let text = cell_text(host, *cell);
                    let alerting = |kind| {
                        if host.alerts.is_active(kind) {
                            error_color()
                        } else {
                            data_color
                        }
                    };
                    match cell {
                        Cell::Name => {
                            let color = if host.has_problem() {
                                ui.visuals().strong_text_color()
                            } else {
                                normal
                            };
                            let name = clipped.layout_no_wrap(text, font.clone(), color);
                            let mut room = cell_rect;
                            if *in_notes {
                                // Se dice detrás del nombre y, si no cabe, a
                                // costa de él.
                                let mark = notes_view::found_by_notes(true).to_string();
                                let mark = clipped.layout_no_wrap(mark, small.clone(), weak);
                                let last = cell_rect.right() - mark.size().x;
                                let left = (cell_rect.left() + name.size().x + 8.0).min(last);
                                let top = rect.center().y - mark.size().y / 2.0;
                                clipped.galley(Pos2::new(left, top), mark, weak);
                                room.max.x = left - 4.0;
                            }
                            let top = rect.center().y - name.size().y / 2.0;
                            let at = Pos2::new(cell_rect.left(), top);
                            painter.with_clip_rect(room).galley(at, name, color);
                        }
                        Cell::State => {
                            let color = state_color(host, weak);
                            clipped.circle_filled(
                                Pos2::new(cell_rect.left() + 4.0, rect.center().y),
                                4.0,
                                color,
                            );
                            let color = if host.link == Link::Online && host.probe_error.is_none() {
                                normal
                            } else {
                                color
                            };
                            clipped.text(
                                text_at + egui::vec2(13.0, 0.0),
                                Align2::LEFT_CENTER,
                                text,
                                font.clone(),
                                color,
                            );
                        }
                        Cell::Cpu | Cell::Memory => {
                            let (percent, kind, limit) = if *cell == Cell::Cpu {
                                (stats.and_then(|s| s.cpu), AlertKind::Cpu, limits.cpu)
                            } else {
                                (
                                    stats.and_then(memory_percent),
                                    AlertKind::Memory,
                                    limits.memory,
                                )
                            };
                            if let Some(percent) = percent {
                                let color = alerting(kind);
                                clipped.text(
                                    Pos2::new(cell_rect.left() + 34.0, rect.center().y),
                                    Align2::RIGHT_CENTER,
                                    text,
                                    font.clone(),
                                    color,
                                );
                                let bar = Rect::from_min_size(
                                    Pos2::new(cell_rect.left() + 40.0, rect.center().y - 3.0),
                                    egui::vec2(30.0, 6.0),
                                );
                                let fill = if host.alerts.is_active(kind) {
                                    error_color()
                                } else if limit > 0.0 && percent >= limit {
                                    warn_color()
                                } else if stale {
                                    weak
                                } else {
                                    ok_color()
                                };
                                gauge(&clipped, bar, percent, fill, back);
                            }
                        }
                        Cell::Load => {
                            // Por encima del umbral, aunque aún no lleve las
                            // muestras seguidas que hacen saltar la alerta.
                            let high = limits.load > 0.0
                                && stats
                                    .and_then(load_per_core)
                                    .is_some_and(|l| l >= limits.load);
                            let color = if host.alerts.is_active(AlertKind::Load) {
                                error_color()
                            } else if high && !stale {
                                warn_color()
                            } else {
                                data_color
                            };
                            clipped.text(
                                Pos2::new(cell_rect.left() + 34.0, rect.center().y),
                                Align2::RIGHT_CENTER,
                                text,
                                font.clone(),
                                color,
                            );
                        }
                        Cell::Disk => {
                            clipped.text(
                                text_at,
                                Align2::LEFT_CENTER,
                                text,
                                font.clone(),
                                alerting(AlertKind::Disk),
                            );
                        }
                        Cell::Latency => {
                            clipped.text(
                                Pos2::new(cell_rect.right() - 6.0, rect.center().y),
                                Align2::RIGHT_CENTER,
                                text,
                                font.clone(),
                                normal,
                            );
                        }
                        Cell::Uptime => {
                            clipped.text(
                                text_at,
                                Align2::LEFT_CENTER,
                                text,
                                font.clone(),
                                data_color,
                            );
                        }
                        Cell::Updated => {
                            clipped.text(text_at, Align2::LEFT_CENTER, text, small.clone(), weak);
                        }
                        Cell::Trend => {
                            if !host.trend.is_empty() {
                                let area = Rect::from_min_max(
                                    Pos2::new(cell_rect.left(), rect.top() + 3.0),
                                    Pos2::new(cell_rect.right(), rect.bottom() - 3.0),
                                );
                                sparkline(&clipped, area, host, settings, faint);
                            }
                        }
                        Cell::Check(at) => {
                            // (Vacía si a este equipo no le toca.)
                            if let Some(row) = state.checks.get(*at).and_then(|c| host.check(c.id))
                            {
                                paint_check(
                                    &clipped,
                                    Pos2::new((*x0 + *x1) / 2.0, rect.center().y),
                                    host.check_status(row),
                                    row.alerted,
                                    weak,
                                    &font,
                                );
                            }
                        }
                    }
                }
                // Sobre una comprobación, el ratón enseña lo de esa
                // comprobación; en el resto de la fila, lo del equipo.
                let pointed = ui
                    .ctx()
                    .pointer_hover_pos()
                    .filter(|pos| rect.contains(*pos))
                    .and_then(|pos| {
                        columns.iter().find_map(|column| match column.cell {
                            Cell::Check(at) if (column.x0..column.x1).contains(&pos.x) => {
                                state.checks.get(at).and_then(|c| host.check(c.id))
                            }
                            _ => None,
                        })
                    });
                if response.double_clicked() {
                    request = Some(DashboardRequest::Open(host.id));
                } else if response.clicked() || response.secondary_clicked() {
                    *selected = Some(host.id);
                }
                response.context_menu(|ui| {
                    if ui.button(tr("💻 Abrir su terminal")).clicked() {
                        request = Some(DashboardRequest::Open(host.id));
                        ui.close();
                    }
                    let retryable = matches!(host.link, Link::Down(_)) || host.link.needs_user();
                    if ui
                        .add_enabled(retryable, egui::Button::new(tr("🔁 Reintentar ahora")))
                        .on_hover_text(tr(
                            "Vuelve a conectar ya, preguntando la contraseña si hace falta",
                        ))
                        .clicked()
                    {
                        request = Some(DashboardRequest::Retry(host.id));
                        ui.close();
                    }
                    if !host.checks.is_empty()
                        && ui
                            .add_enabled(
                                host.link == Link::Online,
                                egui::Button::new(tr("☑ Repetir sus comprobaciones ahora")),
                            )
                            .on_hover_text(tr("Las ejecuta ya, sin esperar a que les toque"))
                            .clicked()
                    {
                        request = Some(DashboardRequest::CheckNow(host.id));
                        ui.close();
                    }
                    if ui.button(tr("Copiar lo que se sabe de él")).clicked() {
                        ui.ctx().copy_text(details(host));
                        ui.close();
                    }
                });
                response.on_hover_ui_at_pointer(|ui| match pointed {
                    Some(row) => check_tooltip(ui, host, row),
                    None => {
                        ui.set_max_width(460.0);
                        ui.label(mask::foreign(&details(host)));
                    }
                });
            }
        });
    request
}

/// Historial breve de alertas, de la más reciente a la más antigua.
/// Devuelve `true` si se pide vaciarlo.
fn history(ui: &mut egui::Ui, state: &State, shown: &mut bool) -> bool {
    let mut clear = false;
    ui.horizontal(|ui| {
        let active: usize = state.hosts.iter().map(|h| h.active_alerts()).sum();
        let title = match active {
            0 => tr("🔔 Alertas: ninguna activa").to_string(),
            1 => tr("🔔 Alertas: 1 activa").to_string(),
            n => trf!("🔔 Alertas: {n} activas", n),
        };
        ui.toggle_value(shown, title)
            .on_hover_text(tr("Mostrar u ocultar el historial de alertas"));
        if *shown {
            ui.weak(trf!("· historial ({n})", n = state.history.len()));
            if !state.history.is_empty() && ui.small_button(tr("Vaciar")).clicked() {
                clear = true;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(4.0);
            summary(ui, state);
        });
    });
    if !*shown {
        return clear;
    }
    egui::ScrollArea::vertical()
        .id_salt("dashboard_history")
        .max_height(80.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if state.history.is_empty() {
                ui.weak(tr(
                    "Aquí se anota cada alerta que salta y cuándo se resuelve.",
                ));
            }
            for event in state.history.iter().rev() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new(event.at.format("%H:%M:%S").to_string())
                            .weak()
                            .monospace(),
                    );
                    let (color, verb) = if event.raised {
                        (error_color(), tr("alerta"))
                    } else {
                        (ok_color(), tr("resuelto"))
                    };
                    super::status_dot(ui, color);
                    ui.label(RichText::new(mask::names(&event.name)).strong());
                    ui.colored_label(color, verb);
                    ui.add(egui::Label::new(mask::message(&event.detail).into_owned()).truncate());
                });
            }
        });
    clear
}

impl super::App {
    /// Abre el panel de estado de una carpeta (`None`: todos los equipos).
    /// Si ya había uno abierto, lo sustituye y se cierran sus conexiones.
    pub(super) fn open_dashboard(&mut self, folder: Option<Uuid>) {
        // El de esa carpeta seguía vigilando en segundo plano: es el mismo.
        if let Some(window) = &mut self.dashboard_window
            && window.hidden
            && window.folder == folder
            && window.run.is_some()
        {
            window.hidden = false;
            return;
        }
        self.dashboard_window = Some(DashboardWindow::new(folder));
    }

    /// Dice al panel qué comprobaciones hay y a qué equipos les toca cada
    /// una: los de su carpeta y los de sus subcarpetas.
    fn apply_checks(&self, window: &mut DashboardWindow) {
        let Some(run) = &window.run else {
            return;
        };
        let checks = &self.settings.dashboard.checks;
        let specs: Vec<CheckSpec> = checks
            .iter()
            .filter(|check| check.enabled)
            .map(Check::spec)
            .collect();
        run.set_checks(&specs, |host, id| {
            checks
                .iter()
                .find(|check| check.id == id)
                .is_some_and(|check| {
                    check
                        .folder
                        .is_none_or(|folder| self.tree.is_inside(folder, host))
                })
        });
        window.applied_checks = checks.clone();
    }

    /// Lo que el panel de estado está vigilando, para el panel de actividad
    /// (véase [`crate::activity`]): equipos, comprobaciones en fallo y
    /// equipos con alertas. `None` si no hay nada en marcha.
    pub(super) fn dashboard_activity(&self) -> Option<(usize, usize, usize)> {
        let run = self.dashboard_window.as_ref()?.run.as_ref()?;
        let state = run.state();
        Some((state.hosts.len(), state.failing_checks(), state.alerting()))
    }

    /// Vuelve a enseñar la ventana del panel si estaba vigilando con ella
    /// cerrada (lo mismo que su indicador de la barra de estado).
    pub(super) fn show_dashboard(&mut self) {
        if let Some(window) = &mut self.dashboard_window {
            window.hidden = false;
        }
    }

    /// Indicador de la barra de estado mientras el panel vigila con la
    /// ventana cerrada: dice si algo va mal y vuelve a abrirla.
    pub(super) fn dashboard_status(&mut self, ui: &mut egui::Ui) {
        let Some(window) = self.dashboard_window.as_mut().filter(|w| w.hidden) else {
            return;
        };
        let Some(run) = &window.run else {
            return;
        };
        let (failing, alerting, hosts) = {
            let state = run.state();
            (state.failing_checks(), state.alerting(), state.hosts.len())
        };
        let (text, color) = match (failing, alerting) {
            (0, 0) => (
                trf!("📊 Vigilando {n} equipo(s)", n = hosts),
                ui.visuals().weak_text_color(),
            ),
            (0, 1) => (tr("📊 1 equipo con alertas").to_string(), error_color()),
            (0, n) => (trf!("📊 {n} equipos con alertas", n), error_color()),
            (1, _) => (tr("📊 1 comprobación en fallo").to_string(), error_color()),
            (n, _) => (trf!("📊 {n} comprobaciones en fallo", n), error_color()),
        };
        ui.separator();
        let label = ui
            .add(egui::Label::new(RichText::new(text).color(color)).sense(Sense::click()))
            .on_hover_text(tr(
                "El panel de estado sigue vigilando en segundo plano (pulsa para abrirlo; \
                 botón derecho para dejar de vigilar). Con GodRemote cerrado no se vigila nada",
            ));
        let mut stop = false;
        label.context_menu(|ui| {
            if ui.button(tr("📊 Abrir el panel")).clicked() {
                window.hidden = false;
                ui.close();
            }
            if ui.button(tr("⏹ Dejar de vigilar")).clicked() {
                stop = true;
                ui.close();
            }
        });
        if label.clicked() {
            window.hidden = false;
        }
        if stop {
            // (Al soltarlo se cierran sus conexiones.)
            self.dashboard_window = None;
        }
    }

    /// Reúne los equipos de la carpeta y arranca el panel.
    fn start_dashboard(&mut self, window: &mut DashboardWindow) {
        let mut jobs = vec![];
        let mut problem = None;
        let index = tags::Index::build(&self.tree);
        let entries: HashMap<Uuid, &tags::Entry<'_>> = index
            .entries
            .iter()
            .map(|entry| (entry.session.id, entry))
            .collect();
        for id in window.hosts(&self.tree) {
            let Some(session) = self.tree.resolved_session(id) else {
                continue;
            };
            match self.endpoint_for(&session) {
                Ok(endpoint) => jobs.push(HostJob {
                    id,
                    name: session.display_name(),
                    target: session.target(),
                    search: entries
                        .get(&id)
                        .map(|e| e.search.clone())
                        .unwrap_or_default(),
                    tags: entries
                        .get(&id)
                        .map(|e| e.tags().map(str::to_string).collect())
                        .unwrap_or_default(),
                    endpoint,
                }),
                Err(e) => problem = Some(format!("{}: {e}", session.display_name())),
            }
        }
        if let Some(problem) = problem {
            self.notify(problem, true);
        }
        let options = Options {
            retryable: super::worth_retrying,
            ..Default::default()
        };
        window.view.order = None;
        window.view.selected = None;
        window.news.clear();
        window.news_since = None;
        window.started_connections = self.settings.dashboard.max_connections;
        // (El anterior, si lo había, se suelta aquí: cierra sus conexiones.)
        window.run = Some(Dashboard::start(
            self.rt.handle(),
            jobs,
            self.prompter.clone(),
            &self.settings.dashboard,
            options,
        ));
        self.apply_checks(window);
    }

    /// Lo que el panel ha hecho por su cuenta desde la última vez: secretos
    /// que guardar y alertas que contar. Con la ventana de GodRemote
    /// minimizada también se mira.
    pub(super) fn dashboard_tick(&mut self, ctx: &egui::Context) {
        let Some(mut window) = self.dashboard_window.take() else {
            return;
        };
        if let Some(run) = &window.run {
            // Lo ocurrido en segundo plano desde el fotograma anterior.
            let mut secrets = run.take_secrets();
            secrets.retain(|(key, _)| {
                key.split('/')
                    .next()
                    .and_then(|id| Uuid::parse_str(id).ok())
                    .is_some_and(|id| self.tree.find(id).is_some())
            });
            self.store_secrets(secrets);
            let news = run.take_news();
            if !news.is_empty() {
                window.news.extend(news);
                window.news_since.get_or_insert_with(Instant::now);
            }
            // Con el baúl bloqueado, el panel tampoco se queda sus secretos…
            if window.vault_open && self.vault.is_none() {
                run.forget_credentials();
            }
            // …y al abrirlo, los equipos que esperaban una credencial vuelven
            // a intentarlo con lo que haya en él, sin preguntar nada.
            if !window.vault_open && self.vault.is_some() {
                let waiting: Vec<Uuid> = run
                    .state()
                    .hosts
                    .iter()
                    .filter(|h| h.link == Link::NeedsCredential)
                    .map(|h| h.id)
                    .collect();
                for id in waiting {
                    let endpoint = self
                        .tree
                        .resolved_session(id)
                        .and_then(|session| self.endpoint_for(&session).ok());
                    run.retry(id, endpoint, false);
                }
            }
        }
        window.vault_open = self.vault.is_some();
        if let Some(since) = window.news_since {
            let waited = since.elapsed();
            if waited >= NEWS_DELAY {
                window.news_since = None;
                let news = std::mem::take(&mut window.news);
                if let Some((text, bad)) = summarize(&news) {
                    self.notify(text, bad);
                    super::system_notice_view::alerts_notice(&news);
                    // (La barra de estado ya está pintada: con la ventana
                    // cerrada, nada más pediría otro fotograma para verlo.)
                    ctx.request_repaint();
                }
            } else {
                // Un único repintado, para cuando toque avisar.
                ctx.request_repaint_after(NEWS_DELAY - waited);
            }
        }
        self.dashboard_window = Some(window);
    }

    pub(super) fn dashboard_ui(&mut self, ctx: &egui::Context) {
        self.dashboard_tick(ctx);
        let Some(mut window) = self.dashboard_window.take() else {
            return;
        };
        let checks_before = self.settings.dashboard.checks.clone();
        let (open, changed, request) = if window.hidden {
            // Sin ventana: sigue vigilando, y solo despierta a la
            // aplicación para avisar.
            if let Some(run) = &window.run {
                run.set_watched(false);
            }
            (true, false, DashboardRequest::None)
        } else {
            window.show(ctx, &self.tree, &mut self.settings.dashboard)
        };
        if changed {
            self.settings.dashboard.sanitize();
            if let Some(run) = &window.run {
                run.configure(&self.settings.dashboard);
            }
            // Las comprobaciones que el usuario acaba de guardar en esta
            // ventana se aplican al momento.
            if self.settings.dashboard.checks != checks_before {
                self.apply_checks(&mut window);
            }
            self.settings_changed();
        }
        match request {
            DashboardRequest::None => {}
            DashboardRequest::Start => self.start_dashboard(&mut window),
            DashboardRequest::Open(id) => {
                if let Some(session) = self.tree.resolved_session(id) {
                    self.selected = Some(id);
                    self.connect(session, None);
                }
            }
            DashboardRequest::Retry(id) => {
                // Con lo que el baúl tenga ahora: quizá ya está lo que faltaba.
                let endpoint = self
                    .tree
                    .resolved_session(id)
                    .and_then(|session| self.endpoint_for(&session).ok());
                if let Some(run) = &window.run {
                    run.retry(id, endpoint, true);
                }
            }
            DashboardRequest::CheckNow(id) => {
                if let Some(run) = &window.run {
                    run.check_now(Some(id));
                }
            }
        }
        if open {
            self.dashboard_window = Some(window);
        } else if self.settings.dashboard.background && window.run.is_some() {
            // Se cierra la ventana, no el panel: sigue en segundo plano.
            window.hidden = true;
            window.view.show_checks = false;
            if let Some(run) = &window.run {
                run.set_watched(false);
            }
            self.dashboard_window = Some(window);
            self.notify(
                tr(
                    "El panel de estado sigue vigilando en segundo plano: el indicador 📊 de la \
                    barra de estado vuelve a abrirlo",
                ),
                false,
            );
            self.focus_active_terminal();
        } else {
            self.focus_active_terminal();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_share_the_width() {
        let columns = layout(10.0, 1000.0, &[]);
        assert_eq!(columns.len(), Cell::ALL.len());
        assert_eq!(columns[0].x0, 10.0);
        // Sin huecos ni solapes, y hasta el borde.
        for pair in columns.windows(2) {
            assert_eq!(pair[0].x1, pair[1].x0);
        }
        assert_eq!(columns.last().unwrap().x1, 1010.0);
        // La del nombre no desaparece en una ventana estrecha.
        let narrow = layout(0.0, 300.0, &[]);
        assert_eq!(narrow[0].x1 - narrow[0].x0, 130.0);
        // Todas se pueden ordenar menos la gráfica.
        let unsortable: Vec<Cell> = Cell::ALL
            .iter()
            .map(|(cell, ..)| *cell)
            .filter(|cell| cell.sorts_by(&[]).is_none())
            .collect();
        assert_eq!(unsortable, [Cell::Trend]);
    }

    fn spec(name: &str) -> CheckSpec {
        Check {
            name: name.into(),
            command: "true".into(),
            ..Check::new(None)
        }
        .spec()
    }

    #[test]
    fn each_check_is_a_column_after_the_state() {
        let checks = [spec("nginx"), spec("una comprobación de nombre larguísimo")];
        let needed = needed_width(&checks);
        let columns = layout(0.0, needed + 100.0, &checks);
        assert_eq!(columns.len(), Cell::ALL.len() + 2);
        let cells: Vec<Cell> = columns.iter().map(|c| c.cell).collect();
        assert_eq!(
            cells[..5],
            [
                Cell::Name,
                Cell::State,
                Cell::Check(0),
                Cell::Check(1),
                Cell::Latency
            ]
        );
        assert_eq!(columns[2].title, "nginx");
        // Su ancho va con su nombre, entre un mínimo y un máximo.
        assert_eq!(columns[2].x1 - columns[2].x0, check_width("nginx"));
        assert_eq!(check_width("ab"), 44.0);
        assert_eq!(columns[3].x1 - columns[3].x0, 96.0);
        // Lo que sobra es para el nombre, y no hay huecos.
        assert_eq!(columns[0].x1 - columns[0].x0, NAME_MIN + 100.0);
        for pair in columns.windows(2) {
            assert_eq!(pair[0].x1, pair[1].x0);
        }
        assert_eq!(columns.last().unwrap().x1, needed + 100.0);
        // Si no cabe, la tabla pide su ancho (y se desplaza): el nombre no
        // se encoge más.
        let tight = layout(0.0, 500.0, &checks);
        assert_eq!(tight[0].x1 - tight[0].x0, NAME_MIN);
        assert_eq!(tight.last().unwrap().x1, needed);
        // Se ordena por cada una; una que ya no está, no.
        assert_eq!(
            Cell::Check(1).sorts_by(&checks),
            Some(Column::Check(checks[1].id))
        );
        assert_eq!(Cell::Check(7).sorts_by(&checks), None);
    }

    /// En la tabla se dice quién está solo por sus notas: por el filtro, o
    /// porque así está en la vista de la que es el panel.
    #[test]
    fn a_row_that_is_there_only_by_its_notes_says_so() {
        use crate::ui::host_combo::tests::Screen;

        crate::mask::plain_mode(|| {
            let mut tree = Tree::default();
            let mut hosts = vec![];
            for (name, notes) in [
                ("rack-02", ""),
                ("un-nombre-larguísimo-que-no-cabe-en-la-columna", "Rack 14"),
            ] {
                let session = crate::model::Session {
                    name: name.into(),
                    notes: notes.into(),
                    ..Default::default()
                };
                let mut host = HostRow::new(session.id, name.into(), "ana@10.0.0.1:22".into());
                host.search.set_notes(notes);
                hosts.push(host);
                tree.insert(None, crate::model::Node::Session(session));
            }
            let state = State::new(hosts, DashboardSettings::default());
            let view = DashboardWindow::new(None).view;
            let mut screen = Screen::new((state, view), |(state, view), ui| {
                table(ui, state, view, &DashboardSettings::default());
            });
            let marks = |screen: &Screen<_>| {
                let texts = Screen::texts(screen);
                texts.iter().filter(|t| **t == "en las notas").count()
            };
            assert!(screen.sees("rack-02") && screen.sees("un-nombre"));
            assert_eq!(marks(&screen), 0);
            screen.state.1.filter = "rack".into();
            screen.settle();
            assert_eq!(marks(&screen), 1);
            // En la fila del suyo, y dentro de la columna del nombre: aunque
            // no quepa entero, no la empuja fuera.
            let (name, mark) = (screen.rect_of("un-nombre"), screen.rect_of("en las notas"));
            assert!(name.y_range().contains(mark.center().y));
            assert!(mark.right() < screen.rect_of("Estado").left());

            // El panel de una vista: está en ella por la nota.
            screen.state.1.filter.clear();
            screen.state.1.in_view = Some(crate::views::View::new("", "rack").found(&tree));
            screen.state.1.order = None;
            screen.settle();
            assert_eq!(marks(&screen), 1);
        });
    }

    /// El panel de una vista de la 0.15 se conecta solo (y ejecuta solo las
    /// comprobaciones) en los mismos equipos que allí.
    #[test]
    fn the_panel_of_a_view_from_0_15_watches_the_same_hosts() {
        use crate::ui::host_combo::tests::{id_of, note, sample};

        let mut tree = sample();
        note(&mut tree, "bastión", "La tienda va detrás");
        let new = crate::views::View::new("Tienda", "tienda");
        let old = crate::views::View {
            wide: false,
            ..new.clone()
        };
        let watched = |view| DashboardWindow::for_view(view).hosts(&tree);
        assert_eq!(watched(old), [id_of(&tree, "tienda")]);
        assert_eq!(
            watched(new),
            [id_of(&tree, "tienda"), id_of(&tree, "bastión")]
        );
    }

    #[test]
    fn a_check_is_described_for_whoever_hovers_it() {
        let nginx = Check {
            name: "nginx".into(),
            command: "systemctl is-active nginx".into(),
            ..Check::new(None)
        }
        .spec();
        assert_eq!(
            check_summary(&nginx),
            "systemctl is-active nginx\nCada 5 min · tiempo máximo 20 s · buena si el código de \
             salida es 0"
        );
        // Lo que escribió el servidor: unas pocas líneas, recortadas.
        let long: String = (1..=30).map(|n| format!("línea {n}\n")).collect();
        let excerpt = output_excerpt(&long);
        assert_eq!(excerpt.lines().count(), 13);
        assert!(excerpt.starts_with("línea 1\n") && excerpt.ends_with("línea 12\n…"));
        assert_eq!(output_excerpt("inactive"), "inactive");
        assert_eq!(output_excerpt(&"x".repeat(500)).chars().count(), 161);
        assert_eq!(when(None), "?");
        let today = chrono::Local::now();
        assert_eq!(
            when(Some(today)),
            format!("las {}", today.format("%H:%M:%S"))
        );
        let old = today - chrono::Duration::days(3);
        assert!(when(Some(old)).starts_with("el 2"), "{}", when(Some(old)));
        // Un equipo al que no le toca ninguna no habla de comprobaciones.
        let mut host = HostRow::new(Uuid::new_v4(), "web01".into(), "root@web01:22".into());
        assert!(!details(&host).contains("Comprobación"));
        assert_eq!(folder_label(&[], None), "todas las carpetas");
        assert_eq!(
            folder_label(&[], Some(Uuid::new_v4())),
            "(carpeta eliminada)"
        );
        let folder = Uuid::new_v4();
        assert_eq!(
            folder_label(&[(folder, "Producción / Web".into())], Some(folder)),
            "Producción / Web"
        );
        host.link = Link::Down("sin red".into());
        assert!(!host.reachable());
    }

    #[test]
    fn a_host_without_some_data_leaves_those_cells_empty() {
        use crate::monitor::{Disk, Stats};
        let mut host = HostRow::new(Uuid::new_v4(), "router".into(), "root@10.0.0.1:22".into());
        let texts = |host: &HostRow| -> Vec<String> {
            Cell::ALL
                .iter()
                .map(|(cell, ..)| cell_text(host, *cell))
                .collect()
        };
        // Aún sin conectar: solo el nombre y el estado.
        assert_eq!(
            texts(&host),
            ["router", "en cola", "", "", "", "", "", "", "", ""]
        );
        // Un BusyBox recortado u otro Unix: lo que da se muestra y lo demás
        // queda vacío.
        host.link = Link::Online;
        host.latency = Some(Duration::from_millis(7));
        host.stats = Some(Stats {
            disks: vec![Disk {
                mount: "/".into(),
                filesystem: "/dev/root".into(),
                total: 1000,
                used: 350,
                available: 650,
                kind: String::new(),
                read_only: false,
            }],
            ..Default::default()
        });
        assert_eq!(
            texts(&host),
            [
                "router",
                "en línea",
                "7 ms",
                "",
                "",
                "",
                "35 % /",
                "",
                "",
                ""
            ]
        );
        assert!(details(&host).contains("Disco /: 35 %"));
        // Con todo: cada dato en su celda.
        host.stats = Some(Stats {
            cpu: Some(37.4),
            cores: Some(4),
            load: Some([1.5, 1.0, 0.5]),
            memory: Some((250, 1000)),
            uptime_secs: Some(90_000),
            ..host.stats.clone().unwrap()
        });
        assert_eq!(
            texts(&host)[2..8],
            ["7 ms", "37 %", "1,50", "25 %", "35 % /", "1 d 1 h"]
        );
        // Sin datos y con el motivo, se dice.
        host.stats = None;
        host.probe_error = Some("hace falta una shell POSIX".into());
        assert_eq!(texts(&host)[1], "sin datos");
        assert!(details(&host).contains("sin datos: hace falta una shell POSIX"));
    }

    #[test]
    fn readable_latency() {
        assert_eq!(latency_text(None), "");
        assert_eq!(latency_text(Some(Duration::from_micros(300))), "<1 ms");
        assert_eq!(latency_text(Some(Duration::from_millis(42))), "42 ms");
        assert_eq!(latency_text(Some(Duration::from_millis(1250))), "1,2 s");
    }

    #[test]
    fn trend_lines_break_where_there_was_no_data() {
        let now = Instant::now();
        let ago = |secs: u64, cpu: Option<f32>, load: Option<f32>| TrendPoint {
            at: now - Duration::from_secs(secs),
            cpu,
            load,
        };
        let points = [
            // Fuera de la ventana: no se dibuja.
            ago(700, Some(10.0), Some(1.0)),
            ago(100, Some(0.0), Some(1.0)),
            ago(90, Some(50.0), None),
            ago(80, Some(100.0), Some(4.0)),
            // Medio minuto sin datos: otro tramo.
            ago(40, Some(250.0), Some(2.0)),
            ago(30, None, Some(2.0)),
            ago(20, Some(25.0), Some(2.0)),
        ];
        let rect = Rect::from_min_max(Pos2::new(100.0, 10.0), Pos2::new(200.0, 30.0));
        let window = Duration::from_secs(600);
        let gap = Duration::from_secs(25);
        let lines = trend_lines(
            points.iter(),
            TrendMetric::Cpu,
            rect,
            now,
            window,
            gap,
            100.0,
        );
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[0].len(), 3);
        // De abajo (0 %) a arriba (100 %), y avanzando hacia la derecha.
        assert_eq!(lines[0][0].y, 30.0);
        assert_eq!(lines[0][1].y, 20.0);
        assert_eq!(lines[0][2].y, 10.0);
        assert!(lines[0][0].x < lines[0][1].x && lines[0][1].x < lines[0][2].x);
        // Un valor imposible no se sale del recuadro; el punto sin dato se
        // salta sin partir la línea.
        assert_eq!(lines[1].len(), 2);
        assert_eq!(lines[1][0].y, 10.0);
        assert_eq!(lines[1][1].y, 25.0);
        for pos in lines.iter().flatten() {
            assert!(rect.contains(*pos), "{pos:?}");
        }
        // La carga tiene sus propios huecos.
        let load = trend_lines(
            points.iter(),
            TrendMetric::Load,
            rect,
            now,
            window,
            gap,
            4.0,
        );
        assert_eq!(
            load.iter().map(Vec::len).collect::<Vec<_>>(),
            [2, 3],
            "{load:?}"
        );
        let nothing = std::iter::empty::<&TrendPoint>();
        assert!(trend_lines(nothing, TrendMetric::Cpu, rect, now, window, gap, 100.0).is_empty());
    }
}
