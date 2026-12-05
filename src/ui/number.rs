//! Campos numéricos: un número que se puede escribir a mano con dos
//! flechas al lado para subirlo y bajarlo.
//!
//! Antes se usaba el `DragValue` de egui a secas, que solo se mueve
//! arrastrando el ratón de lado y pone el puntero de «cambiar el ancho»:
//! parece el agarre de un desplazable que no existe y no se ve de qué otra
//! forma se cambia el número. Aquí el `DragValue` sigue dentro (es quien
//! deja escribir el número, lo formatea y lo mantiene entre su mínimo y su
//! máximo, y el arrastre lateral sigue valiendo como extra), pero a su
//! derecha van dos flechas que suben y bajan de paso en paso, se pueden
//! mantener pulsadas para repetir y se apagan al llegar al límite. El
//! puntero sobre el número es el de escribir texto.
//!
//! En las fuentes de egui no hay triángulos pequeños (▲ y ▼ salen como
//! cuadrados), así que las flechas se pintan a mano.
//!
//! La rueda del ratón no cambia el valor: `DragValue` no la mira y las
//! flechas tampoco.

use std::ops::RangeInclusive;

use egui::emath::Numeric;
use egui::{Id, Rect, Response, Sense, Shape, Stroke, Ui, Widget, pos2, vec2};

/// Ancho de la columna de las dos flechas, en puntos.
const ARROWS_WIDTH: f32 = 14.0;
/// Lo que hay que mantener pulsada una flecha para que empiece a repetir,
/// en segundos.
const REPEAT_DELAY: f64 = 0.4;
/// Pasos por segundo mientras se mantiene pulsada.
const REPEAT_RATE: f64 = 12.0;

/// Cómo se escribe el número (por ejemplo, con coma decimal).
type Formatter<'a> = Box<dyn 'a + Fn(f64, RangeInclusive<usize>) -> String>;
/// Cómo se lee lo que teclee el usuario.
type Parser<'a> = Box<dyn 'a + Fn(&str) -> Option<f64>>;

/// Un número con sus flechas. Se usa como cualquier control de egui:
/// `ui.add(Number::new(&mut valor).range(1..=50).suffix(" s"))`.
pub struct Number<'a, T: Numeric> {
    value: &'a mut T,
    range: RangeInclusive<T>,
    /// Cuánto sube o baja cada paso de las flechas; `None`: la velocidad
    /// del arrastre, o 1.
    step: Option<f64>,
    /// Velocidad del arrastre lateral (la de `DragValue`).
    speed: Option<f64>,
    suffix: String,
    max_decimals: Option<usize>,
    formatter: Option<Formatter<'a>>,
    parser: Option<Parser<'a>>,
}

impl<'a, T: Numeric> Number<'a, T> {
    pub fn new(value: &'a mut T) -> Self {
        Self {
            value,
            range: T::MIN..=T::MAX,
            step: None,
            speed: None,
            suffix: String::new(),
            max_decimals: None,
            formatter: None,
            parser: None,
        }
    }

    /// Mínimo y máximo: ni las flechas ni lo que se escriba se salen de
    /// ahí.
    pub fn range(mut self, range: RangeInclusive<T>) -> Self {
        self.range = range;
        self
    }

    /// Cuánto sube o baja cada paso de las flechas.
    pub fn step(mut self, step: f64) -> Self {
        self.step = Some(step);
        self
    }

    /// Velocidad del arrastre lateral (y, si no se dice otro, el paso).
    pub fn speed(mut self, speed: impl Into<f64>) -> Self {
        self.speed = Some(speed.into());
        self
    }

    /// Lo que va detrás del número («s», " %", " min"…).
    pub fn suffix(mut self, suffix: impl Into<String>) -> Self {
        self.suffix = suffix.into();
        self
    }

    pub fn max_decimals(mut self, decimals: usize) -> Self {
        self.max_decimals = Some(decimals);
        self
    }

    /// Cómo se escribe el número (por ejemplo, con coma decimal).
    pub fn formatter(
        mut self,
        formatter: impl 'a + Fn(f64, RangeInclusive<usize>) -> String,
    ) -> Self {
        self.formatter = Some(Box::new(formatter));
        self
    }

    /// Cómo se lee lo que teclee el usuario.
    pub fn parser(mut self, parser: impl 'a + Fn(&str) -> Option<f64>) -> Self {
        self.parser = Some(Box::new(parser));
        self
    }
}

impl<T: Numeric> Widget for Number<'_, T> {
    fn ui(self, ui: &mut Ui) -> Response {
        let Self {
            value,
            range,
            step,
            speed,
            suffix,
            max_decimals,
            formatter,
            parser,
        } = self;
        let (low, high) = (range.start().to_f64(), range.end().to_f64());
        let before = value.to_f64();
        let step = pick_step(step, speed, T::INTEGRAL);
        // El `DragValue` trabaja sobre una copia: así las flechas pueden
        // tocar el valor de verdad sin pelearse con él por el préstamo.
        let mut dragged = *value;

        let inner = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let mut drag = egui::DragValue::new(&mut dragged)
                .range(range.clone())
                .speed(speed.unwrap_or(step));
            if !suffix.is_empty() {
                drag = drag.suffix(suffix);
            }
            if let Some(decimals) = max_decimals {
                drag = drag.max_decimals(decimals);
            }
            if let Some(formatter) = formatter {
                drag = drag.custom_formatter(formatter);
            }
            if let Some(parser) = parser {
                drag = drag.custom_parser(parser);
            }
            let number = ui.add(drag);
            // El puntero de arrastre lateral hacía pensar en un desplazable
            // que no existe: aquí se dice que el número se escribe.
            if number.hovered() && !number.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
            let (steps, arrows) = arrows(ui, number.id, before > low, before < high);
            (number.union(arrows), steps)
        });
        let (mut response, steps) = inner.inner;

        let mut next = dragged.to_f64();
        if steps != 0 {
            next = tidy(next + steps as f64 * step).clamp(low, high);
        }
        // (Un valor que viniera fuera de rango lo recorta el `DragValue`
        // nada más verlo, como siempre ha hecho.)
        *value = T::from_f64(next);
        if value.to_f64() != before {
            response.mark_changed();
        }
        response
    }
}

/// El paso de las flechas: el que se diga, o la velocidad del arrastre, o
/// uno (en los enteros, nunca menos de uno).
fn pick_step(step: Option<f64>, speed: Option<f64>, integral: bool) -> f64 {
    let step = step.or(speed).unwrap_or(1.0).abs();
    if integral {
        step.max(1.0).round()
    } else if step > 0.0 {
        step
    } else {
        1.0
    }
}

/// Quita la morralla de la coma flotante (0.1 + 0.2 = 0.30000000000000004).
fn tidy(value: f64) -> f64 {
    let rounded = (value * 1e10).round() / 1e10;
    if rounded.is_finite() { rounded } else { value }
}

/// Las dos flechas, una encima de otra. Devuelve cuántos pasos hay que dar
/// (positivo: hacia arriba) y su respuesta.
fn arrows(ui: &mut Ui, base: Id, can_down: bool, can_up: bool) -> (i32, Response) {
    let height = ui.spacing().interact_size.y.max(16.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ARROWS_WIDTH, height), Sense::hover());
    let middle = rect.center().y;
    let top = Rect::from_min_max(rect.min, pos2(rect.max.x, middle - 0.5));
    let bottom = Rect::from_min_max(pos2(rect.min.x, middle + 0.5), rect.max);
    let up = ui.interact(top, base.with("arriba"), Sense::click_and_drag());
    let down = ui.interact(bottom, base.with("abajo"), Sense::click_and_drag());
    paint(ui, top, &up, true, can_up);
    paint(ui, bottom, &down, false, can_down);
    let steps = presses(ui, &up, can_up) - presses(ui, &down, can_down);
    (steps, up.union(down))
}

/// Cuántos pasos da una flecha en este fotograma: uno al pulsarla y, si se
/// mantiene pulsada, unos cuantos por segundo.
fn presses(ui: &Ui, response: &Response, enabled: bool) -> i32 {
    let memory = response.id.with("mantenida");
    let now = ui.input(|i| i.time);
    if !enabled {
        ui.ctx().data_mut(|data| data.remove::<Held>(memory));
        return 0;
    }
    if !response.is_pointer_button_down_on() {
        // Soltada. Un clic tan corto que la pulsación y lo que la suelta
        // caen en el mismo fotograma no llegó a contarse: cuenta ahora.
        let counted = ui.ctx().data_mut(|data| data.remove_temp::<Held>(memory));
        return (response.clicked() && counted.is_none()) as i32;
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    // Mientras está pulsada hacen falta fotogramas aunque no pase nada
    // más: la repetición va con el reloj.
    ui.ctx().request_repaint();
    let held: Option<Held> = ui.ctx().data(|data| data.get_temp(memory));
    let Some(held) = held else {
        // El fotograma en el que se pulsa: un paso.
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                memory,
                Held {
                    since: now,
                    last: now,
                },
            );
        });
        return 1;
    };
    if now - held.since < REPEAT_DELAY || now - held.last < 1.0 / REPEAT_RATE {
        return 0;
    }
    // Los pasos que tocan por el tiempo pasado (si la ventana va lenta, no
    // se pierden, pero tampoco se dispara).
    let steps = ((now - held.last) * REPEAT_RATE).floor().clamp(1.0, 10.0) as i32;
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            memory,
            Held {
                since: held.since,
                last: now,
            },
        );
    });
    steps
}

/// Una flecha mantenida pulsada: cuándo se pulsó y cuándo dio el último
/// paso (segundos del reloj de egui).
#[derive(Clone, Copy, Default)]
struct Held {
    since: f64,
    last: f64,
}

/// Pinta una flecha (el triángulo a mano: en las fuentes de egui no hay
/// triángulos pequeños).
fn paint(ui: &Ui, rect: Rect, response: &Response, up: bool, enabled: bool) {
    let visuals = ui.style().interact(response);
    let (fill, color) = if enabled {
        (visuals.bg_fill, visuals.fg_stroke.color)
    } else {
        (
            ui.visuals().widgets.noninteractive.bg_fill,
            ui.visuals().weak_text_color(),
        )
    };
    let painter = ui.painter();
    painter.rect_filled(rect.shrink(0.5), 2.0, fill);
    let center = rect.center();
    let (half_width, half_height) = (3.0, 2.0);
    let (tip, base) = if up {
        (center.y - half_height, center.y + half_height)
    } else {
        (center.y + half_height, center.y - half_height)
    };
    painter.add(Shape::convex_polygon(
        vec![
            pos2(center.x - half_width, base),
            pos2(center.x + half_width, base),
            pos2(center.x, tip),
        ],
        color,
        Stroke::NONE,
    ));
}

#[cfg(test)]
mod tests {
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput};

    use super::*;

    /// Un número de prueba en una ventana, fotograma a fotograma. El valor
    /// y su rango los trae quien la usa: así se puede leer el valor entre
    /// fotograma y fotograma.
    struct Harness {
        ctx: egui::Context,
        time: f64,
        /// Dónde quedó el control en el último fotograma.
        rect: Rect,
    }

    impl Harness {
        fn new() -> Self {
            Self {
                ctx: egui::Context::default(),
                time: 0.0,
                rect: Rect::ZERO,
            }
        }

        /// Un fotograma con los sucesos que llegan.
        fn frame(&mut self, events: Vec<Event>, value: &mut i32, range: RangeInclusive<i32>) {
            self.time += 1.0 / 60.0;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 200.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let ctx = self.ctx.clone();
            let mut rect = self.rect;
            let mut output = ctx.run_ui(input, |ui| {
                rect = ui
                    .add(Number::new(&mut *value).range(range.clone()).suffix(" s"))
                    .rect;
            });
            output.textures_delta.clear();
            self.rect = rect;
        }

        /// Deja pasar el tiempo sin pintar nada (para la repetición).
        fn wait(&mut self, secs: f64) {
            self.time += secs;
        }

        /// Un clic entero: mover el ratón, pulsar y soltar.
        fn click(&mut self, pos: Pos2, value: &mut i32, range: RangeInclusive<i32>) {
            self.frame(vec![Event::PointerMoved(pos)], value, range.clone());
            self.frame(vec![button(pos, true)], value, range.clone());
            self.frame(vec![button(pos, false)], value, range);
        }

        /// El centro de la flecha de subir.
        fn up(&self) -> Pos2 {
            pos2(
                self.rect.max.x - ARROWS_WIDTH / 2.0,
                self.rect.min.y + self.rect.height() * 0.25,
            )
        }

        /// El centro de la flecha de bajar.
        fn down(&self) -> Pos2 {
            pos2(
                self.rect.max.x - ARROWS_WIDTH / 2.0,
                self.rect.max.y - self.rect.height() * 0.25,
            )
        }

        /// Un punto sobre el número, donde se escribe.
        fn number(&self) -> Pos2 {
            pos2(self.rect.min.x + 4.0, self.rect.center().y)
        }
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn wheel() -> Event {
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, -3.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        }
    }

    /// Las flechas suben y bajan de paso en paso y no se pasan del mínimo
    /// ni del máximo.
    #[test]
    fn the_arrows_step_the_value_and_stop_at_the_limits() {
        let mut h = Harness::new();
        let range = 1..=7;
        let mut value = 5;
        // El primer fotograma solo coloca el control.
        h.frame(vec![], &mut value, range.clone());
        assert_eq!(value, 5);
        let (up, down) = (h.up(), h.down());

        h.click(up, &mut value, range.clone());
        assert_eq!(value, 6, "un clic, un paso");
        h.click(up, &mut value, range.clone());
        assert_eq!(value, 7);
        // En el máximo la flecha ya no hace nada.
        h.click(up, &mut value, range.clone());
        assert_eq!(value, 7, "no se pasa del máximo");

        for expected in (1..=6).rev() {
            h.click(down, &mut value, range.clone());
            assert_eq!(value, expected);
        }
        h.click(down, &mut value, range.clone());
        assert_eq!(value, 1, "no baja del mínimo");
    }

    /// Mantener pulsada una flecha repite el paso, pero no hasta que pasa
    /// un momento (un clic normal es un solo paso).
    #[test]
    fn holding_an_arrow_repeats_the_step() {
        let mut h = Harness::new();
        let range = 0..=1000;
        let mut value = 0;
        h.frame(vec![], &mut value, range.clone());
        let up = h.up();

        h.frame(vec![Event::PointerMoved(up)], &mut value, range.clone());
        h.frame(vec![button(up, true)], &mut value, range.clone());
        assert_eq!(value, 1, "al pulsar, un paso");

        // Antes de la espera no se repite, aunque se pinte.
        h.wait(REPEAT_DELAY / 2.0);
        h.frame(vec![], &mut value, range.clone());
        assert_eq!(value, 1, "todavía no se repite");

        // Pasada la espera, va subiendo sola.
        h.wait(REPEAT_DELAY);
        h.frame(vec![], &mut value, range.clone());
        let repeated = value;
        assert!(repeated > 1, "se repite: {repeated}");

        // Y al soltarla deja de subir (sin contar el clic otra vez).
        h.frame(vec![button(up, false)], &mut value, range.clone());
        h.wait(1.0);
        h.frame(vec![], &mut value, range.clone());
        assert_eq!(value, repeated, "soltada, se queda quieta");
    }

    /// Un número escrito a mano se recorta al mínimo y al máximo.
    #[test]
    fn a_number_typed_by_hand_is_checked() {
        let mut h = Harness::new();
        let range = 1..=7;
        let mut value = 5;
        h.frame(vec![], &mut value, range.clone());
        let number = h.number();

        // Un clic en el número deja escribir, con lo que había seleccionado.
        h.click(number, &mut value, range.clone());
        h.frame(vec![], &mut value, range.clone());
        h.frame(vec![Event::Text("999".into())], &mut value, range.clone());
        h.frame(vec![key(Key::Enter)], &mut value, range.clone());
        h.frame(vec![], &mut value, range.clone());
        assert_eq!(value, 7, "por encima del máximo, el máximo");

        h.click(number, &mut value, range.clone());
        h.frame(vec![], &mut value, range.clone());
        h.frame(vec![Event::Text("-4".into())], &mut value, range.clone());
        h.frame(vec![key(Key::Enter)], &mut value, range.clone());
        h.frame(vec![], &mut value, range.clone());
        assert_eq!(value, 1, "por debajo del mínimo, el mínimo");

        // Lo que no es un número no cambia nada.
        h.click(number, &mut value, range.clone());
        h.frame(vec![], &mut value, range.clone());
        h.frame(vec![Event::Text("pepe".into())], &mut value, range.clone());
        h.frame(vec![key(Key::Enter)], &mut value, range.clone());
        h.frame(vec![], &mut value, range.clone());
        assert_eq!(value, 1, "lo que no es un número se ignora");
    }

    /// Pasar la rueda del ratón por encima no cambia el valor (era de lo
    /// que se quejaba el usuario: parecía un desplazable).
    #[test]
    fn the_wheel_does_not_change_the_value() {
        let mut h = Harness::new();
        let range = 1..=7;
        let mut value = 5;
        h.frame(vec![], &mut value, range.clone());

        for over in [h.number(), h.up(), h.down()] {
            h.frame(vec![Event::PointerMoved(over)], &mut value, range.clone());
            for _ in 0..3 {
                h.frame(vec![wheel()], &mut value, range.clone());
            }
            assert_eq!(value, 5, "la rueda no mueve el número");
        }
    }

    #[test]
    fn the_step_is_the_one_given_or_the_drag_speed() {
        // Enteros: nunca menos de uno, y entero.
        assert_eq!(pick_step(None, None, true), 1.0);
        assert_eq!(pick_step(None, Some(0.1), true), 1.0);
        assert_eq!(pick_step(None, Some(100.0), true), 100.0);
        assert_eq!(pick_step(Some(5.0), Some(100.0), true), 5.0);
        // Con decimales: el que se diga, o la velocidad del arrastre.
        assert_eq!(pick_step(None, Some(0.1), false), 0.1);
        assert_eq!(pick_step(None, None, false), 1.0);
        assert_eq!(pick_step(Some(0.25), None, false), 0.25);
        // Un paso absurdo no deja el campo clavado.
        assert_eq!(pick_step(Some(0.0), None, false), 1.0);
        assert_eq!(pick_step(Some(-2.0), None, false), 2.0);
    }

    #[test]
    fn steps_land_on_round_numbers() {
        assert_eq!(tidy(0.1 + 0.2), 0.3);
        assert_eq!(tidy(1.0), 1.0);
        assert_eq!(tidy(2.5), 2.5);
        assert_eq!(tidy(-0.7000000000000001), -0.7);
        assert!(tidy(f64::INFINITY).is_infinite());
    }
}
