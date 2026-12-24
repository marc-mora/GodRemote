//! «⬆ Elevar a root» en el terminal, contra un `sshd` real de OpenSSH.
//!
//! Se entra con un usuario de usar y tirar y se eleva a root por la misma
//! sesión: sin contraseña (`NOPASSWD`), con contraseña (que la prueba
//! contesta como lo haría el usuario), con una contraseña que no vale y sin
//! derecho a usar sudo. Se comprueba además que la contraseña no aparece en
//! lo que se ve del terminal.
//!
//! Se omiten si no se ejecuta como root o si faltan `sshd`, `sudo`,
//! `useradd` o `chpasswd`.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use common::{Killed, answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{self, Credentials, Endpoint};
use godremote::terminal::root::Shown;
use godremote::terminal::{TermBackend, TermInput, TerminalView};

/// Cada prueba arranca su `sshd` y fija `GODREMOTE_KNOWN_HOSTS`: van de una
/// en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const PASSWORD: &str = "clave-de-root-de-prueba";

/// Un usuario de usar y tirar, con su contraseña y sus derechos de sudo.
struct TestUser {
    name: String,
}

impl TestUser {
    fn create(name: &str) -> Option<Self> {
        let useradd = find_program("useradd")?;
        let ok = std::process::Command::new(useradd)
            .args(["-m", "-s", "/bin/sh", name])
            .status()
            .ok()?
            .success();
        if !ok {
            return None;
        }
        let mut child = std::process::Command::new("chpasswd")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .ok()?;
        {
            use std::io::Write;
            let stdin = child.stdin.as_mut()?;
            stdin
                .write_all(format!("{name}:{PASSWORD}\n").as_bytes())
                .ok()?;
        }
        child.wait().ok()?;
        Some(Self {
            name: name.to_string(),
        })
    }

    fn sudoers(&self) -> PathBuf {
        PathBuf::from(format!("/etc/sudoers.d/{}", self.name))
    }

    fn allow_sudo(&self, password: bool) {
        let rule = if password {
            format!("{} ALL=(ALL:ALL) ALL\n", self.name)
        } else {
            format!("{} ALL=(ALL:ALL) NOPASSWD: ALL\n", self.name)
        };
        self.write_rules(&rule);
    }

    /// Sudo pide la contraseña y la espera esos minutos.
    fn sudo_waits(&self, minutes: &str) {
        let name = &self.name;
        self.write_rules(&format!(
            "{name} ALL=(ALL:ALL) ALL\nDefaults:{name} passwd_timeout={minutes}\n"
        ));
    }

    fn write_rules(&self, rules: &str) {
        let path = self.sudoers();
        std::fs::write(&path, rules).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o440)).unwrap();
    }

    fn deny_sudo(&self) {
        let _ = std::fs::remove_file(self.sudoers());
    }
}

impl Drop for TestUser {
    fn drop(&mut self) {
        self.deny_sudo();
        if let Some(userdel) = find_program("userdel") {
            let _ = std::process::Command::new(userdel)
                .args(["-r", &self.name])
                .status();
        }
    }
}

struct Env {
    rt: tokio::runtime::Runtime,
    session: Session,
    user: TestUser,
    _dir: tempfile::TempDir,
    _sshd: Killed,
    _serial: std::sync::MutexGuard<'static, ()>,
}

impl Env {
    fn start() -> Option<Self> {
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        for tool in ["sshd", "sudo", "useradd", "chpasswd"] {
            if find_program(tool).is_none() {
                eprintln!("OMITIDA: falta {tool}");
                return None;
            }
        }
        if !is_root() {
            eprintln!("OMITIDA: hay que ejecutar como root para arrancar sshd");
            return None;
        }
        let name = format!("grroot{}", std::process::id());
        let Some(user) = TestUser::create(&name) else {
            eprintln!("OMITIDA: no se ha podido crear un usuario de prueba");
            return None;
        };
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        // SAFETY: las pruebas van de una en una y esta aún no ha creado hilos.
        unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
        let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
        let authorized = dir.path().join("authorized_keys");
        std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
        std::fs::set_permissions(&authorized, std::fs::Permissions::from_mode(0o644)).unwrap();
        let (sshd, port, _log) = start_sshd(dir.path(), &authorized, "");
        let session = Session {
            name: "root".into(),
            host: "127.0.0.1".into(),
            port,
            username: user.name.clone(),
            auth: AuthMethod::Key,
            key_path: key.path.display().to_string(),
            ..Default::default()
        };
        Some(Self {
            rt: tokio::runtime::Runtime::new().unwrap(),
            session,
            user,
            _dir: dir,
            _sshd: sshd,
            _serial: serial,
        })
    }

    /// Un terminal conectado y con la shell ya saludando.
    fn terminal(&self) -> TerminalView {
        let backend: TermBackend = ssh::spawn_shell(
            self.rt.handle(),
            Endpoint::direct(self.session.clone(), Credentials::default()),
            prompter(answers(true, &[])),
            100,
            30,
        );
        let mut view = TerminalView::new(backend);
        wait(&mut view, "la conexión SSH", |v| {
            v.is_connected() && !v.contents().trim().is_empty()
        });
        view
    }
}

/// Espera a que se cumpla algo, atendiendo mientras tanto al terminal.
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

/// Hace de aplicación: cuando sudo pide la contraseña, se le contesta
/// `password` (o se cancela, con `None`).
fn answer_password(view: &mut TerminalView, password: Option<&str>) {
    wait(view, "que sudo pida la contraseña", |v| {
        v.root_needs_password()
    });
    let (tx, rx) = tokio::sync::oneshot::channel();
    tx.send(password.map(|p| p.to_string())).unwrap();
    view.root_asking(rx);
}

/// Espera a que la elevación termine de una forma o de otra.
fn settled(view: &mut TerminalView) -> Shown {
    wait(view, "que la elevación termine", |v| !v.is_elevating());
    view.root_shown()
}

#[test]
fn becoming_root_without_a_password() {
    let Some(env) = Env::start() else { return };
    env.user.allow_sudo(false);
    let mut view = env.terminal();
    assert_eq!(view.root_shown(), Shown::Off);
    view.elevate_to_root();
    assert_eq!(settled(&mut view), Shown::Root, "{}", view.contents());
    // Y la shell de root se nota de verdad: `id -u` dice 0.
    view.apply_input(&TermInput::Bytes(b"id -un\r".to_vec()));
    wait(&mut view, "que la shell sea de root", |v| {
        v.contents().contains("root")
    });
    // Al salir de la shell de root, el aviso deja de verse.
    view.apply_input(&TermInput::Bytes(b"exit\r".to_vec()));
    assert_eq!(view.root_shown(), Shown::Off);
}

#[test]
fn becoming_root_with_a_password() {
    let Some(env) = Env::start() else { return };
    env.user.allow_sudo(true);
    let mut view = env.terminal();
    view.elevate_to_root();
    answer_password(&mut view, Some(PASSWORD));
    assert_eq!(settled(&mut view), Shown::Root, "{}", view.contents());
    // La contraseña no se ve en ninguna parte del terminal.
    assert!(!view.contents().contains(PASSWORD), "{}", view.contents());
}

#[test]
fn a_wrong_password_leaves_the_terminal_as_it_was() {
    let Some(env) = Env::start() else { return };
    env.user.allow_sudo(true);
    let mut view = env.terminal();
    view.elevate_to_root();
    answer_password(&mut view, Some("no-es-esta"));
    assert_eq!(settled(&mut view), Shown::Off);
    // Se dice qué ha pasado.
    wait(&mut view, "el aviso de la contraseña", |v| {
        !v.notices.is_empty()
    });
    let said = view.notices.join(" ");
    assert!(said.contains("contraseña"), "{said}");
    // Y se puede volver a intentar.
    view.elevate_to_root();
    answer_password(&mut view, Some(PASSWORD));
    assert_eq!(settled(&mut view), Shown::Root, "{}", view.contents());
}

#[test]
fn cancelling_leaves_the_terminal_as_it_was() {
    let Some(env) = Env::start() else { return };
    env.user.allow_sudo(true);
    let mut view = env.terminal();
    view.elevate_to_root();
    answer_password(&mut view, None);
    assert_eq!(settled(&mut view), Shown::Off);
}

/// Se tarda en contestar más de lo que espera sudo: quien lee ya es la shell, y
/// lo que se escribiera se vería. La pregunta se quita y no se manda nada.
#[test]
fn a_password_that_comes_too_late_is_not_typed_into_the_shell() {
    let Some(env) = Env::start() else { return };
    // (En minutos: tres segundos.)
    env.user.sudo_waits("0.05");
    let mut view = env.terminal();
    view.elevate_to_root();
    wait(&mut view, "que sudo pida la contraseña", |v| {
        v.root_needs_password()
    });
    let (tx, rx) = tokio::sync::oneshot::channel();
    view.root_asking(rx);
    wait(&mut view, "que sudo deje de esperar", |v| !v.is_elevating());
    assert!(tx.is_closed(), "la pregunta sigue en pantalla");
    let _ = tx.send(Some(PASSWORD.to_string()));
    let said = view.notices.join(" ");
    assert!(said.contains("sudo ha dejado de esperar"), "{said}");
    // La shell sigue como estaba.
    view.apply_input(&TermInput::Bytes(b"echo si$((1))gue\r".to_vec()));
    wait(&mut view, "que la shell conteste", |v| {
        v.contents().contains("si1gue")
    });
    assert!(!view.contents().contains(PASSWORD), "{}", view.contents());
    assert_eq!(view.root_shown(), Shown::Off);
    // Y se puede volver a pedir.
    view.notices.clear();
    view.elevate_to_root();
    answer_password(&mut view, Some(PASSWORD));
    assert_eq!(settled(&mut view), Shown::Root, "{}", view.contents());
}

#[test]
fn without_sudo_it_says_so_and_changes_nothing() {
    let Some(env) = Env::start() else { return };
    env.user.deny_sudo();
    let mut view = env.terminal();
    view.elevate_to_root();
    // sudo pregunta la contraseña igual, y después dice que este usuario
    // no puede.
    answer_password(&mut view, Some(PASSWORD));
    assert_eq!(settled(&mut view), Shown::Off, "{}", view.contents());
    wait(&mut view, "el aviso de que sudo no ha podido", |v| {
        !v.notices.is_empty()
    });
    let said = view.notices.join(" ");
    assert!(said.contains("sudo"), "{said}");
}
