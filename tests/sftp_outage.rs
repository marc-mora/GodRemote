//! El explorador de ficheros que se queda sin conexión y vuelve, con la
//! aplicación entera funcionando sin ventana (los fotogramas se ejecutan a mano
//! y se pulsa sobre los textos que pinta) y servidores de verdad: un `sshd` y,
//! en la edición completa, un vsftpd, detrás de un repetidor local que corta las
//! conexiones cuando se le dice.
//!
//! Se omiten si falta `sshd` (o vsftpd) o no se ejecutan como root.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use common::{Killed, find_program, is_root, start_sshd};
use godremote::credentials;
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Node, Session, Tree};
use godremote::ui::App;
use godremote::vault::Vault;
use godremote::workspaces::{Workspace, WorkspaceStore};
use uuid::Uuid;

/// Cada prueba arranca sus servidores y fija variables de entorno: van de una
/// en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

// --- El repetidor -------------------------------------------------------------

/// Un repetidor delante de un servidor: por él pasa la conexión, y aquí se
/// corta.
struct Relay {
    port: u16,
    line: Arc<Line>,
}

struct Line {
    target: u16,
    /// Los dos lados de cada conexión en pie.
    open: Mutex<Vec<TcpStream>>,
    /// El servidor «está apagado»: lo que llegue se cierra.
    down: AtomicBool,
    /// Conexiones que ha pasado al servidor.
    seen: AtomicUsize,
    /// Cuánto deja pasar hacia el servidor antes de cortarlo todo.
    budget: AtomicI64,
}

impl Line {
    fn cut(&self) {
        for stream in self.open.lock().unwrap().drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn pump(&self, mut from: TcpStream, mut to: TcpStream, counts: bool) {
        let mut buf = [0; 16 * 1024];
        while let Ok(n) = from.read(&mut buf) {
            if n == 0 || to.write_all(&buf[..n]).is_err() {
                break;
            }
            if counts {
                let sent = n as i64;
                let before = self.budget.fetch_sub(sent, Ordering::SeqCst);
                if before > 0 && before <= sent {
                    self.cut();
                }
            }
        }
        let _ = from.shutdown(Shutdown::Both);
        let _ = to.shutdown(Shutdown::Both);
    }
}

impl Relay {
    fn start(target: u16) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let line = Arc::new(Line {
            target,
            open: Mutex::new(vec![]),
            down: AtomicBool::new(false),
            seen: AtomicUsize::new(0),
            budget: AtomicI64::new(i64::MAX),
        });
        let shared = line.clone();
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                if shared.down.load(Ordering::SeqCst) {
                    continue;
                }
                let Ok(server) = TcpStream::connect(("127.0.0.1", shared.target)) else {
                    continue;
                };
                shared.seen.fetch_add(1, Ordering::SeqCst);
                let twin = |s: &TcpStream| s.try_clone().unwrap();
                let mut open = shared.open.lock().unwrap();
                open.extend([twin(&client), twin(&server)]);
                for (from, to, counts) in [
                    (twin(&client), twin(&server), true),
                    (twin(&server), twin(&client), false),
                ] {
                    let line = shared.clone();
                    std::thread::spawn(move || line.pump(from, to, counts));
                }
            }
        });
        Self { port, line }
    }

    /// Se corta lo que hay (y, si se dice, no se puede volver a conectar).
    fn cut(&self, down: bool) {
        self.line.down.store(down, Ordering::SeqCst);
        self.line.cut();
    }

    fn up(&self) {
        self.line.down.store(false, Ordering::SeqCst);
    }

    /// Cortarlo cuando hayan pasado estos bytes hacia el servidor.
    fn cut_after(&self, bytes: i64) {
        self.line.budget.store(bytes, Ordering::SeqCst);
    }

    fn connections(&self) -> usize {
        self.line.seen.load(Ordering::SeqCst)
    }
}

// --- El perfil y los servidores -------------------------------------------------

/// Una carpeta de datos con dos equipos, «datos» y «copias»: el mismo `sshd`,
/// cada uno detrás de su repetidor.
struct Profile {
    dir: tempfile::TempDir,
    tree: Tree,
    /// La clave con la que se entra en los dos.
    key: PathBuf,
    datos: (Uuid, Relay),
    copias: (Uuid, Relay),
    _sshd: Killed,
    _serial: MutexGuard<'static, ()>,
}

const PASSPHRASE: &str = "frase-de-la-clave";

impl Profile {
    fn start() -> Option<Self> {
        Self::with_passphrase("")
    }

    /// La clave de los dos equipos, con esa frase (vacía, sin ella).
    fn with_passphrase(passphrase: &str) -> Option<Self> {
        if find_program("sshd").is_none() || !is_root() {
            eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
            return None;
        }
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let ssh = dir.path().join("sshd");
        std::fs::create_dir(&ssh).unwrap();
        let algorithm = KeyAlgorithm::Ed25519;
        let key = keys::generate(&ssh, "id", algorithm, "prueba", Some(passphrase)).unwrap();
        let authorized = ssh.join("authorized_keys");
        std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
        let sftp = "Subsystem sftp internal-sftp";
        let (sshd, port, _log) = start_sshd(&ssh, &authorized, sftp);
        let host_key = std::fs::read_to_string(ssh.join("host_key.pub")).unwrap();
        let host_key: Vec<&str> = host_key.split_whitespace().take(2).collect();

        let hosts = ["datos", "copias"].map(|name| {
            let relay = Relay::start(port);
            let session = Session {
                name: name.into(),
                host: "127.0.0.1".into(),
                port: relay.port,
                username: "root".into(),
                auth: AuthMethod::Key,
                key_path: key.path.display().to_string(),
                ..Default::default()
            };
            (session, relay)
        });
        let known: String = hosts
            .iter()
            .map(|(_, relay)| format!("[127.0.0.1]:{} {}\n", relay.port, host_key.join(" ")))
            .collect();
        std::fs::write(dir.path().join("known_hosts"), known).unwrap();
        let tree = Tree {
            nodes: hosts
                .iter()
                .map(|(session, _)| Node::Session(session.clone()))
                .collect(),
        };
        let [datos, copias] = hosts.map(|(session, relay)| (session.id, relay));
        fill_profile(dir.path(), &tree);
        Some(Self {
            dir,
            tree,
            key: key.path,
            datos,
            copias,
            _sshd: sshd,
            _serial: serial,
        })
    }

    /// Un fichero de la carpeta de datos de la aplicación.
    fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join("perfil").join(name)
    }

    /// Una carpeta del «servidor» con esos ficheros.
    fn folder(&self, name: &str, files: &[&str]) -> PathBuf {
        folder(self.dir.path(), name, files)
    }

    /// Las pestañas que había la última vez.
    fn saved_tabs(&self, tabs: serde_json::Value) {
        save_tabs(self.dir.path(), tabs);
    }

    fn open(&self) -> Screen {
        Screen::open(self.dir.path())
    }
}

fn fill_profile(dir: &Path, tree: &Tree) {
    let home = dir.join("perfil");
    std::fs::create_dir_all(home.join("personal")).unwrap();
    tree.save(&home.join("sessions.json")).unwrap();
    // (Sin editor de verdad: la copia la escribe la prueba.)
    let settings = r#"{"idioma": "es", "avisar_versiones": false, "restaurar_pestanas": true,
        "tema_automatico": false, "editor": "true"}"#;
    std::fs::write(home.join("settings.json"), settings).unwrap();
}

fn folder(dir: &Path, name: &str, files: &[&str]) -> PathBuf {
    let folder = dir.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    for file in files {
        std::fs::write(folder.join(file), format!("{file}\n")).unwrap();
    }
    folder
}

fn save_tabs(dir: &Path, tabs: serde_json::Value) {
    let state = serde_json::json!({ "pestanas": tabs, "activa": 0 });
    std::fs::write(dir.join("perfil/state.json"), state.to_string()).unwrap();
}

// --- La aplicación, sin ventana -------------------------------------------------

struct Screen {
    app: App,
    ctx: egui::Context,
    frame: eframe::Frame,
    started: Instant,
    /// Lo que se adelanta el reloj entre un clic y otro, para que no cuenten
    /// como uno doble.
    ahead: f64,
    /// Textos pintados en el último fotograma y dónde.
    texts: Vec<(String, egui::Rect)>,
    state: PathBuf,
    edit: PathBuf,
}

impl Screen {
    /// Abierta, sin crear el baúl que ofrece (hasta entonces no se reabre
    /// nada).
    fn open(dir: &Path) -> Self {
        let mut screen = Self::start(dir);
        screen.wait("el diálogo del baúl", |s| s.sees("Ahora no"));
        screen.click("Ahora no");
        screen
    }

    fn start(dir: &Path) -> Self {
        let home = dir.join("perfil");
        // SAFETY: las pruebas de este fichero van de una en una.
        unsafe {
            std::env::set_var("GODREMOTE_HOME", &home);
            std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.join("known_hosts"));
            std::env::set_var("HOME", home.join("personal"));
            std::env::remove_var("SSH_AUTH_SOCK");
        }
        godremote::i18n::set(godremote::i18n::Lang::Es);
        let ctx = egui::Context::default();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .build()
            .unwrap();
        let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), rt);
        Self {
            app,
            ctx,
            frame: eframe::Frame::_new_kittest(),
            started: Instant::now(),
            ahead: 0.0,
            texts: vec![],
            state: home.join("state.json"),
            edit: home.join("edit"),
        }
    }

    fn frame_with(&mut self, edit: impl FnOnce(&mut egui::RawInput)) {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 860.0),
            )),
            time: Some(self.started.elapsed().as_secs_f64() + self.ahead),
            focused: true,
            ..Default::default()
        };
        edit(&mut input);
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut output = self.ctx.run_ui(input, |ui| {
            eframe::App::logic(app, ui.ctx(), frame);
            eframe::App::ui(app, ui, frame);
        });
        // No hay nadie que pinte: las texturas se descartan a propósito.
        output.textures_delta.clear();
        fn collect(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    out.push((text.galley.text().to_string(), rect));
                }
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        self.texts.clear();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut self.texts);
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame_with(|_| {});
        }
    }

    fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(text))
    }

    fn all_texts(&self) -> Vec<&str> {
        self.texts.iter().map(|(t, _)| t.as_str()).collect()
    }

    /// Espera a que pase algo.
    fn wait(&mut self, what: &str, until: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.frame_with(|_| {});
            if until(self) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "no ha llegado {what}; se ve {:?}",
                self.all_texts()
            );
        }
    }

    /// Deja pasar el tiempo comprobando que algo no pasa.
    fn never(&mut self, what: &str, time: Duration, happens: impl Fn(&Self) -> bool) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.frame_with(|_| {});
            assert!(!happens(self), "{what}; se ve {:?}", self.all_texts());
        }
    }

    /// Dónde está pintado un texto: el que coincide entero o, si no, uno que lo
    /// contenga (el último, que es el que queda encima).
    fn rect_of(&self, text: &str) -> egui::Rect {
        let mut texts = self.texts.iter().rev();
        let exact = texts.clone().find(|(t, _)| t == text);
        match exact.or_else(|| texts.find(|(t, _)| t.contains(text))) {
            Some((_, rect)) => *rect,
            None => panic!("no se ve {text:?} entre {:?}", self.all_texts()),
        }
    }

    fn press(&mut self, text: &str, button: egui::PointerButton) {
        self.settle();
        let pos = self.rect_of(text).center();
        self.ahead += 1.0;
        let press = move |pressed| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame_with(|i| i.events.push(egui::Event::PointerMoved(pos)));
        self.frame_with(|i| i.events.push(press(true)));
        self.frame_with(|i| i.events.push(press(false)));
        self.settle();
    }

    fn click(&mut self, text: &str) {
        self.press(text, egui::PointerButton::Primary);
    }

    fn right_click(&mut self, text: &str) {
        self.press(text, egui::PointerButton::Secondary);
    }

    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        for pressed in [true, false] {
            self.frame_with(|i| {
                let held = if pressed {
                    modifiers
                } else {
                    egui::Modifiers::NONE
                };
                i.events.push(egui::Event::ModifiersChanged(held));
                i.events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                });
            });
        }
        self.settle();
    }

    /// Sustituye lo que haya en el campo que tiene el foco y acepta.
    fn enter(&mut self, text: &str) {
        self.key(egui::Key::A, egui::Modifiers::COMMAND);
        self.frame_with(|i| i.events.push(egui::Event::Text(text.to_string())));
        self.settle();
        self.key(egui::Key::Enter, egui::Modifiers::NONE);
    }

    /// Las pestañas que se reabrirían la próxima vez.
    fn saved(&self) -> serde_json::Value {
        let text = std::fs::read_to_string(&self.state).unwrap_or_default();
        serde_json::from_str::<serde_json::Value>(&text).unwrap_or_default()["pestanas"].take()
    }

    /// La copia de este equipo de un fichero abierto con «Editar».
    fn copy_of(&self, name: &str) -> Option<PathBuf> {
        let folders = std::fs::read_dir(&self.edit).ok()?;
        let copies = folders.flatten().map(|folder| folder.path().join(name));
        copies.into_iter().find(|copy| copy.exists())
    }

    /// Se abre un fichero con «Editar» y se espera a tener su copia.
    fn edit(&mut self, name: &str) -> PathBuf {
        self.right_click(&format!("📄 {name}"));
        self.click("📝 Editar");
        self.wait("la copia en el editor", |s| s.sees("se sube al guardar"));
        self.copy_of(name).expect("la copia")
    }

    fn connected(&mut self, file: &str) {
        self.wait(&format!("la vuelta a la carpeta de {file}"), |s| {
            s.sees(file) && !s.sees("Desconectado") && !s.sees("Reconectando")
        });
    }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

// --- Las pruebas ------------------------------------------------------------------

/// Se reabre en sus carpetas, se cae y vuelve sola a ellas, con lo que estaba
/// marcado.
#[test]
fn a_dropped_explorer_comes_back_by_itself_where_it_was() {
    let Some(profile) = Profile::start() else {
        return;
    };
    let datos = profile.folder("servidor/datos", &["uno.txt", "dos.txt"]);
    let project = profile.folder("perfil/personal/proyecto", &["local.txt"]);
    let (id, relay) = (&profile.datos.0, &profile.datos.1);
    let tabs = serde_json::json!([{
        "sesion": id, "tipo": "sftp",
        "ruta": datos, "carpeta_local": "~/proyecto",
    }]);
    profile.saved_tabs(tabs.clone());
    let mut s = profile.open();
    s.wait("las dos carpetas", |s| {
        s.sees("uno.txt") && s.sees("local.txt")
    });
    s.click("📄 uno.txt");
    assert_eq!(relay.connections(), 1);

    relay.cut(false);
    s.wait("el aviso de la caída", |s| s.sees("Desconectado"));
    assert!(s.sees("Se perdió la conexión con el servidor") && s.sees("⟳ Reconectar"));
    assert!(s.sees("uno.txt") && s.sees("dos.txt") && s.sees("local.txt"));
    s.wait("la cuenta atrás", |s| s.sees("intento 1 de 6"));
    s.connected("uno.txt");
    assert_eq!(relay.connections(), 2);
    // Sigue marcado lo que lo estaba, y va a la carpeta de este equipo que se
    // veía.
    s.click("⬅ Descargar");
    s.wait("la descarga", |s| s.sees("Completada"));
    assert_eq!(read(&project.join("uno.txt")), "uno.txt\n");
    assert_eq!(s.saved(), tabs);
}

/// Con otro servidor a la izquierda, cada uno cae y vuelve por su cuenta, y
/// después los dos a la vez.
#[test]
fn both_servers_of_a_tab_come_back_to_their_folders() {
    let Some(profile) = Profile::start() else {
        return;
    };
    let datos = profile.folder("servidor/datos", &["uno.txt"]);
    let copias = profile.folder("servidor/copias", &["vieja.tar"]);
    profile.saved_tabs(serde_json::json!([{
        "sesion": profile.datos.0, "tipo": "sftp", "ruta": datos,
        "panel_izquierdo": profile.copias.0, "carpeta_izquierda": copias,
    }]));
    let mut s = profile.open();
    let both = |s: &Screen| s.sees("uno.txt") && s.sees("vieja.tar");
    s.wait("los dos servidores", both);

    profile.copias.1.cut(false);
    s.wait("la caída de la izquierda", |s| s.sees("Desconectado"));
    assert!(both(&s) && s.sees("🖥 Volver a este equipo"));
    // El de la derecha, mientras, sigue funcionando.
    std::fs::write(datos.join("nuevo.txt"), "nuevo").unwrap();
    s.click("⟳");
    s.wait("lo nuevo", |s| s.sees("nuevo.txt"));
    s.connected("vieja.tar");
    assert_eq!(profile.copias.1.connections(), 2);
    assert_eq!(profile.datos.1.connections(), 1);

    for relay in [&profile.datos.1, &profile.copias.1] {
        relay.cut(false);
    }
    s.wait("la caída de los dos", |s| s.sees("Desconectado"));
    s.connected("nuevo.txt");
    s.wait("los dos otra vez", both);
    assert_eq!(profile.copias.1.connections(), 3);
    assert_eq!(profile.datos.1.connections(), 2);
    // Y de ida y vuelta entre los dos.
    s.click("📄 vieja.tar");
    s.click("Copiar ➡");
    s.wait("la copia", |s| s.sees("Completada"));
    assert_eq!(read(&datos.join("vieja.tar")), "vieja.tar\n");

    // Si se ha dejado de intentar, el menú de la pestaña los trae a los dos.
    for relay in [&profile.datos.1, &profile.copias.1] {
        relay.cut(true);
    }
    let count = |s: &Screen, text| s.all_texts().iter().filter(|t| **t == text).count();
    for left in [2, 1] {
        s.wait("las cuentas atrás", |s| count(s, "Cancelar") == left);
        s.click("Cancelar");
    }
    for relay in [&profile.datos.1, &profile.copias.1] {
        relay.up();
    }
    s.never("siguen intentándolo", Duration::from_secs(3), |s| {
        count(s, "Desconectado") != 2
    });
    s.right_click("📂 copias 🔀 datos");
    s.click("🔄 Reconectar");
    s.connected("nuevo.txt");
    s.wait("los dos otra vez", both);
    assert_eq!(profile.copias.1.connections(), 4);
    assert_eq!(profile.datos.1.connections(), 3);
}

/// Mientras el servidor no contesta se sigue intentando; si al volver la
/// carpeta ya no está, se enseña la más cercana y se dice.
#[test]
fn a_folder_deleted_meanwhile_gives_way_to_the_nearest_one() {
    let Some(profile) = Profile::start() else {
        return;
    };
    let datos = profile.folder("servidor/datos", &["uno.txt"]);
    let deep = profile.folder("servidor/datos/dentro/mas", &["hondo.txt"]);
    let relay = &profile.datos.1;
    profile.saved_tabs(serde_json::json!([
        { "sesion": profile.datos.0, "tipo": "sftp", "ruta": deep }
    ]));
    let mut s = profile.open();
    s.wait("la carpeta", |s| s.sees("hondo.txt"));
    relay.cut(true);
    s.wait("el segundo intento", |s| s.sees("intento 2 de 6"));
    assert!(s.sees("hondo.txt"));
    std::fs::remove_dir_all(datos.join("dentro")).unwrap();
    relay.up();
    s.connected("uno.txt");
    let told = format!("Ya no se puede abrir {}", deep.display());
    let shown = format!("se enseña {}, la más cercana", datos.display());
    assert!(s.sees(&told) && s.sees(&shown), "{:?}", s.all_texts());
}

/// Si hay que escribir algo para entrar, no se insiste ni se llena la pantalla
/// de preguntas: queda el botón, y con él vuelve a la misma carpeta.
#[test]
fn without_a_stored_secret_it_waits_for_the_button() {
    let Some(profile) = Profile::with_passphrase(PASSPHRASE) else {
        return;
    };
    let datos = profile.folder("servidor/datos", &["uno.txt"]);
    let relay = &profile.datos.1;
    profile.saved_tabs(serde_json::json!([
        { "sesion": profile.datos.0, "tipo": "sftp", "ruta": datos }
    ]));
    let mut s = profile.open();
    let asks = |s: &Screen| s.sees("Aceptar");
    s.wait("la pregunta", asks);
    s.enter(PASSPHRASE);
    s.wait("la carpeta", |s| s.sees("uno.txt"));

    relay.cut(false);
    s.wait("por qué no vuelve", |s| {
        s.sees("Hace falta escribir la contraseña")
    });
    let tried = relay.connections();
    s.never(
        "no se pregunta ni se insiste",
        Duration::from_secs(8),
        |s| asks(s) || s.sees("Reconectando"),
    );
    assert_eq!(relay.connections(), tried);
    assert!(s.sees("uno.txt") && s.sees("Desconectado"));

    s.click("⟳ Reconectar");
    s.wait("la pregunta otra vez", asks);
    s.enter(PASSPHRASE);
    s.connected("uno.txt");
}

/// Si la clave está en el baúl y se ha bloqueado, se espera a que se abra: ni
/// se conecta sin ella ni se gastan los intentos.
#[test]
fn a_locked_vault_is_waited_for() {
    const MASTER: &str = "la-maestra";
    let Some(profile) = Profile::with_passphrase(PASSPHRASE) else {
        return;
    };
    let datos = profile.folder("servidor/datos", &["uno.txt"]);
    let relay = &profile.datos.1;
    let mut vault = Vault::create(&profile.file("vault.json"), MASTER).unwrap();
    let (stored, _) =
        credentials::create_key(&mut vault, "La de datos", &read(&profile.key), PASSPHRASE)
            .unwrap();
    drop(vault);
    let mut tree = profile.tree.clone();
    for node in &mut tree.nodes {
        if let Node::Session(session) = node {
            session.key_path.clear();
            session.key_credential = Some(stored);
        }
    }
    tree.save(&profile.file("sessions.json")).unwrap();
    profile.saved_tabs(serde_json::json!([
        { "sesion": profile.datos.0, "tipo": "sftp", "ruta": datos }
    ]));
    let mut s = Screen::start(profile.dir.path());
    s.wait("el baúl", |s| s.sees("Desbloquear baúl"));
    s.enter(MASTER);
    s.wait("la carpeta", |s| s.sees("uno.txt"));

    s.click("🔐 Baúl");
    s.click("Bloquear");
    let before = relay.connections();
    relay.cut(false);
    let asks = |s: &Screen| s.sees("Para conectar con una credencial guardada");
    s.wait("la pregunta del baúl", asks);
    s.never("no espera al baúl", Duration::from_secs(4), |s| {
        relay.connections() > before || !asks(s)
    });
    s.enter(MASTER);
    s.connected("uno.txt");
    assert_eq!(relay.connections(), before + 1);
}

/// En un espacio de trabajo, cada explorador vuelve también a sus carpetas.
#[test]
fn a_workspace_brings_back_the_folders() {
    let Some(profile) = Profile::start() else {
        return;
    };
    let datos = profile.folder("servidor/datos", &["uno.txt"]);
    let copias = profile.folder("servidor/copias", &["vieja.tar"]);
    let mut workspace = Workspace::new("Guardia");
    let tab = serde_json::json!({
        "sesion": profile.datos.0, "tipo": "sftp", "ruta": datos,
        "panel_izquierdo": profile.copias.0, "carpeta_izquierda": copias,
    });
    workspace.tabs = vec![serde_json::from_value(tab).unwrap()];
    let id = workspace.id;
    let mut store = WorkspaceStore::default();
    assert!(store.upsert(workspace));
    let home = profile.file("");
    store.save(&WorkspaceStore::file(&home)).unwrap();
    let mut settings: serde_json::Value =
        serde_json::from_str(&read(&profile.file("settings.json"))).unwrap();
    settings["espacio_al_arrancar"] = serde_json::json!(id);
    std::fs::write(profile.file("settings.json"), settings.to_string()).unwrap();
    let mut s = profile.open();
    s.wait("las dos carpetas", |s| {
        s.sees("uno.txt") && s.sees("vieja.tar")
    });
}

/// Lo que se guarda en el editor de fuera durante el corte se sube al volver;
/// si el del servidor ha cambiado, se pregunta con cuál quedarse.
#[test]
fn what_is_edited_outside_during_the_outage_is_not_lost() {
    let Some(profile) = Profile::start() else {
        return;
    };
    let datos = profile.folder("servidor/datos", &["uno.txt"]);
    let there = datos.join("uno.txt");
    let relay = &profile.datos.1;
    profile.saved_tabs(serde_json::json!([
        { "sesion": profile.datos.0, "tipo": "sftp", "ruta": datos }
    ]));
    let mut s = profile.open();
    s.wait("la carpeta", |s| s.sees("uno.txt"));
    let copy = s.edit("uno.txt");
    assert_eq!(read(&copy), "uno.txt\n");

    // Solo ha cambiado aquí: se sube sin preguntar.
    relay.cut(true);
    s.wait("la caída", |s| s.sees("Desconectado"));
    std::fs::write(&copy, "guardado durante el corte\n").unwrap();
    s.wait("que se sepa", |s| s.sees("se subirá al volver a conectar"));
    assert_eq!(read(&there), "uno.txt\n");
    relay.up();
    s.wait("la subida", |s| s.sees("Subido a las"));
    assert_eq!(read(&there), "guardado durante el corte\n");

    // En los dos lados: se pregunta, y mientras no se pisa nada.
    let clash = |s: &mut Screen, mine: &str, theirs: &str| {
        relay.cut(true);
        s.wait("la caída", |s| s.sees("Desconectado"));
        std::fs::write(&copy, mine).unwrap();
        std::fs::write(&there, theirs).unwrap();
        relay.up();
        s.wait("la pregunta", |s| s.sees("ha cambiado en el servidor"));
        assert_eq!(read(&there), theirs);
        assert!(s.sees("Tu copia") && s.sees(&format!("{} B", mine.len())));
        assert!(s.sees("En el servidor") && s.sees(&format!("{} B", theirs.len())));
    };
    clash(&mut s, "lo mío\n", "lo que ha puesto otro\n");
    s.click("Subir la mía");
    s.wait("la subida", |s| s.sees("Subido a las"));
    assert_eq!(read(&there), "lo mío\n");
    clash(&mut s, "lo mío, otra vez\n", "lo de otro, que ahora vale\n");
    s.click("Traer la del servidor");
    s.wait("la bajada", |s| s.sees("Traído del servidor a las"));
    assert_eq!(read(&copy), "lo de otro, que ahora vale\n");
    // (Y no se vuelve a subir lo que se acaba de bajar.)
    s.never("se ha subido otra vez", Duration::from_secs(2), |s| {
        s.sees("Subido a las")
    });

    // Lo mismo en los dos lados no es un conflicto.
    relay.cut(true);
    s.wait("la caída", |s| s.sees("Desconectado"));
    for path in [&copy, &there] {
        std::fs::write(path, "lo que hemos acordado\n").unwrap();
    }
    relay.up();
    s.wait("la subida", |s| {
        assert!(!s.sees("ha cambiado en el servidor"));
        s.sees("Subido a las")
    });

    // Al cerrar sin haberlo subido, se dice y se guarda.
    relay.cut(true);
    s.wait("la caída", |s| s.sees("Desconectado"));
    std::fs::write(&copy, "sin subir\n").unwrap();
    s.right_click("📂 datos (SFTP)");
    s.click("Cerrar");
    s.wait("el aviso", |s| s.sees("Hay un fichero con cambios"));
    assert!(s.sees(&copy.display().to_string()), "{:?}", s.all_texts());
    s.click("Cancelar");
    assert!(s.sees("Desconectado"), "se ha cerrado de todas formas");
    s.right_click("📂 datos (SFTP)");
    s.click("Cerrar");
    s.click("Cerrar");
    s.wait("dónde ha quedado", |s| s.sees("la copia se queda en"));
    assert!(!s.sees("Desconectado"));
    assert_eq!(read(&copy), "sin subir\n");
}

/// Si lo que se corta es la subida de lo editado, al volver se sube entero: el
/// trozo que se quedó en el servidor es nuestro, y no se pregunta por él.
#[test]
fn an_edit_cut_halfway_is_uploaded_again() {
    let Some(profile) = Profile::start() else {
        return;
    };
    let datos = profile.folder("servidor/datos", &["uno.txt"]);
    let there = datos.join("uno.txt");
    let relay = &profile.datos.1;
    profile.saved_tabs(serde_json::json!([
        { "sesion": profile.datos.0, "tipo": "sftp", "ruta": datos }
    ]));
    let mut s = profile.open();
    s.wait("la carpeta", |s| s.sees("uno.txt"));
    let copy = s.edit("uno.txt");
    let big = "una línea cualquiera del fichero\n".repeat(800_000);
    relay.cut_after(9_000_000);
    std::fs::write(&copy, &big).unwrap();
    s.wait("el corte", |s| s.sees("se subirá al volver a conectar"));
    let half = std::fs::metadata(&there).unwrap().len();
    assert!(half > 1_000_000 && half < big.len() as u64, "{half}");
    s.wait("la subida", |s| {
        assert!(!s.sees("ha cambiado en el servidor"));
        s.sees("Subido a las")
    });
    assert!(read(&there) == big);
}

/// Una copia grande que se corta queda apuntada como fallida y se puede repetir
/// desde donde iba.
#[test]
fn a_big_upload_cut_halfway_can_be_resumed() {
    let Some(profile) = Profile::start() else {
        return;
    };
    let datos = profile.folder("servidor/datos", &["uno.txt"]);
    let project = profile.folder("perfil/personal/proyecto", &[]);
    let big: Vec<u8> = (0..40_000_000_u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(project.join("grande.bin"), &big).unwrap();
    let relay = &profile.datos.1;
    profile.saved_tabs(serde_json::json!([{
        "sesion": profile.datos.0, "tipo": "sftp",
        "ruta": datos, "carpeta_local": "~/proyecto",
    }]));
    let mut s = profile.open();
    s.wait("las carpetas", |s| {
        s.sees("uno.txt") && s.sees("grande.bin")
    });
    s.click("📄 grande.bin");
    relay.cut_after(12_000_000);
    s.click("Subir ➡");
    s.wait("el corte", |s| s.sees("Error: Se perdió la conexión"));
    s.connected("uno.txt");
    let half = std::fs::metadata(datos.join("grande.bin")).unwrap().len();
    assert!(half > 1_000_000 && half < big.len() as u64, "{half}");
    // No se repite sola.
    s.never("se ha repetido sola", Duration::from_secs(2), |s| {
        !s.sees("Error: Se perdió la conexión")
    });

    s.click("Repetir");
    s.wait("la pregunta", |s| s.sees("Reanudar"));
    s.click("Reanudar");
    s.wait("el final", |s| s.sees("Completada"));
    assert!(std::fs::read(datos.join("grande.bin")).unwrap() == big);
}

/// El modo sudo no vuelve solo, y se dice.
#[test]
fn sudo_mode_does_not_come_back_by_itself() {
    if find_program("sudo").is_none() {
        eprintln!("OMITIDA: hace falta sudo");
        return;
    }
    let Some(profile) = Profile::start() else {
        return;
    };
    let datos = profile.folder("servidor/datos", &["uno.txt"]);
    profile.saved_tabs(serde_json::json!([
        { "sesion": profile.datos.0, "tipo": "sftp", "ruta": datos }
    ]));
    let mut s = profile.open();
    s.wait("la carpeta", |s| s.sees("uno.txt"));
    s.click("sudo");
    s.wait("el modo sudo", |s| s.sees("⚠ con sudo"));
    profile.datos.1.cut(false);
    s.wait("la caída", |s| s.sees("Desconectado"));
    s.connected("uno.txt");
    s.wait("el aviso", |s| s.sees("el modo sudo se queda apagado"));
}

/// El que salió de un terminal vuelve con él y por su misma conexión.
#[test]
fn an_explorer_of_a_terminal_comes_back_with_it() {
    let Some(profile) = Profile::start() else {
        return;
    };
    let datos = profile.folder("servidor/datos", &["uno.txt"]);
    let relay = &profile.datos.1;
    profile.saved_tabs(serde_json::json!([
        { "sesion": profile.datos.0, "tipo": "terminal" }
    ]));
    let mut s = profile.open();
    s.wait("el terminal", |s| s.sees("Conectado"));
    s.click("📂 SFTP");
    s.wait("el explorador", |s| s.sees("⬅ Descargar"));
    s.connected("⬅ Descargar");
    assert_eq!(relay.connections(), 1, "va por la conexión del terminal");
    // A su carpeta, por la barra de la ruta (la de la derecha).
    s.right_click("⬅ Descargar");
    let path = s.saved()[1]["ruta"].as_str().unwrap().to_string();
    s.click(&path);
    s.enter(&datos.display().to_string());
    s.wait("su carpeta", |s| s.sees("uno.txt"));

    relay.cut(true);
    s.wait("la caída", |s| s.sees("Desconectado"));
    s.never("no conecta por su cuenta", Duration::from_secs(4), |_| {
        relay.connections() > 1
    });
    relay.up();
    s.connected("uno.txt");
    assert_eq!(relay.connections(), 2, "por la del terminal");
}

/// En FTP nadie avisa del corte: se nota al usarla, y entonces se vuelve a
/// conectar sin salir de la carpeta. El «Reconectar» del menú también vuelve a
/// ella.
#[cfg(feature = "ftp")]
#[test]
fn ftp_reconnects_when_it_is_used() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let Some(ftpd) = common::vsftpd::Ftpd::start(common::vsftpd::Mode::Plain) else {
        return;
    };
    let relay = Relay::start(ftpd.port());
    let dir = tempfile::tempdir().unwrap();
    // (Lo que ve el usuario anónimo.)
    let shared = folder(ftpd.dir.path(), "anonimo/publico", &["uno.txt"]);
    let mut session = ftpd.session();
    session.port = relay.port;
    session.ftp.anonymous = true;
    session.ftp.plain_ok = true;
    let id = session.id;
    fill_profile(
        dir.path(),
        &Tree {
            nodes: vec![Node::Session(session)],
        },
    );
    save_tabs(
        dir.path(),
        serde_json::json!([{ "sesion": id, "tipo": "ftp", "ruta": "/publico" }]),
    );
    let mut s = Screen::open(dir.path());
    s.wait("la carpeta", |s| s.sees("uno.txt"));

    relay.cut(false);
    std::fs::write(shared.join("dos.txt"), "dos").unwrap();
    s.never("no se entera", Duration::from_secs(1), |s| {
        s.sees("Desconectado")
    });
    let before = relay.connections();
    s.click("⟳");
    s.wait("lo nuevo", |s| s.sees("dos.txt"));
    assert!(relay.connections() > before && !s.sees("No se pudo listar"));

    // Con el servidor apagado se dice; al volver, basta con usarla.
    relay.cut(true);
    s.click("⟳");
    s.wait("el error", |s| s.sees("No se pudo listar /publico"));
    relay.up();
    std::fs::write(shared.join("tres.txt"), "tres").unwrap();
    s.click("⟳");
    s.wait("lo nuevo", |s| s.sees("tres.txt"));
    assert!(
        !s.sees("No se pudo listar"),
        "el error ya no viene a cuento"
    );

    // Con el botón del menú de la pestaña, a la misma carpeta.
    relay.cut(false);
    s.right_click("🗄 ftp (FTP)");
    s.click("🔄 Reconectar");
    s.connected("tres.txt");
    assert_eq!(s.saved()[0]["ruta"], "/publico");
}
