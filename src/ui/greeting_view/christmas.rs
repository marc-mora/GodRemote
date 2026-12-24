//! Navidad: se entra por SSH en el polo norte y se compila un árbol, de
//! arriba abajo, mientras nievan ceros y unos.
//!
//! Todo sale del instante que se le pide (véase [`Moment`]): no guarda nada
//! entre un fotograma y otro.

use egui::{Align2, Color32, FontFamily, Pos2, Rect, Vec2, pos2, vec2};

use super::stage::{
    Face, Letter, Moment, SIGNS, Stage, advance, bounce, dice, ease_back, ease_out, fit, mix,
    night, pick, place, quantize, smooth, span, title, tone, wave,
};
use crate::i18n::tr;
use crate::trf;

/// Lo que dura, con el fundido del final.
pub(super) const LENGTH: f32 = 10.8;

// Los tiempos de cada cosa, en segundos.
const LOGIN: f32 = 0.45;
const ANSWER: f32 = 1.75;
const MAKE: f32 = 2.55;
const BUILD: f32 = 3.25;
/// Lo que tarda en compilarse la última fila.
const BUILD_LEN: f32 = 2.2;
const DONE: f32 = BUILD + BUILD_LEN + 0.35;
const GIFTS: f32 = DONE + 0.25;
const TITLE: f32 = DONE + 0.75;

/// El árbol, fila a fila. Todas tienen un número impar de signos y ningún
/// espacio (se vería el agujero). Las últimas de cada piso son las que
/// sobresalen.
const TREE: [&str; 29] = [
    "0",
    "{1}",
    "</;/>",
    "{#$&01}",
    "<0;{$};1>",
    "{ssh://25:12}",
    //
    "(01;10)",
    "<$&{#}&$>",
    "{1;sudo;01}",
    "</0{&$#$&}1/>",
    "{#!/bin/bash;0}",
    "<0;make&&install>",
    "{$#;0&<{;git$pull;}>}",
    //
    "(0;{#$1$#};1)",
    "<{&;chmod+x;&}>",
    "{01;<$HOME/*>;10}",
    "</#{tar$-xzf;&&}01>",
    "{$;while(1){;0&1;}#$}",
    "<0;{grep$-r$\"ho\"$/;}&1>",
    "{#01;ping$-c3$::1;&&$#;/}",
    "</1;{&$#}<{;0x19;}>{#$&};01/>",
    //
    "{0;<#$&;{1};&$#>;0}",
    "<{$;systemctl;#&01;}>",
    "{01;#{docker$run};$&;0}",
    "</$;cat$/dev/gifts;&#;1/>",
    "{&;<{0}>;uname$-a;<{1}>;#$}",
    "<#;01{curl$-I$localhost};10;&$>",
    "{$&;#<{journalctl$-f}>;01;<{;}>&}",
    "</0;{#$&;01}<{;for(;;){merry();};}>/>",
];

/// Primera fila de cada piso (y el final).
const TIERS: [usize; 5] = [0, 6, 13, 21, 29];

const TRUNK: [&str; 3] = ["trunk", "[01#]", "/root"];

/// Las bolas: fila, columna desde el centro y color.
const BALLS: [(usize, i32, u32); 27] = [
    (3, 1, GOLD),
    (5, -4, RED),
    (5, 4, CYAN),
    (8, 3, PINK),
    (9, -3, GOLD),
    (11, -6, BLUE),
    (11, 1, RED),
    (12, 8, GOLD),
    (14, 2, CYAN),
    (15, -5, RED),
    (16, 7, BLUE),
    (17, -9, GOLD),
    (17, 1, ORANGE),
    (18, 5, PINK),
    (19, -4, CYAN),
    (19, 11, RED),
    (20, -12, PINK),
    (22, 4, GOLD),
    (23, -6, BLUE),
    (24, 10, CYAN),
    (24, 0, RED),
    (25, -11, ORANGE),
    (26, 5, PINK),
    (26, -4, GOLD),
    (27, 14, BLUE),
    (27, -14, RED),
    (28, 0, CYAN),
];

const GOLD: u32 = 0xFFC94A;
const RED: u32 = 0xFF4B5C;
const CYAN: u32 = 0x4DEBFF;
const PINK: u32 = 0xFF7AD9;
const BLUE: u32 = 0x5B8CFF;
const ORANGE: u32 = 0xFF9640;

/// Ancho de un signo del árbol, en altos de fila.
const COLUMN: f32 = 0.635;

/// Dónde va cada cosa en una ventana de este tamaño.
struct Layout {
    /// Lo que mide un punto del dibujo: 1 en una ventana de 1280×800.
    u: f32,
    /// Punta del árbol (el centro de la estrella queda justo encima).
    top: Pos2,
    /// Ancho y alto de cada signo del árbol.
    cell: Vec2,
    /// Altura del suelo al pie del árbol.
    ground: f32,
    /// Esquina de arriba a la izquierda de lo que se escribe, y su ancho.
    lines: Pos2,
    lines_size: Vec2,
    /// Centro o borde izquierdo del título, su ancho y el alto de su letra.
    title: Pos2,
    title_width: f32,
    title_anchor: Align2,
    title_size: f32,
}

impl Layout {
    fn new(rect: Rect) -> Self {
        let (w, h) = (rect.width(), rect.height());
        let u = (w / 1280.0).min(h / 800.0);
        if w > h * 1.2 {
            let ground = rect.top() + h * 0.865;
            // Lo que ocupa la escena, sin estirarla en una pantalla muy
            // ancha: el texto y el árbol, uno al lado del otro.
            let half = (w * 0.5).min(h * 0.92);
            let center = rect.center().x;
            let rows = (TREE.len() + TRUNK.len()) as f32;
            let line = (h * 0.735 / rows).min(half * 0.88 / 37.0 / COLUMN);
            let left = center - half * 0.87;
            let width = half * 0.98;
            Self {
                u,
                top: pos2(center + half * 0.50, ground - line * rows),
                cell: vec2(line * COLUMN, line),
                ground,
                lines: pos2(left, rect.top() + h * 0.135),
                lines_size: vec2(width, h * 0.36),
                title: pos2(left, rect.top() + h * 0.655),
                title_width: width,
                title_anchor: Align2::LEFT_CENTER,
                title_size: 88.0 * u,
            }
        } else {
            let ground = rect.top() + h * 0.89;
            let rows = (TREE.len() + TRUNK.len()) as f32;
            let line = (h * 0.50 / rows).min(w * 0.80 / 37.0 / COLUMN);
            let margin = w * 0.07;
            Self {
                u,
                top: pos2(rect.center().x, ground - line * rows),
                cell: vec2(line * COLUMN, line),
                ground,
                lines: pos2(rect.left() + margin, rect.top() + h * 0.045),
                lines_size: vec2(w - margin * 2.0, h * 0.16),
                title: pos2(rect.center().x, rect.top() + h * 0.265),
                title_width: w - margin * 2.0,
                title_anchor: Align2::CENTER_CENTER,
                title_size: (w * 0.13).min(h * 0.085),
            }
        }
    }
}

pub(super) fn paint(stage: &mut Stage, m: &Moment) {
    let l = Layout::new(m.rect);
    night(stage, m, [0x050914, 0x0A1530, 0x1A2C52], 110);
    aurora(stage, m);
    let snow = [
        Face::new(m.ctx, quantize(11.0 * l.u), "01"),
        Face::new(m.ctx, quantize(16.0 * l.u), "01"),
        Face::new(m.ctx, quantize(26.0 * l.u), "01"),
    ];
    flakes(stage, m, &l, 0, &snow[0]);
    ground(stage, m, &l, &snow[0], true);
    tree(stage, m, &l);
    flakes(stage, m, &l, 1, &snow[1]);
    ground(stage, m, &l, &snow[0], false);
    gifts(stage, m, &l, &snow[0]);
    transcript(stage, m, &l);
    flakes(stage, m, &l, 2, &snow[2]);
    farewell(stage, m, &l);
}

/// El título y, debajo, un deseo y la firma.
fn farewell(stage: &mut Stage, m: &Moment, l: &Layout) {
    let age = m.t - TITLE;
    if age <= 0.0 {
        return;
    }
    let (anchor, width) = (l.title_anchor, l.title_width);
    let text = tr("¡Feliz Navidad!");
    let colors = [0xFFFFFF, 0xFFD27F];
    let size = l.title_size;
    let area = title(stage, m, text, l.title, anchor, width, size, age, colors);
    let mut at = pos2(anchor.pos_in_rect(&area).x, area.bottom() + 12.0 * l.u);
    let anchor = Align2([anchor.x(), egui::Align::Min]);
    let wide = advance(m.ctx);
    let mut room = f32::INFINITY;
    for (text, size, color, start) in [
        (
            tr("Que la guardia sea tranquila y las copias, restaurables."),
            16.0,
            0xCFDCF5,
            0.95,
        ),
        (
            tr("gpg: Firma correcta de «GodRemote»"),
            13.0,
            0x7F96C4,
            1.7,
        ),
    ] {
        // (Si el deseo ha tenido que encoger para caber, la firma con él.)
        let size = (m.font * size / 15.0).max(size * l.u).min(room);
        let galley = fit(m.ctx, text, FontFamily::Monospace, size, width);
        room = 0.85 * galley.size().x / text.chars().count().max(1) as f32 / wide;
        let area = place(&galley, anchor, at);
        stage.text(&galley, area.min, |n, _| {
            let shown = smooth(span(age, start + n as f32 * 0.012, 0.35));
            (shown > 0.0).then(|| Letter::plain(tone(color, shown)))
        });
        at.y = area.bottom() + 5.0 * l.u;
    }
}

// --- El cielo ----------------------------------------------------------------

/// La aurora: tres cortinas de luz que ondean despacio.
fn aurora(stage: &mut Stage, m: &Moment) {
    /// Altura de la parte de abajo, alto, colores (abajo, en medio y arriba)
    /// y fuerza.
    type Curtain = (f32, f32, [u32; 3], f32);
    const CURTAINS: [Curtain; 3] = [
        (0.33, 0.27, [0x2BD9FF, 0x3F6BFF, 0xA04DFF], 0.20),
        (0.46, 0.36, [0x35FFA0, 0x14D9A8, 0x7A5CFF], 0.30),
        (0.55, 0.24, [0x8CFF7A, 0x1ED98C, 0x2A7BFF], 0.15),
    ];
    const STEPS: usize = 150;
    let r = m.rect;
    let rise = smooth(span(m.t, 0.0, 2.4));
    for (n, (level, tall, colors, strength)) in CURTAINS.into_iter().enumerate() {
        let phase = dice(m.seed, n as u64, 40) * 20.0 + n as f32 * 3.1;
        stage.band((0..=STEPS).map(|step| {
            let x = step as f32 / STEPS as f32;
            let slow = wave(x * 4.6 + m.t * 0.17, phase);
            let fold = wave(x * 17.0 - m.t * 0.36, phase * 2.0);
            let base = r.top() + r.height() * (level + slow * 0.085 + fold * 0.014);
            let height = r.height() * tall * (0.8 + 0.4 * wave(x * 8.0 + m.t * 0.25, phase + 1.0));
            // Los pliegues: rayas verticales más y menos claras.
            let ray = 0.5 + 0.5 * wave(x * 58.0 + m.t * 0.6 + slow * 3.0, phase * 3.0);
            let patch = smooth(0.55 + 0.75 * wave(x * 5.0 - m.t * 0.12, phase * 1.3 + 2.0));
            let edge = (x * std::f32::consts::PI).sin().max(0.0).sqrt();
            let power = strength * rise * edge * patch * (0.35 + 0.65 * ray.clamp(0.0, 1.0));
            let px = r.left() + x * r.width();
            let light = |n: usize, k: f32| tone(colors[n], power * k).additive();
            [
                (pos2(px, base + 0.045 * height), Color32::TRANSPARENT),
                (pos2(px, base - 0.03 * height), light(0, 0.9)),
                (pos2(px, base - 0.14 * height), light(0, 1.0)),
                (pos2(px, base - 0.42 * height), light(1, 0.55)),
                (pos2(px, base - 0.78 * height), light(2, 0.30)),
                (pos2(px, base - 1.25 * height), Color32::TRANSPARENT),
            ]
        }));
    }
}

// --- La nieve ----------------------------------------------------------------

/// Cuánto ha empujado el viento hasta ahora (a un copo que pesara lo mismo
/// que el aire): sopla poco, con una racha de vez en cuando.
fn wind(t: f32) -> f32 {
    22.0 * t + 34.0 * (1.0 - (t * 0.62).cos()) + 9.0 * (t * 1.7).sin()
}

/// Un plano de copos: 0 el de más lejos y 2 el de más cerca.
fn flakes(stage: &mut Stage, m: &Moment, l: &Layout, plane: usize, face: &Face) {
    // Cuántos en una ventana de 1280×800, velocidad, brillo y vaivén.
    const PLANES: [(f32, f32, f32, f32); 3] = [
        (120.0, 38.0, 0.34, 7.0),
        (72.0, 66.0, 0.62, 12.0),
        (26.0, 118.0, 0.80, 20.0),
    ];
    let (count, speed, bright, sway) = PLANES[plane];
    let r = m.rect.expand(40.0 * l.u);
    let count = (count * r.area() / (1360.0 * 880.0 * l.u * l.u)).min(count * 3.0) as u64;
    for n in 0..count {
        let id = n + 1000 * (plane as u64 + 1);
        let roll = |k: u64| dice(m.seed, id, k);
        let pace = speed * (0.75 + 0.5 * roll(1)) * l.u;
        let y = (roll(2) * r.height() + pace * m.t).rem_euclid(r.height());
        let swing = (m.t * (0.7 + roll(3)) + roll(4) * 6.3).sin();
        let x = roll(5) * r.width()
            + wind(m.t) * (0.35 + 0.5 * plane as f32) * l.u
            + swing * sway * l.u;
        let x = x.rem_euclid(r.width());
        let sign = if roll(6) < 0.5 { '0' } else { '1' };
        let size = 0.8 + 0.4 * roll(7);
        let alpha = bright * (0.6 + 0.4 * roll(8));
        let color = tone(if plane == 0 { 0x9DB7E8 } else { 0xE6F0FF }, alpha);
        stage.sign_moving(
            face,
            sign,
            r.min + vec2(x, y),
            Vec2::splat(size),
            swing * 0.35,
            color,
        );
    }
}

/// Altura de la nieve del suelo en una `x`: ha ido cuajando.
fn surface(m: &Moment, l: &Layout, x: f32, back: bool) -> f32 {
    let r = m.rect;
    let k = (x - r.left()) / r.width();
    let deep = ease_out(m.t / (LENGTH - 1.5));
    let hill = if back {
        wave(k * 5.0, 4.0) * 20.0 + wave(k * 13.0, 1.0) * 5.0 - 30.0
    } else {
        // Al pie del árbol se amontona más.
        let near = ((x - l.top.x) / (240.0 * l.u)).powi(2);
        wave(k * 7.0, 2.0) * 11.0 + wave(k * 23.0, 5.0) * 2.5 - 14.0 * (-near).exp()
    };
    l.ground + (32.0 + hill - 34.0 * deep) * l.u
}

/// El suelo nevado: una loma detrás del árbol y otra delante, hecha con los
/// bits que han ido cayendo.
fn ground(stage: &mut Stage, m: &Moment, l: &Layout, face: &Face, back: bool) {
    const STEPS: usize = 100;
    let r = m.rect;
    let bottom = r.bottom() + 2.0;
    let shades = if back {
        [0x46669F, 0x2C4678, 0x1C2F57]
    } else {
        [0xA9C2EE, 0x4A6BA8, 0x213A69]
    };
    stage.band((0..=STEPS).map(|step| {
        let x = r.left() + r.width() * step as f32 / STEPS as f32;
        let y = surface(m, l, x, back);
        let down = |by: f32| (y + by * l.u).min(bottom);
        [
            (pos2(x, y - 1.2), Color32::TRANSPARENT),
            (pos2(x, y + 0.3), tone(shades[0], 0.97)),
            (pos2(x, down(26.0)), tone(shades[1], 0.98)),
            (pos2(x, down(78.0)), tone(shades[2], 1.0)),
            (pos2(x, bottom), tone(0x14244A, 1.0)),
        ]
    }));
    if back {
        return;
    }
    let lit = smooth(span(m.t, DONE, 1.2));
    let built = smooth(span(m.t, BUILD, BUILD_LEN));
    let foot = pos2(l.top.x, l.ground + 26.0 * l.u);
    stage.glow_flat(
        foot,
        vec2(430.0, 70.0) * l.u,
        mix(tone(0x2FAE72, 0.10 * built), tone(0xFFC36B, 0.30), lit),
    );
    // Los bits cuajados. Están quietos; es la nieve la que sube y los va
    // descubriendo: arriba, apretados y blancos, y más hondo, perdiéndose.
    let (dx, dy) = (face.advance * 0.92, face.height * 0.74);
    let columns = (r.width() / dx).ceil() as u64 + 1;
    let rows = ((r.bottom() - l.ground + 40.0 * l.u) / dy).ceil().max(0.0) as u64;
    for row in 0..rows {
        for column in 0..columns {
            let id = row * 4096 + column;
            let x = r.left() + (column as f32 + 0.9 * dice(m.seed, id, 72) - 0.4) * dx;
            let y = r.bottom() - (row as f32 + 0.9 * dice(m.seed, id, 73)) * dy;
            let depth = (y - surface(m, l, x, false)) / (face.height * 1.0);
            // La capa de encima asoma un poco y se funde con el aire.
            if depth < -0.35 {
                continue;
            }
            let crowd = 0.20 + 0.75 * (-depth.max(0.0) * 0.55).exp();
            let room = crowd - dice(m.seed, id, 71);
            if room <= 0.0 {
                continue;
            }
            let shown = smooth((depth + 0.35) / 0.6) * smooth(room / 0.12);
            let pale = (-depth.max(0.0) * 0.32).exp();
            let color = mix(tone(0x86A6DE, 0.42), tone(0xFFFFFF, 0.96), pale);
            let sign = if dice(m.seed, id, 74) < 0.5 { '0' } else { '1' };
            stage.sign_moving(
                face,
                sign,
                pos2(x, y),
                Vec2::splat(0.9 + 0.35 * dice(m.seed, id, 75)),
                (dice(m.seed, id, 76) - 0.5) * 1.6,
                color.gamma_multiply(shown),
            );
        }
    }
}

// --- El árbol ----------------------------------------------------------------

/// Cuándo se imprime cada fila.
fn row_time(row: usize) -> f32 {
    let k = row as f32 / (TREE.len() + TRUNK.len() - 1) as f32;
    BUILD + BUILD_LEN * k.powf(0.92)
}

/// Lo que tarda un signo en decidirse.
const DANCE: f32 = 0.34;
/// Con qué signos baila.
const DANCERS: &[u8] = b"{}</>;#$&01";

/// Verdes, del más hondo al más claro.
fn green(light: f32) -> Color32 {
    const SHADES: [u32; 5] = [0x0B4A33, 0x12703F, 0x1FA04F, 0x4FD874, 0xC4FFB4];
    let x = light.clamp(0.0, 0.999) * (SHADES.len() - 1) as f32;
    let n = x as usize;
    mix(tone(SHADES[n], 1.0), tone(SHADES[n + 1], 1.0), x.fract())
}

fn ball_place(l: &Layout, row: usize, column: i32) -> Pos2 {
    l.top + vec2(column as f32 * l.cell.x, (row as f32 + 0.5) * l.cell.y)
}

/// Cuándo llega a una fila la luz de la estrella, que baja por el árbol al
/// acabar de compilarse.
fn light_time(row: usize) -> f32 {
    DONE + 0.10 + 0.75 * row as f32 / TREE.len() as f32
}

/// Lo encendida que está una bola: cada una a su ritmo.
fn ball_light(m: &Moment, n: usize) -> f32 {
    let roll = |k: u64| dice(m.seed, n as u64, k);
    let on = ease_out(span(m.t, light_time(BALLS[n].0) + roll(91) * 0.35, 0.5));
    let pace = 1.8 + 2.6 * roll(92);
    let beat = 0.5 + 0.5 * ((m.t - DONE) * pace + roll(93) * 6.3).sin();
    on * (0.30 + 0.70 * smooth(beat * 1.15))
}

fn tree(stage: &mut Stage, m: &Moment, l: &Layout) {
    let rows = (TREE.len() + TRUNK.len()) as f32;
    let shown = smooth(span(m.t, BUILD, BUILD_LEN));
    let lit = smooth(span(m.t, DONE, 0.9));
    // Un resplandor detrás, para que no flote sobre el cielo.
    let middle = l.top + vec2(0.0, l.cell.y * rows * 0.60);
    let halo = vec2(l.cell.x * 34.0, l.cell.y * rows * 0.66);
    stage.glow_flat(middle, halo, tone(0x1FA56A, 0.17 * shown + 0.10 * lit));
    if m.t < BUILD {
        return;
    }
    let face = Face::new(m.ctx, quantize(l.cell.y * 1.10), SIGNS);
    let lights: Vec<(Pos2, Color32, f32)> = BALLS
        .iter()
        .enumerate()
        .map(|(n, (row, column, color))| {
            (
                ball_place(l, *row, *column),
                tone(*color, 1.0),
                ball_light(m, n),
            )
        })
        .collect();
    let printed = || {
        TREE.iter()
            .chain(&TRUNK)
            .enumerate()
            .take_while(|(row, _)| m.t >= row_time(*row))
    };
    // El bulto del árbol: sin él, entre las letras se vería el cielo.
    for (row, text) in printed().take(TREE.len()) {
        let grow = ease_out((m.t - row_time(row)) / 0.35);
        let center = ball_place(l, row, 0);
        let reach = (text.len() as f32 / 2.0 - 0.6).max(0.2) * l.cell.x * grow;
        let half = l.cell.y / 2.0;
        let (rim, heart) = (tone(0x06291F, 0.0), tone(0x083526, 0.86 * grow));
        stage.band([-1.0f32, -0.82, 0.82, 1.0].into_iter().map(|side| {
            let color = if side.abs() < 1.0 { heart } else { rim };
            let x = center.x + side * reach;
            [
                (pos2(x, center.y - half), color),
                (pos2(x, center.y + half), color),
            ]
        }));
    }
    let bold = vec2((l.cell.y * 0.045).max(0.35), 0.0);
    for (row, text) in printed() {
        let trunk = row >= TREE.len();
        let half = (text.len() / 2) as i32;
        let tier = TIERS.iter().rposition(|first| *first <= row).unwrap_or(0);
        let depth = if trunk {
            0.0
        } else {
            let (from, to) = (TIERS[tier], TIERS[tier + 1]);
            (row - from) as f32 / (to - from - 1) as f32
        };
        // La luz que baja desde la estrella.
        let wash = {
            let age = m.t - light_time(row);
            if age > 0.0 { (-age * 3.4).exp() } else { 0.0 }
        };
        for (n, last) in text.bytes().enumerate() {
            let column = n as i32 - half;
            let id = (row * 64 + n) as u64;
            // Del centro hacia fuera, con algo de desorden.
            let start =
                row_time(row) + column.unsigned_abs() as f32 * 0.010 + dice(m.seed, id, 81) * 0.08;
            let age = m.t - start;
            if age <= 0.0 {
                continue;
            }
            let at = ball_place(l, row, column);
            if age < DANCE {
                let step = (m.t * 24.0) as u64;
                let sign = pick(DANCERS, dice(m.seed, id, 1000 + step));
                let color = mix(tone(0xF2FFE9, 1.0), tone(0x7CFFA8, 1.0), age / DANCE);
                stage.sign(&face, sign, at, color.gamma_multiply(smooth(age / 0.06)));
                continue;
            }
            let settled = ease_out((age - DANCE) / 0.5);
            let side = column as f32 / half.max(1) as f32;
            let mut color = if trunk {
                let light = 0.5 - side * 0.35 + 0.2 * dice(m.seed, id, 82);
                mix(tone(0x6B4428, 1.0), tone(0xD69A62, 1.0), light)
            } else {
                let edge = if column.abs() == half { 0.18 } else { 0.0 };
                let light = 0.38 + 0.36 * depth - 0.17 * side
                    + edge
                    + 0.24 * (dice(m.seed, id, 82) - 0.5)
                    + 0.14 * lit;
                let color = green(light);
                // Las letras de las órdenes, un poco más azuladas.
                if last.is_ascii_alphabetic() {
                    mix(color, tone(0x9BF7E2, 1.0), 0.25)
                } else {
                    color
                }
            };
            // La luz de las bolas de al lado.
            for (from, light, power) in &lights {
                let gap = (at - *from) / (l.cell.y * 2.5);
                let near = 1.0 - gap.length_sq();
                if near > 0.0 {
                    color = mix(color, *light, 0.66 * near * power);
                }
            }
            // La nieve que se va posando en las puntas.
            let tip = !trunk && (column.abs() == half || depth >= 1.0);
            if tip && dice(m.seed, id, 83) < 0.60 {
                let snow = smooth(span(m.t, DONE + 0.4 + dice(m.seed, id, 84) * 3.0, 0.8));
                color = mix(color, tone(0xEAF4FF, 1.0), 0.90 * snow);
            }
            let color = mix(color, tone(0xFFF3C4, 1.0), 0.85 * wash);
            let color = mix(tone(0xF6FFEF, 1.0), color, settled);
            stage.sign(&face, last as char, at, color);
            stage.sign_moving(
                &face,
                last as char,
                at + bold,
                Vec2::splat(1.0),
                0.0,
                color.gamma_multiply(0.75),
            );
        }
    }
    printing(stage, m, l);
    for (n, (at, color, power)) in lights.iter().enumerate() {
        let born = row_time(BALLS[n].0) + 0.55;
        if m.t > born {
            let grow = ease_back(span(m.t, born, 0.4));
            ball(stage, *at, l.cell.y * 0.54 * grow, *color, *power);
        }
    }
    star(stage, m, l);
}

/// La fila que se está imprimiendo: una barra de luz, como la de un escáner.
fn printing(stage: &mut Stage, m: &Moment, l: &Layout) {
    let rows = TREE.len() + TRUNK.len();
    let on = smooth(span(m.t, BUILD, 0.15)) * (1.0 - smooth(span(m.t, BUILD + BUILD_LEN, 0.3)));
    if on <= 0.0 {
        return;
    }
    let row = (0..rows).rfind(|row| row_time(*row) <= m.t).unwrap_or(0);
    let next = row_time((row + 1).min(rows - 1)).max(row_time(row) + 0.01);
    let part = row as f32 + ((m.t - row_time(row)) / (next - row_time(row))).clamp(0.0, 1.0);
    let half = TREE
        .iter()
        .chain(&TRUNK)
        .nth(row)
        .map_or(1, |text| text.len()) as f32
        / 2.0
        + 1.5;
    let center = l.top + vec2(0.0, (part + 0.5) * l.cell.y);
    let reach = half * l.cell.x;
    stage.glow_flat(
        center,
        vec2(reach * 1.5, l.cell.y * 1.5),
        tone(0x7CFFB0, 0.34 * on),
    );
    for side in [-1.0, 1.0] {
        stage.line(
            center,
            center + vec2(side * reach * 1.15, 0.0),
            1.6 * l.u.max(0.7),
            tone(0xE9FFF0, 0.9 * on).additive(),
            Color32::TRANSPARENT,
        );
    }
}

/// Una bola: con su brillo, y su halo cuando está encendida.
fn ball(stage: &mut Stage, at: Pos2, radius: f32, color: Color32, power: f32) {
    stage.glow(at, radius * 6.0, color.gamma_multiply(0.62 * power));
    let body = mix(mix(tone(0x101828, 1.0), color, 0.50), color, power);
    let heart = mix(body, Color32::WHITE, 0.25 + 0.60 * power);
    stage.disc(at, radius, heart, body);
    let shine = at - vec2(radius, radius) * 0.36;
    stage.disc(
        shine,
        radius * 0.24,
        tone(0xFFFFFF, 0.9),
        tone(0xFFFFFF, 0.5),
    );
}

/// La estrella de la punta, con su halo y sus rayos.
fn star(stage: &mut Stage, m: &Moment, l: &Layout) {
    let age = m.t - DONE;
    if age <= 0.0 {
        return;
    }
    let at = l.top - vec2(0.0, l.cell.y * 1.12);
    let grow = ease_back(age / 0.55);
    let flash = (-age * 3.2).exp();
    let beat = 0.86 + 0.14 * (m.t * 2.1).sin();
    let radius = l.cell.y * 1.45 * grow;
    stage.glow(
        at,
        l.cell.y * (9.0 + 10.0 * flash),
        tone(0xFFD56B, 0.50 * beat + 0.4 * flash),
    );
    stage.glow(at, l.cell.y * 3.4, tone(0xFFF0B8, 0.55 * beat));
    // Rayos: cuatro largos y cuatro cortos, que giran muy despacio.
    for n in 0..8 {
        let angle = n as f32 * std::f32::consts::FRAC_PI_4 + m.t * 0.12;
        let long = if n % 2 == 0 { 5.2 } else { 3.0 };
        let reach = l.cell.y * long * grow.min(1.0) * (0.85 + 0.15 * (m.t * 3.0 + n as f32).sin());
        stage.line(
            at,
            at + Vec2::angled(angle) * reach,
            2.2 * l.u.max(0.7),
            tone(0xFFE9A6, 0.75).additive(),
            Color32::TRANSPARENT,
        );
    }
    // Al encenderse suelta chispas.
    let face = Face::new(m.ctx, quantize(l.cell.y * 1.10), SIGNS);
    for n in 0..26u64 {
        let roll = |k: u64| dice(m.seed, n, 500 + k);
        let life = 0.9 + 0.8 * roll(1);
        if age >= life {
            continue;
        }
        let angle = roll(2) * std::f32::consts::TAU;
        let far = l.cell.y * (4.0 + 9.0 * roll(3)) * ease_out(age / life * 0.9);
        let fall = l.cell.y * 5.0 * age * age;
        let color = mix(tone(0xFFF6D8, 1.0), tone(0xFFB347, 1.0), age / life);
        stage.sign_moving(
            &face,
            pick(b"*+.*01", roll(4)),
            at + Vec2::angled(angle) * far + vec2(0.0, fall),
            Vec2::splat(0.6 + 0.5 * roll(5)),
            angle + age * 3.0,
            color.gamma_multiply(1.0 - smooth(age / life)),
        );
    }
    let mut edge = [Pos2::ZERO; 10];
    for (n, corner) in edge.iter_mut().enumerate() {
        let angle = n as f32 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2;
        let reach = if n % 2 == 0 { 1.0 } else { 0.45 };
        *corner = at + Vec2::angled(angle) * radius * reach;
    }
    stage.fan(at, &edge, tone(0xFFFDF0, 1.0), tone(0xFFC23D, 1.0));
}

// --- Los regalos -------------------------------------------------------------

struct Gift {
    label: &'static str,
    /// Del tronco, en anchos de signo del árbol.
    x: f32,
    size: Vec2,
    paper: [u32; 2],
    ribbon: u32,
}

const PRESENTS: [Gift; 3] = [
    Gift {
        label: ".exe",
        x: -10.6,
        size: vec2(8.6, 4.0),
        paper: [0x3F8BFF, 0x1D4FB8],
        ribbon: 0xF4F8FF,
    },
    Gift {
        label: ".deb",
        x: 9.2,
        size: vec2(7.8, 4.5),
        paper: [0xF0466B, 0xA3163F],
        ribbon: 0xFFE08A,
    },
    Gift {
        label: ".dmg",
        x: 17.7,
        size: vec2(7.6, 3.4),
        paper: [0xB48CFF, 0x6A3FC4],
        ribbon: 0x9CFFE0,
    },
];

/// Lo que tarda un regalo en caer y dejar de botar.
const FALL: f32 = 1.05;

fn gifts(stage: &mut Stage, m: &Moment, l: &Layout, bits: &Face) {
    if m.t < GIFTS {
        return;
    }
    let face = Face::new(m.ctx, quantize(l.cell.y * 1.12), SIGNS);
    for (n, gift) in PRESENTS.iter().enumerate() {
        let age = m.t - GIFTS - n as f32 * 0.17;
        if age <= 0.0 {
            continue;
        }
        let size = vec2(gift.size.x * l.cell.x, gift.size.y * l.cell.y);
        let x = l.top.x + gift.x * l.cell.x;
        // Se posan sobre la nieve, un poco por delante del árbol, y se van
        // hundiendo según cuaja.
        let floor = surface(m, l, x, false) + l.cell.y * (1.15 + 0.25 * n as f32);
        let high = floor - m.rect.top() + size.y * 1.5;
        let y = floor - (1.0 - bounce(age / FALL)) * high;
        let near = 1.0 - ((floor - y) / high).clamp(0.0, 1.0);
        stage.blot(
            pos2(x, floor),
            vec2(size.x * 0.78, l.cell.y * 0.75),
            tone(0x081634, 0.75 * near.powi(6)),
        );
        present(stage, &face, gift, pos2(x, y), size, l.u);
        // La nieve que se le va arrimando a la base y la que levanta al caer.
        let landed = age - FALL / 2.75;
        if landed <= 0.0 {
            continue;
        }
        for k in 0..22u64 {
            let roll = |n: u64| dice(m.seed, k + 100 * (n + 1), 600 + (gift.x.abs() as u64));
            let sign = if roll(0) < 0.5 { '0' } else { '1' };
            let side = roll(1) * 2.0 - 1.0;
            let foot = pos2(
                x + side * size.x * 0.56,
                floor + (roll(2) - 0.45) * bits.height * 0.9,
            );
            let scale = Vec2::splat(0.95 + 0.4 * roll(3));
            let turn = (roll(4) - 0.5) * 1.6;
            let color = tone(0xF4F9FF, 0.95 * smooth(landed / 0.25));
            stage.sign_moving(bits, sign, foot, scale, turn, color);
            let life = 0.45 + 0.35 * roll(5);
            if k % 2 == 0 && landed < life {
                let up = vec2(side * 60.0, -(70.0 + 60.0 * roll(6))) * l.u;
                let at = foot + up * landed + vec2(0.0, 260.0 * l.u * landed * landed);
                let color = tone(0xF4F9FF, 0.8 * (1.0 - landed / life));
                stage.sign_moving(bits, sign, at, scale, turn + landed * 6.0, color);
            }
        }
    }
}

/// Un regalo con el centro de la base en `at`.
fn present(stage: &mut Stage, face: &Face, gift: &Gift, at: Pos2, size: Vec2, u: f32) {
    let paint = |color: u32| tone(color, 1.0);
    let body = Rect::from_min_max(
        at - vec2(size.x / 2.0, size.y),
        at + vec2(size.x / 2.0, 0.0),
    );
    let lid_tall = size.y * 0.22;
    stage.shade(body, paint(gift.paper[0]), paint(gift.paper[1]));
    // La sombra que echa la tapa.
    let under = Rect::from_min_size(body.min, vec2(size.x, lid_tall * 1.7));
    stage.shade(under, tone(0x000820, 0.50), Color32::TRANSPARENT);
    // La cinta.
    let band = size.x * 0.15;
    let strip = Rect::from_center_size(body.center(), vec2(band, size.y));
    let deep = mix(paint(gift.ribbon), paint(gift.paper[1]), 0.40);
    stage.shade(strip, paint(gift.ribbon), deep);
    let lid = Rect::from_min_size(
        body.min - vec2(size.x * 0.045, 0.0),
        vec2(size.x * 1.09, lid_tall),
    );
    let bright = mix(paint(gift.paper[0]), paint(0xFFFFFF), 0.30);
    stage.shade(lid, bright, paint(gift.paper[0]));
    let strip = Rect::from_center_size(lid.center(), vec2(band * 1.15, lid_tall));
    stage.rect(strip, mix(paint(gift.ribbon), paint(0xFFFFFF), 0.35));
    // El lazo: dos lazadas y el nudo.
    let knot = lid.center_top();
    let loops = vec2(size.x * 0.17, lid_tall * 0.72);
    for side in [-1.0, 1.0] {
        let center = knot + vec2(side * loops.x * 0.95, -loops.y * 0.75);
        let mut edge = [Pos2::ZERO; 18];
        for (n, corner) in edge.iter_mut().enumerate() {
            let angle = n as f32 / 18.0 * std::f32::consts::TAU;
            let (sin, cos) = angle.sin_cos();
            *corner = center + vec2(cos * loops.x, (sin - side * cos * 0.5) * loops.y);
        }
        stage.fan(center, &edge, deep, paint(gift.ribbon));
    }
    let knot = knot - vec2(0.0, loops.y * 0.35);
    stage.disc(knot, band * 0.52, paint(0xFFFFFF), paint(gift.ribbon));
    // La etiqueta.
    let tag = Rect::from_center_size(
        body.center() + vec2(0.0, lid_tall * 0.62),
        vec2(face.advance * 4.9, face.height * 1.75),
    );
    stage.rect(tag.translate(vec2(0.0, 1.5 * u)), tone(0x0B1530, 0.45));
    stage.rect(tag, paint(0xFFFBEF));
    stage.label(face, gift.label, tag.center(), 0.0, paint(0x1B2745));
}

// --- Lo que se escribe -------------------------------------------------------

/// Cuántos signos de una orden van tecleados: a ritmo de persona, no de
/// metrónomo.
fn typed(m: &Moment, start: f32, len: f32, count: usize) -> usize {
    let mut total = 0.0;
    let pace =
        |n: usize| 0.55 + 0.9 * dice(m.seed, n as u64, 60) + if n % 7 == 6 { 0.7 } else { 0.0 };
    for n in 0..count {
        total += pace(n);
    }
    let now = span(m.t, start, len) * total;
    let mut sum = 0.0;
    (0..count)
        .take_while(|n| {
            sum += pace(*n);
            sum <= now
        })
        .count()
}

fn transcript(stage: &mut Stage, m: &Moment, l: &Layout) {
    let login = tr("ssh navidad@polo-norte");
    let make = tr("make arbol");
    let prompt = tr("navidad@polo-norte:~$ ");
    let answer = [
        tr("Conectado a polo-norte (25.12.20.26), puerto 25.").to_owned(),
        trf!(
            "Huella: {huella}",
            huella = "SHA256:HoHoHoHoHoHoHoHoHoHoHoHoHoHoHoHo"
        ),
        tr("Último acceso: 25 de diciembre de 2025 desde chimenea").to_owned(),
    ];
    let done = span(m.t, BUILD, BUILD_LEN);
    let bar = {
        let full = (done * 24.0).round() as usize;
        let percent = (done * 100.0).round() as u32;
        trf!(
            "Compilando ramas [{barra}] {porcentaje} %",
            barra = format!("{}{}", "#".repeat(full), "-".repeat(24 - full)),
            porcentaje = format!("{percent:>3}")
        )
    };
    let result = tr("0 errores, 0 avisos, 3 regalos.");
    // El tamaño lo pone el renglón más largo.
    let longest = answer
        .iter()
        .map(|line| line.chars().count())
        .chain([
            bar.chars().count(),
            prompt.chars().count() + make.chars().count() + 1,
        ])
        .max()
        .unwrap_or(1);
    let wide = advance(m.ctx);
    let size = (m.font * 1.22)
        .max(16.5 * l.u)
        .min(l.lines_size.x / longest as f32 / wide * 0.995)
        .min(l.lines_size.y / 7.6 / 1.45);
    let size = (size * 2.0).floor().max(8.0) / 2.0;
    let step = size * 1.5;
    let row = |n: usize| l.lines + vec2(0.0, step * n as f32);
    let line = |text: &str| fit(m.ctx, text, FontFamily::Monospace, size, f32::INFINITY);

    let advance = size * wide;
    let mut cursor = None;
    // Las dos órdenes: lo que se teclea, con su símbolo del sistema delante.
    for (n, before, text, start, len) in
        [(0, "$ ", login, LOGIN, 1.05), (4, prompt, make, MAKE, 0.55)]
    {
        if m.t < start - 0.2 {
            break;
        }
        let head = before.chars().count();
        let count = typed(m, start, len, text.chars().count());
        let galley = line(&format!("{before}{text}"));
        stage.text(&galley, row(n), |n, _| {
            let color = if n < head { 0x5BE3A1 } else { 0xF3F7FF };
            (n < head + count).then(|| Letter::plain(tone(color, 1.0)))
        });
        cursor = Some(row(n) + vec2((head + count) as f32 * advance, 0.0));
        if m.t > start + len + 0.12 {
            cursor = None;
        }
    }
    for (n, text) in answer.iter().enumerate() {
        let age = m.t - ANSWER - n as f32 * 0.17;
        if age <= 0.0 {
            break;
        }
        let galley = line(text);
        let print = text.find("SHA256").map(|byte| text[..byte].chars().count());
        let shown = smooth(age / 0.12);
        stage.text(&galley, row(n + 1), |n, _| {
            let color = if print.is_some_and(|from| n >= from) {
                0xFFCF7A
            } else {
                0xA9BADB
            };
            Some(Letter::plain(tone(color, shown)))
        });
    }
    if m.t > BUILD {
        let galley = line(&bar);
        let from = bar.find('[').map_or(0, |byte| bar[..byte].chars().count());
        stage.text(&galley, row(5), |n, _| {
            let color = match n.checked_sub(from + 1) {
                Some(n) if n < 24 && (n as f32) < done * 24.0 - 0.5 => 0x63E88F,
                Some(n) if n < 24 => 0x4A5E86,
                _ => 0xA9BADB,
            };
            Some(Letter::plain(tone(color, 1.0)))
        });
    }
    if m.t > DONE {
        let galley = line(result);
        let shown = smooth((m.t - DONE) / 0.12);
        stage.text(&galley, row(6), |_, _| {
            Some(Letter::plain(tone(0x63E88F, shown)))
        });
        cursor = Some(row(7));
    }
    // El cursor: quieto mientras se teclea y parpadeando cuando espera.
    if let Some(at) = cursor {
        let waits = m.t > DONE;
        if !waits || (m.t * 1.6).fract() < 0.55 {
            let block = Rect::from_min_size(
                at + vec2(1.0, size * 0.10),
                vec2(advance * 0.95, size * 1.06),
            );
            stage.rect(block, tone(0xDCE8FF, 0.85));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_is_a_tree() {
        for (row, text) in TREE.iter().chain(&TRUNK).enumerate() {
            // Un espacio sería un agujero, y con un número par no habría
            // centro.
            assert!(text.bytes().all(|sign| sign.is_ascii_graphic()), "{text}");
            assert_eq!(text.len() % 2, 1, "{row}: {text}");
        }
        for tier in TIERS.windows(2) {
            let rows = &TREE[tier[0]..tier[1]];
            assert!(
                rows.windows(2).all(|pair| pair[0].len() < pair[1].len()),
                "{rows:?}"
            );
        }
        assert_eq!(TIERS[4], TREE.len());
        // Las bolas cuelgan del árbol, y cada una en su sitio.
        for (n, (row, column, _)) in BALLS.iter().enumerate() {
            let half = TREE[*row].len() / 2;
            assert!(column.unsigned_abs() as usize <= half, "{n}");
            let taken = |ball: &(usize, i32, u32)| (ball.0, ball.1) == (*row, *column);
            assert_eq!(BALLS.iter().filter(|ball| taken(ball)).count(), 1);
        }
    }

    #[test]
    fn the_drawing_fits_in_any_window() {
        for (w, h) in [
            (760.0, 480.0),
            (800.0, 1200.0),
            (1280.0, 800.0),
            (3440.0, 1440.0),
            (3840.0, 2160.0),
        ] {
            let window = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
            let l = Layout::new(window);
            let half = TREE[TREE.len() - 1].len() as f32 / 2.0 * l.cell.x;
            // La estrella, con su radio, y los lados de la última fila.
            let star = l.top - vec2(0.0, l.cell.y * 2.6);
            assert!(window.contains(star), "{w}×{h}");
            for side in [-half, half] {
                assert!(window.contains(pos2(l.top.x + side, l.ground)), "{w}×{h}");
            }
            for gift in &PRESENTS {
                let x = l.top.x + gift.x * l.cell.x;
                let reach = gift.size.x * l.cell.x * 0.55;
                assert!(x - reach > 0.0 && x + reach < w, "{w}×{h}: {}", gift.label);
            }
            // El texto no llega al árbol.
            if w > h * 1.2 {
                assert!(l.lines.x + l.lines_size.x < l.top.x - half, "{w}×{h}");
            } else {
                assert!(l.lines.y + l.lines_size.y < star.y, "{w}×{h}");
            }
        }
    }

    #[test]
    fn everything_happens_before_it_fades() {
        let last = BALLS
            .iter()
            .map(|ball| row_time(ball.0))
            .fold(0.0, f32::max);
        assert!(last < DONE);
        // Entre el título y el final hay tiempo de leerlo.
        const { assert!(LENGTH - TITLE > 3.0) };
    }
}
