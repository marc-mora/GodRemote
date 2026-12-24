//! La felicitación de Navidad con la aplicación entera (sin ventana, con su
//! arranque de verdad) y un terminal local debajo: sale al abrir, la tecla
//! que la quita no le llega a la shell y la siguiente sí. Y no sale una
//! segunda vez, ni cuando se abre con un destino.
//!
//! Es una sola prueba: el día y la carpeta de datos van en variables de
//! entorno, que son de todo el proceso. (El día solo se puede cambiar en las
//! compilaciones de depuración.)
#![cfg(all(target_os = "linux", debug_assertions))]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use eframe::App as _;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, vec2};
use godremote::ui::App;

/// La aplicación, fotograma a fotograma.
struct Window {
    ctx: egui::Context,
    app: App,
    frame: eframe::Frame,
    time: f64,
    modifiers: Modifiers,
    /// Lo último pintado: los textos, con su sitio, y si está la
    /// felicitación (una malla de miles de vértices, encima de todo).
    texts: Vec<(String, Rect)>,
    greeting: bool,
}

impl Window {
    fn open(args: &[&str]) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let ctx = egui::Context::default();
        let context = eframe::CreationContext::_new_kittest(ctx.clone());
        let requests = match godremote::launch::parse_args(args).unwrap() {
            godremote::launch::Command::Open(requests) => requests,
            _ => panic!("{args:?} no abre la ventana"),
        };
        let app = App::new(&context, runtime).with_launch(godremote::launch::Startup {
            requests,
            listener: None,
        });
        Self {
            ctx,
            app,
            frame: eframe::Frame::_new_kittest(),
            time: 10.0,
            modifiers: Modifiers::NONE,
            texts: vec![],
            greeting: false,
        }
    }

    fn step(&mut self, events: Vec<Event>) {
        // (Lo de verdad, el terminal y los hilos, va con su reloj.)
        std::thread::sleep(Duration::from_millis(5));
        self.time += 0.04;
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        raw.events
            .insert(0, Event::ModifiersChanged(self.modifiers));
        self.app.raw_input_hook(&self.ctx, &mut raw);
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut output = self.ctx.run_ui(raw, |ui| {
            app.logic(ui.ctx(), frame);
            app.ui(ui, frame);
        });
        output.textures_delta.clear();
        self.texts.clear();
        self.greeting = false;
        for clipped in &output.shapes {
            match &clipped.shape {
                Shape::Text(text) => {
                    let area = text.galley.rect.translate(text.pos.to_vec2());
                    self.texts.push((text.galley.text().to_owned(), area));
                }
                Shape::Mesh(mesh) => self.greeting |= mesh.vertices.len() > 5000,
                _ => {}
            }
        }
    }

    /// Fotogramas hasta que pase algo.
    fn until(&mut self, what: &str, ready: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !ready(self) {
            assert!(
                Instant::now() < deadline,
                "no llegó: {what}. Se ve: {:?}",
                self.texts.iter().map(|(text, _)| text).collect::<Vec<_>>()
            );
            self.step(vec![]);
        }
    }

    /// Fotogramas durante unos segundos de los suyos. Dice si en alguno ha
    /// salido la felicitación.
    fn wait(&mut self, seconds: f64) -> bool {
        let end = self.time + seconds;
        let mut greeting = false;
        while self.time < end {
            self.step(vec![]);
            greeting |= self.greeting;
        }
        greeting
    }

    fn sees(&self, label: &str) -> bool {
        self.texts.iter().any(|(text, _)| text.contains(label))
    }

    fn click(&mut self, at: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.step(vec![Event::PointerMoved(at)]);
        self.step(vec![button(true)]);
        self.step(vec![button(false)]);
    }

    fn press(&mut self, label: &str) {
        let area = self.texts.iter().find(|(text, _)| text == label);
        let at = area
            .unwrap_or_else(|| panic!("no se ve «{label}»"))
            .1
            .center();
        self.click(at);
    }

    fn key(&mut self, key: Key, text: &str, pressed: bool) {
        let mut events = vec![Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: self.modifiers,
        }];
        if pressed && !text.is_empty() {
            events.push(Event::Text(text.to_owned()));
        }
        self.step(events);
    }

    /// Una tecla de verdad: baja, se repite un poco y sube.
    fn stroke(&mut self, key: Key, text: &str) {
        self.key(key, text, true);
        self.key(key, "", false);
    }
}

/// Una shell que apunta en un fichero todo lo que le llega, tecla a tecla.
fn recorder(folder: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let (shell, received) = (folder.join("apuntador"), folder.join("recibido"));
    let script = format!(
        "#!/bin/sh\nstty raw -echo\n: > '{0}'\nexec cat >> '{0}'\n",
        received.display()
    );
    std::fs::write(&shell, script).unwrap();
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
    (shell, received)
}

#[test]
fn it_plays_over_a_terminal_that_never_notices() {
    let home = tempfile::tempdir().unwrap();
    let (shell, received) = recorder(home.path());
    let data = home.path().join("datos");
    std::fs::create_dir(&data).unwrap();
    // SAFETY: es la única prueba del proceso y todavía no hay hilos.
    unsafe {
        std::env::set_var("HOME", home.path());
        std::env::set_var("GODREMOTE_HOME", &data);
        std::env::set_var("GODREMOTE_KNOWN_HOSTS", home.path().join("conocidos"));
        std::env::set_var(godremote::greeting::DAY_ENV, "2026-12-24");
        std::env::set_var("SHELL", &shell);
        std::env::remove_var("XDG_RUNTIME_DIR");
        std::env::remove_var("DBUS_SESSION_BUS_ADDRESS");
        std::env::remove_var("GODREMOTE_CAPTURA");
    }
    // La última vez se quedó abierto un terminal local.
    std::fs::write(
        data.join("settings.json"),
        r#"{"idioma": "es", "avisar_versiones": false, "restaurar_pestanas": true}"#,
    )
    .unwrap();
    std::fs::write(
        data.join("state.json"),
        r#"{"pestanas": [{"sesion": null, "tipo": "terminal"}], "activa": 0}"#,
    )
    .unwrap();
    // (Las novedades de la versión ya se han visto: abrirían su pestaña
    // delante del terminal.)
    std::fs::write(data.join("novedades.json"), r#"{"vista": "999.0.0"}"#).unwrap();
    let memory = || std::fs::read_to_string(data.join("felicitacion.json")).unwrap_or_default();
    let keys = || std::fs::read_to_string(&received).unwrap_or_default();

    let mut window = Window::open(&[]);
    // Mientras el baúl pregunta, no sale.
    window.until("la pregunta del baúl", |w| w.sees("Ahora no"));
    assert!(!window.wait(5.0));
    assert_eq!(memory(), "");
    window.press("Ahora no");
    // Sale encima del terminal, que ya está en marcha.
    window.until("la felicitación", |w| w.greeting);
    assert!(memory().contains("2026-12-24"));
    window.until("la shell", |_| received.exists());
    assert!(window.wait(1.5));

    // La tecla que la quita, con sus repeticiones, no es para la shell.
    for _ in 0..12 {
        window.key(Key::Z, "z", true);
    }
    window.until("que se quite", |w| !w.greeting);
    window.key(Key::Z, "z", true);
    window.key(Key::Z, "", false);
    // La siguiente, sí: el foco no se ha movido del terminal.
    window.stroke(Key::Y, "y");
    window.until("la tecla en la shell", |_| !keys().is_empty());
    window.wait(0.5);
    assert_eq!(keys(), "y");

    // Se puede pedir otra vez en la paleta, y un clic la quita sin tocar lo
    // de debajo. Al irse, se sigue escribiendo en el terminal.
    window.modifiers = Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..Modifiers::NONE
    };
    window.stroke(Key::P, "");
    window.modifiers = Modifiers::NONE;
    window.until("la paleta", |w| w.sees("Flechas para moverse"));
    window.step(vec![Event::Text("felicitacion navidad".into())]);
    window.until("la orden", |w| w.sees("Ver la felicitación de Navidad"));
    window.stroke(Key::Enter, "");
    window.until("la felicitación otra vez", |w| w.greeting);
    assert!(window.wait(1.5));
    window.click(Pos2::new(700.0, 400.0));
    window.until("que se quite", |w| !w.greeting);
    window.stroke(Key::X, "x");
    window.until("la otra tecla", |_| keys().len() > 1);
    window.wait(0.5);
    assert_eq!(keys(), "yx");
    drop(window);

    // Hoy ya ha salido.
    let mut window = Window::open(&[]);
    window.until("la pregunta del baúl", |w| w.sees("Ahora no"));
    window.press("Ahora no");
    assert!(!window.wait(15.0));
    drop(window);

    // Sin eso apuntado saldría, pero se abre con un destino. (El puerto 1 no
    // lo escucha nadie.)
    std::fs::remove_file(data.join("felicitacion.json")).unwrap();
    let mut window = Window::open(&["ssh", "ana@127.0.0.1:1"]);
    window.until("la pregunta del baúl", |w| w.sees("Ahora no"));
    window.press("Ahora no");
    assert!(!window.wait(15.0));
    assert_eq!(memory(), "");
}
