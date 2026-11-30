//! Mantener viva la conexión: cada cuánto se manda un keepalive y cuántos
//! seguidos sin respuesta dan la conexión por perdida.
//!
//! - SSH (terminal, SFTP, saltos, túneles, panel de estado): el keepalive
//!   del propio protocolo (`keepalive@openssh.com`), que lleva russh. Se
//!   manda tras `interval` segundos sin recibir nada del servidor; cualquier
//!   cosa que llegue (también la respuesta) pone la cuenta a cero. Tras
//!   `max` seguidos sin respuesta, la conexión se cierra con un error y la
//!   reconexión automática salta como con cualquier corte.
//! - Telnet, VNC, RDP y FTP: el keepalive de TCP del sistema en el socket,
//!   con el mismo intervalo y el mismo número de pruebas.
//!
//! El valor general está en los ajustes; un equipo (o su carpeta) puede
//! tener el suyo. Nunca se usa el `inactivity_timeout` de russh: cuenta el
//! tiempo sin actividad *de la aplicación* (los keepalives no lo
//! reinician) y cerraría las sesiones que pasan un rato sin tráfico.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::model::Session;

/// Intervalo más largo que se admite, en segundos (una hora).
pub const MAX_INTERVAL: u32 = 3600;
/// Más keepalives sin respuesta que se admiten antes de dar por perdida la
/// conexión.
pub const MAX_UNANSWERED: u32 = 100;

/// Keepalive de una conexión.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keepalive {
    /// Segundos sin recibir nada tras los que se manda un keepalive
    /// (0 = no se manda).
    #[serde(rename = "cada")]
    pub interval: u32,
    /// Keepalives seguidos sin respuesta tras los que la conexión se da
    /// por perdida (0 = nunca: solo se mandan, para que la red no la olvide).
    #[serde(rename = "sin_respuesta")]
    pub max: u32,
}

impl Default for Keepalive {
    /// Lo de siempre: cada 30 s, y perdida tras 4 sin respuesta (unos dos
    /// minutos y medio sin recibir nada del servidor).
    fn default() -> Self {
        Self {
            interval: 30,
            max: 4,
        }
    }
}

impl Keepalive {
    /// Sin keepalive.
    pub const OFF: Self = Self {
        interval: 0,
        max: 0,
    };

    pub fn is_enabled(&self) -> bool {
        self.interval > 0
    }

    /// Lleva los valores a lo admitido (un fichero ajeno o editado a mano
    /// puede traer cualquier cosa).
    pub fn sanitized(self) -> Self {
        Self {
            interval: self.interval.min(MAX_INTERVAL),
            max: self.max.min(MAX_UNANSWERED),
        }
    }

    /// Intervalo de envío, si lo hay.
    pub fn period(&self) -> Option<Duration> {
        let k = self.sanitized();
        k.is_enabled()
            .then(|| Duration::from_secs(u64::from(k.interval)))
    }

    /// Cuánto tarda, como mucho, en darse por perdida una conexión que deja
    /// de contestar: `max` keepalives sin respuesta y el intervalo que se
    /// le deja al último para contestar. `None` si nunca se da por perdida.
    pub fn gives_up_after(&self) -> Option<Duration> {
        let k = self.sanitized();
        (k.is_enabled() && k.max > 0)
            .then(|| Duration::from_secs(u64::from(k.interval) * u64::from(k.max + 1)))
    }

    /// Configuración del cliente SSH (russh) con este keepalive.
    ///
    /// russh manda el keepalive tras `keepalive_interval` sin recibir nada
    /// y, en cada vencimiento, suma uno a la cuenta de los que no han
    /// tenido respuesta; la cierra cuando pasa de `keepalive_max` (0 =
    /// nunca). `inactivity_timeout` se deja siempre sin poner.
    pub fn ssh_config(&self) -> russh::client::Config {
        let k = self.sanitized();
        russh::client::Config {
            keepalive_interval: self.period(),
            keepalive_max: k.max as usize,
            inactivity_timeout: None,
            ..Default::default()
        }
    }

    /// Activa el keepalive de TCP del sistema en un socket ya conectado.
    /// Sin intervalo no toca nada (queda lo que traiga el sistema).
    pub fn apply_tcp(&self, stream: &tokio::net::TcpStream) -> std::io::Result<()> {
        let Some(period) = self.period() else {
            return Ok(());
        };
        let socket = socket2::SockRef::from(stream);
        let params = socket2::TcpKeepalive::new()
            .with_time(period)
            .with_interval(period);
        // Las pruebas sin respuesta antes de que el sistema dé la conexión
        // por perdida. (Sin cuenta propia, 0, se deja la del sistema.)
        let k = self.sanitized();
        let params = if k.max > 0 {
            params.with_retries(k.max)
        } else {
            params
        };
        socket.set_tcp_keepalive(&params)
    }
}

/// Valor general (el de los ajustes): intervalo y máximo.
static INTERVAL: AtomicU32 = AtomicU32::new(30);
static MAX: AtomicU32 = AtomicU32::new(4);

/// Pone en vigor el keepalive general (el de los ajustes). Lo usan las
/// conexiones que se abran a partir de ahora.
pub fn set(keepalive: Keepalive) {
    let k = keepalive.sanitized();
    INTERVAL.store(k.interval, Ordering::Relaxed);
    MAX.store(k.max, Ordering::Relaxed);
}

/// El keepalive general en vigor.
pub fn current() -> Keepalive {
    Keepalive {
        interval: INTERVAL.load(Ordering::Relaxed),
        max: MAX.load(Ordering::Relaxed),
    }
}

/// El keepalive de un equipo: el suyo (o el de su carpeta, ya resuelto en
/// la sesión) o, si no tiene, el general.
pub fn for_session(session: &Session) -> Keepalive {
    session
        .keepalive
        .map(Keepalive::sanitized)
        .unwrap_or_else(current)
}

/// Lo último que ha mandado la shell del servidor (unos cientos de bytes),
/// para reconocer por qué terminó.
#[derive(Default)]
pub struct OutputTail(Vec<u8>);

/// Cuánto se guarda de lo último.
const TAIL: usize = 512;

impl OutputTail {
    pub fn push(&mut self, data: &[u8]) {
        let data = &data[data.len().saturating_sub(TAIL)..];
        self.0.extend_from_slice(data);
        let excess = self.0.len().saturating_sub(TAIL);
        self.0.drain(..excess);
    }

    /// La shell se despidió por inactividad: el «timed out waiting for
    /// input: auto-logout» de bash (variable TMOUT) o el «auto-logout» de
    /// tcsh (variable autologout). Es lo que escriben esos programas: no se
    /// traduce. (Basta con que esté entre lo último: es solo una
    /// explicación.)
    pub fn idle_logout(&self) -> bool {
        String::from_utf8_lossy(&self.0)
            .to_lowercase()
            .contains("auto-logout")
    }
}

#[cfg(test)]
mod tests;
