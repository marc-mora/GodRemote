//! Otra consola por una conexión que ya está abierta (`crate::console`),
//! contra un `sshd` real: una sola entrada para las dos, la misma carpeta,
//! un servidor que solo admite una sesión por conexión, cerrar cualquiera,
//! los túneles del equipo, las aplicaciones gráficas, el agente, tmux y la
//! que se abre desde el explorador.
//!
//! La clave tiene frase, que nadie guarda: quien tuviera que volver a entrar
//! tendría que darla otra vez. Las que usan `sshd` se omiten si falta (o lo
//! que use cada una) o si no se ejecutan como root.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use common::{Answers, Killed, answers, find_program, free_port, is_root, prompter, start_sshd};
use godremote::console::{Guest, Link, Place};
use godremote::containers;
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session, Tunnel, TunnelKind};
use godremote::monitor;
use godremote::remote_edit::{self, EditCmd, EditEvent, EditSource};
use godremote::sftp::root::PaneLink;
use godremote::sftp::{self, OnConflict, SftpClient, SftpCmd, SftpEvent, SftpSource};
use godremote::ssh::{self, Credentials, Endpoint, SshHandle};
use godremote::terminal::{ConnState, INITIAL_COLS, INITIAL_ROWS, TermInput, TerminalView};
use godremote::tmux::Mode;
use godremote::tunnels::{self, TunnelStatus};
use godremote::xhost::{self, XHost};

/// Cada prueba arranca su servidor en un puerto libre y cambia el entorno:
/// de una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const PASSPHRASE: &str = "frase de la clave";
const LIMIT: Duration = Duration::from_secs(30);

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + LIMIT;
    while !done() {
        assert!(Instant::now() < deadline, "no ha ocurrido: {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Entre comillas para la shell.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_str().unwrap().replace('\'', "'\\''"))
}

// ----------------------------------------------------------------------
// Un equipo de pruebas
// ----------------------------------------------------------------------

struct Server {
    rt: tokio::runtime::Runtime,
    dir: tempfile::TempDir,
    sshd: Killed,
    log: PathBuf,
    session: Session,
    _serial: MutexGuard<'static, ()>,
}

impl Server {
    /// `None` si falta algo de lo que hace falta. `config` se añade a la del
    /// servidor.
    fn start(tools: &[&str], config: &str) -> Option<Self> {
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut needed = tools.iter().chain(&["sshd"]);
        if needed.any(|tool| find_program(tool).is_none()) || !is_root() {
            eprintln!("OMITIDA: hace falta root, sshd y {tools:?}");
            return None;
        }
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: con el candado tomado: ninguna otra prueba de este binario
        // conecta (ni lee el entorno) a la vez.
        unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
        let algorithm = KeyAlgorithm::Ed25519;
        let key = keys::generate(dir.path(), "id", algorithm, "", Some(PASSPHRASE)).unwrap();
        let authorized = dir.path().join("authorized_keys");
        std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
        let config = format!("Subsystem sftp internal-sftp\n{config}");
        let (sshd, port, log) = start_sshd(dir.path(), &authorized, &config);
        let user = Command::new("id").arg("-un").output().unwrap().stdout;
        let session = Session {
            name: "pruebas".into(),
            host: "127.0.0.1".into(),
            port,
            username: String::from_utf8_lossy(&user).trim().to_string(),
            auth: AuthMethod::Key,
            key_path: key.path.display().to_string(),
            tmux: Some(Mode::Off),
            ..Default::default()
        };
        Some(Self {
            rt: tokio::runtime::Runtime::new().unwrap(),
            dir,
            sshd,
            log,
            session,
            _serial: serial,
        })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Crea una carpeta en el servidor.
    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.path(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Cuántas veces se ha entrado en el servidor.
    fn logins(&self) -> usize {
        let log = std::fs::read_to_string(&self.log).unwrap();
        log.matches("Accepted publickey").count()
    }

    /// Los procesos que atienden a las conexiones que hay ahora mismo.
    fn connections(&self) -> Vec<u32> {
        let mut found = vec![];
        for entry in std::fs::read_dir("/proc").unwrap().flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            // «pid (nombre) estado ppid …»; el nombre puede llevar espacios.
            let Some((_, rest)) = stat.rsplit_once(") ") else {
                continue;
            };
            let mut fields = rest.split(' ');
            let (state, parent) = (fields.next(), fields.next());
            if state != Some("Z") && parent == Some(&self.sshd.0.id().to_string()) {
                found.push(pid);
            }
        }
        found
    }

    /// Un terminal de siempre, con su conexión.
    fn first(&self, session: &Session) -> Console<'_> {
        self.console(session.clone(), None)
    }

    /// Lo que hace la aplicación con «Otra consola aquí»
    /// (`ui::console_view`).
    fn another(&self, from: &Console) -> Console<'_> {
        let mut session = from.session.clone();
        session.tunnels.clear();
        session.tmux = Some(Mode::Off);
        let guest = Guest {
            link: Link::Open(from.view.console_link().expect("una conexión")),
            place: from.view.console_place(&session.username),
            chosen: false,
        };
        self.console(session, Some(guest))
    }

    fn console(&self, session: Session, guest: Option<Guest>) -> Console<'_> {
        Console::open(self.rt.handle(), session, guest, self.dir.path())
    }

    fn endpoint(&self) -> Endpoint {
        Endpoint::direct(self.session.clone(), Credentials::default())
    }

    /// Un explorador de ficheros con su propia conexión, ya listo.
    fn explorer(&self) -> SftpClient {
        self.explorer_over(SftpSource::Connect(Box::new(self.endpoint())))
    }

    fn explorer_over(&self, source: SftpSource) -> SftpClient {
        let ask = prompter(answers(true, &[PASSPHRASE]));
        let explorer = sftp::spawn(self.rt.handle(), source, ask);
        let deadline = Instant::now() + LIMIT;
        loop {
            match explorer.events.recv_timeout(Duration::from_secs(1)) {
                Ok(SftpEvent::Ready { .. }) => return explorer,
                Ok(SftpEvent::Closed(error)) => panic!("el explorador se ha cerrado: {error:?}"),
                _ => assert!(Instant::now() < deadline, "el explorador no ha conectado"),
            }
        }
    }

    /// La conexión de ese explorador, como la pide lo que se abre desde él.
    fn lent_by(&self, explorer: &SftpClient) -> SshHandle {
        let (reply, lent) = tokio::sync::oneshot::channel();
        assert!(explorer.cmd.send(SftpCmd::Share(reply)).is_ok());
        lent.blocking_recv().expect("presta su conexión")
    }

    /// «Abrir terminal aquí» en ese explorador.
    fn console_from(&self, explorer: &SftpClient, session: Session, folder: &str) -> Console<'_> {
        let (reply, lent) = tokio::sync::oneshot::channel();
        assert!(explorer.cmd.send(SftpCmd::Share(reply)).is_ok());
        let guest = Guest {
            link: Link::Lent(lent),
            place: Some(Place::Folder(folder.into())),
            chosen: true,
        };
        self.console(session, Some(guest))
    }
}

struct Console<'a> {
    view: TerminalView,
    session: Session,
    /// Lo que se le ha preguntado al usuario al abrirla.
    asked: Arc<Answers>,
    /// Donde deja sus respuestas ([`Console::run`]).
    dir: &'a Path,
}

impl<'a> Console<'a> {
    fn open(
        rt: &tokio::runtime::Handle,
        session: Session,
        guest: Option<Guest>,
        dir: &'a Path,
    ) -> Self {
        let asked = answers(true, &[PASSPHRASE]);
        let endpoint = Endpoint::direct(session.clone(), Credentials::default());
        let ask = prompter(asked.clone());
        let (cols, rows) = (INITIAL_COLS, INITIAL_ROWS);
        let backend = match guest {
            Some(guest) => ssh::spawn_console(rt, guest, endpoint, ask, cols, rows),
            None => ssh::spawn_shell(rt, endpoint, ask, cols, rows),
        };
        let mut console = Self {
            view: TerminalView::new(backend),
            session,
            asked,
            dir,
        };
        console.wait("conectada", |view| view.is_connected());
        console
    }

    fn wait(&mut self, what: &str, mut done: impl FnMut(&mut TerminalView) -> bool) {
        let deadline = Instant::now() + LIMIT;
        loop {
            self.view.poll();
            if done(&mut self.view) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "no ha ocurrido: {what}\n--- estado ---\n{:?}\n--- pantalla ---\n{}",
                self.view.state,
                self.view.contents()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn type_line(&mut self, line: &str) {
        let line = format!("{line}\r").into_bytes();
        self.view.apply_input(&TermInput::Bytes(line));
    }

    /// Lo que contesta esa orden en la shell de la consola.
    fn run(&mut self, command: &str) -> String {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let answer = self.dir.join(format!("respuesta-{n}"));
        let part = self.dir.join(format!("respuesta-{n}.parte"));
        self.type_line(&format!(
            "{{ {command}; }} > {part} 2>&1; mv {part} {answer}",
            part = quoted(&part),
            answer = quoted(&answer)
        ));
        self.wait(&format!("contesta a «{command}»"), |_| answer.exists());
        let answer = std::fs::read(&answer).unwrap();
        String::from_utf8_lossy(&answer).trim_end().to_string()
    }

    /// Va a una carpeta y la cuenta, como hace la shell de casi todas las
    /// distribuciones con cada indicador (OSC 7).
    fn go(&mut self, folder: &Path) {
        self.type_line(&format!(
            "cd {} && printf '\\033]7;file://h%s\\007' \
             \"$(printf %s \"$PWD\" | od -An -v -tx1 | tr -d ' \\n' | \
             sed 's/../%&/g; s/%2f/\\//g')\"",
            quoted(folder)
        ));
        let place = Some(Place::Folder(folder.to_str().unwrap().into()));
        let user = self.session.username.clone();
        self.wait("dice en qué carpeta está", |view| {
            view.console_place(&user) == place
        });
    }

    /// Lo que se ve, sin los cortes de línea.
    fn text(&self) -> String {
        self.view.contents().replace('\n', "")
    }

    /// Preguntas que se le han hecho al usuario: de la clave del servidor y
    /// de la frase.
    fn questions(&self) -> (usize, usize) {
        (self.asked.hosts(), self.asked.secrets_asked())
    }

    fn close(self, server: &Server, left: usize) {
        drop(self);
        // (Que la conexión siga o se corte es cosa de las que queden.)
        wait_for("quedan las conexiones que tienen que quedar", || {
            server.connections().len() == left
        });
    }
}

// ----------------------------------------------------------------------
// Entrar una vez
// ----------------------------------------------------------------------

/// Dos consolas y una tercera, una sola entrada: en la misma carpeta, con lo
/// que lleve en el nombre, y cada una con su shell. Cerrar la primera no
/// corta las demás; la conexión se cierra con la última.
#[test]
fn another_console_enters_only_once_and_starts_in_the_same_folder() {
    let Some(server) = Server::start(&[], "") else {
        return;
    };
    let odd = "Año nuevo; $(touch${IFS}colada)/it's  \"más\" \\n %s `Ñandú`!";
    let folder = server.folder(odd);
    let mut first = server.first(&server.session);
    assert_eq!(first.questions(), (1, 1));
    first.go(&folder);

    let mut second = server.another(&first);
    assert_eq!(second.questions(), (0, 0), "no hay que volver a entrar");
    assert_eq!(second.run("pwd"), folder.to_str().unwrap());
    assert_eq!(server.logins(), 1);
    assert_eq!(server.connections().len(), 1);
    // Ni avisos ni restos de la orden que la ha llevado hasta ahí.
    let text = second.text();
    for word in ["GodRemote", "gr_d", "inicio", "otra consola"] {
        assert!(!text.contains(word), "{word}: {text}");
    }
    // Nada del nombre se ha ejecutado.
    let home = PathBuf::from(first.run("echo ~"));
    for dir in [&home, &folder, &server.dir.path().to_path_buf()] {
        assert!(!dir.join("colada").exists(), "{dir:?}");
    }

    // Es una shell de inicio de sesión, como la primera, y otra distinta.
    for ask in [
        "echo $SHLVL $-",
        "shopt login_shell",
        "stty size",
        "echo $TERM $PATH",
    ] {
        assert_eq!(second.run(ask), first.run(ask), "{ask}");
    }
    assert_ne!(second.run("tty"), first.run("tty"));

    // De la segunda sale una tercera, y cerrar la primera no corta a nadie.
    second.go(Path::new("/usr"));
    let mut third = server.another(&second);
    assert_eq!(third.run("pwd"), "/usr");
    first.close(&server, 1);
    assert_eq!(second.run("echo sigue"), "sigue");
    second.close(&server, 1);
    assert_eq!(third.run("echo sigue"), "sigue");
    assert_eq!((third.questions(), server.logins()), ((0, 0), 1));
    third.close(&server, 0);
}

/// Donde la shell no dice en qué carpeta está, o ya no existe, empieza en la
/// de inicio sin quejarse. La que se ha elegido a propósito, en cambio, sí
/// se dice.
#[test]
fn without_a_folder_it_starts_at_home() {
    let Some(server) = Server::start(&[], "") else {
        return;
    };
    let first = server.first(&server.session);
    let start = |place: &str, chosen: bool| {
        let guest = Guest {
            link: Link::Open(first.view.console_link().unwrap()),
            place: (!place.is_empty()).then(|| Place::Folder(place.into())),
            chosen,
        };
        server.console(server.session.clone(), Some(guest))
    };
    const NOTICE: &str = "No se ha podido entrar en esa carpeta";
    // (Las de un servidor Windows no se piden: «/C:/…».)
    for (place, chosen) in [
        ("", false),
        ("/no/existe", false),
        ("~", true),
        ("/no/existe", true),
        ("/C:/Users", true),
    ] {
        let mut console = start(place, chosen);
        let home = console.run("echo ~");
        assert_eq!(console.run("pwd"), home, "{place}");
        let told = console.text().contains(NOTICE);
        assert_eq!(told, chosen && place != "~", "{place}: {}", console.text());
    }
    assert_eq!(server.logins(), 1);
}

/// El servidor solo admite una sesión por conexión: se conecta de nuevo, se
/// dice, y acaba en la misma carpeta.
#[test]
fn a_server_with_one_session_per_connection_gets_another_one() {
    let Some(server) = Server::start(&[], "Match all\nMaxSessions 1\n") else {
        return;
    };
    let folder = server.folder("Ñandú y más");
    let mut first = server.first(&server.session);
    first.go(&folder);
    let mut second = server.another(&first);
    let text = second.text();
    assert!(
        text.contains("El servidor no admite otra consola en la misma conexión"),
        "{text}"
    );
    // (La clave del servidor ya se conoce.)
    assert_eq!((second.questions(), server.logins()), ((0, 1), 2));
    assert_eq!(second.run("pwd"), folder.to_str().unwrap());
    assert_eq!(server.connections().len(), 2);
    first.close(&server, 1);
    assert_eq!(second.run("echo sigue"), "sigue");
}

/// Un servidor que ejecuta lo suyo pidas lo que pidas: la consola se abre
/// con lo que enseñe, sin esperar a nadie.
#[test]
fn a_forced_command_still_gets_its_console() {
    let config = "Match all\nForceCommand echo bienvenida; exec /bin/sh -i\n";
    let Some(server) = Server::start(&[], config) else {
        return;
    };
    let first = server.first(&server.session);
    let explorer_place = Guest {
        link: Link::Open(first.view.console_link().unwrap()),
        place: Some(Place::Folder("/usr".into())),
        chosen: true,
    };
    let mut second = server.console(server.session.clone(), Some(explorer_place));
    second.wait("lo que enseña el servidor", |view| {
        view.contents().contains("bienvenida")
    });
    assert_eq!(second.run("echo ya"), "ya");
    assert_eq!(server.logins(), 1);
}

/// Se corta la conexión: caen las dos, con un error que merece reintentar, y
/// cada una vuelve por su cuenta.
#[test]
fn a_cut_takes_both_and_each_comes_back_on_its_own() {
    let Some(server) = Server::start(&[], "") else {
        return;
    };
    let mut first = server.first(&server.session);
    let mut second = server.another(&first);
    for pid in server.connections() {
        let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
    for console in [&mut first, &mut second] {
        console.wait("se cae", |view| matches!(view.state, ConnState::Closed(_)));
        let ConnState::Closed(Some(error)) = &console.view.state else {
            panic!("{:?}", console.view.state);
        };
        assert!(ssh::worth_retrying(error), "{error}");
        assert!(!console.view.offers_console());
    }
    for (console, logins) in [(&mut first, 2), (&mut second, 3)] {
        let backend = ssh::spawn_shell(
            server.rt.handle(),
            Endpoint::direct(console.session.clone(), Credentials::default()),
            prompter(answers(true, &[PASSPHRASE])),
            INITIAL_COLS,
            INITIAL_ROWS,
        );
        console.view.restart(backend, "[Reconectando…]");
        console.wait("vuelve", |view| view.is_connected());
        assert_eq!(server.logins(), logins);
    }
    first.close(&server, 1);
    assert_eq!(second.run("echo sigue"), "sigue");
}

// ----------------------------------------------------------------------
// Lo que es uno por conexión
// ----------------------------------------------------------------------

/// Servidor de eco: responde `eco:` + lo recibido.
fn echo_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut buf = [0u8; 64];
                while let Ok(n @ 1..) = stream.read(&mut buf) {
                    let reply = [b"eco:", &buf[..n]].concat();
                    if stream.write_all(&reply).is_err() {
                        break;
                    }
                }
            });
        }
    });
    port
}

/// Lo que contesta el eco al otro lado de ese puerto, si hay alguien.
fn through(port: u16) -> Option<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).ok()?;
    let limit = Some(Duration::from_secs(10));
    stream.set_read_timeout(limit).unwrap();
    stream.write_all(b"hola").ok()?;
    let mut reply = [0u8; 8];
    stream.read_exact(&mut reply).ok()?;
    Some(String::from_utf8_lossy(&reply).to_string())
}

fn tunnels() -> Vec<Tunnel> {
    let target_port = echo_server();
    [TunnelKind::Local, TunnelKind::Remote]
        .into_iter()
        .map(|kind| Tunnel {
            kind,
            listen_port: free_port(),
            target_port,
            ..Default::default()
        })
        .collect()
}

/// Los túneles del equipo los abre la primera y los comparten las demás:
/// siguen mientras quede alguna.
#[test]
fn the_tunnels_are_opened_once_and_last_as_long_as_any_console() {
    let Some(server) = Server::start(&[], "") else {
        return;
    };
    let session = Session {
        tunnels: tunnels(),
        ..server.session.clone()
    };
    let ports: Vec<u16> = session.tunnels.iter().map(|t| t.listen_port).collect();
    let alive = |what: &str| {
        for port in &ports {
            assert_eq!(through(*port).as_deref(), Some("eco:hola"), "{what}");
        }
    };
    let both = vec![Some(TunnelStatus::Active); 2];
    let first = server.first(&session);
    assert_eq!(first.view.tunnels, both);
    alive("con la primera");

    let mut second = server.another(&first);
    assert_eq!(second.view.tunnels, both, "los de la primera");
    assert!(!second.text().contains("Túnel"), "{}", second.text());
    // Aunque la consola los pida (la de un explorador), no se abren dos
    // veces.
    let guest = Guest {
        link: Link::Open(first.view.console_link().unwrap()),
        place: None,
        chosen: false,
    };
    let third = server.console(session.clone(), Some(guest));
    assert_eq!(third.view.tunnels, both);
    assert!(!third.text().contains("Túnel"), "{}", third.text());
    alive("con las tres");

    first.close(&server, 1);
    third.close(&server, 1);
    alive("sin la que los abrió");
    assert_eq!(second.run("echo sigue"), "sigue");
    second.close(&server, 0);
    wait_for("los túneles se cierran con la última", || {
        ports.iter().all(|port| through(*port).is_none())
    });
}

/// Las aplicaciones gráficas de la primera siguen abriéndose con la segunda
/// abierta, y las de la segunda, sin la primera.
#[test]
fn graphical_programs_open_from_either_console() {
    let config = "X11Forwarding yes\nXAuthLocation /usr/bin/xauth\n";
    let Some(server) = Server::start(&["xauth", "xdpyinfo"], config) else {
        return;
    };
    // SAFETY: con el candado tomado (véase `Server::start`). Sin servidor X
    // del sistema: solo queda el integrado.
    unsafe { std::env::remove_var("DISPLAY") };
    let host = XHost::new(server.rt.handle().clone(), Arc::new(|| {}));
    xhost::install(host.clone());
    host.configure(true, false);
    let session = Session {
        x11_forwarding: true,
        ..server.session.clone()
    };
    const ASK: &str = "xdpyinfo | grep -c dimensions";

    let mut first = server.first(&session);
    assert_eq!(first.run(ASK), "1");
    let mut second = server.another(&first);
    // Cada una en su pantalla del servidor, y todas llegan aquí.
    assert_ne!(first.run("echo $DISPLAY"), second.run("echo $DISPLAY"));
    assert_eq!(first.run(ASK), "1", "la primera, con la segunda abierta");
    assert_eq!(second.run(ASK), "1");
    let mut third = server.another(&second);
    assert_eq!(first.run(ASK), "1");
    first.close(&server, 1);
    assert_eq!(second.run(ASK), "1", "sin la primera");
    second.close(&server, 1);
    assert_eq!(third.run(ASK), "1", "solo la última");
    assert_eq!(server.logins(), 1);
    host.stop();
}

/// El agente también es uno por conexión: vale en todas.
#[test]
fn the_agent_reaches_every_console() {
    let Some(server) = Server::start(&["ssh-agent", "ssh-add"], "") else {
        return;
    };
    let socket = server.path("agente.sock");
    // SAFETY: con el candado tomado (véase `Server::start`).
    unsafe { std::env::set_var("SSH_AUTH_SOCK", &socket) };
    let _agent = Killed(
        Command::new("ssh-agent")
            .args(["-D", "-a"])
            .arg(&socket)
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_for("el agente", || socket.exists());
    let key = keys::generate(server.dir.path(), "otra", KeyAlgorithm::Ed25519, "", None).unwrap();
    let added = Command::new("ssh-add").arg(&key.path).status().unwrap();
    assert!(added.success());

    let session = Session {
        agent_forwarding: true,
        ..server.session.clone()
    };
    let mut first = server.first(&session);
    assert!(first.run("ssh-add -l").contains(&key.fingerprint));
    let mut second = server.another(&first);
    assert!(second.run("ssh-add -l").contains(&key.fingerprint));
    assert!(first.run("ssh-add -l").contains(&key.fingerprint));
    first.close(&server, 1);
    assert!(second.run("ssh-add -l").contains(&key.fingerprint));
    // SAFETY: igual.
    unsafe { std::env::remove_var("SSH_AUTH_SOCK") };
}

// ----------------------------------------------------------------------
// De dónde sale
// ----------------------------------------------------------------------

/// Desde tmux: una shell normal en la carpeta del panel en el que se está.
#[test]
fn from_tmux_it_is_a_plain_shell_in_the_folder_of_the_pane() {
    let sockets = tempfile::tempdir().unwrap();
    let config = format!("SetEnv TMUX_TMPDIR={}\n", sockets.path().display());
    let Some(server) = Server::start(&["tmux"], &config) else {
        return;
    };
    let tmux = |args: &[&str]| {
        let mut command = Command::new("tmux");
        let done = command.env("TMUX_TMPDIR", sockets.path()).args(args);
        assert!(done.status().unwrap().success(), "{args:?}");
    };
    let folder = server.folder("Año nuevo/dos  espacios");
    let session = Session {
        tmux: Some(Mode::Always("prueba".into())),
        ..server.session.clone()
    };
    let mut first = server.first(&session);
    first.wait("dentro de tmux", |view| view.tmux.client.is_some());
    first.type_line(&format!("cd {}", quoted(&folder)));
    assert_eq!(first.run("pwd"), folder.to_str().unwrap());

    let mut second = server.another(&first);
    assert_eq!(second.run("pwd"), folder.to_str().unwrap());
    assert_eq!(second.run("echo \"[$TMUX]\""), "[]");
    assert!(second.view.tmux.session.is_none());
    // Con la pantalla partida, la del panel que tiene el teclado.
    tmux(&["split-window", "-t", "=prueba:", "-c", "/usr"]);
    let mut third = server.another(&first);
    assert_eq!(third.run("pwd"), "/usr");
    assert_eq!(server.logins(), 1);
    tmux(&["kill-server"]);
}

/// Desde el explorador, sin ningún terminal abierto: por su conexión, en la
/// carpeta elegida y con los túneles del equipo. Cerrar el explorador no
/// corta la consola, y la conexión se cierra con ella.
#[test]
fn from_the_explorer_it_uses_its_connection_and_outlives_it() {
    let Some(server) = Server::start(&[], "") else {
        return;
    };
    let folder = server.folder("Copias de «enero»");
    let session = Session {
        tunnels: tunnels(),
        ..server.session.clone()
    };
    let port = session.tunnels[0].listen_port;
    let explorer = server.explorer();
    let path = folder.to_str().unwrap();
    let mut console = server.console_from(&explorer, session.clone(), path);
    assert_eq!(console.run("pwd"), path);
    assert_eq!((console.questions(), server.logins()), ((0, 0), 1));
    assert_eq!(console.view.tunnels, vec![Some(TunnelStatus::Active); 2]);
    assert_eq!(through(port).as_deref(), Some("eco:hola"));

    drop(explorer);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(console.run("echo sigue"), "sigue");
    assert_eq!(through(port).as_deref(), Some("eco:hola"));
    console.close(&server, 0);

    // Al revés: cerrar la consola no corta el explorador, pero sus túneles se
    // van con ella; y otra que se abra después vuelve a tenerlos.
    let explorer = server.explorer();
    for _ in 0..3 {
        let console = server.console_from(&explorer, session.clone(), "/");
        assert_eq!(console.view.tunnels, vec![Some(TunnelStatus::Active); 2]);
        assert!(!console.text().contains("Túnel"), "{}", console.text());
        for tunnel in &session.tunnels {
            let port = tunnel.listen_port;
            assert_eq!(through(port).as_deref(), Some("eco:hola"), "{tunnel:?}");
        }
        drop(console);
    }
    wait_for("nadie escucha en los puertos de los túneles", || {
        let mut ports = session.tunnels.iter().map(|tunnel| tunnel.listen_port);
        ports.all(|port| TcpStream::connect(("127.0.0.1", port)).is_err())
    });
    lists(&explorer, "/");
    drop(explorer);
    wait_for("se corta la conexión", || server.connections().is_empty());
}

/// Que ese explorador sigue vivo.
fn lists(explorer: &SftpClient, path: &str) {
    explorer.cmd.send(SftpCmd::List(path.into())).unwrap();
    wait_for("el explorador sigue", || {
        match explorer.events.recv_timeout(Duration::from_secs(1)) {
            Ok(SftpEvent::Closed(error)) => panic!("el explorador se ha cerrado: {error:?}"),
            event => matches!(event, Ok(SftpEvent::Listing { .. })),
        }
    });
}

/// La conexión es de todos los que la usan, la abriera quien la abriera: cerrar
/// el explorador del que salió no corta a nadie, y se cierra con el último.
#[test]
fn a_connection_lasts_as_long_as_anyone_uses_it() {
    let Some(server) = Server::start(&[], "") else {
        return;
    };
    let rt = server.rt.handle();
    // Lo que se abre por la conexión del explorador, y cómo se sabe que sigue.
    // Al soltarlo, se cierra.
    type StillWorks<'a> = Box<dyn FnMut() + 'a>;
    let another_explorer = |handle: SshHandle| -> StillWorks {
        let other = server.explorer_over(SftpSource::Existing(handle));
        Box::new(move || lists(&other, "/"))
    };
    let container = |handle: SshHandle| -> StillWorks {
        let (line, ask) = ("exec cat".into(), prompter(answers(true, &[])));
        let endpoint = server.endpoint();
        let backend =
            containers::spawn_remote_terminal(rt, Some(handle), endpoint, line, ask, 80, 24);
        let mut view = TerminalView::new(backend);
        wait_for("conecta el contenedor", || {
            view.poll();
            view.is_connected()
        });
        let mut round = 0;
        Box::new(move || {
            round += 1;
            let text = format!("vuelta {round}");
            view.apply_input(&TermInput::Bytes(format!("{text}\r").into_bytes()));
            wait_for("contesta el contenedor", || {
                view.poll();
                assert!(!matches!(view.state, ConnState::Closed(_)), "cerrado");
                view.contents().contains(&text)
            });
        })
    };
    // (Con su barra de información, que va por la misma conexión sin contar por
    // ella: dura lo que el terminal.)
    let console = |handle: SshHandle| -> StillWorks {
        let config = monitor::ServerBar {
            interval: 1,
            ..Default::default()
        };
        let mut bar = monitor::spawn(rt, handle.clone(), &config, Arc::new(|| {}));
        let guest = Guest {
            link: Link::Open(handle),
            place: None,
            chosen: false,
        };
        let mut console = server.console(server.session.clone(), Some(guest));
        Box::new(move || {
            assert_eq!(console.run("echo sigue"), "sigue");
            // (Puede haber una muestra de antes: se esperan dos.)
            for _ in 0..2 {
                bar.stats = None;
                wait_for("contesta la barra", || {
                    bar.poll();
                    assert_eq!(bar.error, None);
                    bar.stats.is_some()
                });
            }
        })
    };
    let file = server.path("fichero.txt");
    std::fs::write(&file, "uno\n").unwrap();
    let editor = |handle: SshHandle| -> StillWorks {
        let source = EditSource {
            shared: Some(handle),
            ..Default::default()
        };
        let path = file.to_str().unwrap().to_string();
        let client = remote_edit::spawn(rt, path, source, prompter(answers(true, &[])));
        Box::new(move || {
            client.cmd.send(EditCmd::Load).unwrap();
            wait_for("lee el editor", || {
                match client.events.recv_timeout(Duration::from_secs(1)) {
                    Ok(EditEvent::LoadFailed(failure)) => panic!("{failure:?}"),
                    event => matches!(event, Ok(EditEvent::Loaded(_))),
                }
            });
        })
    };
    // (Lo que hace un navegador que sale por el equipo.)
    let proxy = |handle: SshHandle| -> StillWorks {
        let tunnel = tunnels().remove(0);
        let port = tunnel.listen_port;
        let set = rt.block_on(tunnels::start(&handle, &[tunnel], Arc::new(|_, _| {})));
        Box::new(move || {
            let _keep = &set;
            assert_eq!(through(port).as_deref(), Some("eco:hola"));
        })
    };
    type Opens<'a> = &'a dyn Fn(SshHandle) -> StillWorks<'a>;
    let kinds: [(&str, Opens); 5] = [
        ("otro explorador", &another_explorer),
        ("un contenedor", &container),
        ("una consola", &console),
        ("el editor", &editor),
        ("un navegador", &proxy),
    ];
    for (what, open) in kinds {
        let before = server.logins();
        let owner = server.explorer();
        // (Encender el modo sudo deja esto apuntado aunque no se abra nada.)
        let link = PaneLink::default();
        link.renew(&owner);
        let mut still_works = open(server.lent_by(&owner));
        still_works();
        drop(owner);
        std::thread::sleep(Duration::from_millis(500));
        still_works();
        assert_eq!(server.connections().len(), 1, "{what}");
        assert_eq!(server.logins(), before + 1, "{what}");
        drop(still_works);
        wait_for(&format!("{what} cierra la conexión"), || {
            server.connections().is_empty()
        });
        drop(link);
    }

    // Y al revés, y sin nadie más: ni lo que estuviera copiando ni ese apunte la
    // dejan abierta.
    let big = server.path("grande");
    std::fs::File::create(&big)
        .unwrap()
        .set_len(4 << 30)
        .unwrap();
    let owner = server.explorer();
    let link = PaneLink::default();
    link.renew(&owner);
    drop(another_explorer(server.lent_by(&owner)));
    lists(&owner, "/");
    let copy = SftpCmd::Download {
        id: 1,
        remote: big.to_str().unwrap().into(),
        local: server.path("copia"),
        on_conflict: OnConflict::Replace,
    };
    owner.cmd.send(copy).unwrap();
    wait_for("empieza a copiar", || {
        let event = owner.events.recv_timeout(Duration::from_secs(1));
        matches!(event, Ok(SftpEvent::Progress { .. }))
    });
    drop(owner);
    wait_for("se cierra la conexión", || server.connections().is_empty());
    drop(link);
}

// ----------------------------------------------------------------------
// Servidores que no ejecutan órdenes
// ----------------------------------------------------------------------

/// Un servidor con su propio menú y sin nada más, como el de un equipo de
/// red.
#[derive(Clone, Default)]
struct Menu {
    /// Al pedirle una orden cierra el canal, en lugar de decir que no.
    closes: bool,
    logins: Arc<AtomicUsize>,
    shells: Arc<AtomicUsize>,
}

impl russh::server::Server for Menu {
    type Handler = Menu;

    fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self {
        self.clone()
    }
}

impl russh::server::Handler for Menu {
    type Error = russh::Error;

    async fn auth_password(
        &mut self,
        _user: &str,
        _password: &str,
    ) -> Result<russh::server::Auth, Self::Error> {
        self.logins.fetch_add(1, Ordering::SeqCst);
        Ok(russh::server::Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        _channel: russh::Channel<russh::server::Msg>,
        reply: russh::server::ChannelOpenHandle,
        _session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: russh::ChannelId,
        _term: &str,
        _cols: u32,
        _rows: u32,
        _width: u32,
        _height: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)
    }

    async fn exec_request(
        &mut self,
        channel: russh::ChannelId,
        _command: &[u8],
        session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        if self.closes {
            session.close(channel)
        } else {
            session.channel_failure(channel)
        }
    }

    async fn shell_request(
        &mut self,
        channel: russh::ChannelId,
        session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        let n = self.shells.fetch_add(1, Ordering::SeqCst) + 1;
        session.data(channel, format!("menu {n}> ").into_bytes())
    }
}

/// Sin órdenes no se puede empezar en una carpeta: se abre la shell de
/// siempre, por la misma conexión, y se dice.
#[test]
fn servers_that_only_have_a_shell_still_get_another_console() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: con el candado tomado.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let rt = tokio::runtime::Runtime::new().unwrap();
    for closes in [false, true] {
        let mut menu = Menu {
            closes,
            ..Default::default()
        };
        let algorithm = russh::keys::Algorithm::Ed25519;
        let key = russh::keys::PrivateKey::random(&mut rand::rng(), algorithm).unwrap();
        let config = Arc::new(russh::server::Config {
            keys: vec![key],
            ..Default::default()
        });
        let socket = rt.block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)));
        let socket = socket.unwrap();
        let session = Session {
            host: "127.0.0.1".into(),
            port: socket.local_addr().unwrap().port(),
            username: "ana".into(),
            auth: AuthMethod::Password,
            tmux: Some(Mode::Off),
            ..Default::default()
        };
        let (logins, shells) = (menu.logins.clone(), menu.shells.clone());
        rt.spawn(async move {
            use russh::server::Server as _;
            let _ = menu.run_on_socket(config, &socket).await;
        });

        let mut first = Console::open(rt.handle(), session.clone(), None, dir.path());
        first.wait("su menú", |view| view.contents().contains("menu 1>"));
        let guest = Guest {
            link: Link::Open(first.view.console_link().unwrap()),
            place: Some(Place::Folder("/srv".into())),
            chosen: true,
        };
        let mut second = Console::open(rt.handle(), session, Some(guest), dir.path());
        second.wait("el suyo", |view| view.contents().contains("menu 2>"));
        let text = second.text();
        assert!(
            text.contains("No se ha podido entrar en esa carpeta"),
            "{text}"
        );
        assert_eq!(second.questions(), (0, 0));
        assert_eq!(logins.load(Ordering::SeqCst), 1);
        assert_eq!(shells.load(Ordering::SeqCst), 2);
    }
}
