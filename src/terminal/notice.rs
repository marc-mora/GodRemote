//! Aviso flotante y efímero encima del terminal: el porcentaje al cambiar
//! el zoom de la pestaña y la pista de Mayús + clic derecho. Se pinta sin
//! pedir sitio ni robar el foco, y se va solo a los pocos segundos.

use egui::{Color32, FontId, Painter, Pos2, Rect, Vec2};

use crate::i18n::tr;
use crate::trf;

/// Segundos que se ve entero.
const FULL: f64 = 2.0;
/// Segundos que tarda en apagarse después.
const FADE: f64 = 0.8;

/// Tamaño de letra y márgenes del recuadro.
const TEXT: f32 = 13.0;
const PAD: Vec2 = Vec2::new(10.0, 5.0);
/// Separación del borde de abajo del terminal.
const MARGIN: f32 = 10.0;

/// Zoom en porcentaje del tamaño de letra del tema: `size` es el que de
/// verdad se usa (el del tema más el del zoom, ya acotado).
pub fn percent(base: f32, size: f32) -> u32 {
    if base <= 0.0 || base.is_nan() || !size.is_finite() {
        return 100;
    }
    (size / base * 100.0).round().clamp(1.0, 9999.0) as u32
}

/// Texto del aviso del zoom. Al volver al tamaño del tema lo dice, que es
/// lo que se quiere saber.
pub fn zoom_text(percent: u32) -> String {
    if percent == 100 {
        tr("Zoom 100 % (tamaño normal)").to_string()
    } else {
        trf!("Zoom {percent} %", percent)
    }
}

/// Aviso en curso, si lo hay.
#[derive(Default)]
pub struct Notice {
    /// Texto y momento (el `time` de egui) en que se mostró.
    shown: Option<(String, f64)>,
}

impl Notice {
    /// Enseña `text` (reemplaza al que hubiera y reinicia la cuenta).
    pub fn show(&mut self, text: impl Into<String>, now: f64) {
        self.shown = Some((text.into(), now));
    }

    /// Opacidad con la que toca pintarlo: 1 mientras se ve entero, bajando
    /// hasta 0 al caducar.
    pub fn alpha(&self, now: f64) -> f32 {
        let Some((_, since)) = &self.shown else {
            return 0.0;
        };
        let age = now - since;
        if age < 0.0 {
            // El reloj no vuelve atrás, pero por si acaso.
            return 1.0;
        }
        if age <= FULL {
            return 1.0;
        }
        let alpha = (1.0 - (age - FULL) / FADE).clamp(0.0, 1.0) as f32;
        // Lo que ya no se distingue de nada cuenta como caducado (y así no
        // se pide otro fotograma por un resto de coma flotante).
        if alpha < 0.01 { 0.0 } else { alpha }
    }

    /// Lo pinta abajo en el centro de `rect` (lejos de la búsqueda y del
    /// indicador del historial, que van arriba a la derecha). Devuelve si
    /// sigue vivo: mientras lo esté hay que repintar para que se apague.
    pub fn paint(
        &mut self,
        painter: &Painter,
        rect: Rect,
        visuals: &egui::Visuals,
        now: f64,
    ) -> bool {
        let alpha = self.alpha(now);
        if alpha <= 0.0 {
            self.shown = None;
            return false;
        }
        let Some((text, _)) = &self.shown else {
            return false;
        };
        let font = FontId::proportional(TEXT);
        let galley = painter.layout_no_wrap(text.clone(), font, Color32::PLACEHOLDER);
        let size = galley.size() + 2.0 * PAD;
        if size.x > rect.width() || size.y > rect.height() {
            return true;
        }
        let box_rect = Rect::from_min_size(
            Pos2::new(
                (rect.center().x - size.x / 2.0).round(),
                (rect.bottom() - MARGIN - size.y).round(),
            ),
            size,
        );
        painter.rect(
            box_rect,
            6.0,
            visuals.window_fill.gamma_multiply(0.92 * alpha),
            egui::Stroke::new(1.0, visuals.window_stroke.color.gamma_multiply(alpha)),
            egui::StrokeKind::Inside,
        );
        painter.galley(
            box_rect.min + PAD,
            galley,
            visuals.text_color().gamma_multiply(alpha),
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_is_a_percentage_of_the_theme_size() {
        assert_eq!(percent(14.0, 14.0), 100);
        assert_eq!(percent(14.0, 15.0), 107);
        assert_eq!(percent(10.0, 11.0), 110);
        assert_eq!(percent(14.0, 7.0), 50);
        // Un tema sin tamaño (no debería pasar) no revienta ni divide por
        // cero.
        assert_eq!(percent(0.0, 12.0), 100);
        assert_eq!(percent(14.0, f32::NAN), 100);
    }

    #[test]
    fn zoom_text_says_when_it_is_back_to_normal() {
        // (Las pruebas corren en español.)
        assert_eq!(zoom_text(110), "Zoom 110 %");
        assert_eq!(zoom_text(100), "Zoom 100 % (tamaño normal)");
    }

    #[test]
    fn the_notice_fades_out_and_expires() {
        let mut notice = Notice::default();
        assert_eq!(notice.alpha(0.0), 0.0, "sin aviso no se pinta nada");
        notice.show("Zoom 110 %", 100.0);
        assert_eq!(notice.alpha(100.0), 1.0);
        assert_eq!(notice.alpha(100.0 + FULL), 1.0);
        // A mitad del apagado, a medio camino.
        let half = notice.alpha(100.0 + FULL + FADE / 2.0);
        assert!((0.4..=0.6).contains(&half), "{half}");
        assert_eq!(notice.alpha(100.0 + FULL + FADE), 0.0);
        assert_eq!(notice.alpha(100.0 + FULL + FADE + 10.0), 0.0);
        // Otro aviso reinicia la cuenta.
        notice.show("Zoom 120 %", 100.0 + FULL + FADE / 2.0);
        assert_eq!(notice.alpha(100.0 + FULL + FADE), 1.0);
    }
}
