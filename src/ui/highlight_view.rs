//! Las reglas de resaltado, en los ajustes: el color de cada una, lo que
//! busca y una línea para probarlas. (El título y las casillas de encima
//! están en `settings_view::sections`.)

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use egui::ecolor::HsvaGamma;
use egui::text::{CCursor, CCursorRange};
use egui::{
    Align, Atom, Button, Color32, CornerRadius, Id, Layout, Mesh, Popup, PopupCloseBehavior, Rect,
    Response, RichText, Sense, Stroke, StrokeKind, TextEdit, TextStyle, Ui, lerp, pos2,
    remap_clamp, vec2,
};

use super::modal;
use crate::highlight::{
    self, Clock, Compiled, Expression, Highlight, HlColor, Ips, Kind, MAX_RULES, Rule,
};
use crate::i18n::tr;
use crate::mask;
use crate::theme::{Rgb, TermPalette};
use crate::ui::util::masked_edit;
use crate::{mark, trf};

/// Ancho del botón del color: cabe el nombre más largo, y los campos de
/// todas las filas empiezan en el mismo sitio.
const COLOR_WIDTH: f32 = 104.0;
/// Lado de cada muestra del panel de color, y ancho del panel: ocho.
const SWATCH: f32 = 22.0;
const SWATCH_GAP: f32 = 6.0;
const PANEL_WIDTH: f32 = 8.0 * SWATCH + 7.0 * SWATCH_GAP;
/// Contraste con el fondo del terminal por debajo del cual se avisa.
const FAINT: f32 = 2.0;
/// Tiempo para la línea de prueba. Solo se busca cuando cambia algo, así
/// que puede ser más largo que el de un terminal. (En las pruebas sobra: un
/// parón de la máquina no puede hacerlas fallar.)
const SAMPLE_BUDGET: Duration = Duration::from_millis(if cfg!(test) { 60_000 } else { 50 });

/// Una línea en la que pinta algo cada clase de regla, y que cabe entera.
/// (Las direcciones son de las reservadas para los ejemplos. No se traduce:
/// es lo que escribe un servidor.)
const SAMPLE: &str = "2026-01-31 10:21:07 203.0.113.9 (00:00:5e:00:53:01) ok, failed";

/// Expresiones de las que partir: se insertan y se retocan.
const TEMPLATES: [(&str, &str); 4] = [
    (mark!("Dirección IPv4"), r"\b\d{1,3}(?:\.\d{1,3}){3}\b"),
    (
        mark!("Dirección MAC"),
        r"\b[0-9a-f]{2}(?:[:-][0-9a-f]{2}){5}\b",
    ),
    (
        mark!("Identificador UUID"),
        r"\b[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\b",
    ),
    (
        mark!("Fecha y hora"),
        r"\b\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2}",
    ),
];

/// Lo que hay que recordar mientras la ventana está abierta.
pub(super) struct HighlightPart {
    prepared: Option<Prepared>,
    /// El panel de color abierto.
    picker: Option<Picker>,
    /// Lo escrito en la línea de prueba.
    sample: String,
    painted: Option<Painted>,
    /// La fila recién añadida, a la que hay que llevar el teclado.
    focus: Option<usize>,
    /// Lo seleccionado (o dónde está el cursor) en el campo de la última
    /// expresión que se ha tocado: al abrir el menú de las plantillas pierde
    /// el teclado, y con él la selección.
    selected: Option<(Id, Range<usize>)>,
    /// Cambia al mover o quitar una regla: los campos de texto empiezan de
    /// nuevo, y Ctrl+Z no trae lo que había escrito en otra.
    round: u32,
    /// Se está preguntando si volver a las reglas de fábrica.
    resetting: bool,
}

/// Las reglas que se están viendo, preparadas para buscarlas.
struct Prepared {
    settings: Highlight,
    rules: Compiled,
    /// La expresión de cada fila, si lleva una.
    expressions: Vec<Option<Arc<Expression>>>,
}

/// La línea de prueba ya pintada, y con qué reglas.
struct Painted {
    text: String,
    stamp: u64,
    off: Vec<bool>,
    spans: Vec<(Range<usize>, HlColor)>,
}

/// El panel de color de una fila.
struct Picker {
    row: usize,
    /// Por dónde va.
    rgb: Rgb,
    /// Lo mismo, para el selector: un gris o un negro no dicen de qué tono
    /// se venía.
    hsva: HsvaGamma,
    /// Se está arrastrando: aún no se ha elegido.
    dragging: bool,
    /// Lo escrito en el campo del código.
    code: String,
}

/// Un cambio en la lista de reglas.
enum Change {
    Remove(usize),
    Swap(usize, usize),
}

impl Default for HighlightPart {
    fn default() -> Self {
        Self {
            prepared: None,
            picker: None,
            sample: SAMPLE.into(),
            painted: None,
            focus: None,
            selected: None,
            round: 0,
            resetting: false,
        }
    }
}

impl Prepared {
    fn new(settings: &Highlight) -> Self {
        Self {
            rules: Compiled::new(settings),
            expressions: settings
                .rules
                .iter()
                .map(|rule| match rule.kind() {
                    Kind::Expression(source) if !source.is_empty() => Some(Expression::get(source)),
                    _ => None,
                })
                .collect(),
            settings: settings.clone(),
        }
    }
}

impl Picker {
    fn new(row: usize, color: Color32) -> Self {
        let rgb = rgb(color);
        Self {
            row,
            rgb,
            hsva: color.into(),
            dragging: false,
            code: rgb.to_hex(),
        }
    }
}

fn rgb(color: Color32) -> Rgb {
    let [r, g, b, _] = color.to_array();
    Rgb([r, g, b])
}

impl HighlightPart {
    /// Las reglas, con sus botones, y la línea para probarlas.
    pub(super) fn ui(&mut self, ui: &mut Ui, highlight: &mut Highlight) {
        if self
            .prepared
            .as_ref()
            .is_none_or(|p| p.settings != *highlight)
        {
            self.prepared = Some(Prepared::new(highlight));
        }
        let palette = crate::theme::terminal_palette();
        ui.add_enabled_ui(highlight.enabled, |ui| {
            self.rules_ui(ui, &mut highlight.rules, &palette);
            self.buttons_ui(ui, &mut highlight.rules, &palette);
            ui.weak(tr("Si dos reglas chocan, gana la que va antes."));
            ui.add_space(4.0);
            self.sample_ui(ui, &palette);
        });
        self.reset_ui(ui.ctx(), &mut highlight.rules);
    }

    fn rules_ui(&mut self, ui: &mut Ui, rules: &mut Vec<Rule>, palette: &TermPalette) {
        let count = rules.len();
        let mut change = None;
        for (index, rule) in rules.iter_mut().enumerate() {
            let expression = self
                .prepared
                .as_ref()
                .and_then(|p| p.expressions.get(index).cloned().flatten());
            ui.push_id(("highlight_rule", index), |ui| {
                // De derecha a izquierda, para que el campo se quede con lo
                // que sobre.
                let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
                let (from_left, from_right) = (
                    Layout::left_to_right(Align::Center),
                    Layout::right_to_left(Align::Center),
                );
                ui.allocate_ui_with_layout(size, from_right, |ui| {
                    change = change.take().or(order_ui(ui, index, count));
                    ui.with_layout(from_left, |ui| {
                        self.color_ui(ui, index, rule, palette);
                        ui.with_layout(from_right, |ui| self.content_ui(ui, index, rule));
                    });
                });
                if let Some(expression) = &expression {
                    trouble_ui(ui, expression);
                }
            });
        }
        match change {
            Some(Change::Remove(index)) => {
                rules.remove(index);
            }
            Some(Change::Swap(one, other)) => rules.swap(one, other),
            None => return,
        }
        self.round += 1;
    }

    /// El color de una regla: un botón con su muestra y su nombre, que abre
    /// el panel para elegir otro.
    fn color_ui(&mut self, ui: &mut Ui, index: usize, rule: &mut Rule, palette: &TermPalette) {
        // Mientras se arrastra en el selector, por donde va.
        let shown = match &self.picker {
            Some(picker) if picker.row == index && picker.dragging => HlColor::Custom(picker.rgb),
            _ => rule.color,
        };
        let color = shown.resolve(palette);
        let swatch = Atom::paint(vec2(12.0, 12.0), move |ui, args| {
            paint_swatch(ui, args.rect, color);
        });
        let button = Button::new((swatch, shown.label(), Atom::grow()));
        let button = ui
            .add(button.min_size(vec2(COLOR_WIDTH, 0.0)))
            .on_hover_text(tr("Elegir el color"));
        let panel = Popup::from_toggle_button_response(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.panel_ui(ui, index, rule, palette));
        if panel.is_none() {
            // Al volver a abrirse empieza por el color que haya.
            self.picker.take_if(|picker| picker.row == index);
        }
        if crate::ui::chrome::contrast(color, palette.background) < FAINT {
            ui.colored_label(crate::theme::warn_color(), "⚠")
                .on_hover_text(tr("Este color apenas se distingue del fondo del terminal"));
        }
    }

    /// El panel de color: las muestras del tema, las fijas y el selector.
    fn panel_ui(&mut self, ui: &mut Ui, index: usize, rule: &mut Rule, palette: &TermPalette) {
        let picker = match &mut self.picker {
            Some(picker) if picker.row == index => picker,
            other => other.insert(Picker::new(index, rule.color.resolve(palette))),
        };
        ui.set_width(PANEL_WIDTH);
        for (title, colors) in [
            (tr("Del tema: cambian con él"), &HlColor::THEMED[..]),
            (tr("Fijos: iguales en todos los temas"), &HlColor::FIXED[..]),
        ] {
            ui.weak(title);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SWATCH_GAP;
                for (color, name) in colors {
                    let selected = rule.color == *color;
                    if swatch_ui(ui, color.resolve(palette), tr(name), selected).clicked() {
                        rule.color = *color;
                        ui.close();
                    }
                }
            });
            ui.add_space(2.0);
        }
        ui.weak(tr("O el que quieras"));
        if let Some(chosen) = spectrum_ui(ui, &mut picker.hsva) {
            // Se elige al soltar: cada cambio guarda los ajustes y vuelve a
            // pintar los terminales.
            picker.dragging = !chosen;
            picker.rgb = rgb(picker.hsva.into());
            picker.code = picker.rgb.to_hex();
            if chosen {
                rule.color = HlColor::Custom(picker.rgb);
            }
        }
        ui.horizontal(|ui| {
            let label = ui.label(tr("Código"));
            let field = ui
                .add(
                    TextEdit::singleline(&mut picker.code)
                        .id_salt("highlight_code")
                        .font(TextStyle::Monospace)
                        .desired_width(80.0),
                )
                .labelled_by(label.id);
            // Mientras se escribe vale cuando está entero; la forma corta
            // («#3ad»), al dejar el campo.
            let whole = picker.code.trim().trim_start_matches('#').len() == 6;
            if (field.changed() && whole || field.lost_focus())
                && let Some(typed) = Rgb::parse(&picker.code)
                && typed != picker.rgb
            {
                picker.rgb = typed;
                picker.hsva = typed.color32().into();
                rule.color = HlColor::Custom(typed);
            }
            if field.lost_focus() {
                picker.code = picker.rgb.to_hex();
            }
        });
    }

    /// Lo que busca una regla, de derecha a izquierda.
    fn content_ui(&mut self, ui: &mut Ui, index: usize, rule: &mut Rule) {
        let focus = self.focus.take_if(|row| *row == index).is_some();
        match rule.kind() {
            Kind::Words(_) => {
                // (Puede haber nombres de equipos.)
                let id = ui.make_persistent_id(("words", self.round));
                let field = masked_edit(ui, id, &mut rule.words, mask::foreign, |ui, words| {
                    ui.add(
                        TextEdit::singleline(words)
                            .id(id)
                            .hint_text(tr("palabras o frases separadas por comas"))
                            .desired_width(ui.available_width()),
                    )
                });
                if focus {
                    field.request_focus();
                }
            }
            Kind::Ips(which) => {
                let mut which = which;
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.label(tr("Direcciones IP"));
                    let label = |which: Ips| match which {
                        Ips::Both => tr("IPv4 e IPv6"),
                        Ips::V4 => tr("Solo IPv4"),
                        Ips::V6 => tr("Solo IPv6"),
                    };
                    egui::ComboBox::from_id_salt("ips")
                        .selected_text(label(which))
                        .show_ui(ui, |ui| {
                            for choice in [Ips::Both, Ips::V4, Ips::V6] {
                                ui.selectable_value(&mut which, choice, label(choice));
                            }
                        });
                });
                rule.set_kind(Kind::Ips(which));
            }
            Kind::Macs => {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.label(tr("Direcciones MAC"));
                });
            }
            Kind::Expression(source) => {
                let mut source = source.to_string();
                let mut template = None;
                ui.menu_button(tr("Plantillas"), |ui| {
                    for (label, pattern) in TEMPLATES {
                        let item = ui.button(tr(label));
                        if item
                            .on_hover_text(RichText::new(pattern).monospace())
                            .clicked()
                        {
                            template = Some(pattern);
                        }
                    }
                });
                let id = ui.make_persistent_id(("expression", self.round));
                let field = masked_edit(ui, id, &mut source, mask::foreign, |ui, source| {
                    ui.add(
                        TextEdit::singleline(source)
                            .id(id)
                            .font(TextStyle::Monospace)
                            .hint_text(tr("expresión regular"))
                            .desired_width(ui.available_width()),
                    )
                });
                if focus {
                    field.request_focus();
                }
                if field.has_focus()
                    && let Some(state) = TextEdit::load_state(ui.ctx(), field.id)
                    && let Some(range) = state.cursor.char_range()
                {
                    let range = range.as_sorted_char_range();
                    self.selected = Some((field.id, range.start.0..range.end.0));
                }
                if let Some(pattern) = template {
                    let selected = self.selected.take().filter(|(id, _)| *id == field.id);
                    let selected = selected.map(|(_, range)| range);
                    insert(ui.ctx(), field.id, &mut source, selected, pattern);
                }
                if field.changed() || template.is_some() {
                    rule.set_kind(Kind::Expression(&source));
                }
            }
        }
    }

    fn buttons_ui(&mut self, ui: &mut Ui, rules: &mut Vec<Rule>, palette: &TermPalette) {
        let mut added = None;
        ui.horizontal(|ui| {
            let room = rules.len() < MAX_RULES;
            let menu = ui.add_enabled_ui(room, |ui| {
                ui.menu_button(tr("➕ Añadir regla"), |ui| {
                    for (label, kind) in [
                        (tr("Palabras"), Kind::Words("")),
                        (tr("Direcciones IP"), Kind::Ips(Ips::Both)),
                        (tr("Direcciones MAC"), Kind::Macs),
                        (tr("Expresión regular"), Kind::Expression("")),
                    ] {
                        if ui.button(label).clicked() {
                            added = Some(kind);
                        }
                    }
                })
                .response
            });
            menu.inner
                .on_disabled_hover_text(trf!("Caben {n} reglas como mucho", n = MAX_RULES));
            let changed = *rules != Highlight::default_rules();
            if ui
                .add_enabled(changed, Button::new(tr("Restablecer")))
                .on_hover_text(tr(
                    "Vuelve a las reglas de fábrica: errores, avisos y aciertos",
                ))
                .clicked()
            {
                self.resetting = true;
            }
        });
        if let Some(kind) = added {
            let mut rule = Rule::new("", HlColor::for_new_rule(rules, palette));
            rule.set_kind(kind);
            // Las que hay que escribir, con el teclado ya puesto en su campo.
            self.focus =
                matches!(kind, Kind::Words(_) | Kind::Expression(_)).then_some(rules.len());
            rules.push(rule);
        }
    }

    /// La línea de prueba, pintada como saldría en un terminal.
    fn sample_ui(&mut self, ui: &mut Ui, palette: &TermPalette) {
        let Some(prepared) = &self.prepared else {
            return;
        };
        let painted = &mut self.painted;
        let font = TextStyle::Monospace.resolve(ui.style());
        let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, _wrap: f32| {
            let text = text.as_str();
            let spans = painted_spans(painted, prepared, text);
            let job = super::follow_view::colored(
                text,
                spans,
                ui.visuals()
                    .override_text_color
                    .unwrap_or(palette.foreground),
                font.clone(),
                palette,
            );
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        };
        ui.horizontal(|ui| {
            let label = ui.label(tr("Probar con"));
            let visuals = ui.visuals_mut();
            visuals.selection.bg_fill = palette.selection_bg;
            visuals.text_cursor.stroke.color = palette.cursor;
            let id = ui.make_persistent_id("highlight_sample");
            masked_edit(ui, id, &mut self.sample, mask::foreign, |ui, sample| {
                ui.add(
                    TextEdit::singleline(sample)
                        .id(id)
                        .hint_text(tr("escribe o pega una línea del terminal"))
                        .background_color(palette.background)
                        .desired_width(ui.available_width())
                        .layouter(&mut layouter),
                )
            })
            .labelled_by(label.id);
        });
        let addresses = |rule: &Rule| matches!(rule.kind(), Kind::Ips(_) | Kind::Macs);
        if mask::on() && prepared.settings.rules.iter().any(addresses) {
            ui.weak(tr(
                "Con el modo presentación puesto, las direcciones IP y MAC no se pintan.",
            ));
        }
    }

    /// Antes de volver a las reglas de fábrica, se pregunta: se pierden las
    /// que haya.
    fn reset_ui(&mut self, ctx: &egui::Context, rules: &mut Vec<Rule>) {
        if !self.resetting {
            return;
        }
        let mut done = false;
        let modal = egui::Modal::new(Id::unique("reset_highlight_rules")).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(380.0);
            ui.heading(tr("Volver a las reglas de fábrica"));
            ui.label(tr(
                "Se borran las reglas que tienes y vuelven las de errores, avisos y aciertos. \
                 No se puede deshacer.",
            ));
            ui.horizontal(|ui| {
                let color = ui.visuals().error_fg_color;
                if ui
                    .button(RichText::new(tr("Restablecer")).color(color))
                    .clicked()
                {
                    *rules = Highlight::default_rules();
                    self.round += 1;
                    done = true;
                }
                done |= ui.button(tr("Cancelar")).clicked();
            });
        });
        if done || modal.should_close() {
            self.resetting = false;
        }
    }
}

/// Lo que se pinta en la línea de prueba: lo guardado, si no ha cambiado
/// nada, o recién buscado.
fn painted_spans<'a>(
    painted: &'a mut Option<Painted>,
    prepared: &Prepared,
    text: &str,
) -> &'a [(Range<usize>, HlColor)] {
    let stamp = prepared.rules.stamp();
    let expressions = prepared.expressions.iter().flatten();
    let off: Vec<bool> = expressions.map(|e| e.is_off()).collect();
    let known = painted
        .take()
        .filter(|p| p.text == text && p.stamp == stamp && p.off == off);
    let painted = painted.insert(known.unwrap_or_else(|| {
        let line: Vec<char> = text.chars().collect();
        let links = highlight::find_links(&line);
        let mut clock = Clock::new(SAMPLE_BUDGET);
        let mut spans = prepared.rules.spans(&line, &links, &mut clock);
        highlight::to_bytes(text, &mut spans);
        Painted {
            text: text.to_string(),
            stamp,
            off,
            spans,
        }
    }));
    &painted.spans
}

/// Quitar, bajar y subir una regla, de derecha a izquierda.
fn order_ui(ui: &mut Ui, index: usize, count: usize) -> Option<Change> {
    let mut change = None;
    if ui
        .button("🗑")
        .on_hover_text(tr("Quitar esta regla"))
        .clicked()
    {
        change = Some(Change::Remove(index));
    }
    if ui
        .add_enabled(index + 1 < count, Button::new("⬇"))
        .on_hover_text(tr("Bajar"))
        .clicked()
    {
        change = Some(Change::Swap(index, index + 1));
    }
    if ui
        .add_enabled(index > 0, Button::new("⬆"))
        .on_hover_text(tr("Subir"))
        .clicked()
    {
        change = Some(Change::Swap(index - 1, index));
    }
    change
}

/// Debajo de una expresión, lo que le pasa: no se entiende, o se ha apagado.
fn trouble_ui(ui: &mut Ui, expression: &Expression) {
    let color = ui.visuals().error_fg_color;
    // A la altura del campo.
    let left = COLOR_WIDTH + ui.spacing().item_spacing.x;
    let margin = egui::Margin {
        left: left as i8,
        ..Default::default()
    };
    let frame = egui::Frame::NONE.inner_margin(margin);
    if let Some(problem) = expression.problem() {
        frame.show(ui, |ui| {
            let label = ui.colored_label(color, problem.reason());
            if !problem.detail().is_empty() {
                label.on_hover_text(RichText::new(problem.detail()).monospace());
            }
        });
    } else if expression.is_off() {
        frame.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    color,
                    tr("Apagada: tardaba demasiado y frenaba la pantalla."),
                );
                if ui.button(tr("Volver a probar")).clicked() {
                    expression.retry();
                }
            });
        });
    }
}

/// Mete `pattern` en el campo `id`, en lugar de lo que hubiera seleccionado
/// (si no se sabe, al final), y le devuelve el teclado.
fn insert(
    ctx: &egui::Context,
    id: Id,
    text: &mut String,
    selected: Option<Range<usize>>,
    pattern: &str,
) {
    let count = text.chars().count();
    let selected = selected.unwrap_or(count..count);
    let byte = |index: usize| text.char_indices().nth(index).map_or(text.len(), |c| c.0);
    let bytes = byte(selected.start)..byte(selected.end);
    text.replace_range(bytes, pattern);
    let end = selected.start.min(count) + pattern.chars().count();
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(end))));
    state.store(ctx, id);
    ctx.memory_mut(|memory| memory.request_focus(id));
}

fn paint_swatch(ui: &Ui, rect: Rect, color: Color32) {
    let edge = ui.visuals().widgets.noninteractive.bg_stroke;
    ui.painter().rect(
        rect,
        CornerRadius::same(3),
        color,
        edge,
        StrokeKind::Outside,
    );
}

/// Una muestra del panel, que se elige con un clic.
fn swatch_ui(ui: &mut Ui, color: Color32, name: &str, selected: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(SWATCH, SWATCH), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, name)
    });
    paint_swatch(ui, rect.shrink(3.0), color);
    if selected || response.hovered() || response.has_focus() {
        let color = if selected {
            ui.visuals().strong_text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            CornerRadius::same(5),
            Stroke::new(1.5, color),
            StrokeKind::Inside,
        );
    }
    response.on_hover_text(name)
}

/// El selector: un cuadro con todo lo que da un tono (hacia la derecha, más
/// color; hacia abajo, más oscuro) y la barra de los tonos. `Some(false)`
/// mientras se arrastra y `Some(true)` al soltar.
fn spectrum_ui(ui: &mut Ui, hsva: &mut HsvaGamma) -> Option<bool> {
    let color = |h: f32, s: f32, v: f32| Color32::from(HsvaGamma { h, s, v, a: 1.0 });
    let width = ui.available_width();
    let square = ui.allocate_response(vec2(width, 120.0), Sense::click_and_drag());
    if let Some(at) = square.interact_pointer_pos() {
        hsva.s = remap_clamp(at.x, square.rect.x_range(), 0.0..=1.0);
        hsva.v = 1.0 - remap_clamp(at.y, square.rect.y_range(), 0.0..=1.0);
    }
    let bar = ui.allocate_response(vec2(width, 16.0), Sense::click_and_drag());
    if let Some(at) = bar.interact_pointer_pos() {
        hsva.h = remap_clamp(at.x, bar.rect.x_range(), 0.0..=1.0);
    }

    let HsvaGamma { h, s, v, .. } = *hsva;
    gradient(ui, square.rect, (16, 16), |x, y| color(h, x, 1.0 - y));
    let at = pos2(
        lerp(square.rect.x_range(), s),
        lerp(square.rect.y_range(), 1.0 - v),
    );
    let picked = color(h, s, v);
    let edge = if crate::ui::chrome::contrast(picked, Color32::BLACK) > 4.5 {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    let painter = ui.painter_at(square.rect);
    painter.circle(at, 5.0, picked, Stroke::new(1.5, edge));
    gradient(ui, bar.rect, (36, 1), |x, _| color(x, 1.0, 1.0));
    let mark = Rect::from_center_size(
        pos2(lerp(bar.rect.x_range(), h), bar.rect.center().y),
        vec2(6.0, bar.rect.height()),
    );
    let (fill, edge) = (color(h, 1.0, 1.0), Stroke::new(1.5, Color32::WHITE));
    ui.painter()
        .rect(mark, CornerRadius::same(2), fill, edge, StrokeKind::Inside);

    let touched = [&square, &bar]
        .iter()
        .any(|r| r.interact_pointer_pos().is_some());
    let released = [&square, &bar]
        .iter()
        .any(|r| r.clicked() || r.drag_stopped());
    (touched || released).then_some(released)
}

/// Pinta en `rect` los colores de `color`, que recibe la posición de 0 a 1.
fn gradient(ui: &Ui, rect: Rect, (columns, rows): (u32, u32), color: impl Fn(f32, f32) -> Color32) {
    let mut mesh = Mesh::default();
    for row in 0..=rows {
        for column in 0..=columns {
            let (x, y) = (column as f32 / columns as f32, row as f32 / rows as f32);
            let at = pos2(lerp(rect.x_range(), x), lerp(rect.y_range(), y));
            mesh.colored_vertex(at, color(x, y));
        }
    }
    for row in 0..rows {
        for column in 0..columns {
            let at = row * (columns + 1) + column;
            let below = at + columns + 1;
            mesh.add_triangle(at, at + 1, below);
            mesh.add_triangle(at + 1, below, below + 1);
        }
    }
    ui.painter().add(mesh);
}

#[cfg(test)]
mod tests;
