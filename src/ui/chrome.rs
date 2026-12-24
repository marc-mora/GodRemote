//! Botones con icono dibujado de la «carcasa» de la ventana: las flechas y
//! la lista de la barra de pestañas, y minimizar, maximizar, restaurar y
//! cerrar de la barra de título integrada. Los iconos se dibujan con
//! trazos: esos signos no están en todas las fuentes (en las de egui faltan
//! ▾ ▼ ↑ ↓ →, por ejemplo). Y lo que comparten las barras, las ventanas y las
//! cabeceras: su marco, su color y su sitio.

use egui::{
    Color32, CornerRadius, Id, Painter, Rect, Response, Sense, Shape, Stroke, Ui, pos2, vec2,
};

/// Los iconos que se saben dibujar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Icon {
    /// ‹ (desplazar a la izquierda).
    ChevronLeft,
    /// › (desplazar a la derecha).
    ChevronRight,
    /// Una lista: tres renglones con su punto.
    List,
    /// Una «v»: el botón abre un menú.
    ChevronDown,
    Minimize,
    Maximize,
    /// Dos ventanas superpuestas: volver al tamaño anterior.
    Restore,
    Close,
}

/// Dibuja `icon` centrado en `rect` con trazos de `color`. Las líneas
/// horizontales y verticales caen en el centro de los píxeles, para que
/// salgan nítidas con cualquier escala.
pub(super) fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let px = |v: f32| painter.round_to_pixel_center(v);
    let c = pos2(px(rect.center().x), px(rect.center().y));
    let thin = Stroke::new(1.0, color);
    match icon {
        Icon::ChevronLeft | Icon::ChevronRight | Icon::ChevronDown => {
            let (a, tip, b) = match icon {
                Icon::ChevronLeft => (vec2(2.0, -4.0), vec2(-2.0, 0.0), vec2(2.0, 4.0)),
                Icon::ChevronRight => (vec2(-2.0, -4.0), vec2(2.0, 0.0), vec2(-2.0, 4.0)),
                _ => (vec2(-4.0, -2.0), vec2(0.0, 2.0), vec2(4.0, -2.0)),
            };
            painter.add(Shape::line(
                vec![c + a, c + tip, c + b],
                Stroke::new(1.5, color),
            ));
        }
        Icon::List => {
            for dy in [-4.0, 0.0, 4.0] {
                let y = c.y + dy;
                painter.circle_filled(pos2(c.x - 5.0, y), 1.2, color);
                painter.hline((c.x - 2.0)..=(c.x + 6.0), y, thin);
            }
        }
        Icon::Minimize => {
            painter.hline((c.x - 5.0)..=(c.x + 5.0), c.y, thin);
        }
        Icon::Maximize => {
            painter.rect_stroke(
                Rect::from_min_max(c - vec2(5.0, 5.0), c + vec2(5.0, 5.0)),
                CornerRadius::ZERO,
                thin,
                egui::StrokeKind::Middle,
            );
        }
        Icon::Restore => {
            // La de delante, abajo a la izquierda; de la de detrás solo
            // asoman los bordes de arriba y de la derecha.
            let front = Rect::from_min_max(c + vec2(-5.0, -3.0), c + vec2(3.0, 5.0));
            painter.rect_stroke(front, CornerRadius::ZERO, thin, egui::StrokeKind::Middle);
            painter.add(Shape::line(
                vec![
                    c + vec2(-3.0, -3.0),
                    c + vec2(-3.0, -5.0),
                    c + vec2(5.0, -5.0),
                    c + vec2(5.0, 3.0),
                    c + vec2(3.0, 3.0),
                ],
                thin,
            ));
        }
        Icon::Close => {
            // Más pequeña en los botones pequeños (el de cerrar pestaña).
            let d = (rect.height() * 0.2).clamp(3.0, 5.0);
            painter.line_segment([c + vec2(-d, -d), c + vec2(d, d)], thin);
            painter.line_segment([c + vec2(-d, d), c + vec2(d, -d)], thin);
        }
    }
}

/// Botón plano con un icono: sin fondo hasta que se pasa el ratón por
/// encima. Desactivado, el icono sale apagado y no responde.
pub(super) fn icon_button(ui: &mut Ui, icon: Icon, size: egui::Vec2, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let color = if enabled {
            let visuals = ui.style().interact(&response);
            if response.hovered() || response.has_focus() || response.is_pointer_button_down_on() {
                ui.painter()
                    .rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
            }
            visuals.fg_stroke.color
        } else {
            ui.visuals().weak_text_color().gamma_multiply(0.6)
        };
        paint_icon(ui.painter(), rect, icon, color);
    }
    response
}

/// Alto de un botón con texto del tema activo (para que los botones con
/// icono vayan a juego con los demás).
pub(super) fn button_height(ui: &Ui) -> f32 {
    let text = ui.text_style_height(&egui::TextStyle::Button);
    (text + 2.0 * ui.spacing().button_padding.y).max(ui.spacing().interact_size.y)
}

/// Botón pequeño y plano para cerrar (una pestaña, por ejemplo): solo la
/// cruz, apagada hasta que se pasa el ratón por encima.
pub(super) fn close_button(ui: &mut Ui) -> Response {
    let side = (ui.text_style_height(&egui::TextStyle::Body) + 2.0).max(14.0);
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        let lit =
            response.hovered() || response.has_focus() || response.is_pointer_button_down_on();
        let color = if lit {
            ui.painter()
                .rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
            visuals.fg_stroke.color
        } else {
            ui.visuals().weak_text_color()
        };
        paint_icon(ui.painter(), rect, Icon::Close, color);
    }
    response
}

/// Radio de las esquinas de los botones del tema activo.
fn button_radius(ui: &Ui) -> u8 {
    ui.visuals().widgets.inactive.corner_radius.nw
}

/// La parte principal de un botón dividido (texto + flecha con menú): sin
/// redondear por la derecha, donde se le pega la flecha ([`split_arrow`]).
pub(super) fn split_main<'a>(ui: &Ui, text: impl Into<egui::WidgetText>) -> egui::Button<'a> {
    let r = button_radius(ui);
    egui::Button::new(text).corner_radius(CornerRadius {
        nw: r,
        sw: r,
        ne: 0,
        se: 0,
    })
}

/// La flecha de un botón dividido, pegada al botón anterior (hecho con
/// [`split_main`]): abre el menú que dibuja `add_contents`.
pub(super) fn split_arrow<R>(
    ui: &mut Ui,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> (Response, Option<egui::InnerResponse<R>>) {
    ui.scope(|ui| {
        // Pegada al anterior, con una raya de separación entre los dos.
        let gap = ui.spacing().item_spacing.x;
        ui.add_space(1.0 - gap);
        let r = button_radius(ui);
        let button = egui::Button::new("")
            .min_size(vec2(18.0, button_height(ui)))
            .corner_radius(CornerRadius {
                nw: 0,
                sw: 0,
                ne: r,
                se: r,
            });
        let (response, inner) =
            egui::containers::menu::MenuButton::from_button(button).ui(ui, add_contents);
        let color = ui.style().interact(&response).fg_stroke.color;
        paint_icon(ui.painter(), response.rect, Icon::ChevronDown, color);
        (response, inner)
    })
    .inner
}

/// Marco de las ventanas más usadas (ajustes, ficha de un equipo…): el del
/// tema, con un margen interior de al menos 10 puntos para que el contenido
/// no vaya pegado al borde.
pub(super) fn window_frame(ctx: &egui::Context) -> egui::Frame {
    let style = ctx.global_style();
    let margin = style.spacing.window_margin;
    let at_least = |m: i8| m.max(10);
    egui::Frame::window(&style).inner_margin(egui::Margin {
        left: at_least(margin.left),
        right: at_least(margin.right),
        top: at_least(margin.top),
        bottom: at_least(margin.bottom),
    })
}

/// Marco de las barras de arriba y de abajo: un punto más claras (en los
/// temas oscuros, también) que el fondo de los paneles, con el color de las
/// ventanas.
pub(super) fn bar_frame(style: &egui::Style) -> egui::Frame {
    egui::Frame::side_top_panel(style).fill(style.visuals.window_fill)
}

/// El nombre de una cabecera, tal como quedó en el último fotograma.
#[derive(Clone, Copy)]
struct HeaderName {
    /// Cuándo se pintó: si ya no se pinta, lo que ocupaba no cuenta.
    pass: u64,
    width: f32,
    /// Dónde acaba la cabecera.
    end: f32,
    /// Lo que podía ocupar, y lo que podrá en el siguiente; `None`: lo que
    /// quiera.
    had: Option<f32>,
    room: Option<f32>,
}

/// A lo que se queda, como mucho, el nombre de una cabecera: lo justo para
/// reconocerlo.
const LEAST_NAME: f32 = 60.0;

/// El nombre de un equipo en la cabecera `id`, que tiene botones a los dos
/// lados. Si en la fila no cabe todo, cede él su sitio: si no, los botones de
/// la izquierda quedan debajo de los de la derecha. Lo pinta `add`, que lo
/// corta si no le cabe, y lo que le cabe lo dice [`two_sides`].
pub(super) fn header_name(ui: &mut Ui, id: Id, add: impl FnOnce(&mut Ui) -> Response) -> Response {
    let had = ui
        .data(|d| d.get_temp::<HeaderName>(id))
        .and_then(|name| name.room);
    let end = ui.max_rect().right();
    let name = ui.scope(|ui| {
        if let Some(room) = had {
            ui.set_max_width(room.max(LEAST_NAME));
        }
        add(ui)
    });
    let painted = HeaderName {
        pass: ui.ctx().cumulative_pass_nr(),
        width: name.inner.rect.width(),
        end,
        had,
        // (Si esta vez no hay botones a la derecha, no hay nada que ceder.)
        room: None,
    };
    ui.data_mut(|d| d.insert_temp(id, painted));
    name.inner
}

/// Apunta, para el fotograma siguiente, lo que deja al nombre de
/// [`header_name`] lo que hay a la derecha, que ocupa `right`. `start`: dónde
/// acabó lo de la izquierda.
fn leave_room(ui: &Ui, id: Id, start: f32, right: f32) {
    let Some(name) = painted_name(ui, id) else {
        return;
    };
    let room = name.width + name.end - start - right;
    if name.had.is_none_or(|had| (room - had).abs() > 0.5) {
        ui.ctx().request_repaint();
    }
    let room = Some(room);
    ui.data_mut(|d| d.insert_temp(id, HeaderName { room, ..name }));
}

/// El nombre de la cabecera `id`, si se ha pintado en este fotograma.
fn painted_name(ui: &Ui, id: Id) -> Option<HeaderName> {
    let pass = ui.ctx().cumulative_pass_nr();
    ui.data(|d| d.get_temp::<HeaderName>(id))
        .filter(|name| name.pass == pass)
}

/// Una fila con algo a la izquierda y algo a la derecha, las dos cosas con el
/// mismo estado `state`. Si no caben juntas, lo de la derecha baja a otra
/// fila: si no, se pintaría encima de lo de la izquierda. Lo que ocupan
/// depende del tema y del idioma, así que se mira lo que ocuparon en el
/// fotograma anterior, que se guarda con `id`.
///
/// Si a la izquierda está el nombre de un equipo ([`header_name`], con ese
/// mismo `id`), primero cede él su sitio, hasta quedarse en lo justo.
pub(super) fn two_sides<S: ?Sized>(
    ui: &mut Ui,
    id: Id,
    state: &mut S,
    left: impl FnOnce(&mut Ui, &mut S),
    right: impl FnOnce(&mut Ui, &mut S),
) {
    let available = ui.available_width();
    let before = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let gap = ui.spacing().item_spacing.x;
    let fits = |width: f32| width <= available;
    // Pinta lo de la izquierda y dice cuánto ocupa, con el nombre en lo
    // justo, y dónde acaba.
    let left = |ui: &mut Ui, state: &mut S| {
        left(ui, state);
        let name = painted_name(ui, id).map_or(0.0, |name| name.width);
        let spare = (name - LEAST_NAME).max(0.0);
        (ui.min_rect().width() - spare, ui.next_widget_position().x)
    };
    // Pinta lo de la derecha y dice cuánto ocupa.
    let right = |ui: &mut Ui, state: &mut S| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            right(ui, state);
            ui.min_rect().width()
        })
        .inner
    };
    let width = if fits(before) {
        ui.horizontal(|ui| {
            let (width, start) = left(ui, state);
            let other = right(ui, state);
            leave_room(ui, id, start, other);
            width + gap + other
        })
        .inner
    } else {
        let row = ui.horizontal(|ui| {
            let (width, start) = left(ui, state);
            leave_room(ui, id, start, 0.0);
            width
        });
        row.inner + gap + ui.horizontal(|ui| right(ui, state)).inner
    };
    if (width - before).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, width));
        if fits(width) != fits(before) {
            ui.ctx().request_repaint();
        }
    }
}

/// Una fila de botones y, detrás, un campo (`field`, de derecha a izquierda)
/// que se queda con lo que dejen. Si le dejan menos de `least`, va debajo, en su
/// propia fila: si no, se quedaría en nada o encima de los botones.
pub(super) fn buttons_and_field<S: ?Sized>(
    ui: &mut Ui,
    id: Id,
    least: f32,
    state: &mut S,
    buttons: impl FnOnce(&mut Ui, &mut S),
    field: impl FnOnce(&mut Ui, &mut S),
) {
    let available = ui.available_width();
    // Lo que ocuparon los botones en el fotograma anterior.
    let before = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let fits = |width: f32| width + least <= available;
    let field = |ui: &mut Ui, state: &mut S| {
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        ui.with_layout(layout, |ui| field(ui, state));
    };
    let width = ui
        .horizontal(|ui| {
            buttons(ui, state);
            let width = ui.min_rect().width();
            if fits(before) {
                field(ui, state);
                return (width, None);
            }
            (width, Some(field))
        })
        .inner;
    let (width, below) = width;
    if let Some(field) = below {
        ui.horizontal(|ui| field(ui, state));
    }
    if (width - before).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, width));
        if fits(width) != fits(before) {
            ui.ctx().request_repaint();
        }
    }
}

/// Luminancia relativa de un color (WCAG 2).
fn luminance(color: Color32) -> f32 {
    let channel = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
}

/// Contraste entre dos colores (WCAG 2): de 1 a 21.
pub(crate) fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// `color` (el de una carpeta o un equipo, que elige el usuario) tal como
/// se pinta en una marca sobre `background`: si no llega a 3:1 (el
/// amarillo sobre un tema claro, por ejemplo) se oscurece, o se aclara
/// sobre un fondo oscuro, lo justo para que se vea.
pub(super) fn visible_on(color: Color32, background: Color32) -> Color32 {
    let target = if luminance(background) > 0.18 {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    let mut adjusted = color;
    for step in 1..=10 {
        if contrast(adjusted, background) >= 3.0 {
            break;
        }
        adjusted = color.lerp_to_gamma(target, step as f32 * 0.08);
    }
    adjusted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_follows_wcag() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        assert!((contrast(Color32::WHITE, Color32::WHITE) - 1.0).abs() < 0.001);
        // #767676 sobre blanco: el gris más claro que llega a 4,5:1.
        let gray = Color32::from_gray(0x76);
        assert!((contrast(gray, Color32::WHITE) - 4.54).abs() < 0.01);
    }

    #[test]
    fn marks_stay_visible_on_any_background() {
        let light = Color32::from_rgb(0xec, 0xee, 0xf2);
        let dark = Color32::from_rgb(0x1b, 0x1b, 0x1b);
        let yellow = Color32::from_rgb(0xd9, 0xb9, 0x3c);
        let blue = Color32::from_rgb(0x1f, 0x4f, 0x9f);
        // El amarillo sobre claro se oscurece hasta verse…
        let on_light = visible_on(yellow, light);
        assert!(contrast(on_light, light) >= 3.0);
        assert!(on_light.r() < yellow.r());
        // …y sobre oscuro ya se ve: se queda como está.
        assert_eq!(visible_on(yellow, dark), yellow);
        // Un azul oscuro sobre oscuro se aclara.
        assert!(contrast(visible_on(blue, dark), dark) >= 3.0);
        assert_eq!(visible_on(blue, light), blue);
    }

    /// Lo de un lado de una fila no se pinta encima de lo del otro: si no
    /// caben, son dos filas, y con sitio vuelven a ser una.
    #[test]
    fn the_two_sides_of_a_row_never_overlap() {
        use crate::ui::host_combo::tests::Screen;

        // (El estado: si ha salido algo más a la derecha.)
        let row = |width: f32| {
            Screen::sized(vec2(width, 200.0), false, |more, ui| {
                two_sides(
                    ui,
                    Id::unique("row"),
                    more,
                    |ui, _| {
                        ui.label("Lín. 12, col. 4");
                        ui.label("UTF-8");
                    },
                    |ui, more| {
                        let _ = ui.button("Último");
                        if *more {
                            let _ = ui.button("Otro botón que ocupa lo suyo");
                        }
                    },
                );
            })
        };
        let same_row = |screen: &Screen<bool>| {
            let (left, right) = (screen.rect_of("UTF-8"), screen.rect_of("Último"));
            let apart = left.bottom() <= right.top();
            assert!(apart || left.right() < right.left(), "{left} {right}");
            !apart
        };
        assert!(same_row(&row(600.0)));
        assert!(!same_row(&row(150.0)));
        let mut screen = row(300.0);
        assert!(same_row(&screen));
        screen.state = true;
        screen.settle();
        assert!(!same_row(&screen));
        screen.state = false;
        screen.settle();
        assert!(same_row(&screen));
    }

    /// Con el nombre de un equipo a la izquierda, primero se corta él; cuando
    /// ya está en lo justo, lo de la derecha baja a otra fila, y ahí vuelve a
    /// verse todo lo que quepa.
    #[test]
    fn the_name_gives_way_before_the_buttons_go_to_another_row() {
        use crate::ui::host_combo::tests::Screen;

        const NAME: &str = "administrador@servidor-de-la-tienda.example.org:2222";
        // (El estado: si ha salido otro botón a la izquierda.)
        let header = |width: f32| {
            Screen::sized(vec2(width, 200.0), false, |more, ui| {
                let id = Id::unique("header");
                two_sides(
                    ui,
                    id,
                    more,
                    |ui, more| {
                        ui.label("Conectado");
                        header_name(ui, id, |ui| ui.add(egui::Label::new(NAME).truncate()));
                        let _ = ui.button("Izquierda");
                        if *more {
                            let _ = ui.button("Otro más");
                        }
                    },
                    |ui, _| {
                        let _ = ui.button("Último");
                        let _ = ui.button("Derecha");
                    },
                );
            })
        };
        let whole = header(1000.0).rect_of(NAME).width();
        let mut rows = vec![];
        for width in (300..=1000).rev().step_by(20) {
            for more in [false, true] {
                let mut screen = header(width as f32);
                screen.state = more;
                screen.settle();
                let last = screen.rect_of(if more { "Otro más" } else { "Izquierda" });
                let (name, right) = (screen.rect_of(NAME), screen.rect_of("Derecha"));
                let apart = last.bottom() <= right.top();
                assert!(
                    apart || last.right() < right.left(),
                    "{width}: {last} {right}"
                );
                assert!(last.right() <= width as f32, "{width}: {last}");
                // Solo baja de fila si el nombre ya no podía ceder más.
                let used = last.right() - name.width() + LEAST_NAME + right.width();
                assert!(!apart || used > width as f32 - 100.0, "{width}: {used}");
                if !more {
                    rows.push(apart);
                }
                assert!(name.width() <= whole + 1.0);
            }
        }
        // De una fila a dos, una sola vez al estrechar.
        assert!(!rows[0] && rows.is_sorted(), "{rows:?}");
        // Y vuelve a la de antes en cuanto cabe.
        let mut screen = header(320.0);
        let one = |screen: &Screen<bool>| {
            screen.rect_of("Izquierda").bottom() > screen.rect_of("Derecha").top()
        };
        let before = one(&screen);
        screen.state = true;
        screen.settle();
        screen.state = false;
        screen.settle();
        assert_eq!(one(&screen), before);
    }

    /// Si en una cabecera no cabe todo, se corta el nombre: los botones de un
    /// lado no se meten debajo de los del otro.
    #[test]
    fn a_long_name_gives_way_to_the_buttons_of_a_header() {
        use crate::ui::host_combo::tests::Screen;

        const NAME: &str = "administrador@servidor-de-la-tienda.example.org:2222";
        // (Si ha salido otro botón a la izquierda, y si los hay a la derecha.)
        let header = |width: f32| {
            Screen::sized(vec2(width, 200.0), (false, true), |state, ui| {
                let id = Id::unique("header");
                two_sides(
                    ui,
                    id,
                    state,
                    |ui, (more, _)| {
                        ui.label("Conectado");
                        header_name(ui, id, |ui| ui.add(egui::Label::new(NAME).truncate()));
                        let _ = ui.button("Izquierda");
                        if *more {
                            let _ = ui.button("Otro más");
                        }
                    },
                    |ui, (_, right)| {
                        if *right {
                            let _ = ui.button("Último");
                            let _ = ui.button("Derecha");
                        }
                    },
                );
            })
        };
        let gap = |screen: &Screen<(bool, bool)>, last: &str| {
            screen.rect_of("Derecha").left() - screen.rect_of(last).right()
        };
        // Con sitio, entero y cada grupo en su lado.
        let screen = header(1000.0);
        let whole = screen.rect_of(NAME).width();
        assert!(gap(&screen, "Izquierda") > 300.0);
        // Sin él, cortado lo justo para que quepan todos, también cuando
        // aparece otro botón o no cabrían ni los de la izquierda.
        for width in [540.0, 460.0, 380.0] {
            let mut screen = header(width);
            assert!(screen.rect_of(NAME).width() < whole, "{width}");
            let apart = gap(&screen, "Izquierda");
            assert!((8.0..40.0).contains(&apart), "{width}: {apart}");
            if width > 400.0 {
                screen.state.0 = true;
                screen.settle();
                let apart = gap(&screen, "Otro más");
                assert!((8.0..40.0).contains(&apart), "{width}: {apart}");
            }
        }
        // Sin los de la derecha ya no tiene que ceder nada.
        let mut screen = header(540.0);
        screen.state.1 = false;
        screen.settle();
        assert_eq!(screen.rect_of(NAME).width(), whole);
        // Y si no cabe ni así, algo del nombre queda.
        assert!(header(200.0).rect_of(NAME).width() > 40.0);
    }

    /// El campo que va detrás de unos botones se queda con lo que dejen, y si
    /// es poco baja a su propia fila.
    #[test]
    fn a_field_goes_below_the_buttons_when_it_does_not_fit() {
        use crate::ui::host_combo::tests::Screen;

        const LEAST: f32 = 150.0;
        let bar = |width: f32| {
            Screen::sized(vec2(width, 200.0), String::from("/srv"), |text, ui| {
                buttons_and_field(
                    ui,
                    Id::unique("bar"),
                    LEAST,
                    text,
                    |ui, _| {
                        let _ = ui.button("Primero");
                        let _ = ui.button("Segundo");
                    },
                    |ui, text| {
                        let _ = ui.button("Marcadores");
                        let left = ui.available_width();
                        ui.add(egui::TextEdit::singleline(text).desired_width(left));
                    },
                );
            })
        };
        let mut rows = vec![];
        for width in (200..=600).rev().step_by(20) {
            let screen = bar(width as f32);
            let [last, path, marks] =
                ["Segundo", "/srv", "Marcadores"].map(|text| screen.rect_of(text));
            let below = path.top() >= last.bottom();
            assert!(below || path.left() > last.right(), "{width}");
            assert!(path.right() < marks.left() && marks.right() <= width as f32);
            let left = width as f32 - last.right();
            assert_eq!(below, left < LEAST + 10.0, "{width}: {left}");
            rows.push(below);
        }
        assert!(!rows[0] && rows[rows.len() - 1] && rows.is_sorted());
    }
}
