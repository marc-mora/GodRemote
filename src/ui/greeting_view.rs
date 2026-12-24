//! La felicitación de Navidad y de Año Nuevo: cuándo sale al abrir, cuánto
//! dura y cómo se quita. (Las fechas están en `crate::greeting`; lo que se
//! ve, en `christmas` y `new_year`.)
//!
//! Va por encima de todo, a ventana completa, y no toca nada de lo de
//! detrás: las conexiones siguen, el foco no se mueve y de lo que se pulse
//! mientras tanto se encarga [`guard`]. Una vez al día es adorno; en cuanto
//! hay algo que contestar, sobra.

mod christmas;
mod guard;
mod hint;
mod new_year;
mod stage;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use egui::{Context, CursorIcon, Event, Id, LayerId, Order, RawInput, Rect, TextStyle};

use self::guard::{Gesture, Guard};
use self::stage::{Moment, Stage, smooth};
use super::desktop_view::DesktopState;
use super::palette_view::{Command, PaletteAction, PaletteItem};
use super::sftp_view::SftpState;
use super::{App, TabKind};
use crate::greeting::{Greeting, Memory, today};
use crate::i18n::tr;
use crate::terminal::ConnState;
use crate::{mark, trf};

/// Un respiro antes de salir, sin nadie tocando nada.
const CALM: f64 = 0.4;
/// Lo mismo después de un clic: puede que venga otro detrás.
const CALM_AFTER_CLICK: f64 = 1.2;
/// Lo que se espera a las pestañas que están conectando, por si preguntan
/// algo: saldría para quitarse enseguida.
const CONNECTING: f64 = 6.0;
/// Si en este tiempo no ha encontrado el momento, ya no es «al abrir».
const TOO_LATE: f64 = 12.0;

/// Los fundidos: al empezar, al acabar y al quitarla.
const FADE_IN: f32 = 0.55;
const FADE_OUT: f32 = 0.9;
const LEAVE: f32 = 0.28;

/// Lo más que avanza la escena de un fotograma a otro.
const LONGEST_STEP: f64 = 0.25;
/// Con tantos seguidos que pasen de ahí, este equipo no puede con ella.
const TOO_SLOW: u32 = 5;

/// En qué anda la aplicación, que es quien lo sabe.
#[derive(Clone, Copy)]
pub(super) struct Around {
    /// El arranque ha terminado (véase `startup`).
    pub settled: bool,
    /// Hay una pregunta esperando respuesta.
    pub question: bool,
    /// Alguna pestaña está conectando.
    pub connecting: bool,
    pub presentation: bool,
}

pub(super) struct GreetingView {
    /// Dónde se apunta la última vez que salió.
    path: PathBuf,
    /// El día que es.
    today: fn() -> NaiveDate,
    state: State,
    guard: Guard,
    /// Dónde está el «No volver a mostrar».
    link: Rect,
    /// Se ha pulsado, y falta apuntarlo.
    never: bool,
    /// Ha llegado un destino de fuera (véase [`GreetingView::step_aside`]).
    aside: bool,
}

enum State {
    /// Falta ver si hoy sale; con el arranque terminado, desde cuándo.
    Waiting(Option<Calm>),
    /// La han pedido en la paleta: sale en cuanto esta se cierre.
    Asked(Greeting),
    Showing(Scene),
    /// Ya ha salido, o esta vez no toca.
    Done,
}

/// La calma de antes de salir.
struct Calm {
    since: f64,
    /// Hasta cuándo dura como poco.
    until: f64,
}

/// La felicitación en marcha.
struct Scene {
    what: Greeting,
    /// Segundos que lleva. No es la hora: un tirón no se come un trozo.
    t: f32,
    /// La hora del fotograma anterior.
    before: f64,
    /// Fotogramas seguidos que han tardado demasiado.
    slow: u32,
    seed: u64,
    /// La han pedido en la paleta.
    asked: bool,
    /// Lleva el «No volver a mostrar».
    link: bool,
    /// Se está quitando: cuánto hace.
    leaving: Option<f32>,
}

impl Scene {
    fn length(&self) -> f32 {
        match self.what {
            Greeting::Christmas => christmas::LENGTH,
            Greeting::NewYear => new_year::LENGTH,
        }
    }

    fn over(&self) -> bool {
        self.t >= self.length() || self.leaving.is_some_and(|age| age >= LEAVE)
    }

    fn opacity(&self) -> f32 {
        let end = smooth((self.t - (self.length() - FADE_OUT)) / FADE_OUT);
        let leaving = self.leaving.map_or(0.0, |age| smooth(age / LEAVE));
        smooth(self.t / FADE_IN) * (1.0 - end) * (1.0 - leaving)
    }

    fn step(&mut self, now: f64) {
        let dt = now - self.before;
        self.before = now;
        self.slow = if dt > LONGEST_STEP { self.slow + 1 } else { 0 };
        if self.slow >= TOO_SLOW {
            // A tirones no es bonita, y estorba.
            self.leaving.get_or_insert(0.0);
        }
        let dt = dt.clamp(0.0, LONGEST_STEP) as f32;
        self.t += dt;
        if let Some(age) = &mut self.leaving {
            *age += dt;
        }
    }
}

impl GreetingView {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            today,
            state: State::Waiting(None),
            guard: Guard::default(),
            link: Rect::NOTHING,
            never: false,
            aside: false,
        }
    }

    /// Ha llegado un destino de fuera, al arrancar o después: quien va a un
    /// sitio concreto no quiere nada delante. Esta vez no sale, y si está
    /// saliendo, se quita.
    pub fn step_aside(&mut self) {
        self.aside = true;
    }

    /// La que toca hoy, si está dentro de las fechas.
    fn current(&self) -> Option<Greeting> {
        Greeting::on((self.today)())
    }

    /// La han pedido en la paleta. Sale aunque hoy ya haya salido, y aunque
    /// antes llegara un destino de fuera.
    fn ask(&mut self) {
        if let Some(what) = self.current() {
            self.state = State::Asked(what);
            self.aside = false;
        }
    }

    /// Está tapando la aplicación.
    fn covers(&self) -> bool {
        matches!(self.state, State::Showing(_))
    }

    /// No tiene nada que hacer, que es lo normal.
    fn idle(&self) -> bool {
        matches!(self.state, State::Done) && !self.never
    }

    /// Lo que llega del teclado y del ratón, antes de que lo vea egui.
    fn filter(&mut self, raw: &mut RawInput) {
        let Some(gesture) = self.guard.filter(raw, self.link) else {
            return;
        };
        self.never |= gesture == Gesture::Never;
        if let State::Showing(scene) = &mut self.state {
            scene.leaving.get_or_insert(0.0);
        }
    }

    /// Un fotograma: decide si sale, y si está saliendo, la pinta. Devuelve
    /// lo que haya que avisar, y si es un error.
    fn frame(&mut self, ctx: &Context, around: &Around) -> Option<(String, bool)> {
        let notice = std::mem::take(&mut self.never).then(|| self.never_again());
        let aside = std::mem::take(&mut self.aside);
        let now = ctx.input(|i| i.time);
        let today = self.today;
        if let State::Waiting(calm) = &mut self.state {
            let wait = if aside {
                Wait::No
            } else {
                wait(ctx, around, calm, now, today)
            };
            match wait {
                Wait::More(None) => {}
                Wait::More(Some(rest)) => {
                    ctx.request_repaint_after(Duration::from_secs_f64(rest.max(0.01)));
                }
                Wait::No => self.state = State::Done,
                Wait::Now => match self.take_turn() {
                    Some(what) => self.start(ctx, what, true, false),
                    None => self.state = State::Done,
                },
            }
        }
        if let State::Asked(what) = self.state {
            if around.question {
                // (Lo normal es que sea la propia paleta, que se cierra ya.)
                ctx.request_repaint_after(Duration::from_millis(50));
            } else {
                // Hoy ya la ha visto: no hace falta que salga además sola.
                let mut memory = Memory::load(&self.path);
                memory.seen(today());
                let _ = memory.save(&self.path);
                self.start(ctx, what, !memory.never, true);
            }
        }
        let State::Showing(scene) = &mut self.state else {
            return notice;
        };
        scene.step(now);
        if around.question || aside || (around.presentation && !scene.asked) {
            // Sin fundido: hay que ver la pregunta ya.
            self.guard.interrupted(now);
            self.state = State::Done;
            ctx.request_repaint();
        } else if scene.over() {
            self.guard.open(now);
            self.state = State::Done;
            ctx.request_repaint();
        } else {
            if scene.leaving.is_none() && scene.t > 1.0 && scene.opacity() < 0.5 {
                // Ya se ve más la aplicación que la felicitación: lo que se
                // pulse es para ella.
                self.guard.open(now);
            }
            self.paint(ctx);
            ctx.request_repaint();
        }
        notice
    }

    /// La que toca hoy, si hoy no ha salido. La deja apuntada: si no se
    /// puede, no sale, o saldría cada vez que se abre.
    fn take_turn(&self) -> Option<Greeting> {
        let day = (self.today)();
        let mut memory = Memory::load(&self.path);
        let what = memory.due(day)?;
        memory.seen(day);
        memory.save(&self.path).ok()?;
        Some(what)
    }

    fn start(&mut self, ctx: &Context, what: Greeting, link: bool, asked: bool) {
        let now = ctx.input(|i| {
            self.guard
                .shut(i.pointer.latest_pos(), i.keys_down.iter().copied());
            i.time
        });
        self.link = Rect::NOTHING;
        self.state = State::Showing(Scene {
            what,
            t: 0.0,
            before: now,
            slow: 0,
            seed: chrono::Local::now().timestamp_millis() as u64,
            asked,
            link,
            leaving: None,
        });
    }

    fn never_again(&self) -> (String, bool) {
        let mut memory = Memory::load(&self.path);
        memory.never = true;
        match memory.save(&self.path) {
            Ok(()) => (tr("La felicitación no volverá a salir.").to_owned(), false),
            Err(error) => (
                trf!(
                    "No se ha podido guardar que la felicitación no vuelva a salir: {error}",
                    error = format!("{error:#}")
                ),
                true,
            ),
        }
    }

    fn paint(&mut self, ctx: &Context) {
        let State::Showing(scene) = &self.state else {
            return;
        };
        let style = ctx.global_style();
        let moment = Moment {
            ctx,
            rect: ctx.viewport_rect(),
            t: scene.t,
            seed: scene.seed,
            font: TextStyle::Body.resolve(&style).size,
            light: !style.visuals.dark_mode,
        };
        let hand = hint::Hand {
            pointer: self.guard.pointer(),
            link: scene.link,
        };
        let (mesh, link) = compose(scene.what, &moment, &hand, scene.opacity());
        self.link = link;
        ctx.set_cursor_icon(match hand.pointer {
            Some(at) if link.contains(at) => CursorIcon::PointingHand,
            _ => CursorIcon::Default,
        });
        ctx.layer_painter(LayerId::new(Order::Debug, Id::unique("greeting")))
            .add(mesh);
    }
}

/// Un instante entero de una felicitación, y dónde queda el «No volver a
/// mostrar».
fn compose(what: Greeting, m: &Moment, hand: &hint::Hand, opacity: f32) -> (egui::Mesh, Rect) {
    let mut stage = Stage::new(m.ctx);
    match what {
        Greeting::Christmas => christmas::paint(&mut stage, m),
        Greeting::NewYear => new_year::paint(&mut stage, m),
    }
    let link = hint::paint(&mut stage, m, hand);
    (stage.finish(m.ctx, opacity), link)
}

/// Qué se hace con la felicitación de hoy.
enum Wait {
    /// Todavía no; si se da un tiempo, se vuelve a mirar entonces.
    More(Option<f64>),
    /// Esta vez, no.
    No,
    Now,
}

/// ¿Es buen momento? Con el arranque terminado, sin preguntas, sin nadie
/// tocando nada y sin que haya pasado demasiado.
fn wait(
    ctx: &Context,
    around: &Around,
    calm: &mut Option<Calm>,
    now: f64,
    today: fn() -> NaiveDate,
) -> Wait {
    if !around.settled || around.question || ctx.input(|i| i.viewport().minimized == Some(true)) {
        *calm = None;
        return Wait::More(None);
    }
    let Some(calm) = calm else {
        // (Lo que se haya pulsado en este fotograma era para lo de antes.)
        if around.presentation || Greeting::on(today()).is_none() {
            return Wait::No;
        }
        *calm = Some(Calm {
            since: now,
            until: now + CALM,
        });
        return Wait::More(Some(CALM));
    };
    let (typing, clicking) = ctx.input(|i| {
        let typing = i.events.iter().any(|event| match event {
            Event::Text(_) | Event::Copy | Event::Cut | Event::Paste(_) => true,
            Event::Key {
                key,
                pressed: true,
                repeat: false,
                ..
            } => !guard::is_modifier(*key),
            _ => false,
        });
        (typing, i.pointer.any_down() || i.pointer.any_released())
    });
    if typing || around.presentation || now > calm.since + TOO_LATE {
        // Ya está trabajando. La próxima vez que abra.
        return Wait::No;
    }
    // (Con un menú desplegado, lo que se empezó con un clic sigue a medias.)
    if clicking || egui::Popup::is_any_open(ctx) {
        calm.until = calm.until.max(now + CALM_AFTER_CLICK);
    }
    let mut until = calm.until;
    if around.connecting {
        until = until.max(calm.since + CONNECTING);
    }
    if now < until {
        return Wait::More(Some(until - now));
    }
    Wait::Now
}

impl App {
    /// La felicitación de estas fechas, si toca. Se llama lo último de todo:
    /// va por encima.
    pub(super) fn greeting_ui(&mut self, ctx: &Context) {
        if self.greeting.idle() {
            return;
        }
        let around = Around {
            settled: self.startup_settled(),
            question: !self.prompts.is_empty()
                || self.rdp_prompt.is_some()
                || self.vault_dialog.is_some()
                || self.pending_quit.is_some()
                || self.launch.asking()
                // Y cualquier otra: todas van en un diálogo modal.
                || ctx.memory(|m| m.top_modal_layer().is_some()),
            connecting: self.tabs.iter().any(|tab| match &tab.kind {
                TabKind::Terminal(term) => term.state == ConnState::Connecting,
                TabKind::Sftp(view) => matches!(view.state, SftpState::Connecting(_)),
                TabKind::Desktop(view) => matches!(view.state, DesktopState::Connecting(_)),
                _ => false,
            }),
            presentation: self.settings.presentation,
        };
        if let Some((text, is_error)) = self.greeting.frame(ctx, &around) {
            self.notify(text, is_error);
        }
        if self.greeting.covers() {
            // La barra de estado no se ve: que no se pierda ningún aviso.
            self.notices.hold(Instant::now());
        }
    }

    /// Mientras se enseña, lo que se pulsa no llega a lo de detrás.
    pub(super) fn greeting_input(&mut self, raw: &mut RawInput) {
        self.greeting.filter(raw);
    }

    /// La orden de la paleta para verla otra vez, mientras dure la fecha.
    pub(super) fn greeting_palette_items(&self, items: &mut Vec<PaletteItem>) {
        let (label, until) = match self.greeting.current() {
            Some(Greeting::Christmas) => (
                tr("Ver la felicitación de Navidad"),
                tr("hasta el 31 de diciembre"),
            ),
            Some(Greeting::NewYear) => (
                tr("Ver la felicitación de Año Nuevo"),
                tr("hasta el 9 de enero"),
            ),
            None => return,
        };
        items.push(PaletteItem {
            kind: mark!("Acción"),
            label: label.to_owned(),
            detail: until.to_owned(),
            action: PaletteAction::Command(Command::Greeting),
        });
    }

    pub(super) fn greeting_again(&mut self) {
        self.greeting.ask();
    }
}
