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
//! tamaño del escritorio sin reconectar (canal «Display Control»), cambiar de
//! contraseña mala a buena con un mensaje claro, conectar con el sonido
//! activado y cerrar limpio.
//!
//! Va muy habladora a propósito (qué fase, qué negocia el servidor, qué
//! error exacto): nadie puede depurarla en un Windows a mano, así que un
//! fallo en el CI debe entenderse leyendo el registro.
#![cfg(all(windows, feature = "rdp-integrado"))]

mod common;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use common::{Answers, answers, prompter};
use godremote::desktop::files::{FileEvent, FileOrder, RemoteFiles};
use godremote::desktop::{
    DesktopBackend, DesktopEvent, DesktopInput, KeyCode, MouseButton, SharedFrame,
};
use godremote::model::{Protocol, Session};
use godremote::{paths, rdp_client};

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

/// Ejecuta una orden en el Windows remoto con el cuadro «Ejecutar» (Win+R),
/// tecleándola como lo haría el usuario.
fn run_remote(watch: &mut Watch, command: &str) {
    say(format!("[{}] Win+R y se teclea: {command}", watch.name));
    let before = watch.stats().digest;
    watch.key(KeyCode::Meta, true);
    watch.tap(KeyCode::Letter(b'r'));
    watch.key(KeyCode::Meta, false);
    // El cuadro tarda un instante en abrirse y tomar el foco.
    let opened = watch.wait(Duration::from_secs(8), |w| w.stats().digest != before);
    say(format!(
        "[{}] la imagen {} tras Win+R",
        watch.name,
        if opened { "cambió" } else { "NO cambió" }
    ));
    watch.pump(Duration::from_millis(1500));
    watch.send(DesktopInput::Text(command.into()));
    watch.pump(Duration::from_millis(500));
    watch.tap(KeyCode::Enter);
}

/// Ejecuta `command` en el remoto (hasta `attempts` veces) y espera a que
/// llegue al portapapeles local un texto que contenga `expected`.
fn clipboard_roundtrip(
    watch: &mut Watch,
    attempts: u32,
    command: &str,
    expected: &str,
) -> (bool, String) {
    for attempt in 1..=attempts {
        let already = watch.clipboard.len();
        run_remote(watch, command);
        let arrived = watch.wait(Duration::from_secs(30), |w| {
            w.closed.is_some() || w.clipboard[already..].iter().any(|t| t.contains(expected))
        });
        if watch.closed.is_some() {
            return (false, "la sesión se cerró".into());
        }
        if arrived {
            return (true, format!("llegó {expected:?} (intento {attempt})"));
        }
        say(format!(
            "[{}] intento {attempt}: no llegó {expected:?}; recibido desde entonces: {:?}",
            watch.name,
            &watch.clipboard[already..]
        ));
        // Por si quedó algo abierto que se haya comido las teclas.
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
    run_remote(
        watch,
        "powershell -NoProfile -Command \"Set-Content -Path $env:TEMP\\godremote-bajada.txt -Value \
         'godremote-bajada-ok'; Set-Clipboard -Path $env:TEMP\\godremote-bajada.txt\"",
    );
    watch.wait(Duration::from_secs(30), |w| {
        w.closed.is_some() || remote_list(&w.files[already..]).is_some()
    });
    let Some(list) = remote_list(&watch.files[already..]) else {
        return (
            false,
            format!(
                "no llegó la lista de ficheros copiados; avisos: {:?}",
                &watch.files[already..]
            ),
        );
    };
    say(format!("[{}] lista del remoto: {list:?}", watch.name));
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
        format!("aviso: {notice:?}; contenido guardado: {saved:?}"),
    )
}

/// De este equipo al remoto: se ofrece un fichero, se pega con Ctrl+V en una
/// carpeta abierta en el Explorador remoto y se comprueba lo pegado.
fn upload_check(watch: &mut Watch, local: &Path, attempts: u32) -> (bool, String) {
    std::fs::write(local, "godremote-subida-ok").unwrap();
    let before = watch.files.len();
    watch.send(DesktopInput::Files(FileOrder::Offer(vec![
        local.to_path_buf(),
    ])));
    watch.wait(Duration::from_secs(20), |w| {
        w.closed.is_some() || first_notice(&w.files[before..]).is_some()
    });
    let notice = first_notice(&watch.files[before..]);
    if !notice.as_ref().is_some_and(|(_, error)| !error) {
        return (false, format!("no se pudo ofrecer el fichero: {notice:?}"));
    }
    run_remote(
        watch,
        "cmd /c mkdir \"%TEMP%\\gr-pegado\" & start \"\" explorer \"%TEMP%\\gr-pegado\"",
    );
    // Que el Explorador se abra y tome el foco.
    watch.pump(Duration::from_secs(6));
    say(format!("[{}] Ctrl+V en el Explorador remoto", watch.name));
    watch.key(KeyCode::Control, true);
    watch.tap(KeyCode::Letter(b'v'));
    watch.key(KeyCode::Control, false);
    watch.pump(Duration::from_secs(6));
    screenshot(
        &watch.backend.frame,
        &watch._shot.dir,
        "5-explorador-pegado",
    );
    // (El Explorador se queda abierto: cerrarlo con Alt+F4 sin estar seguro
    // de que tiene el foco abriría el diálogo de apagar Windows.) Si el
    // Ctrl+V no fue a él sino al escritorio, el fichero estará allí.
    let (ok, detail) = clipboard_roundtrip(
        watch,
        attempts,
        "cmd /c type \"%TEMP%\\gr-pegado\\godremote-subida.txt\" \
         \"%USERPROFILE%\\Desktop\\godremote-subida.txt\" 2>nul | clip",
        "godremote-subida-ok",
    );
    (ok, format!("oferta: {notice:?}; {detail}"))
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
        "cmd /c echo godremote-teclado-ok|clip",
        "godremote-teclado-ok",
    );
    extras.record("teclado ASCII y portapapeles remoto → local", ok, detail);
    // Si ni eso ha ido (el escritorio no está para teclear órdenes), lo
    // demás se intenta una sola vez: no merece esperar el doble.
    let attempts = if ok { 2 } else { 1 };
    // Caracteres que no están en un teclado estadounidense: viajan como
    // eventos Unicode.
    let (ok, detail) = clipboard_roundtrip(
        &mut first,
        attempts,
        "powershell -NoProfile -Command \"Set-Clipboard -Value 'godremote ñ€ unicode'\"",
        "godremote ñ€ unicode",
    );
    extras.record(
        "texto no ASCII (eventos Unicode) hasta el remoto",
        ok,
        detail,
    );
    assert_eq!(first.closed, None, "la sesión se cayó en la fase 5");

    // ---------------------------------------------------------------------
    phase(6, "extra: portapapeles de este equipo → remoto → vuelta");
    first.send(DesktopInput::ClipboardText("ida-ñ-123".into()));
    first.pump(Duration::from_secs(2));
    let (ok, detail) = clipboard_roundtrip(
        &mut first,
        attempts,
        "powershell -NoProfile -Command \"Set-Clipboard -Value ('vuelta:' + (Get-Clipboard))\"",
        "vuelta:ida-ñ-123",
    );
    extras.record("portapapeles local → remoto (y vuelta)", ok, detail);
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
        let (ok, detail) = upload_check(
            &mut first,
            &dir.path().join("godremote-subida.txt"),
            attempts,
        );
        extras.record(
            "fichero ofrecido desde aquí → pegado en el Explorador remoto",
            ok,
            detail,
        );
    }
    assert_eq!(first.closed, None, "la sesión se cayó en la fase 7");

    // ---------------------------------------------------------------------
    phase(8, "cambio de tamaño en caliente (canal «Display Control»)");
    // La pestaña ofrece otro espacio: el cliente se lo pide al servidor
    // (pasado un pequeño retardo) y este reactiva la sesión con el escritorio
    // nuevo, sin reconectar. En la traza («[rdp] …») se ve si el canal llegó
    // a abrirse, qué se pidió y con qué tamaño se reactivó.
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
    say(format!(
        "[primera] escritorio con el tamaño nuevo: {}",
        first.stats()
    ));
    // El escritorio nuevo empieza en negro: el servidor debe repintarlo.
    first.expect("escritorio repintado con el tamaño nuevo", PATIENCE, |w| {
        w.stats().is_desktop()
    });
    screenshot(&first.backend.frame, &shots, "6-tamano-nuevo");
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
    extras.record(
        "un espacio de medidas impares se pide redondeado y se concede",
        ok,
        format!(
            "pestaña {}×{}, se esperaba {}×{}; imagen: {}",
            odd.0,
            odd.1,
            rounded.0,
            rounded.1,
            first.stats()
        ),
    );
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
        "con el sonido del equipo remoto (canales RDPSND y RDPDR)",
    );
    // Con el sonido activado la sesión debe ir igual (esto es obligatorio);
    // que el tono llegue depende del servicio de audio del servidor: extra.
    let mut with_sound = rig.session.clone();
    with_sound.rdp.audio = true;
    let a = answers(false, &[]);
    let mut third = rig.connect_with("sonido", with_sound, Some(&password), FIRST_SIZE, &a);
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
    let before = sound_stats(&sound);
    say(format!("[sonido] WAV antes del tono: {before:?}"));
    third.send(DesktopInput::ClipboardText(TONE_SCRIPT.into()));
    third.pump(Duration::from_secs(2));
    run_remote(
        &mut third,
        "powershell -NoProfile -WindowStyle Hidden -Command \"iex (Get-Clipboard -Raw)\"",
    );
    third.pump(Duration::from_secs(10));
    let after = sound_stats(&sound);
    say(format!(
        "[sonido] WAV tras el tono (muestras por canal, pico, cruces): {after:?}"
    ));
    // Un segundo de 440 Hz son unos 880 cruces por cero.
    let heard = after.as_ref().is_ok_and(|(samples, peak, crossings)| {
        *samples >= 24_000 && *peak >= 2_000 && *crossings >= 600
    });
    extras.record(
        "el sonido del remoto llega y se decodifica (tono de 440 Hz)",
        heard,
        format!("antes: {before:?}; después: {after:?}"),
    );
    third.close();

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
