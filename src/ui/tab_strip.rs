//! La fila de pestañas cuando hay muchas: se desplaza con la rueda del
//! ratón (sin barra de desplazamiento que tape nada) y con dos flechas que
//! solo salen cuando no caben, deja siempre a la vista la pestaña activa y
//! tiene un botón con la lista de todas para saltar a una.
//!
//! Lo que hay dentro de cada pestaña (título, estado, menú, cerrar…) lo
//! dibuja quien llama; aquí solo se maneja el desplazamiento. La lista
//! incluye también las pestañas sueltas, que van en su propia ventana
//! (`detach`): salen marcadas y al elegirlas se trae su ventana al frente.
//!
//! También, lo que hace la entrada «📂 Abrir SFTP» del menú de una pestaña
//! de terminal SSH.

use std::time::Duration;

use egui::{Align, Color32, Id, Layout, Rect, Ui, vec2};

use super::chrome::{self, Icon};
use super::{App, Tab, TabKind};
use crate::i18n::tr;
use crate::trf;

/// La pestaña es un terminal de un equipo SSH: su menú ofrece abrir SFTP.
/// (Los equipos FTP se abren ya en el explorador, nunca en un terminal; los
/// de telnet, serie, los terminales locales y los escritorios remotos no
/// tienen explorador.)
pub(super) fn offers_sftp(tab: &Tab) -> bool {
    matches!(tab.kind, TabKind::Terminal(_))
        && tab.session.as_ref().is_some_and(|s| s.protocol.is_ssh())
}

/// La pestaña es un terminal de un equipo SSH: su menú ofrece también abrir
/// el navegador tunelizado (véase `crate::browser`).
pub(super) fn offers_browser(tab: &Tab) -> bool {
    offers_sftp(tab)
}

impl App {
    /// «📂 Abrir SFTP» en el menú de la pestaña `index`: lo mismo que el
    /// botón SFTP del terminal, sobre su misma conexión si sigue viva (y, si
    /// no, con una nueva).
    pub(super) fn open_sftp_from_tab(&mut self, index: usize) {
        let Some(tab) = self.tabs.get(index).filter(|tab| offers_sftp(tab)) else {
            return;
        };
        let TabKind::Terminal(term) = &tab.kind else {
            return;
        };
        let Some(session) = tab.session.clone() else {
            return;
        };
        let handle = term.ssh.clone().filter(|_| term.is_connected());
        let id = tab.id;
        self.open_sftp_for_terminal(session, handle, id);
    }
}

/// Una pestaña tal como sale en la lista de todas.
pub(super) struct Entry {
    pub title: String,
    pub icon: &'static str,
    /// Color del punto de estado (conectada, conectando, cerrada…).
    pub status: Color32,
    /// Marca de la pestaña (campana, aviso…), delante del icono.
    pub mark: &'static str,
    /// Va suelta, en otra ventana.
    pub elsewhere: bool,
}

/// La pestaña activa: su posición en la fila y su identificador.
#[derive(Clone, Copy)]
pub(super) struct Active {
    pub index: usize,
    pub id: u64,
}

/// Lo que devuelve la fila.
pub(super) struct Output {
    /// Pestaña elegida en la lista de todas.
    pub pick: Option<usize>,
}

/// Lo que se recuerda de un fotograma al siguiente.
#[derive(Clone, Default)]
struct Memory {
    /// En el fotograma anterior las pestañas no cabían.
    overflow: bool,
    /// Se puede desplazar hacia cada lado.
    can_left: bool,
    can_right: bool,
    /// Pestaña activa, número de pestañas y ancho visible la última vez
    /// que se dejó a la vista la activa.
    revealed: Option<(u64, usize, i32)>,
}

/// Separación entre el borde y la pestaña que se deja a la vista.
const SLACK: f32 = 1.0;
/// Franja de cada borde que desplaza la fila mientras se arrastra una
/// pestaña.
const DRAG_ZONE: f32 = 28.0;
/// Puntos por segundo que se desplaza con una flecha mantenida pulsada o al
/// arrastrar una pestaña junto al borde.
const HOLD_SPEED: f32 = 700.0;
/// Segundos que hay que mantener pulsada una flecha para que desplace sola.
const HOLD_DELAY: f64 = 0.35;

/// El desplazamiento máximo, con `content` de contenido y `view` a la vista.
fn max_offset(content: f32, view: f32) -> f32 {
    (content - view).max(0.0)
}

/// Puntos de los extremos que no merece la pena dejar ocultos (la
/// separación tras la última pestaña, por ejemplo): se llega al extremo.
const SNAP: f32 = 16.0;

/// `target` dentro de los límites, y en el extremo si se queda a menos de
/// [`SNAP`] de él.
fn settle(target: f32, content: f32, view: f32) -> f32 {
    let max = max_offset(content, view);
    let target = target.clamp(0.0, max);
    if target < SNAP.min(max / 2.0) {
        0.0
    } else if max - target < SNAP.min(max / 2.0) {
        max
    } else {
        target
    }
}

/// Desplazamiento que deja a la vista el tramo `span` (en coordenadas del
/// contenido) moviéndose lo menos posible. Si no cabe entero, se ve su
/// principio.
pub(super) fn reveal(offset: f32, view: f32, content: f32, span: (f32, f32)) -> f32 {
    let (left, right) = span;
    let wanted = if left < offset || right - left > view {
        left
    } else if right > offset + view {
        right - view
    } else {
        // Ya está a la vista: no se mueve.
        return offset;
    };
    settle(wanted, content, view)
}

/// Desplazamiento tras pulsar una flecha: deja entera a la vista la primera
/// pestaña que quedaba cortada u oculta por ese lado. Sin ninguna, va al
/// extremo.
pub(super) fn step(offset: f32, view: f32, content: f32, spans: &[(f32, f32)], right: bool) -> f32 {
    let target = if right {
        spans
            .iter()
            .find(|(_, r)| *r > offset + view + SLACK)
            .map(|&(l, r)| {
                // Una pestaña más ancha que la vista: primero su principio.
                if r - l > view && l > offset + SLACK {
                    l
                } else {
                    r - view
                }
            })
    } else {
        spans
            .iter()
            .rev()
            .find(|(l, _)| *l < offset - SLACK)
            .map(|&(l, _)| l)
    };
    let edge = if right {
        max_offset(content, view)
    } else {
        0.0
    };
    settle(target.unwrap_or(edge), content, view)
}

/// Las pestañas no caben en `full` puntos (el ancho de la fila sin las
/// flechas, para que salgan o no sin oscilar).
pub(super) fn overflows(content: f32, full: f32) -> bool {
    content > full + 0.5
}

/// Cuánto desplazar el contenido (positivo: hacia la derecha, para ver lo
/// de la izquierda) en `dt` segundos mientras se arrastra una pestaña con
/// el puntero en `x`, cerca de los bordes de la vista `[left, right]`.
pub(super) fn drag_scroll(x: f32, left: f32, right: f32, dt: f32) -> f32 {
    let zone = DRAG_ZONE.min((right - left) / 4.0).max(1.0);
    let speed = if x < left + zone {
        (left + zone - x).min(zone) / zone
    } else if x > right - zone {
        -(x - (right - zone)).min(zone) / zone
    } else {
        0.0
    };
    speed * HOLD_SPEED * dt
}

/// La fila de pestañas.
pub(super) struct Strip<'a> {
    entries: &'a [Entry],
    active: Option<Active>,
    dragging: bool,
}

impl<'a> Strip<'a> {
    pub(super) fn new(entries: &'a [Entry], active: Option<Active>) -> Self {
        Self {
            entries,
            active,
            dragging: false,
        }
    }

    /// Se está arrastrando una pestaña para cambiarla de sitio: junto a los
    /// bordes, la fila se desplaza.
    pub(super) fn dragging(mut self, dragging: bool) -> Self {
        self.dragging = dragging;
        self
    }

    /// Dibuja la fila en el espacio que queda en `ui` (una fila horizontal):
    /// la flecha ‹, las pestañas (que dibuja `add_tabs`, devolviendo el
    /// rectángulo de cada una), la flecha › y el botón con la lista de
    /// todas.
    pub(super) fn show(self, ui: &mut Ui, add_tabs: impl FnOnce(&mut Ui) -> Vec<Rect>) -> Output {
        show(ui, self.entries, self.active, self.dragging, add_tabs)
    }
}

fn show(
    ui: &mut Ui,
    entries: &[Entry],
    active: Option<Active>,
    dragging: bool,
    add_tabs: impl FnOnce(&mut Ui) -> Vec<Rect>,
) -> Output {
    let memory_id = Id::unique("godremote_tab_strip");
    let mut memory: Memory = ui.ctx().data(|d| d.get_temp(memory_id)).unwrap_or_default();
    let size = vec2(
        chrome::button_height(ui).max(20.0),
        chrome::button_height(ui),
    );
    let mut pick = None;

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        // La lista de todas, siempre que haya más de una.
        if entries.len() > 1 {
            pick = list_button(ui, entries, active.map(|a| a.index), size);
        }
        let mut arrows_width = 0.0;
        let mut step_to = None;
        let mut hold = 0.0;
        if memory.overflow {
            let (clicked, held, width) = arrow(ui, size, memory.can_right, true);
            arrows_width += width;
            hold += held;
            if clicked {
                step_to = Some(true);
            }
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            if memory.overflow {
                let (clicked, held, width) = arrow(ui, size, memory.can_left, false);
                arrows_width += width;
                hold += held;
                if clicked {
                    step_to = Some(false);
                }
            }
            let output = ui
                .scope(|ui| {
                    // La rueda vertical también desplaza la fila.
                    ui.style_mut().always_scroll_the_only_direction = true;
                    egui::ScrollArea::horizontal()
                        .id_salt("tab_bar")
                        .auto_shrink([false, true])
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                            let tabs = add_tabs(ui);
                            let origin = ui.max_rect().left();
                            let view_rect = ui.clip_rect();
                            let offset = view_rect.left() - origin;
                            let view = view_rect.width();
                            let content = ui.min_rect().right() - origin;
                            let spans: Vec<(f32, f32)> = tabs
                                .iter()
                                .map(|r| (r.left() - origin, r.right() - origin))
                                .collect();
                            let mut target = None;
                            if let Some(right) = step_to {
                                target = Some(step(offset, view, content, &spans, right));
                            } else if hold != 0.0 {
                                ui.scroll_with_delta_animation(
                                    vec2(hold, 0.0),
                                    egui::style::ScrollAnimation::none(),
                                );
                            } else if let Some(active) = active
                                && let Some(&span) = spans.get(active.index)
                            {
                                // La activa, a la vista cuando cambia, cuando
                                // se abre o se cierra alguna y cuando cambia el
                                // ancho (no mientras se desplaza con la rueda).
                                let key = (active.id, spans.len(), view.round() as i32);
                                if memory.revealed != Some(key) {
                                    memory.revealed = Some(key);
                                    target = Some(reveal(offset, view, content, span));
                                }
                            }
                            if dragging && let Some(pointer) = ui.ctx().pointer_latest_pos() {
                                let dt = ui.input(|i| i.stable_dt).min(0.1);
                                let delta =
                                    drag_scroll(pointer.x, view_rect.left(), view_rect.right(), dt);
                                if delta != 0.0 {
                                    ui.scroll_with_delta_animation(
                                        vec2(delta, 0.0),
                                        egui::style::ScrollAnimation::none(),
                                    );
                                    ui.ctx().request_repaint();
                                }
                            }
                            if let Some(target) = target
                                && (target - offset).abs() > 0.5
                            {
                                ui.scroll_with_delta(vec2(offset - target, 0.0));
                            }
                            tabs
                        })
                })
                .inner;
            let view = output.inner_rect.width();
            let content = output.content_size.x;
            let offset = output.state.clamped_offset().x;
            let overflow = overflows(content, view + arrows_width);
            if overflow != memory.overflow {
                ui.ctx().request_repaint_after(Duration::from_millis(1));
            }
            memory.overflow = overflow;
            memory.can_left = offset > SLACK;
            memory.can_right = offset < max_offset(content, view) - SLACK;
        });
    });
    ui.ctx().data_mut(|d| d.insert_temp(memory_id, memory));
    Output { pick }
}

/// Una de las flechas. Devuelve si se ha pulsado, cuánto desplazar el
/// contenido en este fotograma por tenerla pulsada (pasado un momento sigue
/// desplazando sola) y el ancho que ocupa.
fn arrow(ui: &mut Ui, size: egui::Vec2, enabled: bool, right: bool) -> (bool, f32, f32) {
    let icon = if right {
        Icon::ChevronRight
    } else {
        Icon::ChevronLeft
    };
    let response = chrome::icon_button(ui, icon, size, enabled);
    let response = if right {
        response.on_hover_text(tr("Ver las pestañas de la derecha"))
    } else {
        response.on_hover_text(tr("Ver las pestañas de la izquierda"))
    };
    let mut hold = 0.0;
    if enabled && response.is_pointer_button_down_on() {
        let (held, dt) = ui.input(|i| {
            let held = i
                .pointer
                .press_start_time()
                .map_or(0.0, |start| i.time - start);
            (held, i.stable_dt.min(0.1))
        });
        if held > HOLD_DELAY {
            hold = if right { -HOLD_SPEED } else { HOLD_SPEED } * dt;
        }
        ui.ctx().request_repaint();
    }
    let width = response.rect.width() + ui.spacing().item_spacing.x;
    (response.clicked(), hold, width)
}

/// Botón con la lista de todas las pestañas. Devuelve la elegida.
fn list_button(
    ui: &mut Ui,
    entries: &[Entry],
    active: Option<usize>,
    size: egui::Vec2,
) -> Option<usize> {
    let response =
        chrome::icon_button(ui, Icon::List, size, true).on_hover_text(tr("Todas las pestañas"));
    let opened = response.clicked();
    let mut pick = None;
    egui::Popup::menu(&response)
        .align(egui::RectAlign::BOTTOM_END)
        .show(|ui| {
            // Hueco a la izquierda para el punto de estado.
            let texts: Vec<String> = entries
                .iter()
                .map(|e| {
                    let text = format!("     {}{} {}", e.mark, e.icon, e.title);
                    if e.elsewhere {
                        trf!("{pestana} (en otra ventana)", pestana = text)
                    } else {
                        text
                    }
                })
                .collect();
            // Tan ancha como el título más largo, dentro de un límite (los
            // más largos se recortan).
            let font = egui::TextStyle::Button.resolve(ui.style());
            let widest = texts
                .iter()
                .map(|text| {
                    ui.painter()
                        .layout_no_wrap(text.clone(), font.clone(), Color32::WHITE)
                        .size()
                        .x
                })
                .fold(0.0, f32::max);
            let extra = 2.0 * ui.spacing().button_padding.x + ui.spacing().scroll.bar_width + 8.0;
            ui.set_width((widest + extra).clamp(200.0, 420.0));
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            let max_height = (ui.ctx().content_rect().height() * 0.6).max(160.0);
            egui::ScrollArea::vertical()
                .id_salt("tab_list")
                .max_height(max_height)
                .show(ui, |ui| {
                    for (index, (entry, text)) in entries.iter().zip(texts).enumerate() {
                        let selected = active == Some(index);
                        let mut row = ui.add(egui::Button::selectable(selected, text));
                        if entry.elsewhere {
                            row = row.on_hover_text(tr(
                                "Va en su propia ventana: al pulsarla, se trae al frente",
                            ));
                        }
                        let dot = egui::pos2(
                            row.rect.left() + ui.spacing().button_padding.x + 4.0,
                            row.rect.center().y,
                        );
                        ui.painter().circle_filled(dot, 4.0, entry.status);
                        if selected && opened {
                            row.scroll_to_me(Some(Align::Center));
                        }
                        if row.clicked() {
                            pick = Some(index);
                            ui.close();
                        }
                    }
                });
        });
    pick
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Diez pestañas de 100 puntos seguidas, con 10 de separación.
    fn spans() -> Vec<(f32, f32)> {
        (0..10)
            .map(|i| (i as f32 * 110.0, i as f32 * 110.0 + 100.0))
            .collect()
    }

    const CONTENT: f32 = 1100.0;

    #[test]
    fn reveal_moves_as_little_as_possible() {
        // Ya a la vista: no se mueve.
        assert_eq!(reveal(0.0, 300.0, CONTENT, (110.0, 210.0)), 0.0);
        // A la derecha: su borde derecho, con el de la vista.
        assert_eq!(reveal(0.0, 300.0, CONTENT, (550.0, 650.0)), 350.0);
        // A la izquierda: su borde izquierdo, con el de la vista.
        assert_eq!(reveal(500.0, 300.0, CONTENT, (220.0, 320.0)), 220.0);
        // Cortada por la derecha.
        assert_eq!(reveal(0.0, 300.0, CONTENT, (220.0, 320.0)), 20.0);
        // Más ancha que la vista: su principio.
        assert_eq!(reveal(0.0, 300.0, CONTENT, (400.0, 800.0)), 400.0);
        // Nunca más allá del final ni antes del principio.
        // Cerca del final (queda la separación tras la última), al final.
        assert_eq!(reveal(0.0, 300.0, CONTENT, (990.0, 1090.0)), 800.0);
        assert_eq!(reveal(800.0, 300.0, CONTENT, (110.0, 200.0)), 110.0);
        assert_eq!(reveal(800.0, 300.0, CONTENT, (10.0, 100.0)), 0.0);
        assert_eq!(reveal(0.0, 2000.0, CONTENT, (990.0, 1090.0)), 0.0);
    }

    #[test]
    fn arrows_step_one_tab_at_a_time() {
        let spans = spans();
        // Con 300 de vista se ven las pestañas 0, 1 y parte de la 2.
        let o = step(0.0, 300.0, CONTENT, &spans, true);
        assert_eq!(o, 20.0, "la 2 queda entera");
        let o = step(o, 300.0, CONTENT, &spans, true);
        assert_eq!(o, 130.0, "la 3 queda entera");
        let o = step(o, 300.0, CONTENT, &spans, false);
        assert_eq!(o, 110.0, "a la izquierda: la 1 entera");
        let o = step(o, 300.0, CONTENT, &spans, false);
        assert_eq!(o, 0.0);
        // En los extremos no se pasa.
        assert_eq!(step(0.0, 300.0, CONTENT, &spans, false), 0.0);
        assert_eq!(step(800.0, 300.0, CONTENT, &spans, true), 800.0);
        // Hasta el final, siempre avanza.
        let mut o = 0.0;
        for _ in 0..20 {
            let next = step(o, 300.0, CONTENT, &spans, true);
            assert!(next > o || next == 800.0);
            o = next;
        }
        assert_eq!(o, 800.0);
        // Y de vuelta.
        for _ in 0..20 {
            let next = step(o, 300.0, CONTENT, &spans, false);
            assert!(next < o || next == 0.0);
            o = next;
        }
        assert_eq!(o, 0.0);
        // Sin pestañas, a los extremos.
        assert_eq!(step(100.0, 300.0, CONTENT, &[], true), 800.0);
        assert_eq!(step(100.0, 300.0, CONTENT, &[], false), 0.0);
    }

    #[test]
    fn arrows_handle_a_tab_wider_than_the_view() {
        let spans = [(0.0, 100.0), (110.0, 610.0), (620.0, 720.0)];
        // La ancha asoma: primero se ve su principio…
        let o = step(0.0, 300.0, 720.0, &spans, true);
        assert_eq!(o, 110.0);
        // …luego su final, y luego la siguiente.
        let o = step(o, 300.0, 720.0, &spans, true);
        assert_eq!(o, 310.0);
        let o = step(o, 300.0, 720.0, &spans, true);
        assert_eq!(o, 420.0);
    }

    #[test]
    fn overflow_uses_the_full_width() {
        assert!(!overflows(500.0, 500.0));
        assert!(overflows(501.0, 500.0));
        assert!(!overflows(0.0, 0.0));
    }

    #[test]
    fn dragging_near_an_edge_scrolls_that_way() {
        // Lejos de los bordes, nada.
        assert_eq!(drag_scroll(500.0, 100.0, 900.0, 0.1), 0.0);
        // Junto al borde izquierdo: el contenido va a la derecha.
        assert!(drag_scroll(105.0, 100.0, 900.0, 0.1) > 0.0);
        // Junto al derecho, a la izquierda; más deprisa cuanto más cerca.
        let near = drag_scroll(895.0, 100.0, 900.0, 0.1);
        let far = drag_scroll(880.0, 100.0, 900.0, 0.1);
        assert!(near < far && far < 0.0);
        // Fuera de la vista, a la velocidad máxima.
        assert_eq!(drag_scroll(2000.0, 100.0, 900.0, 0.1), -HOLD_SPEED * 0.1);
    }
}
