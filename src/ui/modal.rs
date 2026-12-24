//! Una pregunta cada vez, y cada tecla para una sola.
//!
//! Hay preguntas que salen solas: la contraseña de una conexión, el enlace que
//! abre otro programa, un destino que ya existe a mitad de una copia… Si una
//! saliera encima de otra en la que se está escribiendo una contraseña, se
//! quedaría con lo que falta por escribir, y el Intro contestaría a las dos. Así
//! que:
//!
//! - la que está en pantalla se queda, y la que sale sola espera a que no haya
//!   ninguna ([`turn`]);
//! - la que se acaba de pedir (salir, cerrar una pestaña) sale encima, y al irse
//!   la de debajo sigue con lo que tenía escrito y con el teclado ([`hold`]);
//! - Intro y Escape son solo para la de encima ([`pressed`]);
//! - la que sale sola tampoco corta una palabra a medias: si se está escribiendo
//!   en otro sitio (la contraseña de la ficha de un equipo, la maestra de
//!   KeePass, un `sudo` en el terminal), espera a que se pare ([`watch`]).
//!   Y al contestarla se sigue escribiendo allí, no en el terminal de detrás
//!   ([`give_back`]).
//!
//! Nadie espera a una pregunta que no esté en pantalla: dos no pueden esperarse
//! la una a la otra. Por lo mismo, lo que se queda en pantalla trabajando y
//! puede acabar preguntando (comparar dos carpetas) no llama a [`hold`]. Y cada
//! ventana de la aplicación, la principal y las sueltas, lleva su cuenta, porque
//! tiene su teclado.

use std::sync::Arc;
use std::time::Duration;

use egui::{Context, Event, Id, ImeEvent, Key, LayerId, Order, Ui};

/// Cada cuánto se mira si se ha ido la de delante.
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// Los segundos sin teclear con los que se da por acabado lo que se escribía.
const PAUSE: f64 = 1.0;

/// La última pregunta que se ha pintado en una ventana, y en qué pasada.
#[derive(Clone, Copy)]
struct Shown {
    layer: LayerId,
    pass: u64,
}

/// Quién tenía el teclado al salir sola una pregunta.
#[derive(Clone, Copy)]
struct Behind {
    widget: Id,
    /// Se ha contestado: hay que devolvérselo.
    due: bool,
}

fn layer(id: Id) -> LayerId {
    LayerId::new(Order::Foreground, id)
}

/// Le toca salir a la pregunta `id`: ya estaba en pantalla, o no hay otra. Es
/// para las que salen solas.
pub(super) fn turn(ctx: &Context, id: Id) -> bool {
    let mine = layer(id);
    if ctx.memory(|m| m.areas().visible_last_frame(&mine)) {
        return true;
    }
    if let Some(left) = typing(ctx) {
        ctx.request_repaint_after(left);
        return false;
    }
    let pass = ctx.cumulative_pass_nr();
    // (Una que sale a la vez que esta ya se ha apuntado en esta pasada.)
    let other = last_shown(ctx).is_some_and(|last| last.layer != mine && last.pass + 1 >= pass);
    if other {
        ctx.request_repaint_after(LOOK_EVERY);
        return false;
    }
    let behind = ctx.memory(|m| m.focused());
    let behind = behind.map(|widget| Behind { widget, due: false });
    let key = behind_key(ctx);
    ctx.data_mut(|d| d.insert_temp::<Option<Behind>>(key, behind));
    true
}

/// Se ha contestado la pregunta que salió sola: en cuanto se vaya, el teclado
/// vuelve a quien lo tenía. `false` si no lo tenía nadie, o si ya no está: a
/// quién dárselo es entonces cosa de quien la quita. (Si se va sin contestar no
/// se devuelve: se podía estar escribiendo en ella.)
pub(super) fn give_back(ctx: &Context) -> bool {
    let key = behind_key(ctx);
    let behind = ctx.data(|d| d.get_temp::<Option<Behind>>(key)).flatten();
    let Some(behind) = behind.filter(|behind| ctx.read_response(behind.widget).is_some()) else {
        return false;
    };
    let due = Some(Behind {
        due: true,
        ..behind
    });
    ctx.data_mut(|d| d.insert_temp(key, due));
    ctx.request_repaint();
    true
}

/// Al acabar de pintar una ventana: si la pregunta que salió sola ya no está,
/// hace lo que haya dejado dicho [`give_back`]. (Mientras hay una encima, egui
/// le quita el teclado a lo de detrás.)
fn settle(ui: &mut Ui) {
    let ctx = ui.ctx();
    let key = behind_key(ctx);
    let Some(behind) = ctx.data(|d| d.get_temp::<Option<Behind>>(key)).flatten() else {
        return;
    };
    let last = last_shown(ctx);
    if last.is_some_and(|last| last.pass >= ctx.cumulative_pass_nr()) {
        return;
    }
    ctx.data_mut(|d| d.remove_temp::<Option<Behind>>(key));
    let painted = |id| ctx.viewport(|v| v.this_pass.widgets.contains(id));
    // (Un terminal que acaba de abrirse, por ejemplo, ya lo habrá pedido.)
    let taken = ctx.memory(|m| m.focused()).is_some_and(painted);
    if behind.due && !taken && painted(behind.widget) {
        ctx.memory_mut(|m| m.request_focus(behind.widget));
        ctx.request_repaint();
    }
}

/// Al crear la aplicación: lo que hace falta para [`turn`] y [`give_back`].
pub(super) fn watch(ctx: &Context) {
    ctx.on_begin_pass("godremote_typing", Arc::new(note_typing));
    ctx.on_end_pass("godremote_give_back", Arc::new(settle));
}

/// Apunta cuándo se teclea en cada ventana. (Intro o una pulsación dan por
/// acabado lo que se escribía. El tabulador no: detrás viene lo que falta de la
/// palabra que completa, o lo del campo siguiente.)
fn note_typing(ui: &mut Ui) {
    let ctx = ui.ctx();
    let mut last = None;
    ctx.input(|i| {
        for event in &i.events {
            match event {
                // (Hay métodos de entrada que mandan avisos vacíos sin parar.)
                Event::Text(text)
                | Event::Paste(text)
                | Event::Ime(ImeEvent::Preedit { text, .. } | ImeEvent::Commit(text))
                    if !text.is_empty() =>
                {
                    last = Some(Some(i.time));
                }
                Event::Key {
                    key: Key::Tab | Key::Backspace | Key::Delete,
                    pressed: true,
                    ..
                } => last = Some(Some(i.time)),
                Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    ..
                }
                | Event::PointerButton { pressed: true, .. } => last = Some(None),
                _ => {}
            }
        }
    });
    if let Some(last) = last {
        let key = typed_key(ctx);
        ctx.data_mut(|d| d.insert_temp::<Option<f64>>(key, last));
    }
}

/// Se está escribiendo en esta ventana: lo que falta para darlo por acabado.
fn typing(ctx: &Context) -> Option<Duration> {
    let key = typed_key(ctx);
    let last = ctx.data(|d| d.get_temp::<Option<f64>>(key)).flatten()?;
    let left = last + PAUSE - ctx.input(|i| i.time);
    // (Nunca más que la pausa, si alguien cambia el reloj.)
    (left > 0.0).then(|| Duration::from_secs_f64(left.min(PAUSE)))
}

fn typed_key(ctx: &Context) -> Id {
    Id::unique("modal_typed").with(ctx.viewport_id())
}

/// Al empezar a pintar una pregunta: mientras siga en pantalla, las que salen
/// solas esperan. Y el teclado es suyo: si se lo quita algo de detrás (un
/// terminal que acaba de conectar) u otra que ha salido encima, le vuelve.
pub(super) fn hold(ui: &Ui) {
    let (ctx, mine) = (ui.ctx(), ui.layer_id());
    let pass = ctx.cumulative_pass_nr();
    let before = last_shown(ctx).filter(|last| last.pass == pass);
    stay(ui);
    if !on_top(ui) {
        return;
    }
    let key = Id::unique("modal_keyboard").with(mine.id);
    let place = |widget| ctx.read_response(widget).map(|r| r.layer_id);
    let focused = ctx.memory(|m| m.focused());
    match focused.and_then(place) {
        Some(layer) if layer == mine => {
            ctx.data_mut(|d| d.insert_temp(key, focused));
        }
        // (Un desplegable suyo, que va encima.)
        Some(layer) if ctx.memory(|m| m.allows_interaction(layer)) => {}
        // (Otra que sale ahora mismo: para egui aún no está encima.)
        Some(layer) if before.is_some_and(|last| last.layer == layer) => {}
        _ => {
            let last = ctx.data(|d| d.get_temp::<Option<Id>>(key)).flatten();
            if let Some(widget) = last.filter(|widget| place(*widget) == Some(mine)) {
                ctx.memory_mut(|m| m.request_focus(widget));
            }
        }
    }
}

/// Lo mismo que [`hold`], para la que reparte ella el teclado.
pub(super) fn stay(ui: &Ui) {
    let ctx = ui.ctx();
    let shown = Shown {
        layer: ui.layer_id(),
        pass: ctx.cumulative_pass_nr(),
    };
    let key = shown_key(ctx);
    ctx.data_mut(|d| d.insert_temp(key, shown));
    if covered(ui) {
        ctx.request_repaint_after(LOOK_EVERY);
    }
}

/// Un campo que acaba de salir pide el teclado, si `wants`. Con una pregunta
/// encima no se lo daría nadie: se queda pedido hasta que se vaya. Y si se va
/// sola, hasta que se deje de escribir: lo que falta no es para él.
pub(super) fn ask_keyboard(ui: &Ui, field: &egui::Response, wants: &mut bool) {
    if !*wants {
        return;
    }
    let (ctx, pass) = (ui.ctx(), ui.ctx().cumulative_pass_nr());
    // (Lo que se teclea sin haber tenido ninguna encima sí es para él.)
    let key = Id::unique("modal_waits").with(field.id);
    let waiting = ctx.data(|d| d.get_temp::<u64>(key));
    let waiting = waiting.is_some_and(|last| last + 1 >= pass);
    if covered(ui) || (waiting && typing(ctx).is_some()) {
        ctx.data_mut(|d| d.insert_temp(key, pass));
        ctx.request_repaint_after(LOOK_EVERY);
        return;
    }
    *wants = false;
    field.request_focus();
    // (Si no pasa nada más, no habría otro fotograma en el que se viera.)
    ctx.request_repaint();
}

/// Se ha pulsado `key` y es para la pregunta que se está pintando. Ni la que
/// está debajo de otra ni la que acaba de salir se enteran: quien la ha pulsado
/// no la estaba viendo. Que una tecla se repita sola no es volver a pulsarla.
pub(super) fn pressed(ui: &Ui, key: Key) -> bool {
    on_top(ui)
        && ui.input(|i| {
            i.events.iter().any(|event| {
                matches!(
                    event,
                    Event::Key { key: k, pressed: true, repeat: false, .. } if *k == key
                )
            })
        })
}

/// La pregunta que se está pintando es la de encima, y ya lo era cuando se pulsó
/// lo que haya llegado en este fotograma.
pub(super) fn on_top(ui: &Ui) -> bool {
    ui.memory(|m| m.top_modal_layer()) == Some(ui.layer_id())
}

/// Hay otra encima de la pregunta que se está pintando.
pub(super) fn covered(ui: &Ui) -> bool {
    another(ui.ctx(), ui.layer_id().id)
}

/// La de encima es otra que la ventana `id`.
pub(super) fn another(ctx: &Context, id: Id) -> bool {
    ctx.memory(|m| m.top_modal_layer())
        .is_some_and(|top| top != layer(id))
}

fn last_shown(ctx: &Context) -> Option<Shown> {
    let key = shown_key(ctx);
    ctx.data(|d| d.get_temp(key))
}

fn shown_key(ctx: &Context) -> Id {
    Id::unique("modal_shown").with(ctx.viewport_id())
}

fn behind_key(ctx: &Context) -> Id {
    Id::unique("modal_behind").with(ctx.viewport_id())
}

#[cfg(test)]
pub(super) mod tests;
