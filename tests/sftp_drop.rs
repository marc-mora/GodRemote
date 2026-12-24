//! Soltar dentro de una carpeta del otro servidor, con la vista de verdad
//! (sin ventana) y dos `sshd` de OpenSSH: se arrastran varios elementos del
//! panel izquierdo y se sueltan encima de una carpeta de la lista del panel
//! derecho; tienen que acabar ahí dentro, no en la carpeta que ese panel
//! estaba mirando.
//!
//! Se omiten si no hay `sshd` instalado o no se ejecutan como root. Los dos
//! «servidores» son esta misma máquina, en carpetas distintas: lo que se
//! copia se comprueba mirando directamente el disco.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use common::{Killed, answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::sftp::{self, SftpClient, SftpSource};
use godremote::ssh::{Credentials, Endpoint};
use godremote::ui::sftp_view::{PaneHost, SftpView};

/// Cada prueba arranca sus `sshd` y fija `GODREMOTE_KNOWN_HOSTS`: van de
/// una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Un `sshd` de usar y tirar, con su conexión.
struct Server {
    endpoint: Endpoint,
    _sshd: Killed,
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

fn server(root: &Path, name: &str, key: &Path, authorized: &Path) -> Server {
    let dir = root.join(format!("sshd-{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    let extra = format!("Subsystem sftp {}\n", sftp_server());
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

/// Todo lo necesario: los dos servidores y el runtime.
struct Env {
    rt: tokio::runtime::Runtime,
    a: Server,
    b: Server,
    dir: tempfile::TempDir,
    _serial: MutexGuard<'static, ()>,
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
        let a = server(dir.path(), "a", &key.path, &authorized);
        let b = server(dir.path(), "b", &key.path, &authorized);
        let rt = tokio::runtime::Runtime::new().unwrap();
        Some(Self {
            rt,
            a,
            b,
            dir,
            _serial: serial,
        })
    }

    fn folder(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn connect(&self, server: &Server) -> SftpClient {
        sftp::spawn(
            self.rt.handle(),
            SftpSource::Connect(Box::new(server.endpoint.clone())),
            prompter(answers(true, &[])),
        )
    }
}

/// La vista, con un contexto de egui y sin ventana: se ejecutan fotogramas
/// a mano y se mira lo que pinta y dónde.
struct Screen {
    ctx: egui::Context,
    view: SftpView,
    /// Textos del último fotograma, con su sitio.
    texts: Vec<(String, egui::Rect)>,
    time: f64,
}

impl Screen {
    fn new(view: SftpView) -> Self {
        Self {
            ctx: egui::Context::default(),
            view,
            texts: vec![],
            time: 0.0,
        }
    }

    fn frame_with(&mut self, edit: impl FnOnce(&mut egui::RawInput)) {
        self.time += 1.0 / 60.0;
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 800.0),
            )),
            time: Some(self.time),
            ..Default::default()
        };
        edit(&mut input);
        let view = &mut self.view;
        let mut output = self.ctx.run_ui(input, |ui| view.ui(ui));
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
    }

    fn frame(&mut self) {
        self.frame_with(|_| {});
    }

    /// Unos cuantos fotogramas: lo recién abierto termina de colocarse.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame();
        }
    }

    fn all_texts(&self) -> Vec<&str> {
        self.texts.iter().map(|(t, _)| t.as_str()).collect()
    }

    /// Ejecuta fotogramas hasta que se cumpla algo (o se agote el tiempo).
    fn until(&mut self, what: &str, mut ready: impl FnMut(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !ready(self) {
            assert!(Instant::now() < deadline, "{what}: {:?}", self.all_texts());
            self.frame();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(text))
    }

    /// Dónde está pintado un texto (el último, que es el que queda encima).
    fn rect_of(&self, text: &str) -> egui::Rect {
        let mut texts = self.texts.iter().rev();
        let exact = texts.clone().find(|(t, _)| t == text);
        let found = exact.or_else(|| texts.find(|(t, _)| t.contains(text)));
        match found {
            Some((_, rect)) => *rect,
            None => panic!("no se ve {text:?} entre {:?}", self.all_texts()),
        }
    }

    /// El primero de los sitios en que está pintado (el panel izquierdo se
    /// pinta antes que el derecho).
    fn first_rect_of(&self, text: &str) -> egui::Rect {
        match self.texts.iter().find(|(t, _)| t.contains(text)) {
            Some((_, rect)) => *rect,
            None => panic!("no se ve {text:?} entre {:?}", self.all_texts()),
        }
    }

    fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn click_at(&mut self, pos: egui::Pos2, modifiers: egui::Modifiers) {
        // Separado del anterior, para que no cuente como doble clic.
        self.time += 1.0;
        self.frame_with(|i| {
            i.events.push(egui::Event::ModifiersChanged(modifiers));
            i.events.push(egui::Event::PointerMoved(pos));
        });
        self.frame_with(|i| {
            let mut ev = Self::button(pos, true);
            if let egui::Event::PointerButton { modifiers: m, .. } = &mut ev {
                *m = modifiers;
            }
            i.events.push(ev);
        });
        self.frame_with(|i| i.events.push(Self::button(pos, false)));
        self.frame_with(|i| {
            i.events
                .push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        });
        self.settle();
    }

    /// Arrastra de `from` a `to` y lo suelta ahí. `watch` se llama con el
    /// puntero quieto encima del destino, antes de soltar.
    fn drag(&mut self, from: egui::Pos2, to: egui::Pos2, watch: impl FnOnce(&Self)) {
        self.time += 1.0;
        self.frame_with(|i| i.events.push(egui::Event::PointerMoved(from)));
        self.frame_with(|i| i.events.push(Self::button(from, true)));
        for step in 1..=10 {
            let pos = from + (to - from) * (step as f32 / 10.0);
            self.frame_with(|i| i.events.push(egui::Event::PointerMoved(pos)));
        }
        self.frame();
        watch(self);
        self.frame_with(|i| i.events.push(Self::button(to, false)));
        self.settle();
    }
}

/// Lo que hay por debajo de una carpeta, en orden.
fn files_under(root: &Path) -> Vec<String> {
    let mut found = vec![];
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                stack.push(entry.path());
            } else {
                let rel = entry.path().strip_prefix(root).unwrap().to_path_buf();
                found.push(rel.display().to_string());
            }
        }
    }
    found.sort();
    found
}

#[test]
fn several_items_dropped_on_a_folder_of_the_other_server_land_inside_it() {
    let Some(env) = Env::start() else {
        return;
    };
    // El servidor A (panel izquierdo) con tres ficheros; el B (panel
    // derecho) con una carpeta de destino y algo más, para que soltar
    // encima de la carpeta y no en el panel se note.
    let from_dir = env.folder("origen");
    for (name, text) in [("uno.txt", "UNO"), ("dos.txt", "DOS"), ("tres.txt", "TRES")] {
        std::fs::write(from_dir.join(name), text).unwrap();
    }
    let to_dir = env.folder("destino");
    std::fs::create_dir(to_dir.join("adentro")).unwrap();
    std::fs::write(to_dir.join("ajeno.dat"), "ajeno").unwrap();

    // La vista: a la derecha, el servidor B; a la izquierda, el A.
    let mut screen = Screen::new(SftpView::new(env.connect(&env.b)));
    screen.view.host = "servidor-b".into();
    screen.view.linked = true;
    screen.until("la conexión de la derecha no está lista", |s| {
        s.view.remote_folder() != ""
    });
    screen.view.follow_dir(&to_dir.display().to_string());
    screen.until("el panel derecho no llega a su carpeta", |s| {
        s.sees("📁 adentro") && s.sees("📄 ajeno.dat")
    });

    let host = PaneHost {
        id: uuid::Uuid::from_u128(7),
        name: "servidor-a".into(),
        detail: "pruebas".into(),
        tags: vec![],
        protocol: "SFTP",
        favorite: false,
        recent: None,
    };
    screen.view.attach_left(
        env.connect(&env.a),
        host,
        Some(from_dir.display().to_string()),
    );
    screen.until("el panel izquierdo no llega a su carpeta", |s| {
        s.sees("📄 uno.txt") && s.sees("📄 dos.txt") && s.sees("📄 tres.txt")
    });

    // Se marcan los tres ficheros del panel izquierdo (uno y los otros dos
    // con Ctrl).
    screen.click_at(
        screen.first_rect_of("📄 dos.txt").center(),
        egui::Modifiers::NONE,
    );
    for name in ["📄 tres.txt", "📄 uno.txt"] {
        let pos = screen.first_rect_of(name).center();
        screen.click_at(pos, egui::Modifiers::COMMAND);
    }

    // Y se sueltan encima de «adentro», la carpeta del panel derecho.
    let from = screen.first_rect_of("📄 dos.txt").center();
    let to = screen.rect_of("📁 adentro").center();
    screen.drag(from, to, |s| {
        // Mientras se arrastra se ve que va dentro de esa carpeta.
        assert!(s.sees("📂 adentro"), "{:?}", s.all_texts());
        assert!(s.sees("3 elementos ➡ 📂 adentro"), "{:?}", s.all_texts());
    });

    // La copia termina y los tres ficheros están DENTRO de «adentro», no en
    // la carpeta que el panel estaba mirando.
    screen.until("la copia no termina", |s| {
        s.sees("Completada") || s.sees("Error") || s.sees("No se ha copiado nada")
    });
    assert!(!screen.sees("Error"), "{:?}", screen.all_texts());
    assert_eq!(
        files_under(&to_dir),
        [
            "adentro/dos.txt",
            "adentro/tres.txt",
            "adentro/uno.txt",
            "ajeno.dat"
        ]
    );
    assert_eq!(
        std::fs::read_to_string(to_dir.join("adentro/uno.txt")).unwrap(),
        "UNO"
    );
    // Y en el origen sigue todo.
    assert_eq!(files_under(&from_dir), ["dos.txt", "tres.txt", "uno.txt"]);

    // Soltar en el hueco del panel sigue yendo a la carpeta que mira.
    let from = screen.first_rect_of("📄 uno.txt").center();
    let last = screen.rect_of("📄 ajeno.dat");
    let gap = egui::pos2(last.center().x, last.max.y + 30.0);
    screen.drag(from, gap, |s| {
        let hint = format!("➡ 📂 {}", to_dir.display());
        assert!(s.sees(&hint), "{:?}", s.all_texts());
    });
    screen.until("la segunda copia no termina", |s| {
        to_dir.join("uno.txt").exists() || s.sees("Error")
    });
    assert!(!screen.sees("Error"), "{:?}", screen.all_texts());
    assert_eq!(
        std::fs::read_to_string(to_dir.join("uno.txt")).unwrap(),
        "UNO"
    );
}
