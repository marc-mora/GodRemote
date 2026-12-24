//! La pestaña «Novedades»: lo que trae la versión, para leerlo de un vistazo.
//! (El texto y cuándo toca enseñarlo están en [`crate::whats_new`].)
//!
//! Sale sola la primera vez que se abre cada versión, cuando ya no queda nada
//! del arranque por abrir (véase `startup`), y se vuelve a abrir desde
//! ⚙ Ajustes ➡ Acerca de o con «Novedades» en la paleta. Es una pestaña como
//! las demás, pero no es trabajo de nadie: no se reabre al arrancar, no entra
//! en los espacios de trabajo y, al cerrarla, se vuelve a la que tapaba.

use std::ops::Range;
use std::sync::Arc;

use egui::emath::GuiRounding as _;
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Color32, CornerRadius, CursorIcon, FontFamily, FontId, Galley, Label, Pos2, Rect, Sense,
    Stroke, TextStyle, Ui, UiBuilder, Vec2, pos2, vec2,
};

use super::chrome::contrast;
use super::{App, Tab, TabKind, about_view};
use crate::i18n::{self, Lang, tr};
use crate::trf;
use crate::whats_new::{self, Block, Group, Improvement, Notes, RELEASES, Release, Span, Style};

/// Ancho de la página, en letras: con líneas más largas cuesta leer.
const PAGE: f32 = 62.0;
/// Desde este ancho, también en letras, las mejoras van en dos columnas.
const TWO_COLUMNS: f32 = 42.0;

/// Una versión en la pestaña.
struct Shown {
    release: &'static Release,
    notes: Notes,
    /// Desplegada (la primera siempre lo está).
    open: bool,
}

pub struct WhatsNewView {
    /// De la más nueva a la más vieja.
    shown: Vec<Shown>,
    /// Idioma en el que están leídas.
    lang: Lang,
    /// La pestaña que tenía delante al abrirse.
    over: Option<u64>,
    /// Ya se ha visto alguna vez.
    looked_at: bool,
    /// Se acaban de poner: hay que empezar por arriba.
    from_top: bool,
    /// El icono de la aplicación, ya cargado.
    icon: Option<egui::TextureHandle>,
}

impl WhatsNewView {
    fn new(releases: impl IntoIterator<Item = &'static Release>, over: Option<u64>) -> Self {
        let mut view = Self {
            shown: vec![],
            lang: i18n::current(),
            over,
            looked_at: false,
            from_top: true,
            icon: None,
        };
        view.show(releases);
        view
    }

    /// Pasa a enseñar estas versiones, con la primera desplegada.
    fn show(&mut self, releases: impl IntoIterator<Item = &'static Release>) {
        self.from_top = true;
        self.shown = releases
            .into_iter()
            .map(|release| Shown {
                release,
                notes: read(release, self.lang),
                open: false,
            })
            .collect();
    }

    /// Icono de la pestaña.
    pub fn tab_icon(&self) -> &'static str {
        "✨"
    }

    /// Color del punto de estado: destacado hasta que se ve.
    pub fn tab_color(&self, visuals: &egui::Visuals) -> Color32 {
        if self.looked_at {
            visuals.weak_text_color()
        } else {
            visuals.hyperlink_color
        }
    }

    /// Pinta la pestaña. Devuelve la dirección del enlace que se haya
    /// pulsado: los de egui no abren nada en esta aplicación.
    pub fn ui(&mut self, ui: &mut Ui) -> Option<String> {
        self.looked_at = true;
        self.read_in(i18n::current());
        self.page(ui)
    }

    /// Las vuelve a leer si se ha cambiado de idioma.
    fn read_in(&mut self, lang: Lang) {
        if self.lang == lang {
            return;
        }
        self.lang = lang;
        for shown in &mut self.shown {
            shown.notes = read(shown.release, lang);
        }
    }

    fn page(&mut self, ui: &mut Ui) -> Option<String> {
        let icon = self
            .icon
            .get_or_insert_with(|| about_view::load_icon(ui.ctx()))
            .id();
        let look = Look::of(ui);
        let mut clicked = None;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("novedades")
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.from_top) {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show(ui, |ui| {
            let space = ui.available_rect_before_wrap();
            let width = look.page(space.width());
            let left = space.left() + ((space.width() - width) / 2.0).max(0.0).floor();
            let page = Rect::from_min_size(pos2(left, space.top()), vec2(width, f32::INFINITY));
            ui.scope_builder(UiBuilder::new().max_rect(page), |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.add_space(look.em);
                for (n, shown) in self.shown.iter_mut().enumerate() {
                    let first = n == 0;
                    if first {
                        look.cover(ui, icon, shown, &mut clicked);
                    } else {
                        if n == 1 {
                            ui.add_space(look.em * 2.0);
                            look.heading(ui, "", &plain(tr("Versiones anteriores")));
                        }
                        look.folded(ui, shown);
                    }
                    if first || shown.open {
                        look.release(ui, shown, first, &mut clicked);
                    }
                }
                ui.add_space(look.em * 1.2);
                let how = tr(
                    "Esta pestaña sale sola una vez con cada versión. Para volver a verla: \
                         ⚙ Ajustes ➡ Acerca de.",
                );
                let how = look.text(
                    ui,
                    &plain(how),
                    &look.small,
                    look.weak,
                    ui.available_width(),
                );
                look.flow(ui, &how, &mut clicked);
                ui.add_space(look.em * 2.0);
            });
        });
        clicked
    }
}

/// El texto de una versión, sin lo que no lleva esta edición.
fn read(release: &Release, lang: Lang) -> Notes {
    release.notes(lang, crate::HAS_EMBEDDED_RDP)
}

/// Un texto de la aplicación, sin estilos.
fn plain(text: &str) -> Vec<Span> {
    vec![Span {
        text: text.to_string(),
        style: Style::Plain,
    }]
}

/// Un texto maquetado: sus letras y qué caracteres son de lo que se pinta
/// aparte.
struct Text {
    galley: Arc<Galley>,
    /// Los enlaces, con su dirección.
    links: Vec<(Range<usize>, String)>,
    /// Lo escrito como código, y el color de su fondo.
    codes: Vec<Range<usize>>,
    code: Color32,
}

impl Text {
    fn height(&self) -> f32 {
        self.galley.size().y
    }

    /// Lo pinta en `at` (se puede seleccionar y copiar) y atiende sus enlaces.
    fn paint(&self, ui: &mut Ui, at: Pos2, clicked: &mut Option<String>) {
        let at = at.round_to_pixels(ui.pixels_per_point());
        let rect = Rect::from_min_size(at, self.galley.size());
        for range in &self.codes {
            for part in parts_of(&self.galley, range) {
                let chip = part.translate(at.to_vec2()).expand2(vec2(CHIP, -1.0));
                ui.painter().rect_filled(chip, 3.0, self.code);
            }
        }
        let label = ui.place(rect, Label::new(self.galley.clone()).selectable(true));
        for (n, (range, url)) in self.links.iter().enumerate() {
            // Un enlace que salta de línea son varios trozos y un solo enlace.
            let parts = parts_of(&self.galley, range);
            let id = |row: usize| label.id.with(("enlace", n, row));
            let pointed = (0..parts.len()).any(|row| {
                let response = ui.ctx().read_response(id(row));
                response.is_some_and(|r| r.hovered() || r.has_focus())
            });
            for (row, part) in parts.into_iter().enumerate() {
                let part = part.translate(at.to_vec2());
                let link = ui
                    .interact(part, id(row), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(url);
                if pointed {
                    let stroke = Stroke::new(1.0, ui.visuals().hyperlink_color);
                    ui.painter().hline(part.x_range(), part.bottom(), stroke);
                }
                if link.clicked() {
                    *clicked = Some(url.clone());
                }
            }
        }
    }
}

/// Lo que el fondo del código sobresale de sus letras a cada lado.
const CHIP: f32 = 2.0;

/// Lo que hay que sumar al alto de línea de `other` para que, en una línea de
/// `font`, sus letras se apoyen a la misma altura: egui arrima abajo cada
/// tipo de letra según su alto, y el más pequeño se queda levantado.
fn same_baseline(ui: &Ui, font: &FontId, other: &FontId) -> f32 {
    let measure = |font: &FontId| {
        let any = Color32::PLACEHOLDER;
        let galley = ui.fonts_mut(|f| f.layout_no_wrap("x".into(), font.clone(), any));
        let glyph = galley.rows.first().and_then(|row| row.row.glyphs.first());
        glyph.map_or((0.0, 0.0), |g| (g.font_ascent, g.font_height))
    };
    let ((ascent, height), (other_ascent, other_height)) = (measure(font), measure(other));
    (height - other_height) - 2.0 * (ascent - other_ascent)
}

/// Los rectángulos de unos caracteres dentro de su texto, uno por línea.
fn parts_of(galley: &Galley, range: &Range<usize>) -> Vec<Rect> {
    let mut parts = vec![];
    let mut start = 0;
    for row in &galley.rows {
        let glyphs = &row.row.glyphs;
        let from = range.start.max(start) - start;
        let to = (range.end.max(start) - start).min(glyphs.len());
        if from < to {
            let left = row.pos.x + glyphs[from].pos.x;
            let right = row.pos.x + glyphs[to - 1].max_x();
            parts.push(Rect::from_x_y_ranges(left..=right, row.rect().y_range()));
        }
        start += glyphs.len() + usize::from(row.ends_with_newline);
    }
    parts
}

/// Las letras, los colores y las medidas, sacados del tema.
struct Look {
    /// La letra normal: todo lo demás se mide con ella.
    em: f32,
    body: FontId,
    small: FontId,
    strong: Color32,
    text: Color32,
    weak: Color32,
    link: Color32,
    /// El de los iconos y el lema: el del tema, lo justo de claro u oscuro
    /// para leer con él.
    accent: Color32,
    code: Color32,
    cover: Color32,
    card: Color32,
    border: Stroke,
    radius: CornerRadius,
}

/// Un trozo de una tarjeta, con su sitio dentro de ella.
struct Placed {
    at: Vec2,
    text: Text,
    /// Es un punto de una lista: dónde va su marca y si es de los de dentro.
    bullet: Option<(Vec2, bool)>,
}

/// Una tarjeta ya maquetada.
struct Card {
    parts: Vec<Placed>,
    /// Va pegada abajo, para que las de una fila acaben igual.
    place: Option<Text>,
    height: f32,
}

impl Look {
    fn of(ui: &Ui) -> Self {
        let visuals = ui.visuals();
        let body = TextStyle::Body.resolve(ui.style());
        let strong = visuals.strong_text_color();
        let theme = visuals.selection.bg_fill;
        let cover = visuals.panel_fill.lerp_to_gamma(theme, 0.14);
        // Hacia el del texto que va encima del de acento, que es su pareja en
        // el tema, y si con eso no basta, hacia el del texto destacado.
        let accent = [visuals.selection.stroke.color, strong]
            .into_iter()
            .flat_map(|to| (0..=10).map(move |step| theme.lerp_to_gamma(to, step as f32 / 10.0)))
            .find(|color| contrast(*color, cover) >= 4.5)
            .unwrap_or(strong);
        let card = visuals.faint_bg_color;
        Self {
            em: body.size,
            small: FontId::new((body.size * 0.88).round(), body.family.clone()),
            strong,
            text: visuals.text_color(),
            weak: visuals.weak_text_color(),
            link: visuals.hyperlink_color,
            accent,
            code: card.lerp_to_gamma(visuals.text_color(), 0.11),
            cover,
            card,
            border: visuals.widgets.noninteractive.bg_stroke,
            radius: CornerRadius::same((body.size * 0.6).round() as u8),
            body,
        }
    }

    /// Hueco entre dos tarjetas.
    fn gap(&self) -> f32 {
        (self.em * 0.8).round()
    }

    /// Ancho de la página en una pestaña de `space`. Es tal que dos columnas
    /// lo llenan justo: así acaban donde las que van a todo lo ancho.
    fn page(&self, space: f32) -> f32 {
        let width = (space - 2.0 * self.em).clamp(self.em * 10.0, self.em * PAGE);
        let column = ((width - self.gap()) / 2.0).floor();
        2.0 * column + self.gap()
    }

    /// La letra normal, más grande.
    fn bigger(&self, times: f32) -> FontId {
        FontId::new((self.em * times).round(), self.body.family.clone())
    }

    /// Maqueta un texto para que quepa en `width`.
    fn text(&self, ui: &Ui, spans: &[Span], font: &FontId, color: Color32, width: f32) -> Text {
        let row = (ui.fonts_mut(|fonts| fonts.row_height(font)) * 1.16).round();
        let format = TextFormat {
            line_height: Some(row),
            ..TextFormat::simple(font.clone(), color)
        };
        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        let (mut links, mut codes) = (vec![], vec![]);
        let mut chars = 0;
        for span in spans {
            let mut format = format.clone();
            let end = chars + span.text.chars().count();
            // Sitio para el fondo del código, a un lado y al otro.
            let after_code = codes.last().is_some_and(|r: &Range<usize>| r.end == chars);
            let mut space = if after_code { CHIP + 1.0 } else { 0.0 };
            match &span.style {
                Style::Plain => {}
                // (Los tipos de letra que lleva egui no tienen negrita: es
                // el color de lo destacado en toda la aplicación.)
                Style::Strong => format.color = self.strong,
                Style::Code => {
                    let code = FontId::new(font.size * 0.9, FontFamily::Monospace);
                    format.line_height = Some(row + same_baseline(ui, font, &code));
                    format.font_id = code;
                    codes.push(chars..end);
                    space = CHIP + 1.0;
                }
                Style::Link(url) => {
                    format.color = self.link;
                    links.push((chars..end, url.clone()));
                }
            }
            chars = end;
            job.append(&span.text, space, format);
        }
        Text {
            galley: ui.fonts_mut(|fonts| fonts.layout_job(job)),
            links,
            codes,
            code: self.code,
        }
    }

    /// Pinta un texto debajo de lo anterior.
    fn flow(&self, ui: &mut Ui, text: &Text, clicked: &mut Option<String>) {
        let (rect, _) = ui.allocate_exact_size(text.galley.size(), Sense::hover());
        text.paint(ui, rect.min, clicked);
    }

    /// Párrafos y listas, uno debajo de otro desde `at`. Devuelve dónde
    /// acaban.
    fn blocks(
        &self,
        ui: &Ui,
        blocks: &[Block],
        at: Vec2,
        width: f32,
        out: &mut Vec<Placed>,
    ) -> f32 {
        let mut y = at.y;
        for (n, block) in blocks.iter().enumerate() {
            let (spans, indent, nested) = match block {
                Block::Paragraph(spans) => (spans, 0.0, None),
                Block::Bullet { nested, text } => {
                    let indent = if *nested { 2.4 } else { 1.2 };
                    (text, self.em * indent, Some(*nested))
                }
            };
            if n > 0 {
                y += self.em * if nested.is_some() { 0.25 } else { 0.55 };
            }
            let text = self.text(ui, spans, &self.body, self.text, width - indent);
            let height = text.height();
            // La marca, a media altura de la primera línea.
            let first = text.galley.rows.first().map_or(0.0, |row| row.height());
            out.push(Placed {
                at: vec2(at.x + indent, y),
                text,
                bullet: nested.map(|nested| {
                    let mark = vec2(at.x + indent - self.em * 0.65, y + first / 2.0);
                    (mark, nested)
                }),
            });
            y += height;
        }
        y
    }

    /// Pinta unos trozos desde la esquina `origin`.
    fn paint(&self, ui: &mut Ui, origin: Pos2, parts: &[Placed], clicked: &mut Option<String>) {
        for part in parts {
            if let Some((mark, nested)) = part.bullet {
                let (center, radius) = (origin + mark, self.em * 0.16);
                if nested {
                    let ring = Stroke::new(1.0, self.weak);
                    ui.painter().circle_stroke(center, radius, ring);
                } else {
                    ui.painter().circle_filled(center, radius, self.accent);
                }
            }
            part.text.paint(ui, origin + part.at, clicked);
        }
    }

    /// La cabecera: qué versión es, su lema y la entrada.
    fn cover(
        &self,
        ui: &mut Ui,
        icon: egui::TextureId,
        shown: &Shown,
        clicked: &mut Option<String>,
    ) {
        let width = ui.available_width();
        let margin = self.em * 1.5;
        let icon_size = self.em * 4.6;
        let beside = margin + icon_size + self.em * 1.2;
        let room = width - beside - margin;
        let title = trf!("Novedades de la {version}", version = shown.release.version);
        let title = self.text(ui, &plain(&title), &self.bigger(1.75), self.strong, room);
        let tagline = self.text(
            ui,
            &shown.notes.tagline,
            &self.bigger(1.2),
            self.accent,
            room,
        );
        let gap = self.em * 0.2;
        // El icono y los títulos, centrados uno con otros.
        let titles = title.height() + gap + tagline.height();
        let top = titles.max(icon_size);
        let first = margin + (top - titles) / 2.0;
        let mut parts = vec![
            Placed {
                at: vec2(beside, first),
                bullet: None,
                text: title,
            },
            Placed {
                at: vec2(beside, first + titles - tagline.height()),
                bullet: None,
                text: tagline,
            },
        ];
        let mut bottom = margin + top;
        if !shown.notes.intro.is_empty() {
            let at = vec2(margin, bottom + self.em);
            bottom = self.blocks(ui, &shown.notes.intro, at, width - 2.0 * margin, &mut parts);
        }
        let (rect, _) = ui.allocate_exact_size(vec2(width, bottom + margin), Sense::hover());
        ui.painter().rect_filled(rect, self.radius, self.cover);
        let at = rect.min + vec2(margin, margin + (top - icon_size) / 2.0);
        ui.painter().image(
            icon,
            Rect::from_min_size(at, Vec2::splat(icon_size)),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        self.paint(ui, rect.min, &parts, clicked);
    }

    /// El título de un grupo.
    fn heading(&self, ui: &mut Ui, icon: &str, title: &[Span]) {
        let font = self.bigger(1.3);
        let width = ui.available_width();
        let indent = if icon.is_empty() { 0.0 } else { self.em * 2.0 };
        let title = self.text(ui, title, &font, self.strong, width - indent);
        let (rect, _) = ui.allocate_exact_size(vec2(width, title.height()), Sense::hover());
        if !icon.is_empty() {
            let icon = self.text(ui, &plain(icon), &font, self.accent, indent);
            icon.paint(ui, rect.min, &mut None);
        }
        title.paint(ui, rect.min + vec2(indent, 0.0), &mut None);
        ui.add_space(self.em * 0.6);
    }

    /// Una versión anterior: una línea que la despliega o la pliega.
    fn folded(&self, ui: &mut Ui, shown: &mut Shown) {
        let width = ui.available_width();
        let pad = vec2(self.em * 0.8, self.em * 0.55);
        let mut line = plain(if shown.open { "⏷  " } else { "⏵  " });
        line.push(Span {
            text: shown.release.version.to_string(),
            style: Style::Strong,
        });
        line.extend(plain("  ·  "));
        line.extend(shown.notes.tagline.iter().cloned());
        let text = self.text(ui, &line, &self.body, self.text, width - 2.0 * pad.x);
        let size = vec2(width, text.height() + 2.0 * pad.y);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        let visuals = ui.style().interact(&response);
        let fill = if response.hovered() || response.has_focus() {
            visuals.weak_bg_fill
        } else {
            self.card
        };
        ui.painter().rect_filled(rect, self.radius, fill);
        // (Sin selección: aquí un clic despliega.)
        ui.painter().galley(rect.min + pad, text.galley, self.text);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, true, shown.release.version)
        });
        if response.clicked() {
            shown.open = !shown.open;
        }
        ui.add_space(self.em * 0.5);
    }

    /// Lo que trae una versión, por grupos, y el enlace a todos sus cambios.
    fn release(&self, ui: &mut Ui, shown: &Shown, first: bool, clicked: &mut Option<String>) {
        // La entrada de la primera va en la cabecera.
        if !first && !shown.notes.intro.is_empty() {
            let mut parts = vec![];
            let width = ui.available_width();
            let at = vec2(0.0, self.em * 0.5);
            let bottom = self.blocks(ui, &shown.notes.intro, at, width, &mut parts);
            let (rect, _) = ui.allocate_exact_size(vec2(width, bottom), Sense::hover());
            self.paint(ui, rect.min, &parts, clicked);
        }
        for group in &shown.notes.groups {
            ui.add_space(self.em * 1.7);
            self.group(ui, group, clicked);
        }
        ui.add_space(self.em * 1.5);
        let version = shown.release.version;
        let link = vec![Span {
            text: trf!("Todos los cambios de la {version}, en GitHub", version),
            style: Style::Link(shown.release.url()),
        }];
        let link = self.text(ui, &link, &self.body, self.link, ui.available_width());
        self.flow(ui, &link, clicked);
        if !first {
            ui.add_space(self.em * 1.5);
        }
    }

    /// Un grupo: su título y sus mejoras, en una o dos columnas.
    fn group(&self, ui: &mut Ui, group: &Group, clicked: &mut Option<String>) {
        self.heading(ui, &group.icon, &group.title);
        let width = ui.available_width();
        if !group.body.is_empty() {
            let loose = Improvement {
                body: group.body.clone(),
                ..Improvement::default()
            };
            self.row(ui, std::slice::from_ref(&loose), width, clicked);
        }
        let columns = if width >= self.em * TWO_COLUMNS { 2 } else { 1 };
        // (Si sobra una, va a todo lo ancho.)
        for row in group.improvements.chunks(columns) {
            self.row(ui, row, width, clicked);
        }
    }

    /// Una fila de tarjetas, todas igual de altas.
    fn row(&self, ui: &mut Ui, row: &[Improvement], width: f32, clicked: &mut Option<String>) {
        let gap = self.gap();
        let each = (width - gap * (row.len() - 1) as f32) / row.len() as f32;
        let cards: Vec<Card> = row.iter().map(|item| self.card(ui, item, each)).collect();
        let height = cards
            .iter()
            .fold(0.0, |max: f32, card| max.max(card.height));
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        ui.add_space(gap);
        if !ui.is_rect_visible(rect) {
            // (Los de debajo tienen que seguir siendo los mismos para egui, o
            // lo seleccionado en ellos se soltaría al irse esta fila.)
            let texts = |card: &Card| card.parts.len() + usize::from(card.place.is_some());
            ui.skip_ahead_auto_ids(cards.iter().map(texts).sum());
            return;
        }
        for (n, card) in cards.iter().enumerate() {
            let corner = rect.min + vec2(n as f32 * (each + gap), 0.0);
            let rect = Rect::from_min_size(corner, vec2(each, height));
            ui.painter().rect(
                rect,
                self.radius,
                self.card,
                self.border,
                egui::StrokeKind::Inside,
            );
            self.paint(ui, rect.min, &card.parts, clicked);
            if let Some(place) = &card.place {
                let margin = self.em * CARD_MARGIN;
                let at = pos2(
                    rect.left() + margin,
                    rect.bottom() - margin - place.height(),
                );
                place.paint(ui, at, clicked);
            }
        }
    }

    /// Maqueta una mejora para una tarjeta de este ancho.
    fn card(&self, ui: &Ui, item: &Improvement, width: f32) -> Card {
        let margin = self.em * CARD_MARGIN;
        let width = width - 2.0 * margin;
        let mut parts = vec![];
        let mut y = margin;
        if !item.title.is_empty() {
            let title = self.text(ui, &item.title, &self.bigger(1.1), self.strong, width);
            y += title.height() + self.em * 0.35;
            parts.push(Placed {
                at: vec2(margin, margin),
                text: title,
                bullet: None,
            });
        }
        y = self.blocks(ui, &item.body, vec2(margin, y), width, &mut parts);
        let place = item.place.as_ref().map(|place| {
            let place = self.text(ui, place, &self.small, self.weak, width);
            y += self.em * 0.7 + place.height();
            place
        });
        Card {
            parts,
            place,
            height: y + margin,
        }
    }
}

/// Aire dentro de una tarjeta, en letras.
const CARD_MARGIN: f32 = 1.0;

/// Las novedades que esperan a que GodRemote acabe de abrirse.
pub(super) struct WhatsNewUi {
    pending: Vec<&'static Release>,
    /// GodRemote se ha abierto para otra cosa (un destino, un enlace, un
    /// espacio de trabajo): la pestaña sale detrás.
    behind: bool,
}

impl WhatsNewUi {
    /// Mira qué toca enseñar. Tiene que ser lo primero del arranque: véase
    /// [`whats_new::at_startup`].
    pub(super) fn load() -> Self {
        Self {
            pending: whats_new::at_startup(&crate::paths::data_dir()),
            behind: false,
        }
    }
}

/// La pestaña es la de las novedades.
fn is_whats_new(tab: &Tab) -> bool {
    matches!(tab.kind, TabKind::WhatsNew(_))
}

impl App {
    /// En cada fotograma, después de reabrir lo de la última vez: abre la
    /// pestaña cuando ya no queda nada del arranque por delante.
    pub(super) fn whats_new_tick(&mut self) {
        if self.whats_new.pending.is_empty() {
            return;
        }
        self.whats_new.behind |= !self.launch.idle() || self.workspaces_busy();
        if !self.startup_settled() {
            return;
        }
        let releases = std::mem::take(&mut self.whats_new.pending);
        // Si no se puede apuntar que se han visto, saldrían en cada
        // arranque: mejor que no salgan. (Quedan en «Acerca de».)
        if whats_new::mark_seen(&crate::paths::data_dir()).is_err() {
            return;
        }
        let front = self.active;
        let alone = self.tabs.get(front).is_none();
        self.push_whats_new(releases);
        if self.whats_new.behind && !alone {
            self.active = front;
        }
    }

    /// El botón de «Acerca de» y la orden de la paleta: todas las versiones
    /// que lleva el ejecutable, en la pestaña que ya hubiera o en una nueva.
    pub(super) fn open_whats_new(&mut self) {
        // Si aún no habían salido solas, ya no hace falta.
        self.whats_new.pending.clear();
        let _ = whats_new::mark_seen(&crate::paths::data_dir());
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            if let TabKind::WhatsNew(view) = &mut tab.kind {
                view.show(RELEASES);
                self.show_tab(index);
                return;
            }
        }
        self.push_whats_new(RELEASES);
    }

    fn push_whats_new(&mut self, releases: impl IntoIterator<Item = &'static Release>) {
        let over = self.tabs.get(self.active).map(|tab| tab.id);
        let view = WhatsNewView::new(releases, over);
        let title = tr("Novedades").to_string();
        self.push_tab(title, None, TabKind::WhatsNew(Box::new(view)));
    }

    /// La pestaña que se tiene delante, sin contar la de las novedades: con
    /// ella delante, la que tapa.
    pub(super) fn front_tab(&self) -> Option<u64> {
        let tab = self.tabs.get(self.active)?;
        match &tab.kind {
            TabKind::WhatsNew(view) => view.over,
            _ => Some(tab.id),
        }
    }

    /// No hay nada abierto. (Las novedades no son trabajo de nadie.)
    pub(super) fn nothing_open(&self) -> bool {
        self.tabs.iter().all(is_whats_new)
    }

    /// Dónde está la pestaña que tapaba la de las novedades, al cerrarla. (Si
    /// ahora va en su propia ventana, en la principal no se vuelve a ella.)
    pub(super) fn under_whats_new(&self, closed: &Tab) -> Option<usize> {
        let TabKind::WhatsNew(view) = &closed.kind else {
            return None;
        };
        let under = view.over.filter(|id| !self.detach.has(*id))?;
        self.tabs.iter().position(|tab| tab.id == under)
    }

    /// Abre en el navegador un enlace de las novedades.
    pub(super) fn open_whats_new_link(&mut self, url: &str) {
        if let Err(error) = crate::paths::open_url(url) {
            self.notify(
                trf!("No se pudo abrir {ruta}: {error}", ruta = url, error),
                true,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Versiones de mentira, y la primera con todo lo que sabe decir una:
    /// listas, código, enlaces que saltan de línea, una mejora que sobra…
    const NEWEST: &str = "\
# El lema de la nueva

La entrada, con **fuerza** y con `código`.

## 💻 Un grupo

### Primera

Lo que hace la primera, con un [enlace que salta de línea porque es de lo más largo que se ha \
visto nunca en unas novedades de una aplicación como esta](https://ejemplo.es/largo) al final.

> ⚙ Ajustes ➡ General

### Segunda

Lo que hace la segunda.

### Tercera

Lo que hace la tercera.

## 🔧 Arreglos

- Un arreglo que ocupa bastante más de una línea cuando la pestaña es estrecha, para ver la sangría.
  - Uno de dentro.
- Otro arreglo.
- El de la completa. {completa}
";
    const OLDER: &str =
        "# El lema de la vieja\n\n## 🔌 Al conectar\n\n### Lo de entonces\n\nAlgo.\n";

    static MADE_UP: [Release; 3] = [
        Release {
            version: "9.2.0",
            es: NEWEST,
            en: "# The motto",
        },
        Release {
            version: "9.1.0",
            es: OLDER,
            en: "",
        },
        Release {
            version: "9.0.0",
            es: "# La primera",
            en: "",
        },
    ];

    /// Pinta la pestaña con egui, sin ventana, y lee lo que queda en
    /// pantalla.
    struct Harness {
        ctx: egui::Context,
        view: WhatsNewView,
        size: Vec2,
        texts: Vec<(String, Rect)>,
        clicked: Option<String>,
        time: f64,
    }

    impl Harness {
        fn new(releases: &'static [Release], lang: Lang, size: Vec2) -> Self {
            Self::with_letters(releases, lang, size, 1.0)
        }

        /// Lo mismo, con las letras `times` veces más grandes.
        fn with_letters(releases: &'static [Release], lang: Lang, size: Vec2, times: f32) -> Self {
            let mut view = WhatsNewView::new(releases, None);
            view.read_in(lang);
            let ctx = egui::Context::default();
            ctx.all_styles_mut(|style| {
                for font in style.text_styles.values_mut() {
                    font.size *= times;
                }
            });
            let mut h = Self {
                ctx,
                view,
                size,
                texts: vec![],
                clicked: None,
                time: 0.0,
            };
            h.settle();
            h
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            self.time += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let (view, clicked) = (&mut self.view, &mut self.clicked);
            let mut output = self.ctx.run_ui(input, |ui| {
                if let Some(url) = view.page(ui) {
                    *clicked = Some(url);
                }
            });
            output.textures_delta.clear();
            fn collect(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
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
            for _ in 0..3 {
                self.frame(vec![]);
            }
        }

        fn rect(&self, text: &str) -> Rect {
            let found = self.texts.iter().find(|(t, _)| t.contains(text));
            let Some((_, rect)) = found else {
                panic!("no se ve «{text}»: {:?}", self.all());
            };
            *rect
        }

        fn sees(&self, text: &str) -> bool {
            self.texts.iter().any(|(t, _)| t.contains(text))
        }

        fn all(&self) -> Vec<&str> {
            self.texts.iter().map(|(t, _)| t.as_str()).collect()
        }

        fn click(&mut self, pos: Pos2) {
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            self.frame(vec![press(true)]);
            self.frame(vec![press(false)]);
            self.settle();
        }
    }

    /// Alta como para que quepa todo sin desplazarla.
    const TALL: f32 = 9000.0;

    /// El texto de unos trozos, sin estilos.
    fn text_of(spans: &[Span]) -> String {
        spans.iter().map(|span| span.text.as_str()).collect()
    }

    #[test]
    fn everything_in_the_file_is_on_the_page_in_both_languages() {
        let versions = RELEASES
            .iter()
            .flat_map(|release| [(release, Lang::Es), (release, Lang::En)]);
        for (release, lang) in versions {
            let alone = std::slice::from_ref(release);
            let h = Harness::new(alone, lang, vec2(1000.0, TALL));
            let notes = read(release, lang);
            let mut texts = vec![notes.tagline.clone()];
            let mut blocks = notes.intro.clone();
            for group in &notes.groups {
                texts.push(group.title.clone());
                texts.push(plain(&group.icon));
                blocks.extend(group.body.iter().cloned());
                for item in &group.improvements {
                    texts.push(item.title.clone());
                    blocks.extend(item.body.iter().cloned());
                    texts.extend(item.place.clone());
                }
            }
            texts.extend(blocks.into_iter().map(|block| match block {
                Block::Paragraph(spans) | Block::Bullet { text: spans, .. } => spans,
            }));
            for spans in texts {
                let text = text_of(&spans);
                let version = release.version;
                assert!(
                    h.all().contains(&text.as_str()),
                    "{version}: no se ve «{text}»"
                );
            }
        }
    }

    #[test]
    fn the_hardened_edition_does_not_show_what_it_does_not_have() {
        let h = Harness::new(&MADE_UP, Lang::Es, vec2(1000.0, TALL));
        assert!(h.sees("Otro arreglo."));
        assert_eq!(h.sees("El de la completa."), crate::HAS_EMBEDDED_RDP);
        assert!(!h.sees("{completa}"));
    }

    #[test]
    fn it_starts_from_the_top_every_time_it_is_opened() {
        let mut h = Harness::new(RELEASES, Lang::Es, vec2(1000.0, 500.0));
        let top = h.rect("Novedades de la").top();
        h.frame(vec![
            egui::Event::PointerMoved(pos2(500.0, 250.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -300.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        for _ in 0..30 {
            h.frame(vec![]);
        }
        assert!(!h.sees("Novedades de la") || h.rect("Novedades de la").top() < top);
        h.view.show(RELEASES);
        h.settle();
        assert_eq!(h.rect("Novedades de la").top(), top);
    }

    /// Ni fuera de la pestaña ni unos encima de otros, en ningún ancho ni con
    /// ningún tamaño de letra.
    #[test]
    fn the_texts_fit_whatever_the_width() {
        let widths = [240.0, 330.0, 520.0, 640.0, 800.0, 1000.0, 1900.0];
        for (width, times) in widths.into_iter().flat_map(|w| [(w, 1.0), (w * 1.7, 1.7)]) {
            for releases in [RELEASES, &MADE_UP[..]] {
                let size = vec2(width, TALL * 2.0);
                let h = Harness::with_letters(releases, Lang::Es, size, times);
                for (n, (text, rect)) in h.texts.iter().enumerate() {
                    let inside = rect.left() >= 0.0 && rect.right() <= width;
                    assert!(inside, "a {width}, se sale «{text}»: {rect:?}");
                    for (other, beside) in &h.texts[n + 1..] {
                        let apart = !rect.shrink(1.0).intersects(beside.shrink(1.0));
                        assert!(apart, "a {width}, «{text}» pisa «{other}»");
                    }
                }
            }
        }
    }

    #[test]
    fn the_improvements_go_in_two_columns_if_there_is_room() {
        let wide = Harness::new(&MADE_UP, Lang::Es, vec2(1000.0, TALL));
        let (first, second) = (wide.rect("Primera"), wide.rect("Segunda"));
        assert_eq!(first.top(), second.top());
        assert!(second.left() > first.right());
        // La que sobra, debajo y a todo lo ancho.
        let third = wide.rect("Tercera");
        assert!(third.top() > first.bottom() && third.left() == first.left());

        let narrow = Harness::new(&MADE_UP, Lang::Es, vec2(420.0, TALL));
        let (first, second) = (narrow.rect("Primera"), narrow.rect("Segunda"));
        assert!(second.top() > first.bottom() && second.left() == first.left());
    }

    #[test]
    fn older_versions_are_folded_and_open_with_a_click() {
        let mut h = Harness::new(&MADE_UP, Lang::Es, vec2(1000.0, TALL));
        assert!(h.sees("Novedades de la 9.2.0") && h.sees("Lo que hace la primera"));
        assert!(h.sees("Versiones anteriores"));
        assert!(h.sees("9.1.0  ·  El lema de la vieja") && !h.sees("Lo de entonces"));
        h.click(h.rect("9.1.0").center());
        assert!(h.sees("Lo de entonces") && h.sees("Todos los cambios de la 9.1.0"));
        // Cada una por su cuenta, y otro clic la pliega.
        assert!(!h.sees("Todos los cambios de la 9.0.0"));
        h.click(h.rect("9.1.0  ·").center());
        assert!(!h.sees("Lo de entonces"));
        // Con una sola no hay de qué hablar.
        let h = Harness::new(&MADE_UP[..1], Lang::Es, vec2(1000.0, TALL));
        assert!(!h.sees("Versiones anteriores"));
    }

    #[test]
    fn a_link_asks_to_open_its_address() {
        let mut h = Harness::new(&MADE_UP, Lang::Es, vec2(1000.0, TALL));
        h.click(h.rect("Todos los cambios de la 9.2.0").center());
        let page = crate::update_check::PROJECT_URL;
        assert_eq!(
            h.clicked.take(),
            Some(format!("{page}/releases/tag/v9.2.0"))
        );
        // Uno que ocupa varias líneas, por la primera y por la siguiente.
        let text = h.rect("Lo que hace la primera");
        let line = Look::of_test(&egui::Context::default()).em * 1.4;
        h.click(pos2(text.left() + 4.0, text.top() + line * 1.5));
        assert_eq!(
            h.clicked.take().as_deref(),
            Some("https://ejemplo.es/largo")
        );
        // El texto de alrededor no abre nada.
        h.click(text.left_top() + vec2(10.0, 8.0));
        assert_eq!(h.clicked, None);
    }

    #[test]
    fn the_letters_are_in_the_fonts() {
        for release in RELEASES {
            for lang in [Lang::Es, Lang::En] {
                let h = Harness::new(std::slice::from_ref(release), lang, vec2(1000.0, TALL));
                let body = Look::of_test(&h.ctx).body;
                for c in h.all().concat().chars().chain("✨⏵⏷".chars()) {
                    let found = h.ctx.fonts_mut(|fonts| fonts.has_glyph(&body, c));
                    assert!(found, "{}: no se puede pintar {c:?}", release.version);
                }
            }
        }
    }

    #[test]
    fn the_dot_of_the_tab_stands_out_until_it_is_seen() {
        let visuals = egui::Visuals::dark();
        let mut view = WhatsNewView::new(&MADE_UP, None);
        let before = view.tab_color(&visuals);
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            view.ui(ui);
        });
        output.textures_delta.clear();
        assert_ne!(view.tab_color(&visuals), before);
    }

    /// Con cualquier tema y con acentos que no van con él, el color de los
    /// iconos y del lema se lee sobre la cabecera.
    #[test]
    fn the_accent_can_always_be_read() {
        use crate::theme::{Rgb, Theme};
        for mut theme in Theme::builtins() {
            let own = theme.ui.accent;
            for accent in [
                own,
                Rgb::hex(0xffcc00),
                Rgb::hex(0x1a73e8),
                Rgb::hex(0x808080),
            ] {
                theme.ui.accent = accent;
                let ctx = egui::Context::default();
                theme.apply(&ctx);
                let look = Look::of_test(&ctx);
                let ratio = contrast(look.accent, look.cover);
                assert!(ratio >= 4.5, "{}, {accent:?}: {ratio}", theme.name);
            }
        }
    }

    impl Look {
        fn of_test(ctx: &egui::Context) -> Self {
            let mut look = None;
            let input = egui::RawInput::default();
            let mut output = ctx.run_ui(input, |ui| look = Some(Self::of(ui)));
            output.textures_delta.clear();
            look.unwrap()
        }
    }
}
