//! Seguir un fichero y copias programadas, contra un `sshd` real de
//! OpenSSH: un fichero al que otro proceso va escribiendo (con un corte de
//! la conexión en medio) y una copia programada que se ejecuta y deja los
//! ficheros donde debe.
//!
//! El corte se hace con un reenviador de TCP propio entre el cliente y el
//! servidor: cortarlo deja la conexión como la dejaría la red, sin tocar al
//! `sshd` ni a ningún otro proceso de la máquina.
//!
//! Se omiten si no hay `sshd` instalado o no se ejecutan como root (sshd
//! necesita root para abrir sesiones). El «servidor» es esta misma máquina,
//! así que lo remoto se comprueba mirando directamente el disco.
#![cfg(unix)]

mod common;

use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use common::{Killed, answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::sftp::follow::{self, Buffer, FollowEvent, Timing};
use godremote::sftp::schedule::{CopyTask, Direction};
use godremote::sftp::{
    SftpClient, SftpCmd, SftpEvent, SftpSource, SyncItem, SyncSummary, plan_sync,
};
use godremote::ssh::{Credentials, Endpoint};

/// Cada prueba arranca su `sshd` y fija `GODREMOTE_KNOWN_HOSTS`: van de una
/// en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Un reenviador de TCP de usar y tirar: pasa los bytes de un puerto propio
/// al del servidor y, cuando se le pide, corta lo que haya abierto y deja
/// de aceptar conexiones nuevas (como una red que se cae).
struct Relay {
    port: u16,
    /// Las dos puntas de cada conexión en curso, para cortarlas.
    live: Arc<Mutex<Vec<TcpStream>>>,
    blocked: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
}

impl Relay {
    fn start(target: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let live: Arc<Mutex<Vec<TcpStream>>> = Arc::default();
        let blocked = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        let relay = Self {
            port,
            live: live.clone(),
            blocked: blocked.clone(),
            stopped: stopped.clone(),
        };
        std::thread::spawn(move || {
            for incoming in listener.incoming() {
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(client) = incoming else { continue };
                if blocked.load(Ordering::Relaxed) {
                    let _ = client.shutdown(Shutdown::Both);
                    continue;
                }
                let Ok(server) = TcpStream::connect(("127.0.0.1", target)) else {
                    continue;
                };
                {
                    let mut open = live.lock().unwrap();
                    open.push(client.try_clone().unwrap());
                    open.push(server.try_clone().unwrap());
                }
                for (mut from, mut to) in [
                    (client.try_clone().unwrap(), server.try_clone().unwrap()),
                    (server, client),
                ] {
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut from, &mut to);
                        let _ = to.shutdown(Shutdown::Both);
                    });
                }
            }
        });
        relay
    }

    /// Se cae la red: lo abierto se corta y lo nuevo no entra.
    fn cut(&self) {
        self.blocked.store(true, Ordering::Relaxed);
        for stream in self.live.lock().unwrap().drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    /// Vuelve la red.
    fn restore(&self) {
        self.blocked.store(false, Ordering::Relaxed);
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.cut();
        // Despierta el bucle de aceptar para que termine.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

/// Un `sshd` de usar y tirar con su reenviador delante.
struct Env {
    dir: tempfile::TempDir,
    endpoint: Endpoint,
    relay: Relay,
    _sshd: Killed,
    _serial: MutexGuard<'static, ()>,
}

impl Env {
    /// `None` (y la prueba se omite) si no se puede arrancar un `sshd`.
    fn start() -> Option<Self> {
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        if find_program("sshd").is_none() || !is_root() {
            eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
            return None;
        }
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: las pruebas van de una en una y esta aún no ha creado hilos.
        unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
        let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
        let authorized = dir.path().join("authorized_keys");
        std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
        let sftp_server = [
            "/usr/lib/openssh/sftp-server",
            "/usr/libexec/openssh/sftp-server",
            "/usr/libexec/sftp-server",
        ]
        .into_iter()
        .find(|p| Path::new(p).exists())
        .unwrap_or("internal-sftp");
        let (sshd, port, _log) = start_sshd(
            dir.path(),
            &authorized,
            &format!("Subsystem sftp {sftp_server}\n"),
        );
        let relay = Relay::start(port);
        let user = std::process::Command::new("id")
            .arg("-un")
            .output()
            .unwrap();
        let session = Session {
            name: "sftp".into(),
            host: "127.0.0.1".into(),
            port: relay.port,
            username: String::from_utf8_lossy(&user.stdout).trim().to_string(),
            auth: AuthMethod::Key,
            key_path: key.path.display().to_string(),
            ..Default::default()
        };
        Some(Self {
            endpoint: Endpoint::direct(session, Credentials::default()),
            dir,
            relay,
            _sshd: sshd,
            _serial: serial,
        })
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }
}

/// Espera a que se cumpla algo, mirándolo cada poco (nunca a un tiempo
/// fijo).
fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(value) = look() {
            return value;
        }
        assert!(Instant::now() < deadline, "no llegó a pasar: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn append(path: &Path, text: &str) {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    file.write_all(text.as_bytes()).unwrap();
    file.flush().unwrap();
}

#[test]
fn following_a_file_survives_a_cut_and_carries_on_where_it_was() {
    let Some(env) = Env::start() else {
        return;
    };
    let log = env.path().join("servicio.log");
    append(&log, "la primera línea\n");

    let rt = tokio::runtime::Runtime::new().unwrap();
    let buffer = Arc::new(Mutex::new(Buffer::new(follow::DEFAULT_LINES)));
    let stop = Arc::new(AtomicBool::new(false));
    let timing = Timing {
        poll: Duration::from_millis(100),
        retries: vec![Duration::from_millis(200)],
    };
    let source = follow::RemoteSource::new(
        log.display().to_string(),
        Box::new(env.endpoint.clone()),
        prompter(answers(true, &[])),
    );
    let task = {
        let (buffer, stop) = (buffer.clone(), stop.clone());
        rt.spawn(async move {
            let emit = move |event: FollowEvent| {
                let mut buffer = buffer.lock().unwrap();
                match event {
                    FollowEvent::Text(text) => buffer.push_text(&text),
                    FollowEvent::Note(text) | FollowEvent::Restart(text) => buffer.note(text),
                    FollowEvent::Closed(_) => {}
                }
                true
            };
            follow::follow(source, follow::TAIL_BYTES, &timing, &stop, &emit).await;
        })
    };
    let lines = || -> Vec<String> {
        buffer
            .lock()
            .unwrap()
            .lines()
            .iter()
            .map(|line| line.text.clone())
            .collect()
    };
    let has = |needle: &'static str| {
        until(needle, || {
            lines()
                .iter()
                .any(|line| line.contains(needle))
                .then_some(())
        })
    };

    // Lo que ya había y lo que otro proceso va escribiendo.
    has("la primera línea");
    append(&log, "mientras tanto\n");
    has("mientras tanto");

    // Se cae la conexión: se dice en la propia ventana.
    env.relay.cut();
    has("Se ha perdido la conexión");
    // Y el fichero sigue creciendo mientras no hay conexión.
    append(&log, "durante el corte\n");
    env.relay.restore();
    has("Conexión recuperada");
    has("durante el corte");
    append(&log, "después del corte\n");
    has("después del corte");

    // Nada se ha repetido ni se ha perdido por el camino.
    let seen = lines();
    let from_file: Vec<&String> = seen
        .iter()
        .filter(|line| !line.starts_with("Se ha") && !line.starts_with("Conexión"))
        .collect();
    assert_eq!(
        from_file,
        [
            "la primera línea",
            "mientras tanto",
            "durante el corte",
            "después del corte"
        ],
        "{seen:?}"
    );
    assert_eq!(buffer.lock().unwrap().received(), 4);

    stop.store(true, Ordering::Relaxed);
    rt.block_on(async {
        let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
    });
}

/// Ejecuta una pasada de la tarea como lo hace la aplicación: una conexión
/// propia, el recorrido de las dos carpetas y el plan de sincronización.
fn run_task(rt: &tokio::runtime::Runtime, endpoint: &Endpoint, task: &CopyTask) -> SyncSummary {
    let client: SftpClient = godremote::sftp::spawn(
        rt.handle(),
        SftpSource::Connect(Box::new(endpoint.clone())),
        prompter(answers(true, &[])),
    );
    let local = PathBuf::from(&task.local);
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut summary = SyncSummary::default();
    loop {
        let event = client
            .events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("la copia no terminó a tiempo");
        match event {
            SftpEvent::Ready { .. } => {
                client
                    .cmd
                    .send(SftpCmd::SyncScan {
                        id: 1,
                        local: local.clone(),
                        remote: task.remote.clone(),
                    })
                    .unwrap();
            }
            SftpEvent::SyncScanned { result, .. } => {
                let scan = result.expect("se recorrieron las dos carpetas");
                let items: Vec<SyncItem> = plan_sync(&scan, task.direction.mode(), task.delete);
                summary = SyncSummary::of(&items);
                if summary.nothing_to_do() {
                    return summary;
                }
                client
                    .cmd
                    .send(SftpCmd::Sync {
                        id: 2,
                        local: local.clone(),
                        remote: task.remote.clone(),
                        items,
                    })
                    .unwrap();
            }
            SftpEvent::TransferFinished { error, stats, .. } => {
                assert_eq!(error, None);
                assert_eq!(stats.failed, 0);
                return summary;
            }
            SftpEvent::Closed(error) => panic!("conexión cerrada: {error:?}"),
            _ => {}
        }
    }
}

#[test]
fn a_scheduled_copy_leaves_the_files_where_they_should() {
    let Some(env) = Env::start() else {
        return;
    };
    let remote = env.path().join("origen");
    let local = env.path().join("destino");
    std::fs::create_dir_all(remote.join("sub")).unwrap();
    std::fs::create_dir_all(&local).unwrap();
    std::fs::write(remote.join("uno.txt"), "uno\n").unwrap();
    std::fs::write(remote.join("sub/dos.txt"), "dos\n").unwrap();
    // En el destino hay algo que ya no está en el origen.
    std::fs::write(local.join("viejo.txt"), "sobra\n").unwrap();

    let mut task = CopyTask {
        name: "nocturna".into(),
        host: Some(uuid::Uuid::new_v4()),
        remote: remote.display().to_string(),
        local: local.display().to_string(),
        direction: Direction::Download,
        delete: false,
        every: 60,
        ..CopyTask::new()
    };
    assert_eq!(task.problem(), None);
    // Nunca ejecutada: le toca.
    assert!(task.due(chrono::Local::now().timestamp()));

    let rt = tokio::runtime::Runtime::new().unwrap();
    let summary = run_task(&rt, &env.endpoint, &task);
    assert_eq!((summary.download, summary.delete_files), (2, 0));
    assert_eq!(
        std::fs::read_to_string(local.join("uno.txt")).unwrap(),
        "uno\n"
    );
    assert_eq!(
        std::fs::read_to_string(local.join("sub/dos.txt")).unwrap(),
        "dos\n"
    );
    // Sin «borrar lo que sobra», lo que ya estaba se queda.
    assert!(local.join("viejo.txt").exists());

    // Tras la pasada, hasta dentro de una hora no le vuelve a tocar.
    let now = chrono::Local::now().timestamp();
    task.last = Some(now);
    assert!(!task.due(now + 59 * 60));
    assert!(task.due(now + 60 * 60));

    // Nada que copiar la segunda vez.
    let again = run_task(&rt, &env.endpoint, &task);
    assert!(again.nothing_to_do(), "{again:?}");

    // Con «borrar lo que sobra», el sobrante del destino se va.
    task.delete = true;
    let cleaned = run_task(&rt, &env.endpoint, &task);
    assert_eq!(cleaned.delete_files, 1);
    assert!(!local.join("viejo.txt").exists());
    assert!(local.join("uno.txt").exists());
}
