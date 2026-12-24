//! El lienzo de las felicitaciones: letras sueltas, luces y polígonos que se
//! acumulan en **una sola malla** por fotograma.
//!
//! Nada se maqueta carácter a carácter. De cada tamaño se le pide a egui un
//! muestrario con todos los signos de una vez (lo guarda él entre
//! fotogramas) y de ahí se copia el trozo del atlas que toca, así que mil
//! copos cuestan mil rectángulos y no mil textos.
//!
//! Aquí no hay reloj ni azar: el tiempo llega de fuera y lo que parece azar
//! sale de [`dice`], que da siempre lo mismo para los mismos números. Dos
//! fotogramas del mismo instante son iguales.

use egui::epaint::{Vertex, WHITE_UV};
use egui::{Align2, Color32, Context, FontFamily, FontId, Mesh, Pos2, Rect, Vec2, pos2, vec2};

/// Un instante de una escena y dónde se pinta: es todo lo que necesita para
/// saber qué se ve.
pub(super) struct Moment<'a> {
    pub ctx: &'a Context,
    pub rect: Rect,
    /// Segundos desde que empezó.
    pub t: f32,
    /// De aquí sale todo lo que parece azar.
    pub seed: u64,
    /// Tamaño de la letra de la interfaz, el de los ajustes.
    pub font: f32,
    /// El tema es claro.
    pub light: bool,
}

/// Signos del muestrario. Separados por espacios al pedirlos: así un tipo de
/// letra con ligaduras (`=>`, `!=`) no los junta.
pub(super) const SIGNS: &str = "!\"#$%&'()*+,-./0123456789:;<=>?@\
ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~";

/// Los de los tamaños grandes, que ocupan mucho atlas: solo las cifras…
pub(super) const DIGITS: &str = "0123456789";

/// …o aquellos con los que bailan las letras del título.
const DANCERS: &str = "{}<>/#$&01;=+*";

/// Un signo en el atlas de letras.
#[derive(Clone, Copy)]
struct Glyph {
    /// Del centro de la celda a la esquina de arriba a la izquierda.
    offset: Vec2,
    size: Vec2,
    /// En téxeles: se normaliza al acabar, cuando el atlas ya no crece.
    uv: Rect,
}

/// El muestrario de un tamaño de letra (de ancho fijo).
pub(super) struct Face {
    glyphs: [Option<Glyph>; 128],
    /// Lo que avanza cada signo.
    pub advance: f32,
    /// Alto de las cifras.
    pub height: f32,
    /// Del centro de una cifra a la línea de base.
    baseline: f32,
}

impl Face {
    pub fn new(ctx: &Context, size: f32, signs: &str) -> Self {
        let mut text = String::with_capacity(signs.len() * 2);
        for sign in signs.chars() {
            text.push(sign);
            text.push(' ');
        }
        let font = FontId::new(size, FontFamily::Monospace);
        let galley = ctx.fonts_mut(|f| f.layout_no_wrap(text, font, Color32::WHITE));
        let mut face = Self {
            glyphs: [None; 128],
            advance: size * 0.6,
            height: size * 0.73,
            baseline: size * 0.365,
        };
        let glyphs = || galley.rows.iter().flat_map(|row| &row.glyphs);
        // El centro de la celda es el de un cero: las cifras quedan clavadas
        // en su sitio y lo demás, en su misma línea.
        if let Some(zero) = glyphs().find(|g| g.chr == '0' && !g.uv_rect.is_nothing()) {
            face.advance = zero.advance_width;
            face.height = zero.uv_rect.size.y;
            face.baseline = -(zero.uv_rect.offset.y + zero.uv_rect.size.y / 2.0);
        }
        for glyph in glyphs() {
            let uv = glyph.uv_rect;
            let Some(slot) = face.glyphs.get_mut(glyph.chr as usize) else {
                continue;
            };
            if uv.is_nothing() {
                continue;
            }
            *slot = Some(Glyph {
                offset: vec2(
                    uv.offset.x - glyph.advance_width / 2.0,
                    uv.offset.y + face.baseline,
                ),
                size: uv.size,
                uv: Rect::from_min_max(
                    pos2(uv.min[0].into(), uv.min[1].into()),
                    pos2(uv.max[0].into(), uv.max[1].into()),
                ),
            });
        }
        face
    }
}

/// La malla de un fotograma.
pub(super) struct Stage {
    mesh: Mesh,
    ppp: f32,
    /// Lo que ocupa cada renglón y cada rótulo.
    #[cfg(test)]
    pub written: Vec<Rect>,
}

impl Stage {
    pub fn new(ctx: &Context) -> Self {
        Self {
            mesh: Mesh::default(),
            ppp: ctx.pixels_per_point(),
            #[cfg(test)]
            written: vec![],
        }
    }

    /// La malla lista para pintar, con todo a la opacidad `opacity`. Hay que
    /// llamarla cuando ya no quede texto por maquetar en este fotograma: el
    /// atlas puede crecer, y lo que se ha copiado de él va en téxeles.
    pub fn finish(mut self, ctx: &Context, opacity: f32) -> Mesh {
        let [width, height] = ctx.fonts(|f| f.font_image_size());
        let scale = vec2(1.0 / width as f32, 1.0 / height as f32);
        let fade = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        for vertex in &mut self.mesh.vertices {
            vertex.uv = (vertex.uv.to_vec2() * scale).to_pos2();
            if fade < 255 {
                vertex.color = vertex.color.gamma_multiply_u8(fade);
            }
        }
        self.mesh
    }

    fn vertex(&mut self, pos: Pos2, color: Color32) -> u32 {
        let index = self.mesh.vertices.len() as u32;
        self.mesh.vertices.push(Vertex {
            pos,
            uv: WHITE_UV,
            color,
        });
        index
    }

    fn quad(&mut self, corners: [Pos2; 4], uv: Rect, colors: [Color32; 2]) {
        let first = self.mesh.vertices.len() as u32;
        let [top, bottom] = colors;
        for (pos, uv, color) in [
            (corners[0], uv.left_top(), top),
            (corners[1], uv.right_top(), top),
            (corners[2], uv.right_bottom(), bottom),
            (corners[3], uv.left_bottom(), bottom),
        ] {
            self.mesh.vertices.push(Vertex { pos, uv, color });
        }
        self.mesh.indices.extend_from_slice(&[
            first,
            first + 1,
            first + 2,
            first,
            first + 2,
            first + 3,
        ]);
    }

    fn snap(&self, value: f32) -> f32 {
        (value * self.ppp).round() / self.ppp
    }

    // --- Letras ------------------------------------------------------------

    /// Un signo quieto, con su centro en `center`: cae en píxeles enteros y
    /// se ve nítido.
    pub fn sign(&mut self, face: &Face, sign: char, center: Pos2, color: Color32) {
        self.sign_shaded(face, sign, center, [color; 2]);
    }

    /// Lo mismo, con un color arriba y otro abajo.
    pub fn sign_shaded(&mut self, face: &Face, sign: char, center: Pos2, colors: [Color32; 2]) {
        let Some(glyph) = face.glyphs.get(sign as usize).copied().flatten() else {
            return;
        };
        let min = center + glyph.offset;
        let min = pos2(self.snap(min.x), self.snap(min.y));
        let rect = Rect::from_min_size(min, glyph.size);
        self.quad(corners(rect), glyph.uv, colors);
    }

    /// Un signo en movimiento: en cualquier punto, con su tamaño y su giro.
    pub fn sign_moving(
        &mut self,
        face: &Face,
        sign: char,
        center: Pos2,
        scale: Vec2,
        angle: f32,
        color: Color32,
    ) {
        let Some(glyph) = face.glyphs.get(sign as usize).copied().flatten() else {
            return;
        };
        let rect = Rect::from_min_size(glyph.offset.to_pos2(), glyph.size);
        let (sin, cos) = angle.sin_cos();
        let place = |p: Pos2| {
            let (x, y) = (p.x * scale.x, p.y * scale.y);
            center + vec2(x * cos - y * sin, x * sin + y * cos)
        };
        self.quad(corners(rect).map(place), glyph.uv, [color; 2]);
    }

    /// Un signo pintado sobre una cara que se ve en escorzo: `plate` son sus
    /// esquinas en pantalla (arriba a la izquierda y siguiendo el reloj) y
    /// `size` lo que mide de frente, en puntos del muestrario.
    pub fn sign_on(
        &mut self,
        face: &Face,
        sign: char,
        plate: [Pos2; 4],
        size: Vec2,
        colors: [Color32; 2],
    ) {
        let Some(glyph) = face.glyphs.get(sign as usize).copied().flatten() else {
            return;
        };
        let rect = Rect::from_min_size(glyph.offset.to_pos2(), glyph.size);
        let place = |p: Pos2| {
            let (x, y) = (p.x / size.x + 0.5, p.y / size.y + 0.5);
            let top = plate[0].lerp(plate[1], x);
            let bottom = plate[3].lerp(plate[2], x);
            top.lerp(bottom, y)
        };
        #[cfg(test)]
        let first = self.mesh.vertices.len();
        self.quad(corners(rect).map(place), glyph.uv, colors);
        #[cfg(test)]
        self.note(first);
    }

    /// Un renglón de letra de ancho fijo, signo a signo, centrado en
    /// `center`. Para rótulos sueltos: no hace falta maquetarlos.
    pub fn label(&mut self, face: &Face, text: &str, center: Pos2, angle: f32, color: Color32) {
        #[cfg(test)]
        let first = self.mesh.vertices.len();
        let count = text.chars().count() as f32;
        let (sin, cos) = angle.sin_cos();
        for (n, sign) in text.chars().enumerate() {
            let x = (n as f32 - (count - 1.0) / 2.0) * face.advance;
            let at = center + vec2(x * cos, x * sin);
            self.sign_moving(face, sign, at, Vec2::splat(1.0), angle, color);
        }
        #[cfg(test)]
        self.note(first);
    }

    /// Un texto maquetado por egui (con su espaciado de verdad), letra a
    /// letra. `paint` recibe el número de la letra y el centro de su caja y
    /// dice cómo va: dónde se ha movido, a qué tamaño y con qué colores
    /// (arriba y abajo). `None` no la pinta.
    pub fn text(
        &mut self,
        galley: &egui::Galley,
        min: Pos2,
        mut paint: impl FnMut(usize, Pos2) -> Option<Letter>,
    ) {
        #[cfg(test)]
        let first = self.mesh.vertices.len();
        let min = pos2(self.snap(min.x), self.snap(min.y));
        let mut n = 0;
        for row in &galley.rows {
            for glyph in &row.glyphs {
                let uv = glyph.uv_rect;
                let index = n;
                n += 1;
                if uv.is_nothing() {
                    continue;
                }
                let corner = row.pos.to_vec2() + glyph.pos.to_vec2() + uv.offset;
                let corner = min + vec2(self.snap(corner.x), self.snap(corner.y));
                let rect = Rect::from_min_size(corner, uv.size);
                let Some(letter) = paint(index, rect.center()) else {
                    continue;
                };
                let place =
                    |p: Pos2| rect.center() + (p - rect.center()) * letter.scale + letter.shift;
                self.quad(
                    corners(rect).map(place),
                    Rect::from_min_max(
                        pos2(uv.min[0].into(), uv.min[1].into()),
                        pos2(uv.max[0].into(), uv.max[1].into()),
                    ),
                    letter.colors,
                );
            }
        }
        #[cfg(test)]
        self.note(first);
    }

    // --- Formas --------------------------------------------------------------

    pub fn rect(&mut self, rect: Rect, color: Color32) {
        self.shade(rect, color, color);
    }

    /// Un rectángulo que pasa de un color a otro de arriba abajo.
    pub fn shade(&mut self, rect: Rect, top: Color32, bottom: Color32) {
        let uv = Rect::from_min_max(WHITE_UV, WHITE_UV);
        self.quad(corners(rect), uv, [top, bottom]);
    }

    /// Un cuadrilátero cualquiera.
    pub fn plate(&mut self, corners: [Pos2; 4], top: Color32, bottom: Color32) {
        let uv = Rect::from_min_max(WHITE_UV, WHITE_UV);
        self.quad(corners, uv, [top, bottom]);
    }

    /// Una banda de columnas con varias alturas: cada columna trae sus
    /// puntos y colores, todas los mismos. Para el suelo y la aurora.
    pub fn band<const N: usize>(&mut self, columns: impl Iterator<Item = [(Pos2, Color32); N]>) {
        let mut before: Option<u32> = None;
        for column in columns {
            let first = self.mesh.vertices.len() as u32;
            for (pos, color) in column {
                self.vertex(pos, color);
            }
            if let Some(left) = before {
                for n in 0..N as u32 - 1 {
                    let (a, b) = (left + n, first + n);
                    self.mesh
                        .indices
                        .extend_from_slice(&[a, b, b + 1, a, b + 1, a + 1]);
                }
            }
            before = Some(first);
        }
    }

    /// Una luz: suma su color a lo que haya, y se apaga hacia fuera sin que
    /// se le note el borde.
    pub fn glow(&mut self, center: Pos2, radius: f32, color: Color32) {
        self.blot(center, Vec2::splat(radius), color.additive());
    }

    /// Lo mismo, aplastada (la que cae sobre la nieve, la de una ciudad).
    pub fn glow_flat(&mut self, center: Pos2, radius: Vec2, color: Color32) {
        self.blot(center, radius, color.additive());
    }

    /// Una mancha de cualquier color con el borde perdido: una sombra.
    pub fn blot(&mut self, center: Pos2, radius: Vec2, color: Color32) {
        if color == Color32::TRANSPARENT || radius.min_elem() <= 0.0 {
            return;
        }
        // Varios anillos: con uno solo se vería un cono.
        const RINGS: [(f32, f32); 5] = [
            (0.16, 0.80),
            (0.34, 0.47),
            (0.55, 0.19),
            (0.78, 0.045),
            (1.0, 0.0),
        ];
        let sides = if radius.max_elem() > 60.0 { 32 } else { 14 };
        let middle = self.vertex(center, color);
        let mut inner = middle;
        for (ring, (reach, strength)) in RINGS.into_iter().enumerate() {
            let shade = color.gamma_multiply(strength);
            let first = self.mesh.vertices.len() as u32;
            for n in 0..sides {
                let angle = n as f32 / sides as f32 * std::f32::consts::TAU;
                let (sin, cos) = angle.sin_cos();
                self.vertex(center + vec2(cos * radius.x, sin * radius.y) * reach, shade);
            }
            for n in 0..sides {
                let next = (n + 1) % sides;
                if ring == 0 {
                    self.mesh
                        .indices
                        .extend_from_slice(&[middle, first + n, first + next]);
                } else {
                    self.mesh.indices.extend_from_slice(&[
                        inner + n,
                        first + n,
                        first + next,
                        inner + n,
                        first + next,
                        inner + next,
                    ]);
                }
            }
            inner = first;
        }
    }

    /// Un anillo de luz, con los dos bordes perdidos.
    pub fn ring(&mut self, center: Pos2, radius: f32, width: f32, color: Color32) {
        const SIDES: usize = 64;
        let color = color.additive();
        self.band((0..=SIDES).map(|n| {
            let angle = n as f32 / SIDES as f32 * std::f32::consts::TAU;
            let way = Vec2::angled(angle);
            [
                (
                    center + way * (radius - width).max(0.0),
                    Color32::TRANSPARENT,
                ),
                (center + way * radius, color),
                (center + way * (radius + width * 0.35), Color32::TRANSPARENT),
            ]
        }));
    }

    /// Un polígono estrellado visto desde `center` (todos sus vértices se ven
    /// desde ahí), con el centro de un color y el borde de otro, y el filo
    /// suavizado.
    pub fn fan(&mut self, center: Pos2, edge: &[Pos2], inner: Color32, outer: Color32) {
        let feather = 1.0 / self.ppp;
        let middle = self.vertex(center, inner);
        let first = self.mesh.vertices.len() as u32;
        let count = edge.len() as u32;
        for corner in edge {
            let out = (*corner - center).normalized() * (feather / 2.0);
            self.vertex(*corner - out, outer);
            self.vertex(*corner + out, Color32::TRANSPARENT);
        }
        for n in 0..count {
            let (a, b) = (first + n * 2, first + (n + 1) % count * 2);
            self.mesh
                .indices
                .extend_from_slice(&[middle, a, b, a, a + 1, b + 1, a, b + 1, b]);
        }
    }

    /// Un disco.
    pub fn disc(&mut self, center: Pos2, radius: f32, inner: Color32, outer: Color32) {
        let sides = (radius * self.ppp * 1.6).clamp(8.0, 40.0) as usize;
        let mut edge = [Pos2::ZERO; 40];
        for (n, corner) in edge.iter_mut().take(sides).enumerate() {
            let angle = n as f32 / sides as f32 * std::f32::consts::TAU;
            *corner = center + Vec2::angled(angle) * radius;
        }
        self.fan(center, &edge[..sides], inner, outer);
    }

    /// Un rectángulo con los extremos redondos.
    pub fn pill(&mut self, rect: Rect, color: Color32) {
        const HALF: usize = 12;
        let radius = rect.height().min(rect.width()) / 2.0;
        let mut edge = [Pos2::ZERO; HALF * 2];
        for (n, corner) in edge.iter_mut().enumerate() {
            let right = n < HALF;
            let turn = (n % HALF) as f32 / (HALF - 1) as f32 - if right { 0.5 } else { -0.5 };
            let from = if right {
                rect.right_center() - vec2(radius, 0.0)
            } else {
                rect.left_center() + vec2(radius, 0.0)
            };
            *corner = from + Vec2::angled(turn * std::f32::consts::PI) * radius;
        }
        self.fan(rect.center(), &edge, color, color);
    }

    /// Una raya de grosor `width`, con un color en cada punta y los lados
    /// suavizados.
    pub fn line(&mut self, from: Pos2, to: Pos2, width: f32, start: Color32, end: Color32) {
        let side = (to - from).normalized().rot90();
        let feather = 1.0 / self.ppp;
        let (inner, outer) = ((width - feather).max(0.0) / 2.0, (width + feather) / 2.0);
        self.band([(from, start), (to, end)].into_iter().map(|(at, color)| {
            [
                (at - side * outer, Color32::TRANSPARENT),
                (at - side * inner, color),
                (at + side * inner, color),
                (at + side * outer, Color32::TRANSPARENT),
            ]
        }));
    }

    /// Una estela: una raya que pasa por varios puntos, brillante en el
    /// centro y con los lados perdidos. Para miles de ellas.
    pub fn streak<const N: usize>(&mut self, points: [(Pos2, Color32); N], width: f32) {
        let side = (points[N - 1].0 - points[0].0).normalized().rot90() * width;
        self.band(points.into_iter().map(|(at, color)| {
            [
                (at - side, Color32::TRANSPARENT),
                (at, color),
                (at + side, Color32::TRANSPARENT),
            ]
        }));
    }

    /// Un punto de luz pequeño: ocho triángulos. Para miles de ellos.
    pub fn twinkle(&mut self, at: Pos2, radius: f32, color: Color32) {
        const SIDES: u32 = 8;
        let middle = self.vertex(at, color.additive());
        for n in 0..SIDES {
            let angle = n as f32 / SIDES as f32 * std::f32::consts::TAU;
            self.vertex(at + Vec2::angled(angle) * radius, Color32::TRANSPARENT);
        }
        for n in 0..SIDES {
            self.mesh.indices.extend_from_slice(&[
                middle,
                middle + 1 + n,
                middle + 1 + (n + 1) % SIDES,
            ]);
        }
    }

    /// Apunta lo que ocupa lo escrito a partir del vértice `first`.
    #[cfg(test)]
    fn note(&mut self, first: usize) {
        let mut area = Rect::NOTHING;
        for vertex in &self.mesh.vertices[first..] {
            area.extend_with(vertex.pos);
        }
        if area.is_positive() {
            self.written.push(area);
        }
    }
}

/// Cómo va una letra de un texto en este instante (véase [`Stage::text`]).
pub(super) struct Letter {
    pub shift: Vec2,
    pub scale: f32,
    pub colors: [Color32; 2],
}

impl Letter {
    /// Quieta y de un color.
    pub fn plain(color: Color32) -> Self {
        Self {
            shift: Vec2::ZERO,
            scale: 1.0,
            colors: [color; 2],
        }
    }
}

/// El título en grande: cada letra baila un instante entre signos de código
/// y se queda, con un destello. `age` son los segundos que lleva; `colors`,
/// los de arriba y abajo. Devuelve lo que ocupa entero.
#[allow(clippy::too_many_arguments)]
pub(super) fn title(
    stage: &mut Stage,
    m: &Moment,
    text: &str,
    at: Pos2,
    anchor: Align2,
    width: f32,
    size: f32,
    age: f32,
    colors: [u32; 2],
) -> Rect {
    const DANCE: f32 = 0.42;
    let galley = fit(m.ctx, text, FontFamily::Proportional, size, width);
    let rect = place(&galley, anchor, at);
    let size = galley.rows.first().map_or(size, |row| row.size.y / 1.2);
    let glow = smooth(age / 1.4);
    stage.glow_flat(
        rect.center(),
        vec2(rect.width() * 0.72, rect.height() * 1.25),
        tone(colors[1], 0.13 * glow),
    );
    let shine = age;
    let mut dancing = vec![];
    stage.text(&galley, rect.min, |n, center| {
        let age = age - n as f32 * 0.055 - 0.05 * dice(m.seed, n as u64, 21);
        if age <= 0.0 {
            return None;
        }
        if age < DANCE {
            dancing.push((n as u64, center, age / DANCE));
            return None;
        }
        let fresh = 1.0 - ease_out((age - DANCE) / 0.7);
        // Ya entero, un brillo lo recorre una vez.
        let far = (center.x - rect.left()) / rect.width() - (shine - 1.9) / 0.9;
        let shine = 0.85 * (-(far * 5.0).powi(2)).exp();
        let [top, low] =
            colors.map(|color| mix(tone(color, 1.0), Color32::WHITE, fresh.max(shine)));
        Some(Letter {
            shift: Vec2::ZERO,
            scale: 1.0 + 0.10 * fresh,
            colors: [top, low],
        })
    });
    if dancing.is_empty() {
        return rect;
    }
    let face = Face::new(m.ctx, (size * 0.8).round(), DANCERS);
    for (n, center, age) in dancing {
        let roll = dice(m.seed, n, 300 + (m.t * 20.0) as u64);
        let sign = pick(DANCERS.as_bytes(), roll);
        let color = mix(tone(0x7CFFB0, 1.0), tone(colors[1], 1.0), age);
        let center = pos2(center.x, rect.center().y);
        stage.sign(
            &face,
            sign,
            center,
            color.gamma_multiply(smooth(age / 0.3) * 0.85),
        );
    }
    rect
}

fn corners(rect: Rect) -> [Pos2; 4] {
    [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
}

/// Maqueta un renglón en el tamaño más grande que quepa en `width`, sin
/// pasar de `size`. Los tamaños van de medio en medio punto: al cambiar el
/// de la ventana no se llena el atlas de letras casi iguales.
pub(super) fn fit(
    ctx: &Context,
    text: &str,
    family: FontFamily,
    size: f32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let size = (size.max(6.0) * 2.0).floor() / 2.0;
    let layout = |size: f32| {
        let font = FontId::new(size, family.clone());
        ctx.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font, Color32::WHITE))
    };
    let galley = layout(size);
    let wide = galley.size().x;
    if wide <= width || wide <= 0.0 {
        return galley;
    }
    let smaller = (size * width / wide * 2.0).floor() / 2.0;
    layout(smaller.max(4.0))
}

/// Un tamaño de letra, de medio en medio punto (véase [`fit`]).
pub(super) fn quantize(size: f32) -> f32 {
    (size * 2.0).round().max(8.0) / 2.0
}

/// Lo que avanza la letra de ancho fijo, en tamaños de letra: depende del
/// tipo elegido en el tema.
pub(super) fn advance(ctx: &Context) -> f32 {
    const SIZE: f32 = 16.0;
    let wide = ctx.fonts_mut(|f| f.glyph_width(&FontId::monospace(SIZE), '0')) / SIZE;
    if wide > 0.1 { wide } else { 0.6 }
}

/// Dónde empieza un texto para que `anchor` caiga en `at`.
pub(super) fn place(galley: &egui::Galley, anchor: Align2, at: Pos2) -> Rect {
    anchor.anchor_size(at, galley.size())
}

/// La noche de fondo: del color de arriba al del horizonte, con sus
/// estrellas. Deja intuir la aplicación detrás.
pub(super) fn night(stage: &mut Stage, m: &Moment, colors: [u32; 3], stars: u64) {
    let r = m.rect;
    // Sobre un tema claro hay que tapar más para que se vea igual que sobre
    // uno oscuro.
    let alpha = if m.light { 0.972 } else { 0.93 };
    let [top, middle, low] = colors.map(|color| tone(color, alpha));
    let half = r.top() + r.height() * 0.55;
    stage.shade(
        Rect::from_min_max(r.min, pos2(r.right(), half)),
        top,
        middle,
    );
    stage.shade(Rect::from_min_max(pos2(r.left(), half), r.max), middle, low);
    let u = (r.width() / 1280.0).min(r.height() / 800.0).max(0.8);
    for n in 0..stars {
        let roll = |k: u64| dice(m.seed, n, k);
        let at = r.min + vec2(roll(1) * r.width(), roll(2).powf(1.3) * r.height() * 0.8);
        let shine = 0.55 + 0.45 * (m.t * (0.8 + roll(3) * 2.2) + roll(4) * 6.3).sin();
        let size = 1.1 + roll(5).powi(2) * 2.2;
        let color = tone(0xDCE8FF, (0.20 + 0.55 * roll(5)) * shine);
        stage.rect(Rect::from_center_size(at, Vec2::splat(size * u)), color);
    }
}

// --- Color ----------------------------------------------------------------

/// Un color con su opacidad (de 0 a 1).
pub(super) fn tone(rgb: u32, alpha: f32) -> Color32 {
    let [_, r, g, b] = rgb.to_be_bytes();
    Color32::from_rgb(r, g, b).gamma_multiply(alpha.clamp(0.0, 1.0))
}

/// De un color a otro.
pub(super) fn mix(from: Color32, to: Color32, t: f32) -> Color32 {
    from.lerp_to_gamma(to, t.clamp(0.0, 1.0))
}

// --- Curvas y azar repetible -------------------------------------------------

/// Cuánto se ha hecho, de 0 a 1, de algo que empieza en `from` y dura `len`.
pub(super) fn span(t: f32, from: f32, len: f32) -> f32 {
    ((t - from) / len).clamp(0.0, 1.0)
}

/// Arranca y frena con suavidad.
pub(super) fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Llega deprisa y frena.
pub(super) fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}

/// Se pasa un poco y vuelve.
pub(super) fn ease_back(x: f32) -> f32 {
    let y = x.clamp(0.0, 1.0) - 1.0;
    1.0 + y * y * (2.70158 * y + 1.70158)
}

/// Cae y bota.
pub(super) fn bounce(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let hop = |x: f32, from: f32, floor: f32| {
        let x = x - from;
        7.5625 * x * x + floor
    };
    if x < 1.0 / 2.75 {
        hop(x, 0.0, 0.0)
    } else if x < 2.0 / 2.75 {
        hop(x, 1.5 / 2.75, 0.75)
    } else if x < 2.5 / 2.75 {
        hop(x, 2.25 / 2.75, 0.9375)
    } else {
        hop(x, 2.625 / 2.75, 0.984_375)
    }
}

/// Un número entre 0 y 1 que depende solo de los que se le dan.
pub(super) fn dice(seed: u64, a: u64, b: u64) -> f32 {
    let mut x = seed
        .wrapping_add(a.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add(b.wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// Uno de una lista, según el azar.
pub(super) fn pick(signs: &[u8], roll: f32) -> char {
    let index = (roll * signs.len() as f32) as usize;
    signs[index.min(signs.len() - 1)] as char
}

/// Una ondulación suave y sin repetición a la vista, entre -1 y 1.
pub(super) fn wave(x: f32, phase: f32) -> f32 {
    ((x + phase).sin() + (x * 2.17 + phase * 1.7).sin() * 0.5 + (x * 0.53 - phase).sin() * 0.7)
        / 2.2
}
