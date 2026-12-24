//! Conexión SSH: verificación de host, autenticación y shell interactiva.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use russh::client::{self, AuthResult, KeyboardInteractiveAuthResponse};
use russh::keys::agent::AgentIdentity;
use russh::keys::ssh_key::private::KeypairData;
use russh::keys::ssh_key::{Certificate, HashAlg, PrivateKey};
use russh::keys::{PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, Disconnect, MethodKind, MethodSet};
use tokio::sync::{mpsc, oneshot};

use crate::changed_key::{self, Change, ChangedKey};
use crate::console::{self, Guest, Started};
use crate::i18n::tr;
use crate::keys::{CertInfo, CertValidity};
use crate::known_hosts;
use crate::model::{AuthMethod, Session};
use crate::old_algorithms;
use crate::terminal::{TermBackend, TermCmd, TermEvent};
use crate::totp::Totp;
use crate::trf;
use crate::tunnels::{self, RemoteForwards};
use crate::x11::X11Forward;

mod greeting_limit;

/// Función que despierta la interfaz (pide un repintado).
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Estado compartido entre una conexión y sus manejadores de canales.
#[derive(Default)]
pub struct ConnShared {
    /// Reenvíos remotos (`-R`) activos: puerto del servidor → destino local.
    pub remote_forwards: RemoteForwards,
    /// Reenvío X11 activo, si el servidor lo aceptó.
    pub x11: Mutex<Option<Arc<X11Forward>>>,
    /// Agente SSH local que se reenvía a este equipo. Solo lo hay si el
    /// servidor aceptó el reenvío: sin él no se atienden los canales de
    /// agente que abra.
    pub agent_forward: Mutex<Option<crate::agent::AgentKind>>,
    /// Los algoritmos acordados en el saludo.
    pub agreed: Mutex<Option<old_algorithms::Agreed>>,
    /// Los túneles del equipo, que abre la primera consola y comparten las
    /// demás.
    pub tunnels: tunnels::Carried,
    /// Turno para pedir esos dos reenvíos: con dos consolas que lleguen a la
    /// vez, la segunda se encuentra ya puestos los de la primera.
    forwarding: tokio::sync::Mutex<()>,
}

/// Conexión SSH autenticada. Mantiene vivo el salto (bastión) por el que
/// pasa, si lo hay.
pub struct SshConnection {
    handle: client::Handle<ClientHandler>,
    pub shared: Arc<ConnShared>,
    /// Lo que se ha contado de sus algoritmos y de los de sus saltos.
    pub algorithms: old_algorithms::Notes,
    _jump: Option<SshHandle>,
}

impl std::ops::Deref for SshConnection {
    type Target = client::Handle<ClientHandler>;

    fn deref(&self) -> &Self::Target {
        &self.handle
    }
}

/// Conexión SSH autenticada, compartible entre terminal, SFTP y túneles.
pub type SshHandle = Arc<SshConnection>;

/// Quien ha terminado con una conexión la suelta aquí. Es de todos los que
/// guardan la suya (consolas, exploradores, contenedores, navegadores, ficheros
/// abiertos como root, lo que aún se esté copiando…), la abriera quien la
/// abriera: solo el último se la cierra al servidor.
pub(crate) async fn release(handle: SshHandle) {
    // (Si los dos últimos la sueltan a la vez, ninguno se ve solo; entonces se
    // cierra ella al quedarse sin nadie.)
    if Arc::strong_count(&handle) == 1 {
        let _ = handle.disconnect(Disconnect::ByApplication, "", "es").await;
    }
}

pub struct SecretAnswer {
    pub value: String,
    /// El usuario pidió guardar el secreto en el baúl.
    pub save: bool,
}

/// Preguntas que la conexión necesita hacer al usuario.
pub enum PromptRequest {
    /// Host desconocido: ¿confiar en esta clave?
    HostKey {
        host: String,
        port: u16,
        algorithm: String,
        fingerprint: String,
        reply: oneshot::Sender<bool>,
    },
    /// El servidor no enseña la clave (o el certificado) que se guardó:
    /// ¿sustituirla? Solo llega de una conexión que alguien está esperando
    /// (véase [`Prompter::attended`]).
    ChangedKey {
        change: Change,
        reply: oneshot::Sender<bool>,
    },
    /// Pedir una contraseña / passphrase / respuesta.
    Secret {
        title: String,
        message: String,
        echo: bool,
        allow_save: bool,
        reply: oneshot::Sender<Option<SecretAnswer>>,
    },
}

/// Si algo de lo guardado no ha valido para entrar (véase
/// [`Prompter::refusal`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Refusal {
    #[default]
    No,
    /// La conexión se ha cortado al mandarlo. Es lo que hace un servidor en
    /// mantenimiento, aunque valga, y también alguno cuando no vale.
    Cut,
    /// Iba con un código de un solo uso, que puede haberse gastado en otro
    /// sitio: quizá valga la próxima vez.
    Maybe,
    Yes,
}

/// Canal hacia la interfaz para hacer preguntas al usuario.
#[derive(Clone)]
pub struct Prompter {
    tx: std::sync::mpsc::Sender<PromptRequest>,
    waker: Waker,
    /// Aviso que se antepone, una sola vez, a la siguiente pregunta de un
    /// secreto (véase [`Prompter::with_preface`]).
    preface: Option<Arc<Mutex<Option<String>>>>,
    /// Hay alguien esperando esta conexión (véase [`Prompter::attended`]).
    attended: bool,
    /// Dónde se anotan los algoritmos de lo que se conecte con él (véase
    /// [`Prompter::noting`]).
    algorithms: Option<old_algorithms::Notes>,
    /// Véase [`Prompter::refusal`].
    refusal: Arc<Mutex<Refusal>>,
}

impl Prompter {
    pub fn new(tx: std::sync::mpsc::Sender<PromptRequest>, waker: Waker) -> Self {
        Self {
            tx,
            waker,
            preface: None,
            attended: false,
            algorithms: None,
            refusal: Arc::default(),
        }
    }

    /// El mismo canal, para una conexión que el usuario acaba de pedir y está
    /// esperando: solo a él se le pregunta si sustituye la clave de un
    /// servidor que ha cambiado. Sin esto, la conexión falla y dice que hay
    /// que conectarse a mano, que es lo que toca en lo que se conecta solo.
    pub fn attended(&self) -> Self {
        Self {
            attended: true,
            ..self.clone()
        }
    }

    /// El mismo canal, para lo que venga después de esa conexión sin que lo
    /// pida nadie: una reconexión, otra conexión más de la misma sesión.
    pub fn unattended(&self) -> Self {
        Self {
            attended: false,
            ..self.clone()
        }
    }

    pub fn is_attended(&self) -> bool {
        self.attended
    }

    /// El mismo canal, para una conexión de la que alguien quiere saber con
    /// qué algoritmos se ha hecho o por cuáles no ha podido hacerse (véase
    /// [`old_algorithms::Notes`]).
    pub fn noting(&self, notes: &old_algorithms::Notes) -> Self {
        Self {
            algorithms: Some(notes.clone()),
            ..self.clone()
        }
    }

    /// El mismo canal, pero la siguiente pregunta de un secreto empezará
    /// con `notice`: para explicar por qué se pregunta algo que no se
    /// esperaba (la contraseña no ha podido salir de KeePass, por ejemplo).
    pub fn with_preface(&self, notice: String) -> Self {
        Self {
            preface: Some(Arc::new(Mutex::new(Some(notice)))),
            ..self.clone()
        }
    }

    /// Si con él se ha enviado algo guardado (en el baúl o en un gestor) que no
    /// ha valido. Lo mira lo que se conecta solo, para no volver a mandarlo; una
    /// pregunta que se ha quedado sin contestar no cuenta.
    pub fn refusal(&self) -> Refusal {
        *self.refusal.lock().unwrap()
    }

    /// Algo guardado no ha valido; con `code`, iba con un código.
    fn refused(&self, code: bool) {
        self.note_refusal(if code { Refusal::Maybe } else { Refusal::Yes });
    }

    /// La conexión se ha cortado al mandar algo guardado.
    fn cut(&self) {
        self.note_refusal(Refusal::Cut);
    }

    fn note_refusal(&self, refusal: Refusal) {
        let mut worst = self.refusal.lock().unwrap();
        *worst = refusal.max(*worst);
    }

    pub fn wake(&self) {
        (self.waker)();
    }

    /// La función que despierta la interfaz, para quien avise por su cuenta.
    pub fn waker(&self) -> Waker {
        self.waker.clone()
    }

    /// Pregunta si se confía en la clave (o certificado) de un servidor
    /// desconocido. `algorithm` describe el tipo de clave o certificado.
    pub async fn confirm_host_key(
        &self,
        host: &str,
        port: u16,
        algorithm: String,
        fingerprint: String,
    ) -> bool {
        let (reply, rx) = oneshot::channel();
        let sent = self.tx.send(PromptRequest::HostKey {
            host: host.to_string(),
            port,
            algorithm,
            fingerprint,
            reply,
        });
        if sent.is_err() {
            return false;
        }
        self.wake();
        rx.await.unwrap_or(false)
    }

    /// Enseña que un servidor ha cambiado de clave (o de certificado) y
    /// pregunta si se sustituye la guardada.
    pub async fn confirm_changed_key(&self, change: &Change) -> bool {
        let (reply, rx) = oneshot::channel();
        let sent = self.tx.send(PromptRequest::ChangedKey {
            change: change.clone(),
            reply,
        });
        if sent.is_err() {
            return false;
        }
        self.wake();
        rx.await.unwrap_or(false)
    }

    /// Pide un secreto al usuario. `None` si cancela.
    pub async fn secret(
        &self,
        title: &str,
        message: &str,
        echo: bool,
        allow_save: bool,
    ) -> Option<SecretAnswer> {
        let (reply, rx) = oneshot::channel();
        let preface = self
            .preface
            .as_ref()
            .and_then(|pending| pending.lock().ok()?.take());
        let message = match preface {
            Some(notice) => format!("{notice}\n\n{message}"),
            None => message.to_string(),
        };
        self.tx
            .send(PromptRequest::Secret {
                title: title.to_string(),
                message,
                echo,
                allow_save,
                reply,
            })
            .ok()?;
        self.wake();
        rx.await.ok().flatten()
    }
}

/// Secretos ya conocidos (sacados del baúl) para una sesión.
#[derive(Default, Clone)]
pub struct Credentials {
    pub password: Option<String>,
    pub passphrase: Option<String>,
    /// Texto de la clave privada, cuando no está en un fichero: la de una
    /// credencial del baúl (clave pegada) o la de una conexión temporal. Se
    /// usa en memoria: no se escribe en ningún sitio.
    pub private_key: Option<String>,
    /// Generador de códigos TOTP con el que contestar solo cuando el
    /// servidor pida un código de verificación (segundo factor).
    pub totp: Option<Totp>,
}

/// Sesión con todo lo necesario para conectar: sus secretos y, si hace
/// falta, el equipo intermedio (bastión) por el que hay que pasar.
#[derive(Clone)]
pub struct Endpoint {
    pub session: Session,
    pub creds: Credentials,
    pub via: Option<Box<Endpoint>>,
}

impl Endpoint {
    /// Conexión directa, sin saltos.
    pub fn direct(session: Session, creds: Credentials) -> Self {
        Self {
            session,
            creds,
            via: None,
        }
    }

    /// Encadena una lista de saltos (el primero es el más cercano a
    /// nosotros). El resultado es el último salto, que lleva dentro a los
    /// anteriores; `None` si la lista está vacía.
    pub fn route(hops: impl IntoIterator<Item = (Session, Credentials)>) -> Option<Self> {
        let mut route: Option<Endpoint> = None;
        for (session, creds) in hops {
            route = Some(Endpoint {
                session,
                creds,
                via: route.map(Box::new),
            });
        }
        route
    }

    /// Destino al que se llega pasando, en orden, por `hops`.
    pub fn through(
        hops: impl IntoIterator<Item = (Session, Credentials)>,
        session: Session,
        creds: Credentials,
    ) -> Self {
        Self {
            session,
            creds,
            via: Self::route(hops).map(Box::new),
        }
    }
}

/// Flujo de bytes hacia un equipo: un socket TCP directo o un canal SSH
/// abierto desde el último salto.
///
/// Es un tipo concreto (y no un objeto `dyn`) a propósito: con un objeto
/// dinámico el compilador no logra demostrar que los futuros de IronRDP se
/// pueden mover entre hilos.
pub enum NetStream {
    Tcp(tokio::net::TcpStream),
    Ssh(russh::ChannelStream<client::Msg>),
}

impl tokio::io::AsyncRead for NetStream {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            NetStream::Tcp(s) => std::pin::Pin::new(s).poll_read(cx, buf),
            NetStream::Ssh(s) => std::pin::Pin::new(s).poll_read(cx, buf),
        }
    }
}

impl tokio::io::AsyncWrite for NetStream {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        match self.get_mut() {
            NetStream::Tcp(s) => std::pin::Pin::new(s).poll_write(cx, buf),
            NetStream::Ssh(s) => std::pin::Pin::new(s).poll_write(cx, buf),
        }
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            NetStream::Tcp(s) => std::pin::Pin::new(s).poll_flush(cx),
            NetStream::Ssh(s) => std::pin::Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            NetStream::Tcp(s) => std::pin::Pin::new(s).poll_shutdown(cx),
            NetStream::Ssh(s) => std::pin::Pin::new(s).poll_shutdown(cx),
        }
    }
}

/// Se cumple si la pestaña que ha pedido una conexión se cierra antes de que
/// esté lista (`ready`). Quien la abre la deja entonces a medias: con ella se
/// va la pregunta que estuviera haciendo, que ya no espera nadie. `tab` es el
/// canal por el que manda la pestaña. (Los terminales y RDP leen ese canal
/// mientras conectan y no lo necesitan.)
pub(crate) async fn closed_before_ready<C>(
    tab: mpsc::WeakUnboundedSender<C>,
    ready: Arc<std::sync::atomic::AtomicBool>,
) {
    while !ready.load(std::sync::atomic::Ordering::Relaxed) {
        if tab.strong_count() == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Ya está lista: si se cierra, acaba ella sola y en orden.
    std::future::pending().await
}

/// Camino hasta un equipo que no habla SSH (RDP, VNC, Telnet): directo o a
/// través de una cadena de saltos SSH que se mantiene abierta mientras viva.
pub struct Route {
    last_hop: Option<SshHandle>,
    /// Conectar directamente aunque haya un proxy de salida.
    bypass_proxy: bool,
    /// Keepalive de TCP de la conexión directa (Telnet, VNC, RDP, FTP).
    keepalive: crate::keepalive::Keepalive,
}

impl Route {
    /// Abre la cadena de saltos (si la hay). Devuelve también los secretos
    /// validados que el usuario pidió guardar.
    pub async fn establish(
        via: Option<&Endpoint>,
        prompter: &Prompter,
        status: &(dyn Fn(String) + Send + Sync),
    ) -> Result<(Self, Vec<(String, String)>)> {
        match via {
            None => Ok((
                Self {
                    last_hop: None,
                    bypass_proxy: false,
                    keepalive: crate::keepalive::current(),
                },
                vec![],
            )),
            Some(endpoint) => {
                let connected = connect_chain(endpoint, true, prompter, status)
                    .await
                    .with_context(|| {
                        trf!("en el salto {name}", name = endpoint.session.display_name())
                    })?;
                Ok((
                    Self {
                        last_hop: Some(connected.handle),
                        bypass_proxy: false,
                        keepalive: crate::keepalive::current(),
                    },
                    connected.to_save,
                ))
            }
        }
    }

    pub fn is_direct(&self) -> bool {
        self.last_hop.is_none()
    }

    /// Pide que la conexión directa no pase por el proxy de salida.
    pub fn without_proxy(mut self, bypass: bool) -> Self {
        self.bypass_proxy = bypass;
        self
    }

    /// El keepalive de TCP de la conexión directa: el del equipo al que se
    /// conecta. (Por un salto, ya lo mantiene el keepalive SSH del salto.)
    pub fn with_keepalive(mut self, keepalive: crate::keepalive::Keepalive) -> Self {
        self.keepalive = keepalive;
        self
    }

    /// Abre una conexión con `host:port`: directa, o desde el último salto.
    pub async fn connect(&self, host: &str, port: u16) -> Result<NetStream> {
        Ok(self.connect_with_addr(host, port).await?.stream)
    }

    /// Como [`Route::connect`], devolviendo además las direcciones del
    /// socket cuando la conexión es directa.
    ///
    /// El futuro no toma prestado nada (copia lo que necesita), de modo que
    /// se puede esperar dentro de tareas que saltan entre hilos.
    pub fn connect_with_addr(
        &self,
        host: &str,
        port: u16,
    ) -> impl Future<Output = Result<RouteStream>> + Send + 'static {
        let hop = self.last_hop.clone();
        let host = host.to_string();
        let bypass = self.bypass_proxy;
        let keepalive = self.keepalive;
        async move {
            match hop {
                None => {
                    let stream = crate::proxy::dial(&host, port, bypass, CONNECT_TIMEOUT).await?;
                    // (Si el sistema no lo admite, se sigue sin él.)
                    let _ = keepalive.apply_tcp(&stream);
                    Ok(RouteStream {
                        local_addr: stream.local_addr().ok(),
                        peer_addr: stream.peer_addr().ok(),
                        stream: NetStream::Tcp(stream),
                    })
                }
                Some(hop) => {
                    let channel = tokio::time::timeout(
                        CONNECT_TIMEOUT,
                        hop.channel_open_direct_tcpip(host.clone(), port as u32, "127.0.0.1", 0),
                    )
                    .await
                    .map_err(|_| {
                        anyhow!(
                            "{}",
                            trf!(
                                "Tiempo de espera agotado saltando hacia {host}:{port}",
                                host,
                                port
                            )
                        )
                    })?
                    .map_err(|e| {
                        anyhow!(
                            "{}",
                            trf!(
                                "El último salto no pudo abrir la conexión con {host}:{port}: {e}",
                                host,
                                port,
                                e
                            )
                        )
                    })?;
                    Ok(RouteStream {
                        local_addr: None,
                        peer_addr: None,
                        stream: NetStream::Ssh(channel.into_stream()),
                    })
                }
            }
        }
    }
}

/// Conexión abierta por una [`Route`].
pub struct RouteStream {
    pub stream: NetStream,
    /// Dirección local del socket (solo en conexiones directas).
    pub local_addr: Option<std::net::SocketAddr>,
    /// Dirección del equipo remoto (solo en conexiones directas).
    pub peer_addr: Option<std::net::SocketAddr>,
}

pub struct ClientHandler {
    host: String,
    port: u16,
    known_hosts: PathBuf,
    prompter: Prompter,
    shared: Arc<ConnShared>,
    /// Diagnóstico de conexión: anota lo que se ve del saludo.
    probe: Option<Arc<crate::diagnostics::Probe>>,
}

impl client::Handler for ClientHandler {
    type Error = anyhow::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let key = match server_public_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key,
            PublicKeyOrCertificate::Certificate(_) => {
                bail!(
                    "{}",
                    tr("El servidor presentó un certificado de host; no está soportado")
                )
            }
        };
        let known = known_hosts::check(&self.known_hosts, &self.host, self.port, key);
        // El diagnóstico anota la clave y puede aceptar una desconocida
        // solo para esa conexión, sin preguntar ni guardarla.
        if let Some(probe) = &self.probe
            && probe.note_host_key(key, &known)
        {
            return Ok(true);
        }
        match known {
            Ok(known_hosts::Status::Known) => Ok(true),
            Ok(known_hosts::Status::Unknown) => {
                let accepted = self
                    .prompter
                    .confirm_host_key(
                        &self.host,
                        self.port,
                        key.algorithm().to_string(),
                        key.fingerprint(HashAlg::Sha256).to_string(),
                    )
                    .await;
                if !accepted {
                    bail!("{}", tr("Clave de host rechazada por el usuario"));
                }
                known_hosts::learn(&self.known_hosts, &self.host, self.port, key).with_context(
                    || trf!("guardando en {path}", path = self.known_hosts.display()),
                )?;
                Ok(true)
            }
            // La conexión se para aquí. Si se pregunta, es ya sin ella: véase
            // `connect_via`.
            Ok(known_hosts::Status::Changed(saved)) => {
                Err(ChangedKey::ssh(&self.host, self.port, &saved, key).into())
            }
            Ok(known_hosts::Status::Revoked) => {
                Err(ChangedKey::revoked(&self.host, self.port, key).into())
            }
            Err(e) => Err(anyhow!("{}", trf!("error leyendo known_hosts: {e}", e))),
        }
    }

    async fn kex_done(
        &mut self,
        _shared_secret: Option<&[u8]>,
        names: &russh::Names,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        if let Some(probe) = &self.probe {
            probe.note_algorithms(names);
        }
        *self.shared.agreed.lock().unwrap() = Some(names.into());
        Ok(())
    }

    /// Conexión entrante por un reenvío remoto (`-R`).
    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        _connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let target = self
            .shared
            .remote_forwards
            .lock()
            .unwrap()
            .get(&connected_port)
            .and_then(|forward| forward.target.clone());
        // Solo se aceptan los reenvíos que hemos pedido; el resto se rechaza
        // al soltar `reply`.
        if let Some(target) = target {
            reply.accept().await;
            tokio::spawn(async move {
                let _ = tunnels::serve_remote(channel.into_stream(), target).await;
            });
        }
        Ok(())
    }

    /// El equipo remoto quiere hablar con nuestro agente SSH. Solo se le
    /// deja si el reenvío se pidió para esta conexión y él lo aceptó.
    async fn server_channel_open_agent_forward(
        &mut self,
        channel: russh::Channel<client::Msg>,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let forwarded = *self.shared.agent_forward.lock().unwrap();
        if let Some(kind) = forwarded {
            reply.accept().await;
            tokio::spawn(async move {
                let _ = crate::agent::bridge(channel.into_stream(), kind).await;
            });
        }
        Ok(())
    }

    /// Una aplicación gráfica remota abre una conexión X11.
    async fn server_channel_open_x11(
        &mut self,
        channel: russh::Channel<client::Msg>,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let forward = self.shared.x11.lock().unwrap().clone();
        if let Some(forward) = forward {
            reply.accept().await;
            tokio::spawn(async move {
                let _ = forward.bridge(channel.into_stream()).await;
            });
        }
        Ok(())
    }
}

/// Espera a que el servidor conteste a lo último que se ha pedido en el
/// canal: si lo acepta.
async fn accepted(channel: &mut russh::Channel<client::Msg>) -> bool {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => break true,
                Some(ChannelMsg::Failure) | Some(ChannelMsg::Close) | None => break false,
                Some(_) => {}
            }
        }
    })
    .await
    .unwrap_or(false)
}

/// Pide el reenvío del agente en el canal y espera la respuesta.
async fn request_agent(
    channel: &mut russh::Channel<client::Msg>,
    handle: &SshHandle,
    emit: &Emit,
) -> Result<()> {
    // Ya lo lleva la conexión (por otra consola): es uno y vale para todas.
    // Se pide también en este canal por los servidores que lo dan a cada
    // sesión; los que no (OpenSSH) lo niegan, y no pasa nada.
    if handle.shared.agent_forward.lock().unwrap().is_some() {
        channel.agent_forward(true).await?;
        accepted(channel).await;
        return Ok(());
    }
    // El mismo agente con el que se autenticaría: el de OpenSSH o Pageant.
    let kind = match crate::agent::pick().await {
        Ok(kind) => kind,
        Err(e) => {
            emit(TermEvent::Status(trf!(
                "Reenvío del agente no disponible: {error}",
                error = format!("{e:#}")
            )));
            return Ok(());
        }
    };
    channel.agent_forward(true).await?;
    if accepted(channel).await {
        *handle.shared.agent_forward.lock().unwrap() = Some(kind);
        emit(TermEvent::Status(
            match kind {
                crate::agent::AgentKind::OpenSsh => tr("Reenvío del agente SSH activo"),
                crate::agent::AgentKind::Pageant => tr("Reenvío del agente SSH activo (Pageant)"),
            }
            .into(),
        ));
    } else {
        emit(TermEvent::Status(
            tr("El servidor rechazó el reenvío del agente (¿AllowAgentForwarding yes?)").into(),
        ));
    }
    Ok(())
}

/// Resultado de una conexión correcta.
pub struct Connected {
    pub handle: SshHandle,
    /// Secretos (clave del baúl, valor) que el usuario pidió guardar y que
    /// han sido validados por una autenticación correcta.
    pub to_save: Vec<(String, String)>,
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Conecta y autentica directamente (sin saltos). `status` recibe mensajes
/// de progreso.
pub async fn connect(
    session: &Session,
    creds: Credentials,
    prompter: &Prompter,
    status: &(dyn Fn(String) + Send + Sync),
) -> Result<Connected> {
    connect_via(session, creds, None, false, prompter, status).await
}

/// Conecta con un destino pasando por sus saltos (bastiones), si los tiene.
pub fn connect_endpoint<'a>(
    endpoint: &'a Endpoint,
    prompter: &'a Prompter,
    status: &'a (dyn Fn(String) + Send + Sync),
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Connected>> + Send + 'a>> {
    connect_chain(endpoint, false, prompter, status)
}

/// Lo mismo, diciendo si el último equipo es a su vez un salto (`hop`): el
/// camino de un RDP o de un VNC, o un tramo del de otro equipo.
fn connect_chain<'a>(
    endpoint: &'a Endpoint,
    hop: bool,
    prompter: &'a Prompter,
    status: &'a (dyn Fn(String) + Send + Sync),
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Connected>> + Send + 'a>> {
    Box::pin(async move {
        let mut to_save = vec![];
        let jump = match &endpoint.via {
            Some(via) => {
                let connected = connect_chain(via, true, prompter, status)
                    .await
                    .with_context(|| {
                        trf!("en el salto {name}", name = via.session.display_name())
                    })?;
                to_save.extend(connected.to_save);
                Some(connected.handle)
            }
            None => None,
        };
        let mut connected = connect_via(
            &endpoint.session,
            endpoint.creds.clone(),
            jump,
            hop,
            prompter,
            status,
        )
        .await?;
        to_save.append(&mut connected.to_save);
        connected.to_save = to_save;
        Ok(connected)
    })
}

/// Nombre de un equipo para los mensajes: «nombre (host:puerto)».
fn describe(session: &Session) -> String {
    let address = format!("{}:{}", session.host.trim(), session.port);
    let name = session.name.trim();
    if name.is_empty() || name == session.host.trim() {
        address
    } else {
        format!("{name} ({address})")
    }
}

async fn connect_via(
    session: &Session,
    creds: Credentials,
    jump: Option<SshHandle>,
    hop: bool,
    prompter: &Prompter,
    status: &(dyn Fn(String) + Send + Sync),
) -> Result<Connected> {
    // La contraseña, el usuario y el TOTP pueden salir de KeePass.
    let mut creds = creds;
    let keepass = crate::keepass::fill(session, &mut creds, prompter, status).await;
    let (session, prompter) = match &keepass {
        Some(filled) => (&filled.session, &filled.prompter),
        None => (session, prompter),
    };
    // El usuario lo ponía una credencial del baúl que no se ha podido leer.
    let asked = crate::credentials::ask_username(session, prompter).await;
    let session = asked.as_ref().unwrap_or(session);

    // (Sin nadie que lo pida, van con la conexión: las de sus saltos.)
    let algorithms = prompter
        .algorithms
        .clone()
        .or_else(|| jump.as_ref().map(|jump| jump.algorithms.clone()))
        .unwrap_or_default();
    let (mut handle, shared) = loop {
        match greet(session, jump.as_ref(), prompter, status).await {
            Ok(greeted) => break greeted,
            // Si es que no enseña la clave guardada, se pregunta con esa
            // conexión ya cerrada (comprobar una huella lleva más de lo que
            // espera un servidor) y, si se sustituye, se abre otra.
            Err(e) => {
                algorithms.failed(&e);
                changed_key::settle(e, session, hop, prompter, status).await?
            }
        }
    };
    algorithms.greeted(session, shared.agreed.lock().unwrap().clone());

    let to_save = authenticate(&mut handle, session, creds, prompter, status, 3).await?;

    Ok(Connected {
        handle: Arc::new(SshConnection {
            handle,
            shared,
            algorithms,
            _jump: jump,
        }),
        to_save,
    })
}

/// Llega hasta el equipo (directamente o desde el salto) y hace el saludo SSH.
async fn greet(
    session: &Session,
    jump: Option<&SshHandle>,
    prompter: &Prompter,
    status: &(dyn Fn(String) + Send + Sync),
) -> Result<(client::Handle<ClientHandler>, Arc<ConnShared>)> {
    let host = session.host.trim().to_string();
    match jump {
        // A través del bastión: un canal TCP directo hace de transporte.
        Some(jump) => {
            status(trf!("Saltando hacia {host}…", host = describe(session)));
            let channel = tokio::time::timeout(
                CONNECT_TIMEOUT,
                jump.channel_open_direct_tcpip(host.clone(), session.port as u32, "127.0.0.1", 0),
            )
            .await
            .map_err(|_| {
                anyhow!(
                    "{}",
                    trf!(
                        "Tiempo de espera agotado saltando hacia {host}:{port}",
                        host,
                        port = session.port
                    )
                )
            })?
            .map_err(|e| {
                anyhow!(
                    "{}",
                    trf!(
                        "El salto no pudo abrir la conexión con {host}:{port}: {e}",
                        host,
                        port = session.port,
                        e
                    )
                )
            })?;
            handshake(session, channel.into_stream(), prompter, None).await
        }
        None => {
            status(trf!("Conectando a {host}…", host = describe(session)));
            // Directa o, si lo hay, a través del proxy de salida.
            let stream =
                crate::proxy::dial(&host, session.port, session.bypass_proxy, CONNECT_TIMEOUT)
                    .await?;
            handshake(session, stream, prompter, None).await
        }
    }
}

/// Saludo SSH sobre un flujo ya abierto (TCP directo, a través del proxy o
/// un canal desde un salto): versiones, intercambio de claves y verificación
/// de la clave del servidor contra `known_hosts`. `probe` solo lo da el
/// diagnóstico de conexión, para anotar lo que se ve. Si no hay algoritmos en
/// común, el error es un [`old_algorithms::Refused`]. A un servidor que no
/// contesta no se le espera para siempre (véase [`greeting_limit`]).
pub async fn handshake<S>(
    session: &Session,
    stream: S,
    prompter: &Prompter,
    probe: Option<Arc<crate::diagnostics::Probe>>,
) -> Result<(client::Handle<ClientHandler>, Arc<ConnShared>)>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    // (El diagnóstico tiene los suyos, más cortos: aquí solo se cierra lo que
    // él deja a medias.)
    let limit = greeting_limit::LIMIT * if probe.is_some() { 2 } else { 1 };
    handshake_within(limit, session, stream, prompter, probe).await
}

async fn handshake_within<S>(
    limit: Duration,
    session: &Session,
    stream: S,
    prompter: &Prompter,
    probe: Option<Arc<crate::diagnostics::Probe>>,
) -> Result<(client::Handle<ClientHandler>, Arc<ConnShared>)>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    // Keepalive del equipo (o de su carpeta, o el de los ajustes). Sin
    // `inactivity_timeout`: véase `crate::keepalive`.
    let mut config = crate::keepalive::for_session(session).ssh_config();
    old_algorithms::apply(session, &mut config);
    let host = session.host.trim().to_string();
    let known_hosts = crate::paths::known_hosts_file();
    let offered = config.preferred.key.to_mut();
    known_hosts::prefer_saved(&known_hosts, &host, session.port, offered);
    let config = Arc::new(config);
    let shared = Arc::new(ConnShared::default());
    let handler = ClientHandler {
        host,
        port: session.port,
        known_hosts,
        prompter: prompter.clone(),
        shared: shared.clone(),
        probe,
    };
    let greeting = old_algorithms::Greeting::default();
    let greeted = greeting_limit::Greeted::default();
    let stream = greeting.listen(greeted.limit(stream, limit));
    match client::connect_stream(config.clone(), stream, handler).await {
        Ok(handle) => {
            greeted.done();
            Ok((handle, shared))
        }
        Err(_) if greeted.ran_out() => bail!(
            "{}",
            trf!(
                "El servidor acepta la conexión, pero no contesta al saludo SSH (se ha esperado \
                 {secs} s). Puede estar saturado, o no haber un servidor SSH en ese puerto",
                secs = limit.as_secs()
            )
        ),
        Err(e) => Err(greeting.explain(e, session, &config.preferred)),
    }
}

/// Autentica una conexión ya saludada con el método del equipo y, si el
/// servidor lo exige, el paso siguiente (segundo factor). `attempts` es
/// cuántas veces se prueba una contraseña o un código antes de rendirse.
/// Devuelve los secretos que el usuario pidió guardar y han valido.
pub async fn authenticate(
    handle: &mut client::Handle<ClientHandler>,
    session: &Session,
    creds: Credentials,
    prompter: &Prompter,
    status: &(dyn Fn(String) + Send + Sync),
    attempts: usize,
) -> Result<Vec<(String, String)>> {
    let user = session.username.trim().to_string();
    status(trf!("Autenticando como {user}…", user));
    let mut to_save = vec![];
    let mut asker = Asker {
        session,
        user: &user,
        prompter,
        status,
        password: creds.password,
        totp: creds.totp,
        totp_sent: false,
        code_typed: false,
        code_rejected: false,
        attempts: attempts.max(1),
    };
    let outcome = match session.auth {
        AuthMethod::Password => auth_password(handle, &mut asker, &mut to_save).await?,
        AuthMethod::Key => {
            auth_key(
                handle,
                &mut asker,
                creds.passphrase,
                creds.private_key,
                &mut to_save,
            )
            .await?
        }
        AuthMethod::Agent => auth_agent(handle, &mut asker).await?,
    };
    // El servidor dio por bueno el primer paso y exige otro más.
    if let Outcome::Partial(remaining) = outcome {
        second_factor(handle, &mut asker, remaining, &mut to_save).await?;
    }
    Ok(to_save)
}

/// Cómo termina un intento de autenticación con un método.
enum Outcome {
    Success,
    /// Aceptado, pero el servidor exige además otro método (segundo factor).
    Partial(MethodSet),
    Rejected(MethodSet),
}

impl From<AuthResult> for Outcome {
    fn from(result: AuthResult) -> Self {
        match result {
            AuthResult::Success => Outcome::Success,
            AuthResult::Failure {
                remaining_methods,
                partial_success: true,
            } => Outcome::Partial(remaining_methods),
            AuthResult::Failure {
                remaining_methods, ..
            } => Outcome::Rejected(remaining_methods),
        }
    }
}

/// Lo necesario para contestar a lo que pregunte el servidor al autenticar:
/// con lo que ya se sabe (contraseña, TOTP) o preguntando al usuario.
struct Asker<'a> {
    session: &'a Session,
    user: &'a str,
    prompter: &'a Prompter,
    status: &'a (dyn Fn(String) + Send + Sync),
    /// Contraseña conocida (del baúl): vale para una sola pregunta.
    password: Option<String>,
    /// Generador TOTP del equipo. Contesta una sola vez por conexión: si el
    /// servidor no acepta su código, el siguiente se le pide al usuario.
    totp: Option<Totp>,
    totp_sent: bool,
    /// El usuario ya ha tecleado algún código en esta conexión.
    code_typed: bool,
    /// El servidor acaba de rechazar un código de verificación.
    code_rejected: bool,
    /// Intentos con una contraseña o un código rechazados (el diagnóstico
    /// de conexión solo hace uno).
    attempts: usize,
}

impl Asker<'_> {
    fn target(&self) -> String {
        format!("{}@{}", self.user, self.session.host.trim())
    }

    /// Código TOTP para contestar al servidor, si este equipo tiene generador
    /// y aún no se ha usado en esta conexión.
    async fn totp_code(&mut self) -> Option<String> {
        if self.totp_sent {
            return None;
        }
        let code = fresh_code(self.totp.as_ref()?, self.status).await?;
        self.totp_sent = true;
        (self.status)(tr("Código de verificación TOTP enviado").into());
        Some(code)
    }
}

/// Último periodo cuyo código TOTP se ha enviado, por secreto. Muchos
/// servidores no admiten dos veces el mismo código (`pam_google_authenticator`
/// lo impide de fábrica): si el de ahora ya se envió —al abrir otra pestaña
/// del mismo equipo, por ejemplo— se espera al siguiente.
static TOTP_SENT: Mutex<BTreeMap<[u8; 32], u64>> = Mutex::new(BTreeMap::new());

/// Espera máxima al siguiente código; si hiciera falta más, se pregunta.
const TOTP_MAX_WAIT: Duration = Duration::from_secs(45);

/// Un código TOTP que no se haya enviado ya desde este programa. `None` si
/// habría que esperar demasiado al siguiente.
async fn fresh_code(totp: &Totp, status: &(dyn Fn(String) + Send + Sync)) -> Option<String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    // Se reserva el periodo antes de esperar: dos conexiones simultáneas no
    // deben acabar enviando el mismo código.
    let (step, wait) = {
        let mut sent = TOTP_SENT.lock().unwrap();
        let id = totp.fingerprint();
        let current = totp.step_at(now.as_secs());
        let step = match sent.get(&id) {
            Some(last) if *last >= current => last + 1,
            _ => current,
        };
        let wait = Duration::from_secs(step.saturating_mul(totp.period)).saturating_sub(now);
        if wait > TOTP_MAX_WAIT {
            return None;
        }
        sent.insert(id, step);
        (step, wait)
    };
    if !wait.is_zero() {
        status(trf!(
            "El código TOTP de ahora ya se ha usado: esperando al siguiente ({secs} s)…",
            secs = wait.as_secs() + 1
        ));
        tokio::time::sleep(wait + Duration::from_millis(100)).await;
    }
    Some(totp.code_for_step(step))
}

/// `true` si lo que pregunta el servidor parece un código de verificación de
/// un solo uso (TOTP) y no una contraseña.
fn asks_for_code(prompt: &str) -> bool {
    let prompt = prompt.to_lowercase();
    // Palabras sueltas, para no ver «otp» dentro de otra.
    let words: Vec<&str> = prompt
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let has_word = |wanted: &[&str]| words.iter().any(|word| wanted.contains(word));
    if has_word(&[
        "otp",
        "totp",
        "2fa",
        "mfa",
        "token",
        "passcode",
        "authenticator",
        "autenticador",
    ]) {
        return true;
    }
    let phrases = [
        "one-time",
        "one time",
        "verification",
        "verificación",
        "verificacion",
        "two-factor",
        "two factor",
        "segundo factor",
        "doble factor",
        "un solo uso",
    ];
    if phrases.iter().any(|phrase| prompt.contains(phrase)) {
        return true;
    }
    // «Code» a secas, salvo que hable de una contraseña.
    has_word(&["code", "código", "codigo"])
        && !prompt.contains("password")
        && !prompt.contains("contraseña")
}

/// Lo que se dice cuando no vale la contraseña que se ha mandado sin
/// preguntar: la del baúl o, en una conexión temporal, la que se escribió en
/// su ficha. `code`: el servidor pidió también un código.
fn rejected(session: &Session, code: bool) -> &'static str {
    let typed = session
        .secrets
        .as_ref()
        .is_some_and(|secrets| !secrets.password.is_empty());
    match (typed, code) {
        (true, false) => tr("La contraseña que escribiste fue rechazada"),
        (true, true) => {
            tr("La contraseña que escribiste o el código de verificación fueron rechazados")
        }
        (false, false) => tr("La contraseña guardada fue rechazada"),
        (false, true) => tr("La contraseña guardada o el código de verificación fueron rechazados"),
    }
}

async fn auth_password(
    handle: &mut client::Handle<ClientHandler>,
    asker: &mut Asker<'_>,
    to_save: &mut Vec<(String, String)>,
) -> Result<Outcome> {
    let session = asker.session;
    let mut stored = asker.password.take();
    let target = asker.target();
    // En el último intento fallido el servidor pidió también un código: no
    // se puede saber cuál de las dos cosas estaba mal.
    let mut code_involved = false;
    for attempt in 0..asker.attempts {
        let (password, save, from_vault) = match stored.take() {
            Some(p) => (p, false, true),
            None => {
                let msg = if code_involved {
                    trf!(
                        "Contraseña o código de verificación incorrectos. \
                         Contraseña para {target}",
                        target
                    )
                } else if attempt == 0 {
                    trf!("Contraseña para {target}", target)
                } else {
                    trf!("Contraseña incorrecta. Contraseña para {target}", target)
                };
                // (Lo que se teclea no cambia una credencial guardada: esa
                // se cambia en el baúl.)
                let can_save = asker.session.can_save_secrets();
                match asker
                    .prompter
                    .secret(tr("Autenticación SSH"), &msg, false, can_save)
                    .await
                {
                    Some(a) => (a.value, a.save && can_save, false),
                    None => bail!("{}", tr("Autenticación cancelada")),
                }
            }
        };

        let result = handle
            .authenticate_password(asker.user, password.clone())
            .await?;
        let mut outcome = Outcome::from(result);
        // Muchos servidores (PAM) solo aceptan keyboard-interactive.
        if let Outcome::Rejected(remaining) = &outcome {
            if remaining.contains(&MethodKind::KeyboardInteractive) {
                let round = keyboard_interactive(handle, asker, Some(&password)).await?;
                code_involved = round.code_asked;
                outcome = round.outcome;
            } else if remaining.is_empty() {
                // (Sin decir qué más admite, lo que hay es una conexión que se ha
                // cortado: véase `Refusal::Cut`.)
                if from_vault {
                    asker.prompter.cut();
                }
                bail!(
                    "{}",
                    tr("El servidor ha cortado la conexión al recibir la contraseña")
                );
            } else if !remaining.contains(&MethodKind::Password) {
                bail!(
                    "{}",
                    tr("El servidor no admite autenticación por contraseña")
                );
            }
        }
        if !matches!(outcome, Outcome::Rejected(_)) {
            // La contraseña ha valido (aunque el servidor pida algo más).
            if let Some(typed) = &session.secrets {
                typed.accepted(&password);
            }
            if save {
                to_save.push((session.password_key(), password));
            }
            return Ok(outcome);
        }
        if from_vault {
            asker.prompter.refused(code_involved);
            (asker.status)(rejected(session, code_involved).into());
        }
    }
    if code_involved {
        bail!(
            "{}",
            tr("Autenticación fallida: contraseña o código de verificación incorrectos")
        )
    }
    bail!("{}", tr("Autenticación fallida: contraseña incorrecta"))
}

/// Segundo factor: el servidor aceptó el primer método y exige otro más
/// (por ejemplo, `AuthenticationMethods publickey,keyboard-interactive`).
async fn second_factor(
    handle: &mut client::Handle<ClientHandler>,
    asker: &mut Asker<'_>,
    mut remaining: MethodSet,
    to_save: &mut Vec<(String, String)>,
) -> Result<()> {
    let target = asker.target();
    let mut failures = 0;
    // Límite defensivo de pasos encadenados.
    for _ in 0..8 {
        let (outcome, what) = if remaining.contains(&MethodKind::KeyboardInteractive) {
            let password = asker.password.take();
            let round = keyboard_interactive(handle, asker, password.as_deref()).await?;
            let what = if round.code_asked {
                tr("el código de verificación")
            } else {
                tr("la respuesta")
            };
            let rejected = matches!(round.outcome, Outcome::Rejected(_));
            asker.code_rejected = round.code_asked && rejected;
            if rejected && round.from_vault {
                asker.prompter.refused(round.code_asked);
            }
            (round.outcome, what)
        } else if remaining.contains(&MethodKind::Password) {
            let (password, save, from_vault) = match asker.password.take() {
                Some(p) => (p, false, true),
                None => {
                    let msg = if failures == 0 {
                        trf!("Contraseña para {target}", target)
                    } else {
                        trf!("Contraseña incorrecta. Contraseña para {target}", target)
                    };
                    let can_save = asker.session.can_save_secrets();
                    match asker
                        .prompter
                        .secret(tr("Autenticación SSH"), &msg, false, can_save)
                        .await
                    {
                        Some(a) => (a.value, a.save && can_save, false),
                        None => bail!("{}", tr("Autenticación cancelada")),
                    }
                }
            };
            let result = handle
                .authenticate_password(asker.user, password.clone())
                .await?;
            let outcome = Outcome::from(result);
            if let Outcome::Rejected(more) = &outcome {
                if from_vault && more.is_empty() {
                    asker.prompter.cut();
                } else if from_vault {
                    asker.prompter.refused(false);
                }
            } else {
                if let Some(typed) = &asker.session.secrets {
                    typed.accepted(&password);
                }
                if save {
                    to_save.push((asker.session.password_key(), password));
                }
            }
            (outcome, tr("la contraseña"))
        } else {
            let methods: Vec<&str> = remaining.iter().map(<&str>::from).collect();
            bail!(
                "{}",
                trf!(
                    "Autenticación fallida: el servidor exige además un método que no se puede \
                     ofrecer aquí ({methods})",
                    methods = methods.join(", ")
                )
            );
        };
        match outcome {
            Outcome::Success => return Ok(()),
            Outcome::Partial(more) => {
                remaining = more;
                failures = 0;
            }
            Outcome::Rejected(more) => {
                failures += 1;
                if failures >= asker.attempts {
                    bail!(
                        "{}",
                        trf!("Autenticación fallida: el servidor rechazó {what}", what)
                    );
                }
                (asker.status)(trf!("El servidor no aceptó {what}", what));
                if !more.is_empty() {
                    remaining = more;
                }
            }
        }
    }
    bail!(
        "{}",
        tr("Autenticación fallida: el servidor encadena demasiados pasos")
    )
}

/// Cómo acabó una ronda de preguntas keyboard-interactive.
struct Interactive {
    outcome: Outcome,
    /// Entre las preguntas había un código de verificación.
    code_asked: bool,
    /// Se ha contestado con algo que ya se tenía, sin preguntar.
    from_vault: bool,
}

/// Autenticación keyboard-interactive. A cada pregunta se contesta con lo
/// que se sabe: el código TOTP si pide un código de verificación, y
/// `password` (una vez) para el primer campo oculto. El resto se pregunta al
/// usuario.
async fn keyboard_interactive(
    handle: &mut client::Handle<ClientHandler>,
    asker: &mut Asker<'_>,
    password: Option<&str>,
) -> Result<Interactive> {
    let mut password = password.map(str::to_string);
    let given = password.is_some();
    let mut code_asked = false;
    let mut from_vault = false;
    let mut response = handle
        .authenticate_keyboard_interactive_start(asker.user, None::<String>)
        .await?;
    // Límite defensivo de rondas.
    for _ in 0..10 {
        match response {
            KeyboardInteractiveAuthResponse::Success => {
                return Ok(Interactive {
                    outcome: Outcome::Success,
                    code_asked,
                    from_vault,
                });
            }
            KeyboardInteractiveAuthResponse::Failure {
                remaining_methods,
                partial_success,
            } => {
                let outcome = if partial_success {
                    Outcome::Partial(remaining_methods)
                } else {
                    Outcome::Rejected(remaining_methods)
                };
                return Ok(Interactive {
                    outcome,
                    code_asked,
                    from_vault,
                });
            }
            KeyboardInteractiveAuthResponse::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                let mut answers = Vec::with_capacity(prompts.len());
                for p in prompts {
                    let wants_code = asks_for_code(&p.prompt);
                    let mut msg = if instructions.is_empty() {
                        p.prompt.clone()
                    } else {
                        format!("{instructions}\n{}", p.prompt)
                    };
                    if wants_code {
                        code_asked = true;
                        if let Some(code) = asker.totp_code().await {
                            answers.push(code);
                            from_vault = true;
                            continue;
                        }
                        let rejected = std::mem::take(&mut asker.code_rejected);
                        if asker.totp_sent && !asker.code_typed {
                            msg = trf!(
                                "El código TOTP automático ya se envió y no bastó: escribe el \
                                 siguiente.\n{msg}",
                                msg
                            );
                        } else if rejected {
                            msg = trf!("El servidor no aceptó el código anterior.\n{msg}", msg);
                        }
                        asker.code_typed = true;
                    } else if !p.echo {
                        if let Some(pw) = password.take() {
                            answers.push(pw);
                            from_vault = true;
                            continue;
                        }
                        // La vuelve a pedir: la que se le ha dado no ha valido.
                        if given {
                            asker.prompter.refused(code_asked);
                        }
                    }
                    let title = if name.is_empty() {
                        tr("Autenticación SSH").to_string()
                    } else {
                        name.clone()
                    };
                    match asker.prompter.secret(&title, &msg, p.echo, false).await {
                        Some(a) => answers.push(a.value),
                        None => bail!("{}", tr("Autenticación cancelada")),
                    }
                }
                let answered = handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await;
                // (Un corte aquí llega como error.)
                if answered.is_err() && from_vault {
                    asker.prompter.cut();
                }
                response = answered?;
            }
        }
    }
    Ok(Interactive {
        outcome: Outcome::Rejected(MethodSet::empty()),
        code_asked,
        from_vault,
    })
}

/// Firma con una clave privada local lo que russh pide firmar al presentar
/// un certificado. Se usa en lugar de `authenticate_openssh_cert` porque este
/// no deja elegir el algoritmo de firma de las claves RSA: anuncia `ssh-rsa`
/// (SHA-1), que los servidores actuales rechazan.
struct KeySigner(Arc<PrivateKey>);

impl russh::Signer for KeySigner {
    type Error = anyhow::Error;

    fn auth_sign(
        &mut self,
        _identity: &AgentIdentity,
        hash_alg: Option<HashAlg>,
        mut to_sign: Vec<u8>,
    ) -> impl Future<Output = Result<Vec<u8>, Self::Error>> + Send {
        use russh::keys::signature::Signer as _;
        use russh::keys::ssh_encoding::Encode as _;
        let signature = match self.0.key_data() {
            KeypairData::Rsa(rsa) => (rsa, hash_alg).try_sign(&to_sign),
            other => other.try_sign(&to_sign),
        };
        async move {
            let signature = signature.map_err(|e| {
                anyhow!("{}", trf!("no se pudo firmar con la clave privada: {e}", e))
            })?;
            // La firma va a continuación de lo firmado, como cadena SSH.
            let blob = signature.encode_vec()?;
            to_sign.extend_from_slice(&(blob.len() as u32).to_be_bytes());
            to_sign.extend_from_slice(&blob);
            Ok(to_sign)
        }
    }
}

/// Busca el certificado con el que acompañar a una clave: el indicado en el
/// equipo o, si no se indica ninguno, el que haya junto a ella
/// (`<clave>-cert.pub`), como hace OpenSSH.
///
/// Un certificado indicado a mano que no se puede usar con esta clave es un
/// error. Uno detectado solo, o uno caducado, no impide intentarlo con la
/// clave sin certificado: `problem` recibe el motivo para contarlo.
fn find_certificate(
    session: &Session,
    key_path: Option<&std::path::Path>,
    key: &PrivateKey,
    problem: &mut Option<String>,
) -> Result<Option<(Certificate, CertInfo)>> {
    let explicit = !session.cert_path.trim().is_empty();
    let path = if explicit {
        crate::paths::expand_tilde(&session.cert_path)
    } else {
        // Una clave pegada no tiene carpeta donde buscar su certificado.
        let Some(key_path) = key_path else {
            return Ok(None);
        };
        crate::keys::cert_path_for(key_path)
    };
    if !explicit && !path.exists() {
        return Ok(None);
    }
    let (cert, info) = match crate::keys::read_cert(&path) {
        Ok(found) => found,
        Err(e) if explicit => return Err(e),
        Err(e) => {
            *problem = Some(format!("{e:#}"));
            return Ok(None);
        }
    };
    // En los mensajes basta el nombre del fichero: la ruta ya se conoce.
    let name = file_name(&path);
    let unusable = if cert.public_key() != key.public_key().key_data() {
        Some(trf!(
            "El certificado {name} no corresponde a la clave {key}",
            name,
            key = match key_path {
                Some(path) => file_name(path),
                None => tr("pegada en el baúl").to_string(),
            }
        ))
    } else if info.host {
        Some(trf!(
            "{name} es un certificado de host, no de usuario",
            name
        ))
    } else {
        None
    };
    if let Some(unusable) = unusable {
        if explicit {
            bail!(unusable);
        }
        *problem = Some(unusable);
        return Ok(None);
    }
    if info.validity() != CertValidity::Valid {
        *problem = Some(trf!(
            "El certificado {name} {validity}",
            name,
            validity = info.validity_text()
        ));
        return Ok(None);
    }
    Ok(Some((cert, info)))
}

/// Nombre de un fichero, sin su carpeta, para los mensajes.
fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string())
}

/// Por qué pudo rechazar el servidor un certificado, para el mensaje.
fn cert_rejection(info: &CertInfo, user: &str) -> String {
    let name = file_name(&info.path);
    if !info.principals.is_empty() && !info.principals.iter().any(|p| p == user) {
        trf!(
            "El servidor no aceptó el certificado {name} (vale para {principals}, no para \
             «{user}»)",
            name,
            principals = info.principals_text(),
            user
        )
    } else {
        trf!(
            "El servidor no aceptó el certificado {name} (¿confía el servidor en la autoridad \
             que lo firmó?)",
            name
        )
    }
}

async fn auth_key(
    handle: &mut client::Handle<ClientHandler>,
    asker: &mut Asker<'_>,
    passphrase: Option<String>,
    pasted: Option<String>,
    to_save: &mut Vec<(String, String)>,
) -> Result<Outcome> {
    let (session, user, prompter, status) =
        (asker.session, asker.user, asker.prompter, asker.status);
    let target = asker.target();
    // La clave sale del baúl (pegada, en memoria) o de su fichero. En los
    // mensajes, lo que se nombra es de dónde viene.
    let (text, key_path, path) = match pasted {
        Some(text) => (text, None, tr("pegada en el baúl").to_string()),
        None => {
            let path = crate::paths::expand_tilde(&session.key_path);
            let text = std::fs::read_to_string(&path)
                .with_context(|| trf!("No se pudo leer la clave {path}", path = path.display()))?;
            let shown = path.display().to_string();
            (text, Some(path), shown)
        }
    };
    let key_path = key_path.as_deref();

    // Una llave de seguridad FIDO2 no se puede usar desde su fichero (ni
    // hace falta su passphrase): firma la llave, a través del agente.
    if let Ok(reference) = PrivateKey::from_openssh(&text)
        && crate::keys::is_security_key(&reference.algorithm())
        && let Some(key_path) = key_path
    {
        return auth_security_key(handle, asker, key_path, reference.public_key()).await;
    }

    let mut pending_save = None;
    let key = if crate::keys::text_is_encrypted(&text) {
        let mut stored = passphrase;
        let mut found = None;
        for attempt in 0..3 {
            let (pass, save, from_vault) = match stored.take() {
                Some(p) => (p, false, true),
                None => {
                    let msg = if attempt == 0 {
                        trf!(
                            "Passphrase de la clave {path} (para {target})",
                            path,
                            target
                        )
                    } else {
                        trf!(
                            "Passphrase incorrecta. Passphrase de {path} (para {target})",
                            path,
                            target
                        )
                    };
                    let can_save = session.can_save_secrets();
                    match prompter
                        .secret(tr("Clave privada"), &msg, false, can_save)
                        .await
                    {
                        Some(a) => (a.value, a.save && can_save, false),
                        None => bail!("{}", tr("Autenticación cancelada")),
                    }
                }
            };
            if let Ok(k) = russh::keys::decode_secret_key(&text, Some(&pass)) {
                if save {
                    pending_save = Some((session.passphrase_key(), pass));
                }
                found = Some(k);
                break;
            }
            if from_vault {
                prompter.refused(false);
            }
        }
        found.ok_or_else(|| anyhow!("{}", tr("No se pudo descifrar la clave privada")))?
    } else {
        russh::keys::decode_secret_key(&text, None)
            .map_err(|e| anyhow!("{}", trf!("Clave privada no válida ({path}): {e}", path, e)))?
    };
    let key = Arc::new(key);

    let mut cert_problem = None;
    let cert = find_certificate(session, key_path, &key, &mut cert_problem)?;
    if let Some(problem) = &cert_problem {
        status(trf!(
            "{problem}: se prueba la clave sin certificado",
            problem
        ));
    }
    let hash = handle.best_supported_rsa_hash().await?.flatten();

    // Primero con el certificado; si el servidor no lo quiere, la clave sola.
    if let Some((cert, info)) = cert {
        let result = handle
            .authenticate_certificate_with(user, cert, hash, &mut KeySigner(key.clone()))
            .await?;
        let outcome = Outcome::from(result);
        if !matches!(outcome, Outcome::Rejected(_)) {
            to_save.extend(pending_save);
            return Ok(outcome);
        }
        let why = cert_rejection(&info, user);
        status(trf!(
            "{problem}: se prueba la clave sin certificado",
            problem = why
        ));
        cert_problem = Some(why);
    }
    let result = handle
        .authenticate_publickey(user, PrivateKeyWithHashAlg::new(key, hash))
        .await?;
    let outcome = Outcome::from(result);
    if matches!(outcome, Outcome::Rejected(_)) {
        match cert_problem {
            Some(problem) => bail!(
                "{}",
                trf!(
                    "El servidor rechazó la clave {path}. {problem}",
                    path,
                    problem
                )
            ),
            None => bail!("{}", trf!("El servidor rechazó la clave {path}", path)),
        }
    }
    to_save.extend(pending_save);
    Ok(outcome)
}

/// Firma con el agente SSH y, si la clave es de una llave de seguridad
/// FIDO2, avisa antes: el agente esperará a que el usuario la toque.
struct AgentSigner<'a> {
    agent: &'a mut crate::agent::Client,
    status: &'a (dyn Fn(String) + Send + Sync),
    /// Nombre de la identidad con la que se va a firmar (russh no lo pasa).
    name: String,
}

impl russh::Signer for AgentSigner<'_> {
    type Error = russh::AgentAuthError;

    async fn auth_sign(
        &mut self,
        identity: &AgentIdentity,
        hash_alg: Option<HashAlg>,
        to_sign: Vec<u8>,
    ) -> Result<Vec<u8>, Self::Error> {
        if crate::keys::is_security_key(&identity.public_key().algorithm()) {
            (self.status)(trf!(
                "Toca la llave de seguridad{name} para confirmar…",
                name = self.name
            ));
        }
        self.agent
            .sign_request(identity, hash_alg, to_sign)
            .await
            .map_err(Into::into)
    }
}

/// « «nombre»», o nada si no tiene nombre (para intercalar en una frase).
fn quoted(name: &str) -> String {
    if name.is_empty() {
        String::new()
    } else {
        trf!(" «{name}»", name)
    }
}

/// Ofrece al servidor, una a una, identidades del agente. Devuelve cómo
/// acabó la que el servidor aceptó, o `None` si no aceptó ninguna; `notes`
/// recibe lo que no se pudo ofrecer (certificados caducados, llaves que no
/// firmaron) para explicarlo.
async fn offer_agent_identities(
    handle: &mut client::Handle<ClientHandler>,
    asker: &Asker<'_>,
    agent: &mut crate::agent::Client,
    identities: Vec<AgentIdentity>,
    notes: &mut Vec<String>,
) -> Result<Option<Outcome>> {
    let (user, status) = (asker.user, asker.status);
    let hash = handle.best_supported_rsa_hash().await?.flatten();
    for identity in identities {
        let name = quoted(identity.comment());
        let security_key = crate::keys::is_security_key(&identity.public_key().algorithm());
        let mut signer = AgentSigner {
            agent: &mut *agent,
            status,
            name: name.clone(),
        };
        let result = match identity {
            AgentIdentity::PublicKey { key, .. } => {
                handle
                    .authenticate_publickey_with(user, key, hash, &mut signer)
                    .await
            }
            // Un certificado cargado en el agente (`ssh-add` lo añade si
            // está junto a la clave).
            AgentIdentity::Certificate { certificate, .. } => {
                let info = CertInfo::from_certificate(std::path::Path::new(""), &certificate);
                if info.host {
                    continue;
                }
                if info.validity() != CertValidity::Valid {
                    let note = trf!(
                        "el certificado «{id}» {validity}",
                        id = info.key_id,
                        validity = info.validity_text()
                    );
                    status(trf!(
                        "El agente tiene un certificado que no vale: {note}",
                        note
                    ));
                    notes.push(note);
                    continue;
                }
                handle
                    .authenticate_certificate_with(user, certificate, hash, &mut signer)
                    .await
            }
        };
        match result.map(Outcome::from) {
            Ok(Outcome::Rejected(_)) => continue,
            Ok(accepted) => return Ok(Some(accepted)),
            // El agente no firmó (llave sin conectar o sin tocar, clave que
            // pide confirmación y se denegó…): se sigue con las demás.
            Err(russh::AgentAuthError::Key(e)) => {
                let note = if security_key {
                    trf!(
                        "la llave de seguridad{name} no firmó (¿está conectada y la has tocado?)",
                        name
                    )
                } else {
                    trf!("el agente no firmó con la clave{name}: {e}", name, e)
                };
                status(trf!("Aviso: {note}", note));
                notes.push(note);
            }
            Err(e) => bail!(
                "{}",
                trf!("Se perdió la conexión mientras firmaba el agente: {e}", e)
            ),
        }
    }
    Ok(None)
}

async fn auth_agent(
    handle: &mut client::Handle<ClientHandler>,
    asker: &mut Asker<'_>,
) -> Result<Outcome> {
    // El agente de OpenSSH o, en Windows, Pageant, según el ajuste.
    let crate::agent::Connected {
        client: mut agent,
        kind,
        identities,
    } = crate::agent::connect().await.map_err(|e| {
        anyhow!(
            "{}",
            trf!(
                "No se pudo usar el agente SSH: {error}",
                error = format!("{e:#}")
            )
        )
    })?;
    if identities.is_empty() {
        match kind {
            crate::agent::AgentKind::OpenSsh => {
                bail!("{}", tr("El agente SSH no tiene ninguna clave cargada"))
            }
            crate::agent::AgentKind::Pageant => {
                bail!("{}", tr("Pageant no tiene ninguna clave cargada"))
            }
        }
    }
    let mut notes = vec![];
    match offer_agent_identities(handle, asker, &mut agent, identities, &mut notes).await? {
        Some(outcome) => Ok(outcome),
        None if notes.is_empty() => {
            bail!(
                "{}",
                tr("Ninguna clave del agente fue aceptada por el servidor")
            )
        }
        None => bail!(
            "{}",
            trf!(
                "Ninguna clave del agente fue aceptada por el servidor ({notes})",
                notes = notes.join("; ")
            )
        ),
    }
}

/// Autenticación con una llave de seguridad FIDO2 elegida como «clave
/// privada». Su fichero solo guarda una referencia: quien firma es la llave,
/// y se llega a ella a través del agente SSH, que debe tenerla cargada.
async fn auth_security_key(
    handle: &mut client::Handle<ClientHandler>,
    asker: &Asker<'_>,
    path: &std::path::Path,
    public: &russh::keys::PublicKey,
) -> Result<Outcome> {
    let name = file_name(path);
    let how = trf!(
        "{name} es una llave de seguridad: firma la propia llave, a través del agente SSH. \
         Cárgala en el agente (ssh-add {path}) y vuelve a conectar",
        name,
        path = path.display()
    );
    let crate::agent::Connected {
        client: mut agent,
        identities,
        ..
    } = crate::agent::connect().await.map_err(|e| {
        anyhow!(
            "{}",
            trf!(
                "No se pudo usar el agente SSH ({error}). {how}",
                error = format!("{e:#}"),
                how
            )
        )
    })?;
    // Solo las identidades de esta llave (la clave y, si lo hay, su
    // certificado, que va primero).
    let (mut certs, mut plain): (Vec<_>, Vec<_>) = identities
        .into_iter()
        .filter(|identity| identity.public_key().key_data() == public.key_data())
        .partition(|identity| matches!(identity, AgentIdentity::Certificate { .. }));
    certs.append(&mut plain);
    if certs.is_empty() {
        bail!(
            "{}",
            trf!("El agente SSH no tiene cargada esta clave. {how}", how)
        );
    }
    let mut notes = vec![];
    match offer_agent_identities(handle, asker, &mut agent, certs, &mut notes).await? {
        Some(outcome) => Ok(outcome),
        None if notes.is_empty() => {
            bail!(
                "{}",
                trf!(
                    "El servidor rechazó la clave {path} (llave de seguridad)",
                    path = path.display()
                )
            )
        }
        None => bail!(
            "{}",
            trf!(
                "No se pudo entrar con la clave {path}: {notes}",
                path = path.display(),
                notes = notes.join("; ")
            )
        ),
    }
}

/// Abre una conexión y una shell interactiva en segundo plano.
pub fn spawn_shell(
    rt: &tokio::runtime::Handle,
    endpoint: Endpoint,
    prompter: Prompter,
    cols: u16,
    rows: u16,
) -> TermBackend {
    spawn(rt, None, endpoint, prompter, cols, rows)
}

/// Abre otra consola por una conexión que ya está abierta (véase
/// [`crate::console`]). `endpoint` es para conectar de nuevo si el servidor
/// no la admite ahí.
pub fn spawn_console(
    rt: &tokio::runtime::Handle,
    guest: Guest,
    endpoint: Endpoint,
    prompter: Prompter,
    cols: u16,
    rows: u16,
) -> TermBackend {
    spawn(rt, Some(guest), endpoint, prompter, cols, rows)
}

fn spawn(
    rt: &tokio::runtime::Handle,
    guest: Option<Guest>,
    endpoint: Endpoint,
    prompter: Prompter,
    cols: u16,
    rows: u16,
) -> TermBackend {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, ev_rx) = std::sync::mpsc::channel();
    let waker = prompter.waker.clone();
    rt.spawn(async move {
        let emit: Emit = Arc::new(move |ev: TermEvent| {
            let _ = ev_tx.send(ev);
            waker();
        });
        let result = run_shell(
            &endpoint,
            guest,
            &prompter,
            cmd_rx,
            cols,
            rows,
            emit.clone(),
        )
        .await;
        emit(TermEvent::Closed(result.err().map(|e| format!("{e:#}"))));
    });
    TermBackend {
        cmd: cmd_tx,
        events: ev_rx,
    }
}

type Emit = Arc<dyn Fn(TermEvent) + Send + Sync>;

/// Conecta (`work`) mientras el terminal siga abierto. Si se cierra antes, lo
/// deja a medias y devuelve `None`: con él se va también la pregunta que
/// estuviera haciendo, que ya no espera nadie. En `size` queda el tamaño que
/// tenga el terminal al acabar.
pub(crate) async fn while_open<T>(
    cmd_rx: &mut mpsc::UnboundedReceiver<TermCmd>,
    size: &mut (u16, u16),
    work: impl Future<Output = T>,
) -> Option<T> {
    tokio::pin!(work);
    loop {
        tokio::select! {
            out = &mut work => return Some(out),
            cmd = cmd_rx.recv() => match cmd {
                Some(TermCmd::Resize { cols, rows }) => *size = (cols, rows),
                Some(TermCmd::Input(_)) => {}
                Some(TermCmd::Close) | None => return None,
            },
        }
    }
}

/// Pide en el canal que las aplicaciones gráficas lleguen a `forward`.
/// Devuelve si el servidor lo acepta.
async fn ask_x11(channel: &mut russh::Channel<client::Msg>, forward: &X11Forward) -> Result<bool> {
    channel
        .request_x11(
            true,
            false,
            crate::x11::COOKIE_PROTOCOL,
            forward.fake_cookie_hex(),
            forward.screen(),
        )
        .await?;
    Ok(accepted(channel).await)
}

/// Pide el reenvío X11 en el canal y espera la respuesta del servidor.
async fn request_x11(
    channel: &mut russh::Channel<client::Msg>,
    handle: &SshHandle,
    emit: &Emit,
) -> Result<()> {
    // El servidor da a cada consola su propia pantalla, pero todas llegan
    // aquí por la misma conexión sin decir de cuál son: van al mismo sitio y
    // con la misma cookie. Una nueva dejaría sin entrar a las aplicaciones
    // de las consolas de antes.
    let shared = handle.shared.x11.lock().unwrap().clone();
    if let Some(forward) = shared {
        ask_x11(channel, &forward).await?;
        return Ok(());
    }
    let forward = match X11Forward::prepare() {
        Ok(f) => f,
        Err(e) => {
            emit(TermEvent::Status(trf!(
                "Reenvío X11 no disponible: {error}",
                error = format!("{e:#}")
            )));
            return Ok(());
        }
    };
    if ask_x11(channel, &forward).await? {
        let message = if forward.is_embedded() {
            tr(
                "Reenvío X11 activo: las aplicaciones gráficas se abrirán en la pestaña \
                 «Servidor X»",
            )
        } else {
            tr("Reenvío X11 activo (servidor X del sistema)")
        };
        *handle.shared.x11.lock().unwrap() = Some(Arc::new(forward));
        emit(TermEvent::Status(message.into()));
    } else {
        emit(TermEvent::Status(
            tr("El servidor rechazó el reenvío X11 (¿X11Forwarding yes y xauth instalado?)").into(),
        ));
    }
    Ok(())
}

/// Pide en el canal lo que lleva una consola además de la shell: el agente y
/// las aplicaciones gráficas.
async fn request_forwards(
    channel: &mut russh::Channel<client::Msg>,
    handle: &SshHandle,
    session: &Session,
    emit: &Emit,
) -> Result<()> {
    let _turn = handle.shared.forwarding.lock().await;
    if session.agent_forwarding {
        request_agent(channel, handle, emit).await?;
    }
    if session.x11_forwarding {
        request_x11(channel, handle, emit).await?;
    }
    Ok(())
}

/// Pide el terminal del canal. Con el tamaño en píxeles, para los programas
/// que muestran imágenes (chafa, tmux…).
async fn request_terminal(
    channel: &russh::Channel<client::Msg>,
    (cols, rows): (u16, u16),
) -> Result<()> {
    let (width, height) = crate::terminal::pixel_size(cols, rows);
    channel
        .request_pty(
            true,
            "xterm-256color",
            cols as u32,
            rows as u32,
            width,
            height,
            &[],
        )
        .await?;
    Ok(())
}

async fn run_shell(
    endpoint: &Endpoint,
    guest: Option<Guest>,
    prompter: &Prompter,
    mut cmd_rx: mpsc::UnboundedReceiver<TermCmd>,
    cols: u16,
    rows: u16,
    emit: Emit,
) -> Result<()> {
    let session = &endpoint.session;
    let status = {
        let emit = emit.clone();
        move |s: String| emit(TermEvent::Status(s))
    };
    // Otra consola: por la conexión que ya hay, si el servidor la admite.
    let (link, place, chosen) = match guest {
        Some(guest) => (Some(guest.link), guest.place, guest.chosen),
        None => (None, None, false),
    };
    let mut size = (cols, rows);
    let mut joined = None;
    if let Some(link) = link {
        match console::join(link).await {
            Ok(opened) => joined = Some(opened),
            Err(reason) => status(tr(reason).into()),
        }
    }
    let (handle, opened) = match joined {
        Some((handle, channel)) => (handle, Some(channel)),
        None => {
            let connecting = connect_endpoint(endpoint, prompter, &status);
            let Some(connected) = while_open(&mut cmd_rx, &mut size, connecting).await else {
                return Ok(());
            };
            let connected = connected?;
            if !connected.to_save.is_empty() {
                emit(TermEvent::SaveSecrets(connected.to_save));
            }
            (connected.handle, None)
        }
    };

    // Túneles: son de la conexión, y viven mientras dure esta shell u otra
    // de las que van por ella.
    let tunnel_set = {
        let emit = emit.clone();
        let report: tunnels::Report =
            Arc::new(move |index, status| emit(TermEvent::Tunnel { index, status }));
        let carried = &handle.shared.tunnels;
        carried.keep(&handle, &session.tunnels, report).await
    };
    if let Some(running) = tunnel_set.running.clone().filter(|r| !r.is_empty()) {
        emit(TermEvent::Tunnels(running));
    }

    // tmux: antes de la shell, si se entra en una sesión de tmux y en cuál
    // (puede que preguntando al usuario).
    let Some(plan) = crate::tmux::prepare(&handle, session, &mut cmd_rx, &mut size, &*emit).await
    else {
        return Ok(());
    };
    let mut channel = match opened {
        Some(channel) => channel,
        None => handle.channel_open_session().await?,
    };
    request_forwards(&mut channel, &handle, session, &emit).await?;
    // El tamaño puede haber cambiado mientras se conectaba.
    while let Ok(cmd) = cmd_rx.try_recv() {
        match cmd {
            TermCmd::Resize { cols, rows } => size = (cols, rows),
            TermCmd::Close => {
                // (La conexión puede seguir, con otras consolas.)
                let _ = channel.close().await;
                return Ok(());
            }
            TermCmd::Input(_) => {}
        }
    }
    request_terminal(&channel, size).await?;
    // Lo que la shell ya ha escrito cuando se da por abierta.
    let mut greeting = vec![];
    match (plan.command(size.0, size.1), &place) {
        (Some(command), _) => channel.exec(true, command).await?,
        (None, None) => channel.request_shell(true).await?,
        // En una carpeta. Si no se puede, la shell de siempre.
        (None, Some(place)) => {
            let started = console::start(&mut channel, place, &mut cmd_rx, &mut size).await?;
            let entered = match started {
                Some(Started::Shell { output, entered }) => {
                    greeting = output;
                    entered
                }
                Some(Started::Closed) => {
                    let _ = channel.close().await;
                    return Ok(());
                }
                Some(Started::Useless) if handle.is_closed() => {
                    bail!("{}", tr("Se perdió la conexión con el servidor"))
                }
                Some(Started::Useless) => {
                    channel = handle.channel_open_session().await?;
                    request_forwards(&mut channel, &handle, session, &emit).await?;
                    request_terminal(&channel, size).await?;
                    channel.request_shell(true).await?;
                    Some(false)
                }
                None => {
                    channel.request_shell(true).await?;
                    Some(false)
                }
            };
            if chosen && entered == Some(false) {
                status(
                    tr(
                        "No se ha podido entrar en esa carpeta: la consola empieza en la de \
                         inicio.",
                    )
                    .into(),
                );
            }
        }
    }
    emit(TermEvent::Connected(Some(handle.clone())));
    if !greeting.is_empty() {
        emit(TermEvent::Data(greeting));
    }

    let mut exit_status = None;
    // La pestaña se cerró desde aquí (no es una caída de la conexión).
    let mut closed_by_user = false;
    // Lo último que ha llegado, para explicar un cierre por inactividad de
    // la propia shell del servidor.
    let mut tail = crate::keepalive::OutputTail::default();
    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                Some(TermCmd::Input(data)) => channel.data(&data[..]).await?,
                Some(TermCmd::Resize { cols, rows }) => {
                    let (width, height) = crate::terminal::pixel_size(cols, rows);
                    channel.window_change(cols as u32, rows as u32, width, height).await?
                }
                Some(TermCmd::Close) | None => {
                    closed_by_user = true;
                    break;
                }
            },
            msg = channel.wait() => match msg {
                Some(ChannelMsg::Data { data }) => {
                    tail.push(&data);
                    emit(TermEvent::Data(data.to_vec()))
                }
                Some(ChannelMsg::ExtendedData { data, .. }) => {
                    tail.push(&data);
                    emit(TermEvent::Data(data.to_vec()))
                }
                Some(ChannelMsg::ExitStatus { exit_status: code }) => exit_status = Some(code),
                // La shell murió por una señal: también es un final ordenado.
                Some(ChannelMsg::ExitSignal { .. }) => exit_status = Some(128),
                Some(ChannelMsg::Close) | None => break,
                Some(_) => {}
            },
        }
    }
    let _ = channel.close().await;
    // Los túneles dejan de aceptar conexiones y sueltan su referencia.
    drop(tunnel_set);
    tokio::task::yield_now().await;
    release(handle).await;
    // La shell del servidor se ha ido sola por llevar un rato sin teclear
    // nada (TMOUT de bash, autologout…): el keepalive no lo evita.
    if !closed_by_user && tail.idle_logout() {
        emit(TermEvent::Status(
            tr(
                "La shell del servidor ha cerrado la sesión por llevar un rato sin teclear \
                nada (TMOUT o autologout del servidor). El keepalive mantiene viva la conexión, \
                pero no puede evitar esto; con tmux la sesión sigue en el servidor y se vuelve \
                a ella al reconectar",
            )
            .into(),
        ));
    }
    match exit_status {
        // Sin código de salida y sin haberlo cerrado nosotros, el canal se
        // ha cortado: la conexión se ha caído (red, reinicio del servidor…).
        None if !closed_by_user => bail!("{}", tr("Se perdió la conexión con el servidor")),
        Some(0) | None => Ok(()),
        Some(code) => {
            emit(TermEvent::Status(trf!(
                "La shell terminó con código {code}",
                code
            )));
            Ok(())
        }
    }
}

/// ¿Merece reintentar sola una conexión que ha acabado con este error? Un
/// corte de red, sí. Un fallo de autenticación o de confianza en el servidor,
/// no: repetirlo no lo arregla y varios intentos fallidos seguidos pueden
/// bloquear la cuenta. Tampoco si no hay algoritmos en común.
///
/// Se decide por palabras del mensaje, que es lo único que le llega a quien
/// pregunta (la reconexión de los terminales, el gestor de túneles, el panel
/// de estado). El mensaje está en el idioma en que se creó, que puede no ser
/// el de ahora, así que se buscan siempre las palabras de todos los idiomas:
/// el resultado no depende del idioma en uso. Una prueba, junto a la tabla
/// de traducciones (`i18n/en/backend.rs`), vigila que cada mensaje se
/// clasifique igual en todos.
///
/// Los nombres de los equipos no cuentan: uno llamado `keycloak-01` o
/// `agente-3` se tiene que reconectar como los demás.
pub fn worth_retrying(error: &str) -> bool {
    // Palabras enteras, o su plural. Con un guion detrás, el principio de una:
    // «rechazó», «rechazada», «rejected»…
    const PERMANENT: [&str; 17] = [
        // En español…
        "autenticación",
        "cancelad-",
        "contraseña",
        "clave",
        "agente",
        "certificado",
        "known_hosts",
        "rechaz-",
        "algoritmo",
        // …y en inglés.
        "authentication",
        "cancelled",
        "password",
        "key",
        "agent",
        "certificate",
        "reject-",
        "algorithm",
    ];
    let error = without_jump_names(&error.to_lowercase());
    !PERMANENT.iter().any(|word| says(&error, word))
}

/// El mensaje sin los nombres que el usuario ha dado a los saltos, que pueden
/// decir cualquier cosa: «en el salto Servidor de claves: …».
fn without_jump_names(error: &str) -> String {
    let mut text = error.to_string();
    for before in ["en el salto ", "at the jump host "] {
        let mut parts = text.split(before);
        let mut rest = parts.next().unwrap_or_default().to_string();
        for part in parts {
            rest += part.split_once(": ").map_or("", |(_, cause)| cause);
        }
        text = rest;
    }
    text
}

/// ¿Dice `text` esta palabra (véase `PERMANENT`) por su cuenta, y no como
/// parte del nombre de un equipo (`keycloak-01`, `agente:22`, `key.example`)?
fn says(text: &str, word: &str) -> bool {
    let stem = word.trim_end_matches('-');
    let letter = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(stem).any(|(at, _)| {
        let (before, after) = (&text[..at], &text[at + stem.len()..]);
        let end = after.find(|c| !letter(c)).unwrap_or(after.len());
        let (ending, next) = after.split_at(end);
        let whole = if stem == word {
            matches!(ending, "" | "s")
        } else {
            ending.chars().count() <= 4
        };
        let mut next = next.chars();
        let in_name = match (next.next(), next.next()) {
            (Some('-' | '@' | '\\'), _) => true,
            (Some('.'), Some(c)) => letter(c),
            (Some(':'), Some(c)) => c.is_ascii_digit(),
            _ => false,
        };
        let joined = |c: char| letter(c) || matches!(c, '-' | '.' | '@' | '\\');
        whole && !in_name && !before.ends_with(joined)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_network_failures_are_worth_retrying() {
        // Cortes de red, en cualquier idioma (y los del sistema, en inglés).
        for error in [
            "Connection reset by peer",
            "Tiempo de espera agotado conectando a 10.0.0.5:22",
            "Timed out connecting to 10.0.0.5:22",
            "El último salto no pudo abrir la conexión con x:22: refused",
            "The last jump host could not open the connection to x:22: refused",
            "Se perdió la conexión con el servidor",
            "The connection to the server was lost",
            "No se pudo conectar a x:22: Connection refused (os error 111)",
            "El servidor acepta la conexión, pero no contesta al saludo SSH (se ha esperado \
             30 s). Puede estar saturado, o no haber un servidor SSH en ese puerto",
            "The server accepts the connection but does not answer the SSH greeting (waited \
             30 s). It may be overloaded, or there may be no SSH server on that port",
            // Lo que se llame el equipo, o su salto, no cuenta.
            "No se pudo conectar a keycloak-01:22: Connection refused (os error 111)",
            "Timed out connecting to monkey.example.org:22",
            "Tiempo de espera agotado conectando a agente-3.example.org:2222",
            "No se pudo conectar a agente:22: No route to host (os error 113)",
            "Could not connect to key:22: Connection refused (os error 111)",
            "El último salto no pudo abrir la conexión con web.clave.example:22: refused",
            "en el salto Servidor de claves: No se pudo conectar a 10.0.0.1:22: refused",
            "at the jump host Key vault: Timed out connecting to 10.0.0.1:22",
        ] {
            assert!(worth_retrying(error), "{error}");
        }
        // Autenticación o confianza: insistir puede bloquear la cuenta.
        for error in [
            "Autenticación fallida: contraseña incorrecta",
            "Authentication failed: wrong password",
            "Autenticación cancelada",
            "Authentication cancelled",
            "El servidor rechazó la clave /home/u/.ssh/id",
            "The server rejected the key /home/u/.ssh/id",
            "Clave de host rechazada por el usuario",
            "Host key rejected by the user",
            "Ninguna clave del agente fue aceptada por el servidor",
            "The server accepted none of the agent's keys",
            "error leyendo known_hosts: permiso denegado",
            "The server presented no TLS certificate",
            // También en palabras que las llevan dentro o pegadas a un signo.
            "en el salto Agentes: Autenticación fallida: contraseña incorrecta",
            "at the jump host web: Authentication failed: the server rejected the password",
            "Las claves del servidor no valen.",
            "The server rejects the algorithms (ssh-rsa)",
            "¿La contraseña?",
        ] {
            assert!(!worth_retrying(error), "{error}");
        }
    }

    /// A quién se saluda en las pruebas. (El nombre no se busca: el flujo ya
    /// está abierto.)
    fn quiet_host() -> Session {
        Session {
            host: "callado.invalid".into(),
            ..Default::default()
        }
    }

    /// Un `Prompter` y lo que pregunta.
    fn prompter() -> (Prompter, std::sync::mpsc::Receiver<PromptRequest>) {
        let (tx, rx) = std::sync::mpsc::channel();
        (Prompter::new(tx, Arc::new(|| {})), rx)
    }

    /// Espera a que el otro lado cierre, y devuelve lo que ha mandado.
    async fn until_closed(peer: &mut tokio::io::DuplexStream) -> Vec<u8> {
        use tokio::io::AsyncReadExt;
        let mut received = vec![];
        let read = peer.read_to_end(&mut received);
        let read = tokio::time::timeout(Duration::from_secs(20), read).await;
        read.expect("la conexión sigue abierta").unwrap();
        received
    }

    /// Un servidor que se calla, antes o después de presentarse, no deja la
    /// conexión esperando para siempre: se dice, se cierra y se podrá volver a
    /// intentar.
    #[tokio::test]
    async fn a_silent_server_is_not_waited_for_ever() {
        use tokio::io::AsyncWriteExt;
        for says in [&b""[..], b"SSH-2.0-Callado\r\n"] {
            let (ours, mut peer) = tokio::io::duplex(16 * 1024);
            peer.write_all(says).await.unwrap();
            let (prompter, _asked) = prompter();
            let limit = Duration::from_millis(300);
            let host = quiet_host();
            let greeting = handshake_within(limit, &host, ours, &prompter, None);
            let error = greeting.await.err().expect("no ha contestado");
            let error = format!("{error:#}");
            assert!(error.contains("no contesta al saludo SSH"), "{error}");
            assert!(worth_retrying(&error), "{error}");
            assert!(until_closed(&mut peer).await.starts_with(b"SSH-2.0-"));
        }
    }

    /// Tampoco si ya no la espera nadie (se ha cerrado la pestaña).
    #[tokio::test]
    async fn an_abandoned_greeting_is_closed() {
        use tokio::io::AsyncWriteExt;
        let (ours, mut peer) = tokio::io::duplex(16 * 1024);
        peer.write_all(b"SSH-2.0-Callado\r\n").await.unwrap();
        let (prompter, _asked) = prompter();
        let host = quiet_host();
        let greeting = handshake_within(Duration::from_secs(1), &host, ours, &prompter, None);
        let abandoned = tokio::time::timeout(Duration::from_millis(200), greeting).await;
        assert!(abandoned.is_err());
        until_closed(&mut peer).await;
    }

    /// Lo que tarda el usuario en mirar la huella no gasta el plazo del
    /// servidor.
    #[tokio::test]
    async fn the_time_the_user_takes_does_not_count() {
        struct Server;
        impl russh::server::Handler for Server {
            type Error = russh::Error;
        }
        let (ours, theirs) = tokio::io::duplex(16 * 1024);
        let algorithm = russh::keys::Algorithm::Ed25519;
        let key = russh::keys::PrivateKey::random(&mut rand::rng(), algorithm).unwrap();
        let config = russh::server::Config {
            keys: vec![key],
            ..Default::default()
        };
        tokio::spawn(russh::server::run_stream(Arc::new(config), theirs, Server));

        let (prompter, asked) = prompter();
        let limit = Duration::from_secs(2);
        let answered = std::thread::spawn(move || {
            let asked = asked.recv_timeout(Duration::from_secs(30)).unwrap();
            let PromptRequest::HostKey { reply, .. } = asked else {
                panic!("no era la huella");
            };
            std::thread::sleep(limit + Duration::from_secs(1));
            // (Que no: si no, se guardaría.)
            reply.send(false)
        });
        let error = handshake_within(limit, &quiet_host(), ours, &prompter, None).await;
        let error = format!("{:#}", error.err().expect("se ha dicho que no"));
        assert!(error.contains("Clave de host rechazada"), "{error}");
        answered.join().unwrap().unwrap();
    }

    /// En una conexión temporal no hay nada guardado, salvo que use una
    /// credencial del baúl.
    #[test]
    fn a_rejected_password_is_called_what_it_is() {
        let mut session = Session::default();
        assert_eq!(
            rejected(&session, false),
            "La contraseña guardada fue rechazada"
        );
        assert!(rejected(&session, true).contains("guardada o el código"));
        let secrets = |password: &str| {
            let mut secrets = crate::temporary::Secrets::default();
            secrets.password = password.into();
            secrets.passphrase = "otra".into();
            secrets.held()
        };
        session.temporary = true;
        session.secrets = secrets("mala");
        assert_eq!(
            rejected(&session, false),
            "La contraseña que escribiste fue rechazada"
        );
        assert!(rejected(&session, true).contains("escribiste o el código"));
        session.secrets = secrets("");
        assert!(rejected(&session, false).contains("guardada"));
    }

    #[test]
    fn verification_code_prompts_are_recognised() {
        for prompt in [
            "Verification code: ",
            "Código de verificación: ",
            "Codigo de verificacion:",
            "One-time password (OATH) for `ana': ",
            "Enter your OTP:",
            "TOTP: ",
            "Código: ",
            "Authenticator code",
            "2FA token:",
            "Duo two-factor login for ana\nPasscode or option (1-3): ",
            "Segundo factor:",
        ] {
            assert!(asks_for_code(prompt), "{prompt:?}");
        }
        for prompt in [
            "Password: ",
            "Contraseña: ",
            "ana@servidor's password: ",
            "(current) UNIX password: ",
            "Passphrase for key: ",
            "Password code word: ",
            "Laptop serial number: ",
            "Choose an option: ",
            "",
        ] {
            assert!(!asks_for_code(prompt), "{prompt:?}");
        }
    }

    #[tokio::test]
    async fn totp_codes_are_never_sent_twice() {
        // Periodo de un segundo: el segundo código llega enseguida.
        let totp = Totp::new(
            b"no-repetir-codigos".to_vec(),
            crate::totp::TotpAlgorithm::Sha1,
            6,
            1,
        )
        .unwrap();
        let notes = Mutex::new(Vec::<String>::new());
        let status = |s: String| notes.lock().unwrap().push(s);
        let first_step = totp.step_at(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        );
        let first = fresh_code(&totp, &status).await.unwrap();
        assert!(notes.lock().unwrap().is_empty());
        let second = fresh_code(&totp, &status).await.unwrap();
        let third = fresh_code(&totp, &status).await.unwrap();
        // Cada uno es de un periodo posterior al anterior.
        assert_eq!(first, totp.code_for_step(first_step));
        assert_eq!(second, totp.code_for_step(first_step + 1));
        assert_eq!(third, totp.code_for_step(first_step + 2));
        let last = TOTP_SENT.lock().unwrap()[&totp.fingerprint()];
        assert!(last >= first_step + 2, "{last} frente a {first_step}");
        assert!(
            notes
                .lock()
                .unwrap()
                .iter()
                .any(|n| n.contains("esperando"))
        );

        // Con un periodo largo no se espera: se pregunta al usuario.
        let slow = Totp::new(
            b"periodo-largo".to_vec(),
            crate::totp::TotpAlgorithm::Sha1,
            6,
            3600,
        )
        .unwrap();
        assert!(fresh_code(&slow, &status).await.is_some());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        if slow.seconds_left_at(now) > 60 {
            assert!(fresh_code(&slow, &status).await.is_none());
        }
    }
}
