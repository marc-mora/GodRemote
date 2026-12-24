//! Mientras se enseña la felicitación, el teclado y el ratón son para ella:
//! ni el terminal ni un botón de detrás se enteran de nada.
//!
//! Se filtra antes de que egui lo vea (`eframe::App::raw_input_hook`). Una
//! capa por encima no bastaría: el terminal y los escritorios remotos leen
//! los eventos por su cuenta, según quién tenga el foco. Así el foco no se
//! toca, y al irse la felicitación el teclado sigue donde estaba.

use egui::{Event, ImeEvent, Key, PointerButton, Pos2, RawInput, Rect, ViewportId};

/// Lo que se ha hecho con la felicitación delante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gesture {
    /// Un clic o una tecla: se quita.
    Leave,
    /// Se ha pulsado «No volver a mostrar».
    Never,
}

/// Quién se queda con lo que llega.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Door {
    /// La aplicación, como siempre.
    #[default]
    Open,
    /// La felicitación, todo.
    Shut,
    /// Nadie se queda con lo que se pulse hasta ese momento: la
    /// felicitación se acaba de quitar por una pregunta, y una tecla que iba
    /// para la primera no puede contestar a la segunda.
    Deaf(f64),
}

/// Lo que se tarda en darse cuenta de que lo que hay delante ha cambiado.
const DEAF: f64 = 0.6;

/// Cuánto se espera a que se suelte una tecla (o a que se repita) antes de
/// olvidarla, por si el sistema no llega a decirlo.
const PATIENCE: f64 = 1.5;

#[derive(Default)]
pub(super) struct Guard {
    door: Door,
    /// Dónde está el ratón: con la puerta cerrada, egui no lo sabe.
    pointer: Option<Pos2>,
    /// Falta decirle a egui que el ratón se ha ido, o que ha vuelto.
    hide_pointer: bool,
    show_pointer: bool,
    /// Lo que se pulsó con la puerta cerrada y sigue apretado: hasta que se
    /// suelte no es para nadie, ni sus repeticiones. (La tecla y, si se sabe,
    /// su sitio en el teclado, que no cambia al soltar antes la de
    /// mayúsculas.)
    keys: Vec<(Key, Option<Key>)>,
    buttons: Vec<PointerButton>,
    /// Lo que ya estaba apretado al cerrarla: el Intro con el que se contestó
    /// a lo de antes. Que se repita no es pulsar nada.
    older: Vec<Key>,
    /// Cuándo se olvida lo que siga apretado.
    forget: f64,
    /// Un modificador que se ha pulsado solo.
    alone: Option<Key>,
}

impl Guard {
    /// La felicitación se queda con todo a partir de ahora. Recibe dónde
    /// está el ratón y las teclas que están apretadas.
    pub fn shut(&mut self, pointer: Option<Pos2>, down: impl IntoIterator<Item = Key>) {
        self.door = Door::Shut;
        self.pointer = pointer;
        self.older = down.into_iter().collect();
        self.hide_pointer = true;
        self.show_pointer = false;
        self.alone = None;
    }

    /// La aplicación vuelve a recibirlo todo, menos lo que siga apretado.
    pub fn open(&mut self, now: f64) {
        if self.door == Door::Shut {
            self.door = Door::Open;
            self.show_pointer = true;
            self.forget = now + PATIENCE;
        }
    }

    /// La felicitación se ha quitado sola porque hay una pregunta.
    pub fn interrupted(&mut self, now: f64) {
        if self.door == Door::Shut {
            self.open(now);
            self.door = Door::Deaf(now + DEAF);
        }
    }

    pub fn pointer(&self) -> Option<Pos2> {
        self.pointer
    }

    /// Se queda con lo suyo de lo que ha llegado y deja el resto. `link` es
    /// dónde está el «No volver a mostrar».
    pub fn filter(&mut self, raw: &mut RawInput, link: Rect) -> Option<Gesture> {
        // Las pestañas sueltas tienen su ventana, y la felicitación no la
        // tapa.
        if raw.viewport_id != ViewportId::ROOT {
            return None;
        }
        let now = raw.time.unwrap_or_default();
        if matches!(self.door, Door::Deaf(until) if now >= until) {
            self.door = Door::Open;
        }
        let quiet = self.keys.is_empty() && self.buttons.is_empty();
        if self.door == Door::Open && quiet && !self.show_pointer {
            return None;
        }
        // Al irse a otra ventana, lo apretado se suelta sin decirlo (o lo
        // suelta el sistema por su cuenta): eso no es pulsar nada.
        let away = raw
            .events
            .iter()
            .any(|event| matches!(event, Event::WindowFocused(false)));
        if away {
            self.alone = None;
        }
        let shut = self.door == Door::Shut;
        let mut gesture = None;
        // El texto llega detrás de su tecla.
        let mut text_too = false;
        let mut kept = Vec::with_capacity(raw.events.len() + 1);
        if std::mem::take(&mut self.show_pointer)
            && let Some(at) = self.pointer
        {
            kept.push(Event::PointerMoved(at));
        }
        if std::mem::take(&mut self.hide_pointer) {
            kept.push(Event::PointerGone);
        }
        for event in raw.events.drain(..) {
            let deaf = self.door != Door::Open;
            let mine = match &event {
                Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    ..
                } => {
                    let held = self.held(*key, *physical_key).is_some();
                    let older = self.older.contains(key);
                    text_too = deaf || held;
                    if deaf && !held && !older {
                        self.keys.push((*key, *physical_key));
                    }
                    if held {
                        // Se está repitiendo: sigue apretada.
                        self.forget = now + PATIENCE;
                    }
                    if shut && !held && !older {
                        let first = self.keys.len() == 1;
                        self.alone = (first && is_modifier(*key)).then_some(*key);
                        // La de imprimir pantalla no la quita: puede que se
                        // quiera justo una captura.
                        if !is_modifier(*key) && *key != Key::PrintScreen {
                            gesture.get_or_insert(Gesture::Leave);
                        }
                    }
                    text_too
                }
                // Lo que ya estaba apretado al salir la felicitación se
                // suelta también para la aplicación: ella la vio bajar.
                Event::Key {
                    key, physical_key, ..
                } => match self.held(*key, *physical_key) {
                    Some(index) => {
                        self.keys.swap_remove(index);
                        if self.alone.take() == Some(*key) && shut {
                            gesture.get_or_insert(Gesture::Leave);
                        }
                        true
                    }
                    None => {
                        self.older.retain(|k| k != key);
                        false
                    }
                },
                Event::Text(text) => {
                    if shut && !text_too && !text.is_empty() {
                        gesture.get_or_insert(Gesture::Leave);
                    }
                    deaf || text_too
                }
                Event::Ime(ime) => {
                    let writes = match ime {
                        ImeEvent::Preedit { text, .. } | ImeEvent::Commit(text) => !text.is_empty(),
                        ImeEvent::DeleteSurrounding { .. } => true,
                        _ => false,
                    };
                    if shut && writes {
                        gesture.get_or_insert(Gesture::Leave);
                    }
                    deaf && writes
                }
                // Copiar, cortar y pegar llegan ya hechos, sin su tecla; pero
                // al soltarla sí llega.
                Event::Copy | Event::Cut | Event::Paste(_) | Event::PasteImage(_) => {
                    let key = match &event {
                        Event::Copy => Key::C,
                        Event::Cut => Key::X,
                        _ => Key::V,
                    };
                    let held = self.held(key, None).is_some();
                    if deaf && !held {
                        self.keys.push((key, None));
                    }
                    if held {
                        self.forget = now + PATIENCE;
                    }
                    if shut {
                        gesture.get_or_insert(Gesture::Leave);
                    }
                    deaf || held
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    ..
                } => {
                    self.pointer = Some(*pos);
                    if deaf && !self.buttons.contains(button) {
                        self.buttons.push(*button);
                    }
                    if shut {
                        let never = *button == PointerButton::Primary && link.contains(*pos);
                        gesture.get_or_insert(if never {
                            Gesture::Never
                        } else {
                            Gesture::Leave
                        });
                    }
                    deaf
                }
                Event::PointerButton { pos, button, .. } => {
                    self.pointer = Some(*pos);
                    let held = self.buttons.iter().position(|b| b == button);
                    held.map(|index| self.buttons.swap_remove(index)).is_some()
                }
                Event::MiddleClickPaste { .. } => {
                    deaf || self.buttons.contains(&PointerButton::Middle)
                }
                Event::PointerMoved(pos) => {
                    self.pointer = Some(*pos);
                    shut
                }
                Event::PointerGone => {
                    self.pointer = None;
                    false
                }
                Event::MouseMoved(_)
                | Event::MouseWheel { .. }
                | Event::Zoom(_)
                | Event::Rotate(_)
                | Event::Touch { .. } => shut,
                _ => false,
            };
            if !mine {
                kept.push(event);
            }
        }
        if shut && !(raw.hovered_files.is_empty() && raw.dropped_files.is_empty()) {
            // Traen un fichero: se quita para que vean dónde lo sueltan. Si
            // ya lo han soltado, ha sido sin verlo.
            raw.dropped_files.clear();
            gesture.get_or_insert(Gesture::Leave);
        }
        if gesture.is_some() {
            self.door = Door::Open;
            self.forget = now + PATIENCE;
            if let Some(at) = self.pointer {
                kept.push(Event::PointerMoved(at));
            }
        }
        if away || (self.door != Door::Shut && now >= self.forget) {
            self.keys.clear();
            self.buttons.clear();
            self.older.clear();
        }
        raw.events = kept;
        gesture
    }

    fn held(&self, key: Key, physical: Option<Key>) -> Option<usize> {
        self.keys
            .iter()
            .position(|(k, p)| *k == key || (p.is_some() && *p == physical))
    }
}

/// Teclas que acompañan a otra. Pulsadas solas también quitan la
/// felicitación, pero al soltarlas: así no la quitan `Alt+Tab` ni el atajo de
/// las capturas de pantalla.
pub(super) fn is_modifier(key: Key) -> bool {
    matches!(
        key,
        Key::ShiftLeft
            | Key::ShiftRight
            | Key::ControlLeft
            | Key::ControlRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
            | Key::CapsLock
            | Key::NumLock
            | Key::ScrollLock
    )
}

#[cfg(test)]
mod tests {
    use egui::{Modifiers, ViewportId, pos2, vec2};

    use super::*;

    const LINK: Rect = Rect::from_min_max(pos2(600.0, 700.0), pos2(700.0, 720.0));

    /// Un fichero soltado encima.
    #[derive(Debug)]
    struct Dropped;

    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &std::path::Path {
            std::path::Path::new("/tmp/informe.pdf")
        }

        fn bytes(&self) -> Result<Vec<u8>, String> {
            Ok(vec![])
        }
    }

    /// Una guarda y su reloj.
    #[derive(Default)]
    struct Desk {
        guard: Guard,
        now: f64,
    }

    impl Desk {
        fn shut() -> Self {
            let mut desk = Self::default();
            desk.guard.shut(Some(pos2(5.0, 5.0)), []);
            assert_eq!(desk.send(vec![]), (vec![Event::PointerGone], None));
            desk
        }

        /// Lo que deja pasar y lo que entiende.
        fn send(&mut self, events: Vec<Event>) -> (Vec<Event>, Option<Gesture>) {
            self.now += 0.02;
            let mut raw = RawInput {
                time: Some(self.now),
                events,
                ..Default::default()
            };
            let gesture = self.guard.filter(&mut raw, LINK);
            (raw.events, gesture)
        }
    }

    fn key(key: Key, pressed: bool) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn button(at: Pos2, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn text(text: &str) -> Event {
        Event::Text(text.into())
    }

    /// Lo que pasa, sin contar el aviso de dónde está el ratón.
    fn without_pointer(events: Vec<Event>) -> Vec<Event> {
        events
            .into_iter()
            .filter(|event| !matches!(event, Event::PointerMoved(_) | Event::PointerGone))
            .collect()
    }

    #[test]
    fn open_it_touches_nothing() {
        let mut desk = Desk::default();
        let events = vec![
            key(Key::A, true),
            text("a"),
            key(Key::A, false),
            button(pos2(3.0, 3.0), PointerButton::Primary, true),
            Event::Paste("hola".into()),
        ];
        assert_eq!(desk.send(events.clone()), (events, None));
    }

    #[test]
    fn a_key_is_swallowed_until_it_is_released() {
        let mut desk = Desk::shut();
        let (passed, gesture) = desk.send(vec![key(Key::A, true), text("a")]);
        assert_eq!(gesture, Some(Gesture::Leave));
        assert_eq!(without_pointer(passed), []);
        // Tres segundos apretada: sus repeticiones no son para nadie, y otra
        // tecla que se pulse mientras tanto, sí.
        for n in 0..150 {
            let (passed, gesture) = desk.send(vec![key(Key::A, true), text("a")]);
            assert_eq!((passed, gesture), (vec![], None), "{n}");
        }
        let other = vec![key(Key::B, true), text("b")];
        assert_eq!(desk.send(other.clone()), (other, None));
        assert_eq!(desk.send(vec![key(Key::A, false)]).0, []);
        // Ya suelta, vuelve a ser una tecla cualquiera.
        let again = vec![key(Key::A, true), text("a"), key(Key::A, false)];
        assert_eq!(desk.send(again.clone()), (again, None));
    }

    #[test]
    fn a_release_that_never_arrives_is_forgotten() {
        let mut desk = Desk::shut();
        desk.send(vec![key(Key::A, true)]);
        desk.now += PATIENCE + 0.1;
        desk.send(vec![]);
        let again = vec![key(Key::A, true), text("a")];
        assert_eq!(desk.send(again.clone()), (again, None));

        // Y si se va a otra ventana con ella apretada.
        let mut desk = Desk::shut();
        desk.send(vec![key(Key::A, true)]);
        let away = vec![Event::WindowFocused(false)];
        assert_eq!(desk.send(away.clone()), (away, None));
        let again = vec![Event::WindowFocused(true), key(Key::A, true), text("a")];
        assert_eq!(desk.send(again.clone()), (again, None));
    }

    #[test]
    fn copying_and_pasting_take_it_away_too() {
        for (event, letter) in [
            (Event::Copy, Key::C),
            (Event::Cut, Key::X),
            (Event::Paste("rm -rf".into()), Key::V),
        ] {
            let mut desk = Desk::shut();
            // La de control sola todavía no ha hecho nada.
            assert_eq!(desk.send(vec![key(Key::ControlLeft, true)]).1, None);
            let (passed, gesture) = desk.send(vec![event.clone()]);
            assert_eq!(gesture, Some(Gesture::Leave), "{event:?}");
            assert_eq!(without_pointer(passed), []);
            assert_eq!(desk.send(vec![event.clone()]).0, []);
            let up = vec![key(letter, false), key(Key::ControlLeft, false)];
            assert_eq!(desk.send(up), (vec![], None));
            assert_eq!(desk.send(vec![event.clone()]).0, [event]);
        }
    }

    #[test]
    fn a_modifier_counts_when_it_is_released() {
        let mut desk = Desk::shut();
        assert_eq!(desk.send(vec![key(Key::ShiftLeft, true)]).1, None);
        let (passed, gesture) = desk.send(vec![key(Key::ShiftLeft, false)]);
        assert_eq!(gesture, Some(Gesture::Leave));
        assert_eq!(without_pointer(passed), []);

        // Alt+Tab: al volver, sigue ahí.
        let mut desk = Desk::shut();
        assert_eq!(desk.send(vec![key(Key::AltLeft, true)]).1, None);
        let away = vec![Event::WindowFocused(false), key(Key::AltLeft, false)];
        assert_eq!(desk.send(away).1, None);
        assert_eq!(desk.send(vec![Event::WindowFocused(true)]).1, None);

        // Una captura de pantalla, sola o con otras.
        let mut desk = Desk::shut();
        for events in [
            vec![key(Key::PrintScreen, true)],
            vec![key(Key::PrintScreen, false)],
            vec![key(Key::ShiftLeft, true), key(Key::PrintScreen, true)],
            vec![key(Key::PrintScreen, false), key(Key::ShiftLeft, false)],
        ] {
            assert_eq!(desk.send(events), (vec![], None));
        }
    }

    #[test]
    fn what_was_held_before_does_not_count() {
        // El Intro con el que se contestó a lo de antes sigue apretado.
        let mut desk = Desk::default();
        desk.guard.shut(None, [Key::Enter]);
        for _ in 0..200 {
            let (passed, gesture) = desk.send(vec![key(Key::Enter, true)]);
            assert_eq!((without_pointer(passed), gesture), (vec![], None));
        }
        // La aplicación lo vio bajar: tiene que verlo subir.
        let up = vec![key(Key::Enter, false)];
        assert_eq!(desk.send(up.clone()), (up, None));
        let (passed, gesture) = desk.send(vec![key(Key::Enter, true)]);
        assert_eq!(gesture, Some(Gesture::Leave));
        assert_eq!(without_pointer(passed), []);
    }

    #[test]
    fn the_mouse_is_hers_and_comes_back() {
        let at = pos2(40.0, 50.0);
        let mut desk = Desk::shut();
        for events in [
            vec![Event::PointerMoved(at)],
            vec![Event::MouseMoved(vec2(1.0, 1.0))],
            vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: vec2(0.0, -3.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            }],
        ] {
            assert_eq!(desk.send(events), (vec![], None));
        }
        assert_eq!(desk.guard.pointer(), Some(at));
        let (passed, gesture) = desk.send(vec![button(at, PointerButton::Primary, true)]);
        assert_eq!(gesture, Some(Gesture::Leave));
        // Egui se entera de dónde está, pero no del clic.
        assert_eq!(passed, [Event::PointerMoved(at)]);
        let up = vec![button(at, PointerButton::Primary, false)];
        assert_eq!(desk.send(up), (vec![], None));
        let next = vec![button(at, PointerButton::Primary, true)];
        assert_eq!(desk.send(next.clone()), (next, None));

        // Al acabar sola también se lo dice.
        let mut desk = Desk::shut();
        desk.send(vec![Event::PointerMoved(at)]);
        desk.guard.open(desk.now);
        assert_eq!(desk.send(vec![]).0, [Event::PointerMoved(at)]);
        assert_eq!(desk.send(vec![]).0, []);
    }

    #[test]
    fn never_again_is_only_its_own_button() {
        let press = |at: Pos2, which: PointerButton| {
            let mut desk = Desk::shut();
            desk.send(vec![button(at, which, true)]).1
        };
        let link = LINK.center();
        assert_eq!(press(link, PointerButton::Primary), Some(Gesture::Never));
        assert_eq!(press(link, PointerButton::Secondary), Some(Gesture::Leave));
        let near = LINK.left_center() - vec2(2.0, 0.0);
        assert_eq!(press(near, PointerButton::Primary), Some(Gesture::Leave));
    }

    #[test]
    fn a_question_is_not_answered_by_accident() {
        let at = pos2(40.0, 50.0);
        let mut desk = Desk::shut();
        desk.send(vec![Event::PointerMoved(at)]);
        desk.guard.interrupted(desk.now);
        let events = vec![
            key(Key::Enter, true),
            button(at, PointerButton::Primary, true),
        ];
        let (passed, gesture) = desk.send(events);
        assert_eq!((passed, gesture), (vec![Event::PointerMoved(at)], None));
        // Lo pulsado a ciegas tampoco cuenta al soltarlo, aunque sea después.
        desk.now += DEAF;
        let up = vec![
            key(Key::Enter, false),
            button(at, PointerButton::Primary, false),
        ];
        assert_eq!(desk.send(up).0, []);
        let answer = vec![key(Key::Enter, true)];
        assert_eq!(desk.send(answer.clone()), (answer, None));
    }

    #[test]
    fn other_ways_of_writing_and_the_other_windows() {
        // Un método de entrada, y el texto que llega sin tecla.
        let mut desk = Desk::shut();
        let commit = Event::Ime(ImeEvent::Commit("年".into()));
        assert_eq!(desk.send(vec![commit]).1, Some(Gesture::Leave));
        let mut desk = Desk::shut();
        assert_eq!(desk.send(vec![text("é")]).1, Some(Gesture::Leave));

        // Un fichero que se trae encima la quita; soltado a ciegas, se
        // pierde.
        let mut desk = Desk::shut();
        let mut raw = RawInput {
            time: Some(1.0),
            dropped_files: vec![std::sync::Arc::new(Dropped)],
            ..Default::default()
        };
        assert_eq!(desk.guard.filter(&mut raw, LINK), Some(Gesture::Leave));
        assert!(raw.dropped_files.is_empty());

        // Una pestaña suelta tiene su ventana: ahí se sigue trabajando.
        let mut desk = Desk::shut();
        let events = vec![key(Key::A, true), text("a")];
        let mut raw = RawInput {
            viewport_id: ViewportId::from_hash_of("suelta"),
            time: Some(1.0),
            events: events.clone(),
            ..Default::default()
        };
        assert_eq!(desk.guard.filter(&mut raw, LINK), None);
        assert_eq!(raw.events, events);
    }
}
