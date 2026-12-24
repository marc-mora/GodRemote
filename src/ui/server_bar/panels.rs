//! Paneles de detalle de la barra de información del servidor. Al pulsar un
//! dato de la barra se abre, flotando encima de ella y apuntando al dato con
//! una flecha, un panel con su detalle: la tabla de discos, los procesos que
//! más gastan, el uso de cada núcleo, el tráfico de cada interfaz… Se
//! actualiza con cada muestra y se cierra al pulsar fuera o con Escape.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align2, Color32, FontId, Id, Pos2, Rect, Sense, Shape, Stroke, TextStyle, Ui, pos2, vec2,
};

use super::level_color;
use crate::i18n::{decimal, tr};
use crate::mask::{self, Kind};
use crate::model::Session;
use crate::monitor::{
    BarItem, Detail, DetailKind, Disk, HISTORY, MAX_LOGINS, Monitor, Point, ServerBar, Stats,
    format_kb, format_rate, format_uptime,
};
use crate::theme;
use crate::ui::util;
use crate::{mark, trf};

/// Panel de detalle de un dato de la barra.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Panel {
    System,
    Cpu,
    Memory,
    Disks,
    Network,
    Users,
    Processes,
}

impl Panel {
    pub(super) const ALL: [Panel; 7] = [
        Panel::System,
        Panel::Cpu,
        Panel::Memory,
        Panel::Disks,
        Panel::Network,
        Panel::Users,
        Panel::Processes,
    ];

    /// El panel que abre cada dato de la barra.
    pub(super) fn of(item: BarItem) -> Self {
        match item {
            BarItem::Load | BarItem::Cpu => Panel::Cpu,
            BarItem::Memory | BarItem::Swap => Panel::Memory,
            BarItem::Disk => Panel::Disks,
            BarItem::Network => Panel::Network,
            BarItem::Users => Panel::Users,
            BarItem::Processes => Panel::Processes,
            BarItem::Name
            | BarItem::Host
            | BarItem::Target
            | BarItem::Ip
            | BarItem::Os
            | BarItem::Kernel
            | BarItem::Uptime
            | BarItem::Time => Panel::System,
        }
    }

    /// Lo que hay que pedir aparte al servidor mientras está abierto.
    pub(super) fn detail(self) -> Option<DetailKind> {
        match self {
            Panel::System => Some(DetailKind::System),
            Panel::Cpu => Some(DetailKind::Cpu),
            Panel::Disks => Some(DetailKind::Disks),
            Panel::Users => Some(DetailKind::Users),
            Panel::Processes => Some(DetailKind::Processes),
            // Lo da la consulta de la barra.
            Panel::Memory | Panel::Network => None,
        }
    }

    /// Nombre fijo (sin traducir) para los identificadores de egui.
    pub(super) fn key(self) -> &'static str {
        match self {
            Panel::System => "sistema",
            Panel::Cpu => "cpu",
            Panel::Memory => "memoria",
            Panel::Disks => "discos",
            Panel::Network => "red",
            Panel::Users => "usuarios",
            Panel::Processes => "procesos",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Panel::System => tr("Sistema"),
            Panel::Cpu => tr("CPU y carga"),
            Panel::Memory => tr("Memoria"),
            Panel::Disks => tr("Discos"),
            Panel::Network => tr("Red"),
            Panel::Users => tr("Usuarios conectados"),
            Panel::Processes => tr("Procesos"),
        }
    }
}

/// Lo que necesita un panel para dibujarse.
struct View<'a> {
    id: Id,
    config: &'a ServerBar,
    session: &'a Session,
    monitor: &'a Monitor,
    stats: Option<&'a Stats>,
    /// Alto máximo del cuerpo del panel (lo que se desplaza si no cabe),
    /// para que el panel quepa entero encima de la barra.
    limit: f32,
}

impl View<'_> {
    /// Alto máximo de las filas de la tabla principal de un panel: lo que
    /// deja el cuerpo quitando el título, los títulos de las columnas y las
    /// notas, y nunca tanto como para tapar el terminal sin necesidad.
    fn table_height(&self) -> f32 {
        (self.limit - 100.0).clamp(60.0, 420.0)
    }
}

/// Ancho de las gráficas y de los paneles sin tabla.
const WIDTH: f32 = 440.0;
/// Separación entre el panel y el dato al que apunta (ahí va la flecha).
const GAP: f32 = 10.0;

/// Dibuja el panel `panel`, anclado al dato de la barra que ocupa `anchor`.
/// Si está cerrado (en la memoria de egui), no dibuja nada.
#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    ctx: &egui::Context,
    layer: egui::LayerId,
    id: Id,
    panel: Panel,
    anchor: Rect,
    config: &ServerBar,
    session: &Session,
    monitor: &Monitor,
) {
    // Lo que cabe encima del dato; el cuerpo, sin el pie ni el marco.
    let room = anchor.top() - ctx.content_rect().top() - GAP - 4.0;
    let view = View {
        id,
        config,
        session,
        monitor,
        stats: monitor.stats.as_ref(),
        limit: (room - 60.0).max(100.0),
    };
    let frame =
        egui::Frame::popup(&ctx.global_style()).inner_margin(egui::Margin::symmetric(12, 10));
    let (fill, stroke) = (frame.fill, frame.stroke);
    let shown = egui::Popup::new(id, ctx.clone(), anchor, layer)
        .open_memory(None)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::TOP)
        .align_alternatives(&[egui::RectAlign::TOP_START, egui::RectAlign::TOP_END])
        .gap(GAP)
        .frame(frame)
        .show(|ui| body(ui, panel, &view));
    if let Some(shown) = shown {
        // Si el contenido cambia de tamaño (llega el detalle), la posición
        // se calcula con el tamaño anterior: otra pasada lo coloca bien.
        let size_id = id.with("tamaño");
        let size = shown.response.rect.size();
        if ctx.data(|d| d.get_temp::<egui::Vec2>(size_id)) != Some(size) {
            ctx.data_mut(|d| d.insert_temp(size_id, size));
            ctx.request_repaint();
        }
        arrow(
            &ctx.layer_painter(shown.response.layer_id),
            shown.response.rect,
            anchor,
            fill,
            stroke,
        );
    }
}

/// La flecha del panel hacia el dato, si el panel ha quedado encima.
fn arrow(painter: &egui::Painter, panel: Rect, anchor: Rect, fill: Color32, stroke: Stroke) {
    const HALF: f32 = 8.0;
    if panel.bottom() > anchor.top() || panel.width() < 4.0 * HALF {
        return;
    }
    let x = anchor
        .center()
        .x
        .clamp(panel.left() + 2.0 * HALF, panel.right() - 2.0 * HALF);
    // La base tapa el borde del marco; la punta queda cerca del dato.
    let y = panel.bottom() - stroke.width - 0.5;
    let tip = pos2(x, (panel.bottom() + GAP - 2.0).min(anchor.top()));
    let (left, right) = (pos2(x - HALF, y), pos2(x + HALF, y));
    painter.add(Shape::convex_polygon(
        vec![left, right, tip],
        fill,
        Stroke::NONE,
    ));
    painter.line_segment([left, tip], stroke);
    painter.line_segment([right, tip], stroke);
}

fn body(ui: &mut Ui, panel: Panel, view: &View) {
    ui.set_max_width(720.0);
    let copy = egui::ScrollArea::vertical()
        .id_salt(view.id.with("cuerpo"))
        .max_height(view.limit)
        .auto_shrink([true, true])
        .show(ui, |ui| match panel {
            Panel::System => system(ui, view),
            Panel::Cpu => cpu(ui, view),
            Panel::Memory => memory(ui, view),
            Panel::Disks => disks(ui, view),
            Panel::Network => network(ui, view),
            Panel::Users => users(ui, view),
            Panel::Processes => processes(ui, view),
        })
        .inner;
    ui.add_space(4.0);
    footer(ui, view, copy);
}

/// Título del panel, con lo que se quiera a su derecha.
fn title(ui: &mut Ui, panel: Panel, extra: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.strong(panel.title());
        ui.add_space(10.0);
        extra(ui);
    });
    ui.add_space(4.0);
}

/// Pie: copiar el detalle y cada cuánto se actualiza.
fn footer(ui: &mut Ui, view: &View, copy: Option<String>) {
    ui.horizontal(|ui| {
        if let Some(text) = copy {
            let copied = view.id.with("copiado");
            let recent = ui
                .data(|d| d.get_temp::<Instant>(copied))
                .is_some_and(|at| at.elapsed() < Duration::from_millis(1500));
            let label = if recent {
                tr("✔ Copiado")
            } else {
                tr("📋 Copiar")
            };
            if ui
                .button(label)
                .on_hover_text(tr(
                    "Copia el detalle al portapapeles como texto separado por tabuladores",
                ))
                .clicked()
            {
                ui.ctx().copy_text(text);
                ui.data_mut(|d| d.insert_temp(copied, Instant::now()));
                ui.ctx().request_repaint_after(Duration::from_millis(1600));
            }
        }
        ui.weak(trf!("Se actualiza cada {n} s", n = view.monitor.interval()));
    });
}

/// Lo que aún no ha llegado.
fn waiting(ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.weak(tr("Consultando el servidor…"));
    });
}

fn unavailable(ui: &mut Ui) {
    ui.weak(tr("No disponible en este servidor"));
}

/// El detalle pedido al servidor; mientras no llega, o si falla, lo dice.
fn detail<'a>(ui: &mut Ui, view: &View<'a>, kind: DetailKind) -> Option<&'a Detail> {
    let probe = view.monitor.detail(kind);
    let detail = probe.and_then(|p| p.detail.as_ref());
    match (probe.and_then(|p| p.error.as_deref()), detail) {
        (Some(error), Some(_)) => {
            ui.colored_label(
                theme::warn_color(),
                trf!(
                    "Datos sin actualizar: {error}",
                    error = mask::foreign(error)
                ),
            );
        }
        (Some(error), None) => {
            ui.colored_label(
                theme::error_color(),
                trf!(
                    "Sin datos del servidor: {error}",
                    error = mask::foreign(error)
                ),
            );
        }
        (None, None) => waiting(ui),
        (None, Some(_)) => {}
    }
    detail
}

/// Pares «dato: valor» en dos columnas; los valores se pueden seleccionar
/// para copiarlos. Devuelve el texto para copiar.
///
/// Con el modo presentación los valores se **pintan** tapados (véase
/// `crate::mask`), pero el texto que se devuelve para copiar lleva los de
/// verdad: quien copia quiere los datos buenos.
fn facts(ui: &mut Ui, id: Id, rows: &[(&str, String)]) -> String {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([14.0, 4.0])
        .show(ui, |ui| {
            for (label, value) in rows {
                ui.weak(*label);
                let shown = mask::names(value).into_owned();
                ui.add(egui::Label::new(shown).selectable(true).truncate());
                ui.end_row();
            }
        });
    rows.iter()
        .map(|(label, value)| format!("{label}\t{}", tsv_cell(value)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn tsv_cell(text: &str) -> String {
    text.replace(['\t', '\n', '\r'], " ")
}

fn percent_of(used: u64, total: u64) -> f32 {
    used as f32 * 100.0 / total.max(1) as f32
}

/// Porcentaje con un decimal.
fn percent1(value: f32) -> String {
    trf!("{n} %", n = decimal(f64::from(value), 1))
}

/// Color de un porcentaje según los umbrales de la barra.
fn level(view: &View, percent: f32) -> Option<Color32> {
    level_color(view.config, percent)
}

// --- Tablas ---------------------------------------------------------------

/// Columna de una tabla.
struct Column {
    title: String,
    /// Números: alineados a la derecha y, al ordenar, de mayor a menor.
    numeric: bool,
    /// Ancho máximo: lo que no quepa se corta con «…».
    max: f32,
    hover: Option<&'static str>,
}

fn column(title: &str, numeric: bool, max: f32) -> Column {
    Column {
        title: title.to_string(),
        numeric,
        max,
        hover: None,
    }
}

/// Valor por el que se ordena una celda.
#[derive(Debug, Clone, PartialEq)]
enum Key {
    Number(f64),
    Text(String),
}

impl Key {
    fn compare(&self, other: &Key) -> Ordering {
        match (self, other) {
            (Key::Number(a), Key::Number(b)) => a.total_cmp(b),
            (Key::Text(a), Key::Text(b)) => a.cmp(b),
            (Key::Number(_), Key::Text(_)) => Ordering::Less,
            (Key::Text(_), Key::Number(_)) => Ordering::Greater,
        }
    }
}

struct Cell {
    text: String,
    /// Con el modo presentación, lo que se pinta en su lugar (se copia el
    /// texto de verdad, como en [`facts`]).
    hidden: Option<String>,
    color: Option<Color32>,
    key: Key,
    /// Marca de color delante (los discos que vigila la barra).
    mark: bool,
}

impl Cell {
    fn text(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            key: Key::Text(text.to_lowercase()),
            text,
            hidden: None,
            color: None,
            mark: false,
        }
    }

    /// Un texto que hay que tapar con el modo presentación, como diga `hide`.
    fn masked(text: &str, hide: impl FnOnce(&str) -> Cow<'_, str>) -> Self {
        let mut cell = Self::text(text);
        if mask::on() {
            cell.hidden = Some(hide(text).into_owned());
        }
        cell
    }

    /// Lo que se pinta.
    fn shown(&self) -> &str {
        self.hidden.as_deref().unwrap_or(&self.text)
    }

    fn number(text: impl Into<String>, value: f64) -> Self {
        Self {
            text: text.into(),
            hidden: None,
            color: None,
            key: Key::Number(value),
            mark: false,
        }
    }

    fn color(mut self, color: Option<Color32>) -> Self {
        self.color = color;
        self
    }

    fn mark(mut self, mark: bool) -> Self {
        self.mark = mark;
        self
    }
}

/// Filas que se dibujan como mucho (las demás, con el filtro).
const MAX_ROWS: usize = 1000;

/// Dibuja una tabla que se ordena al pulsar los títulos (otra vez, al
/// revés). Devuelve su texto separado por tabuladores, en el orden en que
/// se ve.
fn table(
    ui: &mut Ui,
    id: Id,
    columns: &[Column],
    mut rows: Vec<Vec<Cell>>,
    max_height: f32,
) -> String {
    rows.truncate(MAX_ROWS);
    let sort_id = id.with("orden");
    let sort = ui
        .data(|d| d.get_temp::<(usize, bool)>(sort_id))
        .filter(|(column, _)| *column < columns.len());
    if let Some((column, descending)) = sort {
        rows.sort_by(|a, b| {
            let order = a[column].key.compare(&b[column].key);
            if descending { order.reverse() } else { order }
        });
    }

    let font = TextStyle::Body.resolve(ui.style());
    let pad = 7.0;
    let mark_width = 12.0;
    let row_height = ui.text_style_height(&TextStyle::Body) + 9.0;
    let text_color = ui.visuals().text_color();
    let strong = ui.visuals().strong_text_color();
    let line = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let hover_fill = ui.visuals().widgets.hovered.weak_bg_fill;
    let accent = ui.visuals().selection.bg_fill;

    // Cada columna, tan ancha como su texto más largo (con un tope).
    let widths: Vec<f32> = {
        let painter = ui.painter();
        let measure = |text: &str| {
            painter
                .layout_no_wrap(text.to_string(), font.clone(), text_color)
                .size()
                .x
        };
        columns
            .iter()
            .enumerate()
            .map(|(c, column)| {
                let mut width = measure(&column.title) + 18.0;
                for row in rows.iter().take(300) {
                    let mark = if row[c].mark { mark_width } else { 0.0 };
                    width = width.max(measure(row[c].shown()) + mark);
                }
                (width + 2.0 * pad).min(column.max)
            })
            .collect()
    };
    let total: f32 = widths.iter().sum();
    // Recuadro de cada celda de una fila.
    let cells = |row: Rect| {
        let (mut x, top) = (row.left(), row.top());
        widths
            .iter()
            .map(|w| {
                let rect = Rect::from_min_size(pos2(x, top), vec2(*w, row_height));
                x += w;
                rect
            })
            .collect::<Vec<Rect>>()
    };

    // Títulos.
    let (header, _) = ui.allocate_exact_size(vec2(total, row_height), Sense::hover());
    let mut new_sort = sort;
    for (c, rect) in cells(header).into_iter().enumerate() {
        let column = &columns[c];
        let hint = match column.hover {
            Some(hover) => format!("{}\n{}", tr(hover), tr("Ordenar por esta columna")),
            None => tr("Ordenar por esta columna").to_string(),
        };
        let response = ui
            .interact(rect, id.with(("titulo", c)), Sense::click())
            .on_hover_text(hint);
        if response.hovered() {
            ui.painter().rect_filled(rect, 2.0, hover_fill);
        }
        if response.clicked() {
            new_sort = match sort {
                Some((s, descending)) if s == c => Some((c, !descending)),
                _ => Some((c, column.numeric)),
            };
        }
        let arrow = match sort {
            Some((s, true)) if s == c => " ⬇",
            Some((s, false)) if s == c => " ⬆",
            _ => "",
        };
        paint_cell(
            ui.painter(),
            rect,
            &format!("{}{arrow}", column.title),
            strong,
            column.numeric,
            &font,
            pad,
        );
    }
    ui.painter()
        .hline(header.x_range(), header.bottom(), Stroke::new(1.0, line));
    if new_sort != sort
        && let Some(new_sort) = new_sort
    {
        ui.data_mut(|d| d.insert_temp(sort_id, new_sort));
    }

    // Filas.
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical()
            .id_salt(id.with("filas"))
            .max_height(max_height)
            .auto_shrink([true, true])
            .show_rows(ui, row_height, rows.len(), |ui, range| {
                for i in range {
                    let row = &rows[i];
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(total, row_height), Sense::hover());
                    if response.hovered() {
                        ui.painter().rect_filled(rect, 0.0, hover_fill);
                    }
                    let mut cut = vec![];
                    for (c, cell_rect) in cells(rect).into_iter().enumerate() {
                        let cell = &row[c];
                        let mut text_rect = cell_rect;
                        if cell.mark {
                            let center = pos2(cell_rect.left() + pad + 3.0, cell_rect.center().y);
                            ui.painter().circle_filled(center, 3.5, accent);
                            text_rect.min.x += mark_width;
                        }
                        let color = cell.color.unwrap_or(text_color);
                        if paint_cell(
                            ui.painter(),
                            text_rect,
                            cell.shown(),
                            color,
                            columns[c].numeric,
                            &font,
                            pad,
                        ) {
                            cut.push(format!("{}: {}", columns[c].title, cell.shown()));
                        }
                    }
                    ui.painter().hline(
                        rect.x_range(),
                        rect.bottom() - 0.5,
                        Stroke::new(1.0, line.gamma_multiply(0.5)),
                    );
                    if !cut.is_empty() {
                        response.on_hover_text(cut.join("\n"));
                    }
                }
            });
    });

    let mut text = columns
        .iter()
        .map(|c| c.title.as_str())
        .collect::<Vec<_>>()
        .join("\t");
    for row in &rows {
        text.push('\n');
        let cells: Vec<String> = row.iter().map(|c| tsv_cell(&c.text)).collect();
        text.push_str(&cells.join("\t"));
    }
    text
}

/// Escribe el texto de una celda, cortado con «…» si no cabe. Devuelve
/// `true` si se ha cortado.
fn paint_cell(
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    color: Color32,
    right: bool,
    font: &FontId,
    pad: f32,
) -> bool {
    let room = (rect.width() - 2.0 * pad).max(8.0);
    let full = painter.layout_no_wrap(text.to_string(), font.clone(), color);
    let cut = full.size().x > room + 0.5;
    let galley = if cut {
        let mut job = LayoutJob::simple_singleline(text.to_string(), font.clone(), color);
        job.wrap = TextWrapping {
            max_width: room,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        painter.layout_job(job)
    } else {
        full
    };
    let x = if right {
        rect.right() - pad - galley.size().x
    } else {
        rect.left() + pad
    };
    let at = pos2(x, rect.center().y - galley.size().y / 2.0);
    painter.with_clip_rect(rect).galley(at, galley, color);
    cut
}

// --- Gráficas y barras ----------------------------------------------------

/// Una serie de una gráfica.
struct Series<'a> {
    name: &'a str,
    color: Color32,
    value: &'a dyn Fn(&Point) -> Option<f32>,
}

/// Gráfica de los últimos minutos con las muestras de la barra. `top`: el
/// valor de arriba (si no, lo mayor visto); `label` escribe ese valor.
fn graph(
    ui: &mut Ui,
    view: &View,
    series: &[Series],
    top: Option<f32>,
    label: &dyn Fn(f32) -> String,
) {
    let history = &view.monitor.history;
    let now = Instant::now();
    let seen = series
        .iter()
        .flat_map(|s| history.iter().filter_map(|p| (s.value)(p)))
        .filter(|v| v.is_finite())
        .fold(0.0f32, f32::max);
    let top = top.unwrap_or(seen * 1.15).max(f32::EPSILON);
    let (rect, _) = ui.allocate_exact_size(vec2(WIDTH, 64.0), Sense::hover());
    let painter = ui.painter();
    let line = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let weak = ui.visuals().weak_text_color();
    let small = FontId::proportional(ui.text_style_height(&TextStyle::Small).max(9.0));
    painter.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
    // El borde la separa del fondo del panel en los temas claros.
    painter.rect_stroke(rect, 3.0, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    painter.hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, line.gamma_multiply(0.6)),
    );
    // Entre dos muestras seguidas no hay más que un intervalo: más que eso
    // es un hueco (la consulta se cortó).
    let max_gap = Duration::from_secs(u64::from(view.monitor.interval()) * 3 + 5);
    let window = HISTORY.as_secs_f32();
    let inner = rect.shrink2(vec2(1.0, 3.0));
    let mut any = false;
    for s in series {
        let mut lines: Vec<Vec<Pos2>> = vec![];
        let mut last: Option<Instant> = None;
        for point in history {
            let age = now.duration_since(point.at).as_secs_f32();
            let Some(value) = (s.value)(point).filter(|v| v.is_finite() && age <= window) else {
                last = None;
                continue;
            };
            let pos = pos2(
                inner.right() - age / window * inner.width(),
                inner.bottom() - (value / top).clamp(0.0, 1.0) * inner.height(),
            );
            match (lines.last_mut(), last) {
                (Some(line), Some(before)) if point.at.duration_since(before) <= max_gap => {
                    line.push(pos)
                }
                _ => lines.push(vec![pos]),
            }
            last = Some(point.at);
        }
        for points in lines {
            any = true;
            if points.len() == 1 {
                painter.circle_filled(points[0], 1.5, s.color);
            } else {
                painter.add(Shape::line(points, Stroke::new(1.5, s.color)));
            }
        }
    }
    if any {
        painter.text(
            rect.left_top() + vec2(4.0, 2.0),
            Align2::LEFT_TOP,
            label(top),
            small.clone(),
            weak,
        );
        painter.text(
            rect.left_bottom() + vec2(4.0, -2.0),
            Align2::LEFT_BOTTOM,
            trf!("hace {n} min", n = HISTORY.as_secs() / 60),
            small,
            weak,
        );
    } else {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            tr("Aún no hay muestras"),
            small,
            weak,
        );
    }
    // Leyenda.
    ui.horizontal(|ui| {
        for s in series {
            let (swatch, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            ui.painter().rect_filled(swatch, 2.0, s.color);
            ui.weak(s.name);
            ui.add_space(8.0);
        }
    });
}

/// Barra horizontal hecha de tramos (fracción del total, color).
fn meter(ui: &mut Ui, width: f32, height: f32, parts: &[(f32, Color32)]) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, ui.visuals().widgets.inactive.bg_fill);
    let mut x = rect.left();
    for (fraction, color) in parts {
        let w = rect.width() * fraction.clamp(0.0, 1.0);
        let part = Rect::from_min_max(
            pos2(x, rect.top()),
            pos2((x + w).min(rect.right()), rect.bottom()),
        );
        painter.rect_filled(part, 2.0, *color);
        x += w;
    }
}

/// Cuadradito de color y texto (la leyenda de una barra).
fn swatch(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter().rect_filled(rect, 2.0, color);
}

fn accent(ui: &Ui) -> Color32 {
    ui.visuals().selection.bg_fill
}

// --- Cada panel -----------------------------------------------------------

fn system(ui: &mut Ui, view: &View) -> Option<String> {
    title(ui, Panel::System, |_| {});
    let detail = detail(ui, view, DetailKind::System);
    let mut rows: Vec<(&str, String)> = vec![
        (tr("Sesión"), view.session.display_name()),
        (tr("Conexión"), view.session.target()),
    ];
    if let Some(s) = view.stats {
        // (Puede no ser el que tiene en el árbol.)
        mask::learn_name(Kind::Host, &s.host);
        rows.push((tr("Nombre del servidor"), s.host.clone()));
        rows.push((tr("Sistema operativo"), s.os.clone()));
        let kernel = if s.arch.is_empty() {
            s.kernel.clone()
        } else {
            format!("{} ({})", s.kernel, s.arch)
        };
        rows.push(("Kernel", kernel));
        if let Some(d) = detail {
            rows.push((tr("Versión del kernel"), d.kernel_version.clone()));
        }
        // Modelo y núcleos en una línea, para que el panel quepa mejor.
        let model = detail.map(|d| d.cpu_model.as_str()).unwrap_or("");
        let cores = s.cores.map(|c| trf!("{c} núcleo(s)", c));
        let processor = match (model.is_empty(), cores) {
            (false, Some(cores)) => format!("{model} · {cores}"),
            (true, Some(cores)) => cores,
            (_, None) => model.to_string(),
        };
        rows.push((tr("Procesador"), processor));
        if let Some((_, total)) = s.memory {
            rows.push((tr("Memoria"), format_kb(total)));
        }
        if let Some(up) = s.uptime_secs {
            rows.push((tr("Encendido"), format_uptime(up)));
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            if let Some(boot) = now.checked_sub(up).and_then(|b| i64::try_from(b).ok()) {
                rows.push((tr("Arrancó (hora de este equipo)"), util::format_time(boot)));
            }
        }
        rows.push((tr("Hora del servidor"), s.time.clone()));
        let listed = detail.is_some_and(|d| !d.addresses.is_empty());
        if !listed && !s.ips.is_empty() {
            rows.push((tr("Direcciones IP"), s.ips.join(", ")));
        }
    }
    rows.retain(|(_, value)| !value.trim().is_empty());
    let mut text = facts(ui, view.id.with("datos"), &rows);

    if let Some(d) = detail.filter(|d| !d.addresses.is_empty()) {
        ui.add_space(8.0);
        ui.strong(tr("Direcciones IP"));
        let columns = [
            column(tr("Interfaz"), false, 160.0),
            column(tr("Dirección"), false, 320.0),
            column(tr("Tipo"), false, 80.0),
            column(tr("Ámbito"), false, 100.0),
        ];
        let rows = d
            .addresses
            .iter()
            .map(|a| {
                vec![
                    Cell::masked(&a.interface, mask::names),
                    Cell::masked(&a.address, mask::names),
                    Cell::text(if a.ipv6 { "IPv6" } else { "IPv4" }),
                    Cell::text(&a.scope),
                ]
            })
            .collect();
        let addresses = table(
            ui,
            view.id.with("ips"),
            &columns,
            rows,
            view.table_height().min(160.0),
        );
        text.push_str("\n\n");
        text.push_str(&addresses);
    }
    Some(text)
}

fn cpu(ui: &mut Ui, view: &View) -> Option<String> {
    title(ui, Panel::Cpu, |_| {});
    let detail = detail(ui, view, DetailKind::Cpu);
    let s = view.stats?;
    let cores = s
        .cores
        .or(detail.map(|d| d.core_count as u32).filter(|n| *n > 0));
    let load = s.load.or(detail.and_then(|d| d.load));
    let mut rows: Vec<(&str, String)> = vec![];
    if let Some(cpu) = s.cpu {
        rows.push((tr("Uso de CPU"), percent1(cpu)));
    }
    if let Some(d) = detail.filter(|d| !d.cpu_model.is_empty()) {
        rows.push((tr("Procesador"), d.cpu_model.clone()));
    }
    if let Some(cores) = cores {
        rows.push((tr("Núcleos"), cores.to_string()));
    }
    if let Some(l) = load {
        rows.push((
            tr("Carga media"),
            trf!(
                "{uno} · {cinco} · {quince} (1, 5 y 15 min)",
                uno = decimal(f64::from(l[0]), 2),
                cinco = decimal(f64::from(l[1]), 2),
                quince = decimal(f64::from(l[2]), 2)
            ),
        ));
        if let Some(cores) = cores.filter(|c| *c > 0) {
            rows.push((
                tr("Carga por núcleo"),
                percent1(l[0] * 100.0 / cores as f32),
            ));
        }
    }
    if rows.is_empty() {
        unavailable(ui);
        return None;
    }
    let mut text = facts(ui, view.id.with("datos"), &rows);

    ui.add_space(6.0);
    if s.cpu.is_some() || view.monitor.history.iter().any(|p| p.cpu.is_some()) {
        graph(
            ui,
            view,
            &[Series {
                name: tr("Uso de CPU"),
                color: accent(ui),
                value: &|p: &Point| p.cpu,
            }],
            Some(100.0),
            &|top| util::percent(top),
        );
    }
    if load.is_some() && view.monitor.history.iter().any(|p| p.load.is_some()) {
        let seen = view
            .monitor
            .history
            .iter()
            .filter_map(|p| p.load)
            .fold(0.0f32, f32::max);
        let top = (cores.unwrap_or(1).max(1) as f32).max(seen) * 1.1;
        graph(
            ui,
            view,
            &[Series {
                name: tr("Carga (1 min)"),
                color: theme::warn_color(),
                value: &|p: &Point| p.load,
            }],
            Some(top),
            &|top| decimal(f64::from(top), 1),
        );
    }

    // Uso de cada núcleo.
    if let Some(d) = detail {
        ui.add_space(6.0);
        if !d.cores.is_empty() {
            ui.strong(tr("Uso por núcleo"));
            let shown = &d.cores[..d.cores.len().min(256)];
            let per_row = if shown.len() > 16 { 4 } else { 2 };
            egui::Grid::new(view.id.with("nucleos"))
                .num_columns(per_row * 3)
                .spacing([6.0, 3.0])
                .show(ui, |ui| {
                    for (row, chunk) in shown.chunks(per_row).enumerate() {
                        for (i, usage) in chunk.iter().enumerate() {
                            ui.weak((row * per_row + i).to_string());
                            let color = level(view, *usage).unwrap_or_else(theme::ok_color);
                            meter(ui, 70.0, 8.0, &[(usage / 100.0, color)]);
                            ui.label(util::percent(*usage));
                        }
                        ui.end_row();
                    }
                });
            if d.cores.len() > shown.len() {
                ui.weak(trf!("y {n} más", n = d.cores.len() - shown.len()));
            }
            text.push_str("\n\n");
            for (i, usage) in d.cores.iter().enumerate() {
                text.push_str(&format!("cpu{i}\t{}\n", util::percent(*usage)));
            }
        } else if d.core_count > 0 {
            ui.weak(tr("Midiendo el uso de cada núcleo…"));
        } else {
            // Sin /proc/stat (macOS, BSD).
            ui.weak(tr(
                "El uso de cada núcleo no está disponible en este servidor",
            ));
        }
    }
    Some(text)
}

fn memory(ui: &mut Ui, view: &View) -> Option<String> {
    title(ui, Panel::Memory, |_| {});
    let Some(s) = view.stats else {
        waiting(ui);
        return None;
    };
    let Some(m) = s.memory_info else {
        unavailable(ui);
        return None;
    };
    let used = m.total - m.available;
    let free = m.free.min(m.available);
    let reclaimable = m.available - free;
    let used_percent = percent_of(used, m.total);
    let used_color = level(view, used_percent).unwrap_or_else(|| accent(ui));
    let cache_color = accent(ui).gamma_multiply(0.35);
    let total = m.total.max(1) as f32;
    meter(
        ui,
        WIDTH,
        14.0,
        &[
            (used as f32 / total, used_color),
            (reclaimable as f32 / total, cache_color),
        ],
    );
    ui.add_space(4.0);
    let rows = [
        (
            Some(used_color),
            tr("En uso"),
            format!("{} ({})", format_kb(used), util::percent(used_percent)),
        ),
        (
            Some(cache_color),
            tr("Caché que se puede liberar"),
            format_kb(reclaimable),
        ),
        (None, tr("Libre"), format_kb(free)),
        (None, tr("Disponible"), format_kb(m.available)),
        (None, tr("Búferes y caché"), format_kb(m.buffers + m.cached)),
        (None, tr("Total"), format_kb(m.total)),
    ];
    egui::Grid::new(view.id.with("datos"))
        .num_columns(3)
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            for (color, label, value) in &rows {
                match color {
                    Some(color) => swatch(ui, *color),
                    None => {
                        ui.label("");
                    }
                }
                ui.weak(*label);
                ui.add(egui::Label::new(value).selectable(true));
                ui.end_row();
            }
        });
    let mut text: Vec<String> = rows
        .iter()
        .map(|(_, label, value)| format!("{label}\t{value}"))
        .collect();

    ui.add_space(6.0);
    match s.swap {
        Some((used, total)) => {
            let percent = percent_of(used, total);
            ui.horizontal(|ui| {
                ui.weak(tr("Intercambio (swap)"));
                let value = format!(
                    "{} / {} ({})",
                    format_kb(used),
                    format_kb(total),
                    util::percent(percent)
                );
                ui.label(&value);
                text.push(format!("{}\t{value}", tr("Intercambio (swap)")));
            });
            let color = level(view, percent).unwrap_or_else(theme::ok_color);
            meter(ui, WIDTH, 8.0, &[(percent / 100.0, color)]);
        }
        None => {
            ui.weak(tr("Sin intercambio (swap)"));
        }
    }
    ui.add_space(6.0);
    let series = [
        Series {
            name: tr("Memoria"),
            color: accent(ui),
            value: &|p: &Point| p.memory,
        },
        Series {
            name: tr("Intercambio (swap)"),
            color: theme::warn_color(),
            value: &|p: &Point| p.swap,
        },
    ];
    // Sin intercambio, solo la memoria.
    let shown = if s.swap.is_some() { 2 } else { 1 };
    graph(ui, view, &series[..shown], Some(100.0), &|top| {
        util::percent(top)
    });
    Some(text.join("\n"))
}

/// Filtro de la tabla de discos (se recuerda mientras dura la sesión).
#[derive(Clone)]
struct DiskFilter {
    text: String,
    only_disks: bool,
}

fn disks(ui: &mut Ui, view: &View) -> Option<String> {
    let filter_id = view.id.with("filtro");
    let mut filter = ui
        .data(|d| d.get_temp::<DiskFilter>(filter_id))
        .unwrap_or(DiskFilter {
            text: String::new(),
            only_disks: true,
        });
    title(ui, Panel::Disks, |ui| {
        ui.label("🔍");
        let field = ui.add(
            egui::TextEdit::singleline(&mut filter.text)
                .id(view.id.with("filtro_texto"))
                .desired_width(140.0)
                .hint_text(tr("Filtrar…")),
        );
        util::hover_unless_typing(
            field,
            tr(
                "Muestra solo los que lleven este texto en el punto de montaje, el dispositivo o el tipo",
            ),
        );
        ui.checkbox(&mut filter.only_disks, tr("Solo discos"))
            .on_hover_text(tr(
                "Oculta lo que no es un disco que se llene con el uso: tmpfs, overlay, squashfs, \
                 los de solo lectura… (los que vigila la barra se ven siempre)",
            ));
    });
    ui.data_mut(|d| d.insert_temp(filter_id, filter.clone()));
    let detail = detail(ui, view, DetailKind::Disks);
    let watched: Vec<&str> = view
        .stats
        .map(|s| s.disks.iter().map(|d| d.mount.as_str()).collect())
        .unwrap_or_default();
    // Hasta que llega la lista completa, los que vigila la barra.
    let all: &[Disk] = match (detail, view.stats) {
        (Some(d), _) if !d.disks.is_empty() => &d.disks,
        (_, Some(s)) => &s.disks,
        _ => &[],
    };
    if detail.is_some() && all.is_empty() {
        unavailable(ui);
        return None;
    }
    let needle = filter.text.trim().to_lowercase();
    let shown: Vec<&Disk> = all
        .iter()
        .filter(|d| {
            let watched = watched.contains(&d.mount.as_str());
            (!filter.only_disks || watched || crate::dashboard::is_real_disk(d))
                && (needle.is_empty()
                    || [&d.mount, &d.filesystem, &d.kind]
                        .iter()
                        .any(|t| t.to_lowercase().contains(&needle)))
        })
        .collect();
    let columns = [
        column(tr("Montaje"), false, 220.0),
        column(tr("Uso"), true, 90.0),
        column(tr("Usado"), true, 110.0),
        column(tr("Libre"), true, 110.0),
        column(tr("Total"), true, 110.0),
        column(tr("Dispositivo"), false, 220.0),
        column(tr("Tipo"), false, 120.0),
    ];
    let rows = shown
        .iter()
        .map(|d| {
            let percent = d.used_percent();
            let kind = if d.read_only && !d.kind.is_empty() {
                format!("{} (ro)", d.kind)
            } else {
                d.kind.clone()
            };
            vec![
                Cell::masked(&d.mount, mask::names).mark(watched.contains(&d.mount.as_str())),
                Cell::number(util::percent(percent), f64::from(percent))
                    .color(level(view, percent)),
                Cell::number(format_kb(d.used), d.used as f64),
                Cell::number(format_kb(d.available), d.available as f64),
                Cell::number(format_kb(d.total), d.total as f64),
                // (El de una carpeta de red nombra a su servidor.)
                Cell::masked(&d.filesystem, mask::foreign),
                Cell::text(kind),
            ]
        })
        .collect();
    let text = table(
        ui,
        view.id.with("tabla"),
        &columns,
        rows,
        view.table_height(),
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.5, accent(ui));
        ui.weak(tr("se vigila en la barra"));
        let hidden = all.len() - shown.len();
        if hidden > 0 {
            ui.weak(trf!("· {n} oculto(s) por el filtro", n = hidden));
        }
    });
    Some(text)
}

fn network(ui: &mut Ui, view: &View) -> Option<String> {
    let all_id = view.id.with("todas");
    let mut show_all = ui.data(|d| d.get_temp::<bool>(all_id)).unwrap_or(false);
    title(ui, Panel::Network, |ui| {
        ui.checkbox(&mut show_all, tr("Todas las interfaces"))
            .on_hover_text(tr(
                "También la de bucle local y las virtuales (contenedores, puentes…), que no \
                 cuentan en el total de la barra",
            ));
    });
    ui.data_mut(|d| d.insert_temp(all_id, show_all));
    let Some(s) = view.stats else {
        waiting(ui);
        return None;
    };
    if s.interfaces.is_empty() {
        unavailable(ui);
        return None;
    }
    if let Some((down, up)) = s.network {
        ui.label(trf!(
            "Total: ⬇ {bajada}  ⬆ {subida}",
            bajada = format_rate(down),
            subida = format_rate(up)
        ));
    }
    let shown: Vec<_> = s
        .interfaces
        .iter()
        .filter(|i| show_all || i.counted)
        .collect();
    let columns = [
        column(tr("Interfaz"), false, 180.0),
        column(tr("Bajada"), true, 110.0),
        column(tr("Subida"), true, 110.0),
        column(tr("Recibido"), true, 110.0),
        column(tr("Enviado"), true, 110.0),
    ];
    let weak = ui.visuals().weak_text_color();
    let rate = |r: Option<f64>| match r {
        Some(r) => Cell::number(format_rate(r), r),
        None => Cell::number("…", -1.0),
    };
    let rows = shown
        .iter()
        .map(|i| {
            vec![
                Cell::masked(&i.name, mask::names).color((!i.counted).then_some(weak)),
                rate(i.rates.map(|r| r.0)),
                rate(i.rates.map(|r| r.1)),
                Cell::number(format_kb(i.received / 1024), i.received as f64),
                Cell::number(format_kb(i.sent / 1024), i.sent as f64),
            ]
        })
        .collect();
    let text = table(
        ui,
        view.id.with("tabla"),
        &columns,
        rows,
        (view.table_height() - 100.0).max(60.0),
    );
    let hidden = s.interfaces.len() - shown.len();
    if hidden > 0 {
        ui.weak(trf!("{n} oculta(s): bucle local y virtuales", n = hidden));
    }
    ui.add_space(6.0);
    graph(
        ui,
        view,
        &[
            Series {
                name: tr("Bajada"),
                color: accent(ui),
                value: &|p: &Point| p.network.map(|n| n.0 as f32),
            },
            Series {
                name: tr("Subida"),
                color: theme::warn_color(),
                value: &|p: &Point| p.network.map(|n| n.1 as f32),
            },
        ],
        None,
        &|top| format_rate(f64::from(top)),
    );
    Some(text)
}

fn users(ui: &mut Ui, view: &View) -> Option<String> {
    title(ui, Panel::Users, |_| {});
    let d = detail(ui, view, DetailKind::Users)?;
    if d.logins.is_empty() {
        ui.weak(tr(
            "El servidor no tiene ninguna sesión anotada (según who)",
        ));
        return None;
    }
    let columns = [
        column(tr("Usuario"), false, 160.0),
        column(tr("Terminal"), false, 120.0),
        column(tr("Desde"), false, 180.0),
        column(tr("Origen"), false, 260.0),
    ];
    let rows = d
        .logins
        .iter()
        .map(|l| {
            vec![
                Cell::masked(&l.user, |user| mask::told(Kind::User, user)),
                Cell::text(&l.line),
                Cell::text(&l.since),
                Cell::masked(&l.from, origin),
            ]
        })
        .collect();
    let text = table(
        ui,
        view.id.with("tabla"),
        &columns,
        rows,
        view.table_height(),
    );
    if d.logins.len() >= MAX_LOGINS {
        ui.weak(trf!("Solo se muestran las {n} primeras", n = MAX_LOGINS));
    }
    Some(text)
}

/// De dónde viene una sesión, tapado: un equipo o una dirección; lo demás
/// que pone `who` («:0», «tmux(1234).%0») no dice quién es nadie.
fn origin(from: &str) -> Cow<'_, str> {
    let is_name = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
    if !from.starts_with('.') && from.chars().all(is_name) {
        mask::told(Kind::Host, from)
    } else {
        mask::names(from)
    }
}

fn processes(ui: &mut Ui, view: &View) -> Option<String> {
    let by_memory_id = view.id.with("por_memoria");
    let mut by_memory = ui
        .data(|d| d.get_temp::<bool>(by_memory_id))
        .unwrap_or(false);
    title(ui, Panel::Processes, |ui| {
        ui.selectable_value(&mut by_memory, false, tr("Más CPU"));
        ui.selectable_value(&mut by_memory, true, tr("Más memoria"));
    });
    ui.data_mut(|d| d.insert_temp(by_memory_id, by_memory));
    let d = detail(ui, view, DetailKind::Processes)?;
    if d.by_cpu.is_empty() && d.by_memory.is_empty() {
        unavailable(ui);
        return None;
    }
    let list = if by_memory { &d.by_memory } else { &d.by_cpu };
    let mut columns = [
        column("PID", true, 90.0),
        column(tr("Usuario"), false, 130.0),
        column(tr("% CPU"), true, 90.0),
        column(tr("% memoria"), true, 110.0),
        column(tr("Memoria"), true, 110.0),
        column(tr("Orden"), false, 260.0),
    ];
    columns[2].hover = Some(mark!(
        "Según ps: en Linux, la media desde que arrancó el proceso; con varios hilos puede \
         pasar de 100 %"
    ));
    columns[4].hover = Some(mark!("Memoria residente (RSS)"));
    let rows = list
        .iter()
        .map(|p| {
            vec![
                Cell::number(p.pid.to_string(), f64::from(p.pid)),
                Cell::masked(&p.user, |user| mask::told(Kind::User, user)),
                Cell::number(percent1(p.cpu), f64::from(p.cpu)),
                Cell::number(percent1(p.memory), f64::from(p.memory)),
                Cell::number(format_kb(p.rss), p.rss as f64),
                Cell::masked(&p.command, mask::foreign),
            ]
        })
        .collect();
    let text = table(
        ui,
        view.id.with(if by_memory { "memoria" } else { "cpu" }),
        &columns,
        rows,
        view.table_height(),
    );
    if let Some(total) = view.stats.and_then(|s| s.processes).or(d.process_total) {
        ui.weak(trf!("{n} procesos en total", n = total));
    }
    Some(text)
}
