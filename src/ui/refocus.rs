//! El teclado vuelve a la pestaña tras pulsar en una barra.
//!
//! En egui, pulsar fuera de quien tiene el teclado se lo quita, y un botón no
//! se lo queda: después de usar uno de una barra no lo tiene nadie, y lo que
//! se teclea se pierde hasta pulsar en el terminal. Lo que rodea a una
//! pestaña (la barra de arriba, la de pestañas y la de estado; la cabecera y
//! la barra de información de un terminal, también en el mosaico y en una
//! ventana suelta) se declara con [`bar`], y [`due`] dice cuándo hay que
//! devolvérselo: al soltar el botón y cerrarse el menú que se hubiera abierto,
//! si lo pulsado no ha abierto nada ni se lo ha quedado un campo de texto.
//!
//! Es una regla para todas, y no una línea en cada botón, para que valga
//! también para los que vengan. La usa igual la paleta de órdenes, que se cierra
//! al elegir una ([`unless_something_opens`]).

use std::collections::HashSet;

use egui::{Context, Id, LayerId, Order, Rect, Ui};

/// Fotogramas tranquilos que se esperan antes de devolverlo. Lo que abre un
/// botón puede salir en el siguiente, y el menú que se cierra aún cuenta como
/// visible uno más.
const QUIET: u8 = 3;

/// Se ha pulsado en una barra y el teclado tiene que volver.
#[derive(Clone)]
struct Pending {
    /// Su pestaña (`None`: la activa de la ventana).
    tab: Option<u64>,
    /// Las ventanas y diálogos que ya había: solo cuenta lo que se abra.
    before: HashSet<LayerId>,
    /// La pasada en que se pulsó.
    pass: u64,
    /// Fotogramas seguidos sin nada pulsado ni ningún menú abierto.
    quiet: u8,
}

/// Cada ventana lleva su teclado, así que cada una lo suyo.
fn key(ctx: &Context) -> Id {
    Id::unique("godremote_refocus").with(ctx.viewport_id())
}

/// Las ventanas, los diálogos y los menús que hay a la vista.
fn layers(ctx: &Context) -> HashSet<LayerId> {
    ctx.memory(|m| m.areas().visible_layer_ids())
        .into_iter()
        .filter(|layer| matches!(layer.order, Order::Middle | Order::Foreground))
        .collect()
}

/// Lo que ocupa `rect`, ya pintado en `ui`, es una barra: al pulsar en ella,
/// el teclado vuelve después a la pestaña `tab` (`None`: la activa).
pub(super) fn bar(ui: &Ui, rect: Rect, tab: Option<u64>) {
    let ctx = ui.ctx();
    let pressed = ctx.input(|i| {
        let pressed = i.pointer.any_pressed();
        pressed.then(|| i.pointer.interact_pos()).flatten()
    });
    // (Con una ventana o un diálogo encima, lo pulsado es suyo.)
    let Some(pos) = pressed.filter(|pos| rect.contains(*pos)) else {
        return;
    };
    if ctx.layer_id_at(pos) != Some(ui.layer_id()) {
        return;
    }
    wait(ctx, tab);
}

/// Se ha elegido una orden en la paleta, que se cierra: el teclado vuelve a la
/// pestaña activa, si la orden no abre nada.
pub(super) fn unless_something_opens(ctx: &Context) {
    wait(ctx, None);
}

fn wait(ctx: &Context, tab: Option<u64>) {
    let pending = Pending {
        tab,
        before: layers(ctx),
        pass: ctx.cumulative_pass_nr(),
        quiet: 0,
    };
    let id = key(ctx);
    ctx.data_mut(|d| d.insert_temp(id, Some(pending)));
}

/// Al final del fotograma de una ventana, con todo lo suyo ya pintado: a qué
/// pestaña hay que devolver ahora el teclado (`Some(None)`: a la activa).
pub(super) fn due(ctx: &Context) -> Option<Option<u64>> {
    let id = key(ctx);
    let mut pending = ctx.data_mut(|d| d.remove_temp::<Option<Pending>>(id))??;
    let (pressed, down, pos) = ctx.input(|i| {
        let pointer = &i.pointer;
        (
            pointer.any_pressed(),
            pointer.any_down(),
            pointer.interact_pos(),
        )
    });
    let menu = egui::Popup::is_any_open(ctx);
    if pressed && pending.pass != ctx.cumulative_pass_nr() {
        // Una pulsación nueva fuera de las barras: si no es en su menú, el
        // teclado ya es cosa de donde se haya pulsado.
        let layer = pos.and_then(|pos| ctx.layer_id_at(pos));
        if !menu || layer.is_none_or(|layer| layer.order != Order::Foreground) {
            return None;
        }
    }
    pending.quiet = if down || menu { 0 } else { pending.quiet + 1 };
    if pending.quiet < QUIET {
        if pending.quiet > 0 {
            ctx.request_repaint();
        }
        ctx.data_mut(|d| d.insert_temp(id, Some(pending)));
        return None;
    }
    let taken = ctx.memory(|m| m.focused().is_some());
    if taken || !layers(ctx).is_subset(&pending.before) {
        return None;
    }
    ctx.request_repaint();
    Some(pending.tab)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::ui::host_combo::tests::Screen;

    /// Una ventana con una barra (un botón, un menú, uno que abre una ventana
    /// y un campo de texto), otra barra que es de la pestaña 7 y, debajo, lo
    /// que hace de terminal.
    #[derive(Default)]
    struct State {
        window: bool,
        text: String,
        /// A quién se ha devuelto el teclado.
        given: Vec<Option<u64>>,
    }

    fn screen() -> Screen<State> {
        Screen::new(State::default(), |state, ui| {
            let top = ui.horizontal(|ui| {
                let _ = ui.button("Nada");
                ui.menu_button("Menú", |ui| {
                    if ui.button("Entrada").clicked() {
                        ui.close();
                    }
                    if ui.button("Otra ventana").clicked() {
                        state.window = true;
                        ui.close();
                    }
                });
                if ui.button("Ventana").clicked() {
                    state.window = true;
                }
                ui.add(egui::TextEdit::singleline(&mut state.text).hint_text("Campo"));
            });
            bar(ui, top.response.rect, None);
            let own = ui.horizontal(|ui| ui.button("Suyo"));
            bar(ui, own.response.rect, Some(7));
            ui.add_space(200.0);
            let _ = ui.button("Terminal");
            if state.window {
                egui::Window::new("Una ventana")
                    .fixed_pos(egui::pos2(300.0, 250.0))
                    .show(ui.ctx(), |ui| ui.label("Con algo"));
            }
            state.given.extend(due(ui.ctx()));
        })
    }

    fn given(screen: &mut Screen<State>) -> Vec<Option<u64>> {
        for _ in 0..QUIET + 1 {
            screen.settle();
        }
        std::mem::take(&mut screen.state.given)
    }

    #[test]
    fn a_button_that_opens_nothing_gives_the_keyboard_back() {
        let mut screen = screen();
        assert_eq!(given(&mut screen), []);
        screen.click("Nada");
        assert_eq!(given(&mut screen), [None]);
        // Una vez por pulsación, y no en cada fotograma.
        assert_eq!(given(&mut screen), []);
        // Cada barra, a su pestaña.
        screen.click("Suyo");
        assert_eq!(given(&mut screen), [Some(7)]);
        // Lo que no es una barra no es cosa suya.
        screen.click("Terminal");
        assert_eq!(given(&mut screen), []);
    }

    #[test]
    fn a_menu_gives_it_back_when_it_closes() {
        let mut screen = screen();
        screen.click("Menú");
        assert_eq!(given(&mut screen), [], "con el menú abierto");
        screen.click("Entrada");
        assert_eq!(given(&mut screen), [None]);
        // Cerrado con Escape, también.
        screen.click("Menú");
        screen.key(egui::Key::Escape);
        assert_eq!(given(&mut screen), [None]);
        // Cerrado pulsando fuera, el teclado es de donde se pulsa.
        screen.click("Menú");
        screen.click("Terminal");
        assert_eq!(given(&mut screen), []);
    }

    #[test]
    fn who_opens_something_keeps_it() {
        // Un campo de texto se lo queda.
        let mut screen = screen();
        screen.click("Campo");
        assert_eq!(given(&mut screen), []);
        // Lo que abre una ventana, desde un botón o desde un menú, también:
        // el teclado es para ella.
        for open in [&["Ventana"][..], &["Menú", "Otra ventana"]] {
            screen.state.window = false;
            given(&mut screen);
            for entry in open {
                screen.click(entry);
            }
            assert!(screen.state.window);
            assert_eq!(given(&mut screen), [], "{open:?}");
        }
        // Con la ventana ya abierta, los demás botones lo devuelven.
        screen.click("Nada");
        assert_eq!(given(&mut screen), [None]);
    }
}
