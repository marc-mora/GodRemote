//! SFTP con dos (o más) `sshd` reales de OpenSSH: copiar de un servidor a
//! otro pasando por este equipo y comparar carpetas (también por contenido,
//! con `sha256sum` en el servidor).
//!
//! Se omiten si no hay `sshd` instalado o no se ejecutan como root. Todos
//! los «servidores» son esta misma máquina, en carpetas distintas: lo que
//! se copia se comprueba mirando directamente el disco.
#![cfg(unix)]

mod common;

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, UNIX_EPOCH};

use common::{Killed, answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::sftp::compare::{self, Category, Checksums, Content};
use godremote::sftp::{
    self, ConflictAnswer, ConflictChoice, OnConflict, RemoteTarget, SftpClient, SftpCmd, SftpEvent,
    SftpSource, SyncScan, TransferStats,
};
use godremote::ssh::{Credentials, Endpoint};

/// Cada prueba arranca sus `sshd` y fija `GODREMOTE_KNOWN_HOSTS`: van de
/// una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const OLD: u64 = 1_600_000_000;
const NEW: u64 = 1_700_000_000;

/// Un `sshd` de usar y tirar.
struct Server {
    endpoint: Endpoint,
    _sshd: Killed,
}

/// Dos servidores, A y B, con un cliente SFTP conectado a cada uno.
struct Env {
    rt: tokio::runtime::Runtime,
    a: SftpClient,
    b: SftpClient,
    server_b: Server,
    _server_a: Server,
    dir: tempfile::TempDir,
    key: PathBuf,
    authorized: PathBuf,
    next_id: u64,
    _serial: MutexGuard<'static, ()>,
}

/// Resultado de una copia.
#[derive(Debug)]
struct Finished {
    error: Option<String>,
    stats: TransferStats,
    /// Rutas por las que se preguntó (ya contestadas).
    asked: Vec<(String, u64, u64)>,
    failures: Vec<(String, String)>,
    progress: Option<(u64, u64)>,
}

impl Finished {
    fn ok(self) -> Self {
        assert!(self.error.is_none(), "{:?}", self.error);
        assert!(self.failures.is_empty(), "{:?}", self.failures);
        self
    }
}

fn wait<T>(client: &SftpClient, mut pick: impl FnMut(SftpEvent) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match client
            .events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            Ok(SftpEvent::Error(e)) => panic!("error SFTP: {e}"),
            Ok(SftpEvent::Closed(e)) => panic!("SFTP cerrado: {e:?}"),
            Ok(ev) => {
                if let Some(v) = pick(ev) {
                    return v;
                }
            }
            Err(_) => panic!("tiempo de espera agotado en SFTP"),
        }
    }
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

/// Arranca un `sshd` con su propia carpeta y la configuración que se le
/// añada (otro `Subsystem`, un `ForceCommand`…).
fn server(root: &Path, name: &str, key: &Path, authorized: &Path, extra: &str) -> Server {
    let dir = root.join(format!("sshd-{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    let extra = if extra.contains("Subsystem") {
        extra.to_string()
    } else {
        format!("Subsystem sftp {}\n{extra}", sftp_server())
    };
    let (sshd, port, _log) = start_sshd(&dir, authorized, &extra);
    let session = Session {
        name: name.into(),
        host: "127.0.0.1".into(),
        port,
        username: user(),
        auth: AuthMethod::Key,
        key_path: key.display().to_string(),
        ..Default::default()
    };
    Server {
        endpoint: Endpoint::direct(session, Credentials::default()),
        _sshd: sshd,
    }
}

fn connect(rt: &tokio::runtime::Runtime, endpoint: &Endpoint) -> SftpClient {
    let client = sftp::spawn(
        rt.handle(),
        SftpSource::Connect(Box::new(endpoint.clone())),
        prompter(answers(true, &[])),
    );
    wait(&client, |ev| {
        matches!(ev, SftpEvent::Ready { .. }).then_some(())
    });
    client
}

impl Env {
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
        let server_a = server(dir.path(), "a", &key.path, &authorized, "");
        let server_b = server(dir.path(), "b", &key.path, &authorized, "");
        let rt = tokio::runtime::Runtime::new().unwrap();
        let a = connect(&rt, &server_a.endpoint);
        let b = connect(&rt, &server_b.endpoint);
        Some(Self {
            rt,
            a,
            b,
            server_b,
            _server_a: server_a,
            key: key.path,
            authorized,
            dir,
            next_id: 1,
            _serial: serial,
        })
    }

    fn folder(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// La conexión de la «pestaña» B, como la presta su tarea.
    fn shared_b(&self) -> RemoteTarget {
        let (reply, handle) = tokio::sync::oneshot::channel();
        self.b.cmd.send(SftpCmd::Share(reply)).unwrap();
        RemoteTarget::Shared(handle)
    }

    /// Copia de A a B (por la conexión que se indique).
    fn copy(
        &mut self,
        sources: &[&Path],
        target: RemoteTarget,
        dest: &Path,
        on_conflict: OnConflict,
    ) -> u64 {
        let id = self.id();
        self.a
            .cmd
            .send(SftpCmd::CopyRemote {
                id,
                sources: sources.iter().map(|p| p.display().to_string()).collect(),
                target,
                dest_dir: dest.display().to_string(),
                host: "servidor-b".into(),
                on_conflict,
            })
            .unwrap();
        id
    }

    fn finish(
        &self,
        id: u64,
        mut answer: impl FnMut(&sftp::Conflict) -> Option<ConflictAnswer>,
    ) -> Finished {
        let mut asked = vec![];
        let mut failures = vec![];
        let mut progress = None;
        let (error, stats) = wait(&self.a, |ev| match ev {
            SftpEvent::Conflict(conflict) if conflict.id == id => {
                asked.push((
                    conflict.path.clone(),
                    conflict.source_size,
                    conflict.dest_size,
                ));
                if let Some(answer) = answer(&conflict) {
                    conflict.reply.send(answer).unwrap();
                }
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
            SftpEvent::Progress {
                id: of,
                done,
                total,
                ..
            } if of == id => {
                assert!(done <= total);
                progress = Some((done, total));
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
            progress,
        }
    }

    fn scan(&mut self, local: &Path, remote: &Path) -> SyncScan {
        let id = self.id();
        self.a
            .cmd
            .send(SftpCmd::SyncScan {
                id,
                local: local.to_path_buf(),
                remote: remote.display().to_string(),
            })
            .unwrap();
        wait(&self.a, |ev| match ev {
            SftpEvent::SyncScanned { id: of, result } if of == id => Some(result),
            _ => None,
        })
        .expect("comparación")
    }
}

/// Pide las sumas de unos ficheros a un cliente y espera el resultado.
fn checksums(
    client: &SftpClient,
    local: &Path,
    remote: &Path,
    files: Vec<(String, u64)>,
) -> Result<Checksums, String> {
    let id = 7_000;
    client
        .cmd
        .send(SftpCmd::Checksums {
            id,
            local: local.to_path_buf(),
            remote: remote.display().to_string(),
            files,
        })
        .unwrap();
    wait(client, |ev| match ev {
        SftpEvent::Checksummed { id: of, result } if of == id => Some(result),
        _ => None,
    })
}

fn reply(choice: ConflictChoice, all: bool) -> Option<ConflictAnswer> {
    Some(ConflictAnswer { choice, all })
}

fn write(path: &Path, content: impl AsRef<[u8]>, mtime: u64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(mtime))
        .unwrap();
}

fn text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len as u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect()
}

/// Todo lo que hay por debajo de una carpeta (sin seguir enlaces): los
/// ficheros y, acabadas en `/`, las carpetas.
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

#[test]
fn copies_a_big_file_and_a_tree_from_one_server_to_another() {
    let Some(mut env) = Env::start() else {
        return;
    };
    let origin = env.folder("origen");
    let outside = env.folder("fuera");
    write(&outside.join("secreto.txt"), "no copiar", OLD);
    let big = pattern(12_000_000);
    write(&origin.join("grande.bin"), &big, OLD);
    let tree = origin.join("árbol con espacios");
    write(&tree.join("informe final.txt"), "informe", OLD);
    write(&tree.join("año 2026/ñandú ünïcödé.txt"), "ñ", NEW);
    write(&tree.join("año 2026/hondo/más hondo/f.txt"), "f", OLD);
    std::fs::create_dir_all(tree.join("vacía")).unwrap();
    // Un enlace dentro de la carpeta no se sigue ni se copia.
    symlink(&outside, tree.join("enlace a fuera")).unwrap();
    symlink(outside.join("secreto.txt"), tree.join("enlace a fichero")).unwrap();

    // Sobre la conexión de la pestaña B.
    let dest = env.folder("destino");
    let target = env.shared_b();
    let id = env.copy(
        &[&origin.join("grande.bin"), &tree],
        target,
        &dest,
        OnConflict::Ask,
    );
    let done = env.finish(id, |_| panic!("no hay nada que choque")).ok();
    let total = big.len() as u64 + 7 + 2 + 1;
    assert_eq!(
        done.stats,
        TransferStats {
            bytes: total,
            copied: 4,
            ..Default::default()
        }
    );
    assert_eq!(done.progress, Some((total, total)));
    assert!(std::fs::read(dest.join("grande.bin")).unwrap() == big);
    assert_eq!(
        listing(&dest),
        [
            "grande.bin",
            "árbol con espacios/",
            "árbol con espacios/año 2026/",
            "árbol con espacios/año 2026/hondo/",
            "árbol con espacios/año 2026/hondo/más hondo/",
            "árbol con espacios/año 2026/hondo/más hondo/f.txt",
            "árbol con espacios/año 2026/ñandú ünïcödé.txt",
            "árbol con espacios/informe final.txt",
            "árbol con espacios/vacía/",
        ]
    );
    let copied = dest.join("árbol con espacios");
    assert_eq!(text(&copied.join("año 2026/ñandú ünïcödé.txt")), "ñ");
    assert_eq!(text(&copied.join("informe final.txt")), "informe");
    // Lo de fuera sigue igual y solo una vez.
    assert_eq!(listing(&outside), ["secreto.txt"]);

    // Y conectando por su cuenta a un equipo guardado.
    let dest2 = env.folder("destino-2");
    let target = RemoteTarget::Connect(Box::new(env.server_b.endpoint.clone()));
    let id = env.copy(&[&tree], target, &dest2, OnConflict::Ask);
    let done = env.finish(id, |_| panic!("no hay nada que choque")).ok();
    assert_eq!(done.stats.copied, 3);
    assert_eq!(listing(&dest2), listing(&dest)[1..]);

    // Copiar otra vez: se pregunta por cada fichero que ya está.
    let target = env.shared_b();
    let id = env.copy(&[&tree], target, &dest2, OnConflict::Ask);
    let done = env.finish(id, |_| reply(ConflictChoice::Skip, true)).ok();
    assert_eq!(done.asked.len(), 1, "«omitir todos» pregunta una sola vez");
    assert!(
        done.asked[0].0.starts_with("servidor-b:"),
        "{:?}",
        done.asked
    );
    assert_eq!((done.stats.skipped, done.stats.copied), (3, 0));
}

#[test]
fn cancelled_copy_resumes_where_it_stopped() {
    let Some(mut env) = Env::start() else {
        return;
    };
    let origin = env.folder("origen");
    let big = pattern(48_000_000);
    write(&origin.join("grande.bin"), &big, OLD);
    let dest = env.folder("destino");
    let copied = dest.join("grande.bin");

    // Se cancela en cuanto se ve progreso.
    let target = env.shared_b();
    let id = env.copy(
        &[&origin.join("grande.bin")],
        target,
        &dest,
        OnConflict::Ask,
    );
    let mut cancelled = false;
    let error = wait(&env.a, |ev| match ev {
        SftpEvent::Progress { id: of, done, .. } if of == id && done > 0 && !cancelled => {
            env.a.cmd.send(SftpCmd::Cancel(id)).unwrap();
            cancelled = true;
            None
        }
        SftpEvent::TransferFinished { id: of, error, .. } if of == id => Some(error),
        _ => None,
    });
    let partial = std::fs::metadata(&copied).map_or(0, |m| m.len());
    match error {
        Some(e) => {
            assert!(e.contains("Cancelado"), "{e}");
            assert!(partial < big.len() as u64);
        }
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
    // Lo que hay es el principio del origen, tal cual.
    let start = std::fs::read(&copied).unwrap_or_default();
    assert!(start[..] == big[..start.len()]);

    // Al repetirla, «Reanudar» envía solo lo que falta.
    let target = env.shared_b();
    let id = env.copy(
        &[&origin.join("grande.bin")],
        target,
        &dest,
        OnConflict::Ask,
    );
    let done = env
        .finish(id, |conflict| {
            assert_eq!(conflict.can_resume(), partial > 0);
            reply(ConflictChoice::Resume, false)
        })
        .ok();
    assert!(std::fs::read(&copied).unwrap() == big);
    if partial > 0 {
        assert_eq!(
            done.asked,
            [(
                format!("servidor-b:{}", copied.display()),
                big.len() as u64,
                partial
            )]
        );
        assert_eq!(
            done.stats,
            TransferStats {
                bytes: big.len() as u64 - partial,
                copied: 1,
                resumed: 1,
                ..Default::default()
            }
        );
    }
    // El progreso cuenta el fichero entero.
    assert_eq!(done.progress, Some((big.len() as u64, big.len() as u64)));

    // «Sustituir» lo escribe entero aunque sea igual.
    let target = env.shared_b();
    let id = env.copy(
        &[&origin.join("grande.bin")],
        target,
        &dest,
        OnConflict::Ask,
    );
    let done = env
        .finish(id, |_| reply(ConflictChoice::Replace, false))
        .ok();
    assert_eq!(done.stats.bytes, big.len() as u64);
}

#[test]
fn errors_are_reported_per_file_and_the_copy_goes_on() {
    let Some(mut env) = Env::start() else {
        return;
    };
    // Un tercer servidor que solo deja leer: cualquier escritura es un
    // «permiso denegado» de verdad (como root, los permisos del disco no
    // detienen a nadie).
    let read_only = server(
        env.dir.path(),
        "solo-lectura",
        &env.key,
        &env.authorized,
        &format!("Subsystem sftp {} -R\n", sftp_server()),
    );
    let origin = env.folder("origen");
    write(&origin.join("uno.txt"), "1", OLD);
    write(&origin.join("dos.txt"), "2", OLD);
    write(&origin.join("sub/tres.txt"), "3", OLD);
    let dest = env.folder("destino");
    std::fs::create_dir_all(dest.join("origen")).unwrap();

    let target = RemoteTarget::Connect(Box::new(read_only.endpoint.clone()));
    let id = env.copy(&[&origin], target, &dest, OnConflict::Ask);
    let done = env.finish(id, |_| panic!("no hay nada que choque"));
    // La copia en sí termina: lo que ha fallado se cuenta y se detalla.
    assert_eq!(done.error, None);
    assert_eq!(done.stats.copied, 0);
    assert_eq!(done.stats.failed, 3, "{:?}", done.failures);
    let mut failed: Vec<&str> = done
        .failures
        .iter()
        .map(|(path, _)| path.rsplit('/').next().unwrap())
        .collect();
    failed.sort();
    assert_eq!(failed, ["dos.txt", "sub", "uno.txt"]);
    for (_, error) in &done.failures {
        assert!(error.to_lowercase().contains("permission"), "{error}");
    }
    assert_eq!(listing(&dest), ["origen/"]);

    // Con un destino que sí deja escribir, el mismo árbol se copia entero.
    let target = env.shared_b();
    let id = env.copy(&[&origin], target, &dest, OnConflict::Ask);
    env.finish(id, |_| panic!("no hay nada que choque")).ok();
    assert_eq!(text(&dest.join("origen/sub/tres.txt")), "3");

    // Una carpeta de destino que no existe es un fallo de la copia entera.
    let target = env.shared_b();
    let id = env.copy(&[&origin], target, &dest.join("no-existe"), OnConflict::Ask);
    let done = env.finish(id, |_| None);
    assert!(done.error.is_some_and(|e| e.contains("no existe")));

    // Y si la pestaña de destino ya no está, también.
    let (reply_tx, gone) = tokio::sync::oneshot::channel();
    drop(reply_tx);
    let id = env.copy(
        &[&origin],
        RemoteTarget::Shared(gone),
        &dest,
        OnConflict::Ask,
    );
    let done = env.finish(id, |_| None);
    assert!(
        done.error
            .is_some_and(|e| e.contains("ya no está conectada"))
    );
    drop(read_only);
}

#[test]
fn copies_never_leave_the_destination_folder() {
    let Some(mut env) = Env::start() else {
        return;
    };
    let outside = env.folder("fuera");
    write(&outside.join("secreto.txt"), "no tocar", OLD);
    let origin = env.folder("origen");
    write(&origin.join("carpeta/normal.txt"), "normal", OLD);
    write(&origin.join("carpeta/sub/dentro.txt"), "dentro", OLD);
    write(&origin.join("carpeta/pisar.txt"), "pisaría el secreto", OLD);
    // Nombres que en el destino podrían ser otra ruta o no ser el mismo.
    write(&origin.join("carpeta/barra\\invertida.txt"), "\\", OLD);
    let raw = OsStr::from_bytes(b"no-utf8-\xff.txt");
    write(&origin.join("carpeta").join(raw), "x", OLD);

    let dest = env.folder("destino");
    // En el destino, una carpeta que es un enlace a otra parte y un
    // fichero que es un enlace al secreto.
    std::fs::create_dir_all(dest.join("carpeta")).unwrap();
    symlink(&outside, dest.join("carpeta/sub")).unwrap();
    symlink(outside.join("secreto.txt"), dest.join("carpeta/pisar.txt")).unwrap();

    let target = env.shared_b();
    let id = env.copy(
        &[&origin.join("carpeta")],
        target,
        &dest,
        OnConflict::Replace,
    );
    let done = env.finish(id, |_| panic!("con «sustituir» no se pregunta"));
    assert_eq!(done.error, None);
    let mut failed: Vec<String> = done
        .failures
        .iter()
        .map(|(path, _)| path.rsplit('/').next().unwrap().to_string())
        .collect();
    failed.sort();
    assert_eq!(
        failed,
        [
            "barra\\invertida.txt",
            "no-utf8-\u{fffd}.txt",
            "pisar.txt",
            "sub"
        ],
        "{:?}",
        done.failures
    );
    assert_eq!(done.stats.copied, 1);
    assert_eq!(text(&dest.join("carpeta/normal.txt")), "normal");
    // Nada ha pasado por los enlaces del destino.
    assert_eq!(listing(&outside), ["secreto.txt"]);
    assert_eq!(text(&outside.join("secreto.txt")), "no tocar");
    assert!(dest.join("carpeta/sub").is_symlink());
    assert!(dest.join("carpeta/pisar.txt").is_symlink());

    // Un origen que es «..» no se copia: su nombre saldría de la carpeta.
    let before = listing(&dest);
    let sneaky = PathBuf::from(format!("{}/carpeta/..", origin.display()));
    let target = env.shared_b();
    let id = env.copy(&[&sneaky], target, &dest, OnConflict::Replace);
    let done = env.finish(id, |_| panic!("no debía preguntar"));
    assert_eq!(done.error, None);
    assert_eq!(done.stats.failed, 1, "{:?}", done.failures);
    assert!(done.failures[0].1.contains("no se puede copiar"));
    assert_eq!(listing(&dest), before);
    assert_eq!(listing(&outside), ["secreto.txt"]);
}

#[test]
fn compares_folders_by_size_date_and_contents() {
    let Some(mut env) = Env::start() else {
        return;
    };
    let local = env.folder("local");
    let remote = env.folder("remoto");
    write(&local.join("igual.txt"), "igual", OLD);
    write(&remote.join("igual.txt"), "igual", OLD + 1);
    write(&local.join("solo aquí.txt"), "a", OLD);
    write(&remote.join("solo allí/ñ.txt"), "b", OLD);
    write(&local.join("tamaño.txt"), "corto", OLD);
    write(&remote.join("tamaño.txt"), "bastante más largo", OLD);
    // Mismo tamaño y distinta fecha, con el mismo contenido…
    write(&local.join("fecha.txt"), "mismo", NEW);
    write(&remote.join("fecha.txt"), "mismo", OLD);
    // …y mismo tamaño y fecha con distinto contenido: solo la suma lo ve.
    write(&local.join("contenido.txt"), "aaaa", OLD);
    write(&remote.join("contenido.txt"), "bbbb", OLD);
    write(&local.join("sub/con espacios.txt"), "z", OLD);
    write(&remote.join("sub/con espacios.txt"), "z", OLD);

    let scan = env.scan(&local, &remote);
    let mut items = compare::compare(&scan);
    let category = |items: &[compare::CompareItem], path: &str| {
        items
            .iter()
            .find(|i| i.path == path)
            .unwrap_or_else(|| panic!("falta {path}"))
            .category()
    };
    assert_eq!(category(&items, "igual.txt"), Category::Equal);
    assert_eq!(category(&items, "solo aquí.txt"), Category::OnlyLocal);
    assert_eq!(category(&items, "solo allí"), Category::OnlyRemote);
    assert_eq!(category(&items, "solo allí/ñ.txt"), Category::OnlyRemote);
    assert_eq!(category(&items, "tamaño.txt"), Category::Different);
    assert_eq!(category(&items, "fecha.txt"), Category::Different);
    // Por tamaño y fecha, iguales.
    assert_eq!(category(&items, "contenido.txt"), Category::Equal);

    // Con la suma: los del mismo tamaño en los dos lados.
    let (files, left_out) = compare::hash_candidates(&items);
    let names: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        names,
        [
            "contenido.txt",
            "fecha.txt",
            "igual.txt",
            "sub/con espacios.txt"
        ]
    );
    assert_eq!(left_out, 0);
    let sums = checksums(&env.a, &local, &remote, files).unwrap();
    assert_eq!(sums.remote_unavailable, None);
    assert_eq!((sums.local.len(), sums.remote.len()), (4, 4));
    // Las sumas son SHA-256 de verdad, aquí y en el servidor.
    let expected = |content: &str| {
        use sha2::Digest;
        let digest = sha2::Sha256::digest(content.as_bytes());
        digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    assert_eq!(sums.local["igual.txt"], Ok(expected("igual")));
    assert_eq!(sums.remote["igual.txt"], Ok(expected("igual")));
    assert_eq!(sums.remote["contenido.txt"], Ok(expected("bbbb")));
    assert_eq!(sums.remote["sub/con espacios.txt"], Ok(expected("z")));
    compare::apply_checksums(&mut items, &sums);
    let item = |path: &str| items.iter().find(|i| i.path == path).unwrap().clone();
    assert_eq!(item("contenido.txt").content, Content::Different);
    assert_eq!(item("contenido.txt").category(), Category::Different);
    assert_eq!(item("fecha.txt").content, Content::Same);
    assert_eq!(item("fecha.txt").category(), Category::Equal);
    assert_eq!(item("igual.txt").content, Content::Same);
    assert_eq!(item("sub/con espacios.txt").content, Content::Same);
    // Con distinto tamaño no hacía falta calcular nada.
    assert_eq!(item("tamaño.txt").content, Content::NotChecked);
}

#[test]
fn contents_cannot_be_compared_on_a_server_without_commands() {
    let Some(env) = Env::start() else {
        return;
    };
    // Un servidor que solo ofrece SFTP: cualquier orden arranca el propio
    // servidor SFTP en lugar de ejecutarse.
    let sftp_only = server(
        env.dir.path(),
        "solo-sftp",
        &env.key,
        &env.authorized,
        "ForceCommand internal-sftp\n",
    );
    let client = connect(&env.rt, &sftp_only.endpoint);
    let local = env.folder("local");
    let remote = env.folder("remoto");
    write(&local.join("a.txt"), "aaaa", OLD);
    write(&remote.join("a.txt"), "bbbb", OLD);
    let sums = checksums(&client, &local, &remote, vec![("a.txt".into(), 4)]).unwrap();
    // Aquí sí se ha calculado; allí no, y se dice por qué.
    assert!(sums.local["a.txt"].is_ok());
    assert!(sums.remote.is_empty());
    let why = sums.remote_unavailable.expect("el motivo");
    assert!(why.contains("sha256sum"), "{why}");
    drop(client);
    drop(sftp_only);
}

/// Lo que ha fallado al borrar varios elementos: cada uno con su motivo (y
/// los que sí se han podido borrar, contados).
fn removals(client: &SftpClient, id: u64) -> (u32, u32, Vec<(String, String)>) {
    let mut failures = vec![];
    let (done, failed) = wait(client, |ev| match ev {
        SftpEvent::FileFailed {
            id: of,
            path,
            error,
        } if of == id => {
            failures.push((path, error));
            None
        }
        SftpEvent::BatchFinished {
            id: of,
            done,
            failed,
        } if of == id => Some((done, failed)),
        _ => None,
    });
    (done, failed, failures)
}

#[test]
fn deleting_several_items_keeps_every_reason() {
    let Some(mut env) = Env::start() else {
        return;
    };
    let dir = env.folder("borrar");
    write(&dir.join("uno.txt"), "1", OLD);

    // Uno se borra; de los que no, llega el motivo de cada uno (y borrar no
    // se detiene en el primero).
    let id = env.id();
    env.a
        .cmd
        .send(SftpCmd::RemoveMany {
            id,
            paths: vec![
                (dir.join("uno.txt").display().to_string(), false),
                (dir.join("no-existe.txt").display().to_string(), false),
                (dir.join("tampoco").display().to_string(), true),
            ],
        })
        .unwrap();
    let (done, failed, failures) = removals(&env.a, id);
    assert_eq!((done, failed), (1, 2), "{failures:?}");
    assert_eq!(failures.len(), 2);
    for (path, error) in &failures {
        assert!(
            path.ends_with("no-existe.txt") || path.ends_with("tampoco"),
            "{path}"
        );
        assert!(!error.is_empty(), "{path}: sin motivo");
    }
    assert!(!dir.join("uno.txt").exists());

    // Una carpeta en la que no se puede escribir (un servidor que solo deja
    // leer: como root, los permisos del disco no detienen a nadie): fallan
    // todos y el motivo lo dice.
    let read_only = server(
        env.dir.path(),
        "solo-lectura",
        &env.key,
        &env.authorized,
        &format!("Subsystem sftp {} -R\n", sftp_server()),
    );
    let client = connect(&env.rt, &read_only.endpoint);
    write(&dir.join("dos.txt"), "2", OLD);
    write(&dir.join("tres.txt"), "3", OLD);
    let id = env.id();
    client
        .cmd
        .send(SftpCmd::RemoveMany {
            id,
            paths: vec![
                (dir.join("dos.txt").display().to_string(), false),
                (dir.join("tres.txt").display().to_string(), false),
            ],
        })
        .unwrap();
    let (done, failed, failures) = removals(&client, id);
    assert_eq!((done, failed), (0, 2), "{failures:?}");
    for (_, error) in &failures {
        assert!(error.to_lowercase().contains("permission"), "{error}");
    }
    assert!(dir.join("dos.txt").exists() && dir.join("tres.txt").exists());
    drop(read_only);
}
