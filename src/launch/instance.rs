//! Una sola ventana: si GodRemote ya está abierto, la siguiente invocación
//! con destinos (`godremote ssh://…`) se los pasa a esa ventana y termina.
//!
//! El canal es local y solo del usuario: en Linux y macOS, un socket de
//! dominio Unix con permisos 0600 (en la carpeta de datos o, si su ruta es
//! demasiado larga para un socket, en `$XDG_RUNTIME_DIR`); en Windows, una
//! tubería con nombre que no admite clientes remotos y en la que solo puede
//! escribir el usuario que la crea (los permisos de fábrica de las tuberías),
//! con un nombre al azar que se apunta en un fichero de la carpeta de datos.
//! Nada abre un puerto de red, y con otra carpeta de datos (`GODREMOTE_HOME`)
//! es otra ventana.
//!
//! El mensaje es pequeño: una marca, la longitud y los argumentos (una
//! lista JSON de textos), como mucho [`MAX_MESSAGE`] bytes. El que lo recibe
//! no se fía: vuelve a analizar los argumentos con [`super::parse_args`],
//! igual que si los hubiera recibido él, y contesta `ok` cuando las
//! pestañas ya están en su cola. Si algo falla, quien llama abre su propia
//! ventana, como siempre.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{Command, Request};

/// Tamaño máximo de un mensaje (sin la cabecera).
pub const MAX_MESSAGE: usize = 16 * 1024;
const MAGIC: &[u8; 8] = b"GODRMT01";
const REPLY_OK: &[u8; 2] = b"ok";
const REPLY_NO: &[u8; 2] = b"no";
/// Lo que se espera como mucho a que el otro lado lea o escriba.
const TIMEOUT: Duration = Duration::from_secs(3);

/// Cómo ha ido pasarle los destinos a la ventana abierta.
#[derive(Debug, PartialEq, Eq)]
pub enum Forward {
    /// Los tiene: esta invocación ya puede terminar.
    Delivered,
    /// No hay ninguna ventana abierta (con esta carpeta de datos).
    NoInstance,
    /// Hay algo, pero no ha contestado bien.
    Failed(String),
}

type Waker = Arc<dyn Fn() + Send + Sync>;

/// La ventana abierta escucha aquí las peticiones de las siguientes
/// invocaciones. Al soltarlo deja de escuchar.
pub struct Listener {
    requests: Receiver<Vec<Request>>,
    waker: Arc<Mutex<Option<Waker>>>,
    platform: platform::Server,
}

impl Listener {
    /// Empieza a escuchar, para la carpeta de datos de siempre.
    pub fn start() -> std::io::Result<Self> {
        Self::start_in(&data_dir())
    }

    /// Empieza a escuchar, para la carpeta de datos `data`.
    pub fn start_in(data: &Path) -> std::io::Result<Self> {
        let (tx, requests) = std::sync::mpsc::channel();
        let waker: Arc<Mutex<Option<Waker>>> = Arc::default();
        let inbox = Inbox {
            tx,
            waker: waker.clone(),
        };
        let platform = platform::Server::start(data, inbox)?;
        Ok(Self {
            requests,
            waker,
            platform,
        })
    }

    /// Lo que se llama cuando llega una petición (para despertar la
    /// interfaz).
    pub fn set_waker(&self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker);
    }

    /// Las peticiones que han llegado desde la última vez.
    pub fn try_recv(&self) -> Vec<Request> {
        self.requests.try_iter().flatten().collect()
    }

    /// Dónde escucha (para las pruebas y los mensajes).
    pub fn address(&self) -> String {
        self.platform.address()
    }
}

/// Donde el hilo del canal deja lo que recibe.
struct Inbox {
    tx: Sender<Vec<Request>>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl Inbox {
    /// Atiende un mensaje ya leído y devuelve la respuesta.
    fn handle(&self, payload: &[u8]) -> &'static [u8; 2] {
        let Some(requests) = accept(payload) else {
            return REPLY_NO;
        };
        if self.tx.send(requests).is_err() {
            // La ventana ya se está cerrando.
            return REPLY_NO;
        }
        if let Some(waker) = self
            .waker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            waker();
        }
        REPLY_OK
    }
}

/// Lo que llega de otro proceso se analiza otra vez, como si fueran los
/// argumentos de esta invocación: el otro proceso no es de fiar.
fn accept(payload: &[u8]) -> Option<Vec<Request>> {
    if payload.len() > MAX_MESSAGE {
        return None;
    }
    let args: Vec<String> = serde_json::from_slice(payload).ok()?;
    match super::parse_args(&args) {
        Ok(Command::Open(requests)) if !requests.is_empty() => Some(requests),
        _ => None,
    }
}

/// El mensaje con los argumentos, ya con su cabecera.
fn message(args: &[String]) -> Option<Vec<u8>> {
    let payload = serde_json::to_vec(args).ok()?;
    if payload.len() > MAX_MESSAGE {
        return None;
    }
    let mut out = Vec::with_capacity(MAGIC.len() + 4 + payload.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload);
    Some(out)
}

/// Lee un mensaje entero (cabecera incluida) de un flujo ya conectado.
#[cfg(any(unix, test))]
fn read_message(stream: &mut impl std::io::Read) -> Option<Vec<u8>> {
    let mut header = [0u8; 12];
    stream.read_exact(&mut header).ok()?;
    if &header[..8] != MAGIC {
        return None;
    }
    let len = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
    if len > MAX_MESSAGE {
        return None;
    }
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).ok()?;
    Some(payload)
}

/// Pasa los argumentos a la ventana que ya esté abierta.
pub fn forward(args: &[String]) -> Forward {
    forward_in(&data_dir(), args)
}

/// Lo mismo, para la ventana de la carpeta de datos `data`.
pub fn forward_in(data: &Path, args: &[String]) -> Forward {
    match message(args) {
        Some(message) => platform::forward(&full_path(data), &message),
        None => Forward::Failed("mensaje demasiado grande".into()),
    }
}

fn data_dir() -> PathBuf {
    crate::paths::data_dir()
}

/// La carpeta de datos con su ruta completa (para que dos formas de
/// escribir la misma den la misma ventana).
fn full_path(data: &Path) -> PathBuf {
    let _ = std::fs::create_dir_all(data);
    data.canonicalize().unwrap_or_else(|_| data.to_path_buf())
}

#[cfg(unix)]
mod platform {
    use std::io::Write;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{Forward, Inbox, REPLY_OK, TIMEOUT};

    /// Largo máximo de la ruta de un socket (`sun_path`: 108 bytes en
    /// Linux y 104 en macOS, con el nulo final).
    const MAX_SOCKET_PATH: usize = 100;

    /// Dónde puede estar el socket, por orden de preferencia.
    fn candidates(data: &Path) -> Vec<PathBuf> {
        let mut out = vec![data.join("instancia.sock")];
        // Una carpeta de datos con una ruta muy larga: en la de ejecución
        // del usuario, con un nombre que depende de la carpeta de datos.
        if let Some(runtime) = dirs::runtime_dir() {
            use sha2::Digest;
            let digest = sha2::Sha256::digest(data.as_os_str().as_encoded_bytes());
            let hash: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
            out.push(runtime.join(format!("godremote-{hash}.sock")));
        }
        out.retain(|path| path.as_os_str().len() <= MAX_SOCKET_PATH);
        out
    }

    pub fn forward(data: &Path, message: &[u8]) -> Forward {
        for path in candidates(data) {
            // Sin nadie al otro lado (no existe, o quedó de una ventana que
            // se cerró mal) se prueba el siguiente.
            let Ok(mut stream) = UnixStream::connect(&path) else {
                continue;
            };
            let _ = stream.set_write_timeout(Some(TIMEOUT));
            let _ = stream.set_read_timeout(Some(TIMEOUT));
            let mut reply = [0u8; 2];
            let result = stream
                .write_all(message)
                .and_then(|()| std::io::Read::read_exact(&mut stream, &mut reply));
            return match result {
                Ok(()) if &reply == REPLY_OK => Forward::Delivered,
                Ok(()) => Forward::Failed("la ventana abierta no ha aceptado la petición".into()),
                Err(e) => Forward::Failed(e.to_string()),
            };
        }
        Forward::NoInstance
    }

    pub struct Server {
        path: PathBuf,
        /// Dispositivo e inodo del socket, para no borrar al salir el de
        /// otra ventana que lo haya sustituido.
        identity: (u64, u64),
        stop: Arc<AtomicBool>,
    }

    fn identity(path: &Path) -> Option<(u64, u64)> {
        std::fs::symlink_metadata(path)
            .ok()
            .map(|m| (m.dev(), m.ino()))
    }

    /// Crea el socket ya con permisos 0600: con otro nombre, se le ponen
    /// los permisos y luego se mueve a su sitio (así no hay un momento en
    /// que otro usuario pueda conectarse).
    fn bind(path: &Path) -> std::io::Result<UnixListener> {
        let dir = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let temporary = dir.join(format!(".godremote-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&temporary);
        let listener = UnixListener::bind(&temporary)?;
        let placed = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600))
            .and_then(|()| std::fs::rename(&temporary, path));
        if let Err(e) = placed {
            let _ = std::fs::remove_file(&temporary);
            return Err(e);
        }
        Ok(listener)
    }

    impl Server {
        pub fn start(data: &Path, inbox: Inbox) -> std::io::Result<Self> {
            let data = super::full_path(data);
            let mut last = std::io::Error::other("no hay dónde crear el socket");
            for path in candidates(&data) {
                let listener = match bind(&path) {
                    Ok(listener) => listener,
                    Err(e) => {
                        last = e;
                        continue;
                    }
                };
                let stop = Arc::new(AtomicBool::new(false));
                let server = Self {
                    identity: identity(&path).unwrap_or_default(),
                    path,
                    stop: stop.clone(),
                };
                std::thread::Builder::new()
                    .name("godremote-instancia".into())
                    .spawn(move || serve(listener, inbox, stop))?;
                return Ok(server);
            }
            Err(last)
        }

        pub fn address(&self) -> String {
            self.path.display().to_string()
        }
    }

    fn serve(listener: UnixListener, inbox: Inbox, stop: Arc<AtomicBool>) {
        for stream in listener.incoming() {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let Ok(mut stream) = stream else {
                continue;
            };
            // De uno en uno y con plazo: uno que no escribe no bloquea más
            // que eso.
            let _ = stream.set_read_timeout(Some(TIMEOUT));
            let _ = stream.set_write_timeout(Some(TIMEOUT));
            if let Some(payload) = super::read_message(&mut stream) {
                let _ = stream.write_all(inbox.handle(&payload));
            }
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            if identity(&self.path) != Some(self.identity) {
                // Ya no es el nuestro (otra ventana lo ha sustituido).
                return;
            }
            self.stop.store(true, Ordering::SeqCst);
            // Despierta al hilo, que está esperando una conexión, para que
            // cierre el socket; y quita el fichero.
            let _ = UnixStream::connect(&self.path);
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions};
    use uuid::Uuid;

    use super::{Forward, Inbox, MAGIC, MAX_MESSAGE, REPLY_OK, TIMEOUT};

    /// La tubería está ocupada atendiendo a otro: se reintenta.
    const ERROR_PIPE_BUSY: i32 = 231;

    /// Fichero de la carpeta de datos con el nombre de la tubería.
    fn name_file(data: &Path) -> PathBuf {
        data.join("instancia")
    }

    fn pipe_name(id: &Uuid) -> String {
        format!(r"\\.\pipe\godremote-{}", id.simple())
    }

    /// El nombre apuntado, si es de los que crea GodRemote.
    fn read_name(data: &Path) -> Option<String> {
        let text = std::fs::read_to_string(name_file(data)).ok()?;
        Uuid::parse_str(text.trim()).ok().map(|id| pipe_name(&id))
    }

    fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
    }

    pub fn forward(data: &Path, message: &[u8]) -> Forward {
        let Some(name) = read_name(data) else {
            return Forward::NoInstance;
        };
        let runtime = match runtime() {
            Ok(runtime) => runtime,
            Err(e) => return Forward::Failed(e.to_string()),
        };
        runtime.block_on(async {
            let talk = async {
                let mut client = loop {
                    match ClientOptions::new().open(&name) {
                        Ok(client) => break client,
                        Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                        }
                        // No existe: la ventana se cerró sin borrar el fichero.
                        Err(_) => return Ok(Forward::NoInstance),
                    }
                };
                client.write_all(message).await?;
                let mut reply = [0u8; 2];
                client.read_exact(&mut reply).await?;
                Ok::<_, std::io::Error>(if &reply == REPLY_OK {
                    Forward::Delivered
                } else {
                    Forward::Failed("la ventana abierta no ha aceptado la petición".into())
                })
            };
            match tokio::time::timeout(TIMEOUT, talk).await {
                Ok(Ok(forward)) => forward,
                Ok(Err(e)) => Forward::Failed(e.to_string()),
                Err(_) => Forward::Failed("la ventana abierta no contesta".into()),
            }
        })
    }

    pub struct Server {
        id: Uuid,
        data: PathBuf,
        shutdown: Arc<tokio::sync::Notify>,
    }

    /// Una instancia de la tubería: solo locales (`reject_remote_clients`),
    /// con los permisos de fábrica (escribir solo puede su dueño, además del
    /// sistema y los administradores).
    fn instance(name: &str, first: bool) -> std::io::Result<NamedPipeServer> {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .max_instances(4)
            .create(name)
    }

    impl Server {
        pub fn start(data: &Path, inbox: Inbox) -> std::io::Result<Self> {
            let data = super::full_path(data);
            let id = Uuid::new_v4();
            let name = pipe_name(&id);
            let shutdown = Arc::new(tokio::sync::Notify::new());
            let stop = shutdown.clone();
            let (ready_tx, ready_rx) = std::sync::mpsc::channel();
            std::thread::Builder::new()
                .name("godremote-instancia".into())
                .spawn(move || {
                    let runtime = match runtime() {
                        Ok(runtime) => runtime,
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                            return;
                        }
                    };
                    runtime.block_on(async move {
                        let mut server = match instance(&name, true) {
                            Ok(server) => {
                                let _ = ready_tx.send(Ok(()));
                                server
                            }
                            Err(e) => {
                                let _ = ready_tx.send(Err(e));
                                return;
                            }
                        };
                        loop {
                            tokio::select! {
                                connected = server.connect() => {
                                    if connected.is_err() {
                                        // Se empieza con una instancia nueva.
                                        match instance(&name, false) {
                                            Ok(fresh) => server = fresh,
                                            Err(_) => break,
                                        }
                                        continue;
                                    }
                                }
                                () = stop.notified() => break,
                            }
                            // La siguiente instancia, antes de atender a
                            // este: así nadie se queda sin tubería.
                            let next = match instance(&name, false) {
                                Ok(next) => next,
                                Err(_) => break,
                            };
                            let mut client = std::mem::replace(&mut server, next);
                            let talk = async {
                                let mut header = [0u8; 12];
                                client.read_exact(&mut header).await.ok()?;
                                if &header[..8] != MAGIC {
                                    return None;
                                }
                                let len = u32::from_le_bytes([
                                    header[8], header[9], header[10], header[11],
                                ]) as usize;
                                if len > MAX_MESSAGE {
                                    return None;
                                }
                                let mut payload = vec![0u8; len];
                                client.read_exact(&mut payload).await.ok()?;
                                Some(payload)
                            };
                            if let Ok(Some(payload)) = tokio::time::timeout(TIMEOUT, talk).await {
                                let reply = inbox.handle(&payload);
                                let _ =
                                    tokio::time::timeout(TIMEOUT, client.write_all(reply)).await;
                            }
                        }
                    });
                })?;
            ready_rx
                .recv()
                .map_err(|_| std::io::Error::other("el canal no arrancó"))??;
            crate::paths::write_private(&name_file(&data), id.to_string().as_bytes())?;
            Ok(Self { id, data, shutdown })
        }

        pub fn address(&self) -> String {
            pipe_name(&self.id)
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.shutdown.notify_one();
            // El fichero, solo si sigue apuntando a esta tubería.
            if read_name(&self.data).as_deref() == Some(pipe_name(&self.id).as_str()) {
                let _ = std::fs::remove_file(name_file(&self.data));
            }
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod platform {
    use super::{Forward, Inbox};

    pub fn forward(_data: &std::path::Path, _message: &[u8]) -> Forward {
        Forward::NoInstance
    }

    pub struct Server;

    impl Server {
        pub fn start(_data: &std::path::Path, _inbox: Inbox) -> std::io::Result<Self> {
            Err(std::io::Error::other(
                "sin canal entre ventanas en este sistema",
            ))
        }

        pub fn address(&self) -> String {
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_framed_and_bounded() {
        let args = vec!["ssh://ana@equipo".to_string()];
        let framed = message(&args).unwrap();
        assert_eq!(&framed[..8], MAGIC);
        let payload = read_message(&mut framed.as_slice()).unwrap();
        assert_eq!(accept(&payload).unwrap().len(), 1);
        // Otra marca, una longitud de más o un mensaje cortado: nada.
        let mut wrong = framed.clone();
        wrong[0] = b'X';
        assert!(read_message(&mut wrong.as_slice()).is_none());
        let mut huge = framed[..8].to_vec();
        huge.extend_from_slice(&(MAX_MESSAGE as u32 + 1).to_le_bytes());
        assert!(read_message(&mut huge.as_slice()).is_none());
        assert!(read_message(&mut &framed[..framed.len() - 1]).is_none());
        let big = vec!["x".repeat(MAX_MESSAGE)];
        assert!(message(&big).is_none());
    }

    #[test]
    fn what_arrives_is_parsed_again() {
        let json = |args: &[&str]| serde_json::to_vec(args).unwrap();
        assert!(accept(&json(&["sftp", "ana@equipo"])).is_some());
        // Lo mismo que no se aceptaría en la línea de órdenes.
        assert!(accept(&json(&["ssh://-oProxyCommand=calc"])).is_none());
        assert!(accept(&json(&["--enlace", "ssh://x", "--abrir", "prod"])).is_none());
        // Ni ayuda, ni nada que abrir, ni algo que no sea una lista de textos.
        assert!(accept(&json(&["--help"])).is_none());
        assert!(accept(&json(&[])).is_none());
        assert!(accept(b"{\"args\": 1}").is_none());
        assert!(accept(b"\xff\xfe").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_window_and_a_second_invocation_talk_through_a_private_socket() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let forward = |args: &[String]| forward_in(data, args);
        assert_eq!(forward(&["ssh://equipo".into()]), Forward::NoInstance);

        let listener = Listener::start_in(data).unwrap();
        let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = woken.clone();
        listener.set_waker(Arc::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        let socket = std::path::PathBuf::from(listener.address());
        assert!(socket.starts_with(dir.path().canonicalize().unwrap()));
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&socket).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "permisos del socket: {mode:o}");

        let args = vec!["ssh".to_string(), "ana@equipo:2222".to_string()];
        assert_eq!(forward(&args), Forward::Delivered);
        let received = listener.try_recv();
        assert_eq!(received.len(), 1);
        assert_eq!(woken.load(std::sync::atomic::Ordering::SeqCst), 1);
        // Lo que no se entiende se rechaza, y no llega nada.
        assert!(matches!(
            forward(&["ssh://-x".to_string()]),
            Forward::Failed(_)
        ));
        assert!(listener.try_recv().is_empty());
        // Uno que conecta y no dice nada no impide atender al siguiente.
        let mute = std::os::unix::net::UnixStream::connect(&socket).unwrap();
        drop(mute);
        assert_eq!(forward(&args), Forward::Delivered);
        assert_eq!(listener.try_recv().len(), 1);

        // Al soltarlo deja de escuchar y quita el socket.
        drop(listener);
        assert!(!socket.exists());
        assert_eq!(forward(&args), Forward::NoInstance);
        // Un socket abandonado (la ventana se cerró mal) no estorba.
        let stale = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        drop(stale);
        assert_eq!(forward(&args), Forward::NoInstance);
        let listener = Listener::start_in(data).unwrap();
        assert_eq!(forward(&args), Forward::Delivered);
        // Otra carpeta de datos es otra ventana.
        let other = tempfile::tempdir().unwrap();
        assert_eq!(forward_in(other.path(), &args), Forward::NoInstance);
        drop(listener);
    }
}
