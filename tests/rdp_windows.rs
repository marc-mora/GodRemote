//! Prueba de extremo a extremo del cliente RDP integrado contra un Windows
//! de verdad: el servicio de Escritorio remoto de la propia máquina, por
//! `127.0.0.1:3389`. Los ejecutores `windows-latest` de GitHub Actions son
//! Windows Server y lo traen; el CI lo activa, pone una contraseña aleatoria
//! a la cuenta del ejecutor y lanza esta prueba con ella (véase
//! `.github/workflows/ci.yml`).
//!
//! Solo se ejecuta si están las variables de entorno:
//!
//! - `GODREMOTE_RDP_WINDOWS_USER` y `GODREMOTE_RDP_WINDOWS_PASSWORD`
//!   (obligatorias; sin ellas la prueba se omite sola);
//! - `GODREMOTE_RDP_WINDOWS_HOST` (por defecto `127.0.0.1`), `_PORT` (3389) y
//!   `_DOMAIN` (ninguno): para probar contra otro Windows;
//! - `GODREMOTE_RDP_WINDOWS_CAPTURAS`: carpeta donde dejar capturas PNG del
//!   escritorio remoto en cada fase (y al fallar);
//! - `GODREMOTE_RDP_WINDOWS_ESTRICTO=1`: las comprobaciones «extra» (las que
//!   dependen de cómo esté el escritorio del servidor: cuadro «Ejecutar»,
//!   PowerShell, el Explorador para pegar ficheros…) pasan a ser
//!   obligatorias.
//!
//! Lo que se exige siempre: conectar con autenticación de red (NLA), aceptar
//! el certificado por la vía normal de confianza, recibir un escritorio de
//! verdad, enviar ratón y teclado sin que la sesión se caiga, cambiar el
//! tamaño del escritorio sin reconectar (canal «Display Control») y que el
//! escritorio nuevo quede repintado entero (sin franjas negras), cambiar de
//! contraseña mala a buena con un mensaje claro, conectar con el sonido
//! activado y cerrar limpio.
//!
//! Va muy habladora a propósito (qué fase, qué negocia el servidor, qué
//! error exacto, la traza «[rdp] …» del propio cliente): nadie puede
//! depurarla en un Windows a mano, así que un fallo en el CI debe entenderse
//! leyendo el registro y las capturas (`paso-NN-…` enseña qué se tecleó en
//! el cuadro «Ejecutar» y qué pasó después).
#![cfg(all(windows, feature = "rdp-integrado"))]

mod common;

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use common::{Answers, answers, prompter};
use godremote::desktop::files::{FileEvent, FileOrder, RemoteFiles};
use godremote::desktop::typing::{TypedText, TypingEvent};
use godremote::desktop::{
    DesktopBackend, DesktopEvent, DesktopInput, KeyCode, MouseButton, SharedFrame,
};
use godremote::model::{Protocol, Session};
use godremote::{paths, rdp_client};
use sha2::{Digest, Sha256};

const ENV_USER: &str = "GODREMOTE_RDP_WINDOWS_USER";
const ENV_PASSWORD: &str = "GODREMOTE_RDP_WINDOWS_PASSWORD";
const ENV_HOST: &str = "GODREMOTE_RDP_WINDOWS_HOST";
const ENV_PORT: &str = "GODREMOTE_RDP_WINDOWS_PORT";
const ENV_DOMAIN: &str = "GODREMOTE_RDP_WINDOWS_DOMAIN";
const ENV_SHOTS: &str = "GODREMOTE_RDP_WINDOWS_CAPTURAS";
const ENV_STRICT: &str = "GODREMOTE_RDP_WINDOWS_ESTRICTO";

/// Tamaño de escritorio que se pide al conectar.
const FIRST_SIZE: (u16, u16) = (1024, 768);
/// Lo que puede tardar Windows en iniciar la sesión y pintar el escritorio.
const LOGON_PATIENCE: Duration = Duration::from_secs(180);
/// Margen para lo demás (la máquina del CI puede ir cargada).
const PATIENCE: Duration = Duration::from_secs(60);
/// Colores distintos que debe tener, como poco, un escritorio de verdad (el
/// mismo criterio que la prueba de arranque de la aplicación).
const MIN_COLORS: usize = 8;

/// Anota una línea en el registro, con el tiempo desde el principio.
fn say(text: impl AsRef<str>) {
    static START: OnceLock<Instant> = OnceLock::new();
    let elapsed = START.get_or_init(Instant::now).elapsed().as_secs_f64();
    eprintln!("[rdp-windows +{elapsed:7.2}s] {}", text.as_ref());
}

fn phase(number: u32, title: &str) {
    say(format!("════ FASE {number}: {title} ════"));
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// Aviso que GitHub Actions enseña en el resumen de la ejecución.
fn annotate(kind: &str, text: &str) {
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        println!("::{kind} title=Cliente RDP contra Windows::{text}");
    }
}

// ---------------------------------------------------------------------------
// Imagen del escritorio remoto
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
struct FrameStats {
    width: u32,
    height: u32,
    /// Colores distintos en una muestra de la imagen (como mucho 256).
    colors: usize,
    /// Fracción de píxeles de la muestra que no son negros.
    lit: f64,
    /// Resumen del contenido: cambia si cambia la imagen.
    digest: u64,
}

impl FrameStats {
    /// ¿Es un escritorio de verdad, y no una imagen vacía o de un color?
    fn is_desktop(&self) -> bool {
        self.width > 0 && self.height > 0 && self.colors >= MIN_COLORS && self.lit > 0.05
    }
}

impl std::fmt::Display for FrameStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}×{}, {} colores distintos, {:.0} % de píxeles no negros",
            self.width,
            self.height,
            self.colors,
            self.lit * 100.0
        )
    }
}

fn frame_stats(frame: &SharedFrame) -> FrameStats {
    let fb = frame.lock().unwrap_or_else(|e| e.into_inner());
    let mut seen: Vec<[u8; 3]> = Vec::new();
    let (mut lit, mut total) = (0usize, 0usize);
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    // Una muestra basta, y evita recorrer millones de píxeles.
    for px in fb.pixels.chunks_exact(4).step_by(7) {
        let rgb = [px[0], px[1], px[2]];
        total += 1;
        if rgb.iter().any(|c| *c > 16) {
            lit += 1;
        }
        for byte in rgb {
            digest = (digest ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        if seen.len() < 256 && !seen.contains(&rgb) {
            seen.push(rgb);
        }
    }
    FrameStats {
        width: fb.width(),
        height: fb.height(),
        colors: seen.len(),
        lit: lit as f64 / total.max(1) as f64,
        digest,
    }
}

/// Un punto de la imagen «encendido» (no negro) tiene algún canal de su color
/// medio por encima de esto. Las franjas sin repintar que dejó el primer
/// cambio de tamaño contra Windows eran gris casi negro (16, 20, 16).
const LIT_LEVEL: u8 = 48;

/// Puntos que se miran para saber si queda algo sin repintar, en fracciones
/// del ancho y del alto: las cuatro esquinas, el centro, el centro de arriba
/// y la franja derecha (la que solo existe al ensanchar el escritorio).
const PROBES: [(&str, f64, f64); 8] = [
    ("arriba-izquierda", 0.02, 0.02),
    ("arriba-centro", 0.5, 0.02),
    ("arriba-derecha", 0.98, 0.02),
    ("centro", 0.5, 0.5),
    ("franja-derecha-alta", 0.9, 0.3),
    ("franja-derecha-baja", 0.9, 0.7),
    ("abajo-izquierda", 0.02, 0.98),
    ("abajo-derecha", 0.98, 0.98),
];

/// Color medio (RGB) de un cuadradito de 7×7 alrededor de cada sonda.
fn probe_colors(frame: &SharedFrame) -> Vec<[u8; 3]> {
    let fb = frame.lock().unwrap_or_else(|e| e.into_inner());
    let (width, height) = (fb.width() as i64, fb.height() as i64);
    PROBES
        .iter()
        .map(|(_, fx, fy)| {
            if width == 0 || height == 0 {
                return [0; 3];
            }
            let (cx, cy) = ((fx * width as f64) as i64, (fy * height as f64) as i64);
            let mut sum = [0u64; 3];
            let mut n = 0u64;
            for y in (cy - 3)..=(cy + 3) {
                for x in (cx - 3)..=(cx + 3) {
                    if (0..width).contains(&x) && (0..height).contains(&y) {
                        let at = ((y * width + x) * 4) as usize;
                        for (channel, total) in sum.iter_mut().enumerate() {
                            *total += u64::from(fb.pixels[at + channel]);
                        }
                        n += 1;
                    }
                }
            }
            sum.map(|total| (total / n.max(1)) as u8)
        })
        .collect()
}

fn lit(color: [u8; 3]) -> bool {
    color.iter().any(|c| *c > LIT_LEVEL)
}

/// Las sondas, con su color y si están encendidas, para el registro.
fn describe_probes(colors: &[[u8; 3]]) -> String {
    PROBES
        .iter()
        .zip(colors)
        .map(|((name, _, _), color)| {
            format!(
                "{name} {color:?}{}",
                if lit(*color) { "" } else { " NEGRO" }
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Guarda la imagen remota como PNG en la carpeta de capturas.
fn screenshot(frame: &SharedFrame, dir: &Path, name: &str) {
    let fb = frame.lock().unwrap_or_else(|e| e.into_inner());
    let path = dir.join(format!("{name}.png"));
    if fb.width() == 0 || fb.height() == 0 {
        say(format!("captura {name}: no hay imagen que guardar"));
        return;
    }
    match image::save_buffer(
        &path,
        &fb.pixels,
        fb.width(),
        fb.height(),
        image::ColorType::Rgba8,
    ) {
        Ok(()) => say(format!("captura guardada: {}", path.display())),
        Err(e) => say(format!("no se pudo guardar {}: {e}", path.display())),
    }
}

/// Si la prueba falla (pánico) con una sesión abierta, deja una captura de
/// lo último que se vio: suele explicar el fallo mejor que el mensaje.
struct ShotOnPanic {
    frame: SharedFrame,
    dir: PathBuf,
    name: &'static str,
}

impl Drop for ShotOnPanic {
    fn drop(&mut self) {
        if std::thread::panicking() {
            say(format!(
                "FALLO con la sesión «{}» abierta; última imagen: {}",
                self.name,
                frame_stats(&self.frame)
            ));
            screenshot(&self.frame, &self.dir, &format!("fallo-{}", self.name));
        }
    }
}

// ---------------------------------------------------------------------------
// Sesión vigilada
// ---------------------------------------------------------------------------

/// Una sesión del cliente y todo lo que ha ido avisando.
struct Watch {
    name: &'static str,
    backend: DesktopBackend,
    status: Vec<String>,
    /// Claves del baúl que la sesión pidió guardar, con su valor.
    saved: Vec<(String, String)>,
    /// Textos llegados del portapapeles remoto.
    clipboard: Vec<String>,
    /// Avisos de ficheros por el portapapeles.
    files: Vec<FileEvent>,
    /// Textos de «Teclear» que ha terminado de teclear.
    typed: usize,
    connected: bool,
    /// `Some(error)` cuando la sesión ha terminado.
    closed: Option<Option<String>>,
    _shot: ShotOnPanic,
}

impl Watch {
    fn new(name: &'static str, backend: DesktopBackend, shots: &Path) -> Self {
        let _shot = ShotOnPanic {
            frame: backend.frame.clone(),
            dir: shots.to_path_buf(),
            name,
        };
        Self {
            name,
            backend,
            status: vec![],
            saved: vec![],
            clipboard: vec![],
            files: vec![],
            typed: 0,
            connected: false,
            closed: None,
            _shot,
        }
    }

    fn note(&mut self, event: DesktopEvent) {
        match event {
            DesktopEvent::Status(text) => {
                say(format!("[{}] estado: {text}", self.name));
                self.status.push(text);
            }
            DesktopEvent::Connected => {
                say(format!("[{}] SESIÓN ESTABLECIDA", self.name));
                self.connected = true;
            }
            DesktopEvent::ClipboardText(text) => {
                say(format!(
                    "[{}] portapapeles remoto ({} caracteres): {text:?}",
                    self.name,
                    text.chars().count()
                ));
                self.clipboard.push(text);
            }
            DesktopEvent::SaveSecrets(secrets) => {
                // (Nunca se anotan los valores.)
                let keys: Vec<&str> = secrets.iter().map(|(key, _)| key.as_str()).collect();
                say(format!("[{}] pide guardar en el baúl: {keys:?}", self.name));
                self.saved.extend(secrets);
            }
            DesktopEvent::Closed(error) => {
                say(format!("[{}] SESIÓN CERRADA; error: {error:?}", self.name));
                self.closed = Some(error);
            }
            DesktopEvent::Files(event) => {
                // (El progreso, solo de vez en cuando: sale muchas veces.)
                if !matches!(event, FileEvent::Progress(Some(_))) {
                    say(format!("[{}] ficheros: {event:?}", self.name));
                }
                self.files.push(event);
            }
            DesktopEvent::Typing(event) => {
                if let TypingEvent::Finished { missing } = event {
                    say(format!(
                        "[{}] ha terminado de teclear (le ha faltado algo: {missing})",
                        self.name
                    ));
                    self.typed += 1;
                }
            }
            _ => say(format!("[{}] (otro aviso de la sesión)", self.name)),
        }
    }

    /// Atiende los avisos de la sesión durante `time`.
    fn pump(&mut self, time: Duration) {
        let deadline = Instant::now() + time;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.backend.events.recv_timeout(left) {
                Ok(event) => self.note(event),
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => {
                    if self.closed.is_none() {
                        say(format!(
                            "[{}] el canal de avisos se cerró sin aviso de cierre",
                            self.name
                        ));
                        self.closed = Some(Some("la tarea de la sesión desapareció".into()));
                    }
                    std::thread::sleep(left.min(Duration::from_millis(50)));
                    return;
                }
            }
        }
    }

    /// Espera a una condición atendiendo los avisos. Devuelve si se cumplió.
    fn wait(&mut self, patience: Duration, mut done: impl FnMut(&Self) -> bool) -> bool {
        let deadline = Instant::now() + patience;
        loop {
            if done(self) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            self.pump(Duration::from_millis(100));
        }
    }

    /// Como [`Self::wait`], pero no cumplirla es un fallo de la prueba, igual
    /// que el cierre de la sesión mientras se espera.
    fn expect(&mut self, what: &str, patience: Duration, mut done: impl FnMut(&Self) -> bool) {
        let ok = self.wait(patience, |w| w.closed.is_some() || done(w));
        if let Some(error) = &self.closed {
            panic!(
                "[{}] la sesión se cerró mientras se esperaba «{what}». Error: {error:?}. \
                 Estados: {:?}",
                self.name, self.status
            );
        }
        assert!(
            ok,
            "[{}] no ocurrió en {patience:?}: «{what}». Estados: {:?}. Imagen: {}",
            self.name,
            self.status,
            self.stats()
        );
        say(format!("[{}] hecho: {what}", self.name));
    }

    /// Espera el resultado de la conexión: establecida (`Ok`) o cerrada.
    fn outcome(&mut self) -> Result<(), Option<String>> {
        let done = self.wait(LOGON_PATIENCE, |w| w.connected || w.closed.is_some());
        assert!(
            done,
            "[{}] la conexión no terminó de establecerse ni de fallar en {LOGON_PATIENCE:?}. \
             Estados: {:?}",
            self.name, self.status
        );
        match &self.closed {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    fn stats(&self) -> FrameStats {
        frame_stats(&self.backend.frame)
    }

    fn send(&self, input: DesktopInput) {
        if self.backend.input.send(input).is_err() {
            say(format!(
                "[{}] no se pudo enviar la entrada: la sesión ya no la escucha",
                self.name
            ));
        }
    }

    fn key(&self, key: KeyCode, pressed: bool) {
        self.send(DesktopInput::Key { key, pressed });
    }

    fn tap(&self, key: KeyCode) {
        self.key(key, true);
        self.key(key, false);
    }

    /// Pulsa `key` con `modifier` mantenido (Win+R, Ctrl+V, Mayús+Inicio…).
    fn chord(&self, modifier: KeyCode, key: KeyCode) {
        self.key(modifier, true);
        self.tap(key);
        self.key(modifier, false);
    }

    /// Suelta los modificadores en el remoto, por si alguno se quedó pulsado
    /// (una pulsación perdida deja Mayús puesta para lo que sigue). La tecla
    /// Windows no: soltarla sin más puede abrir el menú Inicio.
    fn release_modifiers(&self) {
        for key in [KeyCode::Shift, KeyCode::Control, KeyCode::Alt] {
            self.key(key, false);
        }
    }

    /// Espera a que el escritorio mida `size` y esté repintado: con variedad
    /// de colores y con encendidas todas las sondas de `expected` (las que lo
    /// estaban antes de cambiar de tamaño). Devuelve si se cumplió.
    fn wait_repainted(&mut self, size: (u32, u32), expected: &[usize], patience: Duration) -> bool {
        let mut last_report = Instant::now();
        self.wait(patience, |w| {
            let stats = w.stats();
            let colors = probe_colors(&w.backend.frame);
            let dark: Vec<&str> = expected
                .iter()
                .filter(|&&i| !lit(colors[i]))
                .map(|&i| PROBES[i].0)
                .collect();
            if last_report.elapsed() > Duration::from_secs(3) {
                last_report = Instant::now();
                say(format!(
                    "  …imagen por ahora: {stats}; sondas aún negras: {dark:?}; {}",
                    describe_probes(&colors)
                ));
            }
            w.closed.is_some()
                || ((stats.width, stats.height) == size
                    && stats.colors >= MIN_COLORS
                    && dark.is_empty())
        })
    }

    /// Pide el cierre y exige que sea limpio.
    fn close(mut self) {
        say(format!("[{}] se pide cerrar la sesión", self.name));
        self.send(DesktopInput::Close);
        let done = self.wait(PATIENCE, |w| w.closed.is_some());
        assert!(
            done,
            "[{}] la sesión no se cerró en {PATIENCE:?}",
            self.name
        );
        assert_eq!(
            self.closed,
            Some(None),
            "[{}] el cierre pedido por la interfaz debe ser limpio (sin error)",
            self.name
        );
    }
}

// ---------------------------------------------------------------------------
// Sondeo de la negociación (independiente del cliente)
// ---------------------------------------------------------------------------

const PROTOCOL_SSL: u32 = 1;
const PROTOCOL_HYBRID: u32 = 2;
const PROTOCOL_HYBRID_EX: u32 = 8;

/// Respuesta del servidor a una petición de conexión X.224.
#[derive(Debug, PartialEq)]
enum Negotiation {
    /// Protocolo de seguridad elegido.
    Selected(u32),
    /// Código de fallo (5: el servidor exige NLA).
    Failure(u32),
}

/// Envía a mano la petición de conexión X.224 ofreciendo `protocols` y
/// devuelve lo que contesta el servidor. No pasa por el cliente integrado:
/// así se sabe qué negocia el servidor aunque el cliente falle.
fn probe_negotiation(host: &str, port: u16, protocols: u32) -> Result<Negotiation, String> {
    let address = format!("{host}:{port}");
    let mut stream =
        std::net::TcpStream::connect(&address).map_err(|e| format!("TCP con {address}: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    let mut request = vec![
        0x03, 0x00, 0x00, 0x13, // TPKT, 19 bytes
        0x0E, 0xE0, 0x00, 0x00, 0x00, 0x00, 0x00, // X.224 Connection Request
        0x01, 0x00, 0x08, 0x00, // RDP_NEG_REQ
    ];
    request.extend_from_slice(&protocols.to_le_bytes());
    stream
        .write_all(&request)
        .map_err(|e| format!("enviando la petición: {e}"))?;
    let mut reply = [0u8; 64];
    let mut len = 0;
    while len < 19 {
        match stream.read(&mut reply[len..]) {
            Ok(0) => break,
            Ok(n) => len += n,
            Err(e) => return Err(format!("leyendo la respuesta ({len} bytes leídos): {e}")),
        }
    }
    let reply = &reply[..len];
    if len < 19 || reply[5] != 0xD0 {
        return Err(format!("respuesta inesperada: {reply:02X?}"));
    }
    let code = u32::from_le_bytes([reply[15], reply[16], reply[17], reply[18]]);
    match reply[11] {
        0x02 => Ok(Negotiation::Selected(code)),
        0x03 => Ok(Negotiation::Failure(code)),
        _ => Err(format!("respuesta inesperada: {reply:02X?}")),
    }
}

// ---------------------------------------------------------------------------
// Comprobaciones extra
// ---------------------------------------------------------------------------

/// Comprobaciones que dependen del estado del escritorio del servidor (que
/// se abra el cuadro «Ejecutar», que PowerShell arranque a tiempo…): no
/// tumban la prueba salvo en modo estricto, pero se cuentan bien alto.
struct Extras {
    strict: bool,
    results: Vec<(&'static str, bool, String)>,
}

impl Extras {
    fn record(&mut self, name: &'static str, ok: bool, detail: String) {
        say(format!(
            "EXTRA «{name}»: {} — {detail}",
            if ok { "VERIFICADO" } else { "NO VERIFICADO" }
        ));
        if !ok {
            annotate(
                "warning",
                &format!("comprobación extra NO verificada: {name} — {detail}"),
            );
        }
        self.results.push((name, ok, detail));
    }

    fn finish(&self) {
        say("──── Resumen de las comprobaciones extra ────");
        for (name, ok, detail) in &self.results {
            say(format!(
                "  [{}] {name}: {detail}",
                if *ok { "sí" } else { "NO" }
            ));
        }
        let failed: Vec<&str> = self
            .results
            .iter()
            .filter(|(_, ok, _)| !ok)
            .map(|(name, _, _)| *name)
            .collect();
        if self.strict {
            assert!(
                failed.is_empty(),
                "modo estricto: comprobaciones extra sin verificar: {failed:?}"
            );
        }
    }
}

/// Guarda una captura numerada (para que salgan en orden) de lo que se está
/// haciendo en el remoto: qué se tecleó en el cuadro «Ejecutar», qué pasó
/// después… Es lo que explica un fallo de las comprobaciones extra.
fn numbered_shot(watch: &Watch, label: &str) {
    static NUMBER: AtomicU32 = AtomicU32::new(1);
    let n = NUMBER.fetch_add(1, Ordering::Relaxed);
    screenshot(
        &watch.backend.frame,
        &watch._shot.dir,
        &format!("paso-{n:02}-{}-{label}", watch.name),
    );
}

/// Abre el cuadro «Ejecutar» (Win+R) con el campo vacío. Devuelve si la
/// imagen cambió al abrirlo (si no, quizá ya estaba abierto).
fn open_run_box(watch: &mut Watch) -> bool {
    // (Un modificador que se hubiera quedado pulsado convertiría Win+R en
    // otra cosa.)
    watch.release_modifiers();
    let mut opened = false;
    for attempt in 1..=2 {
        let before = watch.stats().digest;
        watch.chord(KeyCode::Meta, KeyCode::Letter(b'r'));
        opened = watch.wait(Duration::from_secs(8), |w| w.stats().digest != before);
        say(format!(
            "[{}] la imagen {} tras Win+R (intento {attempt})",
            watch.name,
            if opened { "cambió" } else { "NO cambió" }
        ));
        if opened {
            break;
        }
        // Puede haber algo abierto que se coma las teclas.
        watch.tap(KeyCode::Escape);
        watch.tap(KeyCode::Escape);
        watch.pump(Duration::from_secs(1));
    }
    // El cuadro tarda un instante en tomar el foco.
    watch.pump(Duration::from_millis(1500));
    // El campo trae la última orden (seleccionada, o no si el cuadro ya
    // estaba abierto): se vacía del todo.
    watch.tap(KeyCode::End);
    watch.chord(KeyCode::Shift, KeyCode::Home);
    watch.tap(KeyCode::Delete);
    watch.pump(Duration::from_millis(300));
    opened
}

/// Teclea `text` a trozos de pocos caracteres, como una persona rápida. Es
/// para las órdenes del cuadro «Ejecutar»: su autocompletado (con las
/// órdenes de antes) va por detrás y, con todo de golpe, puede acabar
/// mezclando lo tecleado con lo que propone.
fn type_steadily(watch: &mut Watch, text: &str) {
    let chars: Vec<char> = text.chars().collect();
    for piece in chars.chunks(4) {
        watch.send(DesktopInput::Text(piece.iter().collect()));
        watch.pump(Duration::from_millis(30));
    }
}

/// Ejecuta una orden en el Windows remoto con el cuadro «Ejecutar», como lo
/// haría el usuario, con capturas de lo tecleado y de lo que pasa después.
fn run_remote(watch: &mut Watch, label: &str, command: &str) {
    say(format!("[{}] Win+R y se teclea: {command}", watch.name));
    open_run_box(watch);
    type_steadily(watch, command);
    watch.pump(Duration::from_millis(700));
    // Si el autocompletado ha añadido algo (seleccionado) al final, fuera.
    watch.tap(KeyCode::Delete);
    watch.pump(Duration::from_millis(300));
    numbered_shot(watch, &format!("{label}-tecleado"));
    watch.tap(KeyCode::Enter);
    watch.pump(Duration::from_secs(3));
    numbered_shot(watch, &format!("{label}-tras-intro"));
}

/// Cierra la sesión de Windows (`logoff`), no solo la conexión: la siguiente
/// conexión crea una sesión nueva, que es cuando Windows adopta la
/// distribución de teclado que anuncia el cliente (al volver a una sesión que
/// ya existía, se queda con la suya).
fn log_off(mut watch: Watch) {
    run_remote(&mut watch, "cerrar-sesion", "logoff");
    let ended = watch.wait(PATIENCE, |w| w.closed.is_some());
    say(format!(
        "[{}] tras «logoff»: sesión cerrada: {ended}; error: {:?}",
        watch.name, watch.closed
    ));
    if !ended {
        watch.close();
    }
}

/// Espera hasta `time` a que llegue al portapapeles local, después del aviso
/// número `already`, un texto que contenga `expected`.
fn wait_clipboard(watch: &mut Watch, already: usize, expected: &str, time: Duration) -> bool {
    watch.wait(time, |w| {
        w.closed.is_some() || w.clipboard[already..].iter().any(|t| t.contains(expected))
    }) && watch.closed.is_none()
}

/// Ejecuta `command` en el remoto (hasta `attempts` veces) y espera a que
/// llegue al portapapeles local un texto que contenga `expected`.
fn clipboard_roundtrip(
    watch: &mut Watch,
    attempts: u32,
    label: &str,
    command: &str,
    expected: &str,
) -> (bool, String) {
    for attempt in 1..=attempts {
        let already = watch.clipboard.len();
        run_remote(watch, label, command);
        if wait_clipboard(watch, already, expected, Duration::from_secs(30)) {
            return (true, format!("llegó {expected:?} (intento {attempt})"));
        }
        if watch.closed.is_some() {
            return (false, "la sesión se cerró".into());
        }
        say(format!(
            "[{}] intento {attempt}: no llegó {expected:?}; recibido desde entonces: {:?}",
            watch.name,
            &watch.clipboard[already..]
        ));
        numbered_shot(watch, &format!("{label}-sin-respuesta"));
        // Por si quedó algo abierto que se haya comido las teclas.
        watch.tap(KeyCode::Escape);
        watch.tap(KeyCode::Escape);
        watch.pump(Duration::from_secs(1));
    }
    (
        false,
        format!(
            "no llegó {expected:?}; textos recibidos en toda la sesión: {:?}",
            watch.clipboard
        ),
    )
}

/// Comprobación sin ejecutar nada: se abre el cuadro «Ejecutar», `fill`
/// escribe en su campo (tecleando, pegando…), se selecciona todo el campo
/// (Inicio, Mayús+Fin), se copia (Ctrl+C) y se cierra el cuadro con Escape.
/// Lo copiado debe llegar al portapapeles local y contener `expected`.
fn copy_from_run_box(
    watch: &mut Watch,
    attempts: u32,
    label: &str,
    expected: &str,
    mut fill: impl FnMut(&mut Watch),
) -> (bool, String) {
    for attempt in 1..=attempts {
        let already = watch.clipboard.len();
        say(format!(
            "[{}] en el cuadro «Ejecutar» se escribe ({label}) y se copia; se espera {expected:?}",
            watch.name
        ));
        open_run_box(watch);
        fill(watch);
        watch.pump(Duration::from_millis(1500));
        numbered_shot(watch, &format!("{label}-escrito"));
        watch.tap(KeyCode::Home);
        watch.chord(KeyCode::Shift, KeyCode::End);
        watch.chord(KeyCode::Control, KeyCode::Letter(b'c'));
        let arrived = wait_clipboard(watch, already, expected, Duration::from_secs(20));
        // (Dos veces: la primera puede cerrar solo la lista de sugerencias.)
        watch.tap(KeyCode::Escape);
        watch.tap(KeyCode::Escape);
        watch.pump(Duration::from_millis(500));
        if arrived {
            return (true, format!("llegó {expected:?} (intento {attempt})"));
        }
        if watch.closed.is_some() {
            return (false, "la sesión se cerró".into());
        }
        let received = &watch.clipboard[already..];
        say(format!(
            "[{}] intento {attempt}: no llegó {expected:?}; recibido desde entonces: {received:?}",
            watch.name
        ));
    }
    let received: Vec<String> = watch
        .clipboard
        .iter()
        .map(|text| {
            // Lo recibido, sin cortar, y cuánto mide: si llega a medias se ve
            // qué parte falta.
            format!("{} caracteres: {text:?}", text.chars().count())
        })
        .collect();
    (
        false,
        format!("no llegó {expected:?}; textos recibidos en toda la sesión: {received:?}"),
    )
}

/// La última lista de ficheros copiados en el remoto entre estos avisos.
fn remote_list(events: &[FileEvent]) -> Option<RemoteFiles> {
    events.iter().rev().find_map(|event| match event {
        FileEvent::Remote(Some(list)) => Some(list.clone()),
        _ => None,
    })
}

/// El primer aviso para el usuario entre estos avisos.
fn first_notice(events: &[FileEvent]) -> Option<(String, bool)> {
    events.iter().find_map(|event| match event {
        FileEvent::Notice { text, error } => Some((text.clone(), *error)),
        _ => None,
    })
}

/// Del remoto a este equipo: se copia allí un fichero (como en el
/// Explorador) y se guarda en `folder`.
fn download_check(watch: &mut Watch, folder: &Path) -> (bool, String) {
    let already = watch.files.len();
    // (En la traza «[rdp] portapapeles: …» se ve qué formatos anuncia el
    // remoto al copiar: debe estar «FileGroupDescriptorW».)
    run_remote(
        watch,
        "bajada",
        "powershell -NoProfile -Command \"Set-Content -Path $env:TEMP\\godremote-bajada.txt -Value \
         'godremote-bajada-ok'; Set-Clipboard -Path $env:TEMP\\godremote-bajada.txt\"",
    );
    watch.wait(Duration::from_secs(30), |w| {
        w.closed.is_some() || remote_list(&w.files[already..]).is_some()
    });
    let mut how = "Set-Clipboard -Path";
    if remote_list(&watch.files[already..]).is_none() && watch.closed.is_none() {
        // Como lo haría el usuario: el fichero seleccionado en el Explorador
        // y Ctrl+C.
        numbered_shot(watch, "bajada-sin-lista");
        say(format!(
            "[{}] con Set-Clipboard -Path no llegó la lista: se copia desde el Explorador",
            watch.name
        ));
        how = "el Explorador";
        run_remote(
            watch,
            "bajada-explorador",
            "explorer /select,\"%TEMP%\\godremote-bajada.txt\"",
        );
        watch.pump(Duration::from_secs(4));
        watch.chord(KeyCode::Control, KeyCode::Letter(b'c'));
        watch.wait(Duration::from_secs(20), |w| {
            w.closed.is_some() || remote_list(&w.files[already..]).is_some()
        });
        numbered_shot(watch, "bajada-explorador-copiado");
    }
    let Some(list) = remote_list(&watch.files[already..]) else {
        return (
            false,
            format!(
                "no llegó la lista de ficheros copiados (ni con Set-Clipboard -Path ni desde el \
                 Explorador); avisos: {:?}",
                &watch.files[already..]
            ),
        );
    };
    say(format!(
        "[{}] lista del remoto (copiada con {how}): {list:?}",
        watch.name
    ));
    std::fs::create_dir_all(folder).expect("carpeta de bajadas");
    let asked = watch.files.len();
    watch.send(DesktopInput::Files(FileOrder::Save {
        list: list.id,
        folder: folder.to_path_buf(),
        overwrite: false,
    }));
    watch.wait(PATIENCE, |w| {
        w.closed.is_some() || first_notice(&w.files[asked..]).is_some()
    });
    let notice = first_notice(&watch.files[asked..]);
    let saved = std::fs::read_to_string(folder.join("godremote-bajada.txt"));
    let ok = saved
        .as_ref()
        .is_ok_and(|text| text.trim_end() == "godremote-bajada-ok");
    (
        ok,
        format!("copiado con {how}; aviso: {notice:?}; contenido guardado: {saved:?}"),
    )
}

/// Contenido de un fichero que se sube: no se repite en trozos cortos, así
/// que un trozo perdido, repetido o desplazado cambia su SHA-256.
fn upload_content(size: usize, seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..size)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

/// Cómo resume PowerShell cada fichero de una carpeta (véase
/// [`upload_round`]): «nombre=tamaño=8 primeras cifras del SHA-256».
fn file_summary(name: &str, data: &[u8]) -> String {
    let hash: String = Sha256::digest(data)
        .iter()
        .take(4)
        .map(|b| format!("{b:02X}"))
        .collect();
    format!("{name}={}={hash}", data.len())
}

/// De este equipo al remoto: se ofrecen `files` (nombre y tamaño; se crean
/// en `local`), se pegan con Ctrl+V en una carpeta nueva abierta en el
/// Explorador remoto (`%TEMP%\gr-subida-{round}`) y PowerShell dice qué
/// hay en ella: nombre, tamaño y SHA-256 de cada fichero, que deben ser
/// los de aquí. `local_text` es el texto del portapapeles local, que la
/// interfaz envía antes de reenviar Ctrl+V (con ficheros ofrecidos no debe
/// sustituirlos).
fn upload_round(
    watch: &mut Watch,
    local: &Path,
    round: u32,
    files: &[(String, usize)],
    local_text: &str,
    attempts: u32,
) -> (bool, String) {
    let folder = local.join(format!("subida-{round}"));
    std::fs::create_dir_all(&folder).unwrap();
    let mut paths = Vec::new();
    let mut expected = BTreeSet::new();
    for (index, (name, size)) in files.iter().enumerate() {
        let data = upload_content(*size, u64::from(round) * 1000 + index as u64);
        let path = folder.join(name);
        std::fs::write(&path, &data).unwrap();
        expected.insert(file_summary(name, &data));
        paths.push(path);
    }
    let total: usize = files.iter().map(|(_, size)| size).sum();
    say(format!(
        "[{}] subida {round}: {} ficheros, {total} bytes en total",
        watch.name,
        files.len()
    ));
    let before = watch.files.len();
    watch.send(DesktopInput::Files(FileOrder::Offer {
        paths,
        local_text: Some(local_text.into()),
    }));
    watch.wait(Duration::from_secs(20), |w| {
        w.closed.is_some() || first_notice(&w.files[before..]).is_some()
    });
    let notice = first_notice(&watch.files[before..]);
    if !notice.as_ref().is_some_and(|(_, error)| !error) {
        return (
            false,
            format!("no se pudieron ofrecer los ficheros: {notice:?}"),
        );
    }
    run_remote(
        watch,
        &format!("explorador-{round}"),
        &format!(
            "cmd /c mkdir \"%TEMP%\\gr-subida-{round}\" & start \"\" explorer \
             \"%TEMP%\\gr-subida-{round}\""
        ),
    );
    // Que el Explorador se abra y tome el foco.
    watch.pump(Duration::from_secs(5));
    numbered_shot(watch, &format!("subida-{round}-explorador"));
    // Como la interfaz: primero el texto del portapapeles local (que no
    // sustituye a los ficheros ofrecidos) y después Ctrl+V. (En la traza se
    // ve si el remoto bloquea, pide la lista y lee cada fichero hasta el
    // final.)
    say(format!("[{}] Ctrl+V en el Explorador remoto", watch.name));
    watch.send(DesktopInput::ClipboardText(local_text.into()));
    watch.chord(KeyCode::Control, KeyCode::Letter(b'v'));
    // Lo que tarde en copiar (por localhost, decenas de MiB por segundo).
    let copying = Duration::from_secs(6 + (total / (4 << 20)) as u64);
    watch.pump(copying);
    numbered_shot(watch, &format!("subida-{round}-pegado"));
    // (El Explorador se queda abierto: cerrarlo con Alt+F4 sin estar seguro
    // de que tiene el foco abriría el diálogo de apagar Windows.)
    let mut seen = Vec::new();
    for attempt in 1..=attempts {
        let already = watch.clipboard.len();
        run_remote(
            watch,
            &format!("comprobar-subida-{round}"),
            &format!(
                "powershell -NoProfile -Command \"(gci ($env:TEMP+'\\gr-subida-{round}')|sort \
                 Name|ForEach-Object{{$_.Name+'='+$_.Length+'='+(Get-FileHash \
                 $_.FullName).Hash.Substring(0,8)}}) -join '|'|Set-Clipboard\""
            ),
        );
        let matches = |text: &String| {
            let got: BTreeSet<String> = text
                .trim()
                .split('|')
                .filter(|part| !part.is_empty())
                .map(str::to_string)
                .collect();
            got == expected
        };
        let ok = watch.wait(Duration::from_secs(30), |w| {
            w.closed.is_some() || w.clipboard[already..].iter().any(matches)
        }) && watch.closed.is_none();
        seen.extend(watch.clipboard[already..].iter().cloned());
        if ok {
            return (
                true,
                format!(
                    "{} ficheros, {total} bytes, idénticos (intento {attempt})",
                    files.len()
                ),
            );
        }
        if watch.closed.is_some() {
            return (false, "la sesión se cerró".into());
        }
        say(format!(
            "[{}] subida {round}, intento {attempt}: lo pegado no coincide todavía",
            watch.name
        ));
        // Puede que aún estuviera copiando.
        watch.pump(copying);
    }
    (
        false,
        format!(
            "oferta: {notice:?}; se esperaba {:?}; PowerShell dijo {seen:?} (un tamaño menor \
             que el esperado es un fichero cortado; ninguno, que no se pegó nada)",
            expected
        ),
    )
}

/// Las subidas de la fase de ficheros: varias seguidas, de tamaños y nombres
/// distintos, y una repetida.
fn upload_rounds() -> Vec<Vec<(String, usize)>> {
    let named = |list: &[(&str, usize)]| -> Vec<(String, usize)> {
        list.iter()
            .map(|(name, size)| (name.to_string(), *size))
            .collect()
    };
    let five = named(&[
        ("vacío.txt", 0),
        ("informe ñ.txt", 13),
        ("con espacios.bin", 1 << 20),
        ("Ñandú 2.dat", (3 << 20) + 7),
        ("a.txt", 100),
    ]);
    let twenty: Vec<(String, usize)> = (0..20)
        .map(|i| (format!("f {i:02} ñ.txt"), (i * 7919) % 50_000))
        .collect();
    vec![
        named(&[("godremote-subida.txt", 19)]),
        five.clone(),
        named(&[("grande 20 MiB.bin", 20 << 20)]),
        twenty,
        // La misma de antes, otra vez (y a otra carpeta).
        five,
    ]
}

// ---------------------------------------------------------------------------
// La prueba
// ---------------------------------------------------------------------------

struct Rig {
    rt: tokio::runtime::Runtime,
    session: Session,
    shots: PathBuf,
}

impl Rig {
    fn connect(
        &self,
        name: &'static str,
        password: Option<&str>,
        size: (u16, u16),
        answers: &Arc<Answers>,
    ) -> Watch {
        self.connect_with(name, self.session.clone(), password, size, answers)
    }

    fn connect_with(
        &self,
        name: &'static str,
        session: Session,
        password: Option<&str>,
        size: (u16, u16),
        answers: &Arc<Answers>,
    ) -> Watch {
        say(format!(
            "[{name}] conectando a {}:{} como {:?} (dominio {:?}), tamaño pedido {}×{}, sonido: {}",
            session.host,
            session.port,
            session.username,
            session.rdp.domain,
            size.0,
            size.1,
            session.rdp.audio
        ));
        let backend = rdp_client::spawn(
            self.rt.handle(),
            session,
            password.map(str::to_string),
            size,
            prompter(answers.clone()),
        );
        Watch::new(name, backend, &self.shots)
    }
}

/// Guion de PowerShell que toca un tono de 440 Hz durante un segundo (lo
/// genera en memoria: no depende de los sonidos que traiga el sistema). Es
/// más largo de lo que cabe en «Ejecutar», así que viaja por el portapapeles.
const TONE_SCRIPT: &str = "$r=22050; $n=$r; $ms=New-Object IO.MemoryStream; \
$w=New-Object IO.BinaryWriter($ms); $a=[Text.Encoding]::ASCII\r\n\
$w.Write($a.GetBytes('RIFF')); $w.Write([int](36+$n*2)); $w.Write($a.GetBytes('WAVEfmt '))\r\n\
$w.Write([int]16); $w.Write([int16]1); $w.Write([int16]1); $w.Write([int]$r); \
$w.Write([int]($r*2)); $w.Write([int16]2); $w.Write([int16]16)\r\n\
$w.Write($a.GetBytes('data')); $w.Write([int]($n*2))\r\n\
for($i=0; $i -lt $n; $i++) { $w.Write([int16](12000*[Math]::Sin(2*[Math]::PI*440*$i/$r))) }\r\n\
$ms.Position=0; (New-Object Media.SoundPlayer($ms)).PlaySync()\r\n";

/// La sesión de la prueba con el sonido del remoto activado.
fn with_sound_session(session: &Session) -> Session {
    let mut with_sound = session.clone();
    with_sound.rdp.audio = true;
    with_sound
}

/// Toca en el remoto el tono de [`TONE_SCRIPT`] (el guion va por el
/// portapapeles) y mira si llega al WAV en que el cliente guarda el sonido.
fn play_tone(watch: &mut Watch, wav: &Path) -> (bool, String) {
    let before = sound_stats(wav);
    say(format!("[{}] WAV antes del tono: {before:?}", watch.name));
    watch.send(DesktopInput::ClipboardText(TONE_SCRIPT.into()));
    watch.pump(Duration::from_secs(2));
    // (En la traza se ve que el remoto pide el texto local al ejecutar
    // Get-Clipboard, y si llega sonido y por qué canal.)
    run_remote(
        watch,
        "tono",
        "powershell -NoProfile -WindowStyle Hidden -Command \"iex (Get-Clipboard -Raw)\"",
    );
    watch.pump(Duration::from_secs(10));
    numbered_shot(watch, "tras-el-tono");
    let after = sound_stats(wav);
    say(format!(
        "[{}] WAV tras el tono (muestras por canal, pico, cruces): {after:?}",
        watch.name
    ));
    // Un segundo de 440 Hz son unos 880 cruces por cero.
    let heard = after.as_ref().is_ok_and(|(samples, peak, crossings)| {
        *samples >= 24_000 && *peak >= 2_000 && *crossings >= 600
    });
    (heard, format!("antes: {before:?}; después: {after:?}"))
}

/// Lo que se oyó, según el WAV en que el cliente guarda el sonido: muestras
/// (por canal), pico y cruces por cero del canal izquierdo.
fn sound_stats(path: &Path) -> Result<(usize, u16, usize), String> {
    let wav = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if wav.len() < 44 || &wav[..4] != b"RIFF" {
        return Err(format!("no es un WAV ({} bytes)", wav.len()));
    }
    let samples: Vec<i16> = wav[44..]
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect();
    let left: Vec<i16> = samples.iter().step_by(2).copied().collect();
    let peak = left.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    let crossings = left
        .windows(2)
        .filter(|w| (w[0] < -500) != (w[1] < -500))
        .count();
    Ok((left.len(), peak, crossings))
}

#[test]
fn rdp_embedded_client_against_windows() {
    let (Some(user), Some(password)) = (env(ENV_USER), env(ENV_PASSWORD)) else {
        eprintln!(
            "OMITIDA: la prueba contra un Windows real necesita {ENV_USER} y {ENV_PASSWORD} \
             (las pone el CI en el ejecutor de Windows)"
        );
        return;
    };
    let host = env(ENV_HOST).unwrap_or_else(|| "127.0.0.1".into());
    let port: u16 = env(ENV_PORT).map_or(3389, |p| p.parse().expect("puerto no válido"));
    let domain = env(ENV_DOMAIN).unwrap_or_default();
    let strict = env(ENV_STRICT).is_some_and(|v| v != "0");

    // ---------------------------------------------------------------------
    phase(0, "configuración");
    let dir = tempfile::tempdir().unwrap();
    let shots = match env(ENV_SHOTS) {
        Some(path) => PathBuf::from(path),
        None => dir.path().join("capturas"),
    };
    std::fs::create_dir_all(&shots).expect("carpeta de capturas");
    // SAFETY: único test de este binario; aún no hay otros hilos.
    unsafe {
        std::env::set_var("GODREMOTE_HOME", dir.path().join("godremote"));
        std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts"));
        // La traza del protocolo del propio cliente (líneas «[rdp] …»).
        std::env::set_var("GODREMOTE_RDP_TRACE", "1");
        // El sonido (fase 11) a un WAV: el ejecutor no tiene altavoces.
        std::env::set_var("GODREMOTE_RDP_SONIDO_WAV", dir.path().join("sonido.wav"));
    }
    say(format!(
        "servidor {host}:{port}; usuario {user:?}; dominio {domain:?}; contraseña de {} \
         caracteres; modo estricto: {strict}; capturas en {}",
        password.chars().count(),
        shots.display()
    ));
    let known = paths::tls_known_hosts_file();
    let rig = Rig {
        rt: tokio::runtime::Runtime::new().unwrap(),
        session: {
            let mut session = Session {
                name: "windows".into(),
                protocol: Protocol::Rdp,
                host: host.clone(),
                port,
                username: user.clone(),
                ..Default::default()
            };
            session.rdp.domain = domain;
            // El escritorio sigue al tamaño de la pestaña (fase 7). Es lo de
            // fábrica, pero la prueba no debe depender de ello.
            session.rdp.fit_window = true;
            session.rdp.dynamic_resize = true;
            session
        },
        shots: shots.clone(),
    };
    let mut extras = Extras {
        strict,
        results: vec![],
    };

    // ---------------------------------------------------------------------
    phase(1, "el servidor escucha y exige autenticación de red (NLA)");
    // Sin pasar por el cliente: qué contesta el servidor a cada oferta.
    let tls_only = probe_negotiation(&host, port, PROTOCOL_SSL);
    say(format!(
        "oferta «solo TLS» → {tls_only:?} (Failure(5) = exige NLA)"
    ));
    let offered = PROTOCOL_SSL | PROTOCOL_HYBRID | PROTOCOL_HYBRID_EX;
    let full = probe_negotiation(&host, port, offered);
    say(format!(
        "oferta del cliente (TLS + NLA) → {full:?} (Selected(2) = NLA; Selected(8) = NLA con \
         resultado anticipado)"
    ));
    match full {
        Ok(Negotiation::Selected(protocol))
            if protocol == PROTOCOL_HYBRID || protocol == PROTOCOL_HYBRID_EX => {}
        other => panic!(
            "el servidor de {host}:{port} no negocia NLA con la oferta del cliente: {other:?}. \
             ¿Está activado el Escritorio remoto con «UserAuthentication = 1»?"
        ),
    }

    // ---------------------------------------------------------------------
    phase(
        2,
        "primera conexión: certificado desconocido, se acepta; NLA",
    );
    assert!(!known.exists(), "el perfil de la prueba empieza vacío");
    let a = answers(true, &[]);
    let mut first = rig.connect("primera", Some(&password), FIRST_SIZE, &a);
    if let Err(error) = first.outcome() {
        panic!(
            "la primera conexión falló: {error:?}. Estados: {:?}. Preguntas de confianza: {}; \
             de contraseña: {} {:?}",
            first.status,
            a.hosts(),
            a.secrets_asked(),
            a.messages.lock().unwrap()
        );
    }
    assert_eq!(
        (a.hosts(), a.secrets_asked()),
        (1, 0),
        "una pregunta por el certificado y ninguna por la contraseña (venía del baúl)"
    );
    assert!(first.saved.is_empty(), "no se pidió guardar nada");
    for expected in ["Negociando seguridad…", "Autenticando…"] {
        assert!(
            first.status.iter().any(|s| s == expected),
            "falta el estado {expected:?}: {:?}",
            first.status
        );
    }
    let remembered = std::fs::read_to_string(&known).expect("huellas recordadas");
    say(format!("certificado recordado: {}", remembered.trim()));
    assert!(
        remembered.contains(&format!("{}:{port}", host.to_lowercase()))
            && remembered.contains("SHA256:"),
        "{remembered}"
    );

    // ---------------------------------------------------------------------
    phase(3, "llega un escritorio de verdad");
    let mut last_report = Instant::now();
    first.expect(
        "imagen del escritorio (no vacía y con variedad de colores)",
        LOGON_PATIENCE,
        |w| {
            let stats = w.stats();
            if last_report.elapsed() > Duration::from_secs(5) {
                last_report = Instant::now();
                say(format!("  …imagen por ahora: {stats}"));
            }
            stats.is_desktop()
        },
    );
    // Windows aún puede estar terminando de iniciar la sesión (pantalla de
    // bienvenida → escritorio): se deja asentar un poco antes de teclear.
    first.pump(Duration::from_secs(10));
    let stats = first.stats();
    say(format!("escritorio recibido: {stats}"));
    assert!(
        stats.is_desktop(),
        "la imagen dejó de ser un escritorio: {stats}"
    );
    {
        let fb = first.backend.frame.lock().unwrap();
        assert!(
            fb.pixels.chunks_exact(4).all(|px| px[3] == 255),
            "la imagen debe ser opaca"
        );
    }
    screenshot(&first.backend.frame, &shots, "1-escritorio");

    // ---------------------------------------------------------------------
    phase(4, "ratón y teclado sin que la sesión se caiga");
    let (w, h) = (stats.width as u16, stats.height as u16);
    for (x, y) in [(10, 10), (w / 2, h / 2), (w - 5, h - 5), (w / 3, h / 3)] {
        first.send(DesktopInput::PointerMove { x, y });
        first.pump(Duration::from_millis(150));
    }
    // Clic derecho en mitad del escritorio (menú contextual) y Escape.
    let before = first.stats().digest;
    for pressed in [true, false] {
        first.send(DesktopInput::PointerButton {
            button: MouseButton::Right,
            pressed,
            x: w / 3,
            y: h / 3,
        });
    }
    let menu = first.wait(Duration::from_secs(10), |w| w.stats().digest != before);
    extras.record(
        "el clic derecho cambia la imagen (menú contextual)",
        menu,
        format!("imagen: {}", first.stats()),
    );
    screenshot(&first.backend.frame, &shots, "2-clic-derecho");
    first.tap(KeyCode::Escape);
    first.pump(Duration::from_secs(1));
    // Rueda, clic izquierdo y unas teclas sueltas (con modificadores).
    first.send(DesktopInput::Wheel {
        x: w / 2,
        y: h / 2,
        delta: -2,
        horizontal: false,
    });
    for pressed in [true, false] {
        first.send(DesktopInput::PointerButton {
            button: MouseButton::Left,
            pressed,
            x: w / 2,
            y: h / 2,
        });
    }
    first.key(KeyCode::Shift, true);
    first.tap(KeyCode::Tab);
    first.key(KeyCode::Shift, false);
    first.tap(KeyCode::F(5));
    // La tecla Windows abre el menú Inicio; Escape lo cierra.
    let before = first.stats().digest;
    first.tap(KeyCode::Meta);
    let start_menu = first.wait(Duration::from_secs(10), |w| w.stats().digest != before);
    extras.record(
        "la tecla Windows cambia la imagen (menú Inicio)",
        start_menu,
        format!("imagen: {}", first.stats()),
    );
    screenshot(&first.backend.frame, &shots, "3-tecla-windows");
    first.tap(KeyCode::Escape);
    // Unos segundos después la sesión debe seguir ahí.
    first.pump(Duration::from_secs(5));
    assert_eq!(
        first.closed, None,
        "la sesión se cayó tras enviar ratón y teclado"
    );
    say("la sesión sigue viva tras el ratón y el teclado");

    // ---------------------------------------------------------------------
    phase(
        5,
        "extra: teclado → orden en el remoto → portapapeles → este equipo",
    );
    // Texto ASCII tecleado con códigos de exploración; el resultado vuelve
    // por el portapapeles compartido (remoto → local).
    let (ok, detail) = clipboard_roundtrip(
        &mut first,
        2,
        "eco",
        "cmd /c echo godremote-teclado-ok|clip",
        "godremote-teclado-ok",
    );
    extras.record("teclado ASCII y portapapeles remoto → local", ok, detail);
    // Si ni eso ha ido (el escritorio no está para teclear órdenes), lo
    // demás se intenta una sola vez: no merece esperar el doble.
    let attempts = if ok { 2 } else { 1 };
    // Caracteres que no están en un teclado estadounidense: viajan como
    // eventos Unicode. Se escriben en el campo del cuadro «Ejecutar» y se
    // copian de ahí, sin ejecutar nada: así no depende de cómo pase el
    // texto una orden de PowerShell (ni de que arranque).
    let unicode = "godremote ñ€ unicode";
    let (ok, detail) = copy_from_run_box(&mut first, attempts, "unicode", unicode, |w| {
        w.send(DesktopInput::Text(unicode.into()));
    });
    extras.record(
        "texto no ASCII (eventos Unicode) hasta el remoto",
        ok,
        detail,
    );
    // Una ráfaga: un texto largo enviado de una vez (más de 300 eventos de
    // teclado). En la primera prueba Windows perdía lo que pasaba de unos
    // 100 eventos seguidos: el cliente lo envía ahora a trozos, a su ritmo.
    let burst: String = format!(
        "godremote-rafaga-{}-fin",
        (0..7)
            .map(|i| format!("Bloque{i:02}:AbC-xyz_09"))
            .collect::<Vec<_>>()
            .join("/")
    );
    let (ok, detail) = copy_from_run_box(&mut first, attempts, "rafaga", &burst, |w| {
        w.send(DesktopInput::Text(burst.clone()));
    });
    extras.record(
        "ráfaga de teclado (texto largo de una vez) llega entera",
        ok,
        format!("{} caracteres; {detail}", burst.chars().count()),
    );
    assert_eq!(first.closed, None, "la sesión se cayó en la fase 5");

    // ---------------------------------------------------------------------
    phase(6, "extra: portapapeles de este equipo → remoto → vuelta");
    // Lo que hace la interfaz al pegar (Ctrl+V) en el escritorio remoto:
    // anunciar el portapapeles local e inmediatamente reenviar Ctrl+V. Se
    // pega en el campo del cuadro «Ejecutar», tras «vuelta:», y lo que queda
    // se copia de vuelta. (En la traza «[rdp] portapapeles: …» se ve el
    // anuncio, la espera a que el remoto lo acepte y su petición del texto.)
    let local_text = "ida-ñ-123";
    let (ok, detail) = copy_from_run_box(
        &mut first,
        attempts,
        "pegar",
        &format!("vuelta:{local_text}"),
        |w| {
            w.send(DesktopInput::Text("vuelta:".into()));
            w.pump(Duration::from_millis(300));
            w.send(DesktopInput::ClipboardText(local_text.into()));
            w.chord(KeyCode::Control, KeyCode::Letter(b'v'));
        },
    );
    extras.record(
        "portapapeles local → remoto con Ctrl+V (y vuelta)",
        ok,
        detail,
    );
    screenshot(&first.backend.frame, &shots, "4-tras-portapapeles");
    assert_eq!(first.closed, None, "la sesión se cayó en la fase 6");

    // ---------------------------------------------------------------------
    phase(
        7,
        "extra: ficheros por el portapapeles, en los dos sentidos",
    );
    let available = first.files.contains(&FileEvent::Available(true));
    extras.record(
        "el servidor admite ficheros en el portapapeles",
        available,
        format!("avisos de ficheros: {:?}", first.files),
    );
    if available {
        let (ok, detail) = download_check(&mut first, &dir.path().join("bajadas"));
        extras.record("fichero copiado en el remoto → guardado aquí", ok, detail);
        // Varias subidas seguidas, de tamaños y nombres distintos (y una
        // repetida). Cada una cuenta aparte.
        const UPLOAD_EXTRAS: [&str; 5] = [
            "subida 1: un fichero ofrecido desde aquí → pegado en el Explorador remoto",
            "subida 2: cinco ficheros (vacío, eñes, espacios, 1 y 3 MiB)",
            "subida 3: un fichero de 20 MiB",
            "subida 4: veinte ficheros seguidos",
            "subida 5: los cinco de la subida 2 otra vez",
        ];
        for (round, files) in upload_rounds().iter().enumerate() {
            if first.closed.is_some() {
                break;
            }
            let (ok, detail) = upload_round(
                &mut first,
                dir.path(),
                round as u32 + 1,
                files,
                local_text,
                attempts,
            );
            extras.record(UPLOAD_EXTRAS[round], ok, detail);
        }
    }
    assert_eq!(first.closed, None, "la sesión se cayó en la fase 7");

    // ---------------------------------------------------------------------
    phase(8, "cambio de tamaño en caliente (canal «Display Control»)");
    // Primero el escritorio despejado (Win+M minimiza todas las ventanas):
    // así se ve el fondo de pantalla y la barra de tareas, y las sondas
    // encendidas ahora deben seguir encendidas con el tamaño nuevo. Una
    // ventana oscura (un terminal) no se confunde con una zona sin repintar.
    first.release_modifiers();
    first.tap(KeyCode::Escape);
    first.tap(KeyCode::Escape);
    first.chord(KeyCode::Meta, KeyCode::Letter(b'm'));
    first.pump(Duration::from_secs(3));
    let baseline = probe_colors(&first.backend.frame);
    let expected: Vec<usize> = (0..PROBES.len()).filter(|&i| lit(baseline[i])).collect();
    say(format!(
        "[primera] escritorio despejado (Win+M): {}; sondas: {}",
        first.stats(),
        describe_probes(&baseline)
    ));
    screenshot(&first.backend.frame, &shots, "6a-antes-del-cambio");
    // La pestaña ofrece otro espacio: el cliente se lo pide al servidor
    // (pasado un pequeño retardo) y este reactiva la sesión con el escritorio
    // nuevo, sin reconectar. En la traza («[rdp] …») se ve si el canal llegó
    // a abrirse, qué se pidió, con qué tamaño se reactivó y que después se
    // pide el repintado del escritorio entero.
    let resized = (1280, 720);
    say(format!(
        "[primera] la pestaña ofrece {}×{}; escritorio actual: {}",
        resized.0,
        resized.1,
        first.stats()
    ));
    first.send(DesktopInput::Resize {
        width: resized.0,
        height: resized.1,
    });
    let mut last_report = Instant::now();
    let granted = first.wait(PATIENCE, |w| {
        let stats = w.stats();
        if last_report.elapsed() > Duration::from_secs(5) {
            last_report = Instant::now();
            say(format!("  …imagen por ahora: {stats}"));
        }
        w.closed.is_some() || (stats.width, stats.height) == resized
    });
    if let Some(error) = &first.closed {
        panic!("la sesión se cerró al pedir otro tamaño de escritorio. Error: {error:?}");
    }
    assert!(
        granted,
        "el escritorio no pasó a {}×{} en {PATIENCE:?} (imagen: {}). Si en la traza no aparece \
         «canal «Display Control» listo», el servidor no abrió el canal; si aparece «se pide \
         al servidor…» pero no «sesión reactivada», el servidor no atendió la petición",
        resized.0,
        resized.1,
        first.stats()
    );
    let resized_at = Instant::now();
    say(format!(
        "[primera] escritorio con el tamaño nuevo: {}",
        first.stats()
    ));
    screenshot(&first.backend.frame, &shots, "6b-recien-cambiado");
    // El escritorio nuevo empieza en negro: el servidor debe repintarlo
    // ENTERO (la primera vez contra Windows quedaron franjas negras a la
    // derecha y abajo). Obligatorio: sondas que estaban encendidas antes del
    // cambio, encendidas también después, y variedad de colores.
    if expected.len() >= 3 {
        say(format!(
            "[primera] se espera el repintado completo: sondas que deben encenderse: {:?}",
            expected.iter().map(|&i| PROBES[i].0).collect::<Vec<_>>()
        ));
        let repainted = first.wait_repainted(resized, &expected, PATIENCE);
        if let Some(error) = &first.closed {
            panic!("la sesión se cerró esperando el repintado. Error: {error:?}");
        }
        let colors = probe_colors(&first.backend.frame);
        screenshot(&first.backend.frame, &shots, "6-tamano-nuevo");
        assert!(
            repainted,
            "el escritorio de {}×{} no quedó repintado entero en {PATIENCE:?}: imagen {}; \
             sondas: {}. Si en la traza no aparece «se pide al servidor que repinte el \
             escritorio entero» tras «sesión reactivada», el cliente no lo pidió",
            resized.0,
            resized.1,
            first.stats(),
            describe_probes(&colors)
        );
        say(format!(
            "[primera] hecho: escritorio repintado entero {:.1} s después del cambio: {}; sondas: \
             {}",
            resized_at.elapsed().as_secs_f64(),
            first.stats(),
            describe_probes(&colors)
        ));
    } else {
        // Un escritorio sin zonas claras (fondo negro, tema oscuro…): no hay
        // con qué comparar. Se dice bien alto y se exige lo de antes.
        let text = format!(
            "no se pudo comprobar el repintado completo tras cambiar de tamaño: con Win+M el \
             escritorio no tenía zonas claras ({})",
            describe_probes(&baseline)
        );
        say(&text);
        annotate("warning", &text);
        first.expect("escritorio repintado con el tamaño nuevo", PATIENCE, |w| {
            w.stats().is_desktop()
        });
        screenshot(&first.backend.frame, &shots, "6-tamano-nuevo");
    }
    // El ratón llega ya a todo el escritorio nuevo.
    for (x, y) in [(resized.0 as u16 - 3, resized.1 as u16 - 3), (20, 20)] {
        first.send(DesktopInput::PointerMove { x, y });
        first.pump(Duration::from_millis(150));
    }
    // Un espacio con medidas impares: se pide redondeado a lo que admite el
    // protocolo (ancho múltiplo de 4, en este cliente). Que el servidor lo
    // conceda tal cual depende de él: cuenta como extra.
    let (odd, rounded) = ((1203, 701), (1200, 701));
    first.send(DesktopInput::Resize {
        width: odd.0,
        height: odd.1,
    });
    let ok = first.wait(PATIENCE, |w| {
        let stats = w.stats();
        w.closed.is_some() || (stats.width, stats.height) == rounded
    });
    assert_eq!(first.closed, None, "la sesión se cayó en la fase 8");
    // Y también se repinta entero (comprobación extra: lo obligatorio ya se
    // ha visto con el primer cambio).
    let repainted = ok
        && expected.len() >= 3
        && first.wait_repainted(rounded, &expected, Duration::from_secs(30));
    extras.record(
        "un espacio de medidas impares se pide redondeado, se concede y se repinta entero",
        ok && repainted,
        format!(
            "pestaña {}×{}, se esperaba {}×{}; imagen: {}; sondas: {}",
            odd.0,
            odd.1,
            rounded.0,
            rounded.1,
            first.stats(),
            describe_probes(&probe_colors(&first.backend.frame))
        ),
    );
    screenshot(&first.backend.frame, &shots, "6c-medidas-impares");
    first.pump(Duration::from_secs(2));
    assert_eq!(
        first.closed, None,
        "la sesión se cayó tras cambiar de tamaño"
    );

    // ---------------------------------------------------------------------
    phase(9, "cierre limpio pedido por la interfaz");
    first.close();

    // ---------------------------------------------------------------------
    phase(
        10,
        "contraseña incorrecta: mensaje claro, y después la buena",
    );
    // La del «baúl» es mala: el servidor la rechaza, se pregunta de nuevo
    // (diciendo que era incorrecta) y con la buena se entra. Un solo
    // intento fallido: no hay que acercarse al bloqueo de la cuenta.
    let a = answers(false, &[&password]);
    let mut second = rig.connect("segunda", Some("esta-no-es-la-contraseña"), FIRST_SIZE, &a);
    let outcome = second.outcome();
    let asked = a.messages.lock().unwrap().clone();
    say(format!(
        "resultado: {outcome:?}; estados: {:?}; preguntas: {asked:?}",
        second.status
    ));
    assert!(
        second
            .status
            .iter()
            .any(|s| s.contains("rechazó la contraseña")),
        "debió avisarse de que el servidor rechazó la contraseña. Resultado: {outcome:?}. \
         Estados: {:?}",
        second.status
    );
    assert_eq!(
        (a.hosts(), a.secrets_asked()),
        (0, 1),
        "el certificado ya es de confianza y la contraseña se pregunta una vez"
    );
    assert!(
        asked[0].starts_with("Contraseña incorrecta.") && asked[0].contains(&user),
        "la pregunta debe decir que la contraseña era incorrecta: {asked:?}"
    );
    if let Err(error) = outcome {
        panic!("con la contraseña buena debió conectar; error: {error:?}");
    }
    assert_eq!(
        second.saved,
        vec![(rig.session.password_key(), password.clone())],
        "se guarda solo la contraseña buena"
    );
    second.expect(
        "imagen del escritorio en la segunda conexión",
        LOGON_PATIENCE,
        |w| w.stats().is_desktop(),
    );
    screenshot(&second.backend.frame, &shots, "7-segunda-conexion");
    second.close();

    // ---------------------------------------------------------------------
    phase(
        11,
        "con el sonido del equipo remoto (canales de audio estático y dinámicos)",
    );
    // Con el sonido activado la sesión debe ir igual (esto es obligatorio);
    // que el tono llegue depende del servicio de audio del servidor y de que
    // permita redirigir el sonido (en Windows Server viene prohibido: el CI
    // lo permite con fDisableCam = 0): extra. En la traza, «[rdp] sonido: el
    // servidor ofrece N formatos … por el canal …» dice si el servidor llegó
    // a abrir el sonido y por qué canal (Windows 8 y posteriores prefieren
    // el dinámico AUDIO_PLAYBACK_DVC al estático RDPSND).
    let a = answers(false, &[]);
    let mut third = rig.connect_with(
        "sonido",
        with_sound_session(&rig.session),
        Some(&password),
        FIRST_SIZE,
        &a,
    );
    if let Err(error) = third.outcome() {
        panic!(
            "con el sonido activado la conexión falló: {error:?}. Estados: {:?}",
            third.status
        );
    }
    third.expect(
        "imagen del escritorio con el sonido activado",
        LOGON_PATIENCE,
        |w| w.stats().is_desktop(),
    );
    third.pump(Duration::from_secs(5));
    let sound = dir.path().join("sonido.wav");
    // Esta conexión vuelve a la sesión de Windows que abrió la primera (sin
    // sonido): Windows debe redirigirlo igualmente al reconectar.
    let (heard, detail) = play_tone(&mut third, &sound);
    extras.record(
        "el sonido del remoto llega y se decodifica (tono de 440 Hz, sesión reconectada)",
        heard,
        detail,
    );
    if heard {
        // Para que la fase del teclado español empiece en una sesión nueva.
        log_off(third);
    } else {
        // ¿Es por volver a una sesión que empezó sin sonido? Se cierra la
        // sesión de Windows y se prueba con una nueva, que nace con él.
        say("[sonido] no llegó: se cierra la sesión de Windows (logoff) y se prueba en una nueva");
        run_remote(&mut third, "cerrar-sesion", "logoff");
        let ended = third.wait(PATIENCE, |w| w.closed.is_some());
        say(format!(
            "[sonido] tras «logoff»: sesión cerrada: {ended}; error: {:?}",
            third.closed
        ));
        if !ended {
            third.close();
        }
        let a = answers(false, &[]);
        let mut fourth = rig.connect_with(
            "sonido-nueva",
            with_sound_session(&rig.session),
            Some(&password),
            FIRST_SIZE,
            &a,
        );
        let ready = fourth.outcome().is_ok()
            && fourth.wait(LOGON_PATIENCE, |w| {
                w.closed.is_some() || w.stats().is_desktop()
            })
            && fourth.closed.is_none();
        let (heard, detail) = if ready {
            // Que termine de iniciarse la sesión antes de teclear.
            fourth.pump(Duration::from_secs(10));
            play_tone(&mut fourth, &sound)
        } else {
            (
                false,
                format!(
                    "no se pudo abrir la sesión nueva: estados {:?}; cierre {:?}",
                    fourth.status, fourth.closed
                ),
            )
        };
        extras.record(
            "el sonido del remoto llega y se decodifica (tono de 440 Hz, sesión nueva)",
            heard,
            detail,
        );
        if fourth.closed.is_none() {
            // Para que la fase del teclado español empiece en una sesión
            // nueva.
            log_off(fourth);
        }
    }

    // ---------------------------------------------------------------------
    phase(
        12,
        "extra: teclado español (lo que va con AltGr y la eñe) y Ctrl+Alt+Supr",
    );
    // Con la distribución española anunciada, el texto se teclea con sus
    // teclas (AltGr incluido). La sesión anterior se cerró con «logoff», así
    // que esta es nueva y Windows adopta la distribución anunciada (al volver
    // a una sesión que ya existía se queda con la suya, y lo copiado de
    // vuelta sale cambiado: el detalle lo enseña). En la traza: «teclado: se
    // anuncia la distribución 0000040A».
    let mut spanish = rig.session.clone();
    spanish.rdp.keyboard = "es".into();
    let a = answers(false, &[]);
    let mut fifth = rig.connect_with("teclado-es", spanish, Some(&password), FIRST_SIZE, &a);
    let ready = fifth.outcome().is_ok()
        && fifth.wait(LOGON_PATIENCE, |w| {
            w.closed.is_some() || w.stats().is_desktop()
        })
        && fifth.closed.is_none();
    if ready {
        fifth.pump(Duration::from_secs(5));
        let text = "godremote-es ñÑ@#€[]{}\\|ç¿¡/-=?";
        let (ok, detail) = copy_from_run_box(&mut fifth, 2, "teclado-es", text, |w| {
            w.send(DesktopInput::Text(text.into()));
        });
        extras.record(
            "teclado español: ñ, AltGr y los signos llegan tal cual",
            ok,
            detail,
        );
        // Lo mismo con «Teclear», que va tecla a tecla y más despacio, y con
        // vocales con tilde (que no tienen tecla propia y van como Unicode).
        let text = "godremote-teclear Ñandú 5€ @#[]{}\\|ç¿¡/-=? áÉü";
        let (ok, detail) = copy_from_run_box(&mut fifth, 2, "teclear", text, |w| {
            let already = w.typed;
            w.send(DesktopInput::Type(TypedText::from_clipboard(text)));
            w.wait(PATIENCE, |w| w.closed.is_some() || w.typed > already);
        });
        extras.record(
            "«Teclear»: el texto llega entero a su ritmo, con tildes, ñ, € y signos",
            ok,
            detail,
        );
        // Ctrl+Alt+Supr (lo que envían el botón y Ctrl+Alt+Fin): Windows
        // enseña su pantalla de seguridad; Escape la cierra.
        fifth.release_modifiers();
        let before = fifth.stats().digest;
        for key in [KeyCode::Control, KeyCode::Alt, KeyCode::Delete] {
            fifth.key(key, true);
        }
        for key in [KeyCode::Delete, KeyCode::Alt, KeyCode::Control] {
            fifth.key(key, false);
        }
        let changed = fifth.wait(Duration::from_secs(15), |w| {
            w.closed.is_some() || w.stats().digest != before
        });
        fifth.pump(Duration::from_secs(2));
        numbered_shot(&fifth, "ctrl-alt-supr");
        extras.record(
            "Ctrl+Alt+Supr abre la pantalla de seguridad de Windows",
            changed && fifth.closed.is_none(),
            format!("imagen: {}", fifth.stats()),
        );
        fifth.tap(KeyCode::Escape);
        fifth.pump(Duration::from_secs(3));
        numbered_shot(&fifth, "tras-escape");
    } else {
        extras.record(
            "teclado español: ñ, AltGr y los signos llegan tal cual",
            false,
            format!(
                "no se pudo abrir la sesión: estados {:?}; cierre {:?}",
                fifth.status, fifth.closed
            ),
        );
    }
    if fifth.closed.is_none() {
        fifth.close();
    }

    // ---------------------------------------------------------------------
    extras.finish();
    let verified = extras.results.iter().filter(|(_, ok, _)| *ok).count();
    let summary = format!(
        "cliente RDP integrado contra Windows ({host}:{port}): NLA, certificado, escritorio, \
         ratón y teclado, cambio de tamaño en caliente, contraseña incorrecta, sesión con sonido \
         y cierre limpio, CORRECTO; comprobaciones extra verificadas: {verified} de {}",
        extras.results.len()
    );
    say(&summary);
    annotate("notice", &summary);
}
