//! La línea de ayuda de la felicitación: cómo se quita y, aparte, el «No
//! volver a mostrar».

use egui::{FontFamily, Pos2, Rect, pos2, vec2};

use super::stage::{Letter, Moment, Stage, fit, mix, smooth, span, tone};
use crate::i18n::tr;

/// Cuándo aparece: la escena empieza sola.
const START: f32 = 0.9;

/// Lo que se sabe de quien mira.
pub(super) struct Hand {
    pub pointer: Option<Pos2>,
    /// Con «No volver a mostrar»: sobra si ya se ha dicho.
    pub link: bool,
}

/// La pinta, abajo en el centro, y devuelve dónde se pulsa «No volver a
/// mostrar» (en ningún sitio, si no está).
pub(super) fn paint(stage: &mut Stage, m: &Moment, hand: &Hand) -> Rect {
    let shown = smooth(span(m.t, START, 0.6));
    if shown <= 0.0 {
        return Rect::NOTHING;
    }
    let u = (m.rect.width() / 1280.0).min(m.rect.height() / 800.0);
    let size = (m.font * 0.92).max(11.0 * u);
    let room = m.rect.width() * 0.72;
    let help = tr("Pulsa una tecla o haz clic para seguir");
    let link = tr("No volver a mostrar");
    let layout =
        |text: &str, size: f32| fit(m.ctx, text, FontFamily::Proportional, size, f32::INFINITY);
    // Los márgenes van con la letra: si no cabe, encoge todo a la vez.
    let measure = |size: f32| {
        let help = layout(help, size);
        let link = hand.link.then(|| layout(link, size));
        let wide = help.size().x
            + size * 2.4
            + link.as_ref().map_or(0.0, |link| link.size().x + size * 2.4);
        (help, link, wide)
    };
    let (mut help, mut link, mut wide) = measure(size);
    let mut size = size;
    if wide > room {
        size *= room / wide;
        (help, link, wide) = measure(size);
    }
    let tall = help.size().y + size * 0.95;
    let center = pos2(
        m.rect.center().x,
        m.rect.bottom() - tall / 2.0 - 13.0 * u.max(0.7),
    );
    let body = Rect::from_center_size(center, vec2(wide, tall));
    let text_at = |x: f32| pos2(x, center.y - help.size().y / 2.0);
    stage.pill(body.expand(1.0), tone(0x8FA8DC, 0.26 * shown));
    stage.pill(body, tone(0x0A1230, 0.82 * shown));
    let ink = tone(0xA9B8DC, shown);
    stage.text(&help, text_at(body.left() + size * 1.2), |_, _| {
        Some(Letter::plain(ink))
    });
    let Some(link) = link else {
        return Rect::NOTHING;
    };
    let area = Rect::from_min_max(
        pos2(body.right() - link.size().x - size * 2.4, body.top()),
        body.max,
    );
    let hover = hand.pointer.is_some_and(|at| area.contains(at));
    let lit = if hover { 0.34 } else { 0.13 };
    stage.pill(area.shrink(size * 0.16), tone(0xA8C4FF, lit * shown));
    let ink = mix(
        tone(0xDDE7FF, 1.0),
        tone(0xFFFFFF, 1.0),
        if hover { 1.0 } else { 0.0 },
    );
    let ink = ink.gamma_multiply(shown);
    stage.text(&link, text_at(area.left() + size * 1.2), |_, _| {
        Some(Letter::plain(ink))
    });
    area
}
