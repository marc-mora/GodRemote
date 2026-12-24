//! La ventana se abre como se dejó, con la aplicación de verdad y bajo un
//! Xvfb: se mueve, se cambia de tamaño, se pliegan dos carpetas y se cierra.
//! En los tres arranques siguientes está igual, sin moverse ni un punto.
//!
//! Con la barra de título propia, que se maneja sin gestor de ventanas, y
//! con la del sistema (que hace falta para maximizar) si está openbox. Se
//! omiten solas si falta algo de lo que usan.
#![cfg(target_os = "linux")]

mod common;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use godremote::ui::main_window::FILE;
use serde_json::{Value, json};
use uuid::Uuid;

use common::{Killed, find_program};

const PASSWORD: &str = "clave-de-prueba";
/// La pantalla: la ventana de la primera vez cabe con holgura.
const SCREEN: [i32; 2] = [1600, 1000];
/// Las carpetas del árbol, con un equipo cada una.
const FOLDERS: [Uuid; 3] = [Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3)];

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

struct Fixture {
    // (El gestor de ventanas, antes que la pantalla: se sueltan en orden.)
    manager: Option<Killed>,
    display: common::XDisplay,
    home: tempfile::TempDir,
}

impl Fixture {
    /// Un perfil que ya se ha usado, con su baúl y tres carpetas. Con la
    /// barra de título propia, o con la del sistema y openbox.
    fn new(own_title_bar: bool) -> Option<Self> {
        let mut needed = vec!["Xvfb", "xdotool", "xwininfo"];
        if !own_title_bar {
            needed.extend(["openbox", "wmctrl"]);
        }
        if let Some(missing) = needed.into_iter().find(|p| find_program(p).is_none()) {
            eprintln!("OMITIDA: falta {missing}");
            return None;
        }
        let home = tempfile::tempdir().unwrap();
        let write = |name: &str, content: Value| {
            std::fs::write(home.path().join(name), content.to_string()).unwrap();
        };
        write(
            "settings.json",
            json!({
                "idioma": "es", "avisar_versiones": false, "confirmar_cierre": false,
                "barra_titulo_integrada": own_title_bar,
            }),
        );
        let folders = FOLDERS.iter().enumerate().map(|(i, id)| {
            json!({
                "type": "folder", "id": id, "name": format!("Carpeta {i}"),
                "children": [{
                    "type": "session", "id": Uuid::new_v4(), "name": format!("equipo {i}"),
                    "protocol": "Ssh", "host": "127.0.0.1", "port": 1, "username": "ana",
                }],
            })
        });
        write(
            "sessions.json",
            json!({"nodes": folders.collect::<Vec<_>>()}),
        );
        godremote::vault::Vault::create(&home.path().join("vault.json"), PASSWORD).unwrap();
        // Lo que sale solo al abrir se da por visto.
        godremote::whats_new::mark_seen(home.path()).unwrap();
        write("felicitacion.json", json!({"no_volver": true}));

        let size = format!("{}x{}x24", SCREEN[0], SCREEN[1]);
        let display = common::start_xvfb(common::free_display(), &size, &[]);
        let mut fixture = Self {
            manager: None,
            display,
            home,
        };
        if !own_title_bar {
            let manager = fixture.command("openbox").spawn().unwrap();
            fixture.manager = Some(Killed(manager));
            wait_for("openbox", Duration::from_secs(20), || {
                let answer = fixture.command("wmctrl").arg("-m").status();
                answer.is_ok_and(|status| status.success())
            });
        }
        Some(fixture)
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env("DISPLAY", self.display.name())
            .env("HOME", self.home.path())
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("XDG_RUNTIME_DIR")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    fn output(&self, program: &str, args: &[&str]) -> String {
        let output = self
            .command(program)
            .args(args)
            .stdout(Stdio::piped())
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn godremote(&self) -> Command {
        let mut command = self.command(program().to_str().unwrap());
        command
            .env("GODREMOTE_HOME", self.home.path())
            .env("GODREMOTE_KNOWN_HOSTS", self.home.path().join("conocidos"))
            .env_remove("GODREMOTE_CAPTURA");
        command
    }

    /// Abre GodRemote y espera a que se vea su ventana.
    fn open(&self) -> Window<'_> {
        let process = Killed(self.godremote().spawn().unwrap());
        let pid = process.0.id().to_string();
        let search = [
            "search",
            "--all",
            "--onlyvisible",
            "--pid",
            &pid,
            "--name",
            "^GodRemote$",
        ];
        let mut id = String::new();
        wait_for("la ventana", Duration::from_secs(60), || {
            let found = self.output("xdotool", &search);
            id = found.lines().next().unwrap_or_default().to_string();
            !id.is_empty()
        });
        Window {
            f: self,
            process,
            id,
        }
    }

    fn saved(&self) -> Value {
        std::fs::read(self.home.path().join(FILE))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or(Value::Null)
    }

    fn save(&self, content: &str) {
        std::fs::write(self.home.path().join(FILE), content).unwrap();
    }

    /// Espera a que se guarden ese sitio y ese tamaño.
    fn wait_saved(&self, at: Option<[f64; 2]>, size: [f64; 2]) {
        wait_for("que se guarde", Duration::from_secs(10), || {
            let place = &self.saved()["ventana"];
            at.is_none_or(|at| place["posicion"] == json!(at)) && place["tamano"] == json!(size)
        });
    }

    fn folded(&self) -> BTreeSet<Uuid> {
        serde_json::from_value(self.saved()["plegadas"].clone()).unwrap_or_default()
    }
}

/// GodRemote, abierto.
struct Window<'a> {
    f: &'a Fixture,
    process: Killed,
    id: String,
}

impl Window<'_> {
    /// Dónde está la ventana y lo que mide (por dentro), según el servidor X.
    fn measure(&self) -> [i32; 4] {
        let text = self.f.output("xwininfo", &["-id", &self.id]);
        [
            "Absolute upper-left X:",
            "Absolute upper-left Y:",
            "Width:",
            "Height:",
        ]
        .map(|label| {
            text.lines()
                .find_map(|line| line.trim().strip_prefix(label)?.trim().parse().ok())
                .unwrap_or_else(|| panic!("«{label}» no está en {text}"))
        })
    }

    /// La mide al abrirse y un rato después: no se mueve sola.
    fn measure_twice(&self) -> [i32; 4] {
        let first = self.measure();
        pause(1500);
        assert_eq!(self.measure(), first);
        first
    }

    /// La pone en ese sitio, con ese tamaño.
    fn place(&self, [x, y, width, height]: [i32; 4]) {
        let [x, y, width, height] = [x, y, width, height].map(|n| n.to_string());
        self.f.output("xdotool", &["windowmove", &self.id, &x, &y]);
        self.f
            .output("xdotool", &["windowsize", &self.id, &width, &height]);
    }

    /// Pulsa en ese punto de la ventana.
    fn click(&self, x: i32, y: i32) {
        let [left, top, ..] = self.measure();
        let (x, y) = ((left + x).to_string(), (top + y).to_string());
        self.f.output("xdotool", &["mousemove", &x, &y]);
        pause(200);
        self.f.output("xdotool", &["click", "1"]);
    }

    /// La cierra como quien la usa: con el botón de su barra o, si es la del
    /// sistema, pidiéndoselo al gestor de ventanas.
    fn close(mut self) {
        if self.f.manager.is_some() {
            self.f.output("wmctrl", &["-i", "-c", &self.id]);
        } else {
            let [_, _, width, _] = self.measure();
            self.click(width - 23, 19);
        }
        wait_for("que se cierre", Duration::from_secs(20), || {
            self.process.0.try_wait().unwrap().is_some()
        });
    }

    /// Contesta al baúl, que tapa lo demás.
    fn unlock(&self) {
        self.f
            .output("xdotool", &["windowfocus", "--sync", &self.id]);
        self.f
            .output("xdotool", &["type", "--delay", "40", PASSWORD]);
        self.f.output("xdotool", &["key", "Return"]);
    }

    /// Pliega esa carpeta pulsando en su nombre: donde tiene que estar y, si
    /// no, línea a línea (y si es otra, se deja como estaba).
    fn fold(&self, folder: Uuid, likely: i32) {
        let before = self.f.folded();
        let mut wanted = before.clone();
        wanted.insert(folder);
        let changes = || {
            let deadline = Instant::now() + Duration::from_millis(2500);
            while Instant::now() < deadline {
                if self.f.folded() != before {
                    return true;
                }
                pause(100);
            }
            false
        };
        let deadline = Instant::now() + Duration::from_secs(120);
        for y in std::iter::once(likely).chain((60..300).step_by(10)).cycle() {
            assert!(Instant::now() < deadline, "no se encuentra la carpeta");
            self.click(60, y);
            if changes() {
                if self.f.folded() == wanted {
                    return;
                }
                self.click(60, y);
                wait_for("que se deshaga", Duration::from_secs(5), || {
                    self.f.folded() == before
                });
            }
        }
    }
}

#[test]
fn it_opens_as_it_was_left() {
    let Some(f) = Fixture::new(true) else { return };
    // La primera vez, como siempre.
    let window = f.open();
    let [_, _, width, height] = window.measure_twice();
    assert_eq!((width, height), (1280, 800));
    window.unlock();
    window.fold(FOLDERS[0], 82);
    window.fold(FOLDERS[2], 150);
    let left = [211, 97, 1013, 707];
    window.place(left);
    f.wait_saved(Some([211.0, 97.0]), [1013.0, 707.0]);
    assert_eq!(window.measure(), left);
    window.close();
    let saved = f.saved();
    assert_eq!(f.folded(), [FOLDERS[0], FOLDERS[2]].into());

    for launch in 1..=3 {
        let window = f.open();
        assert_eq!(window.measure_twice(), left, "arranque {launch}");
        window.close();
        // (Lo guardado sale de lo que se pinta: si no cambia es que las
        // carpetas también se han abierto como estaban.)
        assert_eq!(f.saved(), saved, "arranque {launch}");
    }

    // Otro GodRemote a la vez: no tapa al primero ni cambia lo guardado.
    let first = f.open();
    let second = f.open();
    assert_eq!(first.measure_twice(), left);
    assert_eq!(second.measure_twice(), [211 + 32, 97 + 32, 1013, 707]);
    second.close();
    assert_eq!(f.saved(), saved);

    // Movida y cerrada en el acto: no se espera a que pare.
    let moved = [340, 45, 900, 600];
    first.place(moved);
    first.close();
    let window = f.open();
    assert_eq!(window.measure_twice(), moved);
    window.close();
}

#[test]
fn maximized_it_opens_maximized_and_comes_back_to_its_size() {
    let Some(f) = Fixture::new(false) else { return };
    let window = f.open();
    window.place([211, 97, 1013, 707]);
    f.wait_saved(None, [1013.0, 707.0]);
    let left = window.measure();
    let maximize = |window: &Window, what: &str| {
        let state = format!("{what},maximized_vert,maximized_horz");
        f.output("wmctrl", &["-i", "-r", &window.id, "-b", &state]);
        wait_for("que se guarde", Duration::from_secs(10), || {
            f.saved()["maximizada"] == json!(what == "add")
        });
    };
    maximize(&window, "add");
    let full = window.measure();
    assert_eq!(full[2], SCREEN[0]);
    // Se guarda el sitio que tenía sin maximizar.
    assert_eq!(f.saved()["ventana"]["tamano"], json!([1013.0, 707.0]));
    window.close();

    for launch in 1..=3 {
        let window = f.open();
        // (Se maximiza al enseñarse.)
        wait_for("que se maximice", Duration::from_secs(10), || {
            window.measure() == full
        });
        assert_eq!(window.measure_twice(), full, "arranque {launch}");
        if launch == 3 {
            maximize(&window, "remove");
            assert_eq!(window.measure_twice(), left);
        }
        window.close();
    }
    for launch in 1..=3 {
        let window = f.open();
        assert_eq!(window.measure_twice(), left, "arranque {launch}");
        window.close();
    }
}

#[test]
fn it_never_opens_where_it_cannot_be_seen() {
    let Some(f) = Fixture::new(true) else { return };
    let left = |x: i32| {
        json!({
            "ventana": {"posicion": [x, 300], "escala": 1, "tamano": [1013, 707]},
            "maximizada": false, "ancho_arbol": 300, "plegadas": [FOLDERS[1]],
        })
        .to_string()
    };
    // Estaba en un monitor que ya no está, o casi fuera del que hay.
    for x in [5000, SCREEN[0] - 40, -3000] {
        f.save(&left(x));
        let window = f.open();
        let [x, y, width, height] = window.measure_twice();
        assert_eq!((width, height), (1013, 707));
        assert!(x >= 0 && x + width <= SCREEN[0], "x = {x}");
        assert!(y >= 0 && y + height <= SCREEN[1], "y = {y}");
        window.close();
    }
    // Con el fichero roto, como la primera vez.
    f.save("{\"ventana\": {\"pos");
    let window = f.open();
    let [_, _, width, height] = window.measure_twice();
    assert_eq!((width, height), (1280, 800));
    window.close();
    assert_eq!(f.saved()["ventana"]["tamano"], json!([1280.0, 800.0]));
}

/// Es la que se hace con cada ejecutable que se publica: su captura no puede
/// depender de cómo se dejó la ventana.
#[test]
fn the_startup_test_ignores_what_was_left() {
    let Some(f) = Fixture::new(true) else { return };
    let left = json!({
        "ventana": {"posicion": [50, 60], "escala": 1, "tamano": [900, 600]},
        "maximizada": true, "ancho_arbol": 400, "plegadas": [FOLDERS[1]],
    });
    f.save(&left.to_string());
    let picture = f.home.path().join("captura.png");
    let mut app = Killed(
        f.godremote()
            .env("GODREMOTE_CAPTURA", &picture)
            .spawn()
            .unwrap(),
    );
    wait_for("que acabe", Duration::from_secs(90), || {
        app.0.try_wait().unwrap().is_some()
    });
    // El ancho y el alto de un PNG van al principio.
    let png = std::fs::read(&picture).unwrap();
    let side = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    assert_eq!((side(16), side(20)), (1280, 800));
    assert_eq!(f.saved(), left);
}
