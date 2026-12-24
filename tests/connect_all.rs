//! «Conectar con todos» con la aplicación entera: sin ventana, fotograma a
//! fotograma, pulsando donde pulsaría cualquiera y contra equipos de mentira
//! que apuntan quién se conecta, qué les llega y cuándo se les cuelga. El
//! último tramo es con un `sshd` de verdad (se omite si falta o si no se es
//! root).
//!
//! Es una sola prueba: la carpeta de datos va en una variable de entorno y
//! el idioma vale para todo el proceso.
#![cfg(target_os = "linux")]

mod common;

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use eframe::App as _;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, vec2};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, FtpSecurity, Protocol, Session, Tree};
use godremote::ui::App;
use godremote::views::{View, ViewStore};
use uuid::Uuid;

const PASSWORD: &str = "clave-de-prueba";

// ----------------------------------------------------------------------
// Los equipos
// ----------------------------------------------------------------------

/// Qué contesta un equipo de mentira al que se conecta.
#[derive(Clone, Copy)]
enum Talk {
    /// Nada: a Telnet le basta con que se le abra la puerta; los demás se
    /// quedan esperando.
    Nothing,
    /// Que hace falta la contraseña de VNC.
    VncPassword,
}

#[derive(Default)]
struct Log {
    /// Conexiones que ha recibido.
    accepted: usize,
    /// De esas, las que siguen abiertas.
    open: usize,
    received: Vec<u8>,
    streams: Vec<TcpStream>,
}

struct Host {
    port: u16,
    log: Arc<Mutex<Log>>,
}

impl Host {
    fn start(talk: Talk) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Log::default()));
        let shared = log.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let log = shared.clone();
                {
                    let mut log = log.lock().unwrap();
                    log.accepted += 1;
                    log.open += 1;
                    log.streams.push(stream.try_clone().unwrap());
                }
                std::thread::spawn(move || {
                    let _ = answer(&mut stream, talk);
                    let mut chunk = [0u8; 1024];
                    while let Ok(n @ 1..) = stream.read(&mut chunk) {
                        log.lock().unwrap().received.extend(&chunk[..n]);
                    }
                    log.lock().unwrap().open -= 1;
                });
            }
        });
        Self { port, log }
    }

    fn log(&self) -> MutexGuard<'_, Log> {
        self.log.lock().unwrap()
    }

    fn accepted(&self) -> usize {
        self.log().accepted
    }

    fn open(&self) -> usize {
        self.log().open
    }

    fn got(&self, text: &str) -> bool {
        String::from_utf8_lossy(&self.log().received).contains(text)
    }

    /// Cuelga a todos los que tenga conectados.
    fn cut(&self) {
        for stream in self.log().streams.drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    /// Este equipo en el árbol.
    fn session(&self, name: &str, protocol: Protocol) -> Session {
        session(name, protocol, self.port)
    }
}

/// Lo primero que dice un equipo.
fn answer(stream: &mut TcpStream, talk: Talk) -> std::io::Result<()> {
    if let Talk::VncPassword = talk {
        stream.write_all(b"RFB 003.008\n")?;
        stream.read_exact(&mut [0; 12])?;
        // Un solo tipo de seguridad, el de contraseña, y su reto.
        stream.write_all(&[1, 2])?;
        stream.read_exact(&mut [0; 1])?;
        stream.write_all(&[7; 16])?;
    }
    Ok(())
}

fn session(name: &str, protocol: Protocol, port: u16) -> Session {
    Session {
        id: Uuid::new_v4(),
        name: name.into(),
        protocol,
        host: "127.0.0.1".into(),
        port,
        username: "root".into(),
        ..Default::default()
    }
}

/// Conexiones recibidas entre todos.
fn accepted(hosts: &[Host]) -> usize {
    hosts.iter().map(Host::accepted).sum()
}

/// Las que siguen abiertas entre todos.
fn open(hosts: &[Host]) -> usize {
    hosts.iter().map(Host::open).sum()
}

// ----------------------------------------------------------------------
// La aplicación
// ----------------------------------------------------------------------

const SCREEN: egui::Vec2 = vec2(1280.0, 860.0);

struct Window {
    ctx: egui::Context,
    app: App,
    frame: eframe::Frame,
    time: f64,
    modifiers: Modifiers,
    /// Los textos del último fotograma y dónde están.
    texts: Vec<(String, Rect)>,
    /// Todos los avisos que han pasado por la barra de estado.
    notices: Vec<String>,
    /// Se ha pulsado el aspa de la ventana.
    closing: bool,
}

impl Window {
    /// Abre GodRemote con lo que haya en la carpeta de datos y, si pregunta
    /// por el baúl, contesta con ese botón.
    fn open(vault: &str) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let ctx = egui::Context::default();
        let app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()), runtime);
        let mut window = Self {
            ctx,
            app,
            frame: eframe::Frame::_new_kittest(),
            time: 0.0,
            modifiers: Modifiers::NONE,
            texts: vec![],
            notices: vec![],
            closing: false,
        };
        window.until("la pregunta del baúl", |w| w.sees(vault));
        window.click(vault);
        window.until("que se quite", |w| !w.sees(vault));
        window
    }

    fn step(&mut self, events: Vec<Event>) {
        // (Las conexiones van con el reloj de verdad.)
        std::thread::sleep(Duration::from_millis(3));
        self.time += 0.02;
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        raw.events
            .insert(0, Event::ModifiersChanged(self.modifiers));
        if std::mem::take(&mut self.closing) {
            let root = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
            root.events.push(egui::ViewportEvent::Close);
        }
        self.app.raw_input_hook(&self.ctx, &mut raw);
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut output = self.ctx.run_ui(raw, |ui| {
            app.logic(ui.ctx(), frame);
            app.ui(ui, frame);
        });
        output.textures_delta.clear();
        fn collect(shape: &Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                Shape::Text(text) => {
                    let area = text.galley.rect.translate(text.pos.to_vec2());
                    out.push((text.galley.text().to_owned(), area));
                }
                Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, out)),
                _ => {}
            }
        }
        self.texts.clear();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut self.texts);
        }
        // Los avisos salen a la izquierda de la barra de estado.
        for (text, area) in &self.texts {
            let shown = area.top() > SCREEN.y - 26.0 && area.left() < 40.0;
            if shown && !self.notices.contains(text) {
                self.notices.push(text.clone());
            }
        }
    }

    /// Fotogramas hasta que pase algo.
    fn until(&mut self, what: &str, ready: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.step(vec![]);
            if ready(self) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "no llegó: {what}. Se ve: {:?}",
                self.all_texts()
            );
        }
    }

    /// Fotogramas durante este tiempo: para lo que no tiene que pasar.
    fn wait(&mut self, milliseconds: u64) {
        let end = Instant::now() + Duration::from_millis(milliseconds);
        while Instant::now() < end {
            self.step(vec![]);
        }
    }

    fn all_texts(&self) -> Vec<&str> {
        self.texts.iter().map(|(text, _)| text.as_str()).collect()
    }

    fn sees(&self, text: &str) -> bool {
        self.count(text) > 0
    }

    /// Cuántas veces se ve.
    fn count(&self, text: &str) -> usize {
        self.texts.iter().filter(|(t, _)| t.contains(text)).count()
    }

    /// Dónde está un texto; si no hay uno igual, el primero que lo lleve.
    fn place_of(&self, text: &str) -> Pos2 {
        self.texts
            .iter()
            .find(|(t, _)| t == text)
            .or_else(|| self.texts.iter().find(|(t, _)| t.contains(text)))
            .map(|(_, area)| area.center())
            .unwrap_or_else(|| panic!("no se ve {text:?}. Se ve: {:?}", self.all_texts()))
    }

    fn press(&mut self, text: &str, button: PointerButton) {
        let pos = self.place_of(text);
        // (Bastante después del anterior: si no, serían dos seguidos.)
        self.time += 1.0;
        let press = |pressed| Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.step(vec![Event::PointerMoved(pos)]);
        self.step(vec![press(true)]);
        self.step(vec![press(false)]);
        for _ in 0..3 {
            self.step(vec![]);
        }
    }

    fn click(&mut self, text: &str) {
        self.press(text, PointerButton::Primary);
    }

    fn type_text(&mut self, text: &str) {
        self.step(vec![Event::Text(text.into())]);
        self.step(vec![]);
    }

    fn key(&mut self, modifiers: Modifiers, key: Key) {
        self.modifiers = modifiers;
        for pressed in [true, false] {
            self.step(vec![Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        self.modifiers = Modifiers::NONE;
        self.step(vec![]);
    }

    /// Cierra la pestaña que se está viendo.
    fn close_tab(&mut self) {
        let modifiers = Modifiers {
            ctrl: true,
            command: true,
            shift: true,
            ..Modifiers::NONE
        };
        self.key(modifiers, Key::W);
    }

    /// Abre la lista de una carpeta (o de una vista) con el botón derecho.
    fn open_list(&mut self, place: &str, entry: &str) {
        self.press(place, PointerButton::Secondary);
        self.until("su menú", |w| w.sees(entry));
        self.click(entry);
    }
}

/// Deja la carpeta de datos con estas carpetas de equipos y nada más.
fn profile(home: &Path, language: &str, folders: Vec<(&str, Vec<Session>)>) {
    std::fs::remove_dir_all(home).ok();
    std::fs::create_dir_all(home).unwrap();
    let settings = serde_json::json!({
        "idioma": language, "avisar_versiones": false, "restaurar_pestanas": false,
        "confirmar_cierre": false, "servidor_x": {"integrado": false},
        "barra_servidor": {"visible": false},
    });
    std::fs::write(home.join("settings.json"), settings.to_string()).unwrap();
    // (Ni las novedades de la versión ni la felicitación de las fiestas:
    // saldrían delante de lo que se pulsa.)
    std::fs::write(home.join("novedades.json"), r#"{"vista": "999.0.0"}"#).unwrap();
    std::fs::write(home.join("felicitacion.json"), r#"{"no_volver": true}"#).unwrap();
    let mut tree = Tree::default();
    for (name, hosts) in folders {
        let folder = tree.add_folder(None, name);
        for host in hosts {
            tree.upsert_session(Some(folder), host);
        }
    }
    tree.save(&home.join("sessions.json")).unwrap();
}

// ----------------------------------------------------------------------
// La prueba
// ----------------------------------------------------------------------

#[test]
fn connecting_to_every_host_of_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("datos");
    // SAFETY: es la única prueba del proceso y todavía no hay hilos.
    unsafe {
        std::env::set_var("HOME", dir.path());
        std::env::set_var("GODREMOTE_HOME", &home);
        std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("conocidos"));
        std::env::remove_var("XDG_RUNTIME_DIR");
        std::env::remove_var("DBUS_SESSION_BUS_ADDRESS");
        std::env::remove_var("SSH_AUTH_SOCK");
        std::env::remove_var("GODREMOTE_CAPTURA");
    }
    four_at_a_time_and_stopping(&home);
    tiles_and_typing_in_all(&home);
    more_than_fit_in_the_mosaic(&home);
    questions_come_one_by_one_and_can_be_stopped(&home);
    a_password_is_only_for_the_question_in_sight(&home);
    a_question_inside_a_tab_that_is_not_in_sight(&home);
    a_view_in_english_with_the_vault_locked(&home);
    with_a_real_sshd(&home, dir.path());
}

/// Ocho equipos que aceptan la conexión y se quedan callados.
fn four_at_a_time_and_stopping(home: &Path) {
    let hosts: Vec<Host> = (0..8).map(|_| Host::start(Talk::Nothing)).collect();
    let sessions = hosts
        .iter()
        .enumerate()
        .map(|(n, host)| {
            // Uno de los que se quedan esperando es un explorador de
            // ficheros: se cancela por otro camino.
            let protocol = match n {
                2 => Protocol::Sftp,
                _ => Protocol::Ssh,
            };
            host.session(&format!("lento-{}", n + 1), protocol)
        })
        .collect();
    profile(home, "es", vec![("Lentos", sessions), ("Vacía", vec![])]);
    let mut w = Window::open("Ahora no");

    // Una carpeta sin equipos no lo ofrece.
    w.press("Vacía", PointerButton::Secondary);
    w.until("el menú", |w| w.sees("Eliminar"));
    assert!(!w.sees("Conectar con todos"), "{:?}", w.all_texts());
    w.key(Modifiers::NONE, Key::Escape);

    w.open_list("Lentos", "Conectar con todos (8)…");
    w.until("la lista", |w| w.sees("8 de 8"));
    w.click("Ponerlos en mosaico");
    w.click("Conectar con 8");
    // Cuatro y ninguno más mientras no pase nada.
    w.until("los cuatro primeros", |_| accepted(&hosts) == 4);
    w.wait(1500);
    let each = |hosts: &[Host]| hosts.iter().map(Host::accepted).collect::<Vec<_>>();
    assert_eq!(each(&hosts), [1, 1, 1, 1, 0, 0, 0, 0]);

    // Uno falla: el quinto. Y no se cuenta nada todavía.
    hosts[1].cut();
    w.until("el quinto", |_| hosts[4].accepted() == 1);
    w.wait(700);
    assert_eq!(accepted(&hosts), 5);
    assert_eq!(w.notices, [""; 0]);
    // Se cierra una pestaña a mitad (la primera, que es la que se ve): su
    // intento se cuelga y le toca al sexto.
    w.close_tab();
    w.until("el sexto", |_| hosts[5].accepted() == 1);
    w.until("que se cuelgue el primero", |_| hosts[0].open() == 0);
    w.wait(700);
    assert_eq!(each(&hosts), [1, 1, 1, 1, 1, 1, 0, 0]);
    assert_eq!(open(&hosts), 4);

    // En el panel de actividad, lo que lleva y «Parar».
    w.click("en marcha");
    w.until("la fila de la tanda", |w| w.sees("8 equipos de «Lentos»"));
    assert!(w.sees("2 / 8"), "{:?}", w.all_texts());
    assert!(w.sees("Conectando: lento-3, lento-4, lento-5, lento-6"));
    assert!(w.sees("⊞ Dividida"));
    w.click("⏹ Parar");
    // Los que estaban a medias se cuelgan (también el explorador de
    // ficheros) y no empieza ninguno más.
    w.until("que se cuelguen todos", |_| open(&hosts) == 0);
    w.wait(700);
    assert_eq!(accepted(&hosts), 6);
    // Un aviso, y uno solo.
    assert_eq!(w.notices.len(), 1, "{:?}", w.notices);
    let told = &w.notices[0];
    assert!(
        told.starts_with("Parado: conectado con 0 de 8 equipos. No ha entrado lento-2"),
        "{told}"
    );
    // La que falló se queda, con su motivo; las paradas, no. Y con una sola
    // no hay mosaico.
    assert!(w.sees("Falló: lento-2"), "{:?}", w.all_texts());
    assert!(w.sees("⊞ Dividir"));
}

/// Mosaico y escribir en todos, con uno que falla y otro que tarda.
fn tiles_and_typing_in_all(home: &Path) {
    let hosts: Vec<Host> = (0..4).map(|_| Host::start(Talk::Nothing)).collect();
    let slow = Host::start(Talk::Nothing);
    let mut sessions: Vec<Session> = hosts
        .iter()
        .enumerate()
        .map(|(n, host)| host.session(&format!("tel-{}", n + 1), Protocol::Telnet))
        .collect();
    sessions.insert(1, session("caído", Protocol::Telnet, common::free_port()));
    sessions.insert(2, slow.session("mudo", Protocol::Ssh));
    let silent: Vec<Host> = (0..2).map(|_| Host::start(Talk::Nothing)).collect();
    let others = ["callado-1", "callado-2"].iter().zip(&silent);
    let others = others.map(|(name, host)| host.session(name, Protocol::Ssh));
    let folders = vec![("Mixta", sessions), ("Callados", others.collect())];
    profile(home, "es", folders);
    let mut w = Window::open("Ahora no");

    w.open_list("Mixta", "Conectar con todos (6)…");
    w.until("la lista", |w| w.sees("6 de 6"));
    w.click("Ponerlos en mosaico");
    w.click("Escribir en todos a la vez");
    w.click("Conectar con 6");
    w.until("los que entran", |_| accepted(&hosts) == 4);
    w.until("el que tarda", |_| slow.accepted() == 1);
    // Mientras falte uno, lo que se escribe va solo al que se está usando.
    w.type_text("uno-solo");
    w.until("lo escrito", |_| hosts[0].got("uno-solo"));
    w.wait(700);
    for host in &hosts[1..] {
        assert!(!host.got("uno-solo"));
    }
    assert_eq!(w.notices, [""; 0]);

    // Falla el último: se cuenta de una vez y ya se escribe en los cuatro.
    slow.cut();
    w.until("el aviso", |w| !w.notices.is_empty());
    w.wait(300);
    assert_eq!(
        w.notices,
        [
            "Conectado con 4 de 6 equipos. No han entrado: caído, mudo. Lo que escribas en uno va a \
          los 4."
        ]
    );
    // En el mosaico están los seis: los que no han entrado enseñan por qué.
    assert_eq!(w.count("⛶"), 6, "{:?}", w.all_texts());
    w.type_text("para-todos");
    w.until("lo escrito en todos", |_| {
        hosts.iter().all(|host| host.got("para-todos"))
    });

    // Otra tanda en mosaico, que se para sin que entre ninguno: vuelve el
    // que había. (En el panel se para también la difusión, que es otra cosa.)
    w.open_list("Callados", "Conectar con todos (2)…");
    w.until("la lista", |w| w.sees("2 de 2"));
    w.click("Conectar con 2");
    w.until("los callados", |_| accepted(&silent) == 2);
    assert_eq!(w.count("⛶"), 2, "{:?}", w.all_texts());
    w.click("en marcha");
    w.until("las dos filas", |w| w.count("⏹ Parar") == 2);
    w.click("⏹ Parar");
    w.click("⏹ Parar");
    w.until("que se cuelguen", |_| open(&silent) == 0);
    assert_eq!(w.count("⛶"), 6, "{:?}", w.all_texts());
    assert_eq!(open(&hosts), 4);

    // Otra vez: los que ya están se aprovechan y solo se conecta con los
    // que faltaban.
    w.open_list("Mixta", "Conectar con todos (6)…");
    w.until("la lista", |w| w.count("ya conectado") == 4);
    w.click("Conectar con 6");
    w.until("el que tarda", |_| slow.accepted() == 2);
    w.wait(700);
    assert_eq!(accepted(&hosts), 4);
    assert_eq!(open(&hosts), 4);
}

/// Veinte: se pregunta antes, y en el mosaico no caben todos.
fn more_than_fit_in_the_mosaic(home: &Path) {
    let hosts: Vec<Host> = (0..20).map(|_| Host::start(Talk::Nothing)).collect();
    let sessions = hosts
        .iter()
        .enumerate()
        .map(|(n, host)| host.session(&format!("vm-{:02}", n + 1), Protocol::Telnet))
        .collect();
    profile(home, "es", vec![("Muchos", sessions)]);
    let mut w = Window::open("Ahora no");

    w.open_list("Muchos", "Conectar con todos (20)…");
    w.until("la lista", |w| w.sees("20 de 20"));
    w.click("Ponerlos en mosaico");
    assert!(w.sees("Caben 16 a la vez: los otros 4 se quedan en su pestaña."));
    w.click("Conectar con 20");
    assert!(w.sees("Vas a conectar con 20 equipos de una vez. ¿Seguro?"));
    w.wait(500);
    assert_eq!(accepted(&hosts), 0);
    w.click("Sí, conectar");
    w.until("los veinte", |_| accepted(&hosts) == 20);
    w.until("el aviso", |w| !w.notices.is_empty());
    assert_eq!(w.notices, ["Conectado con los 20 equipos."]);
    assert_eq!(w.count("⛶"), 16);
    // No se ha pedido escribir en todos.
    w.type_text("uno-solo");
    w.wait(700);
    assert_eq!(hosts.iter().filter(|h| h.got("uno-solo")).count(), 1);
}

/// Tres equipos que piden contraseña: salen de una en una, y se puede parar
/// desde la propia pregunta.
fn questions_come_one_by_one_and_can_be_stopped(home: &Path) {
    let hosts: Vec<Host> = (0..3).map(|_| Host::start(Talk::VncPassword)).collect();
    let sessions = hosts
        .iter()
        .enumerate()
        .map(|(n, host)| host.session(&format!("pantalla-{}", n + 1), Protocol::Vnc))
        .collect();
    profile(home, "es", vec![("Pantallas", sessions)]);
    let mut w = Window::open("Ahora no");

    w.open_list("Pantallas", "Conectar con todos (3)…");
    w.until("la lista", |w| w.sees("3 de 3"));
    // Sin terminales no hay mosaico ni en qué escribir.
    w.click("Conectar con 3");
    w.until("la primera pregunta", |w| w.sees("⏹ Parar"));
    w.until("los tres", |_| open(&hosts) == 3);
    w.wait(500);
    assert!(w.sees("Conectando con todos: 0 de 3"));
    assert_eq!(w.count("⏹ Parar"), 1);
    w.click("⏹ Parar");
    w.until("que se cuelguen todos", |_| open(&hosts) == 0);
    w.wait(500);
    // Ni queda otra pregunta detrás, ni ninguna pestaña.
    assert!(!w.sees("⏹ Parar") && !w.sees("Conectando con todos"));
    assert_eq!(w.notices, ["Parado: conectado con 0 de 3 equipos."]);
    assert_eq!(accepted(&hosts), 3);
}

/// Un programa de fuera y un equipo piden su contraseña a la vez: sale una
/// pregunta y, cuando se contesta, la otra. Ni el Intro ni el Escape de la que
/// se ve contestan a las demás.
fn a_password_is_only_for_the_question_in_sight(home: &Path) {
    // (En Windows no hay dos: la del programa de fuera la hace él.)
    if cfg!(windows) {
        return;
    }
    let (line, screen) = (Host::start(Talk::Nothing), Host::start(Talk::VncPassword));
    let mut outside = session("escritorio", Protocol::Rdp, common::free_port());
    outside.rdp.embedded = false;
    let sessions = vec![
        line.session("tel-1", Protocol::Telnet),
        outside,
        screen.session("pantalla", Protocol::Vnc),
    ];
    profile(home, "es", vec![("Mezcla", sessions)]);
    // (Con algo conectado, al salir se pregunta.)
    let settings = home.join("settings.json");
    let text = std::fs::read_to_string(&settings).unwrap();
    let asks = text.replace(r#""confirmar_cierre":false"#, r#""confirmar_cierre":true"#);
    assert_ne!(asks, text);
    std::fs::write(&settings, asks).unwrap();
    let mut w = Window::open("Ahora no");
    let (first, second) = ("Escritorio remoto", "Contraseña VNC");

    w.open_list("Mezcla", "Conectar con todos (3)…");
    // (El que se abre en otro programa no viene marcado.)
    w.until("la lista", |w| w.sees("2 de 3"));
    w.click("Todos");
    w.click("Conectar con 3");
    w.until("la del programa de fuera", |w| w.sees(first));
    w.until("los otros dos", |_| line.open() == 1 && screen.open() == 1);
    w.wait(500);
    assert!(w.sees(first) && !w.sees(second));
    // Sin nada escrito, Intro no la contesta. Ni a la que espera.
    w.key(Modifiers::NONE, Key::Enter);
    w.type_text("cla");
    // «¿Salir?» se acaba de pedir y sale encima; al irse, se sigue escribiendo.
    w.closing = true;
    w.until("la de salir", |w| w.sees("¿Salir de GodRemote?"));
    w.wait(200);
    w.key(Modifiers::NONE, Key::Escape);
    w.wait(300);
    assert!(!w.sees("¿Salir de GodRemote?") && w.sees(first));
    w.type_text("ve");
    let dots = |w: &Window| {
        let hidden = |t: &&(String, Rect)| !t.0.is_empty() && t.0.chars().all(|c| c == '•');
        let shown = w.texts.iter().find(hidden);
        shown.map_or(0, |(text, _)| text.chars().count())
    };
    assert_eq!(dots(&w), 5, "{:?}", w.all_texts());
    assert!(!w.sees(second) && screen.log().received.is_empty());

    // Se cancela esa, y solo esa.
    w.key(Modifiers::NONE, Key::Escape);
    w.until("la siguiente", |w| w.sees(second) && !w.sees(first));
    assert_eq!(dots(&w), 0);
    assert_eq!((line.open(), screen.open()), (1, 1));
    w.type_text("suya");
    w.key(Modifiers::NONE, Key::Enter);
    w.until("la contraseña", |_| screen.log().received.len() == 16);
    w.wait(300);
    assert!(!w.sees(first) && !w.sees(second));
}

/// Un FTP sin cifrar pregunta antes de mandar la contraseña, y solo se ve
/// en su pestaña: se dice cuál es, y se llega a ella desde el panel.
fn a_question_inside_a_tab_that_is_not_in_sight(home: &Path) {
    if !godremote::HAS_FTP {
        return;
    }
    let host = Host::start(Talk::Nothing);
    let mut ftp = session("copias", Protocol::Ftp, common::free_port());
    ftp.ftp.security = FtpSecurity::Plain;
    let sessions = vec![host.session("tel-1", Protocol::Telnet), ftp];
    profile(home, "es", vec![("Almacén", sessions)]);
    let mut w = Window::open("Ahora no");

    w.open_list("Almacén", "Conectar con todos (2)…");
    w.until("la lista", |w| w.sees("2 de 2"));
    w.click("Conectar con 2");
    w.until("el aviso", |w| !w.notices.is_empty());
    assert_eq!(w.notices, ["Falta contestar en su pestaña: copias"]);
    assert!(!w.sees("FTP sin cifrar"));
    // Aún no ha acabado: sigue en el panel, y de ahí a su pestaña.
    w.click("en marcha");
    w.until("la fila de la tanda", |w| w.sees("1 / 2"));
    w.click("➡ Ir");
    w.until("su pregunta", |w| w.sees("FTP sin cifrar"));
    w.click("Cancelar");
    w.until("el final", |w| w.notices.len() == 2);
    assert_eq!(
        w.notices[1],
        "Conectado con 1 de 2 equipos. No ha entrado copias (Cancelado: la contraseña no se ha \
         enviado sin cifrar)."
    );
}

/// Una vista guardada, en inglés y con el baúl cerrado.
fn a_view_in_english_with_the_vault_locked(home: &Path) {
    let tagged: Vec<Host> = (0..2).map(|_| Host::start(Talk::Nothing)).collect();
    let other = Host::start(Talk::Nothing);
    let mut sessions: Vec<Session> = tagged
        .iter()
        .enumerate()
        .map(|(n, host)| {
            let mut session = host.session(&format!("web-{}", n + 1), Protocol::Ssh);
            session.tags = vec!["frontal".into()];
            session
        })
        .collect();
    let second = sessions.pop().unwrap();
    // (Cada uno en su carpeta, y con ellos uno que no lleva la etiqueta.)
    profile(
        home,
        "en",
        vec![
            ("Madrid", sessions),
            ("Lugo", vec![other.session("db-1", Protocol::Ssh), second]),
        ],
    );
    ViewStore {
        views: vec![View::new("Frontales", "#frontal")],
    }
    .save(&ViewStore::file(home))
    .unwrap();
    godremote::vault::Vault::create(&home.join("vault.json"), PASSWORD).unwrap();
    let mut w = Window::open("Continue without the vault");

    // Se pide el baúl antes de conectar con ninguno.
    let locked = "With the vault open, they all log in with what you have saved.";
    let connect = |w: &mut Window| {
        w.open_list("Frontales", "Connect to all (2)…");
        w.until("la lista", |w| w.sees("2 of 2"));
        w.click("Connect to 2");
        w.until("el baúl", |w| w.sees(locked));
    };
    connect(&mut w);
    w.wait(700);
    assert_eq!(accepted(&tagged), 0);
    // Ahí mismo se puede dejar.
    w.click("⏹ Stop");
    w.wait(500);
    assert!(!w.sees(locked));
    assert_eq!(w.notices, ["Stopped: connected to 0 of 2 hosts."]);
    assert_eq!(accepted(&tagged), 0);

    // O seguir sin él, y no se vuelve a pedir: cada uno preguntará lo suyo.
    connect(&mut w);
    w.click("Continue without the vault");
    w.until("los dos", |_| accepted(&tagged) == 2);
    w.wait(500);
    assert!(!w.sees(locked));

    // O abrirlo.
    tagged.iter().for_each(Host::cut);
    w.until("el aviso", |w| {
        w.notices
            .iter()
            .any(|n| n.starts_with("Could not connect to any of the 2 hosts: web-1, web-2"))
    });
    connect(&mut w);
    w.type_text(PASSWORD);
    w.key(Modifiers::NONE, Key::Enter);
    w.until("los dos otra vez", |_| accepted(&tagged) == 4);
    assert!(!w.sees(locked));
    // El que no está en la vista, ni tocarlo.
    assert_eq!(other.accepted(), 0);
}

/// Ocho equipos que son el mismo `sshd`: una orden escrita una vez se
/// ejecuta ocho veces.
fn with_a_real_sshd(home: &Path, dir: &Path) {
    if common::find_program("sshd").is_none() || !common::is_root() {
        eprintln!("OMITIDA: hace falta sshd y ser root");
        return;
    }
    let ssh = dir.join("sshd");
    std::fs::create_dir(&ssh).unwrap();
    keys::generate(&ssh, "id", KeyAlgorithm::Ed25519, "", None).unwrap();
    let (_sshd, port, _log) = common::start_sshd(&ssh, &ssh.join("id.pub"), "");
    let known = std::fs::read_to_string(ssh.join("host_key.pub")).unwrap();
    std::fs::write(dir.join("conocidos"), format!("[127.0.0.1]:{port} {known}")).unwrap();
    let sessions = (1..=8)
        .map(|n| Session {
            auth: AuthMethod::Key,
            key_path: ssh.join("id").display().to_string(),
            ..session(&format!("web-0{n}"), Protocol::Ssh, port)
        })
        .collect();
    profile(home, "es", vec![("Producción", sessions)]);
    let mut w = Window::open("Ahora no");

    w.open_list("Producción", "Conectar con todos (8)…");
    w.until("la lista", |w| w.sees("8 de 8"));
    w.click("Ponerlos en mosaico");
    w.click("Escribir en todos a la vez");
    w.click("Conectar con 8");
    w.until("el aviso", |w| !w.notices.is_empty());
    assert_eq!(
        w.notices,
        ["Conectado con los 8 equipos. Lo que escribas en uno va a los 8."]
    );
    assert_eq!(w.count("⛶"), 8);
    let marks = dir.join("marcas");
    w.type_text(&format!("echo hecho >> '{}'", marks.display()));
    w.key(Modifiers::NONE, Key::Enter);
    let lines = || {
        std::fs::read_to_string(&marks)
            .unwrap_or_default()
            .lines()
            .filter(|line| *line == "hecho")
            .count()
    };
    w.until("las ocho órdenes", |_| lines() == 8);
    w.wait(500);
    assert_eq!(lines(), 8);
}
