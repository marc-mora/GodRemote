//! Con la ventana minimizada, eframe no llama a `App::ui`: solo a
//! `App::logic`. Aquí se hace lo mismo con la aplicación entera, sin ventana y
//! fotograma a fotograma, contra un `sshd` de verdad, y se comprueba que sigue
//! lo que no puede esperar a que se vuelva a ver: los ficheros vigilados y las
//! copias programadas a su hora, los túneles que se caen, los avisos del
//! escritorio (y pulsarlos) y el bloqueo del baúl. Y que, al cerrarla, se
//! pregunta igual que a la vista.
//!
//! Es una sola prueba, y dura algo más de un minuto: es lo menos que tarda el
//! baúl en bloquearse solo. Se omite si no hay `sshd` o no se es root.
#![cfg(target_os = "linux")]

mod common;

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::App as _;
use egui::{
    Event, Key, Modifiers, Pos2, Rect, Shape, ViewportCommand, ViewportEvent, ViewportId, vec2,
};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session, Tree, Tunnel};
use godremote::sftp::schedule::{self, CopyTask};
use godremote::sftp::watch::{self, Watched, Watchlist};
use godremote::tunnel_manager::{SavedTunnel, TunnelStore};
use godremote::ui::App;
use serde_json::{Value, json};
use uuid::Uuid;

const PASSWORD: &str = "clave-de-prueba";

/// Lleva las conexiones al `sshd` y puede cortarlas todas a la vez.
struct Relay {
    port: u16,
    streams: Arc<Mutex<Vec<TcpStream>>>,
}

impl Relay {
    fn start(to: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let streams = Arc::new(Mutex::new(vec![]));
        let shared = streams.clone();
        std::thread::spawn(move || {
            for near in listener.incoming().flatten() {
                let far = TcpStream::connect(("127.0.0.1", to)).unwrap();
                shared
                    .lock()
                    .unwrap()
                    .extend([near.try_clone().unwrap(), far.try_clone().unwrap()]);
                for (mut from, mut to) in [
                    (near.try_clone().unwrap(), far.try_clone().unwrap()),
                    (far, near),
                ] {
                    std::thread::spawn(move || {
                        let mut chunk = [0u8; 16 * 1024];
                        while let Ok(n @ 1..) = from.read(&mut chunk) {
                            if to.write_all(&chunk[..n]).is_err() {
                                break;
                            }
                        }
                        let _ = to.shutdown(Shutdown::Both);
                    });
                }
            }
        });
        Self { port, streams }
    }

    fn cut(&self) {
        for stream in self.streams.lock().unwrap().drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

/// Cuándo ha pedido la aplicación, desde cualquier hilo, que se la despierte.
type Wake = Arc<Mutex<Option<Instant>>>;

struct Window {
    ctx: egui::Context,
    app: App,
    frame: eframe::Frame,
    since: Instant,
    texts: Vec<String>,
    /// Lo que se le ha pedido a la ventana mientras estaba minimizada.
    commands: Vec<ViewportCommand>,
    wake: Wake,
}

impl Window {
    fn open() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let ctx = egui::Context::default();
        let wake = Wake::default();
        let asked = wake.clone();
        ctx.set_request_repaint_callback(move |info| {
            let mut wake = asked.lock().unwrap();
            let at = Instant::now().checked_add(info.delay);
            *wake = [*wake, at].into_iter().flatten().min();
        });
        let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), runtime);
        Self {
            ctx,
            app,
            frame: eframe::Frame::_new_kittest(),
            since: Instant::now(),
            texts: vec![],
            commands: vec![],
            wake,
        }
    }

    fn input(&self, shown: bool) -> egui::RawInput {
        std::thread::sleep(Duration::from_millis(10));
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 860.0))),
            time: Some(self.since.elapsed().as_secs_f64()),
            focused: shown,
            ..Default::default()
        };
        let root = raw.viewports.entry(ViewportId::ROOT).or_default();
        root.minimized = Some(!shown);
        root.focused = Some(shown);
        raw
    }

    /// Un fotograma de la ventana a la vista.
    fn paint(&mut self, events: Vec<Event>) {
        let mut raw = self.input(true);
        raw.events = events;
        self.app.raw_input_hook(&self.ctx, &mut raw);
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut output = self.ctx.run_ui(raw, |ui| {
            app.logic(ui.ctx(), frame);
            app.ui(ui, frame);
        });
        output.textures_delta.clear();
        self.texts.clear();
        for clipped in &output.shapes {
            if let Shape::Text(text) = &clipped.shape {
                self.texts.push(text.galley.text().to_owned());
            }
        }
    }

    /// Lo que hace eframe con la ventana minimizada cuando le llega algo (que
    /// se ha minimizado, que se quiere cerrar) o cuando se lo han pedido: ni la
    /// pinta ni empieza un fotograma, y olvida lo que se le hubiera pedido
    /// antes. (El foco que sabe egui sigue siendo el del último.)
    fn turn(&mut self, events: Vec<ViewportEvent>) {
        let mut raw = self.input(false);
        raw.viewports.entry(ViewportId::ROOT).or_default().events = events;
        *self.wake.lock().unwrap() = None;
        let (app, frame) = (&mut self.app, &mut self.frame);
        let output = self.ctx.run_logic(&raw, |ctx| app.logic(ctx, frame));
        self.commands
            .extend(output.viewport_commands.into_values().flatten());
    }

    /// Pasa un momento minimizada.
    fn hidden(&mut self) {
        std::thread::sleep(Duration::from_millis(10));
        let wake = *self.wake.lock().unwrap();
        if wake.is_some_and(|at| at <= Instant::now()) {
            self.turn(vec![]);
        }
    }

    fn until(&mut self, what: &str, shown: bool, ready: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(90);
        while !ready(self) {
            assert!(
                Instant::now() < deadline,
                "no llegó: {what}. Se ve: {:?}",
                self.texts
            );
            match shown {
                true => self.paint(vec![]),
                false => self.hidden(),
            }
        }
    }

    fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|seen| seen.contains(text))
    }

    fn write(&mut self, text: &str) {
        self.paint(vec![Event::Text(text.into())]);
        for pressed in [true, false] {
            self.paint(vec![Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
    }
}

/// Un `notify-send` que apunta lo que le mandan y hace como si alguien pulsara
/// el de la conexión perdida.
fn desktop(dir: &Path) -> PathBuf {
    let (bin, said) = (dir.join("bin"), dir.join("avisos"));
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(&said, "").unwrap();
    let program = bin.join("notify-send");
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = --help ] && {{ echo --action; exit; }}\n\
         while [ \"$1\" != -- ]; do shift; done\necho \"$2: $3\" >> '{}'\n\
         case \"$3\" in *perdido*) echo default ;; esac\n",
        said.display()
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var("PATH").unwrap_or_default();
    // SAFETY: es la única prueba del proceso y todavía no hay hilos.
    unsafe {
        std::env::set_var("PATH", format!("{}:{path}", bin.display()));
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/no/existe");
    }
    said
}

#[test]
fn what_cannot_wait_goes_on_with_the_window_minimized() {
    if common::find_program("sshd").is_none() || !common::is_root() {
        eprintln!("OMITIDA: hace falta sshd y ser root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("datos");
    std::fs::create_dir(&home).unwrap();
    let said = desktop(dir.path());
    // SAFETY: es la única prueba del proceso y todavía no hay hilos.
    unsafe {
        std::env::set_var("HOME", dir.path());
        std::env::set_var("GODREMOTE_HOME", &home);
        std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("conocidos"));
        std::env::remove_var("XDG_RUNTIME_DIR");
        std::env::remove_var("SSH_AUTH_SOCK");
        std::env::remove_var("GODREMOTE_CAPTURA");
    }

    // El servidor, con algo que copiar y algo que vigilar.
    keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
    let (_sshd, real, log) = common::start_sshd(
        dir.path(),
        &dir.path().join("id.pub"),
        "Subsystem sftp internal-sftp",
    );
    let relay = Relay::start(real);
    let known = std::fs::read_to_string(dir.path().join("host_key.pub")).unwrap();
    let known = format!("[127.0.0.1]:{} {known}", relay.port);
    std::fs::write(dir.path().join("conocidos"), known).unwrap();
    let (origin, copied) = (dir.path().join("origen"), dir.path().join("destino"));
    std::fs::create_dir(&origin).unwrap();
    std::fs::create_dir(&copied).unwrap();
    std::fs::write(origin.join("uno.txt"), "hola").unwrap();
    let host = Session {
        id: Uuid::new_v4(),
        name: "servidor".into(),
        host: "127.0.0.1".into(),
        port: relay.port,
        username: "root".into(),
        auth: AuthMethod::Key,
        key_path: dir.path().join("id").display().to_string(),
        ..Default::default()
    };
    let mut tree = Tree::default();
    tree.upsert_session(None, host.clone());
    tree.save(&home.join("sessions.json")).unwrap();

    // La copia, dentro de un rato: con la ventana ya minimizada.
    let now = chrono::Local::now().timestamp();
    let task = CopyTask {
        name: "Copia".into(),
        host: Some(host.id),
        remote: origin.display().to_string(),
        local: copied.display().to_string(),
        every: schedule::MIN_EVERY,
        last: Some(now - i64::from(schedule::MIN_EVERY) * 60 + 45),
        ..CopyTask::new()
    };
    // El fichero, al abrir y a los treinta segundos.
    let path = origin.join("uno.txt").display().to_string();
    let file = Watched {
        every: watch::MIN_EVERY,
        ..Watched::new(Some(host.id), path)
    };
    let watched = home.join("vigilados.json");
    Watchlist { files: vec![file] }.save(&watched).unwrap();
    let near = common::free_port();
    let tunnel = SavedTunnel {
        name: "Base".into(),
        session: Some(host.id),
        tunnel: Tunnel {
            listen_port: near,
            target_port: real,
            ..Default::default()
        },
        autostart: true,
        ..Default::default()
    };
    TunnelStore {
        tunnels: vec![tunnel],
    }
    .save(&home.join("tunnels.json"))
    .unwrap();
    for (name, content) in [
        (
            "settings.json",
            json!({
                "idioma": "es", "avisar_versiones": false, "restaurar_pestanas": true,
                "confirmar_cierre": true, "servidor_x": {"integrado": false},
                "barra_servidor": {"visible": false}, "bloqueo_baul": 1,
                "copias_programadas": [task],
                "disparadores": {"reglas": [
                    {"id": Uuid::new_v4(), "nombre": "Alarma", "texto": "se quema"},
                ]},
            }),
        ),
        (
            "state.json",
            json!({"pestanas": [{"sesion": host.id, "tipo": "terminal"}], "activa": 0}),
        ),
        // (Las novedades y la felicitación saldrían delante de la pestaña.)
        ("novedades.json", json!({"vista": "999.0.0"})),
        ("felicitacion.json", json!({"no_volver": true})),
    ] {
        std::fs::write(home.join(name), content.to_string()).unwrap();
    }
    godremote::vault::Vault::create(&home.join("vault.json"), PASSWORD).unwrap();

    let entered = || {
        let log = std::fs::read_to_string(&log).unwrap();
        log.matches("Accepted publickey").count()
    };
    let looked = || Watchlist::load(&watched).files[0].last;
    let copy = || {
        let settings = std::fs::read(home.join("settings.json")).unwrap();
        serde_json::from_slice::<Value>(&settings).unwrap()["copias_programadas"][0].clone()
    };
    let said = || std::fs::read_to_string(&said).unwrap();
    // Al otro lado del túnel contesta el propio `sshd`.
    let through_tunnel = || {
        let mut hello = [0; 7];
        TcpStream::connect(("127.0.0.1", near)).is_ok_and(|mut stream| {
            stream
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            stream.read_exact(&mut hello).is_ok() && &hello == b"SSH-2.0"
        })
    };

    // A la vista: se abren el túnel y la pestaña, y se mira el fichero.
    let mut w = Window::open();
    w.until("la pregunta del baúl", true, |w| w.sees("Desbloquear"));
    w.write(PASSWORD);
    w.until("el túnel, la pestaña y el fichero", true, |w| {
        w.sees("Conectado") && entered() == 3 && looked().is_some()
    });
    let ready = dir.path().join("listo");
    w.write(&format!(
        "touch '{}'; sleep 35; echo el servidor \"se\" quema",
        ready.display()
    ));
    w.until("la orden", true, |_| ready.exists());
    let (first_look, first_copy) = (looked(), copy()["ultima"].clone());
    assert_eq!(first_copy, json!(task.last), "la copia se ha adelantado");
    assert_eq!(said(), "");

    // Minimizada. Al fichero le llega su hora, sin que pase nada más.
    let minimized = Instant::now();
    w.turn(vec![]);
    w.until("la segunda mirada", false, |_| looked() > first_look);
    assert_eq!(said(), "");
    // Cerrarla desde la barra de tareas trae la pregunta, como a la vista.
    // (Mientras nadie la conteste, lo demás sigue.)
    w.turn(vec![ViewportEvent::Close]);
    for command in [
        ViewportCommand::CancelClose,
        ViewportCommand::Minimized(false),
        ViewportCommand::Focus,
    ] {
        assert!(w.commands.contains(&command), "{:?}", w.commands);
    }
    w.commands.clear();
    // Lo que pasa en la pestaña se avisa, aunque era la que se estaba mirando.
    w.until("el aviso del disparador", false, |_| {
        said().contains("«Alarma»")
    });
    assert!(
        w.commands
            .iter()
            .all(|c| !matches!(c, ViewportCommand::Focus))
    );
    // Se corta todo: se avisa, y vuelven la pestaña y el túnel. Al pulsar el
    // aviso, se trae la ventana.
    assert!(through_tunnel());
    relay.cut();
    assert!(!through_tunnel());
    w.until("el aviso de la conexión perdida", false, |w| {
        said().contains("Se ha perdido la conexión") && w.commands.contains(&ViewportCommand::Focus)
    });
    assert!(w.commands.contains(&ViewportCommand::Minimized(false)));
    w.until("la reconexión del túnel", false, |_| through_tunnel());
    w.until("la copia", false, |_| copy()["ultima"] != first_copy);
    assert_eq!(copy()["ultimo_resultado"]["bien"], true, "{}", copy());
    assert_eq!(
        std::fs::read_to_string(copied.join("uno.txt")).unwrap(),
        "hola"
    );
    w.until("el rato sin actividad", false, |_| {
        minimized.elapsed() > Duration::from_secs(63)
    });

    // Al volver, el baúl ya está bloqueado: moverse por la ventana cuenta como
    // actividad, y ya no se bloquearía.
    for x in 0..20u8 {
        w.paint(vec![Event::PointerMoved(Pos2::new(x.into(), 400.0))]);
    }
    assert!(w.sees("Baúl bloqueado"), "sigue abierto: {:?}", w.texts);
    assert!(w.sees("¿Salir de GodRemote?"), "{:?}", w.texts);
}
