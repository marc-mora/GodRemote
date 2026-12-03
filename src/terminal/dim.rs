//! Colores definitivos de una celda del terminal: `inverse`, la selección
//! y el texto atenuado (SGR 2) que se sigue leyendo.
//!
//! `Color32::gamma_multiply` no aclara ni oscurece: baja la opacidad (el
//! color va premultiplicado). Atenuar así el primer plano lo deja medio
//! transparente, y cuando la aplicación remota le pone fondo propio a la
//! celda —la caja de entrada de Claude o de Codex, por ejemplo— el texto
//! se funde con ese fondo y desaparece. Aquí se atenúa mezclando con el
//! fondo que de verdad se va a pintar, sin tocar el alfa y sin bajar de un
//! contraste mínimo: atenuado no es invisible.

use egui::Color32;

/// Pasos de mezcla hacia el fondo, de 0,1: cuatro (0,4) dejan el 60 % del
/// color original, como el `gamma_multiply(0.6)` de antes sobre el fondo
/// del tema.
const STEPS: u8 = 4;
const STEP: f32 = 0.1;

/// Contraste (WCAG 2) que debe quedarle al texto atenuado sobre su fondo:
/// el mismo 4,5:1 que el tema claro exige al texto tenue.
const MIN_CONTRAST: f32 = 4.5;

/// Mezcla `a` con `b` en espacio gamma, conservando el alfa de `a`.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let c = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_premultiplied(c(a.r(), b.r()), c(a.g(), b.g()), c(a.b(), b.b()), a.a())
}

/// `fg` atenuado sobre `bg`. Si al mezclarlo del todo no llega al
/// contraste mínimo se atenúa menos, y si ni sin atenuar llega (porque la
/// aplicación ya eligió un color ilegible) se deja como está: atenuar
/// nunca empeora lo que había.
pub fn dim(fg: Color32, bg: Color32) -> Color32 {
    for step in (1..=STEPS).rev() {
        let out = mix(fg, bg, f32::from(step) * STEP);
        if crate::ui::chrome::contrast(out, bg) >= MIN_CONTRAST {
            return out;
        }
    }
    fg
}

/// Colores con los que se pinta una celda: el primer plano y el fondo ya
/// resueltos. `selection` son los de la selección cuando la celda está
/// dentro. El atenuado va el último, sobre el fondo definitivo.
pub fn cell_colors(
    mut fg: Color32,
    mut bg: Color32,
    inverse: bool,
    faint: bool,
    selection: Option<(Color32, Color32)>,
) -> (Color32, Color32) {
    if inverse {
        std::mem::swap(&mut fg, &mut bg);
    }
    if let Some((sel_fg, sel_bg)) = selection {
        fg = sel_fg;
        bg = sel_bg;
    }
    if faint {
        fg = dim(fg, bg);
    }
    (fg, bg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::chrome::contrast;

    /// Tema oscuro de la casa (`Theme::base`) y tema claro, en el terminal.
    const DARK_FG: Color32 = Color32::from_rgb(0xd4, 0xd7, 0xdd);
    const DARK_BG: Color32 = Color32::from_rgb(0x12, 0x14, 0x18);
    const LIGHT_FG: Color32 = Color32::from_rgb(0x1f, 0x23, 0x28);
    const LIGHT_BG: Color32 = Color32::from_rgb(0xf9, 0xf9, 0xf7);

    /// Distancia entre dos colores (sin el alfa), para decir si atenuar se
    /// nota.
    fn apart(a: Color32, b: Color32) -> i32 {
        let d = |x: u8, y: u8| (i32::from(x) - i32::from(y)).abs();
        d(a.r(), b.r()) + d(a.g(), b.g()) + d(a.b(), b.b())
    }

    #[test]
    fn dim_stays_opaque_and_readable() {
        // Sobre el fondo del tema oscuro: se atenúa de verdad (se acerca
        // al fondo), sin perder opacidad ni legibilidad.
        let out = dim(DARK_FG, DARK_BG);
        assert_eq!(out.a(), 255, "el atenuado no debe bajar la opacidad");
        assert!(apart(out, DARK_FG) > 60, "{out:?} no se ha atenuado");
        assert!(apart(out, DARK_BG) > 60, "{out:?} se funde con el fondo");
        assert!(contrast(out, DARK_BG) >= MIN_CONTRAST);
        // Y con el tema claro, igual.
        let out = dim(LIGHT_FG, LIGHT_BG);
        assert_eq!(out.a(), 255);
        assert!(apart(out, LIGHT_FG) > 60, "{out:?} no se ha atenuado");
        assert!(contrast(out, LIGHT_BG) >= MIN_CONTRAST);
    }

    #[test]
    fn dim_survives_a_background_set_by_the_program() {
        // El caso del usuario: la caja de entrada de Claude o de Codex se
        // pinta con fondo propio y dentro escribe atenuado.
        let white = Color32::WHITE;
        for (fg, bg) in [
            (white, Color32::from_gray(0x44)), // el gris de la captura
            (white, Color32::from_gray(0x08)), // un fondo casi negro
            (white, Color32::from_rgb(0x2e, 0x34, 0x40)),
            (LIGHT_FG, Color32::from_gray(0xbc)), // una caja clara
            (LIGHT_FG, Color32::WHITE),
        ] {
            let out = dim(fg, bg);
            assert_eq!(out.a(), 255, "{bg:?}");
            // Lo que de verdad fallaba: con la opacidad bajada, sobre un
            // fondo propio de la aplicación el texto se fundía con él.
            assert!(
                contrast(out, bg) >= MIN_CONTRAST,
                "{out:?} sobre {bg:?}: {}",
                contrast(out, bg)
            );
            assert!(apart(out, fg) > 40, "{out:?} no se ha atenuado");
        }
        // Cuanto menos contraste de partida, menos se atenúa.
        let gris = dim(white, Color32::from_gray(0x44));
        let negro = dim(white, Color32::from_gray(0x08));
        assert!(apart(gris, white) < apart(negro, white));
    }

    #[test]
    fn dim_never_makes_unreadable_text_worse() {
        // Un gris medio sobre otro: ya no llega al mínimo, así que no se
        // atenúa nada en vez de rematarlo.
        let fg = Color32::from_gray(0x90);
        let bg = Color32::from_gray(0x70);
        assert!(contrast(fg, bg) < MIN_CONTRAST);
        assert_eq!(dim(fg, bg), fg);
    }

    #[test]
    fn cell_colors_apply_inverse_selection_and_dim_in_order() {
        let fg = Color32::WHITE;
        let bg = Color32::from_gray(0x44);
        // Sin nada, los colores de la celda tal cual.
        assert_eq!(cell_colors(fg, bg, false, false, None), (fg, bg));
        // `inverse` los intercambia, y el atenuado va sobre el fondo ya
        // intercambiado (el blanco), no sobre el de la celda.
        let (ifg, ibg) = cell_colors(fg, bg, true, true, None);
        assert_eq!(ibg, fg);
        assert!(contrast(ifg, fg) >= MIN_CONTRAST, "{ifg:?}");
        assert!(apart(ifg, bg) > 0, "{ifg:?} debería haberse atenuado");
        // Seleccionada, manda la selección; el atenuado se mide sobre ella.
        let sel = (Color32::WHITE, Color32::from_rgb(0x2f, 0x5d, 0x9e));
        let (sfg, sbg) = cell_colors(fg, bg, false, true, Some(sel));
        assert_eq!(sbg, sel.1);
        assert!(contrast(sfg, sel.1) >= MIN_CONTRAST, "{sfg:?}");
    }
}
