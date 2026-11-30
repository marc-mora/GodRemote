//! tmux integrado contra un `sshd` real con tmux: listar las sesiones,
//! engancharse o crear, volver a la misma tras cortar la conexión a lo
//! bruto, las órdenes al conectar (una vez al crear, ninguna al
//! reengancharse), cambiar de sesión y un servidor sin tmux.
//!
//! Cada prueba usa su propio `sshd` y su propio servidor de tmux (con
//! `TMUX_TMPDIR`), para no tocar ninguno ajeno. Se omiten si falta `sshd`
//! o `tmux`, o si no se ejecutan como root.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::{Killed, answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{self, Credentials, Endpoint};
use godremote::terminal::{ConnState, INITIAL_COLS, INITIAL_ROWS, TermInput, TerminalView};
use godremote::tmux::{self, Choice, Mode};

/// Cada prueba arranca su `sshd` en un puerto libre: de una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Un `known_hosts` nuevo para cada prueba (la variable de entorno se fija
/// con el candado tomado). Uno compartido haría fallar una prueba cuando el
/// sistema le da el puerto que ya usó otra, cuyo `sshd` tenía otra clave.
fn known_hosts() {
    static DIR: OnceLock<tempfile::TempDir> = OnceLock::new();
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = DIR.get_or_init(|| tempfile::tempdir().unwrap());
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.path().join(format!("known_hosts-{n}"));
    // SAFETY: con el candado tomado: ninguna otra prueba de este binario
    // conecta (ni lee el entorno) a la vez.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", path) };
}

fn available() -> bool {
    if find_program("sshd").is_none() || find_program("tmux").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd, tmux y ejecutar como root");
        return false;
    }
    true
}

/// Un `sshd` de pruebas con su propio servidor de tmux.
struct Server {
    dir: tempfile::TempDir,
    sshd: Killed,
    session: Session,
}

impl Server {
    /// `env`: variables de entorno adicionales para las sesiones (`sshd`
    /// solo atiende a la primera línea `SetEnv`).
    fn start(env: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
        let authorized = dir.path().join("authorized_keys");
        std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
        let sockets = dir.path().join("tmux");
        std::fs::create_dir(&sockets).unwrap();
        let config = format!(
            "SetEnv TMUX_TMPDIR={} HISTFILE=/dev/null {env}\n",
            sockets.display()
        );
        let (sshd, port, _log) = start_sshd(dir.path(), &authorized, &config);
        let user = String::from_utf8_lossy(&Command::new("id").arg("-un").output().unwrap().stdout)
            .trim()
            .to_string();
        let session = Session {
            name: "tmux".into(),
            host: "127.0.0.1".into(),
            port,
            username: user,
            auth: AuthMethod::Key,
            key_path: key.path.display().to_string(),
            ..Default::default()
        };
        Server { dir, sshd, session }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// `tmux` de este servidor, desde aquí.
    fn tmux(&self, args: &[&str]) -> std::process::Output {
        Command::new("tmux")
            .env("TMUX_TMPDIR", self.path("tmux"))
            .args(args)
            .output()
            .unwrap()
    }

    fn view(&self, session: &Session, on_connect: &str, rt: &tokio::runtime::Runtime) -> View {
        let mut view = TerminalView::new(self.backend(session, rt));
        if !on_connect.is_empty() {
            view.set_on_connect(godremote::macros::decode(&format!("{on_connect}\n")));
        }
        View { view }
    }

    fn backend(
        &self,
        session: &Session,
        rt: &tokio::runtime::Runtime,
    ) -> godremote::terminal::TermBackend {
        ssh::spawn_shell(
            rt.handle(),
            Endpoint::direct(session.clone(), Credentials::default()),
            prompter(answers(true, &[])),
            INITIAL_COLS,
            INITIAL_ROWS,
        )
    }

    /// Corta todas las conexiones a lo bruto: mata los procesos de `sshd`
    /// que atienden a cada una (no el que escucha, ni tmux).
    fn cut(&self) {
        let listener = self.sshd.0.id();
        let victims = descendants(listener);
        assert!(!victims.is_empty(), "no hay conexiones que cortar");
        for pid in victims {
            let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.tmux(&["kill-server"]);
    }
}

/// Procesos de `sshd` que descienden de `parent`.
fn descendants(parent: u32) -> Vec<u32> {
    let mut found = vec![];
    let mut pending = vec![parent];
    while let Some(pid) = pending.pop() {
        for entry in std::fs::read_dir("/proc").unwrap().flatten() {
            let Ok(child) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(format!("/proc/{child}/stat")) else {
                continue;
            };
            // «pid (nombre) estado ppid …»; el nombre puede llevar espacios.
            let Some(rest) = stat.rsplit_once(") ").map(|(_, rest)| rest) else {
                continue;
            };
            let ppid = rest.split(' ').nth(1).and_then(|p| p.parse::<u32>().ok());
            if ppid == Some(pid) {
                let comm =
                    std::fs::read_to_string(format!("/proc/{child}/comm")).unwrap_or_default();
                if comm.trim().starts_with("sshd") {
                    found.push(child);
                }
                pending.push(child);
            }
        }
    }
    found
}

struct View {
    view: TerminalView,
}

impl View {
    fn wait(&mut self, what: &str, mut done: impl FnMut(&mut TerminalView) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.view.poll();
            if done(&mut self.view) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "no ha ocurrido: {what}\n--- estado ---\n{:?} · tmux {:?}\n--- pantalla ---\n{}",
                self.view.state,
                self.view.tmux.session,
                self.view.contents()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Deja pasar un rato atendiendo al terminal.
    fn settle(&mut self, time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.view.poll();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Conectado y dentro de la sesión de tmux `name`, con la secuencia de
    /// la orden de enganche ya recibida.
    fn wait_attached(&mut self, name: &str) {
        self.wait(&format!("dentro de la sesión de tmux «{name}»"), |v| {
            v.is_connected()
                && v.tmux.session.as_deref() == Some(name)
                && v.tmux.client.is_some()
                && !v.tmux.awaiting()
        });
    }

    fn type_line(&mut self, line: &str) {
        self.view
            .apply_input(&TermInput::Bytes(format!("{line}\r").into_bytes()));
    }
}

fn lines(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .map(|text| text.lines().count())
        .unwrap_or(0)
}

fn counter(path: &Path) -> u64 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

#[test]
fn sessions_are_listed_with_strange_names_left_unchoosable() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if !available() {
        return;
    }
    known_hosts();
    let server = Server::start("");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let connected = rt
        .block_on(ssh::connect(
            &server.session,
            Credentials::default(),
            &prompter(answers(true, &[])),
            &|_| {},
        ))
        .expect("conexión");
    let handle = connected.handle;

    // Sin servidor de tmux en marcha: ninguna sesión (pero sí hay tmux).
    assert_eq!(rt.block_on(tmux::list(&handle)), Ok(vec![]));

    for name in [
        "trabajo",
        "x y",
        "con|barra",
        "e\x1b[31mvil",
        "$(id)",
        "build",
    ] {
        let out = server.tmux(&["new-session", "-d", "-s", name]);
        assert!(out.status.success(), "{name:?}: {out:?}");
    }
    server.tmux(&["new-window", "-t", "=trabajo"]);
    let listed = rt.block_on(tmux::list(&handle)).expect("lista");
    let find = |shown: &str| {
        listed
            .iter()
            .find(|s| s.shown == shown)
            .unwrap_or_else(|| panic!("falta {shown:?} en {listed:?}"))
    };
    let trabajo = find("trabajo");
    assert_eq!(trabajo.name.as_deref(), Some("trabajo"));
    assert_eq!((trabajo.windows, trabajo.attached), (2, 0));
    assert!(trabajo.created.is_some_and(|t| t > 1_600_000_000));
    assert_eq!(find("build").name.as_deref(), Some("build"));
    // Los raros se enseñan, saneados, pero no se pueden elegir.
    assert_eq!(find("x y").name, None);
    assert_eq!(find("con|barra").name, None);
    assert_eq!(find("$(id)").name, None);
    let evil = listed
        .iter()
        .find(|s| s.shown.starts_with('e') && s.shown.ends_with("vil"))
        .expect("el del color");
    assert_eq!(evil.name, None);
    assert!(!evil.shown.chars().any(char::is_control), "{evil:?}");
    assert_eq!(listed.len(), 6);
}

#[test]
fn the_same_session_survives_a_brutal_cut_and_commands_go_only_to_new_ones() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if !available() {
        return;
    }
    known_hosts();
    let server = Server::start("");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let commands = server.path("ordenes");
    let count = server.path("cuenta");
    let session = Session {
        tmux: Some(Mode::Always("prueba".into())),
        ..server.session.clone()
    };
    let on_connect = format!("echo conectado >> {}", commands.display());
    let mut tab = server.view(&session, &on_connect, &rt);

    // Se crea la sesión: las órdenes al conectar van una vez.
    tab.wait_attached("prueba");
    tab.wait("las órdenes al conectar en la sesión nueva", |_| {
        lines(&commands) == 1
    });
    assert!(tab.view.tmux.picker.is_none(), "«siempre» no pregunta");

    // Algo en marcha dentro de tmux: un marcador en pantalla y un contador.
    tab.type_line(&format!(
        "clear; echo MARCA-$((1000+234)); i=0; while :; do i=$((i+1)); echo $i > {}; sleep 0.1; done",
        count.display()
    ));
    tab.wait("el marcador en pantalla", |v| {
        v.contents().contains("MARCA-1234")
    });
    tab.wait("el contador en marcha", |_| counter(&count) > 3);

    // Corte a lo bruto: la conexión se pierde…
    server.cut();
    tab.wait("la caída de la conexión", |v| {
        matches!(&v.state, ConnState::Closed(Some(_)))
    });
    let ConnState::Closed(Some(error)) = &tab.view.state else {
        unreachable!()
    };
    assert!(ssh::worth_retrying(error), "{error}");
    // …pero lo que había dentro de tmux sigue en marcha en el servidor.
    let before = counter(&count);
    tab.wait("el contador sin conexión", |_| {
        counter(&count) > before + 3
    });

    // Reconexión (como la automática): a la misma sesión, sin preguntar.
    let mut again = Session {
        tmux: Some(Mode::Ask),
        ..session.clone()
    };
    tab.view.tmux.resume(&mut again);
    assert_eq!(again.tmux, Some(Mode::Always("prueba".into())));
    tab.view
        .restart(server.backend(&again, &rt), "[Reconectando…]");
    tab.wait_attached("prueba");
    assert!(tab.view.tmux.picker.is_none());
    // tmux vuelve a dibujar lo que había: el marcador sigue ahí y el
    // contador sigue contando.
    tab.wait("el marcador tras reconectar", |v| {
        v.contents().contains("MARCA-1234")
    });
    let after = counter(&count);
    tab.wait("el contador tras reconectar", |_| counter(&count) > after);
    // Al reengancharse no se envía ninguna orden (pasado de sobra el tiempo
    // en que se habrían enviado).
    tab.settle(Duration::from_secs(5));
    assert_eq!(lines(&commands), 1, "órdenes enviadas al reengancharse");

    // Si la sesión ya no existe, al volver se crea de nuevo y las órdenes
    // van otra vez.
    tab.type_line("\x03");
    let out = server.tmux(&["kill-session", "-t", "=prueba"]);
    assert!(out.status.success(), "{out:?}");
    tab.wait("el fin de la sesión", |v| {
        matches!(v.state, ConnState::Closed(None))
    });
    let mut again = session.clone();
    tab.view.tmux.resume(&mut again);
    tab.view
        .restart(server.backend(&again, &rt), "[Reconectando…]");
    tab.wait_attached("prueba");
    tab.wait("las órdenes en la sesión creada de nuevo", |_| {
        lines(&commands) == 2
    });
    tab.settle(Duration::from_secs(1));
    assert_eq!(lines(&commands), 2);
}

#[test]
fn asking_offers_the_sessions_and_duplicates_can_share_one() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if !available() {
        return;
    }
    known_hosts();
    let server = Server::start("");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let commands = server.path("ordenes");
    let out = server.tmux(&["new-session", "-d", "-s", "vieja"]);
    assert!(out.status.success(), "{out:?}");
    let session = Session {
        tmux: Some(Mode::Ask),
        ..server.session.clone()
    };
    let on_connect = format!("echo conectado >> {}", commands.display());

    // Preguntar: el selector enseña la que hay y propone una nueva.
    let mut first = server.view(&session, &on_connect, &rt);
    first.wait("el selector", |v| v.tmux.picker.is_some());
    let picker = first.view.tmux.picker.as_ref().unwrap();
    assert_eq!(picker.sessions.len(), 1);
    assert_eq!(picker.sessions[0].name.as_deref(), Some("vieja"));
    assert_eq!(picker.new_name, "godremote");
    assert!(!picker.switching);
    first.view.tmux_choose(Choice::Attach("nueva".into()));
    first.wait_attached("nueva");
    first.wait("las órdenes en la sesión nueva", |v| {
        lines(&commands) == 1 && v.contents().contains("[nueva]")
    });
    first.type_line("echo PRIMERA-$((2+3))");
    first.wait("la salida en la primera", |v| {
        v.contents().contains("PRIMERA-5")
    });

    // Un duplicado pregunta; la sesión de la primera sale abierta, y se
    // puede elegir: las dos pestañas comparten sesión.
    let duplicate = tmux::duplicated(session.clone(), &first.view.tmux);
    assert_eq!(duplicate.tmux, Some(Mode::Ask));
    let mut second = server.view(&duplicate, &on_connect, &rt);
    second.wait("el selector del duplicado", |v| v.tmux.picker.is_some());
    let picker = second.view.tmux.picker.as_ref().unwrap();
    let shared = picker
        .sessions
        .iter()
        .find(|s| s.shown == "nueva")
        .expect("la de la primera pestaña");
    assert_eq!(shared.attached, 1);
    second.view.tmux_choose(Choice::Attach("nueva".into()));
    second.wait_attached("nueva");
    second.wait("lo de la primera, en la segunda", |v| {
        v.contents().contains("PRIMERA-5")
    });
    second.settle(Duration::from_secs(5));
    assert_eq!(
        lines(&commands),
        1,
        "órdenes enviadas a una sesión que ya había"
    );

    // Cambiar de sesión desde la segunda: a la vieja, sin conexión nueva.
    let waker: godremote::ssh::Waker = Arc::new(|| {});
    let ssh = second.view.ssh.clone();
    second
        .view
        .tmux
        .start_switch(rt.handle(), waker, ssh.as_ref());
    second.wait("el selector para cambiar", |v| {
        v.tmux.picker.as_ref().is_some_and(|p| p.switching)
    });
    let picker = second.view.tmux.picker.as_ref().unwrap();
    assert_eq!(picker.current.as_deref(), Some("nueva"));
    second.view.tmux_choose(Choice::Attach("vieja".into()));
    // (La barra de estado de tmux dice en qué sesión está el cliente.)
    second.wait("en la sesión vieja", |v| {
        v.tmux.session.as_deref() == Some("vieja") && v.contents().contains("[vieja]")
    });
    assert!(second.view.is_connected());
    // Y a una nueva: se crea y llevan las órdenes.
    let ssh = second.view.ssh.clone();
    second
        .view
        .tmux
        .start_switch(rt.handle(), Arc::new(|| {}), ssh.as_ref());
    second.wait("el selector otra vez", |v| v.tmux.picker.is_some());
    second.view.tmux_choose(Choice::Attach("otra".into()));
    second.wait("las órdenes en la sesión creada al cambiar", |v| {
        v.tmux.session.as_deref() == Some("otra")
            && v.contents().contains("[otra]")
            && lines(&commands) == 2
    });

    // «Sin tmux»: la shell normal, y al reconectar tampoco se pregunta.
    let mut plain = server.view(&session, &on_connect, &rt);
    plain.wait("el selector", |v| v.tmux.picker.is_some());
    plain.view.tmux_choose(Choice::NoTmux);
    plain.wait("la shell normal", |v| v.is_connected());
    assert!(plain.view.tmux.declined && plain.view.tmux.session.is_none());
    let mut again = session.clone();
    plain.view.tmux.resume(&mut again);
    assert_eq!(again.tmux, Some(Mode::Off));
    // La shell normal recibe sus órdenes al conectar, como siempre.
    plain.wait("las órdenes en la shell normal", |_| lines(&commands) == 3);
}

#[test]
fn servers_without_tmux_get_the_normal_shell_and_a_notice() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if !available() {
        return;
    }
    known_hosts();
    // Sin tmux en el PATH (ni nada más: la shell sigue teniendo sus
    // órdenes internas).
    let server = Server::start("PATH=/sin-programas");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let session = Session {
        tmux: Some(Mode::Always("prueba".into())),
        ..server.session.clone()
    };
    let mut tab = server.view(&session, "", &rt);
    tab.wait("la shell normal con su aviso", |v| {
        v.is_connected() && v.contents().contains("El servidor no tiene tmux")
    });
    assert_eq!(tab.view.tmux.session, None);
    tab.type_line("echo $((6*7))SIN");
    tab.wait("la shell responde", |v| v.contents().contains("42SIN"));

    // Al reconectar no se repite el aviso.
    tab.type_line("printf '\\033[H\\033[2J'");
    tab.settle(Duration::from_millis(300));
    tab.view
        .restart(server.backend(&session, &rt), "[Reconectando…]");
    tab.wait("la shell otra vez", |v| v.is_connected());
    tab.type_line("echo $((7*7))OTRA");
    tab.wait("la shell responde otra vez", |v| {
        v.contents().contains("49OTRA")
    });
    let notices = tab
        .view
        .contents()
        .matches("El servidor no tiene tmux")
        .count();
    assert_eq!(notices, 0, "aviso repetido:\n{}", tab.view.contents());
}

/// Un «equipo» del usuario para la sincronización: su carpeta de
/// configuración.
struct Device {
    home: tempfile::TempDir,
    config: godremote::sync::SyncConfig,
    keys: godremote::sync::Keyring,
}

impl Device {
    fn new(name: &str, folder: &Path) -> Self {
        Self {
            home: tempfile::tempdir().unwrap(),
            config: godremote::sync::SyncConfig {
                enabled: true,
                folder: folder.display().to_string(),
                name: name.to_string(),
                ..Default::default()
            },
            keys: godremote::sync::Keyring::new("contraseña de sincronización"),
        }
    }

    fn file(&self) -> PathBuf {
        self.home.path().join("sessions.json")
    }

    fn sync(&mut self) -> godremote::sync::Outcome {
        let mut state = godremote::sync::SyncState::load(self.home.path());
        godremote::sync::sync_once(self.home.path(), &self.config, &mut state, &mut self.keys)
            .expect("sincronización")
    }

    fn tree(&self) -> godremote::model::Tree {
        godremote::model::Tree::load(&self.file()).unwrap()
    }

    fn edit(&self, change: impl FnOnce(&mut godremote::model::Tree)) {
        let mut tree = self.tree();
        change(&mut tree);
        tree.save(&self.file()).unwrap();
    }
}

fn session_mut(tree: &mut godremote::model::Tree, id: uuid::Uuid) -> &mut Session {
    match tree.find_mut(id) {
        Some(godremote::model::Node::Session(s)) => s,
        _ => panic!("no está el equipo"),
    }
}

#[test]
fn tmux_travels_with_sync_but_not_in_shared_folders() {
    use godremote::model::{Node, Tree};

    // --- Sincronización: viaja como un campo más -------------------------
    let folder = tempfile::tempdir().unwrap();
    let mut desk = Device::new("sobremesa", folder.path());
    let mut laptop = Device::new("portátil", folder.path());
    let web = Session {
        name: "web".into(),
        host: "web.interno.example".into(),
        username: "deploy".into(),
        tmux: Some(Mode::Always("main".into())),
        ..Default::default()
    };
    let db = Session {
        name: "db".into(),
        host: "db.interno.example".into(),
        username: "deploy".into(),
        ..Default::default()
    };
    let mut tree = Tree::default();
    let prod = tree.add_folder(None, "Producción");
    tree.upsert_session(Some(prod), web.clone());
    tree.upsert_session(Some(prod), db.clone());
    if let Some(Node::Folder(f)) = tree.find_mut(prod) {
        f.defaults.tmux = Some(Mode::Ask);
    }
    tree.save(&desk.file()).unwrap();
    desk.sync();
    let out = laptop.sync();
    assert!(out.applied.tree && out.conflicts.is_empty(), "{out:?}");
    let got = laptop.tree();
    assert_eq!(got, desk.tree());
    assert_eq!(
        tmux::mode_of(&got.resolved_session(web.id).unwrap()),
        Mode::Always("main".into())
    );
    assert_eq!(
        tmux::mode_of(&got.resolved_session(db.id).unwrap()),
        Mode::Ask
    );
    // Un cambio en un lado llega al otro (y quitarlo también).
    laptop.edit(|tree| session_mut(tree, web.id).tmux = Some(Mode::Off));
    laptop.sync();
    desk.sync();
    assert_eq!(desk.tree().session(web.id).unwrap().tmux, Some(Mode::Off));
    desk.edit(|tree| session_mut(tree, web.id).tmux = None);
    desk.sync();
    laptop.sync();
    assert_eq!(laptop.tree().session(web.id).unwrap().tmux, None);

    // --- Carpetas compartidas: ni se publica ni se acepta ----------------
    let Some(Node::Folder(mut shared)) = desk.tree().find(prod).cloned() else {
        panic!("falta la carpeta")
    };
    if let Some(Node::Session(s)) = shared.children.iter_mut().find(|n| n.id() == db.id) {
        s.tmux = Some(Mode::Always("de-otro".into()));
    }
    let report = godremote::share::clean(&mut shared).unwrap();
    assert_eq!(shared.defaults.tmux, None);
    for node in &shared.children {
        if let Node::Session(s) = node {
            assert_eq!(s.tmux, None, "{}", s.name);
        }
    }
    // El que lo traía cuenta como desarmado (es «ejecutar algo al conectar»).
    assert_eq!(report.disarmed, 1);
    // Un «no» explícito no ejecuta nada: no cuenta, pero tampoco se queda.
    if let Some(Node::Session(s)) = shared.children.iter_mut().find(|n| n.id() == db.id) {
        s.tmux = Some(Mode::Off);
    }
    let report = godremote::share::clean(&mut shared).unwrap();
    assert_eq!(report.disarmed, 0);
    assert!(shared.children.iter().all(|n| match n {
        Node::Session(s) => s.tmux.is_none(),
        Node::Folder(_) => true,
    }));
}
