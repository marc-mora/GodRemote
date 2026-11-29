//! Cambio de tamaño en caliente del escritorio remoto: cuándo, y qué tamaño,
//! pedir al servidor por el canal «Display Control» (MS-RDPEDISP).
//!
//! La interfaz avisa del espacio de la pestaña cada vez que cambia: a cada
//! píxel mientras se arrastra el borde de la ventana. Aquí se espera a que
//! deje de cambiar ([`SETTLE`]) y entonces se pide, una sola vez, el tamaño
//! que toca. El servidor contesta con la secuencia de desactivación y
//! reactivación de la sesión, ya con el escritorio nuevo.
//!
//! Aquí solo está la decisión (sin relojes ni red, para poder probarla); el
//! bucle de la sesión pone la hora y hace el envío.

use std::time::{Duration, Instant};

/// Lo que debe llevar quieto el tamaño de la pestaña antes de pedirlo.
pub(super) const SETTLE: Duration = Duration::from_millis(350);

/// Tamaño que se puede pedir para un espacio de `width`×`height` píxeles.
///
/// El protocolo exige entre 200 y 8192 píxeles por lado y un ancho par
/// (MS-RDPEDISP 2.2.2.2.1); aquí el ancho es, además, múltiplo de 4, igual
/// que el que se pide al conectar. Siempre se redondea hacia abajo: la
/// imagen nunca debe salir mayor que su sitio (habría que reducirla y se
/// vería borrosa).
pub(super) fn fit(width: u32, height: u32) -> (u16, u16) {
    let side = |value: u32| value.clamp(u32::from(super::MIN_SIZE), u32::from(super::MAX_SIZE));
    // Tras recortar a 8192 los dos lados caben en 16 bits.
    super::clamp_size((side(width) as u16, side(height) as u16))
}

/// Seguimiento del tamaño que quiere la pestaña frente al que tiene el
/// escritorio remoto.
#[derive(Debug)]
pub(super) struct ResizeTracker {
    /// Tamaño actual del escritorio remoto.
    current: (u16, u16),
    /// Lo que quiere la pestaña, ya ajustado, y desde cuándo.
    wanted: Option<((u16, u16), Instant)>,
    /// Último tamaño pedido al servidor. Si el servidor no lo concede (o
    /// concede otro) no se le insiste: solo se vuelve a pedir cuando la
    /// pestaña quiere otra cosa.
    requested: Option<(u16, u16)>,
}

impl ResizeTracker {
    pub(super) fn new(current: (u16, u16)) -> Self {
        Self {
            current,
            wanted: None,
            requested: None,
        }
    }

    /// La pestaña ofrece ahora este espacio.
    pub(super) fn want(&mut self, width: u32, height: u32, now: Instant) {
        let size = fit(width, height);
        // Solo un cambio de verdad reinicia la espera.
        if self.wanted.is_none_or(|(wanted, _)| wanted != size) {
            self.wanted = Some((size, now));
        }
    }

    /// El servidor ha (re)activado la sesión con este tamaño.
    pub(super) fn applied(&mut self, size: (u16, u16)) {
        self.current = size;
    }

    /// Lo que habría que pedir, si hay algo pendiente, y a partir de cuándo.
    fn pending(&self) -> Option<((u16, u16), Instant)> {
        let (size, since) = self.wanted?;
        (size != self.current && self.requested != Some(size)).then_some((size, since + SETTLE))
    }

    /// Cuándo hay que volver a mirar ([`Self::due`]) si no pasa nada antes.
    /// `None`: no hay nada pendiente o ya ha vencido la espera (y solo falta
    /// que el canal esté listo, que es algo que llega del servidor).
    pub(super) fn deadline(&self, now: Instant) -> Option<Instant> {
        self.pending().map(|(_, at)| at).filter(|at| *at > now)
    }

    /// El tamaño que hay que pedir ya, si toca. `ready` dice si el canal
    /// «Display Control» está abierto y con las capacidades del servidor:
    /// mientras no lo esté, la petición queda pendiente. Lo que devuelve se
    /// da por pedido.
    pub(super) fn due(&mut self, now: Instant, ready: bool) -> Option<(u16, u16)> {
        let (size, at) = self.pending()?;
        if !ready || now < at {
            return None;
        }
        self.requested = Some(size);
        Some(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    #[test]
    fn sizes_respect_the_protocol_limits() {
        // Ancho par (aquí múltiplo de 4), siempre hacia abajo.
        assert_eq!(fit(1280, 720), (1280, 720));
        assert_eq!(fit(1283, 721), (1280, 721));
        assert_eq!(fit(1281, 999), (1280, 999));
        // Mínimos y máximos del protocolo.
        assert_eq!(fit(0, 0), (200, 200));
        assert_eq!(fit(150, 4000), (200, 4000));
        assert_eq!(fit(9000, 10_000), (8192, 8192));
        assert_eq!(fit(u32::MAX, u32::MAX), (8192, 8192));
        for width in 190..2100 {
            let (w, h) = fit(width, 600);
            assert!(w % 2 == 0 && (200..=8192).contains(&w), "{width} → {w}");
            assert!(u32::from(w) <= width.max(200) && h == 600);
        }
    }

    #[test]
    fn a_resize_is_requested_once_the_size_settles() {
        let t0 = Instant::now();
        let mut tracker = ResizeTracker::new((1024, 768));
        // Sin nada que pedir no hay nada que esperar.
        assert_eq!(tracker.deadline(t0), None);
        assert_eq!(tracker.due(t0, true), None);
        // El mismo tamaño que ya hay: tampoco.
        tracker.want(1024, 768, t0);
        assert_eq!(tracker.due(t0 + SETTLE * 2, true), None);

        // Se arrastra el borde: un aviso cada pocos milisegundos. Mientras
        // siga cambiando no se pide nada.
        let mut now = t0;
        for step in 0..50u32 {
            now = t0 + ms(u64::from(step) * 20);
            tracker.want(1100 + step * 4, 800, now);
            assert_eq!(tracker.due(now, true), None, "paso {step}");
            assert_eq!(tracker.deadline(now), Some(now + SETTLE));
        }
        // Avisos repetidos con el mismo tamaño no alargan la espera.
        tracker.want(1296, 800, now + ms(100));
        assert_eq!(tracker.deadline(now + ms(100)), Some(now + SETTLE));
        assert_eq!(tracker.due(now + SETTLE - ms(1), true), None);
        // Al asentarse, se pide una vez el último tamaño.
        assert_eq!(tracker.due(now + SETTLE, true), Some((1296, 800)));
        assert_eq!(tracker.due(now + SETTLE * 3, true), None);
        assert_eq!(tracker.deadline(now + SETTLE * 3), None);
        // El servidor lo concede: todo en su sitio.
        tracker.applied((1296, 800));
        assert_eq!(tracker.due(now + SETTLE * 4, true), None);

        // Volver al tamaño anterior es otra petición.
        let later = now + SETTLE * 10;
        tracker.want(1024, 768, later);
        assert_eq!(tracker.due(later + SETTLE, true), Some((1024, 768)));
    }

    #[test]
    fn requests_wait_for_the_channel_and_are_not_repeated() {
        let t0 = Instant::now();
        let mut tracker = ResizeTracker::new((1024, 768));
        tracker.want(1600, 901, t0);
        // El canal aún no está listo: queda pendiente, sin reloj que esperar
        // (lo que falta llegará del servidor).
        let late = t0 + SETTLE * 5;
        assert_eq!(tracker.due(late, false), None);
        assert_eq!(tracker.deadline(late), None);
        // En cuanto lo está, sale.
        assert_eq!(tracker.due(late, true), Some((1600, 901)));

        // El servidor impone otro tamaño (o ignora la petición): no se le
        // insiste con lo mismo…
        tracker.applied((1920, 1080));
        assert_eq!(tracker.due(late + SETTLE * 9, true), None);
        tracker.want(1600, 901, late + SETTLE * 9);
        assert_eq!(tracker.due(late + SETTLE * 20, true), None);
        // …pero si la pestaña cambia, se vuelve a pedir.
        let again = late + SETTLE * 30;
        tracker.want(1500, 900, again);
        assert_eq!(tracker.due(again + SETTLE, true), Some((1500, 900)));
        // Un tamaño que ajustado coincide con el del escritorio no se pide.
        tracker.applied((1500, 900));
        tracker.want(1502, 900, again + SETTLE * 2);
        assert_eq!(tracker.due(again + SETTLE * 9, true), None);
    }
}
