//! La aplicación entera funcionando sin ventana (los fotogramas se ejecutan a
//! mano y se pulsa sobre los textos que pinta), su carpeta de datos y un
//! repetidor local que corta las conexiones cuando se le dice.
#![allow(dead_code)]

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use godremote::model::Tree;
use godremote::ui::App;

// --- El repetidor -------------------------------------------------------------

/// Un repetidor delante de un servidor: por él pasa la conexión, y aquí se
/// corta.
pub struct Relay {
    pub port: u16,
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
    pub fn start(target: u16) -> Self {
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
    pub fn cut(&self, down: bool) {
        self.line.down.store(down, Ordering::SeqCst);
        self.line.cut();
    }

    pub fn up(&self) {
        self.line.down.store(false, Ordering::SeqCst);
    }

    /// Cortarlo cuando hayan pasado estos bytes hacia el servidor.
    pub fn cut_after(&self, bytes: i64) {
        self.line.budget.store(bytes, Ordering::SeqCst);
    }

    pub fn connections(&self) -> usize {
        self.line.seen.load(Ordering::SeqCst)
    }
}

// --- La carpeta de datos ---------------------------------------------------------

/// La carpeta de datos, con ese árbol y los ajustes de las pruebas.
pub fn fill_profile(dir: &Path, tree: &Tree) {
    let home = dir.join("perfil");
    std::fs::create_dir_all(home.join("personal")).unwrap();
    tree.save(&home.join("sessions.json")).unwrap();
    // (Sin editor de verdad: la copia la escribe la prueba.)
    let settings = r#"{"idioma": "es", "avisar_versiones": false, "restaurar_pestanas": true,
        "tema_automatico": false, "editor": "true"}"#;
    std::fs::write(home.join("settings.json"), settings).unwrap();
    // (Lo que sale solo al abrir taparía lo que se mira: las novedades de la
    // versión y, en fechas, la felicitación.)
    for (file, seen) in [
        ("novedades.json", r#"{"vista": "999.0.0"}"#),
        ("felicitacion.json", r#"{"no_volver": true}"#),
    ] {
        std::fs::write(home.join(file), seen).unwrap();
    }
}

pub fn folder(dir: &Path, name: &str, files: &[&str]) -> PathBuf {
    let folder = dir.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    for file in files {
        std::fs::write(folder.join(file), format!("{file}\n")).unwrap();
    }
    folder
}

/// Las pestañas que había la última vez.
pub fn save_tabs(dir: &Path, tabs: serde_json::Value) {
    let state = serde_json::json!({ "pestanas": tabs, "activa": 0 });
    std::fs::write(dir.join("perfil/state.json"), state.to_string()).unwrap();
}

// --- La aplicación, sin ventana -------------------------------------------------

/// Los textos pintados en un fotograma y dónde.
pub fn painted_texts(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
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
    let mut texts = vec![];
    for clipped in &output.shapes {
        collect(&clipped.shape, &mut texts);
    }
    texts
}

pub struct Screen {
    pub app: App,
    pub ctx: egui::Context,
    frame: eframe::Frame,
    started: Instant,
    /// Lo que se adelanta el reloj entre un clic y otro, para que no cuenten
    /// como uno doble.
    ahead: f64,
    /// Textos pintados en el último fotograma y dónde.
    pub texts: Vec<(String, egui::Rect)>,
    /// El texto del portapapeles. Como en eframe, llega cuando lo pide la
    /// ventana principal (y solo ella).
    pub clipboard: Option<String>,
    paste_asked: bool,
    pub size: egui::Vec2,
    state: PathBuf,
    edit: PathBuf,
}

impl Screen {
    /// Abierta, sin crear el baúl que ofrece (hasta entonces no se reabre
    /// nada).
    pub fn open(dir: &Path) -> Self {
        let mut screen = Self::start(dir);
        screen.wait("el diálogo del baúl", |s| s.sees("Ahora no"));
        // (El llavero contesta cuando quiere y añade una fila al diálogo: si lo
        // hace mientras se pulsa, el botón se mueve y el clic cae fuera.)
        for _ in 0..3 {
            if screen.sees("Ahora no") {
                screen.click("Ahora no");
            }
        }
        screen
    }

    pub fn start(dir: &Path) -> Self {
        Self::start_as(dir, "personal", godremote::i18n::Lang::Es)
    }

    /// Con esa carpeta personal (dentro del perfil) y en ese idioma, que
    /// tiene que ser el de los ajustes.
    pub fn start_as(dir: &Path, person: &str, lang: godremote::i18n::Lang) -> Self {
        let home = dir.join("perfil");
        // SAFETY: las pruebas que la usan van de una en una.
        unsafe {
            std::env::set_var("GODREMOTE_HOME", &home);
            std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.join("known_hosts"));
            std::env::set_var("HOME", home.join(person));
            std::env::remove_var("SSH_AUTH_SOCK");
        }
        godremote::i18n::set(lang);
        let ctx = egui::Context::default();
        // El reloj es el de verdad: con la máquina cargada, entre pulsar y
        // soltar puede pasar tanto que ya no contaría como un clic.
        ctx.options_mut(|o| o.input_options.max_click_duration = f64::INFINITY);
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
            clipboard: None,
            paste_asked: false,
            size: egui::vec2(1400.0, 860.0),
            state: home.join("state.json"),
            edit: home.join("edit"),
        }
    }

    pub fn frame_with(&mut self, edit: impl FnOnce(&mut egui::RawInput)) {
        self.quick_frame(edit);
        std::thread::sleep(Duration::from_millis(5));
    }

    /// Un fotograma, sin dejar tiempo a lo que se hace por detrás.
    fn quick_frame(&mut self, edit: impl FnOnce(&mut egui::RawInput)) {
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            time: Some(self.started.elapsed().as_secs_f64() + self.ahead),
            focused: true,
            ..Default::default()
        };
        if std::mem::take(&mut self.paste_asked)
            && let Some(text) = self.clipboard.clone()
        {
            input.events.push(egui::Event::Paste(text));
        }
        edit(&mut input);
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut output = self.ctx.run_ui(input, |ui| {
            eframe::App::logic(app, ui.ctx(), frame);
            eframe::App::ui(app, ui, frame);
        });
        // No hay nadie que pinte: las texturas se descartan a propósito.
        output.textures_delta.clear();
        self.paste_asked = output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .contains(&egui::ViewportCommand::RequestPaste);
        self.texts = painted_texts(&output);
    }

    /// Pasa el ratón por encima de todo lo que se ve (menos de lo que ya se
    /// miró en el mismo sitio), y devuelve los textos que han salido: los de la
    /// pantalla y los que aparecen al pasar por encima.
    pub fn sweep(&mut self, done: &mut HashSet<(String, [i32; 2])>) -> Vec<String> {
        self.ctx.all_styles_mut(|style| {
            style.interaction.tooltip_delay = 0.0;
            style.interaction.show_tooltips_only_when_still = false;
        });
        self.settle();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, self.size);
        let spots = self.texts.clone();
        let mut seen: HashSet<String> = spots.iter().map(|(text, _)| text.clone()).collect();
        for (text, rect) in spots {
            let pos = rect.center();
            let place = [pos.x as i32, pos.y as i32];
            if !screen.contains(pos) || !done.insert((text, place)) {
                continue;
            }
            for _ in 0..2 {
                self.quick_frame(|i| i.events.push(egui::Event::PointerMoved(pos)));
            }
            seen.extend(self.texts.iter().map(|(text, _)| text.clone()));
        }
        self.frame_with(|i| i.events.push(egui::Event::PointerGone));
        self.settle();
        seen.into_iter().collect()
    }

    pub fn settle(&mut self) {
        for _ in 0..4 {
            self.frame_with(|_| {});
        }
    }

    pub fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(text))
    }

    pub fn all_texts(&self) -> Vec<&str> {
        self.texts.iter().map(|(t, _)| t.as_str()).collect()
    }

    /// Espera a que pase algo.
    pub fn wait(&mut self, what: &str, until: impl Fn(&Self) -> bool) {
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
    pub fn never(&mut self, what: &str, time: Duration, happens: impl Fn(&Self) -> bool) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.frame_with(|_| {});
            assert!(!happens(self), "{what}; se ve {:?}", self.all_texts());
        }
    }

    /// Dónde está pintado un texto: el que coincide entero o, si no, uno que lo
    /// contenga (el último, que es el que queda encima).
    pub fn rect_of(&self, text: &str) -> egui::Rect {
        let mut texts = self.texts.iter().rev();
        let exact = texts.clone().find(|(t, _)| t == text);
        match exact.or_else(|| texts.find(|(t, _)| t.contains(text))) {
            Some((_, rect)) => *rect,
            None => panic!("no se ve {text:?} entre {:?}", self.all_texts()),
        }
    }

    fn press(&mut self, text: &str, button: egui::PointerButton) {
        self.settle();
        self.press_at(self.rect_of(text).center(), button);
    }

    fn press_at(&mut self, pos: egui::Pos2, button: egui::PointerButton) {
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

    pub fn click(&mut self, text: &str) {
        self.press(text, egui::PointerButton::Primary);
    }

    /// Pulsa en un punto (el centro de un texto puede quedar debajo de algo).
    pub fn click_at(&mut self, pos: egui::Pos2) {
        self.press_at(pos, egui::PointerButton::Primary);
    }

    pub fn right_click(&mut self, text: &str) {
        self.press(text, egui::PointerButton::Secondary);
    }

    pub fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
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

    /// Escribe en el campo que tiene el foco.
    pub fn write(&mut self, text: &str) {
        self.frame_with(|i| i.events.push(egui::Event::Text(text.to_string())));
        self.settle();
    }

    /// Sustituye lo que haya en el campo que tiene el foco y acepta.
    pub fn enter(&mut self, text: &str) {
        self.key(egui::Key::A, egui::Modifiers::COMMAND);
        self.frame_with(|i| i.events.push(egui::Event::Text(text.to_string())));
        self.settle();
        self.key(egui::Key::Enter, egui::Modifiers::NONE);
    }

    /// Las pestañas que se reabrirían la próxima vez.
    pub fn saved(&self) -> serde_json::Value {
        let text = std::fs::read_to_string(&self.state).unwrap_or_default();
        serde_json::from_str::<serde_json::Value>(&text).unwrap_or_default()["pestanas"].take()
    }

    /// La copia de este equipo de un fichero abierto con «Editar».
    pub fn copy_of(&self, name: &str) -> Option<PathBuf> {
        let folders = std::fs::read_dir(&self.edit).ok()?;
        let copies = folders.flatten().map(|folder| folder.path().join(name));
        copies.into_iter().find(|copy| copy.exists())
    }

    /// Se abre un fichero con «Editar» y se espera a tener su copia.
    pub fn edit(&mut self, name: &str) -> PathBuf {
        self.right_click(&format!("📄 {name}"));
        self.click("📝 Editar");
        self.wait("la copia en el editor", |s| s.sees("se sube al guardar"));
        self.copy_of(name).expect("la copia")
    }

    pub fn connected(&mut self, file: &str) {
        self.wait(&format!("la vuelta a la carpeta de {file}"), |s| {
            s.sees(file) && !s.sees("Desconectado") && !s.sees("Reconectando")
        });
    }
}
