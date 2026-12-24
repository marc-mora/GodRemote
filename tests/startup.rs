//! El arranque, con la aplicación de verdad: bajo un Xvfb y con una carpeta
//! de datos temporal.
//!
//! - Las novedades de la versión salen una vez, después de contestar al baúl
//!   y de reabrir las pestañas; por delante de ellas, pero detrás de lo que
//!   se haya pedido en la línea de órdenes. No se guardan con las pestañas.
//! - Las copias programadas y los ficheros vigilados esperan al baúl: usan
//!   lo que hay dentro. (Con el sshd de pruebas.)
//!
//! Se omiten solas si faltan Xvfb o xdotool y, las de sshd, si falta o no se
//! ejecutan como root.
#![cfg(target_os = "linux")]

mod common;

use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use godremote::sftp::schedule::CopyTask;
use godremote::sftp::watch::{Watched, Watchlist};
use serde_json::{Value, json};
use uuid::Uuid;

use common::{Killed, find_program, is_root, start_sshd};

const PASSWORD: &str = "clave-de-prueba";

/// El ejecutable de la edición que se está probando.
fn program() -> PathBuf {
    PathBuf::from(
        option_env!("CARGO_BIN_EXE_godremote")
            .or(option_env!("CARGO_BIN_EXE_godremote-reforzado"))
            .expect("ejecutable de GodRemote"),
    )
}

fn wait_for(what: &str, within: Duration, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + within;
    while !ready() {
        assert!(Instant::now() < deadline, "no llegó: {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn pause(milliseconds: u64) {
    std::thread::sleep(Duration::from_millis(milliseconds));
}

fn read_json(path: &Path) -> Value {
    std::fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or(Value::Null)
}

struct Fixture {
    display: common::XDisplay,
    home: tempfile::TempDir,
    /// Lo que no es de la carpeta de datos: el ejecutable, con un nombre
    /// propio (el de la carpeta de compilación lo puede sustituir otra a
    /// mitad de la prueba), y una shell que apunta cada terminal local que
    /// se abre.
    aside: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Option<Self> {
        let missing = ["Xvfb", "xdotool"]
            .into_iter()
            .find(|p| find_program(p).is_none());
        if let Some(missing) = missing {
            eprintln!("OMITIDA: falta {missing}");
            return None;
        }
        let aside = tempfile::tempdir().unwrap();
        let own = aside.path().join("godremote");
        common::own_program(&program(), &own);
        let shell = aside.path().join("shell");
        let marks = aside.path().join("marcas");
        std::fs::write(
            &shell,
            format!("#!/bin/sh\necho >> '{}'\nexec /bin/sh\n", marks.display()),
        )
        .unwrap();
        std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
        Some(Self {
            display: common::start_xvfb(common::free_display(), "1280x800x24", &[]),
            home: tempfile::tempdir().unwrap(),
            aside,
        })
    }

    fn file(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    /// Un perfil que ya se ha usado, con su baúl y estos ajustes además de
    /// los de siempre.
    fn used(&self, settings: Value) -> godremote::vault::Vault {
        let mut all = json!({
            "idioma": "es", "avisar_versiones": false, "confirmar_cierre": false,
        });
        all.as_object_mut()
            .unwrap()
            .extend(settings.as_object().unwrap().clone());
        std::fs::write(self.file("settings.json"), all.to_string()).unwrap();
        // (La felicitación de estas fechas taparía lo que se mira.)
        std::fs::write(self.file("felicitacion.json"), r#"{"no_volver": true}"#).unwrap();
        godremote::vault::Vault::create(&self.file("vault.json"), PASSWORD).unwrap()
    }

    /// Abre GodRemote y espera a su ventana.
    fn start(&self, args: &[&str]) -> Killed {
        let _ = std::fs::remove_file(self.file("instancia.sock"));
        let process = Command::new(self.aside.path().join("godremote"))
            .args(args)
            .env("DISPLAY", self.display.name())
            .env("GODREMOTE_HOME", self.home.path())
            .env("GODREMOTE_KNOWN_HOSTS", self.aside.path().join("conocidos"))
            .env("HOME", self.home.path())
            .env("SHELL", self.aside.path().join("shell"))
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("XDG_RUNTIME_DIR")
            .env_remove("GODREMOTE_CAPTURA")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let process = Killed(process);
        wait_for("la ventana", Duration::from_secs(60), || {
            self.window().is_some() && self.file("instancia.sock").exists()
        });
        process
    }

    fn xdotool(&self, args: &[&str]) -> Output {
        Command::new("xdotool")
            .env("DISPLAY", self.display.name())
            .args(args)
            .output()
            .unwrap()
    }

    fn window(&self) -> Option<String> {
        let output = self.xdotool(&["search", "--class", "godremote"]);
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .map(str::to_string)
    }

    fn has_window(&self, title: &str) -> bool {
        let output = self.xdotool(&["search", "--name", &format!("^{title}$")]);
        !output.stdout.is_empty()
    }

    fn keys(&self, keys: &[&str]) {
        let window = self.window().expect("ventana de GodRemote");
        self.xdotool(&["windowfocus", "--sync", &window]);
        for key in keys {
            self.xdotool(&["key", "--delay", "80", key]);
        }
    }

    fn type_text(&self, text: &str) {
        let window = self.window().expect("ventana de GodRemote");
        self.xdotool(&["windowfocus", "--sync", &window]);
        self.xdotool(&["type", "--delay", "40", text]);
    }

    /// Elige algo en la paleta de órdenes.
    fn palette(&self, search: &str) {
        self.keys(&["ctrl+shift+p"]);
        pause(500);
        self.type_text(search);
        pause(500);
        self.keys(&["Return"]);
        pause(700);
    }

    /// Cierra la pestaña que está delante.
    fn close_tab(&self) {
        self.keys(&["ctrl+shift+w"]);
        pause(1000);
    }

    /// Contesta al baúl hasta que se ve que se ha abierto.
    fn unlock(&self, what: &str, done: impl Fn() -> bool) {
        for _ in 0..4 {
            self.type_text(PASSWORD);
            self.keys(&["Return"]);
            let deadline = Instant::now() + Duration::from_secs(20);
            while Instant::now() < deadline {
                if done() {
                    return;
                }
                pause(100);
            }
        }
        panic!("con el baúl abierto no llegó: {what}");
    }

    /// La última versión cuyas novedades constan como vistas.
    fn seen(&self) -> Option<String> {
        let seen = read_json(&self.file("novedades.json"));
        seen["vista"].as_str().map(str::to_string)
    }

    /// Terminales locales que se han abierto en total.
    fn shells(&self) -> usize {
        std::fs::read_to_string(self.aside.path().join("marcas"))
            .map_or(0, |marks| marks.lines().count())
    }

    /// Lo que se guarda para reabrir la próxima vez: los tipos de las
    /// pestañas y cuál estaba delante.
    fn saved_tabs(&self) -> (Vec<String>, Option<u64>) {
        let state = read_json(&self.file("state.json"));
        let kinds = state["pestanas"].as_array().map(|tabs| {
            tabs.iter()
                .map(|tab| tab["tipo"].as_str().unwrap_or_default().to_string())
                .collect()
        });
        (kinds.unwrap_or_default(), state["activa"].as_u64())
    }

    fn wait_saved_tabs(&self, kinds: &[&str], active: u64) {
        let expected = (
            kinds.iter().map(|k| k.to_string()).collect::<Vec<_>>(),
            Some(active),
        );
        let deadline = Instant::now() + Duration::from_secs(15);
        while self.saved_tabs() != expected {
            let found = self.saved_tabs();
            assert!(
                Instant::now() < deadline,
                "se esperaba {expected:?} y hay {found:?}"
            );
            pause(100);
        }
    }
}

const RUNNING: Option<&str> = Some(env!("CARGO_PKG_VERSION"));

#[test]
fn the_news_come_up_once_in_front_of_the_reopened_tabs() {
    let Some(f) = Fixture::new() else { return };
    f.used(json!({"restaurar_pestanas": true}));
    let two = json!({
        "pestanas": [{"sesion": null, "tipo": "terminal"}, {"sesion": null, "tipo": "terminal"}],
        "activa": 1,
    });
    std::fs::write(f.file("state.json"), two.to_string()).unwrap();
    {
        let _window = f.start(&[]);
        // Mientras el baúl pregunta no sale nada, y nada consta como visto.
        pause(2000);
        assert_eq!((f.seen(), f.shells()), (None, 0));
        f.unlock("las novedades", || f.seen().is_some());
        assert_eq!(f.seen().as_deref(), RUNNING);
        wait_for("los terminales", Duration::from_secs(10), || {
            f.shells() == 2
        });
        // No se guardan: la que está delante sigue siendo la que tapan.
        pause(1500);
        f.wait_saved_tabs(&["terminal", "terminal"], 1);
        // Están delante: lo primero que se cierra son ellas, y se vuelve a
        // la que tapaban.
        f.close_tab();
        f.wait_saved_tabs(&["terminal", "terminal"], 1);
        f.close_tab();
        f.wait_saved_tabs(&["terminal"], 0);
    }
    // La segunda vez no salen: delante está el terminal.
    let _window = f.start(&[]);
    f.unlock("el terminal", || f.shells() == 3);
    pause(1500);
    f.close_tab();
    f.wait_saved_tabs(&[], 0);
    // Pero se pueden volver a ver, y llevar a su propia ventana.
    f.palette("Novedades");
    assert!(!f.has_window("Novedades"));
    f.palette("Desacoplar la pestaña");
    wait_for("la ventana suelta", Duration::from_secs(15), || {
        f.has_window("Novedades")
    });
    f.wait_saved_tabs(&[], 0);
}

#[test]
fn the_news_stay_behind_what_the_command_line_asks_for() {
    let Some(f) = Fixture::new() else { return };
    f.used(json!({}));
    // Un equipo que acepta la conexión y no dice nada: su pestaña se queda
    // conectando.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let host = json!({
        "type": "session", "id": Uuid::new_v4(), "name": "callado", "protocol": "Ssh",
        "host": "127.0.0.1", "port": port, "username": "ana",
    });
    std::fs::write(
        f.file("sessions.json"),
        json!({"nodes": [host]}).to_string(),
    )
    .unwrap();
    let _window = f.start(&["--abrir", "callado"]);
    pause(1500);
    assert_eq!(f.seen(), None);
    f.unlock("las novedades", || f.seen().is_some());
    f.wait_saved_tabs(&["terminal"], 0);
    pause(1000);
    // Lo primero que se cierra es lo que se pidió: estaba delante.
    f.close_tab();
    f.wait_saved_tabs(&[], 0);
    // Y detrás, las novedades.
    f.palette("Desacoplar la pestaña");
    wait_for("la ventana suelta", Duration::from_secs(15), || {
        f.has_window("Novedades")
    });
}

/// Igual con el espacio de trabajo que se abre al arrancar.
#[test]
fn the_news_stay_behind_the_startup_workspace() {
    let Some(f) = Fixture::new() else { return };
    let id = Uuid::new_v4();
    f.used(json!({"espacio_al_arrancar": id}));
    let terminal = json!({"sesion": null, "tipo": "terminal"});
    std::fs::write(
        f.file("espacios.json"),
        json!({"espacios": [{"id": id, "nombre": "Guardia", "pestanas": [terminal]}]}).to_string(),
    )
    .unwrap();
    let _window = f.start(&[]);
    f.unlock("las novedades", || f.seen().is_some());
    f.wait_saved_tabs(&["terminal"], 0);
    pause(1000);
    f.close_tab();
    f.wait_saved_tabs(&[], 0);
    f.palette("Desacoplar la pestaña");
    wait_for("la ventana suelta", Duration::from_secs(15), || {
        f.has_window("Novedades")
    });
}

#[test]
fn a_new_installation_has_no_news() {
    let Some(f) = Fixture::new() else { return };
    // (Que no pregunte fuera si hay una versión nueva: consta como recién
    // preguntado.)
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    std::fs::write(
        f.file("version.json"),
        json!({"consultado": now}).to_string(),
    )
    .unwrap();
    let _window = f.start(&[]);
    // Se apunta al momento, sin esperar a que se cree el baúl: si esperara,
    // sería que las va a enseñar.
    wait_for("que se apunte", Duration::from_secs(10), || {
        f.seen().as_deref() == RUNNING
    });
    assert!(!f.file("vault.json").exists());
}

/// Las que usan una clave con la passphrase en el baúl fallaban al arrancar,
/// y su fallo contaba como su pasada. Y una contraseña guardada que ya no vale
/// la mandaban a la vez todos los ficheros vigilados de su equipo.
#[test]
fn copies_and_watched_files_wait_for_the_vault() {
    let Some(f) = Fixture::new() else { return };
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: el sshd de pruebas necesita sshd y root");
        return;
    }
    let passphrase = "frase de la clave";
    let dir = tempfile::tempdir().unwrap();
    let key = godremote::keys::generate(
        dir.path(),
        "id",
        godremote::keys::KeyAlgorithm::Ed25519,
        "",
        Some(passphrase),
    )
    .unwrap();
    let authorized = dir.path().join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let (_sshd, port, log) = start_sshd(
        dir.path(),
        &authorized,
        "Subsystem sftp internal-sftp\nMatch all\nPasswordAuthentication yes",
    );
    let host_key = std::fs::read_to_string(dir.path().join("host_key.pub")).unwrap();
    let host_key: Vec<&str> = host_key.split_whitespace().take(2).collect();
    std::fs::write(
        f.aside.path().join("conocidos"),
        format!("[127.0.0.1]:{port} {}\n", host_key.join(" ")),
    )
    .unwrap();
    let user = Command::new("id").arg("-un").output().unwrap().stdout;

    // Lo que hay en el servidor, y dónde se copia.
    let (origin, copied) = (dir.path().join("origen"), dir.path().join("destino"));
    std::fs::create_dir_all(&origin).unwrap();
    std::fs::create_dir_all(&copied).unwrap();
    std::fs::write(origin.join("informe.txt"), "hola").unwrap();

    let (id, stale) = (Uuid::new_v4(), Uuid::new_v4());
    let host = json!({
        "type": "session", "id": id, "name": "servidor", "protocol": "Ssh",
        "host": "127.0.0.1", "port": port, "username": String::from_utf8_lossy(&user).trim(),
        "auth": "Key", "key_path": key.path.display().to_string(),
    });
    let mut other = host.clone();
    other["id"] = json!(stale);
    other["auth"] = json!("Password");
    std::fs::write(
        f.file("sessions.json"),
        json!({"nodes": [&host, &other]}).to_string(),
    )
    .unwrap();
    let task = CopyTask {
        name: "Copia".into(),
        host: Some(id),
        remote: origin.display().to_string(),
        local: copied.display().to_string(),
        ..CopyTask::new()
    };
    let mut vault = f.used(json!({"copias_programadas": [task]}));
    let session: godremote::model::Session = serde_json::from_value(host).unwrap();
    vault.set(&session.passphrase_key(), passphrase).unwrap();
    let session: godremote::model::Session = serde_json::from_value(other).unwrap();
    vault
        .set(&session.password_key(), "la de hace un año")
        .unwrap();
    drop(vault);
    let mut files = vec![];
    for host in [id, stale] {
        for name in ["uno.txt", "dos.txt", "tres.txt"] {
            std::fs::write(origin.join(name), "hola").unwrap();
            let path = origin.join(name).display().to_string();
            files.push(Watched::new(Some(host), path));
        }
    }
    Watchlist { files }.save(&f.file("vigilados.json")).unwrap();
    godremote::whats_new::mark_seen(f.home.path()).unwrap();

    let task = || read_json(&f.file("settings.json"))["copias_programadas"][0].clone();
    let watched = || Watchlist::load(&f.file("vigilados.json")).files;
    let looked = || watched().iter().filter(|file| file.last.is_some()).count();

    let _window = f.start(&[]);
    pause(4000);
    assert_eq!(task()["ultima"], Value::Null, "{}", task());
    assert_eq!(looked(), 0, "{:?}", watched());

    f.unlock("las dos pasadas", || {
        !task()["ultima"].is_null() && looked() == 6
    });
    assert_eq!(task()["ultimo_resultado"]["bien"], true, "{}", task());
    let copy = std::fs::read_to_string(copied.join("informe.txt")).unwrap();
    assert_eq!(copy, "hola");
    for file in watched() {
        if file.host == Some(id) {
            assert_eq!(file.trouble, None);
            assert_eq!(file.seen.map(|seen| seen.size), Some(4));
        } else {
            let trouble = file.trouble.unwrap();
            assert!(trouble.contains("no se vuelve a mandar sola"), "{trouble}");
        }
    }
    let log = std::fs::read_to_string(log).unwrap();
    assert_eq!(log.matches("Failed password").count(), 1, "{log}");
}
