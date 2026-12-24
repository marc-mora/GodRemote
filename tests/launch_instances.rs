//! Abrir GodRemote desde fuera con la ventana ya abierta: dos procesos de
//! verdad, bajo un Xvfb y con una carpeta de datos temporal. La segunda
//! invocación le pasa sus destinos a la ventana abierta y termina con 0, y
//! la ventana los abre (se ve llegar la conexión a un puerto local). Lo
//! tecleado se abre sin más; un enlace espera a que se confirme.
//!
//! Se omite sola si faltan Xvfb o xdotool.
#![cfg(target_os = "linux")]

mod common;

use std::io::ErrorKind;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use common::{Killed, find_program};

const PASSWORD: &str = "clave-de-prueba";

/// El ejecutable de la edición que se está probando.
fn program() -> PathBuf {
    PathBuf::from(
        option_env!("CARGO_BIN_EXE_godremote")
            .or(option_env!("CARGO_BIN_EXE_godremote-reforzado"))
            .expect("ejecutable de GodRemote"),
    )
}

/// Un puerto local que apunta las conexiones que le llegan.
struct Port(TcpListener);

impl Port {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        Self(listener)
    }

    fn number(&self) -> u16 {
        self.0.local_addr().unwrap().port()
    }

    /// ¿Llega una conexión antes de `within`?
    fn reached(&self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        loop {
            match self.0.accept() {
                Ok(_) => return true,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => panic!("puerto de pruebas: {e}"),
            }
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

struct Fixture {
    display: common::XDisplay,
    home: tempfile::TempDir,
}

impl Fixture {
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(program());
        command
            .args(args)
            .env("DISPLAY", self.display.name())
            .env("GODREMOTE_HOME", self.home.path())
            .env("HOME", self.home.path())
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("XDG_RUNTIME_DIR")
            .env_remove("GODREMOTE_CAPTURA")
            .stdin(Stdio::null());
        command
    }

    /// Otra invocación, que debe pasar sus destinos y terminar enseguida.
    fn hand_over(&self, args: &[&str]) {
        let started = Instant::now();
        let output = self.command(args).output().unwrap();
        assert!(
            output.status.success(),
            "{args:?} terminó con {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{args:?} tardó {:?}: ¿ha abierto otra ventana?",
            started.elapsed()
        );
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

    /// Teclas para la ventana de GodRemote.
    fn keys(&self, keys: &[&str]) {
        let window = self.window().expect("ventana de GodRemote");
        self.xdotool(&["windowfocus", "--sync", &window]);
        for key in keys {
            self.xdotool(&["key", "--delay", "60", key]);
        }
    }

    fn type_text(&self, text: &str) {
        let window = self.window().expect("ventana de GodRemote");
        self.xdotool(&["windowfocus", "--sync", &window]);
        self.xdotool(&["type", "--delay", "40", text]);
    }

    fn recents(&self) -> String {
        std::fs::read_to_string(self.home.path().join("recientes.json")).unwrap_or_default()
    }
}

fn wait_for(what: &str, within: Duration, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + within;
    while !ready() {
        assert!(Instant::now() < deadline, "no llegó: {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_second_invocation_hands_its_targets_to_the_open_window() {
    if let Some(missing) = ["Xvfb", "xdotool"]
        .into_iter()
        .find(|p| find_program(p).is_none())
    {
        eprintln!("OMITIDA: falta {missing}");
        return;
    }
    // El ejecutable de la carpeta de compilación puede compartirse entre
    // varias copias del código: debe ser uno que entienda los enlaces.
    let help = Command::new(program()).arg("--help").output().unwrap();
    assert!(
        String::from_utf8_lossy(&help.stdout).contains("--enlace"),
        "{} no es de esta compilación (otra lo ha sustituido en la carpeta de compilación \
         compartida): vuelve a compilar y a lanzar la prueba",
        program().display()
    );

    let fixture = Fixture {
        display: common::start_xvfb(common::free_display(), "1280x800x24", &[]),
        home: tempfile::tempdir().unwrap(),
    };
    let home = fixture.home.path();
    std::fs::write(
        home.join("settings.json"),
        r#"{"idioma": "es", "avisar_versiones": false, "restaurar_pestanas": false}"#,
    )
    .unwrap();
    // Un baúl con contraseña conocida: se desbloquea tecleándola.
    godremote::vault::Vault::create(&home.join("vault.json"), PASSWORD).unwrap();
    // (Que no salgan las novedades de la versión.)
    godremote::whats_new::mark_seen(home).unwrap();

    // La ventana abierta, y su canal.
    let _first = Killed(
        fixture
            .command(&[])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let socket = home.join("instancia.sock");
    wait_for("el canal de la ventana", Duration::from_secs(60), || {
        socket.exists()
    });
    assert_socket_is_private(&socket);
    wait_for("la ventana", Duration::from_secs(60), || {
        fixture.window().is_some()
    });

    // Mientras el baúl pide su contraseña, llegan un destino tecleado y un
    // enlace: esperan en la cola.
    let typed = Port::new();
    let link = Port::new();
    let later = Port::new();
    fixture.hand_over(&["ssh", &format!("ana@127.0.0.1:{}", typed.number())]);
    fixture.hand_over(&[
        "--enlace",
        &format!("ssh://ana:no-se-usa@127.0.0.1:{}", link.number()),
    ]);
    assert!(!typed.reached(Duration::from_millis(500)));

    // Con el baúl abierto, lo tecleado se abre sin preguntar.
    let mut unlocked = false;
    for _ in 0..4 {
        fixture.type_text(PASSWORD);
        fixture.keys(&["Return"]);
        if typed.reached(Duration::from_secs(20)) {
            unlocked = true;
            break;
        }
    }
    assert!(unlocked, "la ventana no abrió el destino tecleado");

    // El enlace, no: espera la confirmación. Escape la cancela, y la cola
    // sigue con lo siguiente que llegue.
    assert!(!link.reached(Duration::from_secs(2)));
    fixture.keys(&["Escape"]);
    fixture.hand_over(&["ssh", &format!("ana@127.0.0.1:{}", later.number())]);
    assert!(
        later.reached(Duration::from_secs(30)),
        "la ventana no abrió el destino que llegó después"
    );
    assert!(!link.reached(Duration::from_millis(500)));

    // Como la conexión rápida: entran en «Recientes».
    wait_for("los recientes", Duration::from_secs(10), || {
        let recents = fixture.recents();
        recents.contains(&typed.number().to_string())
            && recents.contains(&later.number().to_string())
    });
    assert!(!fixture.recents().contains(&link.number().to_string()));
    assert!(!fixture.recents().contains("no-se-usa"));

    // Lo que no se entiende no llega a la ventana: error y código distinto
    // de cero. (Sin pantalla, para que el aviso no espere a nadie.)
    let output = fixture
        .command(&["ssh://-oProxyCommand=calc"])
        .env_remove("DISPLAY")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&output.stderr).trim().is_empty());
    assert!(!link.reached(Duration::from_millis(300)));
}

fn assert_socket_is_private(socket: &Path) {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    let metadata = std::fs::metadata(socket).unwrap();
    assert!(metadata.file_type().is_socket());
    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
}
