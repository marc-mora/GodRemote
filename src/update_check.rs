//! Aviso de versión nueva. Se pregunta a GitHub cuál es la última versión
//! publicada: una sola petición HTTPS sin cuerpo ni datos del usuario (a
//! través del proxy de salida, si lo hay), cuya respuesta es la redirección
//! a la página de esa versión. Si es más nueva que la que se está usando, la
//! barra de estado lo dice.
//!
//! Cuándo se pregunta: como mucho una vez al día. Al arrancar, si han pasado
//! 24 h desde la última consulta correcta, y también con la aplicación
//! abierta (se mira el reloj cada minuto, así que una que lleva días abierta
//! o vuelve de la suspensión pregunta cuando le toca). Si la consulta falla,
//! se reintenta antes: a los 15 minutos, a la hora y luego cada 6 horas. Con
//! la aplicación abierta se vuelve a leer `version.json` cada minuto: si otra
//! instancia (la portátil y la instalada comparten la carpeta de datos) ya
//! ha visto una versión nueva, esta también avisa. «Comprobar ahora» (en los
//! ajustes) y «Buscar actualizaciones» (en «Acerca de») preguntan en el acto.
//!
//! El certificado de github.com se comprueba con las autoridades de Mozilla
//! y con las del sistema: tras un proxy de empresa que inspecciona HTTPS
//! (con su autoridad instalada en el sistema) solo así se llega.
//!
//! Aquí solo se sabe qué versión hay. Bajarla, comprobarla e instalarla es
//! cosa de `crate::updater`, que se guía por lo que diga este aviso y usa la
//! misma clase de conexión ([`Https`]).
//!
//! Se puede desactivar en los ajustes, y solo existe en las ediciones
//! compiladas con `aviso-versiones` (la «SSH reforzada» no lo lleva: no hace
//! ninguna conexión que no se le pida).

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::i18n::tr;

#[cfg(feature = "aviso-versiones")]
mod roots;
#[cfg(test)]
mod tests;

/// ¿Lleva esta compilación el aviso de versiones?
pub const AVAILABLE: bool = cfg!(feature = "aviso-versiones");

/// Página que se abre desde el aviso.
pub const RELEASES_URL: &str = "https://github.com/marc-mora/GodRemote/releases/latest";
/// Página del proyecto.
pub const PROJECT_URL: &str = "https://github.com/marc-mora/GodRemote";

#[cfg(any(test, feature = "aviso-versiones"))]
const HOST: &str = "github.com";
#[cfg(any(test, feature = "aviso-versiones"))]
const PATH: &str = "/marc-mora/GodRemote/releases/latest";
/// Tiempo entre dos consultas correctas (segundos).
const INTERVAL: u64 = 24 * 3600;
/// Esperas tras uno, dos y tres o más fallos seguidos (segundos).
const RETRIES: [u64; 3] = [15 * 60, 3600, 6 * 3600];
/// Cada cuánto se mira el reloj y se vuelve a leer `version.json`.
const TICK: Duration = Duration::from_secs(60);
/// Si entre dos vueltas pasa bastante más que [`TICK`], el equipo estaba
/// suspendido (o el reloj ha saltado).
const SUSPEND_GAP: u64 = 5 * 60;
/// Al volver de la suspensión la red tarda un poco: se espera esto antes de
/// la consulta que tocara.
const RESUME_GRACE: u64 = 60;
/// Diferencia hacia atrás del reloj que no se tiene por un reloj atrasado
/// (véase `Record::is_due`).
const CLOCK_SLACK: u64 = 10 * 60;
/// Tamaño máximo de la cabecera de respuesta que se lee.
#[cfg(any(test, feature = "aviso-versiones"))]
const MAX_HEAD: usize = 16 * 1024;
/// Largo máximo del detalle de un fallo.
const MAX_DETAIL: usize = 300;

/// Función que despierta la interfaz (pide un repintado).
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Por qué no se pudo comprobar. Se guarda en `version.json` con un código
/// fijo (nunca el texto, que depende del idioma, ni datos del usuario).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// No se pudo abrir la conexión (sin red, nombre que no resuelve,
    /// cortafuegos…).
    Connect,
    /// El proxy de salida de los ajustes no dejó pasar.
    Proxy,
    /// El certificado lo firma una autoridad que no se conoce: lo típico
    /// tras un proxy de empresa que inspecciona HTTPS.
    UnknownIssuer,
    /// Otro problema con el certificado (caducado, de otro nombre…).
    Certificate,
    /// Fallo en la negociación TLS.
    Tls,
    /// No contestó a tiempo.
    Timeout,
    /// Contestó algo que no es la redirección esperada.
    Answer,
    /// Un código que esta versión no conoce (de otra más nueva).
    Other,
}

impl Reason {
    const ALL: [Reason; 8] = [
        Reason::Connect,
        Reason::Proxy,
        Reason::UnknownIssuer,
        Reason::Certificate,
        Reason::Tls,
        Reason::Timeout,
        Reason::Answer,
        Reason::Other,
    ];

    fn code(self) -> &'static str {
        match self {
            Reason::Connect => "conexion",
            Reason::Proxy => "proxy",
            Reason::UnknownIssuer => "autoridad",
            Reason::Certificate => "certificado",
            Reason::Tls => "tls",
            Reason::Timeout => "tiempo",
            Reason::Answer => "respuesta",
            Reason::Other => "otro",
        }
    }

    fn from_code(code: &str) -> Self {
        Reason::ALL
            .into_iter()
            .find(|reason| reason.code() == code)
            .unwrap_or(Reason::Other)
    }

    /// El motivo, para la línea de estado.
    pub fn describe(self) -> &'static str {
        match self {
            Reason::Connect => tr("no hay conexión con github.com"),
            Reason::Proxy => tr("el proxy de salida no dejó pasar la consulta"),
            Reason::UnknownIssuer => tr(
                "certificado no válido: emitido por una autoridad desconocida (¿un proxy de \
                 la empresa que inspecciona HTTPS?)",
            ),
            Reason::Certificate => tr("certificado no válido"),
            Reason::Tls => tr("fallo en la negociación TLS"),
            Reason::Timeout => tr("github.com no contestó a tiempo"),
            Reason::Answer => tr("github.com contestó algo inesperado"),
            Reason::Other => tr("error desconocido"),
        }
    }
}

/// Una consulta que no ha salido bien.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub reason: Reason,
    /// Lo técnico (el error del sistema, de TLS o la primera línea de la
    /// respuesta). Solo se guarda en memoria.
    pub detail: String,
}

impl Failed {
    pub(crate) fn new(reason: Reason, detail: impl AsRef<str>) -> Self {
        Self {
            reason,
            detail: clean(detail.as_ref(), MAX_DETAIL),
        }
    }
}

/// Texto de fuera (un error, una línea de la respuesta) en una línea,
/// sin caracteres de control y acotado.
pub(crate) fn clean(text: &str, max: usize) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(word.chars().filter(|c| !c.is_control()));
    }
    if out.chars().count() > max {
        out = out.chars().take(max).collect::<String>() + "…";
    }
    out
}

/// Lo que se recuerda entre arranques (y comparten todas las instancias que
/// usan la misma carpeta de datos). Las versiones antiguas solo conocen los
/// dos primeros campos y no se quejan de los demás.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Record {
    /// Cuándo se consultó bien por última vez (segundos desde 1970).
    #[serde(rename = "consultado")]
    checked: u64,
    /// La versión publicada más alta que se ha visto. Solo baja si se ha
    /// preguntado bastante después de verla ([`latest_of`]): es que se ha
    /// retirado. Una instancia que preguntó justo antes de publicarse una
    /// versión no borra lo que vio otra después.
    #[serde(rename = "ultima")]
    latest: String,
    /// Cuándo falló la última consulta (si es posterior a `checked`).
    #[serde(rename = "fallo")]
    failed: u64,
    /// Fallos seguidos desde la última consulta correcta.
    #[serde(rename = "fallos")]
    failures: u32,
    /// Código del motivo del último fallo ([`Reason`]).
    #[serde(rename = "motivo")]
    reason: String,
}

/// La mayor de dos versiones; lo que no es una versión no cuenta.
fn max_version(a: &str, b: &str) -> String {
    match (parse_version(a), parse_version(b)) {
        (Some(x), Some(y)) if y > x => b.trim().to_string(),
        (Some(_), _) => a.trim().to_string(),
        (None, Some(_)) => b.trim().to_string(),
        (None, None) => String::new(),
    }
}

/// La última versión, de dos consultas (cuándo y qué se vio en cada una). Si
/// son casi a la vez, la mayor; si no, la de después, aunque sea menor: es que
/// la otra se ha retirado.
fn latest_of(before: (u64, &str), after: (u64, &str)) -> String {
    let later = after.0.saturating_sub(before.0) > CLOCK_SLACK;
    if later && parse_version(after.1).is_some() {
        after.1.trim().to_string()
    } else {
        max_version(before.1, after.1)
    }
}

impl Record {
    fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    fn save(&self, path: &Path) {
        if let Ok(data) = serde_json::to_vec_pretty(self) {
            let _ = crate::paths::write_private(path, &data);
        }
    }

    /// El último fallo, si no ha habido una consulta correcta después:
    /// (cuándo, cuántos seguidos, por qué).
    fn failure(&self) -> Option<(u64, u32, Reason)> {
        (self.failed > self.checked).then(|| {
            (
                self.failed,
                self.failures.max(1),
                Reason::from_code(&self.reason),
            )
        })
    }

    /// Cuándo toca la próxima consulta automática.
    fn next_due(&self) -> u64 {
        match self.failure() {
            Some((at, failures, _)) => {
                let wait = RETRIES[(failures as usize - 1).min(RETRIES.len() - 1)];
                at.saturating_add(wait)
            }
            None if self.checked == 0 => 0,
            None => self.checked.saturating_add(INTERVAL),
        }
    }

    /// ¿Toca volver a preguntar?
    fn is_due(&self, now: u64) -> bool {
        // (Un reloj que ha ido hacia atrás no bloquea la consulta. Unos
        // minutos de diferencia no cuentan: otra instancia puede haber
        // escrito una consulta un instante posterior a la hora que se leyó,
        // y no por eso hay que volver a preguntar.)
        let back = |at: u64| at > now.saturating_add(CLOCK_SLACK);
        back(self.checked) || back(self.failed) || now >= self.next_due()
    }

    /// Junta lo que sabe otra copia (la del disco, que puede haber escrito
    /// otra instancia). Devuelve si ha cambiado algo.
    fn merge(&mut self, other: &Record) -> bool {
        let before = self.clone();
        let mine = (self.checked, self.latest.as_str());
        let theirs = (other.checked, other.latest.as_str());
        self.latest = if mine.0 <= theirs.0 {
            latest_of(mine, theirs)
        } else {
            latest_of(theirs, mine)
        };
        self.checked = self.checked.max(other.checked);
        if other.failed > self.failed {
            self.failed = other.failed;
            self.failures = other.failures;
            self.reason = other.reason.clone();
        }
        *self != before
    }

    /// Anota una consulta correcta.
    fn note_success(&mut self, now: u64, version: &str) {
        self.latest = latest_of((self.checked, &self.latest), (now, version));
        self.checked = now;
        self.failed = 0;
        self.failures = 0;
        self.reason.clear();
    }

    /// Anota un fallo.
    fn note_failure(&mut self, now: u64, reason: Reason) {
        let previous = self.failure().map_or(0, |(_, failures, _)| failures);
        // Una consulta correcta «en el futuro» es de cuando el reloj iba
        // adelantado: no cuenta (si no, con el reloj atrasado se volvería a
        // preguntar en cada vuelta mientras falle).
        if self.checked > now {
            self.checked = 0;
        }
        self.failed = now;
        self.failures = previous.saturating_add(1);
        self.reason = reason.code().to_string();
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `(mayor, menor, parche)` de «v1.2.3» o «1.2.3». Nada más se acepta: lo
/// que llega de fuera no debe poder colar otra cosa en el aviso.
pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let text = text.trim();
    let text = text.strip_prefix('v').unwrap_or(text);
    let mut parts = text.split('.');
    let mut next = || -> Option<u64> {
        let part = parts.next()?;
        (!part.is_empty() && part.len() <= 6 && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse().ok())?
    };
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

/// ¿Es `latest` una versión posterior a `current`?
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

/// La versión a la que redirige la respuesta de «última versión»:
/// `Location: https://github.com/…/releases/tag/v1.2.3`.
#[cfg(any(test, feature = "aviso-versiones"))]
fn version_from_response(head: &str) -> Option<String> {
    let mut lines = head.lines();
    let status = lines.next()?.split_whitespace().nth(1)?;
    if !matches!(status, "301" | "302" | "303" | "307" | "308") {
        return None;
    }
    let location = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("location")
            .then(|| value.trim())
    })?;
    let tag = location.rsplit_once("/releases/tag/")?.1;
    let (major, minor, patch) = parse_version(tag)?;
    Some(format!("{major}.{minor}.{patch}"))
}

/// Hace la pregunta por una conexión ya abierta y devuelve la versión.
#[cfg(any(test, feature = "aviso-versiones"))]
async fn ask<S>(stream: &mut S) -> Result<String, Failed>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let lost = |e: std::io::Error| Failed::new(Reason::Connect, e.to_string());
    let request = format!(
        "HEAD {PATH} HTTP/1.1\r\nHost: {HOST}\r\nUser-Agent: GodRemote/{}\r\n\
         Accept: */*\r\nConnection: close\r\n\r\n",
        env!("CARGO_PKG_VERSION")
    );
    stream.write_all(request.as_bytes()).await.map_err(lost)?;
    stream.flush().await.map_err(lost)?;
    let mut head = Vec::new();
    let mut chunk = [0u8; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < MAX_HEAD {
        match stream.read(&mut chunk).await.map_err(lost)? {
            0 => break,
            n => head.extend_from_slice(&chunk[..n]),
        }
    }
    let head = String::from_utf8_lossy(&head);
    version_from_response(&head).ok_or_else(|| {
        // Para el detalle, solo la primera línea («HTTP/1.1 403 Forbidden»).
        let status = head.lines().next().unwrap_or_default();
        let status: String = status
            .chars()
            .filter(|c| c.is_ascii_graphic() || *c == ' ')
            .collect();
        Failed::new(
            Reason::Answer,
            if status.trim().is_empty() {
                tr("respuesta vacía").to_string()
            } else {
                clean(&status, 80)
            },
        )
    })
}

/// Solo en compilaciones de depuración: a qué servidor preguntar y de cuál
/// bajar las versiones en lugar de github.com (`https://localhost:4443`),
/// para probar el recorrido entero sin salir del equipo.
#[cfg(all(debug_assertions, feature = "aviso-versiones"))]
pub const SERVER_ENV: &str = "GODREMOTE_PRUEBA_DESCARGAS";

/// El servidor al que se pregunta: github.com.
#[cfg(feature = "aviso-versiones")]
pub(crate) fn server() -> (String, u16) {
    #[cfg(debug_assertions)]
    if let Ok(address) = std::env::var(SERVER_ENV) {
        let (host, port) = address
            .strip_prefix("https://")
            .and_then(|rest| rest.trim_end_matches('/').rsplit_once(':'))
            .unwrap_or_else(|| panic!("{SERVER_ENV}: «{address}» no es https://equipo:puerto"));
        let port = port.parse().expect("el puerto es un número");
        return (host.to_string(), port);
    }
    (HOST.to_string(), 443)
}

/// Abre la conexión con `host:port`, por el proxy de salida si lo hay.
#[cfg(feature = "aviso-versiones")]
async fn dial(host: &str, port: u16) -> Result<tokio::net::TcpStream, Failed> {
    const DIAL: Duration = Duration::from_secs(10);
    crate::proxy::dial(host, port, false, DIAL)
        .await
        .map_err(|e| {
            let reason = if crate::proxy::proxy_for(host, false).is_some() {
                Reason::Proxy
            } else {
                Reason::Connect
            };
            Failed::new(reason, format!("{e:#}"))
        })
}

/// Lo que hace falta para hablar HTTPS: con qué autoridades se comprueba el
/// certificado del otro lado. Leerlas tarda un poco, así que se hace una vez
/// y vale para varias conexiones.
#[cfg(feature = "aviso-versiones")]
pub(crate) struct Https {
    config: Arc<tokio_rustls::rustls::ClientConfig>,
    /// Cuántas autoridades del sistema se usan (para contar un fallo).
    system: usize,
}

#[cfg(feature = "aviso-versiones")]
impl Https {
    pub(crate) async fn load() -> Result<Self, Failed> {
        use tokio_rustls::rustls;
        // Leer el almacén del sistema puede tardar (un fichero grande, el
        // llavero): fuera del hilo de tokio.
        let (roots, system) = tokio::task::spawn_blocking(roots::load)
            .await
            .map_err(|e| Failed::new(Reason::Tls, e.to_string()))?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| Failed::new(Reason::Tls, e.to_string()))?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(Self {
            config: Arc::new(config),
            system,
        })
    }

    /// Abre una conexión con `host:port` y comprueba su certificado.
    pub(crate) async fn connect(
        &self,
        host: &str,
        port: u16,
    ) -> Result<tokio_rustls::client::TlsStream<tokio::net::TcpStream>, Failed> {
        self.secure(host, dial(host, port).await?).await
    }

    /// Lo mismo, sobre una conexión ya abierta.
    async fn secure(
        &self,
        host: &str,
        tcp: tokio::net::TcpStream,
    ) -> Result<tokio_rustls::client::TlsStream<tokio::net::TcpStream>, Failed> {
        let name = tokio_rustls::rustls::pki_types::ServerName::try_from(host.to_string())
            .map_err(|e| Failed::new(Reason::Tls, e.to_string()))?;
        tokio_rustls::TlsConnector::from(self.config.clone())
            .connect(name, tcp)
            .await
            .map_err(|e| roots::failure(&e, self.system))
    }
}

/// Pregunta a `host:port` (en la aplicación, siempre github.com:443) cuál
/// es la última versión. Público solo para la prueba con un servidor TLS
/// propio.
#[cfg(feature = "aviso-versiones")]
#[doc(hidden)]
pub async fn query(host: &str, port: u16) -> Result<String, Failed> {
    const TOTAL: Duration = Duration::from_secs(20);
    let work = async {
        let tcp = dial(host, port).await?;
        let mut tls = Https::load().await?.secure(host, tcp).await?;
        ask(&mut tls).await
    };
    tokio::time::timeout(TOTAL, work)
        .await
        .map_err(|_| Failed::new(Reason::Timeout, ""))?
}

/// Una consulta en marcha.
type Query = Pin<Box<dyn Future<Output = Result<String, Failed>> + Send>>;
/// Quien hace la consulta (en las pruebas, uno de mentira).
type Fetch = Arc<dyn Fn() -> Query + Send + Sync>;
/// El reloj de pared, en segundos desde 1970 (en las pruebas, uno simulado).
type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

fn real_fetch() -> Fetch {
    Arc::new(|| -> Query {
        Box::pin(async {
            #[cfg(feature = "aviso-versiones")]
            {
                let (host, port) = server();
                query(&host, port).await
            }
            #[cfg(not(feature = "aviso-versiones"))]
            {
                Err(Failed::new(Reason::Other, ""))
            }
        })
    })
}

/// Lo que decide cada vuelta del bucle, sin reloj ni red (para probarlo).
#[derive(Debug, Default)]
struct Scheduler {
    /// Hora de la vuelta anterior.
    last_tick: Option<u64>,
    /// No preguntar por su cuenta antes de esto (tras la suspensión).
    hold_until: u64,
    /// Espera tras volver de la suspensión.
    grace: u64,
}

impl Scheduler {
    fn new(grace: u64) -> Self {
        Self {
            grace,
            ..Self::default()
        }
    }

    /// ¿Hay que preguntar ya? `manual`: lo ha pedido el usuario.
    fn should_ask(&mut self, now: u64, record: &Record, enabled: bool, manual: bool) -> bool {
        if let Some(last) = self.last_tick
            && now > last.saturating_add(TICK.as_secs() + SUSPEND_GAP)
        {
            // Vuelta de la suspensión (o de hibernar): la red puede no
            // estar aún.
            self.hold_until = now.saturating_add(self.grace);
        }
        self.last_tick = Some(now);
        manual || (enabled && now >= self.hold_until && record.is_due(now))
    }
}

/// Lo que comparten el bucle de fondo y la interfaz.
struct State {
    record: Record,
    /// El aviso está activado en los ajustes.
    enabled: bool,
    /// «Comprobar ahora» pendiente.
    manual: bool,
    /// Hay una consulta en marcha.
    checking: bool,
    /// Detalle del último fallo de esta ejecución.
    detail: Option<String>,
}

struct Shared {
    state: Mutex<State>,
    wake: tokio::sync::Notify,
    /// Hay un bucle que pregunta (edición completa, fuera de la prueba de
    /// arranque).
    running: bool,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Cómo está el aviso, para enseñarlo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    /// Esta edición pregunta (si no, no hay nada más que contar).
    pub available: bool,
    /// Hay una consulta en marcha.
    pub checking: bool,
    /// Última consulta correcta.
    pub checked: Option<u64>,
    /// La versión publicada más alta que se ha visto.
    pub latest: Option<String>,
    /// Esa versión, si es más nueva que la que se usa.
    pub newer: Option<String>,
    /// El último fallo, si no ha habido una consulta correcta después.
    pub failure: Option<FailureInfo>,
    /// Próxima consulta automática (con el aviso activado).
    pub next: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailureInfo {
    pub at: u64,
    pub reason: Reason,
    /// Solo si ha fallado en esta ejecución.
    pub detail: Option<String>,
    /// Fallos seguidos.
    pub count: u32,
}

/// El aviso: lo que se sabe de las consultas y el bucle que, cuando toca,
/// hace una nueva. Clonarlo da otro asa del mismo aviso.
#[derive(Clone)]
pub struct UpdateCheck {
    shared: Arc<Shared>,
}

static CURRENT: RwLock<Option<UpdateCheck>> = RwLock::new(None);

/// El aviso de la aplicación (para los ajustes).
pub fn current() -> Option<UpdateCheck> {
    CURRENT
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

impl UpdateCheck {
    /// Arranca el aviso de la aplicación. `enabled`: lo dicen los ajustes
    /// (se puede cambiar luego, véase [`Self::notice`]); con `allowed` a
    /// falso (la prueba de arranque) no se pregunta nunca nada.
    pub fn start(rt: &tokio::runtime::Handle, enabled: bool, allowed: bool, waker: Waker) -> Self {
        let check = Self::spawn(
            rt,
            Options {
                path: crate::paths::update_file(),
                enabled,
                run: AVAILABLE && allowed,
                tick: TICK,
                grace: RESUME_GRACE,
                clock: Arc::new(now),
                fetch: real_fetch(),
            },
            waker,
        );
        *CURRENT.write().unwrap_or_else(PoisonError::into_inner) = Some(check.clone());
        check
    }

    fn spawn(rt: &tokio::runtime::Handle, options: Options, waker: Waker) -> Self {
        let record = if options.run {
            Record::load(&options.path)
        } else {
            Record::default()
        };
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                record,
                enabled: options.enabled,
                manual: false,
                checking: false,
                detail: None,
            }),
            wake: tokio::sync::Notify::new(),
            running: options.run,
        });
        if options.run {
            rt.spawn(run(shared.clone(), options, waker));
        }
        Self { shared }
    }

    /// La versión publicada más nueva que esta, si se sabe de alguna y el
    /// aviso está activado. Se llama en cada fotograma con lo que digan los
    /// ajustes: así el bucle se entera de si se activa o se desactiva.
    pub fn notice(&self, enabled: bool) -> Option<String> {
        let mut state = self.shared.lock();
        if state.enabled != enabled {
            state.enabled = enabled;
            self.shared.wake.notify_one();
        }
        enabled
            .then(|| newer_than_running(&state.record.latest))
            .flatten()
    }

    /// Pregunta ya, sin esperar a que toque.
    pub fn check_now(&self) {
        let mut state = self.shared.lock();
        if self.shared.running && !state.checking {
            state.manual = true;
            // Se enseña ya, sin esperar a la vuelta del bucle.
            state.checking = true;
            self.shared.wake.notify_one();
        }
    }

    pub fn status(&self) -> Status {
        let state = self.shared.lock();
        let record = &state.record;
        let latest = parse_version(&record.latest).map(|_| record.latest.clone());
        Status {
            available: self.shared.running,
            checking: state.checking,
            checked: (record.checked > 0).then_some(record.checked),
            newer: newer_than_running(&record.latest),
            latest,
            failure: record.failure().map(|(at, count, reason)| FailureInfo {
                at,
                reason,
                detail: state.detail.clone(),
                count,
            }),
            next: (self.shared.running && state.enabled).then(|| record.next_due()),
        }
    }
}

fn newer_than_running(latest: &str) -> Option<String> {
    is_newer(latest, env!("CARGO_PKG_VERSION")).then(|| latest.trim().to_string())
}

/// Cómo se arranca el bucle (en las pruebas, con reloj y consulta propios).
struct Options {
    path: PathBuf,
    enabled: bool,
    /// Si es falso no hay bucle: no se pregunta nada.
    run: bool,
    tick: Duration,
    grace: u64,
    clock: Clock,
    fetch: Fetch,
}

/// El bucle de fondo: cada `tick` vuelve a leer `version.json` y, si toca
/// (o se ha pedido), pregunta.
async fn run(shared: Arc<Shared>, options: Options, waker: Waker) {
    let mut scheduler = Scheduler::new(options.grace);
    loop {
        // Lo que hayan visto otras instancias mientras tanto (y la hora,
        // después: lo escrito antes de leerla nunca es «del futuro»).
        let disk = Record::load(&options.path);
        let now = (options.clock)();
        let (ask, changed) = {
            let mut state = shared.lock();
            let changed = state.record.merge(&disk);
            let manual = std::mem::take(&mut state.manual);
            let ask = scheduler.should_ask(now, &state.record, state.enabled, manual);
            if ask {
                state.checking = true;
            }
            (ask, changed)
        };
        if changed || ask {
            waker();
        }
        if ask {
            let result = (options.fetch)().await;
            let now = (options.clock)();
            // Se vuelve a leer justo antes de escribir: otra instancia
            // puede haber escrito durante la consulta.
            // (Solo este bucle cambia `state.record`.)
            let mut record = Record::load(&options.path);
            record.merge(&shared.lock().record);
            match &result {
                Ok(version) => record.note_success(now, version),
                Err(failed) => record.note_failure(now, failed.reason),
            }
            record.save(&options.path);
            {
                let mut state = shared.lock();
                state.record = record;
                state.detail = result.err().map(|f| f.detail).filter(|d| !d.is_empty());
                state.checking = false;
            }
            waker();
        }
        tokio::select! {
            _ = tokio::time::sleep(options.tick) => {}
            _ = shared.wake.notified() => {}
        }
    }
}
