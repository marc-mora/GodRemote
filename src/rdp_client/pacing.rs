//! Ritmo al que se envía la entrada (teclado y ratón) al servidor.
//!
//! Windows pierde pulsaciones si le llegan demasiadas de golpe: en la
//! primera prueba contra un Windows Server 2025, de las órdenes tecleadas de
//! una vez (de 170 a 300 eventos de teclado en un solo PDU) solo llegaba
//! una parte, unos 100 eventos (la cola de teclado de Windows es de 100), y
//! con ellos se ejecutaban órdenes cortadas por la mitad o se quedaba Mayús
//! pulsada. Aquí la entrada se trocea en PDUs pequeños ([`CHUNK`]) y, si hay
//! ráfaga, se espera entre uno y otro ([`GAP`] por cada [`CHUNK`] eventos):
//! al teclear a mano nunca se nota.
//!
//! Mientras la sesión no está activa (el servidor ha enviado un Deactivate
//! All y está renegociando las capacidades) no se envía nada: lo que le
//! llegue entretanto lo descarta sin avisar. La entrada espera en la cola y
//! sale al reactivarse.
//!
//! Además, tras anunciar al remoto el texto del portapapeles local (lo que
//! hace la interfaz justo antes de reenviar Ctrl+V) la entrada que sigue
//! espera a que el remoto lo acepte (Format List Response, MS-RDPECLIP
//! 2.2.3.2), como mucho [`CLIPBOARD_HOLD`]: si no, el Ctrl+V llega antes que
//! el portapapeles nuevo y se pega lo de antes.
//!
//! Aquí solo está la decisión (sin relojes ni red, para poder probarla); el
//! bucle de la sesión pone la hora y hace el envío.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use ironrdp_pdu::input::fast_path::FastPathInputEvent;

/// Eventos de entrada que van como mucho en un mismo PDU.
pub(super) const CHUNK: usize = 16;
/// Pausa por cada [`CHUNK`] eventos enviados (unos 1300 eventos por
/// segundo: 650 caracteres).
pub(super) const GAP: Duration = Duration::from_millis(12);
/// Lo más que espera la entrada a que el remoto acepte el portapapeles.
pub(super) const CLIPBOARD_HOLD: Duration = Duration::from_secs(1);

#[derive(Debug)]
enum Item {
    Event(FastPathInputEvent),
    /// Lo que viene detrás espera a que el remoto conteste a la lista de
    /// formatos número `list` (o a que llegue `until`).
    Barrier {
        list: u64,
        until: Instant,
    },
}

/// Cola de la entrada pendiente de enviar.
#[derive(Debug)]
pub(super) struct InputPacer {
    queue: VecDeque<Item>,
    /// Antes de esto no se envía nada más (ritmo de las ráfagas).
    ready_at: Option<Instant>,
    /// Listas de formatos que el remoto ha contestado.
    answered: u64,
    /// La sesión está activa: si no, el servidor descartaría la entrada.
    active: bool,
}

impl Default for InputPacer {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            ready_at: None,
            answered: 0,
            active: true,
        }
    }
}

impl InputPacer {
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// Añade eventos al final de la cola.
    pub(super) fn push(&mut self, events: impl IntoIterator<Item = FastPathInputEvent>) {
        self.queue.extend(events.into_iter().map(Item::Event));
    }

    /// Añade eventos al principio de la cola, delante de lo que espere: es
    /// lo que pone al día al servidor en cuanto se activa la sesión.
    pub(super) fn push_front(&mut self, events: Vec<FastPathInputEvent>) {
        for event in events.into_iter().rev() {
            self.queue.push_front(Item::Event(event));
        }
    }

    /// La sesión está activa (o ha dejado de estarlo): mientras no lo esté,
    /// la entrada espera en la cola.
    pub(super) fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    /// Lo que se añada a partir de ahora espera a que el remoto conteste a
    /// la lista de formatos número `list` (las listas se cuentan desde 1),
    /// como mucho hasta `until`.
    pub(super) fn hold_for_clipboard(&mut self, list: u64, until: Instant) {
        self.queue.push_back(Item::Barrier { list, until });
    }

    /// El remoto ha contestado ya a `answered` listas de formatos.
    pub(super) fn clipboard_answered(&mut self, answered: u64) {
        self.answered = self.answered.max(answered);
    }

    /// Se tira lo pendiente (la sesión se cierra).
    pub(super) fn clear(&mut self) {
        self.queue.clear();
    }

    /// La sesión está activa y no espera nada en la cola: lo que se añada
    /// ahora es lo siguiente que sale.
    pub(super) fn is_idle(&self) -> bool {
        self.active && self.queue.is_empty()
    }

    /// ¿Bloquea esto lo que viene detrás?
    fn blocks(&self, item: &Item, now: Instant) -> bool {
        matches!(item, Item::Barrier { list, until } if *list > self.answered && now < *until)
    }

    /// Lo siguiente que toca enviar ya, si hay algo.
    pub(super) fn next(&mut self, now: Instant) -> Option<Vec<FastPathInputEvent>> {
        if !self.active {
            return None;
        }
        // Las esperas ya cumplidas (o vencidas) se quitan de delante.
        while let Some(front) = self.queue.front() {
            match front {
                Item::Event(_) => break,
                item if self.blocks(item, now) => return None,
                Item::Barrier { list, .. } => {
                    if *list > self.answered && super::tracing() {
                        eprintln!(
                            "[rdp] el remoto no contestó a tiempo a la lista de formatos \
                             {list}: la entrada sigue sin esperar más"
                        );
                    }
                    self.queue.pop_front();
                }
            }
        }
        self.queue.front()?;
        if self.ready_at.is_some_and(|at| now < at) {
            return None;
        }
        let mut chunk = Vec::with_capacity(CHUNK);
        while chunk.len() < CHUNK {
            match self.queue.front() {
                Some(Item::Event(_)) => {
                    let Some(Item::Event(event)) = self.queue.pop_front() else {
                        unreachable!()
                    };
                    chunk.push(event);
                }
                _ => break,
            }
        }
        // El ritmo medio se mantiene en CHUNK eventos por GAP: lo poco (una
        // tecla) casi no espera, una ráfaga va a trozos.
        let pause = GAP.mul_f64(chunk.len() as f64 / CHUNK as f64);
        self.ready_at = Some(now + pause);
        Some(chunk)
    }

    /// Cuándo volver a mirar ([`Self::next`]) si no pasa nada antes. `None`:
    /// no hay nada pendiente.
    pub(super) fn deadline(&self, now: Instant) -> Option<Instant> {
        if !self.active {
            return None;
        }
        for item in &self.queue {
            match item {
                Item::Barrier { list, until } if *list > self.answered => return Some(*until),
                Item::Barrier { .. } => {}
                Item::Event(_) => {
                    return Some(self.ready_at.map_or(now, |at| at.max(now)));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use ironrdp_pdu::input::fast_path::KeyboardFlags;

    use super::*;

    fn key(code: u8) -> FastPathInputEvent {
        FastPathInputEvent::KeyboardEvent(KeyboardFlags::empty(), code)
    }

    fn keys(range: std::ops::Range<u8>) -> Vec<FastPathInputEvent> {
        range.map(key).collect()
    }

    #[test]
    fn a_few_events_go_at_once() {
        let mut pacer = InputPacer::new();
        let now = Instant::now();
        assert_eq!(pacer.deadline(now), None);
        assert_eq!(pacer.next(now), None);
        pacer.push(keys(0..2));
        assert_eq!(pacer.deadline(now), Some(now));
        assert!(!pacer.is_idle());
        assert_eq!(pacer.next(now), Some(keys(0..2)));
        assert_eq!(pacer.deadline(now), None);
        assert!(pacer.is_idle());
        // Otra tecla un poco después tampoco espera.
        let later = now + GAP;
        pacer.push(keys(2..4));
        assert_eq!(pacer.next(later), Some(keys(2..4)));
    }

    #[test]
    fn a_burst_goes_in_small_spaced_pieces_and_in_order() {
        let mut pacer = InputPacer::new();
        let start = Instant::now();
        let total = CHUNK as u8 * 3 + 5;
        pacer.push(keys(0..total));
        let mut sent = Vec::new();
        let mut now = start;
        let mut pieces = 0;
        while let Some(at) = pacer.deadline(now) {
            // Antes de su hora no sale nada.
            if at > now {
                assert_eq!(pacer.next(now), None);
            }
            now = at;
            let piece = pacer.next(now).expect("a su hora sale");
            assert!(piece.len() <= CHUNK);
            sent.extend(piece);
            pieces += 1;
        }
        assert_eq!(sent, keys(0..total));
        assert_eq!(pieces, 4);
        // Tres trozos llenos y uno corto: tres pausas enteras entre ellos.
        assert!(now - start >= GAP * 3, "{:?}", now - start);
        assert!(now - start < GAP * 4, "{:?}", now - start);
    }

    #[test]
    fn nothing_is_sent_while_the_session_is_not_active() {
        let mut pacer = InputPacer::new();
        let now = Instant::now();
        pacer.push(keys(0..2));
        // El servidor renegocia las capacidades: lo pendiente espera (y el
        // bucle de la sesión no tiene por qué despertar a mirarlo).
        pacer.set_active(false);
        assert_eq!(pacer.deadline(now), None);
        assert_eq!(pacer.next(now), None);
        assert!(!pacer.is_idle());
        pacer.push(keys(2..4));
        assert_eq!(pacer.next(now), None);
        // Al reactivarse sale todo, y lo que pone al día al servidor va
        // delante de lo que estaba esperando.
        pacer.set_active(true);
        pacer.push_front(keys(100..102));
        assert_eq!(pacer.deadline(now), Some(now));
        assert_eq!(pacer.next(now), Some([keys(100..102), keys(0..4)].concat()));
    }

    #[test]
    fn input_after_a_clipboard_announcement_waits_for_the_answer() {
        let mut pacer = InputPacer::new();
        let now = Instant::now();
        // Lo de antes del anuncio sale; lo de después (el Ctrl+V) espera.
        pacer.push(keys(0..2));
        pacer.hold_for_clipboard(1, now + CLIPBOARD_HOLD);
        pacer.push(keys(10..14));
        assert_eq!(pacer.next(now), Some(keys(0..2)));
        let soon = now + GAP;
        assert_eq!(pacer.next(soon), None);
        assert_eq!(pacer.deadline(soon), Some(now + CLIPBOARD_HOLD));
        // Una respuesta a una lista anterior no basta.
        pacer.clipboard_answered(0);
        assert_eq!(pacer.next(soon), None);
        // La suya, sí.
        pacer.clipboard_answered(1);
        assert_eq!(pacer.deadline(soon), Some(soon));
        assert_eq!(pacer.next(soon), Some(keys(10..14)));

        // Si el remoto no contesta, se espera como mucho CLIPBOARD_HOLD.
        let later = soon + GAP * 10;
        pacer.hold_for_clipboard(2, later + CLIPBOARD_HOLD);
        pacer.push(keys(20..22));
        assert_eq!(pacer.next(later), None);
        assert_eq!(pacer.next(later + CLIPBOARD_HOLD), Some(keys(20..22)));
        assert_eq!(pacer.deadline(later + CLIPBOARD_HOLD), None);

        // Y cerrar la sesión tira lo pendiente.
        pacer.hold_for_clipboard(3, later + CLIPBOARD_HOLD * 3);
        pacer.push(keys(30..31));
        pacer.clear();
        assert_eq!(pacer.deadline(later), None);
    }
}
