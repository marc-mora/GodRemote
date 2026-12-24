//! Lo que se baja de una versión, por HTTPS: un cliente HTTP mínimo, sobre
//! la misma clase de conexión que la consulta (mismo proxy, mismas
//! autoridades).
//!
//! De dónde: solo de github.com y de los sitios suyos a los que redirige
//! las descargas (`*.githubusercontent.com`), y siempre por `https`. Una
//! redirección a cualquier otra parte corta la descarga: lo que llegara de
//! ahí no pasaría la comprobación de la firma, pero tampoco hay por qué
//! pedírselo.
//!
//! El plazo es por inactividad, no por el total: con una conexión lenta un
//! paquete puede tardar lo que haga falta mientras siga llegando algo.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

use super::manifest::Package;
use super::trouble::{Failure, Trouble};
use crate::i18n::tr;
use crate::trf;
use crate::update_check::{Failed, Https, Reason, clean};

/// Redirecciones que se siguen como mucho.
const MAX_REDIRECTS: usize = 5;
/// Lo más que se lee de la cabecera de una respuesta.
const MAX_HEAD: usize = 32 * 1024;
/// Lo más que mide la línea con el largo de un trozo.
const MAX_LINE: usize = 4 * 1024;
/// Sin que llegue nada durante esto, se da por cortada.
const IDLE: Duration = Duration::from_secs(45);

/// Una conexión ya abierta.
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

type Opening = Pin<Box<dyn Future<Output = Result<Box<dyn Stream>, Failed>> + Send>>;
/// Quien abre las conexiones (en las pruebas, uno de mentira).
type Dial = Arc<dyn Fn(String, u16) -> Opening + Send + Sync>;

/// Una dirección `https` (no hay otra clase aquí).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    host: String,
    port: u16,
    /// Con la consulta (`?…`), que en las de GitHub va firmada.
    path: String,
}

impl Url {
    /// `None` si no es `https` o si tiene algo raro: caracteres de control,
    /// un usuario (`https://github.com@otro.sitio/`)…
    fn parse(text: &str) -> Option<Self> {
        if text.len() > 8 * 1024 || !text.bytes().all(|b| b.is_ascii_graphic()) {
            return None;
        }
        let (scheme, rest) = text.split_once("://")?;
        if !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        let rest = rest.split('#').next().unwrap_or_default();
        let (authority, path) = match rest.find(['/', '?']) {
            Some(at) => rest.split_at(at),
            None => (rest, "/"),
        };
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, port.parse().ok()?),
            None => (authority, 443),
        };
        let valid = !host.is_empty()
            && !host.starts_with('.')
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
        valid.then(|| Self {
            host: host.to_ascii_lowercase(),
            port,
            path: if path.starts_with('/') {
                path.to_string()
            } else {
                format!("/{path}")
            },
        })
    }

    /// A dónde lleva una redirección desde aquí.
    fn follow(&self, location: &str) -> Option<Self> {
        let location = location.trim();
        if location.starts_with('/') && !location.starts_with("//") {
            let port = self.port;
            return Self::parse(&format!("https://{}:{port}{location}", self.host));
        }
        Self::parse(location)
    }
}

/// De dónde se baja, y a dónde se le deja redirigir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    host: String,
    port: u16,
}

impl Site {
    /// github.com (o el de pruebas, en una compilación de depuración).
    pub fn current() -> Self {
        let (host, port) = crate::update_check::server();
        Self { host, port }
    }

    /// Un fichero de una versión.
    fn asset(&self, version: &str, file: &str) -> Url {
        Url {
            host: self.host.clone(),
            port: self.port,
            path: format!("/marc-mora/GodRemote/releases/download/v{version}/{file}"),
        }
    }

    /// ¿Se puede bajar algo de ahí?
    fn allows(&self, url: &Url) -> bool {
        if self.host == "github.com" {
            url.port == 443
                && (url.host == "github.com" || url.host.ends_with(".githubusercontent.com"))
        } else {
            url.host == self.host && url.port == self.port
        }
    }
}

/// Cómo viene el cuerpo de una respuesta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Body {
    /// Con `Content-Length`: lo que falta.
    Sized(u64),
    /// A trozos: lo que falta del trozo en curso y si es el primero.
    Chunked {
        left: u64,
        first: bool,
    },
    /// Sin decir cuánto: hasta que se cierre la conexión.
    Open,
    Done,
}

/// Una respuesta 200, con el cuerpo por leer.
struct Response {
    stream: Box<dyn Stream>,
    /// Lo que ya ha llegado y no se ha entregado.
    buffer: Vec<u8>,
    body: Body,
    idle: Duration,
}

impl Response {
    /// Lee lo que haya. `false` si al otro lado han cerrado.
    async fn fill(&mut self) -> Result<bool, Failure> {
        let mut chunk = vec![0u8; 64 * 1024];
        let read = in_time(self.idle, self.stream.read(&mut chunk))
            .await?
            .map_err(lost)?;
        self.buffer.extend_from_slice(&chunk[..read]);
        Ok(read > 0)
    }

    /// Una línea (sin su final) de las que separan los trozos.
    async fn line(&mut self) -> Result<String, Failure> {
        loop {
            if let Some(end) = self.buffer.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.buffer.drain(..=end).collect();
                let line = String::from_utf8_lossy(&line);
                return Ok(line.trim_end_matches(['\r', '\n']).to_string());
            }
            if self.buffer.len() > MAX_LINE {
                return Err(malformed());
            }
            if !self.fill().await? {
                return Err(cut());
            }
        }
    }

    /// Lo siguiente del cuerpo, según llega. `None` cuando está entero.
    async fn next(&mut self) -> Result<Option<Vec<u8>>, Failure> {
        loop {
            let left = match self.body {
                Body::Done => return Ok(None),
                Body::Sized(0) => {
                    self.body = Body::Done;
                    continue;
                }
                Body::Chunked { left: 0, first } => {
                    // El final del trozo anterior, y el largo del que viene.
                    if !first && !self.line().await?.is_empty() {
                        return Err(malformed());
                    }
                    let line = self.line().await?;
                    let size = line.split(';').next().unwrap_or_default().trim();
                    let left = u64::from_str_radix(size, 16).map_err(|_| malformed())?;
                    if left == 0 {
                        // Cabeceras de cola, si las hay, hasta la línea vacía.
                        while !self.line().await?.is_empty() {}
                        self.body = Body::Done;
                    } else {
                        self.body = Body::Chunked { left, first: false };
                    }
                    continue;
                }
                Body::Sized(left) | Body::Chunked { left, .. } => left,
                Body::Open => u64::MAX,
            };
            if self.buffer.is_empty() && !self.fill().await? {
                if self.body == Body::Open {
                    self.body = Body::Done;
                    continue;
                }
                return Err(cut());
            }
            let take = left.min(self.buffer.len() as u64) as usize;
            let data: Vec<u8> = self.buffer.drain(..take).collect();
            match &mut self.body {
                Body::Sized(left) | Body::Chunked { left, .. } => *left -= take as u64,
                Body::Open | Body::Done => {}
            }
            return Ok(Some(data));
        }
    }
}

/// Espera a algo de la conexión, como mucho `idle`.
async fn in_time<T>(idle: Duration, work: impl Future<Output = T>) -> Result<T, Failure> {
    tokio::time::timeout(idle, work)
        .await
        .map_err(|_| Failure::new(Trouble::Net(Reason::Timeout), ""))
}

fn cut() -> Failure {
    Failure::new(Trouble::Cut, "")
}

fn lost(error: std::io::Error) -> Failure {
    match error.kind() {
        // (Lo que diga TLS de que se acabe sin despedirse no añade nada.)
        std::io::ErrorKind::UnexpectedEof => cut(),
        _ => Failure::new(Trouble::Cut, error.to_string()),
    }
}

fn unexpected(detail: &str) -> Failure {
    Failure::new(Trouble::Net(Reason::Answer), detail)
}

/// Lo que ha llegado no es HTTP, o no como lo que se ha pedido.
fn malformed() -> Failure {
    unexpected(tr("una respuesta mal formada"))
}

fn wrong_size(done: u64, size: u64) -> Failure {
    Failure::new(
        Trouble::Damaged,
        trf!("{done} bytes en lugar de {size}", done, size),
    )
}

/// El estado y las cabeceras de una respuesta.
struct Head {
    status: u16,
    line: String,
    headers: Vec<(String, String)>,
}

impl Head {
    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let line = lines.next()?.trim().to_string();
        let mut parts = line.split_whitespace();
        if !parts.next()?.starts_with("HTTP/1.") {
            return None;
        }
        let status = parts.next()?.parse().ok()?;
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
            .collect();
        Some(Self {
            status,
            line,
            headers,
        })
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.as_str())
    }

    fn body(&self) -> Result<Body, Failure> {
        if let Some(coding) = self.get("transfer-encoding") {
            // (Solo se piden cuerpos sin comprimir.)
            return if coding.eq_ignore_ascii_case("chunked") {
                Ok(Body::Chunked {
                    left: 0,
                    first: true,
                })
            } else {
                Err(malformed())
            };
        }
        match self.get("content-length") {
            Some(length) => length.parse().map(Body::Sized).map_err(|_| malformed()),
            None => Ok(Body::Open),
        }
    }
}

/// Quien baja las cosas de una versión.
#[derive(Clone)]
pub struct Client {
    site: Site,
    dial: Dial,
    idle: Duration,
}

impl Client {
    /// El de verdad. Prepara las autoridades una vez para todo lo que se
    /// baje con él.
    pub async fn open(site: Site) -> Result<Self, Failure> {
        let https = Arc::new(Https::load().await?);
        Ok(Self {
            site,
            idle: IDLE,
            dial: Arc::new(move |host, port| -> Opening {
                let https = https.clone();
                Box::pin(async move {
                    let stream = https.connect(&host, port).await?;
                    Ok(Box::new(stream) as Box<dyn Stream>)
                })
            }),
        })
    }

    /// Pide una dirección y sigue sus redirecciones.
    async fn get(&self, url: Url) -> Result<Response, Failure> {
        let mut url = url;
        for _ in 0..=MAX_REDIRECTS {
            if !self.site.allows(&url) {
                return Err(Failure::new(Trouble::Redirect, &url.host));
            }
            let (head, response) = self.ask(&url).await?;
            match head.status {
                200 => return Ok(response),
                301 | 302 | 303 | 307 | 308 => {
                    let location = head.get("location").unwrap_or_default();
                    url = url.follow(location).ok_or_else(|| {
                        // (Sin la consulta: en las de GitHub lleva una firma.)
                        let place = location.split('?').next().unwrap_or_default();
                        Failure::new(Trouble::Redirect, clean(place, 80))
                    })?;
                }
                404 | 410 => return Err(Failure::new(Trouble::Missing, &head.line)),
                _ => return Err(unexpected(&clean(&head.line, 80))),
            }
        }
        Err(Failure::new(
            Trouble::Redirect,
            tr("demasiadas redirecciones"),
        ))
    }

    /// Una sola petición.
    async fn ask(&self, url: &Url) -> Result<(Head, Response), Failure> {
        // (Al abrirla se negocia también el TLS, que puede no acabar nunca.)
        let mut stream = in_time(self.idle, (self.dial)(url.host.clone(), url.port)).await??;
        let request = format!(
            "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: GodRemote/{}\r\nAccept: */*\r\n\
             Accept-Encoding: identity\r\nConnection: close\r\n\r\n",
            url.path,
            url.host,
            env!("CARGO_PKG_VERSION")
        );
        let send = async {
            stream.write_all(request.as_bytes()).await?;
            stream.flush().await
        };
        in_time(self.idle, send).await?.map_err(lost)?;
        let mut response = Response {
            stream,
            buffer: Vec::new(),
            body: Body::Done,
            idle: self.idle,
        };
        let end = loop {
            if let Some(at) = response.buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            if response.buffer.len() > MAX_HEAD {
                return Err(malformed());
            }
            if !response.fill().await? {
                return Err(cut());
            }
        };
        let head: Vec<u8> = response.buffer.drain(..end).collect();
        let head = Head::parse(&String::from_utf8_lossy(&head)).ok_or_else(malformed)?;
        if head.status == 200 {
            response.body = head.body()?;
        }
        Ok((head, response))
    }

    /// Un fichero pequeño de una versión, entero en memoria.
    pub async fn small(&self, version: &str, file: &str, max: usize) -> Result<Vec<u8>, Failure> {
        let mut response = self.get(self.site.asset(version, file)).await?;
        let mut data = Vec::new();
        while let Some(chunk) = response.next().await? {
            if data.len() + chunk.len() > max {
                return Err(malformed());
            }
            data.extend_from_slice(&chunk);
        }
        Ok(data)
    }

    /// Un paquete, a `target`. Se comprueba mientras llega que mida lo que
    /// dice la firma y, al acabar, que su SHA-256 sea ese. `progress` se
    /// llama con lo que se lleva. Si algo falla, el fichero que haya quedado
    /// no vale: quien llama lo borra.
    pub async fn package(
        &self,
        version: &str,
        package: &Package,
        target: &Path,
        progress: impl Fn(u64),
    ) -> Result<(), Failure> {
        let mut response = self.get(self.site.asset(version, &package.file)).await?;
        if let Body::Sized(length) = response.body
            && length != package.size
        {
            return Err(wrong_size(length, package.size));
        }
        let disk = |e: std::io::Error| Failure::io(Trouble::Disk, &e);
        let mut file = tokio::fs::File::create(target).await.map_err(disk)?;
        let mut hash = Sha256::new();
        let mut done = 0u64;
        while let Some(chunk) = response.next().await? {
            done += chunk.len() as u64;
            if done > package.size {
                return Err(wrong_size(done, package.size));
            }
            hash.update(&chunk);
            file.write_all(&chunk).await.map_err(disk)?;
            progress(done);
        }
        file.flush().await.map_err(disk)?;
        file.sync_all().await.map_err(disk)?;
        if done != package.size {
            return Err(wrong_size(done, package.size));
        }
        if hex(&hash.finalize()) != package.sha256 {
            return Err(Failure::new(Trouble::Damaged, "SHA-256"));
        }
        Ok(())
    }
}

/// En hexadecimal, en minúsculas.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// El SHA-256 de unos datos.
pub fn sha256(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

#[cfg(test)]
pub(super) mod tests;
