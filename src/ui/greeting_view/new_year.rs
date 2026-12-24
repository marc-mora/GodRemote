//! Año Nuevo: 2026 y 2027 solo se diferencian en un bit (`11111101010` y
//! `11111101011`). A medianoche gira el último, y suben los cohetes.
//!
//! Todo sale del instante que se le pide (véase [`Moment`]): no guarda nada
//! entre un fotograma y otro.

use egui::{Align2, Color32, FontFamily, Pos2, Rect, Vec2, pos2, vec2};

use super::stage::{
    DIGITS, Face, Letter, Moment, SIGNS, Stage, advance, dice, ease_out, fit, mix, night, pick,
    place, quantize, smooth, span, title, tone, wave,
};
use crate::i18n::tr;

/// Lo que dura, con el fundido del final.
pub(super) const LENGTH: f32 = 10.8;

/// Las doce en punto.
const MIDNIGHT: f32 = 3.0;
/// Lo que tarda el último bit en dejar de girar.
const SPIN: f32 = 0.85;
const LAND: f32 = MIDNIGHT + SPIN;
/// Los bits se apartan para dejar sitio al título.
const LEAVE: f32 = LAND + 0.55;
const TITLE: f32 = LEAVE + 0.45;

/// 2026 en binario, y lo que vale cada bit.
const BITS: &[u8; 11] = b"11111101010";

/// Dónde va cada cosa en una ventana de este tamaño.
struct Layout {
    /// Lo que mide un punto del dibujo: 1 en una ventana de 1280×800.
    u: f32,
    /// Lo mismo, para los cohetes y la ciudad: en una ventana alta y
    /// estrecha crecen para llenar lo que sobra.
    sky: f32,
    /// Centro de los bits al principio y al final, y ancho de cada uno.
    bits: [Pos2; 2],
    cell: [f32; 2],
    title: Pos2,
    title_size: f32,
    width: f32,
    /// Altura a la que empieza el suelo.
    ground: f32,
}

impl Layout {
    fn new(r: Rect) -> Self {
        let (w, h) = (r.width() / 1280.0, r.height() / 800.0);
        let u = w.min(h);
        let (sky, low) = if h > w * 1.3 {
            ((w * h).sqrt().min(u * 1.7), 0.05)
        } else {
            (u, 0.0)
        };
        let x = r.center().x;
        let y = |k: f32| r.top() + r.height() * k;
        let wide = (r.width() * 0.84 / 11.0).min(r.height() * 0.128);
        Self {
            u,
            sky,
            bits: [pos2(x, y(0.40)), pos2(x, y(0.305 + low))],
            cell: [wide, wide * 0.48],
            title: pos2(x, y(0.445 + low)),
            title_size: (r.width() * 0.15).min(r.height() * 0.135),
            width: r.width() * 0.86,
            ground: y(1.0) - 40.0 * sky,
        }
    }
}

pub(super) fn paint(stage: &mut Stage, m: &Moment) {
    let l = Layout::new(m.rect);
    night(stage, m, [0x04060F, 0x0D1238, 0x34235E], 130);
    let r = m.rect;
    stage.glow_flat(
        pos2(r.center().x, r.bottom()),
        vec2(r.width() * 0.75, r.height() * 0.42),
        tone(0x7A3B8F, 0.22),
    );
    let sparks = Face::new(m.ctx, quantize(15.0 * l.sky), SIGNS);
    fireworks(stage, m, &l, &sparks);
    racks(stage, m, &l);
    let big = Face::new(m.ctx, quantize(l.cell[0] / advance(m.ctx) * 0.84), DIGITS);
    counter(stage, m, &l, &big, &sparks);
    farewell(stage, m, &l);
}

// --- El contador -------------------------------------------------------------

/// El hueco de una cifra del contador.
struct Slot<'a> {
    face: &'a Face,
    center: Pos2,
    /// Lo que mide de frente, sin aumentar.
    size: Vec2,
    zoom: f32,
    alpha: f32,
}

/// Una cifra en un rodillo de cuatro caras visto de frente. `turn` es la
/// cara que se ve: con decimales, pasando de una a la siguiente.
fn roller(
    stage: &mut Stage,
    slot: &Slot,
    turn: f32,
    sign: impl Fn(i32) -> char,
    ink: impl Fn(i32) -> [Color32; 2],
) {
    let (center, alpha) = (slot.center, slot.alpha);
    let size = slot.size * slot.zoom;
    let first = turn.floor() as i32;
    for side in [first, first + 1] {
        let angle = (side as f32 - turn) * std::f32::consts::FRAC_PI_2;
        let light = angle.cos();
        if light <= 0.02 {
            continue;
        }
        let edge = |by: f32| {
            let angle = angle + by * std::f32::consts::FRAC_PI_4;
            let reach = std::f32::consts::FRAC_1_SQRT_2;
            // La arista más cercana se ve algo más ancha.
            let near = 1.0 + 0.10 * (angle.cos() - reach);
            (center.y + size.y * reach * angle.sin(), size.x / 2.0 * near)
        };
        let ((top, wide), (bottom, low)) = (edge(-1.0), edge(1.0));
        let plate = [
            pos2(center.x - wide, top),
            pos2(center.x + wide, top),
            pos2(center.x + low, bottom),
            pos2(center.x - low, bottom),
        ];
        let shade = |color: u32| tone(color, alpha).gamma_multiply(0.35 + 0.65 * light);
        stage.plate(plate, shade(0x18264E), shade(0x0B1330));
        let ink = ink(side).map(|color| color.gamma_multiply(alpha * light.powf(0.7)));
        stage.sign_on(slot.face, sign(side), plate, slot.size, ink);
    }
}

/// Cuánto ha girado el último bit (en caras): coge carrerilla, da unas
/// vueltas y se clava en el uno, con el rebote de un contador mecánico.
fn turns(t: f32) -> f32 {
    const FACES: f32 = 5.0;
    let since = t - LAND;
    if since > 0.0 {
        return FACES + 0.11 * (-since * 9.0).exp() * (since * 30.0).sin();
    }
    let x = span(t, MIDNIGHT, SPIN);
    // Acelera como el cuadrado y frena algo más tarde.
    let eased = if x < 0.45 {
        x * x / 0.45
    } else {
        1.0 - (1.0 - x) * (1.0 - x) / 0.55
    };
    FACES * eased
}

fn counter(stage: &mut Stage, m: &Moment, l: &Layout, big: &Face, sparks: &Face) {
    let leave = smooth(span(m.t, LEAVE, 0.95));
    let center = l.bits[0].lerp(l.bits[1], leave);
    let cell = l.cell[0] + (l.cell[1] - l.cell[0]) * leave;
    let slot = |center: Pos2, alpha: f32| Slot {
        face: big,
        center,
        size: vec2(l.cell[0] * 0.90, l.cell[0] * 1.36),
        zoom: cell / l.cell[0],
        alpha,
    };
    let small = Face::new(
        m.ctx,
        quantize((m.font * 1.05).max(15.0 * l.u).min(l.cell[0] * 0.30)),
        SIGNS,
    );
    let last = center + vec2(5.0 * cell, 0.0);
    let since = m.t - LAND;
    if since > 0.0 {
        // El destello, detrás de los bits.
        let flash = (-since * 2.6).exp();
        stage.glow(
            last,
            cell * (1.9 + 3.0 * flash),
            tone(0xFFC65A, 0.30 + 0.60 * flash),
        );
        stage.ring(
            last,
            l.cell[0] * 7.5 * ease_out(since / 1.1),
            l.cell[0] * 0.30,
            tone(0xFFE2A0, 0.50 * (1.0 - span(since, 0.0, 1.1)).powi(2)),
        );
    }
    for (n, bit) in BITS.iter().enumerate() {
        let at = center + vec2((n as f32 - 5.0) * cell, 0.0);
        let age = m.t - 0.45 - n as f32 * 0.075;
        let shown = smooth(age / 0.25);
        if shown <= 0.0 {
            continue;
        }
        let one = *bit == b'1';
        let value = 1u32 << (10 - n);
        let on = [tone(0xF2FCFF, 1.0), tone(0x63CBFF, 1.0)];
        let off = [tone(0x5C74A8, 1.0), tone(0x3E5180, 1.0)];
        let gold = [tone(0xFFFBEA, 1.0), tone(0xFFB93F, 1.0)];
        if n == 10 {
            let digit = |side: i32| if side.rem_euclid(2) == 0 { '0' } else { '1' };
            let ink = |side: i32| if side.rem_euclid(2) == 0 { off } else { gold };
            // Antes de las doce tiembla.
            let shiver = smooth(span(m.t, MIDNIGHT - 0.9, 0.9)) * (1.0 - span(m.t, MIDNIGHT, 0.1));
            let at = at + vec2(0.0, (m.t * 55.0).sin() * 2.0 * l.u * shiver);
            let turn = turns(m.t) + 0.03 * shiver * (m.t * 41.0).sin();
            roller(stage, &slot(at, shown), turn, digit, ink);
        } else {
            // Se descifran de izquierda a derecha.
            let dance = age < 0.45;
            let sign = if dance {
                pick(b"01", dice(m.seed, n as u64, 40 + (m.t * 22.0) as u64))
            } else {
                *bit as char
            };
            let fresh = 1.0 - ease_out((age - 0.45) / 0.6);
            // Al caer el uno, los demás dan un latido, de derecha a izquierda.
            let beat = {
                let age = since - (10 - n) as f32 * 0.035;
                if age > 0.0 { (-age * 4.5).exp() } else { 0.0 }
            };
            let glow = if one { 1.0 } else { 0.0 };
            if one && !dance {
                stage.glow(at, cell * 1.05, tone(0x3FA9FF, 0.20 * glow + 0.25 * beat));
            }
            let ink = if one { on } else { off };
            let ink = ink.map(|color| mix(color, Color32::WHITE, 0.8 * fresh.max(beat)));
            roller(stage, &slot(at, shown), 0.0, |_| sign, |_| ink);
        }
        // Lo que vale cada uno.
        let fade =
            smooth(span(m.t, 1.25 + n as f32 * 0.04, 0.3)) * (1.0 - smooth(span(m.t, LEAVE, 0.35)));
        if fade > 0.0 {
            let counts = one || (n == 10 && since > 0.0);
            let color = if n == 10 && since > 0.0 {
                0xFFCB6B
            } else if counts {
                0x9CD8FF
            } else {
                0x4E6293
            };
            let at = at + vec2(0.0, cell * 0.68 + small.height * 1.5);
            stage.label(&small, &value.to_string(), at, 0.0, tone(color, fade));
        }
    }
    clock(stage, m, l);
    decimal(stage, m, l);
    // Las chispas que suelta el bit al asentarse.
    if (0.0..1.6).contains(&since) {
        for n in 0..56u64 {
            let roll = |k: u64| dice(m.seed, n, 700 + k);
            let life = 0.7 + 0.8 * roll(1);
            if since >= life {
                continue;
            }
            let angle = roll(2) * std::f32::consts::TAU;
            let far = l.cell[0] * (0.8 + 3.4 * roll(3)) * ease_out(since / life);
            let fall = l.cell[0] * 1.6 * since * since;
            let color = mix(tone(0xFFFFFF, 1.0), tone(0xFFB347, 1.0), since / life * 1.4);
            stage.sign_moving(
                sparks,
                pick(b"0101*+.", roll(4)),
                last + Vec2::angled(angle) * far + vec2(0.0, fall),
                Vec2::splat(0.7 + 0.6 * roll(5)),
                angle + since * 4.0,
                color.gamma_multiply(1.0 - smooth(since / life)),
            );
        }
    }
}

/// El reloj, que llega a las doce.
fn clock(stage: &mut Stage, m: &Moment, l: &Layout) {
    let shown = smooth(span(m.t, 0.35, 0.4)) * (1.0 - smooth(span(m.t, LEAVE - 0.1, 0.4)));
    if shown <= 0.0 {
        return;
    }
    let left = (MIDNIGHT - m.t).ceil().max(0.0) as u32;
    let text = if left > 0 {
        format!("2026-12-31 23:59:{:02}", 60 - left.min(3))
    } else {
        "2027-01-01 00:00:00".to_owned()
    };
    // Cada segundo da un golpe de luz.
    let tick = if left > 0 {
        (MIDNIGHT - m.t).fract()
    } else {
        1.0 - (m.t - MIDNIGHT).min(1.0)
    };
    let color = if left > 0 {
        mix(tone(0x9FB2DE, 1.0), Color32::WHITE, tick.powi(4) * 0.9)
    } else {
        mix(tone(0xFFD27F, 1.0), Color32::WHITE, tick.powi(2))
    };
    let face = Face::new(
        m.ctx,
        quantize(
            (30.0 * l.u)
                .max(m.font * 1.3)
                .min(m.rect.width() / 19.0 / 0.7),
        ),
        SIGNS,
    );
    let at = l.bits[0] - vec2(0.0, l.cell[0] * 1.36 * 0.5 + face.height * 2.4);
    stage.label(&face, &text, at, 0.0, color.gamma_multiply(shown));
}

/// El año en decimal, debajo de los bits: la última cifra gira a la vez.
fn decimal(stage: &mut Stage, m: &Moment, l: &Layout) {
    let shown = smooth(span(m.t, 1.55, 0.4)) * (1.0 - smooth(span(m.t, LEAVE, 0.4)));
    if shown <= 0.0 {
        return;
    }
    let face = Face::new(m.ctx, quantize(l.cell[0] * 0.80), DIGITS);
    let wide = face.advance * 1.12;
    let center = l.bits[0] + vec2(0.0, l.cell[0] * 1.72);
    let since = m.t - LAND;
    let warm = smooth(since / 0.3);
    let ink = [
        mix(tone(0xE9F2FF, 1.0), tone(0xFFFBEA, 1.0), warm),
        mix(tone(0x9DB6EA, 1.0), tone(0xFFC04D, 1.0), warm),
    ];
    // En una sola vuelta: del seis al siete.
    let turn = turns(m.t) / 5.0;
    for (n, digit) in [2, 0, 2, 6].into_iter().enumerate() {
        let slot = Slot {
            face: &face,
            center: center + vec2((n as f32 - 1.5) * wide, 0.0),
            size: vec2(wide * 0.94, face.height * 1.62),
            zoom: 1.0,
            alpha: shown,
        };
        let turn = if n == 3 { turn } else { 0.0 };
        let sign = |side: i32| char::from(b'0' + (digit + side).rem_euclid(10) as u8);
        roller(stage, &slot, turn, sign, |_| ink);
    }
}

// --- La despedida ------------------------------------------------------------

/// El título y los dos renglones de debajo, como los de un arranque.
fn farewell(stage: &mut Stage, m: &Moment, l: &Layout) {
    let age = m.t - TITLE;
    if age <= 0.0 {
        return;
    }
    // Para que se lea con los cohetes detrás.
    let shade = tone(0x04060F, 0.42 * smooth(age / 0.8));
    let u = l.u;
    let reach = vec2(4.8, 1.75) * l.title_size;
    stage.blot(l.title + vec2(0.0, 30.0 * u), reach, shade);
    let area = title(
        stage,
        m,
        tr("¡Feliz 2027!"),
        l.title,
        Align2::CENTER_CENTER,
        l.width,
        l.title_size,
        age,
        [0xFFFFFF, 0xFFCF73],
    );
    let ok = "[  OK  ] ";
    let lines = [
        tr("2026 terminó con código 0"),
        tr("2027 en marcha (0x7EB)"),
    ]
    .map(|line| format!("{ok}{line}"));
    // Las dos al mismo tamaño, el que pida la más larga.
    let longest = lines
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(1);
    let size = (m.font * 1.1)
        .max(17.0 * u)
        .min(l.title_size * 0.28)
        .min(l.width / longest as f32 / advance(m.ctx) * 0.995);
    let galleys = lines.map(|line| fit(m.ctx, &line, FontFamily::Monospace, size, l.width));
    let wide = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max);
    let mut at = pos2(l.title.x - wide / 2.0, area.bottom() + 12.0 * u);
    for (n, galley) in galleys.iter().enumerate() {
        let start = 1.0 + n as f32 * 0.45;
        let area = place(galley, Align2::LEFT_TOP, at);
        stage.text(galley, area.min, |n, _| {
            let shown = smooth(span(age, start, 0.12));
            let color = match n {
                2..=5 => 0x63E88F,
                n if n < ok.len() => 0x8FA3CF,
                _ => 0xD6E0F7,
            };
            (shown > 0.0).then(|| Letter::plain(tone(color, shown)))
        });
        at.y = area.bottom() + 4.0 * u;
    }
}

// --- Los cohetes -------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Una esfera.
    Ball,
    /// Un aro con otra bola pequeña dentro.
    Ring,
    /// Un sauce: cae despacio y deja estela.
    Willow,
    /// El símbolo de encendido.
    Power,
}

/// Un cohete: cuándo estalla, dónde (de 0 a 1 de la ventana), cómo, de qué
/// colores y cómo de grande.
struct Shell {
    at: f32,
    x: f32,
    y: f32,
    kind: Kind,
    colors: [u32; 2],
    size: f32,
}

const fn shell(at: f32, x: f32, y: f32, kind: Kind, colors: [u32; 2], size: f32) -> Shell {
    Shell {
        at,
        x,
        y,
        kind,
        colors,
        size,
    }
}

const GOLD: [u32; 2] = [0xFFD56B, 0xFF8A3C];
const ICE: [u32; 2] = [0x6FE8FF, 0x4C7DFF];
const ROSE: [u32; 2] = [0xFF6FC4, 0xB04DFF];
const LIME: [u32; 2] = [0x7DFF9A, 0x1FD6A0];
const EMBER: [u32; 2] = [0xFF7A5C, 0xFFD56B];
const VIOLET: [u32; 2] = [0xB58CFF, 0x5CE1FF];

const SHOW: [Shell; 19] = [
    shell(4.05, 0.23, 0.27, Kind::Ball, GOLD, 1.05),
    shell(4.40, 0.78, 0.23, Kind::Ring, ICE, 1.0),
    shell(4.90, 0.52, 0.15, Kind::Ball, ROSE, 0.95),
    shell(5.35, 0.12, 0.36, Kind::Ring, LIME, 0.85),
    shell(5.65, 0.88, 0.40, Kind::Ball, EMBER, 0.85),
    shell(6.05, 0.30, 0.17, Kind::Willow, GOLD, 1.0),
    shell(6.50, 0.72, 0.17, Kind::Power, ICE, 1.0),
    shell(6.95, 0.14, 0.22, Kind::Ball, VIOLET, 1.0),
    shell(7.30, 0.90, 0.24, Kind::Willow, GOLD, 0.9),
    shell(7.60, 0.45, 0.13, Kind::Ring, ROSE, 0.9),
    shell(7.95, 0.22, 0.40, Kind::Ball, LIME, 0.75),
    // La traca.
    shell(8.30, 0.80, 0.36, Kind::Ball, ICE, 0.9),
    shell(8.42, 0.16, 0.24, Kind::Ball, EMBER, 1.1),
    shell(8.58, 0.62, 0.14, Kind::Ball, VIOLET, 1.0),
    shell(8.70, 0.36, 0.15, Kind::Ball, LIME, 1.0),
    shell(8.80, 0.90, 0.18, Kind::Ball, ROSE, 1.0),
    shell(8.92, 0.08, 0.40, Kind::Ring, ICE, 0.8),
    shell(9.02, 0.50, 0.20, Kind::Willow, GOLD, 1.35),
    shell(9.10, 0.74, 0.30, Kind::Ring, GOLD, 0.9),
];

/// Lo que tarda en subir.
const CLIMB: f32 = 0.95;

impl Shell {
    fn place(&self, r: Rect) -> Pos2 {
        // En una pantalla muy ancha no se van a las esquinas.
        let half = (r.width() * 0.5).min(r.height() * 1.15);
        pos2(
            r.center().x + (self.x * 2.0 - 1.0) * half,
            r.top() + self.y * r.height(),
        )
    }
}

/// La luz de los estallidos que llega a una `x` del suelo.
fn shine_at(m: &Moment, l: &Layout, x: f32) -> Color32 {
    let mut light = [0.0f32; 3];
    for shell in &SHOW {
        let age = m.t - shell.at;
        if age <= 0.0 {
            continue;
        }
        let gap = (shell.place(m.rect).x - x) / (330.0 * l.sky);
        let power = (-age * 2.4).exp() * shell.size / (1.0 + gap * gap);
        let color = mix(
            Color32::WHITE,
            tone(shell.colors[0], 1.0),
            smooth(age / 0.3),
        );
        for (sum, part) in light.iter_mut().zip(color.to_array()) {
            *sum += f32::from(part) * power * 0.42;
        }
    }
    let [r, g, b] = light.map(|part| part.min(200.0) as u8);
    Color32::from_rgb_additive(r, g, b)
}

fn fireworks(stage: &mut Stage, m: &Moment, l: &Layout, face: &Face) {
    for (n, shell) in SHOW.iter().enumerate() {
        let id = n as u64 + 1;
        let center = shell.place(m.rect);
        let age = m.t - shell.at;
        if !(-CLIMB..=3.4).contains(&age) {
            continue;
        }
        if age < 0.0 {
            climb(stage, m, l, face, id, center, 1.0 + age / CLIMB);
        } else {
            burst(stage, m, l, face, shell, id, center, age);
        }
    }
}

/// El cohete que sube: `k` va de 0 a 1.
fn climb(stage: &mut Stage, m: &Moment, l: &Layout, face: &Face, id: u64, to: Pos2, k: f32) {
    let from = pos2(
        to.x + (dice(m.seed, id, 800) - 0.5) * 150.0 * l.sky,
        l.ground - 60.0 * l.sky,
    );
    let place = |k: f32| {
        let rise = 1.0 - (1.0 - k).powf(1.9);
        let sway = (k * 9.0 + id as f32).sin() * 3.0 * l.sky * (1.0 - k);
        pos2(
            from.x + (to.x - from.x) * k + sway,
            from.y + (to.y - from.y) * rise,
        )
    };
    let at = place(k);
    let dim = 1.0 - 0.6 * smooth((k - 0.8) / 0.2);
    // La estela: tramos cada vez más tenues.
    let mut before = at;
    for n in 1..=7 {
        let back = place((k - n as f32 * 0.035).max(0.0));
        let alpha = |n: i32| 0.75 * dim * (1.0 - n as f32 / 7.0).powi(2);
        stage.line(
            before,
            back,
            2.4 * l.sky.max(0.6),
            tone(0xFFD9A0, alpha(n - 1)).additive(),
            tone(0xFF9F5A, alpha(n)).additive(),
        );
        before = back;
    }
    for n in 0..9u64 {
        let born = k - 0.05 - n as f32 * 0.045;
        if born <= 0.0 {
            break;
        }
        let gone = (k - born) * CLIMB;
        let side = dice(m.seed, id * 64 + n, 801) - 0.5;
        let at = place(born) + vec2(side * 60.0 * gone, 70.0 * gone * gone + 10.0 * gone) * l.sky;
        let fade = (1.0 - gone / 0.5).max(0.0) * 0.8;
        let sign = pick(b".:'*01", dice(m.seed, id * 64 + n, 802));
        stage.sign_moving(
            face,
            sign,
            at,
            Vec2::splat(0.7),
            side * 4.0,
            tone(0xFFB870, fade),
        );
    }
    stage.glow(at, 26.0 * l.sky, tone(0xFFE9C4, 0.8 * dim));
    stage.sign_moving(face, '^', at, Vec2::splat(1.1), 0.0, tone(0xFFFFFF, dim));
}

/// Hacia dónde sale el trozo `n` (en radios) y de cuál de los dos colores.
fn scatter(m: &Moment, kind: Kind, id: u64, n: u64) -> (Vec2, usize) {
    let roll = |k: u64| dice(m.seed, id * 4096 + n, 820 + k);
    // Un punto cualquiera de una esfera, visto de frente.
    let sphere = || {
        let z = roll(1) * 2.0 - 1.0;
        let angle = roll(2) * std::f32::consts::TAU;
        Vec2::angled(angle) * (1.0 - z * z).sqrt() * (0.94 + 0.10 * roll(3))
    };
    match kind {
        Kind::Ball => (sphere(), usize::from(n.is_multiple_of(3))),
        Kind::Willow => (sphere(), usize::from(n.is_multiple_of(4))),
        Kind::Ring if n < 46 => {
            let angle = (n as f32 + 0.3 * roll(4)) / 46.0 * std::f32::consts::TAU;
            let tilt = (id as f32 * 1.7).sin() * 0.6;
            let flat = Vec2::angled(angle) * vec2(1.14, 0.40);
            (egui::emath::Rot2::from_angle(tilt) * flat, 0)
        }
        Kind::Ring => (sphere() * 0.50, 1),
        // El aro, abierto por arriba, y la raya.
        Kind::Power if n < 46 => {
            const OPEN: f32 = 0.62;
            let angle = OPEN + n as f32 / 45.0 * (std::f32::consts::TAU - 2.0 * OPEN);
            (Vec2::angled(angle - std::f32::consts::FRAC_PI_2) * 0.90, 0)
        }
        Kind::Power => (vec2(0.0, -1.20 + 1.05 * (n - 46) as f32 / 13.0), 1),
    }
}

#[allow(clippy::too_many_arguments)]
fn burst(
    stage: &mut Stage,
    m: &Moment,
    l: &Layout,
    face: &Face,
    shell: &Shell,
    id: u64,
    center: Pos2,
    age: f32,
) {
    const DRAG: f32 = 2.1;
    let (count, reach, weight, length, trail) = match shell.kind {
        Kind::Ball => (96, 162.0, 60.0, 2.2, 0.22),
        Kind::Ring => (72, 162.0, 52.0, 2.1, 0.16),
        Kind::Willow => (84, 178.0, 118.0, 3.2, 0.52),
        Kind::Power => (60, 134.0, 16.0, 2.6, 0.08),
    };
    let reach = reach * shell.size * l.sky;
    let [main, other] = shell.colors.map(|color| tone(color, 1.0));
    // El fogonazo, y el cielo que ilumina. Sin deslumbrar: en la traca van
    // varios seguidos, y hay a quien le sientan mal. (Son lo que más
    // superficie pinta: se apagan del todo, en vez de quedarse en casi nada.)
    let pop = ((-age * 7.0).exp() - 0.02).max(0.0);
    stage.glow(
        center,
        reach * (0.6 + 1.0 * pop),
        tone(0xFFF6E0, 0.58 * pop),
    );
    let sky = (0.28 * (-age * 1.6).exp() - 0.02).max(0.0);
    stage.glow(center, reach * 2.3, main.gamma_multiply(sky));
    let place = |way: Vec2, age: f32| {
        let spent = (1.0 - (-DRAG * age).exp()) / DRAG;
        let fall = weight * l.sky * (age - spent) / DRAG * 2.2;
        center + way * reach * spent * DRAG + vec2(0.0, fall)
    };
    for n in 0..count {
        let roll = |k: u64| dice(m.seed, id * 4096 + n, 840 + k);
        let life = length * (0.70 + 0.30 * roll(1));
        if age >= life {
            continue;
        }
        let (way, which) = scatter(m, shell.kind, id, n);
        let at = place(way, age);
        let k = age / life;
        // Nace al blanco vivo, coge su color y se apaga chispeando.
        let color = if which == 0 { main } else { other };
        let color = mix(Color32::WHITE, color, smooth(age / 0.32));
        let color = mix(color, other, smooth((k - 0.60) / 0.40) * 0.6);
        let blink = if k > 0.55 {
            0.60 + 0.40 * (m.t * (26.0 + 16.0 * roll(2)) + roll(3) * 6.3).sin()
        } else {
            1.0
        };
        let alpha = (1.0 - k.powf(2.4)) * blink;
        let glint = |k: f32| color.gamma_multiply(alpha * k).additive();
        let back = |k: f32| place(way, (age - trail * k).max(0.0));
        stage.streak(
            [
                (at, glint(0.45 + 0.45 * smooth(age / 0.35))),
                (back(0.33), glint(0.50)),
                (back(0.66), glint(0.20)),
                (back(1.0), Color32::TRANSPARENT),
            ],
            2.1 * l.sky.max(0.6),
        );
        stage.twinkle(at, 14.0 * l.sky, glint(0.14 + 0.30 * smooth(age / 0.45)));
        let signs: &[u8] = if shell.kind == Kind::Power {
            b"01"
        } else {
            b"01{}<>/#$&*+;="
        };
        let sign = pick(signs, dice(m.seed, id * 4096 + n, 860 + (age * 5.0) as u64));
        let size = (1.12 - 0.30 * k) * (0.85 + 0.35 * roll(4));
        let echo = color.gamma_multiply(alpha * 0.28);
        stage.sign_moving(face, sign, back(0.30), Vec2::splat(size * 0.92), 0.0, echo);
        let ink = mix(color, Color32::WHITE, 0.30).gamma_multiply(alpha);
        stage.sign_moving(face, sign, at, Vec2::splat(size), 0.0, ink);
    }
}

// --- La ciudad ---------------------------------------------------------------

/// Una ciudad de armarios de servidores, con sus luces.
fn racks(stage: &mut Stage, m: &Moment, l: &Layout) {
    let r = m.rect;
    let u = l.sky;
    for layer in 0..2u64 {
        let mut x = r.left() - 30.0 * u * dice(m.seed, layer, 900);
        let mut n = 0u64;
        while x < r.right() {
            let id = layer * 512 + n;
            let roll = |k: u64| dice(m.seed, id, 910 + k);
            let wide = (46.0 + 40.0 * roll(1)) * u;
            let crowd = 0.5 + 0.5 * wave((x - r.left()) / (210.0 * u), 1.0 + layer as f32 * 2.0);
            let tall = if layer == 0 {
                (96.0 + 110.0 * crowd + 34.0 * roll(2)) * u
            } else {
                (44.0 + 62.0 * crowd + 30.0 * roll(2)) * u
            };
            let body =
                Rect::from_min_max(pos2(x, r.bottom() - tall), pos2(x + wide, r.bottom() + 2.0));
            rack(stage, m, l, body, layer, id);
            x += wide + (3.0 + 9.0 * roll(3)) * u;
            n += 1;
        }
    }
}

fn rack(stage: &mut Stage, m: &Moment, l: &Layout, body: Rect, layer: u64, id: u64) {
    let u = l.sky;
    let light = shine_at(m, l, body.center().x);
    let (top, low, rim) = if layer == 0 {
        (0x131A3C, 0x0B0F26, 0x2A3568)
    } else {
        (0x0B1027, 0x05070F, 0x202A52)
    };
    stage.shade(body, tone(top, 1.0), tone(low, 1.0));
    let line = (1.0 * u).max(0.7);
    let roof = Rect::from_min_size(body.min, vec2(body.width(), line));
    stage.rect(roof, tone(rim, 1.0));
    // Lo que alumbran los cohetes: el canto del tejado y la fachada.
    stage.rect(roof.expand2(vec2(0.0, line * 0.5)), light);
    let front = Rect::from_min_size(body.min, vec2(body.width(), 70.0 * u));
    stage.shade(front, light.gamma_multiply(0.26), Color32::TRANSPARENT);
    // En algún tejado, una antena con su luz roja.
    if layer == 0 && dice(m.seed, id, 920) < 0.30 {
        let foot = pos2(
            body.left() + body.width() * (0.25 + 0.5 * dice(m.seed, id, 921)),
            body.top(),
        );
        let tip = foot - vec2(0.0, (20.0 + 22.0 * dice(m.seed, id, 922)) * u);
        stage.line(foot, tip, 1.4 * u.max(0.7), tone(rim, 1.0), tone(rim, 1.0));
        let beat = smooth(0.5 + 0.5 * (m.t * 2.6 + dice(m.seed, id, 923) * 6.3).sin());
        stage.glow(tip, 12.0 * u, tone(0xFF4B4B, 0.75 * beat));
        stage.rect(
            Rect::from_center_size(tip, Vec2::splat(2.6 * u)),
            tone(0xFF7A70, 0.3 + 0.7 * beat),
        );
    }
    // Las bandejas, cada una con sus luces.
    let step = 9.5 * u;
    let inside = body.shrink2(vec2(5.0 * u, 7.0 * u));
    let rows = (inside.height() / step) as u64;
    let dot = vec2(3.4, 2.8) * u;
    for row in 0..rows {
        let y = inside.top() + (row as f32 + 0.5) * step;
        stage.rect(
            Rect::from_min_size(
                pos2(inside.left(), y + step * 0.42),
                vec2(inside.width(), line),
            ),
            tone(0x03050C, 0.75),
        );
        let slot = id * 128 + row;
        if dice(m.seed, slot, 930) < 0.18 {
            continue;
        }
        let lamps = 1 + (dice(m.seed, slot, 931) * 4.0) as u64;
        for lamp in 0..lamps {
            let one = slot * 8 + lamp;
            let pace = 1.5 + 6.0 * dice(m.seed, one, 932);
            let step = (m.t * pace + 10.0 * dice(m.seed, one, 933)) as u64;
            let on = dice(m.seed, one, 940 + step) < 0.62;
            let kind = dice(m.seed, one, 934);
            let color = match kind {
                k if k < 0.52 => 0x59F2A0,
                k if k < 0.76 => 0x5FC8FF,
                k if k < 0.93 => 0xFFC457,
                _ => 0xFF6A6A,
            };
            let at = pos2(inside.left() + (2.0 + 5.4 * lamp as f32) * u, y);
            // La ola que recorre la ciudad al cambiar de año.
            let wait = (at.x - m.rect.center().x).abs() / (900.0 * u);
            let age = m.t - LAND - wait;
            let wake = if age > 0.0 { (-age * 1.9).exp() } else { 0.0 };
            let alpha = if on { 0.90 } else { 0.16 };
            let dim = if layer == 0 { 0.62 } else { 1.0 };
            let color = mix(tone(color, alpha * dim), tone(0xFFFFFF, 1.0), wake);
            stage.rect(Rect::from_center_size(at, dot), color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_years_differ_in_the_last_bit() {
        let bits = std::str::from_utf8(BITS).unwrap();
        assert_eq!(u32::from_str_radix(bits, 2), Ok(2026));
        assert_eq!(
            u32::from_str_radix(&format!("{}1", &bits[..10]), 2),
            Ok(2027)
        );
        assert_eq!(0x7EB, 2027);
    }

    #[test]
    fn the_last_bit_starts_at_zero_and_stops_at_one() {
        // (Cara par, cero; impar, uno.)
        assert_eq!(turns(0.0), 0.0);
        assert_eq!(turns(MIDNIGHT), 0.0);
        assert!((turns(LAND) - 5.0).abs() < 1e-3);
        assert!((turns(LENGTH) - 5.0).abs() < 1e-3);
        // Solo gira hacia delante hasta que se asienta.
        let steps: Vec<f32> = (0..=100)
            .map(|n| turns(MIDNIGHT + SPIN * n as f32 / 100.0))
            .collect();
        assert!(steps.windows(2).all(|pair| pair[1] >= pair[0]));
    }

    #[test]
    fn the_rockets_leave_after_midnight_and_finish_in_time() {
        for shell in &SHOW {
            assert!(shell.at - CLIMB >= MIDNIGHT);
            assert!(shell.at < LENGTH - 1.5);
            assert!((0.0..=1.0).contains(&shell.x) && (0.0..=0.5).contains(&shell.y));
        }
        const { assert!(LENGTH - TITLE > 3.0) };
    }
}
