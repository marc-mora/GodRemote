//! Barra de título integrada: la ventana se abre sin la barra del sistema y
//! la barra de herramientas de arriba hace sus veces. Lleva a la derecha
//! minimizar, maximizar (o restaurar) y cerrar, dibujados, con el cerrar en
//! rojo al pasar el ratón como en Windows; arrastrando su hueco libre se
//! mueve la ventana y con doble clic se maximiza. Los bordes y las esquinas
//! de la ventana la redimensionan.
//!
//! Cerrar pide el cierre igual que la barra del sistema
//! (`ViewportCommand::Close`), así que pasa por las mismas preguntas
//! (sesiones conectadas, ficheros sin guardar…).
//!
//! De fábrica, activada en Windows y desactivada en Linux; en macOS no se
//! ofrece (se quedan los botones del sistema). La usan la ventana principal
//! y las de las pestañas sueltas (`detach`), cada una con lo suyo (véase
//! [`TitleBar::begin_with`]); las ventanas sueltas del servidor X llevan la
//! barra del sistema.
//!
//! Con poco ancho, la barra de herramientas se compacta (menos separación y
//! relleno, y sin el nombre de la aplicación) para dejar sitio a los
//! botones de la ventana.

use egui::viewport::ResizeDirection;
use egui::{
    Color32, Context, CursorIcon, Id, LayerId, Order, Pos2, Rect, Sense, Stroke, Ui,
    ViewportCommand, pos2, vec2,
};

use super::chrome::{self, Icon};
use crate::i18n::tr;
use crate::theme::Settings;

/// Se ofrece en este sistema (en macOS se quedan los botones del sistema).
pub const AVAILABLE: bool = !cfg!(target_os = "macos");

/// La ventana principal va sin la barra de título del sistema.
pub fn wanted(settings: &Settings) -> bool {
    AVAILABLE && settings.integrated_titlebar
}

/// Ancho de cada botón de la ventana (el de Windows 10 y 11).
const BUTTON_WIDTH: f32 = 46.0;
/// Grosor de la franja de los bordes que redimensiona la ventana.
const BORDER: f32 = 5.0;
/// Largo de cada brazo de las esquinas, que redimensionan en diagonal.
const CORNER: f32 = 16.0;
/// Rojo del botón de cerrar al pasar el ratón (el de Windows 11), y algo
/// más claro al pulsarlo.
const CLOSE_HOVER: Color32 = Color32::from_rgb(0xc4, 0x2b, 0x1c);
const CLOSE_PRESSED: Color32 = Color32::from_rgb(0xc8, 0x40, 0x31);
/// Niveles de compactación de la barra de herramientas.
const LEVELS: usize = 4;

/// Lo que se recuerda entre fotogramas.
#[derive(Clone, Default)]
struct Memory {
    /// Estado de la barra del sistema que se ha pedido por última vez
    /// (`true`: sin ella). Al arrancar, el que dio `main.rs` al crear la
    /// ventana.
    applied: Option<bool>,
    /// Nivel de compactación de la barra de herramientas.
    level: usize,
    /// Ancho que ocupó la barra de herramientas con cada nivel.
    widths: [Option<f32>; LEVELS],
    /// Lo que cambia esos anchos (idioma, letra, separaciones), la última
    /// vez.
    fingerprint: Option<(u8, u32, u32, u32)>,
    /// La pulsación del botón en curso empezó en el hueco libre de la barra:
    /// si se arrastra, se pide al sistema mover la ventana.
    armed: bool,
}

fn memory_id() -> Id {
    Id::unique("godremote_titlebar")
}

/// La barra de título en este fotograma.
#[derive(Clone, Copy)]
pub(super) struct TitleBar {
    /// Sin la barra del sistema: la de herramientas hace de barra de título.
    pub active: bool,
    maximized: bool,
    fullscreen: bool,
    /// Dónde guarda lo suyo entre fotogramas (uno por ventana).
    id: Id,
}

impl TitleBar {
    /// Al principio de cada fotograma: pide al sistema quitar o poner su
    /// barra si el ajuste ha cambiado.
    pub(super) fn begin(ctx: &Context, settings: &Settings) -> Self {
        Self::begin_with(ctx, wanted(settings), memory_id())
    }

    /// Lo mismo para otra ventana (la de una pestaña suelta), dentro de su
    /// fotograma: `wanted`, sin la barra del sistema; `id`, propio de esa
    /// ventana (lo que se recuerda entre fotogramas es de cada una).
    pub(super) fn begin_with(ctx: &Context, wanted: bool, id: Id) -> Self {
        let mut memory: Memory = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
        match memory.applied {
            // La ventana ya se creó así (véase `main.rs`).
            None => memory.applied = Some(wanted),
            Some(applied) if applied != wanted => {
                ctx.send_viewport_cmd(ViewportCommand::Decorations(!wanted));
                memory.applied = Some(wanted);
            }
            Some(_) => {}
        }
        ctx.data_mut(|d| d.insert_temp(id, memory));
        let (maximized, fullscreen) = ctx.input(|i| {
            let v = i.viewport();
            (v.maximized.unwrap_or(false), v.fullscreen.unwrap_or(false))
        });
        Self {
            active: wanted && !fullscreen,
            maximized,
            fullscreen,
            id,
        }
    }

    /// Marco del panel de la barra de herramientas: sin márgenes arriba, abajo
    /// ni a la derecha cuando hace de barra de título, para que los botones
    /// de la ventana lleguen a la esquina.
    pub(super) fn frame(&self, style: &egui::Style) -> egui::Frame {
        let frame = chrome::bar_frame(style);
        if self.active {
            frame.inner_margin(egui::Margin {
                left: 8,
                right: 0,
                top: 0,
                bottom: 0,
            })
        } else {
            frame
        }
    }

    /// El contenido del panel de arriba: la barra de herramientas (que
    /// dibuja `add_toolbar`, en la fila que le da [`row`] según el [`Fit`])
    /// y, si hace de barra de título, los botones de la ventana y el
    /// arrastre.
    pub(super) fn toolbar(&self, ui: &mut Ui, add_toolbar: impl FnOnce(&mut Ui, Fit)) {
        let id = self.id;
        let mut memory: Memory = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_default();
        // El panel entero, antes de que lo que no quepa lo ensanche.
        let panel = ui.max_rect().intersect(ui.clip_rect());
        // El hueco libre de la barra mueve la ventana. Va lo primero: los
        // botones, encima, se quedan con sus clics.
        let drag = self
            .active
            .then(|| ui.interact(panel, id.with("drag"), Sense::click()));
        let pad = if self.active { 5.0 } else { 3.0 };
        // Arriba, lo mismo que queda debajo de la fila (el relleno y la
        // separación que egui deja tras ella): así la fila va centrada en la
        // franja y el texto no queda pegado al borde de la ventana (o de la
        // pantalla, maximizada).
        let top = pad + ui.spacing().item_spacing.y;
        let reserve = if self.active {
            3.0 * BUTTON_WIDTH + 8.0
        } else {
            0.0
        };
        ui.add_space(top);
        let available = (ui.available_width() - reserve).max(0.0);
        let fingerprint = fingerprint(ui);
        if memory.fingerprint != Some(fingerprint) {
            // Otra letra u otro idioma: se vuelve a medir.
            memory.fingerprint = Some(fingerprint);
            memory.widths = [None; LEVELS];
            memory.level = 0;
        }
        let level = memory.level;
        let row = ui.scope(|ui| {
            let mut clip = ui.clip_rect();
            clip.max.x = clip.max.x.min(ui.max_rect().left() + available);
            ui.shrink_clip_rect(clip);
            ui.set_max_width(available);
            compact(ui, level);
            add_toolbar(
                ui,
                Fit {
                    title: level < 2,
                    wrap: level >= 3,
                },
            );
        });
        let width = row.response.rect.width();
        if memory.widths[level].is_some_and(|before| (before - width).abs() > 1.0) {
            // Ha cambiado lo que lleva (p. ej. el número de túneles): lo
            // medido con los demás niveles ya no vale.
            memory.widths = [None; LEVELS];
        }
        memory.widths[level] = Some(width);
        let next = if memory.widths[..level].iter().all(Option::is_none) && level > 0 {
            // Sin medidas de los niveles anteriores, se prueba desde el
            // primero.
            0
        } else {
            next_level(level, &memory.widths, available)
        };
        if next != level {
            memory.level = next;
            ui.ctx().request_repaint();
        }
        ui.add_space(pad);
        if self.active {
            let bar = Rect::from_min_max(panel.min, pos2(panel.right(), ui.min_rect().bottom()));
            // Los botones, de todo el alto de la franja (centrados con la
            // fila); si la barra lleva dos filas, del alto de la primera.
            let height = if level >= 3 {
                bar.height().min(chrome::button_height(ui) + 2.0 * top)
            } else {
                bar.height()
            };
            let buttons = Rect::from_min_size(
                pos2(bar.right() - 3.0 * BUTTON_WIDTH, bar.top()),
                vec2(3.0 * BUTTON_WIDTH, height),
            );
            self.window_buttons(ui.ctx(), buttons);
            // Con un diálogo modal abierto la barra no responde (como el
            // resto de la ventana), pero la ventana se tiene que poder
            // seguir moviendo: entonces se arrastra desde una capa encima.
            let blocked = !ui.ctx().memory(|m| m.allows_interaction(ui.layer_id()));
            let drag = if blocked {
                let free = Rect::from_min_max(bar.min, pos2(buttons.left(), bar.bottom()));
                on_top(ui.ctx(), self.id, "drag_on_top", free, Sense::click())
            } else {
                drag.expect("la barra de título está activa")
            };
            self.drag(ui.ctx(), &drag, &mut memory);
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, memory));
    }

    /// Arrastrar la barra mueve la ventana; el doble clic la maximiza o la
    /// restaura.
    fn drag(&self, ctx: &Context, drag: &egui::Response, memory: &mut Memory) {
        let (pressed, down, dragging) = ctx.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.is_decidedly_dragging(),
            )
        });
        // (Tras mover la ventana el sistema puede quedarse con la suelta del
        // botón: una pulsación nueva vuelve a empezar.)
        if pressed || !down {
            memory.armed = false;
        }
        // La pulsación ha empezado en la barra (y no en uno de sus botones).
        // egui deja de verla «sobre» la barra en cuanto se convierte en
        // arrastre: por eso se recuerda.
        if drag.is_pointer_button_down_on() && !dragging {
            memory.armed = true;
        }
        if drag.double_clicked() {
            memory.armed = false;
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!self.maximized));
            ask_refocus(ctx);
        } else if memory.armed && down && dragging {
            memory.armed = false;
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            ask_refocus(ctx);
        }
    }

    /// Minimizar, maximizar o restaurar y cerrar, en `rect`. Van en una capa
    /// por encima de todo: responden también con un diálogo modal abierto,
    /// como los del sistema.
    fn window_buttons(&self, ctx: &Context, rect: Rect) {
        let buttons = [
            (Icon::Minimize, tr("Minimizar")),
            if self.maximized {
                (Icon::Restore, tr("Restaurar"))
            } else {
                (Icon::Maximize, tr("Maximizar"))
            },
            (Icon::Close, tr("Cerrar")),
        ];
        egui::Area::new(self.id.with("buttons"))
            .order(Order::Tooltip)
            .fixed_pos(rect.min)
            .constrain(false)
            .movable(false)
            .show(ctx, |ui| {
                ui.allocate_exact_size(rect.size(), Sense::hover());
                for (n, (icon, hover)) in buttons.into_iter().enumerate() {
                    let rect = Rect::from_min_size(
                        pos2(rect.left() + n as f32 * BUTTON_WIDTH, rect.top()),
                        vec2(BUTTON_WIDTH, rect.height()),
                    );
                    let response = ui
                        .interact(rect, self.id.with(("button", n)), Sense::click())
                        .on_hover_text(hover);
                    let pressed = response.is_pointer_button_down_on();
                    let lit = response.hovered() || pressed;
                    let visuals = ui.style().interact(&response);
                    let mut color = ui.visuals().text_color();
                    if icon == Icon::Close && lit {
                        let fill = if pressed { CLOSE_PRESSED } else { CLOSE_HOVER };
                        ui.painter().rect_filled(rect, 0.0, fill);
                        color = Color32::WHITE;
                    } else if lit {
                        let fill = if pressed {
                            ui.visuals().widgets.active.weak_bg_fill
                        } else {
                            visuals.weak_bg_fill
                        };
                        ui.painter().rect_filled(rect, 0.0, fill);
                        color = visuals.fg_stroke.color;
                    }
                    chrome::paint_icon(ui.painter(), rect, icon, color);
                    if response.clicked() {
                        if icon != Icon::Close {
                            ask_refocus(ui.ctx());
                        }
                        ui.ctx().send_viewport_cmd(match icon {
                            Icon::Minimize => ViewportCommand::Minimized(true),
                            Icon::Close => ViewportCommand::Close,
                            _ => ViewportCommand::Maximized(!self.maximized),
                        });
                    }
                }
            });
    }

    /// Se ha minimizado, maximizado, restaurado o movido la ventana con la
    /// barra integrada: la pulsación le ha quitado el teclado al terminal, y
    /// tiene que volver (véase [`take_refocus`]).
    pub(super) fn take_refocus(ctx: &Context) -> bool {
        ctx.data_mut(|d| d.remove_temp::<bool>(refocus_id()))
            .unwrap_or(false)
    }

    /// Al final del fotograma: los bordes que redimensionan la ventana y,
    /// fuera de Windows (que pone su sombra y su borde), una línea que la
    /// separa de lo que haya detrás.
    pub(super) fn finish(&self, ctx: &Context) {
        if !self.active || self.maximized || self.fullscreen {
            return;
        }
        let window = ctx.viewport_rect();
        if !cfg!(windows) {
            let color = ctx
                .global_style()
                .visuals
                .widgets
                .noninteractive
                .bg_stroke
                .color;
            ctx.layer_painter(LayerId::new(Order::Tooltip, self.id.with("border")))
                .rect_stroke(
                    window,
                    0.0,
                    Stroke::new(1.0, color),
                    egui::StrokeKind::Inside,
                );
        }
        let strips = [
            Rect::from_min_max(window.min, pos2(window.max.x, window.min.y + BORDER)),
            Rect::from_min_max(pos2(window.min.x, window.max.y - BORDER), window.max),
            Rect::from_min_max(window.min, pos2(window.min.x + BORDER, window.max.y)),
            Rect::from_min_max(pos2(window.max.x - BORDER, window.min.y), window.max),
        ];
        for (n, strip) in strips.into_iter().enumerate() {
            let edge = on_top(ctx, self.id, ("edge", n), strip, Sense::click_and_drag());
            let Some(pos) = edge.hover_pos() else {
                continue;
            };
            let Some(direction) = resize_direction(window, pos, BORDER, CORNER) else {
                continue;
            };
            ctx.set_cursor_icon(cursor(direction));
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
            }
        }
    }
}

/// Una zona sensible en `rect` en una capa por encima de todo (también de
/// los diálogos modales).
fn on_top(
    ctx: &Context,
    id: Id,
    salt: impl std::hash::Hash + std::fmt::Debug,
    rect: Rect,
    sense: Sense,
) -> egui::Response {
    egui::Area::new(id.with(salt))
        .order(Order::Tooltip)
        .fixed_pos(rect.min)
        .constrain(false)
        .movable(false)
        .show(ctx, |ui| ui.allocate_exact_size(rect.size(), sense).1)
        .inner
}

/// Cómo tiene que dibujarse la barra de herramientas para caber.
#[derive(Clone, Copy)]
pub(super) struct Fit {
    /// Con el nombre de la aplicación.
    pub title: bool,
    /// En varias filas: ni compactada cabe en una.
    pub wrap: bool,
}

/// La fila de la barra de herramientas: una sola, o varias si así lo pide
/// `fit`.
pub(super) fn row<R>(
    ui: &mut Ui,
    fit: Fit,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    if fit.wrap {
        ui.horizontal_wrapped(add_contents)
    } else {
        ui.horizontal(add_contents)
    }
}

/// Lo que hace cambiar el ancho de la barra de herramientas sin cambiar el
/// de la ventana: el idioma, la letra y las separaciones del tema.
fn fingerprint(ui: &Ui) -> (u8, u32, u32, u32) {
    let spacing = ui.spacing();
    (
        crate::i18n::current() as u8,
        ui.text_style_height(&egui::TextStyle::Button).to_bits(),
        spacing.item_spacing.x.to_bits(),
        spacing.button_padding.x.to_bits(),
    )
}

/// Compacta la barra de herramientas: con el nivel 1, menos separación
/// entre botones y menos relleno; con el 2, además, sin el nombre de la
/// aplicación, y con el 3, en varias filas (eso lo hace quien la dibuja,
/// según el [`Fit`]).
fn compact(ui: &mut Ui, level: usize) {
    if level == 0 {
        return;
    }
    let spacing = ui.spacing_mut();
    spacing.item_spacing.x = (spacing.item_spacing.x * 0.5).max(2.0);
    spacing.button_padding.x = (spacing.button_padding.x * 0.6).max(3.0);
}

/// El nivel de compactación del fotograma siguiente: uno más si con el
/// actual no cabe en `available`, uno menos si con el anterior cabía.
/// `widths[n]` es lo que ocupó la barra con el nivel `n` (si se ha medido).
pub(super) fn next_level(level: usize, widths: &[Option<f32>; LEVELS], available: f32) -> usize {
    let fits = |n: usize| widths[n].is_some_and(|w| w <= available + 0.5);
    if widths[level].is_some() && !fits(level) && level + 1 < LEVELS {
        level + 1
    } else if level > 0 && fits(level - 1) {
        level - 1
    } else {
        level
    }
}

/// Hacia dónde redimensiona la ventana el puntero en `pos`: una franja de
/// `border` puntos junto a cada borde, y en diagonal en los `corner` puntos
/// de cada esquina.
pub(super) fn resize_direction(
    window: Rect,
    pos: Pos2,
    border: f32,
    corner: f32,
) -> Option<ResizeDirection> {
    if !window.contains(pos) {
        return None;
    }
    let (left, right) = (pos.x - window.left(), window.right() - pos.x);
    let (top, bottom) = (pos.y - window.top(), window.bottom() - pos.y);
    let edge = |d: f32| d < border;
    let arm = |d: f32| d < corner;
    let direction = if (edge(top) && arm(left)) || (edge(left) && arm(top)) {
        ResizeDirection::NorthWest
    } else if (edge(top) && arm(right)) || (edge(right) && arm(top)) {
        ResizeDirection::NorthEast
    } else if (edge(bottom) && arm(left)) || (edge(left) && arm(bottom)) {
        ResizeDirection::SouthWest
    } else if (edge(bottom) && arm(right)) || (edge(right) && arm(bottom)) {
        ResizeDirection::SouthEast
    } else if edge(top) {
        ResizeDirection::North
    } else if edge(bottom) {
        ResizeDirection::South
    } else if edge(left) {
        ResizeDirection::West
    } else if edge(right) {
        ResizeDirection::East
    } else {
        return None;
    };
    Some(direction)
}

/// El puntero que corresponde a cada dirección.
fn cursor(direction: ResizeDirection) -> CursorIcon {
    match direction {
        ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
        ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
    }
}

/// El ajuste, en la ventana de ajustes (no en macOS).
pub(super) fn settings_ui(ui: &mut Ui, settings: &mut Settings) {
    if !AVAILABLE {
        return;
    }
    ui.checkbox(
        &mut settings.integrated_titlebar,
        tr("Barra de título integrada"),
    )
    .on_hover_text(tr(
        "Sin la barra de título del sistema: minimizar, maximizar y cerrar van en la barra \
         de arriba de GodRemote, que también sirve para mover la ventana (con doble clic, \
         la maximiza). Los bordes y las esquinas la redimensionan.",
    ));
}

/// Dónde se anota que el teclado tiene que volver al terminal.
fn refocus_id() -> egui::Id {
    egui::Id::NULL.with("barra_titulo_devolver_teclado")
}

fn ask_refocus(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(refocus_id(), true));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_and_corners_resize_the_right_way() {
        let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let at = |x: f32, y: f32| resize_direction(window, pos2(x, y), BORDER, CORNER);
        // Los cuatro bordes.
        assert_eq!(at(400.0, 1.0), Some(ResizeDirection::North));
        assert_eq!(at(400.0, 598.0), Some(ResizeDirection::South));
        assert_eq!(at(1.0, 300.0), Some(ResizeDirection::West));
        assert_eq!(at(799.0, 300.0), Some(ResizeDirection::East));
        // Las esquinas, también a lo largo de cada brazo.
        assert_eq!(at(0.0, 0.0), Some(ResizeDirection::NorthWest));
        assert_eq!(at(10.0, 2.0), Some(ResizeDirection::NorthWest));
        assert_eq!(at(2.0, 10.0), Some(ResizeDirection::NorthWest));
        assert_eq!(at(790.0, 2.0), Some(ResizeDirection::NorthEast));
        assert_eq!(at(797.0, 12.0), Some(ResizeDirection::NorthEast));
        assert_eq!(at(3.0, 590.0), Some(ResizeDirection::SouthWest));
        assert_eq!(at(799.5, 599.5), Some(ResizeDirection::SouthEast));
        assert_eq!(at(785.0, 597.0), Some(ResizeDirection::SouthEast));
        // Pasado el brazo, el borde a secas.
        assert_eq!(at(20.0, 2.0), Some(ResizeDirection::North));
        assert_eq!(at(2.0, 20.0), Some(ResizeDirection::West));
        // Dentro, y fuera de la ventana, nada.
        assert_eq!(at(400.0, 300.0), None);
        assert_eq!(at(10.0, 10.0), None);
        assert_eq!(at(-1.0, 300.0), None);
        assert_eq!(at(400.0, 601.0), None);
    }

    #[test]
    fn toolbar_compacts_only_as_much_as_needed() {
        let w = |widths: &[f32]| {
            let mut all = [None; LEVELS];
            for (slot, width) in all.iter_mut().zip(widths) {
                *slot = Some(*width);
            }
            all
        };
        // Sin medir aún, nada cambia.
        assert_eq!(next_level(0, &[None; LEVELS], 500.0), 0);
        // Cabe: se queda.
        assert_eq!(next_level(0, &w(&[480.0]), 500.0), 0);
        // No cabe: un nivel más, y otro si sigue sin caber.
        assert_eq!(next_level(0, &w(&[600.0]), 500.0), 1);
        assert_eq!(next_level(1, &w(&[600.0, 520.0]), 500.0), 2);
        assert_eq!(next_level(2, &w(&[600.0, 520.0, 510.0]), 500.0), 3);
        // En varias filas siempre cabe: se queda en el último.
        assert_eq!(next_level(3, &w(&[600.0, 520.0, 510.0, 490.0]), 500.0), 3);
        // Con más sitio, vuelve al nivel anterior si con él cabía…
        assert_eq!(next_level(3, &w(&[600.0, 520.0, 510.0, 490.0]), 515.0), 2);
        assert_eq!(next_level(2, &w(&[600.0, 520.0, 510.0]), 530.0), 1);
        // …pero no si tampoco cabría (no oscila).
        assert_eq!(next_level(1, &w(&[600.0, 520.0]), 530.0), 1);
    }

    #[test]
    fn the_setting_is_offered_where_it_makes_sense() {
        let mut settings = Settings::default();
        // De fábrica, solo en Windows.
        assert_eq!(wanted(&settings), cfg!(windows));
        settings.integrated_titlebar = true;
        assert_eq!(wanted(&settings), !cfg!(target_os = "macos"));
    }
}
