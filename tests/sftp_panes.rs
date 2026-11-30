//! El explorador con un servidor en cada panel, por debajo de la vista: la
//! conexión del panel izquierdo (otro equipo) navega como la de la derecha,
//! y pasar algo de un panel al otro es copiar de un servidor a otro a
//! través de este equipo, sobre el sistema de ficheros que presta la tarea
//! del otro panel (`SftpCmd::ShareFs`). Con dos `sshd` reales y, en la
//! edición completa, un vsftpd (SFTP ⇄ FTP y FTP ⇄ FTP).
//!
//! Se omiten si no hay `sshd` (o vsftpd) o no se ejecutan como root. Todos
//! los «servidores» son esta misma máquina, en carpetas distintas: lo que
//! se copia se comprueba mirando directamente el disco.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use common::{Killed, answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::sftp::{
    self, ConflictAnswer, ConflictChoice, OnConflict, RemoteEntry, RemoteTarget, SftpClient,
    SftpCmd, SftpEvent, SftpSource, TransferStats,
};
use godremote::ssh::{Credentials, Endpoint};

/// Cada prueba arranca sus servidores y fija variables de entorno: van de
/// una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
/// Carpeta de datos de estas pruebas (huellas aceptadas).
static HOME: OnceLock<tempfile::TempDir> = OnceLock::new();

/// Un panel: su conexión y lo que ha llegado de ella sin mirar.
struct Pane {
    client: SftpClient,
    name: &'static str,
}

/// Resultado de una copia.
#[derive(Debug)]
struct Finished {
    error: Option<String>,
    stats: TransferStats,
    asked: Vec<String>,
    failures: Vec<(String, String)>,
}

impl Finished {
    fn ok(self) -> Self {
        assert!(self.error.is_none(), "{:?}", self.error);
        assert!(self.failures.is_empty(), "{:?}", self.failures);
        self
    }
}

impl Pane {
    fn wait<T>(&self, mut pick: impl FnMut(SftpEvent) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            match self
                .client
                .events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(SftpEvent::Error(e)) => panic!("error en {}: {e}", self.name),
                Ok(SftpEvent::Closed(e)) => panic!("{} cerrado: {e:?}", self.name),
                Ok(ev) => {
                    if let Some(v) = pick(ev) {
                        return v;
                    }
                }
                Err(_) => panic!("tiempo de espera agotado en {}", self.name),
            }
        }
    }

    fn ready(&self) -> String {
        self.wait(|ev| match ev {
            SftpEvent::Ready { home } => Some(home),
            _ => None,
        })
    }

    /// Navegar: el contenido de una carpeta.
    fn list(&self, path: &str) -> (String, Vec<RemoteEntry>) {
        self.client.cmd.send(SftpCmd::List(path.into())).unwrap();
        self.wait(|ev| match ev {
            SftpEvent::Listing { path, entries } => Some((path, entries)),
            _ => None,
        })
    }

    /// El sistema de ficheros de este panel, prestado para copiar en él.
    fn share(&self) -> RemoteTarget {
        let (reply, fs) = tokio::sync::oneshot::channel();
        self.client.cmd.send(SftpCmd::ShareFs(reply)).unwrap();
        RemoteTarget::Fs(fs)
    }

    /// Copia `sources` de este panel a la carpeta `dest` del otro.
    fn copy_to(&self, other: &Pane, id: u64, sources: &[&Path], dest: &Path) {
        self.client
            .cmd
            .send(SftpCmd::CopyRemote {
                id,
                sources: sources.iter().map(|p| p.display().to_string()).collect(),
                target: other.share(),
                dest_dir: dest.display().to_string(),
                host: other.name.into(),
                on_conflict: OnConflict::Ask,
            })
            .unwrap();
    }

    /// Espera el final de la copia `id`, contestando a sus preguntas.
    fn finish(
        &self,
        id: u64,
        mut answer: impl FnMut(&sftp::Conflict) -> ConflictAnswer,
    ) -> Finished {
        let mut asked = vec![];
        let mut failures = vec![];
        let (error, stats) = self.wait(|ev| match ev {
            SftpEvent::Conflict(conflict) if conflict.id == id => {
                asked.push(conflict.path.clone());
                let reply = answer(&conflict);
                conflict.reply.send(reply).unwrap();
                None
            }
            SftpEvent::FileFailed {
                id: of,
                path,
                error,
            } if of == id => {
                failures.push((path, error));
                None
            }
            SftpEvent::TransferFinished {
                id: of,
                error,
                stats,
            } if of == id => Some((error, stats)),
            _ => None,
        });
        Finished {
            error,
            stats,
            asked,
            failures,
        }
    }
}

/// Un `sshd` de usar y tirar.
struct Server {
    endpoint: Endpoint,
    _sshd: Killed,
}

struct Env {
    rt: tokio::runtime::Runtime,
    dir: tempfile::TempDir,
    servers: Vec<Server>,
    _serial: MutexGuard<'static, ()>,
}

fn sftp_server() -> &'static str {
    [
        "/usr/lib/openssh/sftp-server",
        "/usr/libexec/openssh/sftp-server",
        "/usr/libexec/sftp-server",
    ]
    .into_iter()
    .find(|p| Path::new(p).exists())
    .unwrap_or("internal-sftp")
}

fn user() -> String {
    let out = std::process::Command::new("id")
        .arg("-un")
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

impl Env {
    /// Dos `sshd` (los equipos de los dos paneles).
    fn start() -> Option<Self> {
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        if find_program("sshd").is_none() || !is_root() {
            eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
            return None;
        }
        let home = HOME.get_or_init(|| tempfile::tempdir().unwrap());
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: las pruebas van de una en una y esta aún no ha creado hilos.
        unsafe {
            std::env::set_var("GODREMOTE_HOME", home.path());
            std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts"));
        }
        let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
        let authorized = dir.path().join("authorized_keys");
        std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
        let mut servers = vec![];
        for name in ["derecha", "izquierda"] {
            let sshd_dir = dir.path().join(format!("sshd-{name}"));
            std::fs::create_dir_all(&sshd_dir).unwrap();
            let extra = format!("Subsystem sftp {}\n", sftp_server());
            let (sshd, port, _log) = start_sshd(&sshd_dir, &authorized, &extra);
            let session = Session {
                name: name.into(),
                host: "127.0.0.1".into(),
                port,
                username: user(),
                auth: AuthMethod::Key,
                key_path: key.path.display().to_string(),
                ..Default::default()
            };
            servers.push(Server {
                endpoint: Endpoint::direct(session, Credentials::default()),
                _sshd: sshd,
            });
        }
        Some(Self {
            rt: tokio::runtime::Runtime::new().unwrap(),
            dir,
            servers,
            _serial: serial,
        })
    }

    /// La conexión SFTP de un panel con el servidor `index`.
    fn sftp(&self, index: usize, name: &'static str) -> Pane {
        let client = sftp::spawn(
            self.rt.handle(),
            SftpSource::Connect(Box::new(self.servers[index].endpoint.clone())),
            prompter(answers(true, &[])),
        );
        let pane = Pane { client, name };
        pane.ready();
        pane
    }

    fn folder(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len as u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect()
}

fn write(path: &Path, content: impl AsRef<[u8]>) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// Todo lo que hay por debajo de una carpeta: los ficheros y, acabadas en
/// `/`, las carpetas.
fn listing(root: &Path) -> Vec<String> {
    let mut found = vec![];
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let rel = entry
                .path()
                .strip_prefix(root)
                .unwrap()
                .display()
                .to_string();
            if entry.file_type().unwrap().is_dir() {
                stack.push(entry.path());
                found.push(format!("{rel}/"));
            } else {
                found.push(rel);
            }
        }
    }
    found.sort();
    found
}

/// Un árbol con subcarpetas, espacios y eñes, y un fichero grande.
fn sample(root: &Path, big: &[u8]) -> (PathBuf, PathBuf) {
    write(&root.join("grande con espacios.bin"), big);
    let tree = root.join("año 2026");
    write(&tree.join("informe final.txt"), "informe");
    write(&tree.join("ñandú/más hondo/f.txt"), "f");
    write(&tree.join("ñandú/notas ünïcödé.md"), "ñ");
    std::fs::create_dir_all(tree.join("vacía")).unwrap();
    (root.join("grande con espacios.bin"), tree)
}

const COPIED: [&str; 8] = [
    "año 2026/",
    "año 2026/informe final.txt",
    "año 2026/vacía/",
    "año 2026/ñandú/",
    "año 2026/ñandú/más hondo/",
    "año 2026/ñandú/más hondo/f.txt",
    "año 2026/ñandú/notas ünïcödé.md",
    "grande con espacios.bin",
];

#[test]
fn the_left_pane_browses_another_server_and_copies_both_ways() {
    let Some(env) = Env::start() else {
        return;
    };
    let right = env.sftp(0, "derecha");
    let left = env.sftp(1, "izquierda");

    // El panel izquierdo navega su servidor como el de la derecha.
    let origin = env.folder("en la izquierda");
    let big = pattern(12_000_000);
    let (file, tree) = sample(&origin, &big);
    let (path, entries) = left.list(&origin.display().to_string());
    assert_eq!(path, origin.display().to_string());
    let mut names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["año 2026", "grande con espacios.bin"]);
    let (_, inside) = left.list(&tree.display().to_string());
    assert!(inside.iter().any(|e| e.name == "ñandú" && e.is_dir));

    // De la izquierda a la derecha: la copia la hace la conexión de la
    // izquierda, sobre lo que le presta la de la derecha.
    let dest = env.folder("en la derecha");
    left.copy_to(&right, 1, &[&file, &tree], &dest);
    let done = left.finish(1, |_| panic!("no hay nada que choque")).ok();
    assert_eq!(done.stats.copied, 4);
    assert_eq!(done.stats.bytes, big.len() as u64 + 7 + 1 + 2);
    assert_eq!(listing(&dest), COPIED);
    assert!(std::fs::read(dest.join("grande con espacios.bin")).unwrap() == big);
    assert_eq!(
        std::fs::read_to_string(dest.join("año 2026/ñandú/notas ünïcödé.md")).unwrap(),
        "ñ"
    );

    // Y de la derecha a la izquierda, a otra carpeta.
    let back = env.folder("de vuelta");
    right.copy_to(
        &left,
        2,
        &[
            &dest.join("grande con espacios.bin"),
            &dest.join("año 2026"),
        ],
        &back,
    );
    let done = right.finish(2, |_| panic!("no hay nada que choque")).ok();
    assert_eq!(done.stats.copied, 4);
    assert_eq!(listing(&back), COPIED);
    assert!(std::fs::read(back.join("grande con espacios.bin")).unwrap() == big);

    // Otra vez: se pregunta por lo que ya está («omitir todos», una vez).
    right.copy_to(&left, 3, &[&dest.join("año 2026")], &back);
    let done = right
        .finish(3, |_| ConflictAnswer {
            choice: ConflictChoice::Skip,
            all: true,
        })
        .ok();
    assert_eq!(done.asked.len(), 1, "{:?}", done.asked);
    assert!(done.asked[0].starts_with("izquierda:"), "{:?}", done.asked);
    assert_eq!((done.stats.copied, done.stats.skipped), (0, 3));

    // Las dos conexiones siguen navegando.
    assert_eq!(left.list(&back.display().to_string()).1.len(), 2);
    assert_eq!(right.list(&dest.display().to_string()).1.len(), 2);
}

#[test]
fn a_cancelled_copy_between_panes_resumes_where_it_stopped() {
    let Some(env) = Env::start() else {
        return;
    };
    let right = env.sftp(0, "derecha");
    let left = env.sftp(1, "izquierda");
    let origin = env.folder("origen");
    let big = pattern(48_000_000);
    write(&origin.join("grande.bin"), &big);
    let dest = env.folder("destino");
    let copied = dest.join("grande.bin");

    // Se cancela en cuanto se ve progreso.
    right.copy_to(&left, 1, &[&origin.join("grande.bin")], &dest);
    let mut cancelled = false;
    let error = right.wait(|ev| match ev {
        SftpEvent::Progress { id: 1, done, .. } if done > 0 && !cancelled => {
            right.client.cmd.send(SftpCmd::Cancel(1)).unwrap();
            cancelled = true;
            None
        }
        SftpEvent::TransferFinished { id: 1, error, .. } => Some(error),
        _ => None,
    });
    match error {
        Some(e) => assert!(e.contains("Cancelado"), "{e}"),
        None => {
            // Con la máquina muy desocupada puede acabar antes de que llegue
            // la cancelación: se deja a medias a mano.
            eprintln!("AVISO: la copia terminó antes de cancelarla; se recorta el destino");
            std::fs::OpenOptions::new()
                .write(true)
                .open(&copied)
                .unwrap()
                .set_len(10_000_000)
                .unwrap();
        }
    }
    let partial = std::fs::metadata(&copied).map_or(0, |m| m.len());
    assert!(partial < big.len() as u64);
    let start = std::fs::read(&copied).unwrap_or_default();
    assert!(start[..] == big[..start.len()]);

    // Al repetirla, «Reanudar» envía solo lo que falta.
    right.copy_to(&left, 2, &[&origin.join("grande.bin")], &dest);
    let done = right
        .finish(2, |conflict| {
            assert_eq!(conflict.can_resume(), partial > 0);
            ConflictAnswer {
                choice: ConflictChoice::Resume,
                all: false,
            }
        })
        .ok();
    assert!(std::fs::read(&copied).unwrap() == big);
    if partial > 0 {
        assert_eq!(done.stats.resumed, 1);
        assert_eq!(done.stats.bytes, big.len() as u64 - partial);
    }
}

/// SFTP ⇄ FTP y FTP ⇄ FTP: solo en la edición completa, que tiene FTP.
#[cfg(feature = "ftp")]
mod ftp {
    use super::*;
    use common::vsftpd::{Ftpd, Mode, PASSWORD};

    fn ftp_pane(env: &Env, ftpd: &Ftpd, name: &'static str) -> Pane {
        let client = godremote::ftp::spawn(
            env.rt.handle(),
            ftpd.session(),
            Some(PASSWORD.to_string()),
            None,
            prompter(answers(true, &[])),
        );
        let pane = Pane { client, name };
        pane.ready();
        pane
    }

    #[test]
    fn sftp_and_ftp_panes_copy_to_each_other() {
        let Some(env) = Env::start() else {
            return;
        };
        let Some(ftpd) = Ftpd::start(Mode::Explicit) else {
            return;
        };
        let sftp = env.sftp(0, "sftp");
        let ftp = ftp_pane(&env, &ftpd, "ftp");
        let other_ftp = ftp_pane(&env, &ftpd, "otro-ftp");

        let origin = env.folder("origen");
        let big = pattern(3_000_000);
        let (file, tree) = sample(&origin, &big);

        // SFTP ➡ FTP.
        let on_ftp = ftpd.root.join("recibido");
        std::fs::create_dir_all(&on_ftp).unwrap();
        sftp.copy_to(&ftp, 1, &[&file, &tree], &on_ftp);
        let done = sftp.finish(1, |_| panic!("no hay nada que choque")).ok();
        assert_eq!(done.stats.copied, 4);
        assert_eq!(listing(&on_ftp), COPIED);
        assert!(std::fs::read(on_ftp.join("grande con espacios.bin")).unwrap() == big);
        // El panel FTP navega lo recibido.
        let (_, entries) = ftp.list(&on_ftp.join("año 2026").display().to_string());
        assert!(
            entries.iter().any(|e| e.name == "ñandú" && e.is_dir),
            "{entries:?}"
        );

        // FTP ➡ FTP (otro panel con el mismo servidor, otra carpeta).
        let again = ftpd.root.join("otra vez");
        std::fs::create_dir_all(&again).unwrap();
        ftp.copy_to(
            &other_ftp,
            2,
            &[
                &on_ftp.join("grande con espacios.bin"),
                &on_ftp.join("año 2026"),
            ],
            &again,
        );
        let done = ftp.finish(2, |_| panic!("no hay nada que choque")).ok();
        assert_eq!(done.stats.copied, 4);
        assert_eq!(listing(&again), COPIED);

        // FTP ➡ SFTP, y al repetirla se pregunta y se sustituye.
        let back = env.folder("de vuelta");
        ftp.copy_to(&sftp, 3, &[&again.join("año 2026")], &back);
        ftp.finish(3, |_| panic!("no hay nada que choque")).ok();
        assert_eq!(
            std::fs::read_to_string(back.join("año 2026/ñandú/más hondo/f.txt")).unwrap(),
            "f"
        );
        ftp.copy_to(&sftp, 4, &[&again.join("año 2026")], &back);
        let done = ftp
            .finish(4, |_| ConflictAnswer {
                choice: ConflictChoice::Replace,
                all: true,
            })
            .ok();
        assert_eq!(done.asked.len(), 1);
        assert_eq!(done.stats.copied, 3);

        // Cancelar una copia de FTP a SFTP la deja a medias, y se reanuda.
        let huge = pattern(40_000_000);
        write(&ftpd.root.join("enorme.bin"), &huge);
        let target = back.join("enorme.bin");
        ftp.copy_to(&sftp, 5, &[&ftpd.root.join("enorme.bin")], &back);
        let mut cancelled = false;
        let error = ftp.wait(|ev| match ev {
            SftpEvent::Progress { id: 5, done, .. } if done > 0 && !cancelled => {
                ftp.client.cmd.send(SftpCmd::Cancel(5)).unwrap();
                cancelled = true;
                None
            }
            SftpEvent::TransferFinished { id: 5, error, .. } => Some(error),
            _ => None,
        });
        if error.is_none() {
            eprintln!("AVISO: la copia terminó antes de cancelarla; se recorta el destino");
            std::fs::OpenOptions::new()
                .write(true)
                .open(&target)
                .unwrap()
                .set_len(10_000_000)
                .unwrap();
        }
        let partial = std::fs::metadata(&target).map_or(0, |m| m.len());
        ftp.copy_to(&sftp, 6, &[&ftpd.root.join("enorme.bin")], &back);
        let done = ftp
            .finish(6, |_| ConflictAnswer {
                choice: ConflictChoice::Resume,
                all: false,
            })
            .ok();
        assert!(std::fs::read(&target).unwrap() == huge);
        if partial > 0 {
            assert_eq!(done.stats.resumed, 1);
        }
    }
}
