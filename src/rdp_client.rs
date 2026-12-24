//! Cliente RDP integrado, sobre IronRDP (Rust puro) y TLS de rustls.
//!
//! [`spawn`] lanza una tarea en segundo plano que conecta (X.224 → TLS →
//! NLA/CredSSP si el servidor lo pide → sesión activa), pinta el escritorio
//! remoto en un [`Framebuffer`] compartido y traduce los [`DesktopInput`] de
//! la interfaz a eventos RDP.
//!
//! El certificado TLS del servidor no se valida contra ninguna autoridad (en
//! RDP lo habitual son certificados autofirmados): la confianza es «a la
//! primera» (TOFU) por huella, con [`crate::trust`], y se decide siempre
//! antes de enviar ninguna credencial.
//!
//! Para depurar, con la variable de entorno `GODREMOTE_RDP_TRACE` se anotan
//! en la salida de errores los pasos del protocolo (qué seguridad se negocia,
//! tamaños, canales, reactivaciones…). Nunca se anotan credenciales. Con
//! `GODREMOTE_RDP_SONIDO_WAV=fichero.wav`, el sonido del remoto (si está
//! activado en la sesión) se guarda en ese fichero en vez de sonar.

use std::collections::VecDeque;
use std::sync::{Arc, MutexGuard, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use ironrdp_cliprdr::CliprdrClient;
use ironrdp_connector::connection_activation::{
    ConnectionActivationSequence, ConnectionActivationState,
};
use ironrdp_connector::credssp::CredsspSequence;
use ironrdp_connector::sspi::generator::NetworkRequest;
use ironrdp_connector::{
    BitmapConfig, ClientConnector, ClientConnectorState, Config, ConnectionResult, ConnectorError,
    ConnectorErrorKind, ConnectorResult, Credentials, DesktopSize, Sequence as _, ServerName,
};
use ironrdp_core::WriteBuf;
use ironrdp_displaycontrol::client::DisplayControlClient;
use ironrdp_dvc::DrdynvcClient;
use ironrdp_graphics::image_processing::PixelFormat;
use ironrdp_pdu::gcc::{ConnectionType, KeyboardType};
use ironrdp_pdu::geometry::InclusiveRectangle;
use ironrdp_pdu::nego::{FailureCode, SecurityProtocol};
use ironrdp_pdu::rdp::capability_sets::{
    MajorPlatformType, RailSupportLevel, client_codecs_capabilities,
};
use ironrdp_pdu::rdp::client_info::{CompressionType, PerformanceFlags, TimezoneInfo};
use ironrdp_session::image::DecodedImage;
use ironrdp_session::{
    ActiveStage, ActiveStageBuilder, ActiveStageOutput, GracefulDisconnectReason, SessionError,
};
use ironrdp_tokio::{FramedWrite as _, TokioFramed, split_tokio_framed};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio_rustls::client::TlsStream;

use crate::changed_key::{self, ChangedKey};
use crate::desktop::{
    CursorShape, DesktopBackend, DesktopEvent, DesktopInput, Framebuffer, SharedFrame,
    typing::Typist,
};
use crate::i18n::tr;
use crate::model::Session;
use crate::rdp::keyboard::{self, Detection, Layout};
use crate::ssh::{Endpoint, NetStream, Prompter, Route};
use crate::trf;
use crate::trust::{self, TrustStatus};

mod audio;
mod clipboard;
mod cursor;
mod files;
mod input;
mod pacing;
mod resize;
mod tls;

use self::clipboard::{ClipChannel, ClipSignal, Clipboard, with_cliprdr};
use self::cursor::RemotePointer;
use self::input::InputEncoder;
use self::pacing::InputPacer;
use self::resize::ResizeTracker;

/// Límite de cada fase posterior a la conexión TCP (negociación, TLS,
/// autenticación, reactivación).
const PHASE_TIMEOUT: Duration = Duration::from_secs(30);
/// Margen para que el servidor confirme un cierre ordenado.
const CLOSE_GRACE: Duration = Duration::from_secs(2);
const MAX_PASSWORD_ATTEMPTS: u32 = 3;
/// Tamaños de escritorio que admite el protocolo.
const MIN_SIZE: u16 = 200;
const MAX_SIZE: u16 = 8192;
/// Eventos de entrada que se recogen como mucho de una vez de la interfaz
/// (el envío al servidor va luego a trozos: véase `pacing`).
const MAX_INPUT_BATCH: usize = 128;

type TlsFramed = TokioFramed<TlsStream<NetStream>>;

/// ¿Se ha pedido la traza del protocolo (`GODREMOTE_RDP_TRACE`)?
fn tracing() -> bool {
    static TRACE: OnceLock<bool> = OnceLock::new();
    *TRACE.get_or_init(|| std::env::var_os("GODREMOTE_RDP_TRACE").is_some_and(|v| !v.is_empty()))
}

/// Anota un paso del protocolo en la salida de errores, si se ha pedido la
/// traza. Es un registro para depurar: no se traduce.
macro_rules! trace {
    ($($arg:tt)*) => {
        if tracing() {
            eprintln!("[rdp] {}", format_args!($($arg)*));
        }
    };
}

/// Distribución de teclado de la sesión: la que se anuncia al servidor y la
/// tabla con la que se teclea (véase [`crate::rdp::keyboard`]).
#[derive(Debug, Clone, Copy)]
struct Keyboard {
    klid: u32,
    /// Ninguna: una distribución fuera del catálogo (el texto va como
    /// Unicode).
    layout: Option<&'static Layout>,
}

/// La distribución que pide la sesión (`rdp.keyboard`).
enum KeyboardChoice {
    /// Una del catálogo, elegida en los ajustes.
    Fixed(&'static Layout),
    /// La de este equipo, ya averiguada: en Windows es la de la ventana, y
    /// hay que preguntarla desde su hilo (el que abre la sesión).
    Detected(Detection),
    /// La de este equipo, por averiguar: fuera de Windows puede hacer falta
    /// ejecutar alguna orden, y se hace en segundo plano.
    Detect,
}

impl KeyboardChoice {
    fn of(session: &Session) -> Self {
        match keyboard::by_id(&session.rdp.keyboard) {
            Some(layout) => Self::Fixed(layout),
            None if cfg!(windows) => Self::Detected(keyboard::detect()),
            None => Self::Detect,
        }
    }

    async fn resolve(self) -> Keyboard {
        let detection = match self {
            Self::Fixed(layout) => {
                trace!(
                    "teclado: se anuncia la distribución {:08X} («{}», elegida en los ajustes)",
                    layout.klid, layout.id
                );
                return Keyboard {
                    klid: layout.klid,
                    layout: Some(layout),
                };
            }
            Self::Detected(detection) => detection,
            Self::Detect => tokio::task::spawn_blocking(keyboard::detect)
                .await
                .unwrap_or(None),
        };
        match detection {
            Some((detected, source)) => {
                trace!(
                    "teclado: se anuncia la distribución {:08X} ({}, la de este equipo según {source}){}",
                    detected.klid(),
                    detected.layout().map_or("fuera del catálogo", |l| l.id),
                    if detected.layout().is_none() {
                        "; el texto irá como Unicode"
                    } else {
                        ""
                    }
                );
                Keyboard {
                    klid: detected.klid(),
                    layout: detected.layout(),
                }
            }
            None => {
                trace!(
                    "teclado: no se pudo averiguar la distribución de este equipo: se anuncia la \
                     estadounidense"
                );
                Keyboard {
                    klid: keyboard::US.klid,
                    layout: Some(&keyboard::US),
                }
            }
        }
    }
}

/// Envía avisos a la interfaz y la despierta.
#[derive(Clone)]
struct Emitter {
    tx: std::sync::mpsc::Sender<DesktopEvent>,
    prompter: Prompter,
}

impl Emitter {
    fn emit(&self, event: DesktopEvent) {
        let _ = self.tx.send(event);
        self.prompter.wake();
    }

    fn status(&self, text: impl Into<String>) {
        self.emit(DesktopEvent::Status(text.into()));
    }
}

/// Abre una sesión RDP en segundo plano.
///
/// `password` es la contraseña guardada en el baúl (si no hay, se pregunta al
/// usuario) y `size` el tamaño de escritorio deseado en píxeles. El servidor
/// puede imponer otro: el [`Framebuffer`] tiene el negociado al llegar
/// [`DesktopEvent::Connected`], y aún puede cambiar después si el servidor
/// reactiva la sesión con otra resolución (cambia entonces su `epoch`).
pub fn spawn(
    rt: &tokio::runtime::Handle,
    session: Session,
    password: Option<String>,
    size: (u16, u16),
    prompter: Prompter,
) -> DesktopBackend {
    spawn_via(rt, session, password, size, None, prompter)
}

/// Como [`spawn`], llegando al servidor a través de saltos SSH (`via` es el
/// último salto de la cadena). El certificado y las credenciales se siguen
/// asociando al nombre y puerto reales del servidor RDP.
pub fn spawn_via(
    rt: &tokio::runtime::Handle,
    session: Session,
    password: Option<String>,
    size: (u16, u16),
    via: Option<Endpoint>,
    prompter: Prompter,
) -> DesktopBackend {
    let (input_tx, input_rx) = mpsc::unbounded_channel();
    let (ev_tx, ev_rx) = std::sync::mpsc::channel();
    let size = clamp_size(size);
    let frame = Framebuffer::shared(u32::from(size.0), u32::from(size.1));
    let emit = Emitter {
        tx: ev_tx,
        prompter,
    };
    let task_frame = frame.clone();
    let keyboard = KeyboardChoice::of(&session);
    rt.spawn(async move {
        // La sesión corre en su propia tarea: así un fallo interno (un pánico
        // al decodificar datos del servidor) acaba como un cierre con error
        // y no como una pestaña que se queda muda.
        let inner = tokio::spawn(run(
            session,
            password,
            size,
            via,
            keyboard,
            emit.clone(),
            input_rx,
            task_frame,
        ));
        let error = match inner.await {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(format!("{e:#}")),
            Err(_) => Some(tr("Error interno del cliente RDP").to_string()),
        };
        emit.emit(DesktopEvent::Closed(error));
    });
    DesktopBackend {
        input: input_tx,
        events: ev_rx,
        frame,
    }
}

/// El tamaño de escritorio que impone el servidor, si es admisible: uno
/// desmesurado obligaría a reservar gigas de memoria para la imagen.
fn checked_size(size: DesktopSize) -> Result<DesktopSize> {
    let valid = 1..=MAX_SIZE;
    if !valid.contains(&size.width) || !valid.contains(&size.height) {
        bail!(
            "{}",
            trf!(
                "El servidor anunció un tamaño de escritorio no válido ({width}×{height})",
                width = size.width,
                height = size.height
            )
        );
    }
    Ok(size)
}

/// Ajusta el tamaño pedido a lo que admite RDP: entre 200 y 8192 píxeles y
/// con el ancho múltiplo de 4.
fn clamp_size((width, height): (u16, u16)) -> (u16, u16) {
    (
        width.clamp(MIN_SIZE, MAX_SIZE) & !3,
        height.clamp(MIN_SIZE, MAX_SIZE),
    )
}

#[allow(clippy::too_many_arguments)]
async fn run(
    session: Session,
    password: Option<String>,
    size: (u16, u16),
    via: Option<Endpoint>,
    keyboard: KeyboardChoice,
    emit: Emitter,
    mut input_rx: mpsc::UnboundedReceiver<DesktopInput>,
    frame: SharedFrame,
) -> Result<()> {
    let keyboard = keyboard.resolve().await;
    let mut clipboard = Clipboard::new(session.rdp.clipboard);
    let (clip_tx, mut clip_rx) = mpsc::unbounded_channel();
    let clip_tx = session.rdp.clipboard.then_some(clip_tx);
    let sound = open_sound(&session, &emit).await;

    // Mientras se conecta se atiende ya la entrada: cerrar la pestaña cancela
    // la conexión, y el portapapeles local y el tamaño de la pestaña se
    // recuerdan para atenderlos luego.
    let mut tab_size = None;
    let established = tokio::select! {
        result = connect(
            &session,
            password,
            size,
            via.as_ref(),
            keyboard,
            &emit,
            clip_tx,
            sound,
        ) => result?,
        () = wait_close(&mut input_rx, &mut clipboard, &mut tab_size) => return Ok(()),
    };

    let desktop = checked_size(established.result.desktop_size)?;
    trace!(
        "sesión establecida: escritorio {}×{} (pedido {}×{}), canal E/S {}, canal de usuario {}, \
         compresión {:?}, entrada {:?}",
        desktop.width,
        desktop.height,
        size.0,
        size.1,
        established.result.io_channel_id,
        established.result.user_channel_id,
        established.result.compression_type,
        established.result.input_flags,
    );
    lock(&frame).resize(u32::from(desktop.width), u32::from(desktop.height));
    if !established.to_save.is_empty() {
        emit.emit(DesktopEvent::SaveSecrets(established.to_save.clone()));
    }
    emit.emit(DesktopEvent::Connected);
    emit.emit(match keyboard.layout {
        Some(layout) => DesktopEvent::Keyboard {
            short: layout.id.to_ascii_uppercase(),
            name: layout.label().to_string(),
        },
        None => DesktopEvent::Keyboard {
            short: "Unicode".into(),
            name: keyboard::Detected::Other(keyboard.klid).describe(),
        },
    });

    // (La cadena de saltos, si la hay, debe vivir mientras dure la sesión.)
    let Established {
        framed,
        result,
        _route,
        ..
    } = established;
    let mut close_requested = false;
    let result = active_session(
        framed,
        result,
        keyboard.layout,
        tab_size,
        &mut input_rx,
        &mut clip_rx,
        &mut clipboard,
        &frame,
        &emit,
        &mut close_requested,
    )
    .await;
    match &result {
        Ok(()) => trace!("fin de la sesión (cierre pedido: {close_requested})"),
        Err(e) => trace!("fin de la sesión con error (cierre pedido: {close_requested}): {e:#}"),
    }
    // Una vez pedido el cierre, da igual cómo termine la conexión (lo normal
    // es que el servidor la corte sin más).
    if close_requested { Ok(()) } else { result }
}

/// La salida de audio para el sonido del remoto, si se quiere y se puede
/// abrir (una sola vez por sesión: vale para todos los intentos de conexión).
/// Si no se puede, se avisa una vez y la sesión sigue sin sonido.
async fn open_sound(session: &Session, emit: &Emitter) -> Option<Arc<dyn audio::Sink>> {
    if !session.rdp.audio {
        return None;
    }
    // (Para depurar: el sonido a un fichero WAV en vez de a los altavoces.)
    if let Some(path) = std::env::var_os(audio::WAV_ENV).filter(|p| !p.is_empty()) {
        let path = std::path::PathBuf::from(path);
        match audio::WavFile::create(&path) {
            Ok(wav) => {
                trace!("sonido: se guarda en {}", path.display());
                return Some(Arc::new(wav));
            }
            Err(error) => trace!("sonido: no se pudo crear {}: {error}", path.display()),
        }
    }
    let opened = tokio::task::spawn_blocking(audio::Output::open)
        .await
        .unwrap_or_else(|_| Err(tr("error interno").to_string()));
    match opened {
        Ok(output) => {
            trace!(
                "sonido: salida de audio abierta ({:?})",
                audio::Sink::layout(&output)
            );
            Some(Arc::new(output))
        }
        Err(error) => {
            trace!("sonido: no se pudo abrir la salida de audio: {error}");
            emit.emit(DesktopEvent::Notice {
                text: trf!(
                    "🔇 Sin sonido: no se pudo abrir la salida de audio de este equipo ({error})",
                    error
                ),
                error: false,
            });
            None
        }
    }
}

/// Espera a que la interfaz pida cerrar (o suelte el canal de entrada).
/// Entretanto recuerda el portapapeles local y el último espacio que ofreció
/// la pestaña (`tab_size`).
async fn wait_close(
    input_rx: &mut mpsc::UnboundedReceiver<DesktopInput>,
    clipboard: &mut Clipboard,
    tab_size: &mut Option<(u32, u32)>,
) {
    loop {
        match input_rx.recv().await {
            None | Some(DesktopInput::Close) => return,
            Some(DesktopInput::ClipboardText(text)) => clipboard.remember_local(text),
            Some(DesktopInput::Resize { width, height }) => *tab_size = Some((width, height)),
            Some(_) => {}
        }
    }
}

fn lock(frame: &SharedFrame) -> MutexGuard<'_, Framebuffer> {
    // Un pánico de la interfaz con el cerrojo tomado no debe tumbar la sesión.
    frame
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ---------------------------------------------------------------------------
// Conexión
// ---------------------------------------------------------------------------

/// Sesión establecida, lista para la fase activa.
struct Established {
    framed: TlsFramed,
    result: ConnectionResult,
    /// Secretos validados que el usuario pidió guardar.
    to_save: Vec<(String, String)>,
    /// Cadena de saltos SSH (si la hay): debe vivir mientras dure la sesión.
    _route: Option<Route>,
}

/// Resultado de un intento de conexión.
enum Attempt {
    Connected(Box<Established>),
    /// Hubo que esperar al usuario: se reconecta con una conexión nueva para
    /// no depender de los tiempos de espera del servidor.
    Retry,
    /// El servidor rechazó las credenciales (con el detalle que dio).
    AuthRejected(String),
}

/// Datos fijos de la conexión.
struct Target<'a> {
    session: &'a Session,
    host: String,
    port: u16,
    user: String,
    domain: Option<String>,
    size: (u16, u16),
    keyboard: Keyboard,
    emit: &'a Emitter,
    clip_tx: Option<mpsc::UnboundedSender<ClipSignal>>,
    /// Salida para el sonido del remoto (si se quiere y se pudo abrir).
    sound: Option<Arc<dyn audio::Sink>>,
    /// Camino hasta el servidor: directo o por una cadena de saltos SSH.
    route: Route,
}

/// Contraseña en uso y si el usuario pidió guardarla.
struct Secret {
    password: Option<String>,
    save: bool,
    /// Veces que el servidor la ha rechazado.
    rejected: u32,
}

#[allow(clippy::too_many_arguments)]
async fn connect(
    session: &Session,
    password: Option<String>,
    size: (u16, u16),
    via: Option<&Endpoint>,
    keyboard: Keyboard,
    emit: &Emitter,
    clip_tx: Option<mpsc::UnboundedSender<ClipSignal>>,
    sound: Option<Arc<dyn audio::Sink>>,
) -> Result<Established> {
    // Primero la cadena de saltos SSH (si la hay); se reutiliza en cada
    // intento de conexión con el servidor RDP.
    let status = |text: String| emit.status(text);
    // La contraseña (y el usuario, si falta) pueden salir de KeePass.
    let (keepass, password) =
        crate::keepass::fill_password(session, password, &emit.prompter, &status).await;
    let noticed;
    let (session, emit) = match &keepass {
        Some(filled) => {
            noticed = Emitter {
                tx: emit.tx.clone(),
                prompter: filled.prompter.clone(),
            };
            (&filled.session, &noticed)
        }
        None => (session, emit),
    };
    let (route, hop_secrets) = Route::establish(via, &emit.prompter, &status).await?;
    let route = route
        .without_proxy(session.bypass_proxy)
        .with_keepalive(crate::keepalive::for_session(session));
    if !hop_secrets.is_empty() {
        emit.emit(DesktopEvent::SaveSecrets(hop_secrets));
    }
    let target = Target {
        session,
        host: session.host.trim().to_string(),
        port: session.port,
        user: session.username.trim().to_string(),
        domain: Some(session.rdp.domain.trim())
            .filter(|d| !d.is_empty())
            .map(str::to_string),
        size,
        keyboard,
        emit,
        clip_tx,
        sound,
        route,
    };
    let mut secret = Secret {
        password,
        save: false,
        rejected: 0,
    };
    // Como mucho: una reconexión tras preguntar al usuario y otra por cada
    // contraseña rechazada. El tope es solo una salvaguarda.
    for _ in 0..(MAX_PASSWORD_ATTEMPTS + 2) {
        let outcome = loop {
            match attempt(&target, &mut secret).await {
                Ok(outcome) => break outcome,
                // Si es que el certificado no es el guardado, se pregunta con
                // esa conexión ya cerrada y, si se sustituye, se abre otra.
                Err(e) => {
                    changed_key::settle(e, session, false, &emit.prompter, &status).await?;
                }
            }
        };
        match outcome {
            Attempt::Connected(mut established) => {
                established._route = Some(target.route);
                return Ok(*established);
            }
            Attempt::Retry => {}
            Attempt::AuthRejected(detail) => {
                secret.rejected += 1;
                trace!(
                    "credenciales rechazadas ({} de {MAX_PASSWORD_ATTEMPTS}): {detail}",
                    secret.rejected
                );
                if secret.rejected >= MAX_PASSWORD_ATTEMPTS {
                    bail!(
                        "{}",
                        trf!(
                            "Autenticación fallida: usuario o contraseña incorrectos ({detail})",
                            detail
                        )
                    );
                }
                emit.status(tr("El servidor rechazó la contraseña"));
                // El servidor ya es de confianza: se pregunta aquí mismo y el
                // siguiente intento va directo a autenticarse.
                secret.password = None;
                secret.save = false;
                ask_password(&target, &mut secret).await?;
            }
        }
    }
    bail!("{}", tr("No se pudo completar la conexión"))
}

/// Pide la contraseña al usuario (solo tras confiar en el servidor).
async fn ask_password(target: &Target<'_>, secret: &mut Secret) -> Result<()> {
    let Target { user, host, .. } = target;
    let message = if secret.rejected == 0 {
        trf!("Contraseña de {user} en {host}", user, host)
    } else {
        trf!(
            "Contraseña incorrecta. Contraseña de {user} en {host}",
            user,
            host
        )
    };
    let can_save = target.session.can_save_secrets();
    let answer = target
        .emit
        .prompter
        .secret(tr("Escritorio remoto"), &message, false, can_save)
        .await
        .ok_or_else(|| anyhow!("{}", tr("Autenticación cancelada")))?;
    secret.password = Some(answer.value);
    secret.save = answer.save && can_save;
    Ok(())
}

/// Aplica el límite de tiempo de una fase de la conexión. `what` dice, ya
/// traducido, qué se estaba haciendo («negociando TLS»).
async fn phase<T>(what: &'static str, fut: impl Future<Output = T>) -> Result<T> {
    tokio::time::timeout(PHASE_TIMEOUT, fut)
        .await
        .map_err(|_| anyhow!("{}", trf!("Tiempo de espera agotado {what}", what)))
}

/// La negociación TLS de una conexión, para el diagnóstico de conexión
/// (tras la negociación X.224, ya hecha): el certificado del servidor, en
/// DER, y qué versión y qué cifrado se han acordado.
pub async fn tls_certificate(
    stream: NetStream,
    host: String,
    peer_ip: std::net::IpAddr,
) -> Result<(Vec<u8>, String)> {
    let tls = tls::upgrade(stream, host, peer_ip).await?;
    let connection = tls.get_ref().1;
    let certificate = connection
        .peer_certificates()
        .and_then(|chain| chain.first())
        .map(|cert| cert.as_ref().to_vec())
        .ok_or_else(|| anyhow!("{}", tr("El servidor no presentó ningún certificado TLS")))?;
    let mut agreed = vec![];
    if let Some(version) = connection.protocol_version() {
        agreed.push(format!("{version:?}"));
    }
    if let Some(suite) = connection.negotiated_cipher_suite() {
        agreed.push(format!("{:?}", suite.suite()));
    }
    Ok((certificate, agreed.join(", ")))
}

async fn attempt(target: &Target<'_>, secret: &mut Secret) -> Result<Attempt> {
    let Target {
        host, port, emit, ..
    } = target;
    let port = *port;

    emit.status(trf!("Conectando a {host}:{port}…", host, port));
    let connection = target.route.connect_with_addr(host, port).await?;
    trace!(
        "TCP con {host}:{port} abierto (local {:?}, remoto {:?})",
        connection.local_addr, connection.peer_addr
    );
    let stream = connection.stream;
    // A través de un salto no hay socket propio: se usan direcciones neutras.
    let client_addr = connection
        .local_addr
        .unwrap_or_else(|| std::net::SocketAddr::from(([127, 0, 0, 1], 0)));
    let peer_ip = connection
        .peer_addr
        .map_or(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), |a| {
            a.ip()
        });

    emit.status(tr("Negociando seguridad…"));
    // La negociación va en claro y antes de saber con quién se habla: el
    // conector se crea sin credenciales (ni siquiera el usuario, que si no
    // viajaría en la petición inicial) y se le dan al confiar en el servidor.
    let mut connector = ClientConnector::new(
        build_config(
            target.size,
            target.domain.clone(),
            target.sound.is_some(),
            target.keyboard.klid,
        )?,
        client_addr,
    );
    if let Some(tx) = &target.clip_tx {
        connector.attach_static_channel(CliprdrClient::new(Box::new(ClipChannel::new(tx.clone()))));
    }
    if let Some(sink) = &target.sound {
        // El sonido puede llegar por el canal estático RDPSND (servidores
        // antiguos, xrdp…), que Windows quiere junto a RDPDR (aquí sin
        // dispositivos que compartir), como hacen mstsc y FreeRDP. Los dos
        // anotan en la traza lo que les llega.
        connector.attach_static_channel(audio::Traced::new(
            ironrdp_rdpsnd::client::Rdpsnd::new(Box::new(audio::RemoteSound::new(
                sink.clone(),
                "RDPSND",
            ))),
            audio::describe_rdpsnd,
        ));
        connector.attach_static_channel(audio::Traced::new(
            ironrdp_rdpdr::Rdpdr::new(
                Box::new(ironrdp_rdpdr::NoopRdpdrBackend),
                "GodRemote".into(),
            ),
            audio::describe_rdpdr,
        ));
    }
    let follow_size = target.session.rdp.follows_tab_size();
    if follow_size || target.sound.is_some() {
        // Canales dinámicos: el de «Display Control», por el que se pide
        // otro tamaño de escritorio sin reconectar (si el servidor no lo
        // abre, la imagen se escala, como siempre), y los de sonido, que
        // Windows 8 y posteriores prefieren al estático.
        let mut dynamic = DrdynvcClient::new();
        if follow_size {
            dynamic = dynamic.with_dynamic_channel(DisplayControlClient::new(|_| Ok(Vec::new())));
        }
        if let Some(sink) = &target.sound {
            dynamic = audio::dynamic_channels(dynamic, sink.clone());
        }
        connector.attach_static_channel(dynamic);
    }
    let mut framed = TokioFramed::new(stream);
    let should_upgrade = phase(
        tr("negociando con el servidor"),
        ironrdp_tokio::connect_begin(&mut framed, &mut connector),
    )
    .await?
    .map_err(|e| {
        trace!(
            "la negociación X.224 falló: {} [{:?}]",
            e.report(),
            e.kind()
        );
        connector_error(tr("Fallo al negociar la conexión"), &e)
    })?;
    // ¿Ha elegido el servidor autenticación de red (NLA/CredSSP)?
    let nla = matches!(
        connector.state,
        ClientConnectorState::EnhancedSecurityUpgrade { selected_protocol }
            if selected_protocol.intersects(SecurityProtocol::HYBRID | SecurityProtocol::HYBRID_EX)
    );
    if let ClientConnectorState::EnhancedSecurityUpgrade { selected_protocol } = connector.state {
        trace!(
            "negociación X.224: el servidor elige {selected_protocol:?} (autenticación de red: {})",
            if nla { "sí" } else { "no" }
        );
    }
    let (stream, leftover) = framed.into_inner();
    if !leftover.is_empty() {
        bail!(
            "{}",
            tr("El servidor envió datos inesperados antes de la negociación TLS")
        );
    }

    let tls = phase(
        tr("negociando TLS"),
        tls::upgrade(stream, host.clone(), peer_ip),
    )
    .await??;
    let certificate = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|chain| chain.first())
        .map(|cert| cert.as_ref().to_vec())
        .ok_or_else(|| anyhow!("{}", tr("El servidor no presentó ningún certificado TLS")))?;

    // Confianza en el certificado: siempre antes de enviar credenciales.
    let fingerprint = trust::fingerprint(&certificate);
    trace!(
        "TLS establecido: {:?}, {:?}; certificado de {} bytes, huella {fingerprint}",
        tls.get_ref().1.protocol_version(),
        tls.get_ref()
            .1
            .negotiated_cipher_suite()
            .map(|suite| suite.suite()),
        certificate.len()
    );
    let known_hosts = crate::paths::tls_known_hosts_file();
    let mut asked = false;
    match trust::check(&known_hosts, host, port, &fingerprint)? {
        TrustStatus::Trusted => trace!("certificado ya de confianza"),
        TrustStatus::Unknown => {
            trace!("certificado desconocido: se pregunta al usuario");
            // («certificado TLS» no se enseña: es la marca por la que la
            // interfaz distingue esta pregunta de la de una clave SSH.)
            let accepted = emit
                .prompter
                .confirm_host_key(host, port, "certificado TLS".into(), fingerprint.clone())
                .await;
            if !accepted {
                bail!("{}", tr("Certificado rechazado por el usuario"));
            }
            trust::remember(&known_hosts, host, port, &fingerprint)
                .with_context(|| trf!("guardando en {path}", path = known_hosts.display()))?;
            asked = true;
        }
        TrustStatus::Changed { expected } => {
            trace!("el certificado no es el recordado");
            return Err(ChangedKey::certificate(host, port, expected, fingerprint).into());
        }
    }

    let user = &target.user;
    if user.is_empty() {
        // Sin usuario no hay nada que autenticar desde aquí: con NLA es un
        // error y, si no, será el servidor quien lo pida en su pantalla.
        if nla {
            bail!(
                "{}",
                tr("El servidor exige autenticación de red (NLA): indica el usuario en la sesión")
            );
        }
    } else if secret.password.is_none() {
        ask_password(target, secret).await?;
        asked = true;
    }
    if asked {
        // El usuario puede haber tardado más de lo que el servidor espera.
        trace!("se preguntó al usuario: se reconecta con una conexión nueva");
        return Ok(Attempt::Retry);
    }
    let password = secret.password.clone().unwrap_or_default();

    emit.status(tr("Autenticando…"));
    // Con contraseña, el servidor inicia la sesión sin volver a preguntar.
    connector.config.autologon = !user.is_empty() && !password.is_empty();
    connector.config.credentials = Credentials::UsernamePassword {
        username: user.clone(),
        password: password.clone(),
    };
    let upgraded = ironrdp_tokio::mark_as_upgraded(should_upgrade, &mut connector);
    let mut framed = TokioFramed::new(tls);
    let server_name = ServerName::new(host.as_str());
    let mut public_key = Vec::new();

    if connector.should_perform_credssp() {
        // NLA: las credenciales viajan dentro de CredSSP, ligadas a la clave
        // pública del certificado que se acaba de aceptar.
        let ClientConnectorState::Credssp {
            selected_protocol, ..
        } = connector.state
        else {
            bail!(
                "{}",
                tr("Estado inesperado del conector RDP antes de CredSSP")
            );
        };
        public_key = tls::server_public_key(&certificate)?;
        trace!(
            "CredSSP (NTLM) con {selected_protocol:?}: usuario de {} caracteres, dominio {:?}, \
             clave pública de {} bytes",
            user.chars().count(),
            connector.config.domain,
            public_key.len()
        );
        let (sequence, ts_request) = CredsspSequence::init(
            connector.config.credentials.clone(),
            connector.config.domain.as_deref(),
            selected_protocol,
            server_name.clone(),
            public_key.clone(),
            None,
        )
        .map_err(|e| connector_error(tr("No se pudo iniciar la autenticación (NLA)"), &e))?;
        let mut buf = WriteBuf::new();
        let outcome = phase(
            tr("autenticando"),
            ironrdp_tokio::perform_credssp(
                &mut framed,
                &mut NoNetwork,
                &mut buf,
                sequence,
                ts_request,
            ),
        )
        .await?;
        if let Err(e) = outcome {
            trace!("CredSSP falló: {} [{:?}]", e.report(), e.kind());
            return match credssp_rejection(&e) {
                Some(detail) => Ok(Attempt::AuthRejected(detail)),
                None => Err(connector_error(tr("Fallo en la autenticación (NLA)"), &e)),
            };
        }
        trace!("CredSSP completado: el servidor acepta las credenciales");
        connector.mark_credssp_as_done();
    }

    let outcome = phase(
        tr("estableciendo la sesión"),
        ironrdp_tokio::connect_finalize(
            upgraded,
            connector,
            &mut framed,
            &mut NoNetwork,
            server_name,
            public_key,
            None,
        ),
    )
    .await?
    .map_err(|e| {
        trace!(
            "el establecimiento de la sesión falló: {} [{:?}]",
            e.report(),
            e.kind()
        );
        connector_error(tr("No se pudo establecer la sesión"), &e)
    })?;
    let result = outcome.into_connected().map_err(|_| {
        anyhow!(
            "{}",
            tr("El servidor pidió una redirección a otro equipo, no soportada")
        )
    })?;

    if let Some(typed) = &target.session.secrets {
        typed.accepted(&password);
    }
    let to_save = if secret.save {
        vec![(target.session.password_key(), password)]
    } else {
        vec![]
    };
    Ok(Attempt::Connected(Box::new(Established {
        framed,
        result,
        to_save,
        _route: None,
    })))
}

/// Configuración del conector, aún sin credenciales (se añaden al confiar
/// en el servidor). `keyboard_layout` es la distribución de teclado que se
/// anuncia (su KLID).
fn build_config(
    size: (u16, u16),
    domain: Option<String>,
    audio: bool,
    keyboard_layout: u32,
) -> Result<Config> {
    let codecs = client_codecs_capabilities(&[]).map_err(|e| {
        anyhow!(
            "{}",
            trf!("No se pudieron preparar los códecs gráficos: {e}", e)
        )
    })?;
    let platform = if cfg!(windows) {
        MajorPlatformType::WINDOWS
    } else if cfg!(target_os = "macos") {
        MajorPlatformType::MACINTOSH
    } else {
        MajorPlatformType::UNIX
    };
    Ok(Config {
        desktop_size: DesktopSize {
            width: size.0,
            height: size.1,
        },
        monitor_layout: None,
        desktop_scale_factor: 0,
        desktop_physical_size: None,
        desktop_orientation: None,
        device_scale_factor: None,
        monitor_extended_layout: None,
        relative_mouse_input: false,
        // El servidor elige: NLA si la admite, TLS con inicio de sesión
        // gráfico si no.
        enable_tls: true,
        enable_credssp: true,
        enable_standard_rdp_security: false,
        autologon: false,
        credentials: Credentials::UsernamePassword {
            username: String::new(),
            password: String::new(),
        },
        domain,
        client_build: 0,
        client_name: "GodRemote".into(),
        keyboard_type: KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        keyboard_functional_keys_count: 12,
        // La distribución con la que se teclea (véase `InputEncoder`).
        keyboard_layout,
        connection_type: ConnectionType::Lan,
        ime_file_name: String::new(),
        bitmap: Some(BitmapConfig {
            lossy_compression: true,
            color_depth: 32,
            codecs,
        }),
        dig_product_id: String::new(),
        client_dir: "C:\\Windows\\System32\\mstscax.dll".into(),
        alternate_shell: String::new(),
        work_dir: String::new(),
        remote_application_mode: false,
        rail_support_level: RailSupportLevel::empty(),
        platform,
        hardware_id: None,
        request_data: None,
        // Sin el sonido del remoto aquí, tampoco suena allí.
        enable_audio_playback: audio,
        enable_audio_capture: false,
        performance_flags: PerformanceFlags::default(),
        license_cache: None,
        timezone_info: TimezoneInfo::default(),
        compression_type: Some(CompressionType::K64),
        // El puntero remoto lo pone la interfaz como puntero del sistema
        // (véase `cursor`): no se dibuja dentro de la imagen, que es lo que
        // haría que se vieran dos punteros a la vez sobre el escritorio.
        enable_server_pointer: true,
        pointer_software_rendering: false,
        multitransport_flags: None,
        support_dyn_vc_gfx_protocol: false,
    })
}

/// CredSSP solo usa NTLM aquí: no hay peticiones de red a un KDC (Kerberos).
struct NoNetwork;

impl ironrdp_tokio::NetworkClient for NoNetwork {
    async fn send(&mut self, _request: &NetworkRequest) -> ConnectorResult<Vec<u8>> {
        Err(ironrdp_connector::general_err!(tr(
            "Kerberos no está soportado"
        )))
    }
}

/// Si el fallo de CredSSP es un rechazo de las credenciales, lo describe.
///
/// Unos servidores responden con un código de estado y otros simplemente
/// cortan la conexión; cualquier otro fallo (p. ej. una comprobación
/// criptográfica) no se trata como «contraseña incorrecta».
fn credssp_rejection(error: &ConnectorError) -> Option<String> {
    match error.kind() {
        ConnectorErrorKind::Credssp(e) if e.nstatus.is_some() => Some(e.to_string()),
        ConnectorErrorKind::AccessDenied => None,
        _ => connection_lost(error).then(|| tr("el servidor cerró la conexión").to_string()),
    }
}

/// ¿Se debe el error a que el servidor ha cortado la conexión?
fn connection_lost(error: &ConnectorError) -> bool {
    use std::io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset, UnexpectedEof};

    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            return matches!(
                io.kind(),
                UnexpectedEof | ConnectionReset | ConnectionAborted | BrokenPipe
            );
        }
        source = cause.source();
    }
    false
}

/// Convierte un error del conector de IronRDP en uno legible.
fn connector_error(what: &str, error: &ConnectorError) -> anyhow::Error {
    match error.kind() {
        ConnectorErrorKind::Negotiation(failure) => {
            let reason = match failure.code() {
                FailureCode::SSL_REQUIRED_BY_SERVER => {
                    tr("el servidor exige TLS o NLA").to_string()
                }
                FailureCode::SSL_NOT_ALLOWED_BY_SERVER => tr(
                    "el servidor solo admite la seguridad RDP estándar (sin TLS), \
                     que no está soportada",
                )
                .to_string(),
                FailureCode::SSL_CERT_NOT_ON_SERVER => {
                    tr("el servidor no tiene un certificado válido").to_string()
                }
                FailureCode::HYBRID_REQUIRED_BY_SERVER => tr("el servidor exige NLA").to_string(),
                FailureCode::SSL_WITH_USER_AUTH_REQUIRED_BY_SERVER => {
                    tr("el servidor exige un certificado de cliente, no soportado").to_string()
                }
                FailureCode::ENTRA_AUTH_REQUIRED_BY_SERVER => {
                    tr("el servidor exige autenticación con Microsoft Entra, no soportada")
                        .to_string()
                }
                _ => failure.to_string(),
            };
            anyhow!("{what}: {reason}")
        }
        ConnectorErrorKind::AccessDenied => anyhow!(
            "{what}: {}",
            tr("el servidor denegó el acceso a este usuario")
        ),
        _ if connection_lost(error) => {
            anyhow!("{what}: {}", tr("el servidor cerró la conexión"))
        }
        _ => anyhow!("{what}: {}", error.report()),
    }
}

fn session_error(error: SessionError) -> anyhow::Error {
    anyhow!(
        "{}",
        trf!("Error en la sesión RDP: {error}", error = error.report())
    )
}

/// Cómo se puede pedir al servidor que repinte (lo anuncia en sus
/// capacidades generales, MS-RDPBCGR 2.2.7.1.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RedrawSupport {
    /// Refresh Rect PDU (MS-RDPBCGR 2.2.11.2).
    refresh_rect: bool,
    /// Suppress Output PDU (MS-RDPBCGR 2.2.11.3).
    suppress_output: bool,
}

/// Mensajes que piden al servidor que repinte el escritorio entero.
///
/// Hace falta tras cada reactivación (al cambiar de tamaño, el escritorio
/// nuevo empieza en negro y Windows solo manda lo que cambia) y cuando
/// IronRDP ha tenido que descartar una actualización gráfica mal formada.
/// Se usan las dos vías que admita el servidor: suprimir y volver a permitir
/// la salida (Windows lo atiende repintando todo, como al restaurar una
/// ventana minimizada de mstsc) y el Refresh Rect del escritorio entero.
fn full_redraw(stage: &ActiveStage, size: DesktopSize, support: RedrawSupport) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    let mut ask = |refresh_rect, suppress_output| match stage.request_full_redraw(
        size.width,
        size.height,
        refresh_rect,
        suppress_output,
    ) {
        Ok(more) => frames.extend(more),
        Err(e) => trace!(
            "no se pudo preparar la petición de repintado: {}",
            e.report()
        ),
    };
    if support.suppress_output {
        ask(false, true);
    }
    if support.refresh_rect {
        ask(true, false);
    }
    if frames.is_empty() {
        trace!("el servidor no admite que se le pida repintar: se espera a que lo haga él");
        return frames;
    }
    trace!(
        "se pide al servidor que repinte el escritorio entero ({}×{}): Suppress Output {}, \
         Refresh Rect {}",
        size.width,
        size.height,
        if support.suppress_output { "sí" } else { "no" },
        if support.refresh_rect { "sí" } else { "no" },
    );
    frames
}

// ---------------------------------------------------------------------------
// Sesión activa
// ---------------------------------------------------------------------------

/// Cómo interpretar el fin de la sesión que anuncia el servidor.
fn termination(reason: GracefulDisconnectReason) -> Result<()> {
    trace!("el servidor termina la sesión: {reason:?}");
    match reason {
        GracefulDisconnectReason::UserInitiated | GracefulDisconnectReason::ServerInitiated => {
            Ok(())
        }
        // IronRDP solo da el texto del motivo. El más común, que el usuario
        // cierre su sesión en el remoto, no es un error.
        GracefulDisconnectReason::Other(description)
            if description.contains("user logging off") =>
        {
            Ok(())
        }
        GracefulDisconnectReason::Other(description) => Err(anyhow!(
            "{}",
            trf!("El servidor cerró la sesión: {description}", description)
        )),
    }
}

/// Espera hasta el instante dado; sin él, para siempre.
async fn wait_until(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

fn connection_lost_error(error: std::io::Error) -> anyhow::Error {
    if error.kind() == std::io::ErrorKind::UnexpectedEof {
        anyhow!("{}", tr("El servidor cerró la conexión"))
    } else {
        anyhow!(error).context(tr("Se perdió la conexión con el servidor"))
    }
}

/// Fase activa de la sesión, hasta que termina. `tab_size` es el espacio que
/// ofreció la pestaña mientras se conectaba, si lo hizo.
#[allow(clippy::too_many_arguments)]
async fn active_session<S>(
    framed: TokioFramed<S>,
    result: ConnectionResult,
    layout: Option<&'static Layout>,
    tab_size: Option<(u32, u32)>,
    input_rx: &mut mpsc::UnboundedReceiver<DesktopInput>,
    clip_rx: &mut mpsc::UnboundedReceiver<ClipSignal>,
    clipboard: &mut Clipboard,
    frame: &SharedFrame,
    emit: &Emitter,
    close_requested: &mut bool,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Send + Sync + Unpin,
{
    let ConnectionResult {
        io_channel_id,
        user_channel_id,
        message_channel_id,
        share_id,
        static_channels,
        desktop_size,
        input_flags,
        enable_server_pointer,
        pointer_software_rendering,
        activation_factory,
        compression_type,
        refresh_rect_support,
        suppress_output_support,
        ..
    } = result;
    let mut redraw = RedrawSupport {
        refresh_rect: refresh_rect_support,
        suppress_output: suppress_output_support,
    };
    trace!(
        "para pedir repintados el servidor admite: Refresh Rect {}, Suppress Output {}",
        if redraw.refresh_rect { "sí" } else { "no" },
        if redraw.suppress_output { "sí" } else { "no" },
    );
    // Tamaño actual del escritorio remoto.
    let mut desktop = desktop_size;
    let (mut reader, mut writer) = split_tokio_framed(framed);
    let mut image = DecodedImage::new(PixelFormat::RgbA32, desktop_size.width, desktop_size.height);
    let mut stage = ActiveStageBuilder {
        static_channels,
        user_channel_id,
        io_channel_id,
        message_channel_id,
        share_id,
        compression_type,
        enable_server_pointer,
        pointer_software_rendering,
    }
    .build();
    let mut encoder = InputEncoder::new(desktop_size, input_flags, layout);
    // Tamaño que quiere la pestaña frente al que tiene el escritorio.
    let mut resize = ResizeTracker::new((desktop_size.width, desktop_size.height));
    if let Some((width, height)) = tab_size {
        resize.want(width, height, std::time::Instant::now());
    }
    // ¿Se ha anotado ya en la traza que el canal «Display Control» está listo?
    let mut display_control_traced = false;
    // Actualizaciones recibidas durante una reactivación, por atender.
    let mut backlog: VecDeque<Vec<u8>> = VecDeque::new();
    // Entrada pendiente de enviar, a su ritmo (véase `pacing`).
    let mut pacer = InputPacer::new();
    // Lo que se está tecleando, carácter a carácter (véase
    // `desktop::typing`).
    let mut typist = Typist::default();
    // El puntero que pide el servidor (véase `cursor`).
    let mut pointer = RemotePointer::default();

    // Vencimientos internos del canal de portapapeles.
    let mut ticker = tokio::time::interval(Duration::from_secs(5));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // Desde que se pide el cierre ordenado: hasta cuándo se espera al servidor.
    let mut closing: Option<tokio::time::Instant> = None;
    // Lo primero, poner al día la entrada del servidor (los bloqueos del
    // teclado remoto; véase `InputEncoder::activation_events`).
    pacer.push(encoder.activation_events());

    loop {
        let outputs = if let Some(update) = backlog.pop_front() {
            stage
                .process(&mut image, ironrdp_pdu::Action::FastPath, &update, None)
                .map_err(session_error)?
        } else {
            // Hasta cuándo se espera al servidor tras pedir el cierre.
            let grace = wait_until(closing);
            // Cuándo llevará quieto lo suficiente el tamaño de la pestaña.
            // (Mientras se teclea un texto no se pide otro: al cambiar de
            // tamaño el servidor tira la entrada que le llega.)
            let settled = wait_until(
                resize
                    .deadline(std::time::Instant::now())
                    .filter(|_| closing.is_none() && typist.deadline().is_none())
                    .map(tokio::time::Instant::from_std),
            );
            // Cuándo toca enviar más entrada de la que espera en cola.
            let input_due = wait_until(
                pacer
                    .deadline(std::time::Instant::now())
                    .map(tokio::time::Instant::from_std),
            );
            // Cuándo toca teclear otro carácter, enviado ya lo anterior.
            let typing_due = wait_until(
                typist
                    .deadline()
                    .filter(|_| pacer.is_idle())
                    .map(tokio::time::Instant::from_std),
            );
            tokio::select! {
                pdu = reader.read_pdu() => {
                    let (action, payload) = pdu.map_err(connection_lost_error)?;
                    let mut outputs = stage
                        .process(&mut image, action, &payload, reader.last_read_at())
                        .map_err(session_error)?;
                    // Lo que el canal de portapapeles haya avisado con este
                    // PDU se atiende ya, antes que la entrada que espere: el
                    // estado de IronRDP y el nuestro cambian a la vez (si
                    // no, una copia local podría colarse entre el bloqueo del
                    // remoto y su registro aquí).
                    if clipboard.enabled {
                        while let Ok(signal) = clip_rx.try_recv() {
                            outputs.extend(clip_signal(
                                signal,
                                &mut stage,
                                clipboard,
                                emit,
                                &mut pacer,
                            ));
                        }
                    }
                    outputs
                },
                input = input_rx.recv(), if closing.is_none() => {
                    let mut events = Vec::new();
                    let mut outputs = Vec::new();
                    let mut file_events = Vec::new();
                    let mut close = false;
                    let mut next = input;
                    // Se agrupa lo que haya pendiente (ráfagas de movimiento…).
                    loop {
                        match next {
                            None | Some(DesktopInput::Close) => {
                                close = true;
                                break;
                            }
                            Some(DesktopInput::ClipboardText(text)) => {
                                // Lo tecleado antes va antes; lo de después
                                // (el Ctrl+V con que se pega) espera a que el
                                // remoto acepte el texto nuevo.
                                pacer.push(events.drain(..));
                                let before = clipboard.format_lists_sent();
                                outputs.extend(with_cliprdr(&mut stage, |cliprdr| {
                                    clipboard.local_copy(text, cliprdr)
                                }));
                                let list = clipboard.format_lists_sent();
                                if list > before {
                                    trace!(
                                        "portapapeles: se anuncia al remoto el texto local (lista \
                                         de formatos {list}); la entrada que sigue espera a que \
                                         la acepte"
                                    );
                                    pacer.hold_for_clipboard(
                                        list,
                                        std::time::Instant::now() + pacing::CLIPBOARD_HOLD,
                                    );
                                }
                            }
                            Some(DesktopInput::Resize { width, height }) => {
                                resize.want(width, height, std::time::Instant::now());
                            }
                            Some(DesktopInput::Files(order)) => {
                                // Como con el texto: lo de después (el Ctrl+V
                                // con que se pegan) espera a que el remoto
                                // acepte los ficheros ofrecidos.
                                pacer.push(events.drain(..));
                                let before = clipboard.format_lists_sent();
                                outputs.extend(with_cliprdr(&mut stage, |cliprdr| {
                                    let reply = clipboard.file_order(order, cliprdr);
                                    file_events.extend(reply.events);
                                    reply.messages
                                }));
                                let list = clipboard.format_lists_sent();
                                if list > before {
                                    trace!(
                                        "portapapeles: se ofrecen ficheros al remoto (lista de \
                                         formatos {list}); la entrada que sigue espera a que la \
                                         acepte"
                                    );
                                    pacer.hold_for_clipboard(
                                        list,
                                        std::time::Instant::now() + pacing::CLIPBOARD_HOLD,
                                    );
                                }
                            }
                            Some(DesktopInput::Type(text)) => {
                                encoder.before_typing(&mut events);
                                if let Some(event) = typist.start(text, std::time::Instant::now()) {
                                    emit.emit(DesktopEvent::Typing(event));
                                }
                            }
                            Some(DesktopInput::StopTyping) => {
                                if let Some(event) = typist.stop() {
                                    emit.emit(DesktopEvent::Typing(event));
                                }
                            }
                            Some(other) => encoder.push(other, &mut events),
                        }
                        if events.len() >= MAX_INPUT_BATCH {
                            break;
                        }
                        match input_rx.try_recv() {
                            Ok(more) => next = Some(more),
                            Err(_) => break,
                        }
                    }
                    pacer.push(events);
                    for event in file_events {
                        emit.emit(DesktopEvent::Files(event));
                    }
                    if close {
                        trace!("la interfaz pide cerrar: cierre ordenado");
                        *close_requested = true;
                        closing = Some(tokio::time::Instant::now() + CLOSE_GRACE);
                        // Lo que quede de entrada ya no importa.
                        pacer.clear();
                        typist.stop();
                        outputs.extend(stage.graceful_shutdown().map_err(session_error)?);
                    }
                    outputs
                },
                signal = clip_rx.recv(), if clipboard.enabled => match signal {
                    Some(signal) => clip_signal(signal, &mut stage, clipboard, emit, &mut pacer),
                    None => {
                        clipboard.enabled = false;
                        Vec::new()
                    }
                },
                _ = ticker.tick() => with_cliprdr(&mut stage, |cliprdr| cliprdr.drive_timeouts().ok()),
                () = settled => Vec::new(),
                () = input_due => Vec::new(),
                () = typing_due => Vec::new(),
                () = grace => return Ok(()),
            }
        };
        let mut outputs = outputs;
        // Si el servidor desactiva la sesión, deja de aceptar entrada hasta
        // que termine de renegociar las capacidades: lo que le llegue por el
        // camino lo descarta sin avisar, así que espera en la cola.
        if outputs
            .iter()
            .any(|output| matches!(output, ActiveStageOutput::DeactivateAll))
        {
            pacer.set_active(false);
        }
        // El siguiente carácter de lo que se esté tecleando, si le toca. Va
        // entero en un mismo envío (cabe de sobra en un `pacing::CHUNK`): o
        // llega con su Mayús y soltado, o no llega.
        let now = std::time::Instant::now();
        if pacer.is_idle()
            && let Some(c) = typist.next(now)
        {
            let keys = encoder.type_char(c);
            if let Some(event) = typist.typed(keys.len(), now) {
                emit.emit(DesktopEvent::Typing(event));
            }
            pacer.push(keys);
        }
        // La entrada que toque enviar ya va antes que lo demás (así, lo que
        // se tecleó antes de un anuncio del portapapeles llega antes que él).
        if let Some(chunk) = pacer.next(std::time::Instant::now()) {
            let mut sent = stage
                .process_fastpath_input(&mut image, &chunk)
                .map_err(session_error)?;
            sent.append(&mut outputs);
            outputs = sent;
        }
        // IronRDP descarta las actualizaciones gráficas mal formadas (antes
        // tumbaban la sesión): lo que tapaban se pide de nuevo.
        if stage.take_bitmap_recovery_request() {
            trace!("se descartó una actualización gráfica mal formada");
            outputs.extend(
                full_redraw(&stage, desktop, redraw)
                    .into_iter()
                    .map(ActiveStageOutput::ResponseFrame),
            );
        }

        let mut painted = false;
        for output in outputs {
            match output {
                ActiveStageOutput::ResponseFrame(data) => {
                    if !data.is_empty() {
                        writer
                            .write_all(&data)
                            .await
                            .context(tr("Se perdió la conexión con el servidor"))?;
                    }
                }
                ActiveStageOutput::GraphicsUpdate(region) => {
                    blit(frame, &image, &region);
                    painted = true;
                }
                ActiveStageOutput::Terminate(reason) => return termination(reason),
                ActiveStageOutput::DeactivateAll if closing.is_some() => {
                    // Ya se ha pedido el cierre: no hay sesión que reactivar.
                    trace!("el servidor desactiva la sesión mientras se cierra: fin");
                    return Ok(());
                }
                ActiveStageOutput::DeactivateAll => {
                    // Secuencia de desactivación-reactivación: el servidor
                    // renegocia capacidades (p. ej. al cambiar de resolución).
                    trace!("el servidor desactiva la sesión: se renegocian las capacidades");
                    let size = match reactivate(
                        &mut reader,
                        &mut writer,
                        &mut stage,
                        &mut image,
                        &mut encoder,
                        activation_factory.create(),
                    )
                    .await?
                    {
                        Reactivation::Done {
                            size,
                            early,
                            redraw: support,
                        } => {
                            // Lo que el servidor pintó ya para el escritorio
                            // nuevo se atiende en cuanto exista su imagen.
                            backlog = early.into();
                            redraw = support;
                            size
                        }
                        Reactivation::Terminated(reason) => return termination(reason),
                    };
                    trace!(
                        "sesión reactivada: escritorio {}×{}",
                        size.width, size.height
                    );
                    desktop = size;
                    image = DecodedImage::new(PixelFormat::RgbA32, size.width, size.height);
                    encoder.set_size(size);
                    // Sesión activa otra vez: primero se pone al día la
                    // entrada del servidor (los bloqueos del teclado y dónde
                    // está el puntero, que ha olvidado) y después sale lo que
                    // esperaba en la cola.
                    pacer.set_active(true);
                    pacer.push_front(encoder.activation_events());
                    resize.applied((size.width, size.height));
                    lock(frame).resize(u32::from(size.width), u32::from(size.height));
                    painted = true;
                    // La imagen nueva empieza en negro y el servidor solo
                    // manda lo que cambia: sin esto quedan franjas negras
                    // donde no ha vuelto a pintar nada.
                    for request in full_redraw(&stage, size, redraw) {
                        writer
                            .write_all(&request)
                            .await
                            .context(tr("Se perdió la conexión con el servidor"))?;
                    }
                }
                // El puntero que pide el servidor: lo pone la interfaz como
                // puntero del sistema, así que no se dibuja en la imagen.
                ActiveStageOutput::PointerDefault => {
                    if let Some(event) = pointer.shape(CursorShape::Default) {
                        emit.emit(event);
                    }
                }
                ActiveStageOutput::PointerHidden => {
                    if let Some(event) = pointer.shape(CursorShape::Hidden) {
                        emit.emit(event);
                    }
                }
                ActiveStageOutput::PointerBitmap(bitmap) => {
                    trace!(
                        "el servidor manda un puntero de {}×{}",
                        bitmap.width, bitmap.height
                    );
                    if let Some(event) = pointer.bitmap(&bitmap) {
                        emit.emit(event);
                    }
                }
                // Dónde dice el servidor que está el puntero: no se usa, que
                // lo mueve el usuario con su ratón.
                ActiveStageOutput::PointerPosition { .. } => {}
                // El resto son avisos que esta interfaz no usa.
                _ => {}
            }
        }
        if painted {
            emit.prompter.wake();
        }

        // ¿Toca pedir otro tamaño de escritorio?
        if closing.is_none() && typist.deadline().is_none() {
            let ready = stage.display_control_ready() == Some(true);
            if ready && !display_control_traced {
                display_control_traced = true;
                trace!(
                    "canal «Display Control» listo; el servidor anuncia {:?}",
                    stage.display_control_capabilities()
                );
            }
            if let Some((width, height)) = resize.due(std::time::Instant::now(), ready) {
                trace!("se pide al servidor un escritorio de {width}×{height}");
                match stage.encode_resize(u32::from(width), u32::from(height), None, None) {
                    Some(Ok(request)) => writer
                        .write_all(&request)
                        .await
                        .context(tr("Se perdió la conexión con el servidor"))?,
                    // No poder pedirlo no es motivo para perder la sesión:
                    // la imagen se seguirá escalando.
                    Some(Err(e)) => trace!("no se pudo pedir el cambio de tamaño: {}", e.report()),
                    None => trace!("el canal «Display Control» ya no está disponible"),
                }
            }
        }
    }
}

/// Atiende un aviso del canal de portapapeles: lo que haya que enviar al
/// servidor y a la interfaz.
fn clip_signal(
    signal: ClipSignal,
    stage: &mut ActiveStage,
    clipboard: &mut Clipboard,
    emit: &Emitter,
    pacer: &mut InputPacer,
) -> Vec<ActiveStageOutput> {
    let mut text = None;
    let mut file_events = Vec::new();
    let outputs = with_cliprdr(stage, |cliprdr| {
        let reply = clipboard.on_signal(signal, cliprdr);
        text = reply.text;
        file_events = reply.events;
        reply.messages
    });
    if let Some(text) = text {
        emit.emit(DesktopEvent::ClipboardText(text));
    }
    for event in file_events {
        emit.emit(DesktopEvent::Files(event));
    }
    // Si contestaba a nuestra lista de formatos, la entrada que la esperaba
    // ya puede salir.
    pacer.clipboard_answered(clipboard.format_lists_answered());
    outputs
}

/// Actualizaciones gráficas que se guardan, como mucho, mientras dura una
/// reactivación (el resto se descarta: el servidor repinta al terminar).
const MAX_EARLY_UPDATES: usize = 512;

/// Resultado de una secuencia de desactivación-reactivación.
enum Reactivation {
    /// Sesión reactivada.
    Done {
        /// Tamaño nuevo del escritorio.
        size: DesktopSize,
        /// Actualizaciones gráficas (de vía rápida) que el servidor envió
        /// antes de terminar la secuencia, ya para el escritorio nuevo.
        early: Vec<Vec<u8>>,
        /// Cómo se le puede pedir ahora que repinte.
        redraw: RedrawSupport,
    },
    /// El servidor ha terminado la sesión en lugar de reactivarla.
    Terminated(GracefulDisconnectReason),
}

/// ¿Es `payload` un PDU del canal de E/S (el que lleva la reactivación)?
fn for_io_channel(action: ironrdp_pdu::Action, payload: &[u8], io_channel_id: u16) -> bool {
    action == ironrdp_pdu::Action::X224
        && ironrdp_pdu::mcs::decode_send_data_indication(payload)
            .is_ok_and(|data| data.channel_id == io_channel_id)
}

/// Atiende la secuencia de desactivación-reactivación que inicia el servidor
/// (p. ej. al cambiar el tamaño del escritorio) hasta que la sesión vuelve a
/// estar activa.
///
/// Entretanto el servidor puede seguir hablando por los demás canales
/// (portapapeles, canales dinámicos…): eso se atiende como siempre, sin
/// confundirlo con la reactivación. Las actualizaciones gráficas que lleguen
/// antes de conocerse el escritorio nuevo se descartan (son del viejo); las
/// posteriores se devuelven para atenderlas cuando exista la imagen nueva.
async fn reactivate<R, W>(
    reader: &mut TokioFramed<R>,
    writer: &mut TokioFramed<W>,
    stage: &mut ActiveStage,
    image: &mut DecodedImage,
    encoder: &mut InputEncoder,
    mut sequence: ConnectionActivationSequence,
) -> Result<Reactivation>
where
    R: AsyncRead + Send + Sync + Unpin,
    W: AsyncWrite + Send + Sync + Unpin,
{
    let io_channel_id = sequence.io_channel_id();
    let mut buf = WriteBuf::new();
    let mut early = Vec::new();
    loop {
        buf.clear();
        let step = if sequence.next_pdu_hint().is_some() {
            let (action, payload) = phase(tr("reactivando la sesión"), reader.read_pdu())
                .await?
                .map_err(connection_lost_error)?;
            if action == ironrdp_pdu::Action::FastPath {
                // Ya se sabe cómo es el escritorio nuevo cuando el servidor
                // ha enviado sus capacidades (lo que sigue es el remate).
                let known = matches!(
                    sequence.connection_activation_state(),
                    ConnectionActivationState::ConnectionFinalization { .. }
                );
                if known && early.len() < MAX_EARLY_UPDATES {
                    early.push(payload.to_vec());
                } else {
                    trace!(
                        "reactivación: se descarta una actualización de {} bytes llegada a \
                         destiempo",
                        payload.len()
                    );
                }
                continue;
            }
            if !for_io_channel(action, &payload, io_channel_id) {
                trace!(
                    "reactivación: {} bytes de otro canal, se atienden aparte",
                    payload.len()
                );
                let outputs = stage
                    .process(image, action, &payload, reader.last_read_at())
                    .map_err(session_error)?;
                for output in outputs {
                    match output {
                        ActiveStageOutput::ResponseFrame(data) if !data.is_empty() => writer
                            .write_all(&data)
                            .await
                            .context(tr("Se perdió la conexión con el servidor"))?,
                        ActiveStageOutput::Terminate(reason) => {
                            return Ok(Reactivation::Terminated(reason));
                        }
                        _ => {}
                    }
                }
                continue;
            }
            sequence.step(&payload, reader.last_read_at(), &mut buf)
        } else {
            sequence.step_no_input(&mut buf)
        };
        let written = step.map_err(|e| {
            trace!("la reactivación falló: {} [{:?}]", e.report(), e.kind());
            connector_error(tr("Fallo al reactivar la sesión"), &e)
        })?;
        if written.size().is_some() {
            writer
                .write_all(buf.filled())
                .await
                .context(tr("Se perdió la conexión con el servidor"))?;
        }
        match sequence.connection_activation_state() {
            ConnectionActivationState::Finalized {
                desktop_size,
                share_id,
                input_flags,
                static_channel_chunk_size,
                enable_server_pointer,
                pointer_software_rendering,
                refresh_rect_support,
                suppress_output_support,
                ..
            } => {
                if !stage.reactivate(
                    sequence.io_channel_id(),
                    sequence.user_channel_id(),
                    share_id,
                    enable_server_pointer,
                    pointer_software_rendering,
                    static_channel_chunk_size,
                ) {
                    bail!(
                        "{}",
                        tr("El servidor negoció parámetros no válidos al reactivar")
                    );
                }
                encoder.set_capabilities(input_flags);
                if !early.is_empty() {
                    trace!(
                        "reactivación: {} actualizaciones llegaron antes de terminar",
                        early.len()
                    );
                }
                return Ok(Reactivation::Done {
                    size: checked_size(desktop_size)?,
                    early,
                    redraw: RedrawSupport {
                        refresh_rect: refresh_rect_support,
                        suppress_output: suppress_output_support,
                    },
                });
            }
            ConnectionActivationState::Redirected { .. } => bail!(
                "{}",
                tr("El servidor pidió una redirección a otro equipo, no soportada")
            ),
            _ => {}
        }
    }
}

/// Copia a la imagen compartida la zona que ha cambiado (con alfa opaco).
fn blit(frame: &SharedFrame, image: &DecodedImage, region: &InclusiveRectangle) {
    let width = usize::from(image.width());
    let height = usize::from(image.height());
    let left = usize::from(region.left);
    let top = usize::from(region.top);
    if left >= width || top >= height || region.right < region.left || region.bottom < region.top {
        return;
    }
    let right = usize::from(region.right).min(width - 1);
    let bottom = usize::from(region.bottom).min(height - 1);
    let source = image.data();

    let mut fb = lock(frame);
    if fb.width() as usize != width || fb.height() as usize != height {
        return;
    }
    let stride = width * 4;
    let len = (right - left + 1) * 4;
    for row in top..=bottom {
        let start = row * stride + left * 4;
        let (Some(src), Some(dst)) = (
            source.get(start..start + len),
            fb.pixels.get_mut(start..start + len),
        ) else {
            return;
        };
        dst.copy_from_slice(src);
        for pixel in dst.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    }
    // Las coordenadas caben en u32: la imagen mide como mucho 65535 píxeles.
    fb.mark_dirty(
        left as u32,
        top as u32,
        (right - left + 1) as u32,
        (bottom - top + 1) as u32,
    );
}

#[cfg(test)]
mod session_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_tab_size_announced_while_connecting_is_kept() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        for width in [900, 1000, 1100] {
            tx.send(DesktopInput::Resize { width, height: 700 })
                .unwrap();
        }
        tx.send(DesktopInput::PointerMove { x: 1, y: 1 }).unwrap();
        tx.send(DesktopInput::Close).unwrap();
        let mut clipboard = Clipboard::new(true);
        let mut tab_size = None;
        wait_close(&mut rx, &mut clipboard, &mut tab_size).await;
        assert_eq!(tab_size, Some((1100, 700)));
    }

    /// Pide la contraseña de un equipo a un usuario que la escribe y pide
    /// guardarla. Devuelve si se le ofrecía y si se guarda.
    async fn ask(session: &Session) -> (bool, bool) {
        use crate::ssh::{PromptRequest, SecretAnswer};
        let (tx, questions) = std::sync::mpsc::channel();
        let human = std::thread::spawn(move || match questions.recv() {
            Ok(PromptRequest::Secret {
                allow_save, reply, ..
            }) => {
                let _ = reply.send(Some(SecretAnswer {
                    value: "secreta".into(),
                    save: true,
                }));
                allow_save
            }
            _ => panic!("se esperaba que pidiera la contraseña"),
        });
        let emit = Emitter {
            tx: std::sync::mpsc::channel().0,
            prompter: Prompter::new(tx, Arc::new(|| {})),
        };
        let (route, _) = Route::establish(None, &emit.prompter, &|_| {})
            .await
            .unwrap();
        let target = Target {
            session,
            host: "10.0.0.5".into(),
            port: 3389,
            user: "ana".into(),
            domain: None,
            size: (800, 600),
            keyboard: Keyboard {
                klid: 0x040A,
                layout: None,
            },
            emit: &emit,
            clip_tx: None,
            sound: None,
            route,
        };
        let mut secret = Secret {
            password: None,
            save: false,
            rejected: 0,
        };
        ask_password(&target, &mut secret).await.unwrap();
        assert_eq!(secret.password.as_deref(), Some("secreta"));
        (human.join().unwrap(), secret.save)
    }

    #[tokio::test]
    async fn saving_is_offered_only_when_it_can_be_saved() {
        assert_eq!(ask(&Session::default()).await, (true, true));
        // Ni la de una conexión temporal ni la de una credencial del baúl.
        let temporary = Session {
            temporary: true,
            ..Default::default()
        };
        assert_eq!(ask(&temporary).await, (false, false));
        let credential = Session {
            credential: Some(uuid::Uuid::new_v4()),
            ..Default::default()
        };
        assert_eq!(ask(&credential).await, (false, false));
    }

    #[test]
    fn the_keyboard_layout_is_announced() {
        let config = build_config((1024, 768), None, false, 0x040A).unwrap();
        assert_eq!(config.keyboard_layout, 0x040A);
        assert_eq!(config.keyboard_type, KeyboardType::IBM_ENHANCED);
        // Una distribución elegida en los ajustes se anuncia tal cual.
        let mut session = Session::default();
        session.rdp.keyboard = "fr".into();
        let KeyboardChoice::Fixed(layout) = KeyboardChoice::of(&session) else {
            panic!("se esperaba la elegida");
        };
        assert_eq!(layout.klid, 0x040C);
    }

    #[test]
    fn sizes_are_clamped() {
        assert_eq!(clamp_size((1280, 720)), (1280, 720));
        assert_eq!(clamp_size((1283, 721)), (1280, 721));
        assert_eq!(clamp_size((10, 10)), (200, 200));
        assert_eq!(clamp_size((u16::MAX, u16::MAX)), (8192, 8192));
    }

    #[test]
    fn server_sizes_are_validated() {
        let size = |width, height| DesktopSize { width, height };
        assert!(checked_size(size(1024, 768)).is_ok());
        assert!(checked_size(size(8192, 8192)).is_ok());
        for bad in [
            size(0, 768),
            size(1024, 0),
            size(8193, 768),
            size(u16::MAX, u16::MAX),
        ] {
            let error = checked_size(bad).unwrap_err().to_string();
            assert!(error.contains("no válido"), "{error}");
        }
    }

    #[test]
    fn blit_copies_only_the_region_with_opaque_alpha() {
        let frame = Framebuffer::shared(4, 3);
        lock(&frame).take_dirty();
        let image = DecodedImage::new(PixelFormat::RgbA32, 4, 3);
        // Región que se sale por la derecha y por abajo: se recorta.
        blit(
            &frame,
            &image,
            &InclusiveRectangle {
                left: 2,
                top: 1,
                right: 9,
                bottom: 9,
            },
        );
        let mut fb = lock(&frame);
        let dirty = fb.take_dirty().unwrap();
        assert_eq!((dirty.x, dirty.y, dirty.width, dirty.height), (2, 1, 2, 2));
        assert!(fb.pixels.chunks_exact(4).all(|px| px[3] == 255));
        drop(fb);
        // Región totalmente fuera: no se toca nada.
        blit(
            &frame,
            &image,
            &InclusiveRectangle {
                left: 4,
                top: 0,
                right: 5,
                bottom: 0,
            },
        );
        assert!(lock(&frame).take_dirty().is_none());
    }
}
