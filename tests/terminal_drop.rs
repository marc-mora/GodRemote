//! Soltar ficheros sobre la pestaña de un terminal SSH, contra un `sshd`
//! real de OpenSSH.
//!
//! El arrastre del sistema (lo que egui recibe de la ventana) no se puede
//! simular desde una prueba de integración, así que se prueba la función
//! que recibe las rutas ya soltadas
//! ([`godremote::ui::term_drop::Uploads::start`]): la que crea la sesión
//! SFTP sobre la conexión que ya tiene el terminal y manda las subidas.
//! Lo de leer el arrastre está probado aparte en la propia aplicación.
//!
//! Se comprueba que lo soltado llega a la carpeta en la que está el
//! terminal, que se avisa de qué se subió y dónde, que una carpeta entera
//! se sube con su contenido, que un nombre hostil no ejecuta nada y que,
//! cuando no se sabe en qué carpeta está el terminal, se ofrece la de
//! inicio en lugar de adivinar.
//!
//! Se omiten si no se ejecuta como root o si faltan `sshd` o el
//! `sftp-server` de OpenSSH.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use common::{Killed, answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{self, Credentials, Endpoint, SshHandle};
use godremote::terminal::{TermBackend, TermInput, TerminalView};
use godremote::ui::term_drop::{Target, Uploads};

/// Cada prueba arranca su `sshd` y fija `GODREMOTE_KNOWN_HOSTS`: van de una
/// en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Identificador de la pestaña de la prueba (cualquiera sirve).
const TAB: u64 = 7;

struct Env {
    rt: tokio::runtime::Runtime,
    session: Session,
    dir: tempfile::TempDir,
    /// Carpeta a la que se sube (dentro de la temporal).
    remote: PathBuf,
    _sshd: Killed,
    _serial: std::sync::MutexGuard<'static, ()>,
}

impl Env {
    fn start() -> Option<Self> {
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        if !is_root() || find_program("sshd").is_none() {
            eprintln!("OMITIDA: hacen falta sshd y ejecutar como root");
            return None;
        }
        let Some(server) = godremote::sftp::sudo::SERVERS
            .iter()
            .copied()
            .find(|path| Path::new(path).exists())
        else {
            eprintln!("OMITIDA: no hay sftp-server de OpenSSH en este equipo");
            return None;
        };
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: las pruebas van de una en una y esta aún no ha creado hilos.
        unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
        let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
        let authorized = dir.path().join("authorized_keys");
        std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
        let (sshd, port, _log) = start_sshd(
            dir.path(),
            &authorized,
            &format!("Subsystem sftp {server}\n"),
        );
        let user = String::from_utf8_lossy(
            &std::process::Command::new("id")
                .arg("-un")
                .output()
                .unwrap()
                .stdout,
        )
        .trim()
        .to_string();
        let session = Session {
            name: "soltar".into(),
            host: "127.0.0.1".into(),
            port,
            username: user,
            auth: AuthMethod::Key,
            key_path: key.path.display().to_string(),
            ..Default::default()
        };
        let remote = dir.path().join("destino");
        std::fs::create_dir_all(&remote).unwrap();
        Some(Self {
            rt: tokio::runtime::Runtime::new().unwrap(),
            session,
            dir,
            remote,
            _sshd: sshd,
            _serial: serial,
        })
    }

    /// Un terminal conectado, y la conexión SSH que comparte con la subida.
    fn terminal(&self) -> (TerminalView, SshHandle) {
        let backend: TermBackend = ssh::spawn_shell(
            self.rt.handle(),
            Endpoint::direct(self.session.clone(), Credentials::default()),
            prompter(answers(true, &[])),
            100,
            30,
        );
        let mut view = TerminalView::new(backend);
        // La misma conexión que usa el terminal: la subida va por ella, no
        // por otra.
        wait(&mut view, "la conexión SSH", |v| {
            v.is_connected() && v.ssh.is_some() && !v.contents().trim().is_empty()
        });
        let handle = view.ssh.clone().unwrap();
        (view, handle)
    }

    /// Un fichero local para soltar.
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

fn wait(view: &mut TerminalView, what: &str, mut done: impl FnMut(&mut TerminalView) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        view.poll();
        if done(view) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "no ha ocurrido: {what}\n--- pantalla ---\n{}",
            view.contents()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Atiende las subidas hasta que se cumpla algo, devolviendo los avisos.
fn wait_uploads(
    uploads: &mut Uploads,
    what: &str,
    mut done: impl FnMut(&Uploads) -> bool,
) -> Vec<(String, bool)> {
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut said = vec![];
    loop {
        said.extend(uploads.poll());
        if done(uploads) {
            return said;
        }
        assert!(
            Instant::now() < deadline,
            "no ha ocurrido: {what} ({said:?})"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Lo que se sube en una prueba: las rutas, a ese destino.
fn drop_on_tab(
    env: &Env,
    uploads: &mut Uploads,
    handle: &SshHandle,
    paths: &[&Path],
    target: &Target,
) {
    uploads.start(
        TAB,
        handle,
        env.rt.handle(),
        &prompter(answers(true, &[])),
        paths.iter().map(|p| p.to_path_buf()).collect(),
        target,
    );
}

#[test]
fn what_is_dropped_goes_to_the_folder_the_terminal_is_in() {
    let Some(env) = Env::start() else { return };
    let (mut view, handle) = env.terminal();
    // El terminal dice en qué carpeta está (OSC 7), como lo haría la shell
    // con la integración puesta.
    let dir = env.remote.display().to_string();
    view.apply_input(&TermInput::Bytes(
        format!("printf '\\033]7;file://%s%s\\007' \"$(hostname)\" '{dir}'\r").into_bytes(),
    ));
    wait(&mut view, "que el terminal diga su carpeta", |v| {
        v.working_dir().as_deref() == Some(dir.as_str())
    });
    let target = Target::Dir(view.working_dir().unwrap());

    let file = env.file("informe.pdf", "unas cuantas letras");
    // Y una carpeta con un nombre hostil dentro: nada de eso se ejecuta,
    // porque la subida va por el protocolo, no por una shell.
    let folder = env.dir.path().join("carpeta");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("aqui-$(touch MARCA)-no"), "hostil").unwrap();

    let mut uploads = Uploads::default();
    drop_on_tab(
        &env,
        &mut uploads,
        &handle,
        &[file.as_path(), folder.as_path()],
        &target,
    );
    let said = wait_uploads(&mut uploads, "que terminen las subidas", |u| !u.busy(TAB));

    // Han llegado, y se ha dicho qué y dónde.
    let there = env.remote.join("informe.pdf");
    assert_eq!(
        std::fs::read_to_string(&there).unwrap(),
        "unas cuantas letras"
    );
    assert_eq!(
        std::fs::read_to_string(env.remote.join("carpeta/aqui-$(touch MARCA)-no")).unwrap(),
        "hostil"
    );
    assert!(
        !env.dir.path().join("MARCA").exists(),
        "se ha ejecutado algo"
    );
    assert!(!env.remote.join("MARCA").exists(), "se ha ejecutado algo");
    let notices = said
        .iter()
        .filter(|(_, is_error)| !*is_error)
        .map(|(text, _)| text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(notices.contains("informe.pdf"), "{said:?}");
    assert!(notices.contains(&dir), "{said:?}");
    assert!(
        said.iter().all(|(_, is_error)| !*is_error),
        "ha fallado algo: {said:?}"
    );
}

#[test]
fn without_knowing_the_folder_the_home_one_is_offered() {
    let Some(env) = Env::start() else { return };
    let (_view, handle) = env.terminal();
    // Aquí la shell sí dice en qué carpeta está (bash lo pone en el título
    // de la ventana), así que se hace como si no lo dijera: es lo que
    // decide la aplicación al leer `working_dir`.

    let file = env.file("suelto.txt", "hola");
    let mut uploads = Uploads::default();
    drop_on_tab(
        &env,
        &mut uploads,
        &handle,
        &[file.as_path()],
        &Target::Unknown,
    );
    // No se adivina: se espera a saber la carpeta de inicio y se ofrece.
    let home = wait_uploads(&mut uploads, "que se ofrezca la carpeta de inicio", |u| {
        u.asking_home(TAB).is_some()
    });
    assert!(home.is_empty(), "{home:?}");
    let (home, count) = uploads.asking_home(TAB).unwrap();
    assert_eq!(count, 1);
    assert!(home.starts_with('/'), "{home}");

    // (De una ejecución anterior no queda nada.)
    let there = Path::new(&home).join("suelto.txt");
    let _ = std::fs::remove_file(&there);

    // Si se dice que no, no se sube nada.
    uploads.answer_home(TAB, false);
    assert!(uploads.asking_home(TAB).is_none());
    assert!(!uploads.busy(TAB));
    assert!(!there.exists());

    // Y si se dice que sí, va a la carpeta de inicio.
    drop_on_tab(
        &env,
        &mut uploads,
        &handle,
        &[file.as_path()],
        &Target::Unknown,
    );
    wait_uploads(&mut uploads, "que se ofrezca otra vez", |u| {
        u.asking_home(TAB).is_some()
    });
    uploads.answer_home(TAB, true);
    let said = wait_uploads(&mut uploads, "que termine la subida", |u| !u.busy(TAB));
    assert_eq!(std::fs::read_to_string(&there).unwrap(), "hola", "{said:?}");
    let _ = std::fs::remove_file(&there);
    assert!(
        said.iter().all(|(_, is_error)| !*is_error),
        "ha fallado algo: {said:?}"
    );
}
