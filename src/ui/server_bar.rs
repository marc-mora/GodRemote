//! Barra de información del servidor (bajo los terminales SSH). Al pulsar
//! un dato se abre su panel de detalle ([`panels`]); lo que pasa de los
//! umbrales se resume al final, a la derecha ([`summary`]). Cada equipo
//! puede tener su propia configuración ([`hosts`], con la ventana para
//! cambiarla).

mod hosts;
mod panels;
mod summary;

use egui::{Color32, FontId, Popup, Rect, RichText};

pub use hosts::{ServerBarWindow, folder_section, host_section};
use panels::Panel;

use super::util;
use crate::i18n::tr;
use crate::model::{Session, Tree};
use crate::monitor::hosts::Source;
use crate::monitor::{BarItem, Monitor, ServerBar, Stats, format_kb, format_rate, format_uptime};
use crate::theme;
use crate::trf;

/// Lo que se pide desde la barra (con el botón ⚙ o su menú).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarRequest {
    /// Cambiar la configuración de la barra de este equipo.
    Configure,
    /// Cambiar la configuración general.
    General,
    /// Quitar la configuración propia de este equipo.
    UseInherited,
}

/// Un dato de la barra: etiqueta tenue, valor y, si es un porcentaje, su
/// barrita de uso.
struct Chip {
    label: String,
    value: String,
    percent: Option<f32>,
    hover: String,
}

impl Chip {
    fn new(label: &str, value: impl Into<String>) -> Self {
        Self {
            label: label.to_string(),
            value: value.into(),
            percent: None,
            hover: String::new(),
        }
    }

    fn percent(mut self, percent: f32) -> Self {
        self.percent = Some(percent.clamp(0.0, 100.0));
        self
    }

    fn hover(mut self, text: impl Into<String>) -> Self {
        self.hover = text.into();
        self
    }
}

/// Con la coma (o el punto) decimal del idioma en uso.
fn decimal(value: f32) -> String {
    crate::i18n::decimal(f64::from(value), 2)
}

/// Datos que se muestran para un elemento. Vacío si el servidor no lo da.
fn chips(item: BarItem, session: &Session, stats: Option<&Stats>) -> Vec<Chip> {
    // Lo que no depende del servidor se muestra desde el primer momento.
    match item {
        // (Con el modo presentación, el nombre y el destino salen tapados:
        // véase `crate::mask`.)
        BarItem::Name => {
            return vec![
                Chip::new("", crate::mask::names(&session.display_name()).into_owned())
                    .hover(tr("Sesión")),
            ];
        }
        BarItem::Target => {
            return vec![
                Chip::new("", crate::mask::target(&session.target()).into_owned())
                    .hover(tr("Usuario y dirección de conexión")),
            ];
        }
        _ => {}
    }
    let Some(s) = stats else {
        return vec![];
    };
    let one = |chip: Chip| vec![chip];
    match item {
        BarItem::Name | BarItem::Target => vec![],
        // (El nombre y las direcciones que da el servidor también se tapan:
        // los escribe GodRemote en su barra, no el terminal.)
        BarItem::Host if !s.host.is_empty() => {
            one(Chip::new("", crate::mask::host(&s.host).into_owned())
                .hover(tr("Nombre del servidor")))
        }
        BarItem::Ip if !s.ips.is_empty() => {
            one(
                Chip::new("IP", crate::mask::host(&s.ips[0]).into_owned()).hover(
                    s.ips
                        .iter()
                        .map(|ip| crate::mask::host(ip).into_owned())
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
            )
        }
        BarItem::Os if !s.os.is_empty() || !s.kernel.is_empty() => {
            let name = if s.os.is_empty() { &s.kernel } else { &s.os };
            one(Chip::new("", name.clone()).hover(format!("{} · {}", s.kernel, s.arch)))
        }
        BarItem::Kernel if !s.kernel.is_empty() => one(Chip::new(
            "Kernel",
            format!("{} {}", s.kernel, s.arch).trim().to_string(),
        )),
        BarItem::Uptime => s
            .uptime_secs
            .map(|u| Chip::new(tr("Encendido"), format_uptime(u)))
            .into_iter()
            .collect(),
        BarItem::Load => s
            .load
            .map(|l| {
                let chip = Chip::new(
                    tr("Carga"),
                    format!("{} {} {}", decimal(l[0]), decimal(l[1]), decimal(l[2])),
                )
                .hover(tr("Carga media en 1, 5 y 15 minutos"));
                // Con los núcleos se sabe cuánta carga es mucha.
                match s.cores {
                    Some(cores) => Chip {
                        percent: Some((l[0] * 100.0 / cores as f32).clamp(0.0, 100.0)),
                        ..chip
                    },
                    None => chip,
                }
            })
            .into_iter()
            .collect(),
        BarItem::Cpu => {
            let cores = s
                .cores
                .map(|c| trf!("{c} núcleo(s)", c))
                .unwrap_or_default();
            match s.cpu {
                Some(cpu) => one(Chip::new("CPU", util::percent(cpu))
                    .percent(cpu)
                    .hover(cores)),
                // Hace falta una segunda muestra para saber el uso.
                None if s.memory.is_some() => one(Chip::new("CPU", "…").hover(cores)),
                None => vec![],
            }
        }
        BarItem::Memory => s
            .memory
            .map(|(used, total)| {
                let percent = used as f32 * 100.0 / total.max(1) as f32;
                Chip::new("Mem", format!("{} / {}", format_kb(used), format_kb(total)))
                    .percent(percent)
                    .hover(trf!(
                        "Memoria en uso: {uso}\nDisponible: {libre}",
                        uso = util::percent(percent),
                        libre = format_kb(total.saturating_sub(used))
                    ))
            })
            .into_iter()
            .collect(),
        BarItem::Swap => s
            .swap
            .map(|(used, total)| {
                let percent = used as f32 * 100.0 / total.max(1) as f32;
                Chip::new(
                    "Swap",
                    format!("{} / {}", format_kb(used), format_kb(total)),
                )
                .percent(percent)
                .hover(trf!(
                    "Intercambio en uso: {uso}",
                    uso = util::percent(percent)
                ))
            })
            .into_iter()
            .collect(),
        BarItem::Disk => s
            .disks
            .iter()
            .map(|d| {
                Chip::new(
                    &trf!("Disco {disco}", disco = crate::mask::names(&d.mount)),
                    trf!("{espacio} libres", espacio = format_kb(d.available)),
                )
                .percent(d.used_percent())
                .hover(trf!(
                    "{sistema}\nTotal: {total}\nUsado: {usado} ({uso})",
                    sistema = crate::mask::foreign(&d.filesystem),
                    total = format_kb(d.total),
                    usado = format_kb(d.used),
                    uso = util::percent(d.used_percent())
                ))
            })
            .collect(),
        BarItem::Network => match s.network {
            Some((rx, tx)) => one(Chip::new(
                tr("Red"),
                format!("⬇ {}  ⬆ {}", format_rate(rx), format_rate(tx)),
            )
            .hover(tr(
                "Tráfico recibido y enviado (sin contar interfaces virtuales)",
            ))),
            None if s.memory.is_some() => one(Chip::new(tr("Red"), "…")),
            None => vec![],
        },
        BarItem::Users => s
            .users
            .map(|u| {
                Chip::new(tr("Usuarios"), u.to_string()).hover(tr("Sesiones de usuario abiertas"))
            })
            .into_iter()
            .collect(),
        BarItem::Processes => s
            .processes
            .map(|p| Chip::new(tr("Procesos"), p.to_string()))
            .into_iter()
            .collect(),
        BarItem::Time if !s.time.is_empty() => {
            // «2026-11-27 16:20:01 UTC»: en la barra, solo la hora.
            let short = s.time.split_once(' ').map(|(_, t)| t).unwrap_or(&s.time);
            one(Chip::new(tr("Hora"), short)
                .hover(trf!("Hora del servidor: {hora}", hora = s.time)))
        }
        _ => vec![],
    }
}

fn level_color(config: &ServerBar, percent: f32) -> Option<Color32> {
    if percent >= config.critical {
        Some(theme::error_color())
    } else if percent >= config.warn {
        Some(theme::warn_color())
    } else {
        None
    }
}

/// Alto que ocupa la barra con el tema activo.
pub fn height(ui: &egui::Ui) -> f32 {
    let font = FontId::proportional(theme::server_bar_font());
    ui.fonts_mut(|f| f.row_height(&font)) + 8.0
}

/// Dato al que apunta el panel abierto (se recuerda entre una vuelta y
/// otra).
#[derive(Debug, Clone, PartialEq)]
enum Anchor {
    /// El dato `index` de un elemento (cada disco es uno).
    Chip(BarItem, usize),
    /// Un aviso del resumen, por su [`crate::monitor::alerts::Alert::key`].
    Alert(String),
}

/// Lo que se va sabiendo, mientras se dibuja la barra, del panel abierto y
/// del dato al que apunta.
struct Anchors {
    /// Panel abierto y dato al que apuntaba en la vuelta anterior.
    open: Option<Panel>,
    key: Option<Anchor>,
    /// Dónde está ahora ese dato; si ya no está, otro del mismo panel.
    anchor: Option<Rect>,
    fallback: Option<Rect>,
    /// Dato pulsado en esta vuelta.
    clicked: Option<(Anchor, Panel, Rect)>,
}

impl Anchors {
    /// `true` si el panel abierto apunta a este dato.
    fn is_active(&self, key: &Anchor, panel: Panel) -> bool {
        self.open == Some(panel) && self.key.as_ref() == Some(key)
    }

    /// Anota dónde ha quedado un dato que abre `panel`, y si se ha pulsado.
    fn note(&mut self, key: Anchor, panel: Panel, response: &egui::Response) {
        if self.open == Some(panel) {
            if self.key.as_ref() == Some(&key) {
                self.anchor = Some(response.interact_rect);
            } else if self.fallback.is_none() {
                self.fallback = Some(response.interact_rect);
            }
        }
        if response.clicked() {
            self.clicked = Some((key, panel, response.interact_rect));
        }
    }
}

/// Dibuja la barra de un equipo, con su configuración (la suya, la de su
/// carpeta o la general, `general`). Devuelve lo que se pida con el botón
/// ⚙ o su menú.
///
/// Con la consulta en marcha, cada dato se puede pulsar para abrir su panel
/// de detalle, que flota encima de la barra.
pub fn show(
    ui: &mut egui::Ui,
    tree: &Tree,
    general: &ServerBar,
    session: &Session,
    monitor: Option<&Monitor>,
) -> Option<BarRequest> {
    let (config, source) = crate::monitor::hosts::for_session(tree, general, session);
    let font = FontId::proportional(theme::server_bar_font());
    let stats = monitor.and_then(|m| m.stats.as_ref());
    let mut request = None;
    // Panel abierto y dato al que apunta (cada consulta tiene los suyos).
    let ctx = ui.ctx().clone();
    let panels_id = monitor.map(|m| egui::Id::unique("server_bar_panel").with(m.id()));
    let anchor_id = panels_id.map(|id| id.with("ancla"));
    let mut anchors = Anchors {
        open: panels_id.and_then(|id| {
            Panel::ALL
                .into_iter()
                .find(|p| Popup::is_id_open(&ctx, id.with(p.key())))
        }),
        key: anchor_id.and_then(|id| ctx.data(|d| d.get_temp::<Anchor>(id))),
        anchor: None,
        fallback: None,
        clicked: None,
    };
    let rect = ui.max_rect();
    ui.painter()
        .rect_filled(rect, 0.0, ui.visuals().faint_bg_color);
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(6.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            request = gear(ui, &font, tree, session, &source);
            // Lo que pasa de los umbrales, al final y siempre a la vista
            // (fuera de lo que se desplaza); los datos ocupan el resto.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if config.alerts
                    && let (Some(monitor), Some(stats), Some(id)) = (monitor, stats, panels_id)
                {
                    let alerts = crate::monitor::alerts::alerts(stats, &monitor.history, config);
                    if !alerts.is_empty() {
                        let room = (rect.width() * 0.45).max(140.0);
                        let id = id.with("avisos");
                        summary::show(ui, &font, &alerts, config, room, id, &mut anchors);
                    }
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    egui::ScrollArea::horizontal()
                        .id_salt("server_bar_scroll")
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                            ui.horizontal_centered(|ui| {
                                let mut first = true;
                                for item in &config.items {
                                    let panel = Panel::of(*item);
                                    for (index, chip) in
                                        chips(*item, session, stats).iter().enumerate()
                                    {
                                        if !first {
                                            ui.label(RichText::new("·").font(font.clone()).weak());
                                        }
                                        first = false;
                                        let key = Anchor::Chip(*item, index);
                                        let active = anchors.is_active(&key, panel);
                                        let response = chip_ui(
                                            ui,
                                            config,
                                            &font,
                                            chip,
                                            panels_id.is_some(),
                                            active,
                                        );
                                        anchors.note(key, panel, &response);
                                    }
                                }
                                let note = match monitor {
                                    Some(m) if m.stats.is_none() => match &m.error {
                                        Some(error) => Some(trf!(
                                            "Sin datos del servidor: {error}",
                                            error = crate::mask::foreign(error)
                                        )),
                                        None => Some(tr("Consultando el servidor…").to_string()),
                                    },
                                    Some(m) => m.error.as_ref().map(|error| {
                                        trf!(
                                            "Datos sin actualizar: {error}",
                                            error = crate::mask::foreign(error)
                                        )
                                    }),
                                    // Conectando o desconectado: ya lo dice la
                                    // cabecera de la pestaña.
                                    None => None,
                                };
                                if let Some(note) = note {
                                    if !first {
                                        ui.label(RichText::new("·").font(font.clone()).weak());
                                    }
                                    ui.label(RichText::new(note).font(font.clone()).weak());
                                }
                            });
                        });
                });
            });
        },
    );
    if let (Some(monitor), Some(panels_id), Some(anchor_id)) = (monitor, panels_id, anchor_id) {
        let mut open = anchors.open;
        let mut anchor = anchors.anchor;
        // Pulsar un dato abre su panel; pulsarlo otra vez, lo cierra.
        let mut reanchored = false;
        if let Some((key, panel, rect)) = anchors.clicked {
            if open == Some(panel) && anchors.key.as_ref() == Some(&key) {
                Popup::close_id(&ctx, panels_id.with(panel.key()));
                open = None;
            } else {
                // Otro dato del mismo panel (otro disco): se queda abierto y
                // pasa a apuntar a ese.
                reanchored = open == Some(panel);
                if !reanchored {
                    Popup::open_id(&ctx, panels_id.with(panel.key()));
                }
                ctx.data_mut(|d| d.insert_temp(anchor_id, key));
                open = Some(panel);
                anchor = Some(rect);
            }
        }
        if let Some(panel) = open
            && let Some(rect) = anchor.or(anchors.fallback)
        {
            if let Some(kind) = panel.detail()
                && monitor.want_detail(kind)
            {
                // La consulta empieza en la siguiente vuelta.
                ctx.request_repaint();
            }
            let id = panels_id.with(panel.key());
            panels::show(
                &ctx,
                ui.layer_id(),
                id,
                panel,
                rect,
                config,
                session,
                monitor,
            );
            if reanchored {
                // El panel se cierra al pulsar fuera de él; aquí no toca.
                Popup::open_id(&ctx, id);
            }
        }
    }
    request
}

/// El botón ⚙ del principio de la barra: abre la configuración de la barra
/// de este equipo (con el botón derecho, más opciones). Si el equipo no usa
/// la general, se pinta con el color de realce y un punto.
fn gear(
    ui: &mut egui::Ui,
    font: &FontId,
    tree: &Tree,
    session: &Session,
    source: &Source,
) -> Option<BarRequest> {
    let custom = *source != Source::General;
    // (El color de los enlaces: se lee bien en los temas claros y en los oscuros.)
    let accent = ui.visuals().hyperlink_color;
    let mut text = RichText::new("⚙").font(font.clone());
    if custom {
        text = text.color(accent);
    }
    let response = ui.add(egui::Button::new(text).frame(false).small());
    if custom {
        // Una marca en la esquina, separada del dibujo por el color del
        // fondo de la barra.
        let r = response.rect;
        ui.painter().circle(
            egui::pos2(r.right() + 1.0, r.top() + 2.5),
            3.0,
            accent,
            egui::Stroke::new(1.5, ui.visuals().faint_bg_color),
        );
    }
    let hint = match source {
        Source::General => tr("Usa la configuración general").to_string(),
        Source::Host => {
            tr("Esta barra tiene configuración propia, solo para este equipo").to_string()
        }
        Source::Folder { name, .. } => trf!(
            "Esta barra usa la configuración de la carpeta «{carpeta}»",
            carpeta = crate::mask::folder(name)
        ),
    };
    let response = response.on_hover_text(format!(
        "{}\n{hint}\n{}",
        tr("Elegir qué se muestra en esta barra"),
        tr("Botón derecho: más opciones")
    ));
    let mut request = response.clicked().then_some(BarRequest::Configure);
    response.context_menu(|ui| {
        if ui
            .button(tr("Configurar la barra de este equipo…"))
            .clicked()
        {
            request = Some(BarRequest::Configure);
            ui.close();
        }
        if *source == Source::Host {
            // Si su carpeta tiene una, vuelve a la de su carpeta.
            let label = match tree.inherited(tree.parent_of(session.id)).server_bar {
                Some((folder, _)) => trf!(
                    "Volver a la de la carpeta «{carpeta}»",
                    carpeta = crate::mask::folder(&folder)
                ),
                None => tr("Volver a la general").to_string(),
            };
            if ui.button(label).clicked() {
                request = Some(BarRequest::UseInherited);
                ui.close();
            }
        }
        if ui.button(tr("Configuración general…")).clicked() {
            request = Some(BarRequest::General);
            ui.close();
        }
    });
    request
}

/// Dibuja un dato. Si se puede pulsar, se resalta al pasar por encima (y
/// mientras su panel está abierto).
fn chip_ui(
    ui: &mut egui::Ui,
    config: &ServerBar,
    font: &FontId,
    chip: &Chip,
    clickable: bool,
    active: bool,
) -> egui::Response {
    // El fondo va debajo del texto: se reserva su sitio antes de escribirlo.
    let background = ui.painter().add(egui::Shape::Noop);
    let response = ui
        .horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if !chip.label.is_empty() {
                ui.add(
                    egui::Label::new(RichText::new(&chip.label).font(font.clone()).weak())
                        .selectable(false),
                );
            }
            let level = chip.percent.and_then(|p| level_color(config, p));
            let mut value = RichText::new(&chip.value).font(font.clone());
            if let Some(color) = level {
                value = value.color(color);
            }
            ui.add(egui::Label::new(value).selectable(false));
            if config.gauges
                && let Some(percent) = chip.percent
            {
                let size = egui::vec2(34.0, (font.size * 0.45).clamp(4.0, 10.0));
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                let painter = ui.painter();
                painter.rect_filled(rect, 2.0, ui.visuals().widgets.inactive.bg_fill);
                let mut fill = rect;
                fill.set_width(rect.width() * percent / 100.0);
                painter.rect_filled(fill, 2.0, level.unwrap_or_else(theme::ok_color));
            }
        })
        .response;
    if !clickable {
        return if chip.hover.is_empty() {
            response
        } else {
            response.on_hover_text(&chip.hover)
        };
    }
    let response = response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.hovered() || active {
        let fill = if active {
            ui.visuals().widgets.active.weak_bg_fill
        } else {
            ui.visuals().widgets.hovered.weak_bg_fill
        };
        ui.painter().set(
            background,
            egui::epaint::RectShape::filled(response.rect.expand2(egui::vec2(3.0, 1.0)), 3.0, fill),
        );
    }
    let hint = tr("Pulsa para ver el detalle");
    if chip.hover.is_empty() {
        response.on_hover_text(hint)
    } else {
        response.on_hover_text(format!("{}\n\n{hint}", chip.hover))
    }
}
