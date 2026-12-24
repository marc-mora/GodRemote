//! Pasos de red del diagnóstico: DNS, TCP, proxy de salida, saltos y SSH
//! (saludo, algoritmos, clave del servidor, métodos, autenticación y canal).

use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use anyhow::anyhow;
use russh::client::{self, AuthResult};
use russh::{ChannelMsg, Disconnect};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

use super::{Done, Kind, Plan, Recorder, Status, describe, duration_text, lock, probes, v};
use crate::i18n::tr;
use crate::known_hosts;
use crate::model::{AuthMethod, Protocol, Session};
use crate::old_algorithms;
use crate::proxy::ProxyConfig;
use crate::ssh::{ClientHandler, Credentials, NetStream, Prompter};
use crate::trf;

const DNS_TIMEOUT: Duration = Duration::from_secs(10);
const TCP_TIMEOUT: Duration = Duration::from_secs(10);
/// Direcciones de un nombre que se prueban como mucho, por orden.
const MAX_ADDRESSES: usize = 6;
const PROXY_TIMEOUT: Duration = Duration::from_secs(15);
const CHANNEL_TIMEOUT: Duration = Duration::from_secs(15);
/// Lo que se espera a que el servidor SSH se presente…
const BANNER_TIMEOUT: Duration = Duration::from_secs(15);
/// …y a que termine el intercambio de claves.
const KEX_TIMEOUT: Duration = Duration::from_secs(30);
/// Mientras se le pregunta al usuario (clave nueva, contraseña…).
const ASK_TIMEOUT: Duration = Duration::from_secs(600);
/// Lo que se guarda de lo primero que envía el servidor SSH.
const TAP_LIMIT: usize = 4096;

pub(super) type Handle = client::Handle<ClientHandler>;

/// Lo que el saludo SSH deja ver al diagnóstico (lo anota
/// [`crate::ssh::ClientHandler`] cuando lleva uno).
pub struct Probe {
    /// Clave desconocida: aceptarla solo para esta conexión, sin preguntar
    /// ni guardarla (cuando no se va a enviar ninguna credencial).
    accept_unknown_once: bool,
    seen: Mutex<Seen>,
}

#[derive(Default, Clone)]
struct Seen {
    key: Option<KeySeen>,
    algorithms: Option<Algorithms>,
    /// Cuándo se le empezó a preguntar al usuario por la clave y cuándo
    /// siguió el saludo: ese rato no cuenta en lo que tarda el servidor.
    asked_at: Option<Instant>,
    answered_at: Option<Instant>,
}

#[derive(Clone)]
struct KeySeen {
    algorithm: String,
    fingerprint: String,
    verdict: Verdict,
}

#[derive(Clone, PartialEq)]
enum Verdict {
    Known,
    Unknown,
    /// Las huellas de las que hay guardadas.
    Changed(Vec<String>),
    Revoked,
    Unreadable(String),
}

#[derive(Clone)]
struct Algorithms {
    kex: String,
    host_key: String,
    cipher: String,
    mac_out: String,
    mac_in: String,
    compression: bool,
}

impl Probe {
    fn new(accept_unknown_once: bool) -> Self {
        Self {
            accept_unknown_once,
            seen: Mutex::new(Seen::default()),
        }
    }

    /// Anota la clave del servidor y lo que dice `known_hosts` de ella.
    /// Devuelve `true` si hay que aceptarla sin más (desconocida, y este
    /// diagnóstico no va a enviar credenciales).
    pub fn note_host_key(
        &self,
        key: &russh::keys::PublicKey,
        known: &std::io::Result<known_hosts::Status>,
    ) -> bool {
        let fingerprint = |key: &russh::keys::PublicKey| {
            key.fingerprint(russh::keys::HashAlg::Sha256).to_string()
        };
        let verdict = match known {
            Ok(known_hosts::Status::Known) => Verdict::Known,
            Ok(known_hosts::Status::Unknown) => Verdict::Unknown,
            Ok(known_hosts::Status::Changed(saved)) => {
                Verdict::Changed(saved.iter().map(fingerprint).collect())
            }
            Ok(known_hosts::Status::Revoked) => Verdict::Revoked,
            Err(e) => Verdict::Unreadable(e.to_string()),
        };
        let accept = verdict == Verdict::Unknown && self.accept_unknown_once;
        let mut seen = lock(&self.seen);
        if verdict == Verdict::Unknown && !accept {
            seen.asked_at = Some(Instant::now());
        }
        seen.key = Some(KeySeen {
            algorithm: key.algorithm().to_string(),
            fingerprint: fingerprint(key),
            verdict,
        });
        accept
    }

    /// Anota los algoritmos acordados con el servidor.
    pub fn note_algorithms(&self, names: &russh::Names) {
        let mut seen = lock(&self.seen);
        if seen.asked_at.is_some() && seen.answered_at.is_none() {
            seen.answered_at = Some(Instant::now());
        }
        seen.algorithms = Some(Algorithms {
            kex: names.kex.as_ref().to_string(),
            host_key: names.key.as_str().to_string(),
            cipher: names.cipher.as_ref().to_string(),
            mac_out: names.client_mac.as_ref().to_string(),
            mac_in: names.server_mac.as_ref().to_string(),
            compression: !matches!(
                names.client_compression,
                russh::compression::Compression::None
            ),
        });
    }

    fn seen(&self) -> Seen {
        lock(&self.seen).clone()
    }

    /// Se le está preguntando al usuario si confía en la clave.
    fn asking(&self) -> bool {
        !self.accept_unknown_once
            && lock(&self.seen)
                .key
                .as_ref()
                .is_some_and(|key| key.verdict == Verdict::Unknown)
    }
}

/// Flujo que guarda lo primero que llega (la presentación del servidor
/// SSH), porque russh no la enseña.
struct Tap<S> {
    inner: S,
    seen: Arc<Mutex<Vec<u8>>>,
}

impl<S: AsyncRead + Unpin> AsyncRead for Tap<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let poll = Pin::new(&mut this.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = &poll {
            let mut seen = lock(&this.seen);
            let room = TAP_LIMIT.saturating_sub(seen.len());
            let new = &buf.filled()[before..];
            seen.extend_from_slice(&new[..new.len().min(room)]);
        }
        poll
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Tap<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

/// Cómo se llegó al equipo, para abrir otra conexión igual sin repetir los
/// pasos (la negociación RDP necesita varias).
#[derive(Clone)]
pub(super) enum Way {
    Direct(SocketAddr),
    Proxy(Arc<ProxyConfig>),
    Hop,
}

/// Una conexión abierta con el equipo.
pub(super) struct Reached {
    pub stream: NetStream,
    pub way: Way,
    /// Dirección del equipo, si la conexión es directa.
    pub peer: Option<IpAddr>,
}

impl Way {
    /// Otra conexión con el mismo equipo, por el mismo camino.
    pub(super) async fn reopen(
        &self,
        session: &Session,
        hop: Option<&Handle>,
    ) -> anyhow::Result<NetStream> {
        self.open_port(session, session.port, hop).await
    }

    /// Otra conexión con el mismo equipo y por el mismo camino, a otro de
    /// sus puertos (el canal de datos de FTP): directa, a la misma dirección
    /// que la primera; por el proxy o un salto, a su nombre.
    pub(super) async fn open_port(
        &self,
        session: &Session,
        port: u16,
        hop: Option<&Handle>,
    ) -> anyhow::Result<NetStream> {
        let host = session.host.trim();
        let timed_out = || anyhow!("{}", tr("Tiempo de espera agotado"));
        match self {
            Way::Direct(address) => Ok(NetStream::Tcp(
                tokio::time::timeout(
                    TCP_TIMEOUT,
                    TcpStream::connect(SocketAddr::new(address.ip(), port)),
                )
                .await
                .map_err(|_| timed_out())??,
            )),
            Way::Proxy(config) => Ok(NetStream::Tcp(
                tokio::time::timeout(PROXY_TIMEOUT, crate::proxy::through(config, host, port))
                    .await
                    .map_err(|_| timed_out())??,
            )),
            Way::Hop => {
                let hop = hop.ok_or_else(timed_out)?;
                let channel = tokio::time::timeout(
                    CHANNEL_TIMEOUT,
                    hop.channel_open_direct_tcpip(host, port as u32, "127.0.0.1", 0),
                )
                .await
                .map_err(|_| timed_out())??;
                Ok(NetStream::Ssh(channel.into_stream()))
            }
        }
    }
}

/// Los saltos, uno tras otro, y el destino según su protocolo.
pub(super) async fn run(plan: &Plan, prompter: &Prompter, rec: &Recorder) {
    let session = &plan.session;
    let external_rdp = session.protocol == Protocol::Rdp && !plan.embedded_rdp;
    if external_rdp && !plan.hops.is_empty() {
        rec.note(
            tr("Saltos"),
            Done::new(Status::Fail).line(tr(
                "Los saltos solo funcionan con el cliente RDP integrado: ábrelo integrado o quita \
                 los saltos de la sesión",
            )),
        );
        return;
    }
    let mut chain: Vec<Handle> = vec![];
    let total = plan.hops.len();
    let mut through = true;
    for (index, (hop, creds)) in plan.hops.iter().enumerate() {
        rec.section(trf!(
            "Salto {n} de {total}: {name}",
            n = index + 1,
            total,
            name = describe(hop)
        ));
        let Some(reached) = reach(hop, chain.last(), hop.bypass_proxy, rec).await else {
            through = false;
            break;
        };
        match ssh_link(hop, creds.clone(), reached.stream, plan, prompter, rec).await {
            Some(link) if link.authenticated => chain.push(link.handle),
            Some(link) => {
                rec.note(
                    tr("Seguir hasta el destino"),
                    Done::new(Status::Skipped).line(tr(
                        "Para pasar por un salto hay que autenticarse en él: marca «Probar \
                         también la autenticación» y repite el diagnóstico.",
                    )),
                );
                disconnect(link.handle).await;
                through = false;
                break;
            }
            None => {
                through = false;
                break;
            }
        }
    }
    if through {
        rec.section(trf!("Destino: {name}", name = describe(session)));
        // El cliente RDP externo no pasa por el proxy de salida.
        let bypass = session.bypass_proxy || external_rdp;
        if let Some(reached) = reach(session, chain.last(), bypass, rec).await {
            match session.protocol {
                Protocol::Ssh | Protocol::Sftp => {
                    let link = ssh_link(
                        session,
                        plan.creds.clone(),
                        reached.stream,
                        plan,
                        prompter,
                        rec,
                    )
                    .await;
                    if let Some(link) = link {
                        let sftp = session.protocol == Protocol::Sftp;
                        if link.authenticated {
                            session_channel(&link.handle, sftp, rec).await;
                        } else {
                            rec.note(
                                channel_title(sftp),
                                Done::new(Status::Skipped)
                                    .line(tr("Sin autenticarse no se puede abrir un canal")),
                            );
                        }
                        disconnect(link.handle).await;
                    }
                }
                Protocol::Telnet => probes::telnet(reached.stream, rec).await,
                Protocol::Vnc => probes::vnc(reached.stream, rec).await,
                Protocol::Rdp => probes::rdp(reached, session, chain.last(), plan, rec).await,
                Protocol::Serial => {}
                Protocol::Ftp => {
                    probes::ftp(reached, session, chain.last(), plan, prompter, rec).await
                }
            }
        }
    }
    for handle in chain.into_iter().rev() {
        disconnect(handle).await;
    }
}

async fn disconnect(handle: Handle) {
    let _ = tokio::time::timeout(
        Duration::from_secs(3),
        handle.disconnect(Disconnect::ByApplication, "", "es"),
    )
    .await;
}

/// Abre la conexión con un equipo: desde el salto anterior, a través del
/// proxy o directamente (DNS y TCP).
async fn reach(
    session: &Session,
    hop: Option<&Handle>,
    bypass: bool,
    rec: &Recorder,
) -> Option<Reached> {
    let host = session.host.trim();
    let port = session.port;
    if let Some(hop) = hop {
        let open = rec.begin(tr("Conexión desde el salto anterior"));
        let opened = tokio::time::timeout(
            CHANNEL_TIMEOUT,
            hop.channel_open_direct_tcpip(host, port as u32, "127.0.0.1", 0),
        )
        .await;
        let hint = (
            tr("El salto anterior no ha podido abrir la conexión con este equipo."),
            tr(
                "Comprueba la dirección y el puerto tal como se ven desde el salto, y que el \
                 salto permite reenviar conexiones (AllowTcpForwarding en su sshd_config).",
            ),
        );
        return match opened {
            Ok(Ok(channel)) => {
                rec.end(
                    open,
                    Done::new(Status::Ok).line(trf!(
                        "El salto ha abierto la conexión con {host}:{port} (el nombre lo \
                         resuelve el salto)",
                        host = v(host),
                        port
                    )),
                );
                Some(Reached {
                    stream: NetStream::Ssh(channel.into_stream()),
                    way: Way::Hop,
                    peer: None,
                })
            }
            Ok(Err(e)) => {
                rec.end(
                    open,
                    Done::new(Status::Fail)
                        .line(trf!(
                            "El salto no pudo abrir la conexión con {host}:{port}: {e}",
                            host = v(host),
                            port,
                            e = v(e)
                        ))
                        .hint(hint.0, hint.1),
                );
                None
            }
            Err(_) => {
                rec.end(
                    open,
                    Done::new(Status::Fail)
                        .line(trf!(
                            "Tiempo de espera agotado saltando hacia {host}:{port}",
                            host = v(host),
                            port
                        ))
                        .hint(hint.0, hint.1),
                );
                None
            }
        };
    }
    if let Some(config) = crate::proxy::proxy_for(host, bypass) {
        return through_proxy(config, host, port, rec).await;
    }
    let addresses = resolve(host, port, "DNS", rec).await?;
    let (stream, address) = tcp(&addresses, "TCP", rec).await?;
    let _ = stream.set_nodelay(true);
    Some(Reached {
        stream: NetStream::Tcp(stream),
        way: Way::Direct(address),
        peer: Some(address.ip()),
    })
}

/// DNS: las direcciones de un nombre.
async fn resolve(host: &str, port: u16, title: &str, rec: &Recorder) -> Option<Vec<SocketAddr>> {
    let open = rec.begin(title);
    let literal = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = literal.parse::<IpAddr>() {
        rec.end(
            open,
            Done::new(Status::Ok).line(trf!(
                "{host} ya es una dirección IP: no hace falta el DNS",
                host = v(host)
            )),
        );
        return Some(vec![SocketAddr::new(ip, port)]);
    }
    let hint = (
        tr(
            "El nombre no se puede traducir a una dirección: está mal escrito, no existe en el \
             DNS que usa este equipo o este equipo no tiene red.",
        ),
        tr(
            "Comprueba el nombre o prueba con la dirección IP. Si es un nombre de la red de la \
             empresa, conecta la VPN o revisa el DNS (nslookup nombre).",
        ),
    );
    if host.is_empty() {
        rec.end(
            open,
            Done::new(Status::Fail).line(tr("El equipo no tiene dirección")),
        );
        return None;
    }
    match tokio::time::timeout(DNS_TIMEOUT, tokio::net::lookup_host((host, port))).await {
        Ok(Ok(found)) => {
            let mut addresses: Vec<SocketAddr> = vec![];
            for address in found {
                if !addresses.contains(&address) {
                    addresses.push(address);
                }
            }
            if addresses.is_empty() {
                rec.end(
                    open,
                    Done::new(Status::Fail)
                        .line(trf!(
                            "El DNS no ha dado ninguna dirección para {host}",
                            host = v(host)
                        ))
                        .hint(hint.0, hint.1),
                );
                return None;
            }
            let lines = addresses.iter().map(|address| match address.ip() {
                IpAddr::V4(ip) => trf!("IPv4: {ip}", ip = v(ip)),
                IpAddr::V6(ip) => trf!("IPv6: {ip}", ip = v(ip)),
            });
            rec.end(
                open,
                Done::new(Status::Ok)
                    .line(trf!("Direcciones de {host}:", host = v(host)))
                    .lines(lines),
            );
            Some(addresses)
        }
        Ok(Err(e)) => {
            rec.end(
                open,
                Done::new(Status::Fail)
                    .line(trf!(
                        "No se pudo resolver {host}: {e}",
                        host = v(host),
                        e = v(e)
                    ))
                    .hint(hint.0, hint.1),
            );
            None
        }
        Err(_) => {
            rec.end(
                open,
                Done::new(Status::Fail)
                    .line(trf!(
                        "El DNS no ha contestado en {secs} s",
                        secs = DNS_TIMEOUT.as_secs()
                    ))
                    .hint(hint.0, hint.1),
            );
            None
        }
    }
}

/// Por qué no se pudo abrir una conexión TCP.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum TcpFailure {
    /// El equipo contesta que ahí no escucha nadie.
    Refused,
    /// No hay camino hasta la dirección.
    Unreachable,
    /// Nadie contesta.
    Timeout,
    Other(String),
}

impl TcpFailure {
    pub(super) fn from_error(error: &std::io::Error) -> Self {
        use std::io::ErrorKind;
        match error.kind() {
            ErrorKind::ConnectionRefused => TcpFailure::Refused,
            ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable => TcpFailure::Unreachable,
            ErrorKind::TimedOut => TcpFailure::Timeout,
            _ => TcpFailure::Other(error.to_string()),
        }
    }

    pub(super) fn text(&self) -> String {
        match self {
            TcpFailure::Refused => {
                tr("rechazada: el equipo contesta, pero nadie escucha en ese puerto").into()
            }
            TcpFailure::Unreachable => {
                tr("sin respuesta: no hay camino hasta esa dirección (red o equipo inalcanzable)")
                    .into()
            }
            TcpFailure::Timeout => trf!(
                "tiempo agotado: nadie ha contestado en {secs} s",
                secs = TCP_TIMEOUT.as_secs()
            ),
            TcpFailure::Other(error) => v(error),
        }
    }

    /// Qué suele significar y qué probar.
    fn hint(&self) -> (&'static str, &'static str) {
        match self {
            TcpFailure::Refused => (
                tr(
                    "El equipo existe y contesta, pero nada escucha en ese puerto (o un \
                     cortafuegos rechaza la conexión).",
                ),
                tr(
                    "Comprueba el puerto, que el servicio está en marcha en el servidor y las \
                     reglas de su cortafuegos.",
                ),
            ),
            TcpFailure::Unreachable => (
                tr("No hay camino hasta esa dirección desde este equipo."),
                tr(
                    "Comprueba la red, la VPN o las rutas. Si el equipo está en otra red, quizá \
                     haga falta un salto.",
                ),
            ),
            TcpFailure::Timeout => (
                tr(
                    "Nadie contesta: el equipo está apagado, la dirección no es la suya o un \
                     cortafuegos descarta los paquetes sin avisar.",
                ),
                tr(
                    "Comprueba que el equipo está encendido y su dirección; revisa los \
                     cortafuegos (y los grupos de seguridad, si está en la nube); prueba desde \
                     otra red.",
                ),
            ),
            TcpFailure::Other(_) => (
                tr("El sistema no ha podido abrir la conexión."),
                tr("Lee el mensaje de error y comprueba la red de este equipo."),
            ),
        }
    }

    /// Cuál de varios fallos dice más (rechazada antes que inalcanzable…).
    fn rank(&self) -> u8 {
        match self {
            TcpFailure::Refused => 0,
            TcpFailure::Unreachable => 1,
            TcpFailure::Timeout => 2,
            TcpFailure::Other(_) => 3,
        }
    }
}

/// TCP: cada dirección, por orden, hasta que una conteste.
async fn tcp(
    addresses: &[SocketAddr],
    title: &str,
    rec: &Recorder,
) -> Option<(TcpStream, SocketAddr)> {
    let open = rec.begin(title);
    let mut failures: Vec<TcpFailure> = vec![];
    for address in addresses.iter().take(MAX_ADDRESSES) {
        let started = Instant::now();
        let failure = match tokio::time::timeout(TCP_TIMEOUT, TcpStream::connect(address)).await {
            Ok(Ok(stream)) => {
                rec.end(
                    open,
                    Done::new(Status::Ok).line(trf!(
                        "{address}: conectado en {time}",
                        address = v(address),
                        time = duration_text(started.elapsed())
                    )),
                );
                return Some((stream, *address));
            }
            Ok(Err(e)) => TcpFailure::from_error(&e),
            Err(_) => TcpFailure::Timeout,
        };
        rec.progress(
            open,
            trf!(
                "{address}: {what}",
                address = v(address),
                what = failure.text()
            ),
        );
        failures.push(failure);
    }
    let mut done = Done::new(Status::Fail);
    if addresses.len() > MAX_ADDRESSES {
        done = done.line(trf!(
            "No se prueban las otras {n} direcciones",
            n = addresses.len() - MAX_ADDRESSES
        ));
    }
    if let Some(worst) = failures.iter().min_by_key(|f| f.rank()) {
        let (meaning, advice) = worst.hint();
        done = done.hint(meaning, advice);
    }
    rec.end(open, done);
    None
}

/// A través del proxy de salida: DNS y TCP hasta el proxy, y que este abra
/// el camino hasta el equipo.
async fn through_proxy(
    config: Arc<ProxyConfig>,
    host: &str,
    port: u16,
    rec: &Recorder,
) -> Option<Reached> {
    let settings = &config.settings;
    let addresses = resolve(
        settings.host.trim(),
        settings.port,
        tr("DNS del proxy"),
        rec,
    )
    .await?;
    let (mut stream, _) = tcp(&addresses, tr("TCP con el proxy"), rec).await?;
    let open = rec.begin(trf!("Proxy {kind}", kind = settings.kind.label()));
    let hint = (
        tr("El proxy no ha abierto el camino hasta el equipo."),
        tr(
            "Revisa ⚙ Ajustes ➡ Proxy de salida (servidor, puerto, usuario y contraseña), \
             pregunta si el proxy deja conectar con ese puerto o añade el equipo a «Sin proxy \
             para».",
        ),
    );
    match tokio::time::timeout(
        PROXY_TIMEOUT,
        crate::proxy::negotiate(&mut stream, &config, host, port),
    )
    .await
    {
        Ok(Ok(())) => {
            rec.end(
                open,
                Done::new(Status::Ok).line(trf!(
                    "El proxy ha abierto el camino hasta {host}:{port} (el nombre lo resuelve \
                     el proxy)",
                    host = v(host),
                    port
                )),
            );
            let _ = stream.set_nodelay(true);
            Some(Reached {
                stream: NetStream::Tcp(stream),
                way: Way::Proxy(config.clone()),
                peer: None,
            })
        }
        Ok(Err(e)) => {
            rec.end(
                open,
                Done::new(Status::Fail)
                    .line(v(format!("{e:#}")))
                    .hint(hint.0, hint.1),
            );
            None
        }
        Err(_) => {
            rec.end(
                open,
                Done::new(Status::Fail)
                    .line(trf!(
                        "El proxy no ha contestado en {secs} s",
                        secs = PROXY_TIMEOUT.as_secs()
                    ))
                    .hint(hint.0, hint.1),
            );
            None
        }
    }
}

/// Una conexión SSH ya saludada (y quizá autenticada).
struct Link {
    handle: Handle,
    authenticated: bool,
}

/// Por qué no terminó el saludo SSH.
enum HandshakeError {
    Failed(anyhow::Error),
    /// El servidor no se ha presentado a tiempo.
    Silent(Duration),
    /// Se presentó, pero el intercambio de claves no terminó a tiempo.
    Slow(Duration),
}

/// La presentación del servidor SSH (y lo que envíe antes).
struct Banner {
    id: Option<String>,
    before: Vec<String>,
    /// Lo primero que llegó, si no era SSH.
    first: String,
}

/// Texto legible y acotado de unos bytes del servidor.
pub(super) fn printable(bytes: &[u8], max: usize) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

impl Banner {
    fn parse(bytes: &[u8]) -> Self {
        let mut before = vec![];
        let mut rest = bytes;
        while let Some(end) = rest.iter().position(|b| *b == b'\n') {
            let line = &rest[..end];
            rest = &rest[end + 1..];
            if line.starts_with(b"SSH-") {
                return Banner {
                    id: Some(printable(line, 255)),
                    before,
                    first: String::new(),
                };
            }
            let text = printable(line, 200);
            if before.len() < 10 && !text.is_empty() {
                before.push(text);
            }
        }
        Banner {
            id: None,
            before: vec![],
            first: printable(&bytes[..bytes.len().min(120)], 120),
        }
    }
}

fn has_id(bytes: &[u8]) -> bool {
    bytes.starts_with(b"SSH-") || bytes.windows(5).any(|w| w == b"\nSSH-")
}

/// El saludo SSH, vigilado: si el servidor no se presenta o no termina el
/// intercambio de claves a tiempo, se deja.
async fn watch_handshake(
    session: &Session,
    tap: Tap<NetStream>,
    prompter: &Prompter,
    probe: &Arc<Probe>,
) -> Result<Handle, HandshakeError> {
    let seen = tap.seen.clone();
    let started = Instant::now();
    let handshake = crate::ssh::handshake(session, tap, prompter, Some(probe.clone()));
    tokio::pin!(handshake);
    loop {
        tokio::select! {
            result = &mut handshake => {
                return result.map(|(handle, _)| handle).map_err(HandshakeError::Failed);
            }
            _ = tokio::time::sleep(Duration::from_millis(200)) => {
                let greeted = has_id(&lock(&seen));
                let limit = if probe.asking() {
                    ASK_TIMEOUT
                } else if greeted {
                    KEX_TIMEOUT
                } else {
                    BANNER_TIMEOUT
                };
                if started.elapsed() > limit {
                    return Err(if greeted {
                        HandshakeError::Slow(limit)
                    } else {
                        HandshakeError::Silent(limit)
                    });
                }
            }
        }
    }
}

/// Un tramo SSH: saludo, algoritmos, clave del servidor, métodos y, si se
/// pide, autenticación. `None` si no se puede seguir.
async fn ssh_link(
    session: &Session,
    creds: Credentials,
    stream: NetStream,
    plan: &Plan,
    prompter: &Prompter,
    rec: &Recorder,
) -> Option<Link> {
    // La contraseña, el usuario y el TOTP pueden salir de KeePass, como al
    // conectar. Solo hace falta si se va a autenticar.
    let mut creds = creds;
    let quiet = |_: String| {};
    let keepass = if plan.test_auth {
        crate::keepass::fill(session, &mut creds, prompter, &quiet).await
    } else {
        None
    };
    let (session, prompter) = match &keepass {
        Some(filled) => {
            rec.private(Kind::User, &filled.session.username);
            (&filled.session, &filled.prompter)
        }
        None => (session, prompter),
    };

    // --- Saludo -------------------------------------------------------------
    let probe = Arc::new(Probe::new(!plan.test_auth));
    let tap = Tap {
        inner: stream,
        seen: Arc::new(Mutex::new(vec![])),
    };
    let seen = tap.seen.clone();
    let open = rec.begin(tr("Saludo SSH"));
    let result = watch_handshake(session, tap, prompter, &probe).await;
    let banner = Banner::parse(&lock(&seen));
    let noted = probe.seen();
    // Lo que tarda el saludo, sin lo que tardó el usuario en contestar.
    let waited = noted
        .asked_at
        .map(|asked| noted.answered_at.unwrap_or_else(Instant::now) - asked)
        .unwrap_or_default();
    let elapsed = Some(open.started.elapsed().saturating_sub(waited));
    let error = match &result {
        Ok(_) => None,
        Err(HandshakeError::Failed(e)) => Some(format!("{e:#}")),
        Err(HandshakeError::Silent(limit)) => Some(trf!(
            "El servidor no ha enviado nada en {secs} s",
            secs = limit.as_secs()
        )),
        Err(HandshakeError::Slow(limit)) => Some(trf!(
            "El intercambio de claves no ha terminado en {secs} s",
            secs = limit.as_secs()
        )),
    };
    let certificate = error.as_deref().is_some_and(|e| {
        e.contains(tr(
            "El servidor presentó un certificado de host; no está soportado",
        ))
    });
    // ¿Falló al comprobar la clave (el saludo en sí fue bien)?
    let key_failed = error.is_some()
        && (certificate
            || noted.key.as_ref().is_some_and(|key| match key.verdict {
                Verdict::Changed(_) | Verdict::Revoked | Verdict::Unreadable(_) => true,
                Verdict::Unknown => !probe.accept_unknown_once,
                Verdict::Known => false,
            }));
    let mut done = Done::new(if error.is_none() || key_failed {
        Status::Ok
    } else {
        Status::Fail
    })
    .server(banner.before.clone());
    if let Some(id) = &banner.id {
        done = done.line(trf!("El servidor se presenta como «{id}»", id = v(id)));
    }
    if done.status == Status::Fail {
        let refused = match &result {
            Err(HandshakeError::Failed(e)) => old_algorithms::refused(e),
            _ => None,
        };
        if let Some(error) = error.as_ref().filter(|_| refused.is_none()) {
            done = done.line(v(error));
        }
        done = if let Some(refused) = refused {
            let (problem, remedy) = refused.explain();
            done.line(refused.offers()).hint(problem, remedy)
        } else if banner.id.is_some() {
            done.hint(
                tr(
                    "El servidor se ha presentado, pero el intercambio de claves no ha \
                     terminado: puede que no haya algoritmos en común o que el servidor haya \
                     cortado la conexión (MaxStartups, fail2ban, TCP Wrappers…).",
                ),
                tr(
                    "Mira el registro del servidor (journalctl -u ssh) y prueba con «ssh -vvv» \
                     desde este equipo.",
                ),
            )
        } else if !banner.first.is_empty() {
            done.line(tr("Lo que contesta no es un servidor SSH"))
                .server([banner.first.clone()])
                .hint(
                    tr("En ese puerto hay otro servicio, no un servidor SSH."),
                    tr("Comprueba el puerto del equipo (el de SSH suele ser el 22)."),
                )
        } else {
            done.hint(
                tr(
                    "La conexión se abre, pero el servidor no se presenta: quizá en ese puerto no \
                     hay un servidor SSH, o está saturado o la corta (fail2ban, TCP Wrappers…).",
                ),
                tr("Comprueba el puerto y mira el registro del servidor (journalctl -u ssh)."),
            )
        };
        rec.finish(open, done, elapsed);
        return None;
    }
    rec.finish(open, done, elapsed);

    // --- Algoritmos -----------------------------------------------------------
    match &noted.algorithms {
        Some(names) => {
            // Con un cifrado autenticado (AEAD) el MAC acordado no se usa.
            let aead = names.cipher.contains("poly1305") || names.cipher.contains("gcm");
            let mac = |name: &str| {
                if name == "none" || aead {
                    tr("incluido en el cifrado").to_string()
                } else {
                    old_algorithms::label(name)
                }
            };
            let kex = old_algorithms::label(&names.kex);
            let host_key = old_algorithms::label(&names.host_key);
            let cipher = old_algorithms::label(&names.cipher);
            let mut done = Done::new(Status::Info)
                .line(trf!("Intercambio de claves: {name}", name = kex))
                .line(trf!("Clave de host: {name}", name = host_key))
                .line(trf!("Cifrado: {name}", name = cipher));
            done = if names.mac_out == names.mac_in {
                done.line(trf!("MAC: {name}", name = mac(&names.mac_out)))
            } else {
                done.line(trf!(
                    "MAC: {to_server} (de aquí al servidor), {from_server} (del servidor aquí)",
                    to_server = mac(&names.mac_out),
                    from_server = mac(&names.mac_in)
                ))
            };
            done = done.line(if names.compression {
                tr("Compresión: zlib")
            } else {
                tr("Compresión: no")
            });
            rec.note(tr("Algoritmos acordados"), done);
        }
        None => rec.note(
            tr("Algoritmos acordados"),
            Done::new(Status::Skipped).line(tr(
                "No se conocen: el intercambio de claves no ha llegado a terminar",
            )),
        ),
    }

    // --- Clave del servidor ---------------------------------------------------
    let key_title = tr("Clave del servidor");
    let mut done = match &noted.key {
        Some(key) => Done::new(Status::Ok).line(trf!(
            "{algorithm}, huella {fingerprint}",
            algorithm = key.algorithm,
            fingerprint = key.fingerprint
        )),
        None => Done::new(Status::Fail),
    };
    match (&noted.key, &result) {
        (None, _) => {
            done = done.line(v(error.clone().unwrap_or_default())).hint(
                tr("El servidor presenta un certificado de host, que GodRemote no admite."),
                tr("Configura el servidor para que presente también su clave sin certificado."),
            );
        }
        (Some(key), result) => match &key.verdict {
            Verdict::Known => done = done.line(tr("Coincide con la guardada en known_hosts")),
            Verdict::Unknown if probe.accept_unknown_once => {
                done.status = Status::Warn;
                done = done
                    .line(tr(
                        "Nueva: no está en known_hosts. No se ha guardado: al conectar se te \
                         preguntará si confías en ella.",
                    ))
                    .hint(
                        tr(
                            "Es la primera vez que este equipo se conecta a ese servidor (o \
                             known_hosts no lo tiene).",
                        ),
                        tr(
                            "Compara la huella con la que te dé el administrador del servidor \
                             antes de aceptarla.",
                        ),
                    );
            }
            Verdict::Unknown if result.is_ok() => {
                done = done.line(tr("Nueva: la has aceptado y se ha guardado en known_hosts"));
            }
            Verdict::Unknown => {
                done.status = Status::Fail;
                done = done.line(v(error.clone().unwrap_or_default())).hint(
                    tr("Has rechazado la clave nueva del servidor."),
                    tr(
                        "Si no la esperabas, pregunta al administrador del servidor por su \
                             huella antes de aceptarla.",
                    ),
                );
            }
            Verdict::Changed(saved) => {
                done.status = Status::Fail;
                for fingerprint in saved {
                    done = done.line(trf!(
                        "La guardada en known_hosts es otra: {fingerprint}",
                        fingerprint
                    ));
                }
                done = done.hint(
                    tr(
                        "La clave del servidor no es la que se guardó: o el servidor se ha \
                         reinstalado o ha cambiado de clave, o alguien se hace pasar por él.",
                    ),
                    tr(
                        "Pregunta al administrador si la clave ha cambiado. Si es así, conéctate \
                         a ese equipo: se te enseñarán las dos huellas y podrás sustituir la \
                         guardada. Si no, no conectes.",
                    ),
                );
            }
            Verdict::Revoked => {
                done.status = Status::Fail;
                done = done
                    .line(tr("Está marcada como revocada (@revoked) en known_hosts"))
                    .hint(
                        tr(
                            "Alguien ha marcado esa clave como no válida: GodRemote no la acepta, \
                             y el ssh del sistema tampoco.",
                        ),
                        tr("Pregunta al administrador del servidor qué clave tiene que enseñar."),
                    );
            }
            Verdict::Unreadable(e) => {
                done.status = Status::Fail;
                done = done
                    .line(trf!("error leyendo known_hosts: {e}", e = v(e)))
                    .hint(
                        tr("No se ha podido leer el fichero known_hosts."),
                        tr("Comprueba sus permisos y que no esté dañado."),
                    );
            }
        },
    }
    let key_ok = done.status != Status::Fail;
    rec.note(key_title, done);
    let mut handle = match result {
        Ok(handle) if key_ok => handle,
        _ => return None,
    };

    // --- Métodos --------------------------------------------------------------
    let user = session.username.trim().to_string();
    let open = rec.begin(tr("Métodos de autenticación"));
    let mut authenticated = false;
    match tokio::time::timeout(CHANNEL_TIMEOUT, handle.authenticate_none(user.clone())).await {
        Ok(Ok(AuthResult::Success)) => {
            authenticated = true;
            rec.end(
                open,
                Done::new(Status::Warn)
                    .line(tr(
                        "El servidor deja entrar sin autenticarse (método «none»)",
                    ))
                    .hint(
                        tr("Cualquiera que llegue a ese puerto puede entrar como ese usuario."),
                        tr("Si no es a propósito, revisa la configuración del servidor."),
                    ),
            );
        }
        Ok(Ok(AuthResult::Failure {
            remaining_methods, ..
        })) => {
            let offered: Vec<&str> = remaining_methods.iter().map(<&str>::from).collect();
            let wanted: &[&str] = match session.auth {
                AuthMethod::Password => &["password", "keyboard-interactive"],
                AuthMethod::Key | AuthMethod::Agent => &["publickey"],
            };
            let fits = offered.iter().any(|method| wanted.contains(method));
            let mut done = Done::new(if fits { Status::Ok } else { Status::Warn })
                .line(if offered.is_empty() {
                    tr("El servidor no dice qué métodos admite").to_string()
                } else {
                    trf!(
                        "El servidor admite: {methods}",
                        methods = offered.join(", ")
                    )
                })
                .line(trf!(
                    "Configurado en el equipo: {method}",
                    method = session.auth.label()
                ));
            if !fits {
                done = done.hint(
                    tr("El servidor no ofrece el método configurado en el equipo."),
                    tr(
                        "Cambia la autenticación del equipo o actívala en el servidor \
                         (PasswordAuthentication, KbdInteractiveAuthentication o \
                         PubkeyAuthentication en sshd_config).",
                    ),
                );
            }
            rec.end(open, done);
        }
        Ok(Err(e)) => {
            rec.end(
                open,
                Done::new(Status::Fail).line(trf!(
                    "El servidor no ha contestado a la consulta: {e}",
                    e = v(e)
                )),
            );
            disconnect(handle).await;
            return None;
        }
        Err(_) => {
            rec.end(
                open,
                Done::new(Status::Fail).line(trf!(
                    "El servidor no ha contestado en {secs} s",
                    secs = CHANNEL_TIMEOUT.as_secs()
                )),
            );
            disconnect(handle).await;
            return None;
        }
    }

    // --- Autenticación --------------------------------------------------------
    if authenticated {
        rec.note(
            tr("Autenticación"),
            Done::new(Status::Ok).line(tr("No hace falta: el servidor no la pide")),
        );
        return Some(Link {
            handle,
            authenticated,
        });
    }
    if !plan.test_auth {
        rec.note(
            tr("Autenticación"),
            Done::new(Status::Skipped).line(tr(
                "No se ha probado: marca «Probar también la autenticación» para probarla",
            )),
        );
        return Some(Link {
            handle,
            authenticated,
        });
    }
    let open = rec.begin(tr("Autenticación"));
    // (El aviso ya dice si es de KeePass o de Bitwarden.)
    if let Some(problem) = keepass.as_ref().and_then(|f| f.problem.clone()) {
        rec.progress(open, v(problem));
    }
    let status = |text: String| rec.progress(open, v(text));
    // Un solo intento: cada rechazo cuenta como un fallo en el servidor.
    let attempt = tokio::time::timeout(
        ASK_TIMEOUT,
        crate::ssh::authenticate(&mut handle, session, creds, prompter, &status, 1),
    )
    .await;
    match attempt {
        Ok(Ok(to_save)) => {
            rec.save(to_save);
            rec.end(
                open,
                Done::new(Status::Ok).line(trf!(
                    "Aceptada: {method}, como «{user}»",
                    method = session.auth.label(),
                    user = v(&user)
                )),
            );
            Some(Link {
                handle,
                authenticated: true,
            })
        }
        Ok(Err(e)) => {
            let (meaning, advice) = auth_hint(session.auth);
            rec.end(
                open,
                Done::new(Status::Fail)
                    .line(v(format!("{e:#}")))
                    .hint(meaning, advice),
            );
            disconnect(handle).await;
            None
        }
        Err(_) => {
            rec.end(
                open,
                Done::new(Status::Fail).line(tr("Tiempo de espera agotado")),
            );
            disconnect(handle).await;
            None
        }
    }
}

fn auth_hint(method: AuthMethod) -> (&'static str, &'static str) {
    match method {
        AuthMethod::Password => (
            tr(
                "El servidor no ha aceptado el usuario o la contraseña (o el código del segundo \
                 factor).",
            ),
            tr(
                "Comprueba el usuario y la contraseña; si la guardada ya no vale, bórrala en el \
                 visor del baúl para que se pregunte. Varios intentos fallidos seguidos pueden \
                 bloquear la cuenta.",
            ),
        ),
        AuthMethod::Key => (
            tr("El servidor no ha aceptado la clave."),
            tr(
                "Comprueba que su parte pública está en ~/.ssh/authorized_keys del usuario en el \
                 servidor, con permisos correctos, y que es la clave que toca.",
            ),
        ),
        AuthMethod::Agent => (
            tr("Ninguna clave del agente ha valido."),
            tr(
                "Comprueba con «ssh-add -l» qué claves tiene el agente y que la pública de alguna \
                 está en ~/.ssh/authorized_keys del usuario en el servidor.",
            ),
        ),
    }
}

fn channel_title(sftp: bool) -> &'static str {
    if sftp {
        tr("Canal SFTP")
    } else {
        tr("Canal de sesión y orden de prueba")
    }
}

/// Abre un canal de sesión y ejecuta `true` (o pide el subsistema SFTP), y
/// lo cierra.
async fn session_channel(handle: &Handle, sftp: bool, rec: &Recorder) {
    let open = rec.begin(channel_title(sftp));
    let work = async {
        let mut channel = handle.channel_open_session().await?;
        if sftp {
            channel.request_subsystem(true, "sftp").await?;
        } else {
            channel.exec(true, "true").await?;
        }
        let mut accepted = None;
        let mut code = None;
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => {
                    accepted = Some(true);
                    if sftp {
                        break;
                    }
                }
                Some(ChannelMsg::Failure) => {
                    accepted = Some(false);
                    break;
                }
                Some(ChannelMsg::ExitStatus { exit_status }) => code = Some(exit_status),
                Some(ChannelMsg::Close) | None => break,
                Some(_) => {}
            }
        }
        let _ = channel.close().await;
        anyhow::Ok((accepted, code))
    };
    let hint = (
        tr(
            "Se ha entrado, pero el servidor no deja abrir una sesión o ejecutar órdenes \
             (ForceCommand, una shell que no vale, límite de sesiones…).",
        ),
        tr("Prueba a entrar con ssh y mira el registro del servidor."),
    );
    let done = match tokio::time::timeout(CHANNEL_TIMEOUT, work).await {
        Ok(Ok((Some(false), _))) if sftp => Done::new(Status::Fail)
            .line(tr("El servidor no ofrece SFTP"))
            .hint(
                tr("El servidor SSH no tiene activado el subsistema SFTP."),
                tr("Revisa la línea «Subsystem sftp» de su sshd_config."),
            ),
        Ok(Ok((Some(false), _))) => Done::new(Status::Fail)
            .line(tr("El servidor no ha aceptado ejecutar la orden"))
            .hint(hint.0, hint.1),
        Ok(Ok((_, _))) if sftp => {
            Done::new(Status::Ok).line(tr("El servidor ha abierto el subsistema SFTP"))
        }
        Ok(Ok((_, Some(0)))) => Done::new(Status::Ok).line(tr(
            "El servidor ha abierto un canal y ha ejecutado «true» (código 0)",
        )),
        Ok(Ok((_, Some(code)))) => Done::new(Status::Warn)
            .line(trf!("La orden «true» ha terminado con código {code}", code))
            .hint(hint.0, hint.1),
        Ok(Ok((_, None))) => Done::new(Status::Warn)
            .line(tr("El canal se ha cerrado sin código de salida"))
            .hint(hint.0, hint.1),
        Ok(Err(e)) => Done::new(Status::Fail)
            .line(v(format!("{e:#}")))
            .hint(hint.0, hint.1),
        Err(_) => Done::new(Status::Fail)
            .line(trf!(
                "El servidor no ha contestado en {secs} s",
                secs = CHANNEL_TIMEOUT.as_secs()
            ))
            .hint(hint.0, hint.1),
    };
    rec.end(open, done);
}
