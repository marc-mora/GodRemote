//! Una conexión de control FTP: saludo, TLS (explícito o implícito),
//! certificado, autenticación, órdenes y canales de datos en modo pasivo.

use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf};
use tokio_rustls::client::TlsStream;

use super::passive;
use super::reply::{self, Reply};
use super::tls::{self, TlsSetup};
use crate::i18n::tr;
use crate::model::FtpSecurity;
use crate::ssh::{NetStream, Prompter, Route};
use crate::trf;
use crate::trust::{self, TrustStatus};

/// Lo que se espera como mucho cada respuesta.
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);
/// La respuesta final de una transferencia puede tardar: el servidor quizá
/// esté terminando de escribir el fichero en su disco.
const FINAL_TIMEOUT: Duration = Duration::from_secs(120);
/// Un canal de datos sin moverse este tiempo se da por muerto.
const DATA_IDLE: Duration = Duration::from_secs(60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const TLS_TIMEOUT: Duration = Duration::from_secs(30);
/// Tras subir, lo que se espera a que el servidor cierre su lado.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);
/// Tamaño máximo de un listado de una carpeta.
pub const MAX_LISTING: usize = 32 * 1024 * 1024;

/// Respuesta del servidor que no es la esperada. Se guarda entera para
/// poder decidir por el código (orden no admitida, fichero que no existe…).
#[derive(Debug)]
pub struct ServerSaid(pub Reply);

impl std::fmt::Display for ServerSaid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0.quote())
    }
}

impl std::error::Error for ServerSaid {}

/// El código de la respuesta del servidor que causó el error, si fue eso.
pub fn reply_code(error: &anyhow::Error) -> Option<u16> {
    error.downcast_ref::<ServerSaid>().map(|said| said.0.code)
}

/// Lo que hace falta para abrir conexiones con un servidor.
pub(super) struct Params {
    pub host: String,
    pub port: u16,
    pub security: FtpSecurity,
    /// El equipo pide no pasar por el proxy de salida.
    pub bypass_proxy: bool,
}

/// Lo que el servidor dice que sabe hacer (`FEAT`, RFC 2389).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Feats {
    pub mlsd: bool,
    pub size: bool,
    pub mdtm: bool,
    pub mfmt: bool,
    pub utf8: bool,
    pub epsv: bool,
    /// `REST STREAM`: se puede reanudar una transferencia (RFC 3659).
    pub rest_stream: bool,
}

impl Feats {
    pub(crate) fn parse(reply: &Reply) -> Self {
        let mut feats = Self::default();
        for line in &reply.lines {
            let mut words = line.split_whitespace();
            let word = words.next().unwrap_or("").to_ascii_uppercase();
            match word.as_str() {
                "MLST" | "MLSD" => feats.mlsd = true,
                "SIZE" => feats.size = true,
                "MDTM" => feats.mdtm = true,
                "MFMT" => feats.mfmt = true,
                "UTF8" => feats.utf8 = true,
                "EPSV" => feats.epsv = true,
                "REST" => {
                    feats.rest_stream |= words
                        .next()
                        .is_some_and(|mode| mode.eq_ignore_ascii_case("STREAM"));
                }
                _ => {}
            }
        }
        feats
    }
}

/// Un flujo en claro o cifrado.
pub(crate) enum Stream {
    Plain(Box<NetStream>),
    Tls(Box<TlsStream<NetStream>>),
    /// Mientras se cambia el flujo en claro por el cifrado.
    Closed,
}

fn closed() -> std::io::Error {
    std::io::Error::from(std::io::ErrorKind::NotConnected)
}

impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
            Stream::Closed => Poll::Ready(Err(closed())),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
            Stream::Closed => Poll::Ready(Err(closed())),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s.as_mut()).poll_flush(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
            Stream::Closed => Poll::Ready(Err(closed())),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
            Stream::Closed => Poll::Ready(Ok(())),
        }
    }
}

/// Canal de datos: corta si se queda parado y tolera el cierre sin aviso
/// TLS (`close_notify`) de algunos servidores. Lo que vale es la respuesta
/// final por el canal de control, que sí va protegido.
pub(super) struct DataStream {
    inner: Stream,
    idle: Pin<Box<tokio::time::Sleep>>,
}

impl DataStream {
    fn new(inner: Stream) -> Self {
        Self {
            inner,
            idle: Box::pin(tokio::time::sleep(DATA_IDLE)),
        }
    }

    fn touch(&mut self) {
        self.idle
            .as_mut()
            .reset(tokio::time::Instant::now() + DATA_IDLE);
    }

    fn stalled(&mut self, cx: &mut TaskContext<'_>) -> bool {
        self.idle.as_mut().poll(cx).is_ready()
    }
}

fn stalled_error() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        tr("El canal de datos se ha quedado parado"),
    )
}

impl AsyncRead for DataStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_read(cx, buf) {
            Poll::Ready(Err(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                // Cerrado sin `close_notify`: como un final normal.
                Poll::Ready(Ok(()))
            }
            Poll::Ready(result) => {
                this.touch();
                Poll::Ready(result)
            }
            Poll::Pending if this.stalled(cx) => Poll::Ready(Err(stalled_error())),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl AsyncWrite for DataStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_write(cx, buf) {
            Poll::Ready(result) => {
                this.touch();
                Poll::Ready(result)
            }
            Poll::Pending if this.stalled(cx) => Poll::Ready(Err(stalled_error())),
            Poll::Pending => Poll::Pending,
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

/// Canal de datos abierto para una orden.
pub(super) struct Data {
    /// `None` si el servidor terminó sin abrirlo (nada que enviar).
    pub stream: Option<DataStream>,
}

/// Resultado de la autenticación.
pub(super) enum Login {
    Done,
    /// Usuario o contraseña incorrectos (530).
    Rejected(Reply),
}

/// Conexión de control con un servidor FTP.
pub(super) struct Control {
    io: BufReader<Stream>,
    tls: Option<TlsSetup>,
    /// Certificado del servidor: los canales de datos deben traer el mismo.
    cert: Option<Vec<u8>>,
    route: Arc<Route>,
    /// A quién se abren los canales de datos.
    data_host: String,
    server_ip: Option<IpAddr>,
    /// Probar `EPSV` antes que `PASV` (hasta que el servidor diga que no).
    epsv: bool,
    pub feats: Feats,
    /// Carpeta en la que se entra (la de `PWD` al conectar).
    pub home: String,
    pub last_used: Instant,
    /// Algo ha ido mal y no se sabe en qué punto quedó la conversación: la
    /// conexión no se vuelve a usar.
    pub broken: bool,
    /// Otra con el mismo servidor se ha cortado: se comprueba antes de
    /// usarla.
    pub suspect: bool,
}

/// Una orden con un argumento que viene de fuera (una ruta): sin saltos de
/// línea, que permitirían colar otra orden.
pub(crate) fn with_arg(command: &str, arg: &str) -> Result<String> {
    if arg.contains(['\r', '\n', '\0']) {
        bail!(
            "{}",
            trf!(
                "Nombre no válido para FTP (lleva saltos de línea): {name}",
                name = format!("{arg:?}")
            )
        );
    }
    Ok(format!("{command} {arg}"))
}

impl Control {
    /// Abre la conexión, saluda, negocia TLS (si toca) y comprueba el
    /// certificado. Devuelve también si ha hecho falta preguntar al usuario
    /// (y por tanto ha podido pasar mucho tiempo).
    pub async fn open(
        params: &Params,
        route: Arc<Route>,
        prompter: &Prompter,
        status: &(dyn Fn(String) + Send + Sync),
    ) -> Result<(Self, bool)> {
        let host = params.host.as_str();
        let port = params.port;
        let connected = route.connect_with_addr(host, port).await?;
        let server_ip = connected.peer_addr.map(|addr| addr.ip());
        // Por un salto o un proxy, el nombre (la dirección que se ve desde
        // aquí sería la del proxy); directo, la dirección exacta del
        // servidor, por si el nombre resuelve a varias.
        let proxied = crate::proxy::current().is_some() && !params.bypass_proxy;
        let data_host = match server_ip {
            Some(ip) if route.is_direct() && !proxied => ip.to_string(),
            _ => host.to_string(),
        };
        let server_ip = server_ip.filter(|_| route.is_direct() && !proxied);
        let tls = match params.security {
            FtpSecurity::Plain => None,
            _ => Some(TlsSetup::new(host, server_ip)?),
        };
        let mut stream = Stream::Plain(Box::new(connected.stream));
        let mut asked = false;
        let mut cert = None;
        if params.security == FtpSecurity::Implicit {
            status(tr("Negociando TLS…").to_string());
            let setup = tls.as_ref().expect("TLS");
            let secured = timeout(TLS_TIMEOUT, setup.connect(take_plain(stream)?)).await??;
            let (der, prompted) = check_certificate(&secured, setup, host, port, prompter).await?;
            cert = Some(der);
            asked |= prompted;
            stream = Stream::Tls(Box::new(secured));
        }
        let mut control = Self {
            io: BufReader::new(stream),
            tls,
            cert,
            route,
            data_host,
            server_ip,
            epsv: true,
            feats: Feats::default(),
            home: "/".into(),
            last_used: Instant::now(),
            broken: false,
            suspect: false,
        };
        // El saludo («120» pide esperar un poco más).
        let mut greeting = control.read(REPLY_TIMEOUT).await?;
        if greeting.code == 120 {
            greeting = control.read(FINAL_TIMEOUT).await?;
        }
        if greeting.code != 220 {
            return Err(ServerSaid(greeting).into());
        }
        trace!("saludo: {}", greeting.quote());

        if params.security == FtpSecurity::Explicit {
            status(tr("Negociando TLS…").to_string());
            let reply = control.cmd("AUTH TLS").await?;
            if reply.code != 234 {
                return Err(anyhow!(ServerSaid(reply)).context(tr(
                    "El servidor no admite FTPS explícito (AUTH TLS); prueba con «FTPS \
                     implícito» o, si de verdad no tiene TLS, «Sin cifrar»",
                )));
            }
            // Lo que llegue antes de cifrar no puede quedarse para después:
            // sería texto que un intermediario ha colado.
            if !control.io.buffer().is_empty() {
                bail!(
                    "{}",
                    tr("El servidor envió datos inesperados antes de la negociación TLS")
                );
            }
            let plain = std::mem::replace(control.io.get_mut(), Stream::Closed);
            let setup = control.tls.as_ref().expect("TLS");
            let secured = timeout(TLS_TIMEOUT, setup.connect(take_plain(plain)?)).await??;
            let (der, prompted) = check_certificate(&secured, setup, host, port, prompter).await?;
            control.cert = Some(der);
            asked |= prompted;
            control.io = BufReader::new(Stream::Tls(Box::new(secured)));
        }
        if control.tls.is_some() {
            // Los canales de datos, también cifrados.
            control.expect_ok("PBSZ 0").await?;
            control.expect_ok("PROT P").await.context(tr(
                "El servidor no deja cifrar los canales de datos (PROT P)",
            ))?;
        }
        Ok((control, asked))
    }

    /// Entra con un usuario y una contraseña.
    pub async fn login(&mut self, user: &str, password: &str) -> Result<Login> {
        if password.contains(['\r', '\n', '\0']) {
            bail!("{}", tr("La contraseña no puede llevar saltos de línea"));
        }
        let reply = self.cmd(&with_arg("USER", user)?).await?;
        let reply = match reply.code {
            230 => return Ok(Login::Done),
            331 | 332 => {
                // (La contraseña no pasa por la traza.)
                self.send(&format!("PASS {password}")).await?;
                self.read(REPLY_TIMEOUT).await?
            }
            _ => return Err(ServerSaid(reply).into()),
        };
        match reply.code {
            230 | 202 => Ok(Login::Done),
            530 => Ok(Login::Rejected(reply)),
            332 => bail!(
                "{}",
                tr("El servidor pide una cuenta (ACCT), y GodRemote no la admite")
            ),
            _ => Err(ServerSaid(reply).into()),
        }
    }

    /// Lo de después de entrar: qué sabe hacer el servidor, modo binario y
    /// carpeta inicial.
    pub async fn setup(&mut self) -> Result<()> {
        let feat = self.cmd("FEAT").await?;
        if feat.code == 211 {
            self.feats = Feats::parse(&feat);
        }
        trace!("FEAT: {:?}", self.feats);
        if self.feats.utf8 {
            let _ = self.cmd("OPTS UTF8 ON").await?;
        }
        self.expect_ok("TYPE I").await?;
        let pwd = self.expect_ok("PWD").await?;
        self.home = parse_pwd(pwd.first()).unwrap_or_else(|| "/".into());
        self.last_used = Instant::now();
        Ok(())
    }

    async fn send(&mut self, line: &str) -> Result<()> {
        if !line.starts_with("PASS ") {
            trace!("> {line}");
        }
        let result = async {
            let stream = self.io.get_mut();
            stream.write_all(line.as_bytes()).await?;
            stream.write_all(b"\r\n").await?;
            stream.flush().await
        };
        match timeout(REPLY_TIMEOUT, result).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => {
                self.broken = true;
                Err(anyhow!(e).context(tr("Se ha perdido la conexión con el servidor FTP")))
            }
            Err(e) => {
                self.broken = true;
                Err(e)
            }
        }
    }

    async fn read(&mut self, limit: Duration) -> Result<Reply> {
        let result = timeout(limit, reply::read_reply(&mut self.io)).await;
        let reply = match result {
            Ok(Ok(reply)) => reply,
            Ok(Err(e)) | Err(e) => {
                self.broken = true;
                return Err(e);
            }
        };
        trace!("< {}", reply.quote());
        if reply.code == 421 {
            // El servidor cierra la conexión.
            self.broken = true;
        }
        self.last_used = Instant::now();
        Ok(reply)
    }

    /// Envía una orden y devuelve la respuesta, sea cual sea.
    pub async fn cmd(&mut self, line: &str) -> Result<Reply> {
        self.send(line).await?;
        self.read(REPLY_TIMEOUT).await
    }

    /// Envía una orden que debe terminar bien (2xx).
    pub async fn expect_ok(&mut self, line: &str) -> Result<Reply> {
        let reply = self.cmd(line).await?;
        if reply.is_ok() {
            Ok(reply)
        } else {
            Err(ServerSaid(reply).into())
        }
    }

    /// Comprueba que la conexión sigue viva.
    pub async fn noop(&mut self) -> Result<()> {
        self.expect_ok("NOOP").await.map(|_| ())
    }

    /// Entra en una carpeta.
    pub async fn cwd(&mut self, path: &str) -> Result<()> {
        self.expect_ok(&with_arg("CWD", path)?).await.map(|_| ())
    }

    /// La carpeta en la que se está.
    pub async fn pwd(&mut self) -> Result<String> {
        let reply = self.expect_ok("PWD").await?;
        parse_pwd(reply.first())
            .ok_or_else(|| anyhow!("{}", tr("Respuesta de PWD no válida")).context(reply.quote()))
    }

    /// Pide al servidor un puerto de datos.
    async fn passive(&mut self) -> Result<passive::Target> {
        if self.epsv {
            let reply = self.cmd("EPSV").await?;
            let text = reply.lines.join(" ");
            if reply.code == 229
                && let Some(target) = passive::target(true, &text, &self.data_host, self.server_ip)
            {
                return Ok(target);
            }
            if reply.is_ok() || reply.code / 100 == 5 {
                // No lo sabe hacer (o lo hace mal): a partir de ahora, PASV.
                self.epsv = false;
            } else {
                return Err(ServerSaid(reply).into());
            }
        }
        let reply = self.cmd("PASV").await?;
        let text = reply.lines.join(" ");
        if reply.code != 227 {
            return Err(ServerSaid(reply).into());
        }
        let target =
            passive::target(false, &text, &self.data_host, self.server_ip).ok_or_else(|| {
                anyhow!("{}", tr("Respuesta de PASV no válida")).context(reply.quote())
            })?;
        if let Some(ignored) = target.ignored {
            trace!("PASV anuncia {ignored}: se ignora y se usa {}", target.host);
        }
        Ok(target)
    }

    /// Abre un canal de datos para `command` (`RETR`, `STOR`, `LIST`…).
    pub async fn open_data(&mut self, command: &str) -> Result<Data> {
        let target = self.passive().await?;
        let tcp = timeout(
            CONNECT_TIMEOUT,
            self.route.connect_with_addr(&target.host, target.port),
        )
        .await?
        .with_context(|| tr("No se pudo abrir el canal de datos"))?
        .stream;
        self.send(command).await?;
        let Some(setup) = &self.tls else {
            let pre = self.read(REPLY_TIMEOUT).await?;
            return self.preliminary(pre, || Ok(Stream::Plain(Box::new(tcp))));
        };
        // Con TLS, la negociación del canal y la respuesta preliminar van a
        // la vez: unos servidores contestan antes de negociar y otros
        // después.
        let handshake = timeout(TLS_TIMEOUT, setup.connect(tcp));
        tokio::pin!(handshake);
        let (pre, early) = {
            let reading = self.read(REPLY_TIMEOUT);
            tokio::pin!(reading);
            tokio::select! {
                pre = &mut reading => (pre, None),
                tls = &mut handshake => (reading.await, Some(tls)),
            }
        };
        let pre = pre?;
        if !pre.is_preliminary() {
            return self.preliminary(pre, || unreachable!());
        }
        let secured = match early {
            Some(tls) => tls,
            None => handshake.await,
        };
        let secured = match secured.and_then(|r| r) {
            Ok(secured) => secured,
            Err(e) => {
                // El servidor espera el canal: la conversación queda a medias.
                self.broken = true;
                return Err(e.context(tr("No se pudo cifrar el canal de datos")));
            }
        };
        // Un canal de datos con otro certificado no es del mismo servidor.
        let same = match (secured.get_ref().1.peer_certificates(), &self.cert) {
            (Some([first, ..]), Some(cert)) => first.as_ref() == cert.as_slice(),
            _ => true,
        };
        if !same {
            self.broken = true;
            bail!(
                "{}",
                tr("El canal de datos presenta otro certificado que el de control: se corta")
            );
        }
        Ok(Data {
            stream: Some(DataStream::new(Stream::Tls(Box::new(secured)))),
        })
    }

    /// Lo que se hace con la respuesta preliminar de una transferencia.
    fn preliminary(&mut self, pre: Reply, stream: impl FnOnce() -> Result<Stream>) -> Result<Data> {
        if pre.is_preliminary() {
            return Ok(Data {
                stream: Some(DataStream::new(stream()?)),
            });
        }
        if pre.is_ok() {
            // Terminado sin nada que enviar.
            return Ok(Data { stream: None });
        }
        if pre.code == 522 {
            return Err(anyhow!(ServerSaid(pre)).context(tr(
                "El servidor exige que el canal de datos reanude la sesión TLS del de control y \
                 no lo ha aceptado (en vsftpd, la opción «require_ssl_reuse»)",
            )));
        }
        Err(ServerSaid(pre).into())
    }

    /// Espera la respuesta final de una transferencia.
    pub async fn finish(&mut self) -> Result<()> {
        let reply = self.read(FINAL_TIMEOUT).await?;
        if reply.is_ok() {
            Ok(())
        } else {
            Err(ServerSaid(reply).into())
        }
    }

    /// Termina una subida: cierra el canal (con su aviso TLS) y espera la
    /// confirmación del servidor.
    pub async fn finish_upload(&mut self, data: Option<DataStream>) -> Result<()> {
        let Some(mut data) = data else {
            return Ok(());
        };
        if let Err(e) = timeout(TLS_TIMEOUT, data.shutdown())
            .await
            .and_then(|r| Ok(r?))
        {
            self.broken = true;
            return Err(e.context(tr("No se pudo cerrar el canal de datos")));
        }
        // Lo que el servidor envíe al cerrar (su aviso TLS) se lee mientras
        // llega la respuesta.
        let drain = async {
            let mut buf = [0u8; 4096];
            while let Ok(n) = data.read(&mut buf).await {
                if n == 0 {
                    break;
                }
            }
        };
        let (_, reply) = tokio::join!(
            tokio::time::timeout(DRAIN_TIMEOUT, drain),
            self.read(FINAL_TIMEOUT)
        );
        let reply = reply?;
        if reply.is_ok() {
            Ok(())
        } else {
            Err(ServerSaid(reply).into())
        }
    }

    /// Lee un listado entero (de `LIST` o `MLSD`).
    pub async fn read_listing(&mut self, command: &str) -> Result<Vec<u8>> {
        let data = self.open_data(command).await?;
        let mut out = Vec::new();
        if let Some(mut stream) = data.stream {
            let read = async {
                let mut limited = (&mut stream).take(MAX_LISTING as u64 + 1);
                limited.read_to_end(&mut out).await
            };
            if let Err(e) = read.await {
                self.broken = true;
                return Err(anyhow!(e).context(tr("Se ha cortado el listado")));
            }
            if out.len() > MAX_LISTING {
                self.broken = true;
                bail!("{}", tr("El listado de la carpeta es demasiado grande"));
            }
            drop(stream);
            self.finish().await?;
        }
        Ok(out)
    }

    /// Se despide del servidor (sin esperar mucho).
    pub async fn quit(mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(2), self.cmd("QUIT")).await;
    }
}

/// Espera un futuro con un límite de tiempo.
async fn timeout<T>(limit: Duration, work: impl std::future::Future<Output = T>) -> Result<T> {
    tokio::time::timeout(limit, work)
        .await
        .map_err(|_| anyhow!("{}", tr("Tiempo de espera agotado con el servidor FTP")))
}

/// El flujo de red de un flujo que aún no está cifrado.
fn take_plain(stream: Stream) -> Result<NetStream> {
    match stream {
        Stream::Plain(stream) => Ok(*stream),
        _ => bail!("{}", tr("La conexión ya estaba cifrada")),
    }
}

/// La carpeta de una respuesta `257 "/ruta" …` (las comillas de dentro van
/// dobladas).
pub(crate) fn parse_pwd(text: &str) -> Option<String> {
    let start = text.find('"')? + 1;
    let mut path = String::new();
    let mut chars = text[start..].chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            if chars.peek() == Some(&'"') {
                chars.next();
                path.push('"');
            } else {
                return (!path.is_empty() && !path.contains(['\r', '\n', '\0'])).then_some(path);
            }
        } else {
            path.push(c);
        }
    }
    None
}

/// Decide si se confía en el certificado del servidor: si lo firma una
/// autoridad conocida para este nombre, sí; si no, por su huella, como en
/// RDP (se pregunta la primera vez y se rechaza si cambia).
async fn check_certificate(
    tls: &TlsStream<NetStream>,
    setup: &TlsSetup,
    host: &str,
    port: u16,
    prompter: &Prompter,
) -> Result<(Vec<u8>, bool)> {
    let der = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|chain| chain.first())
        .map(|cert| cert.as_ref().to_vec())
        .ok_or_else(|| anyhow!("{}", tr("El servidor no presentó ningún certificado TLS")))?;
    let reason = match setup.take_verdict() {
        Some(Ok(())) => {
            trace!("certificado firmado por una autoridad conocida");
            return Ok((der, false));
        }
        Some(Err(e)) => tls::describe(&e),
        None => tr("No se ha podido comprobar.").to_string(),
    };
    let fingerprint = trust::fingerprint(&der);
    let known_hosts = crate::paths::tls_known_hosts_file();
    match trust::check(&known_hosts, host, port, &fingerprint)? {
        TrustStatus::Trusted => Ok((der, false)),
        TrustStatus::Unknown => {
            trace!("certificado desconocido ({reason}): se pregunta");
            // («certificado TLS» es la marca, sin traducir, por la que la
            // interfaz distingue la pregunta; tras el salto va el motivo.)
            let accepted = prompter
                .confirm_host_key(
                    host,
                    port,
                    format!("certificado TLS\n{reason}"),
                    fingerprint.clone(),
                )
                .await;
            if !accepted {
                bail!("{}", tr("Certificado rechazado por el usuario"));
            }
            trust::remember(&known_hosts, host, port, &fingerprint)
                .with_context(|| trf!("guardando en {path}", path = known_hosts.display()))?;
            Ok((der, true))
        }
        TrustStatus::Changed { expected } => bail!(
            "{}",
            trf!(
                "¡EL CERTIFICADO TLS DE {host}:{port} HA CAMBIADO! Puede ser un intento de \
                 suplantación (ataque de intermediario) o que el servidor haya renovado su \
                 certificado. Huella recibida: {fingerprint}. Huella recordada: {expected}. \
                 Si el cambio es legítimo, elimina la entrada «{entry}:{port}» de {file} y \
                 vuelve a conectar.",
                host,
                port,
                fingerprint,
                expected,
                entry = host.to_lowercase(),
                file = known_hosts.display()
            )
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pwd_replies() {
        assert_eq!(
            parse_pwd("\"/home/ana\" is the current directory").as_deref(),
            Some("/home/ana")
        );
        assert_eq!(
            parse_pwd("\"/con \"\"comillas\"\"\" ok").as_deref(),
            Some("/con \"comillas\"")
        );
        assert_eq!(parse_pwd("sin comillas"), None);
        assert_eq!(parse_pwd("\"sin cerrar"), None);
        assert_eq!(parse_pwd("\"\""), None);
    }

    #[test]
    fn arguments_cannot_smuggle_commands() {
        assert_eq!(with_arg("DELE", "/a b.txt").unwrap(), "DELE /a b.txt");
        for bad in ["/x\r\nDELE /y", "/x\nQUIT", "/x\0"] {
            assert!(with_arg("RETR", bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn features_are_read_from_feat() {
        let reply = Reply {
            code: 211,
            lines: vec![
                "Features:".into(),
                " EPSV".into(),
                " MDTM".into(),
                " mlst type*;size*;modify*;".into(),
                " REST STREAM".into(),
                " SIZE".into(),
                " UTF8".into(),
                "End".into(),
            ],
        };
        let feats = Feats::parse(&reply);
        assert!(feats.mlsd && feats.mdtm && feats.size && feats.utf8 && feats.epsv);
        assert!(feats.rest_stream);
        assert!(!feats.mfmt);
        // `REST` a secas no dice en qué modo.
        let bare = Reply {
            code: 211,
            lines: vec!["Features:".into(), " REST".into(), "End".into()],
        };
        assert!(!Feats::parse(&bare).rest_stream);
    }
}
