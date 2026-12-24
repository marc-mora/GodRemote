//! El teclado va a donde se espera, con la aplicación entera funcionando sin
//! ventana (véase `common/app.rs`) y terminales locales de verdad: tras pulsar
//! en una barra, al elegir en la paleta y en las pestañas sueltas, que hacen
//! lo mismo que las demás.
//!
//! En los terminales hay un programa que solo lee: lo que se teclea en uno se
//! ve escrito en él y, a cada Intro, contesta con sus filas y sus columnas.
//!
//! Solo en Linux: en macOS el teclado manda otros modificadores, y en Windows
//! no hay ese programa.
#![cfg(target_os = "linux")]

#[path = "common/app.rs"]
mod app;

use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Mutex, MutexGuard};

use app::{Screen, fill_profile, painted_texts, save_tabs};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2, ViewportInfo, vec2};
use godremote::model::Tree;

/// Cada prueba fija variables de entorno: van de una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const CTRL_SHIFT: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: true,
    mac_cmd: false,
    command: true,
};

// --- Las ventanas sueltas -------------------------------------------------------

/// La ventana de una pestaña suelta, que se pinta dentro del fotograma de la
/// principal, como en eframe: lo que se le manda y lo que ha pintado.
#[derive(Default)]
struct Loose {
    events: Vec<Event>,
    texts: Vec<(String, Rect)>,
    /// El tamaño con el que se pide y, si se ha cambiado, el que tiene.
    asked: Vec2,
    size: Option<Vec2>,
}

thread_local! {
    static LOOSE: RefCell<Loose> = RefCell::default();
}

/// Que las pestañas se puedan desacoplar (de una en una). Como en Wayland, no
/// se dice dónde está la ventana ni qué tamaño tiene.
fn allow_windows(ctx: &egui::Context) {
    LOOSE.take();
    ctx.set_embed_viewports(false);
    egui::Context::set_immediate_viewport_renderer(|ctx, mut viewport| {
        let (events, size) = LOOSE.with_borrow_mut(|loose| {
            loose.asked = viewport.builder.inner_size.unwrap();
            let size = loose.size.unwrap_or(loose.asked);
            (std::mem::take(&mut loose.events), size)
        });
        let id = viewport.ids.this;
        let info = ViewportInfo {
            parent: Some(viewport.ids.parent),
            focused: Some(true),
            ..Default::default()
        };
        let input = RawInput {
            viewport_id: id,
            viewports: [(id, info)].into_iter().collect(),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(ctx.input(|i| i.time)),
            focused: true,
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| (viewport.viewport_ui_cb)(ui));
        output.textures_delta.clear();
        LOOSE.with_borrow_mut(|loose| loose.texts = painted_texts(&output));
    });
}

// --- La aplicación ----------------------------------------------------------------

struct Desk {
    screen: Screen,
    _dir: tempfile::TempDir,
    _serial: MutexGuard<'static, ()>,
}

impl Desk {
    /// Con un terminal local en cada una de estas pestañas (sin nombre, el de
    /// fábrica); la primera, activa.
    fn open(tabs: &[Option<&str>]) -> Self {
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        fill_profile(dir.path(), &Tree::default());
        let shell = dir.path().join("lee");
        let script = "#!/bin/sh\nwhile read -r line; do echo \"son $(stty size) .\"; done\n";
        std::fs::write(&shell, script).unwrap();
        std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
        let settings = dir.path().join("perfil/settings.json");
        let content = std::fs::read_to_string(&settings).unwrap();
        let mut content: serde_json::Value = serde_json::from_str(&content).unwrap();
        content["shell_local"] = shell.display().to_string().into();
        std::fs::write(&settings, content.to_string()).unwrap();
        let tabs = tabs.iter().map(
            |title| serde_json::json!({ "sesion": null, "tipo": "terminal", "titulo": title }),
        );
        save_tabs(dir.path(), tabs.collect());
        let mut screen = Screen::open(dir.path());
        screen.wait("las pestañas", |s| s.sees("🎬 Grabar"));
        Self {
            screen,
            _dir: dir,
            _serial: serial,
        }
    }

    /// Teclea en la ventana principal, sin pulsar antes en ningún sitio.
    fn type_text(&mut self, text: &str) {
        self.screen
            .frame_with(|i| i.events.push(Event::Text(text.into())));
    }

    /// Lo que se teclea ahora mismo le llega a un terminal de la principal:
    /// devuelve dónde se ve escrito.
    fn typed(&mut self, text: &str) -> Rect {
        self.type_text(text);
        self.screen.wait(text, |s| s.sees(text));
        self.screen.rect_of(text)
    }

    /// Lo que se teclea en la ventana suelta.
    fn loose(&mut self, event: Event) {
        LOOSE.with_borrow_mut(|loose| loose.events.push(event));
        self.screen.settle();
    }

    fn loose_sees(text: &str) -> bool {
        LOOSE.with_borrow(|loose| loose.texts.iter().any(|(t, _)| t.contains(text)))
    }

    fn wait_loose(&mut self, text: &str) {
        self.screen.wait(text, |_| Self::loose_sees(text));
    }

    /// Pulsa en la ventana suelta sobre un texto.
    fn press_loose(&mut self, text: &str, button: PointerButton) {
        let pos = LOOSE.with_borrow(|loose| {
            let mut texts = loose.texts.iter().rev();
            let found = texts.find(|(t, _)| t.contains(text));
            let (_, rect) = found.unwrap_or_else(|| panic!("no se ve {text:?}"));
            rect.center()
        });
        self.loose(Event::PointerMoved(pos));
        for pressed in [true, false] {
            self.loose(Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
    }
}

// --- Las pruebas --------------------------------------------------------------------

/// Tras usar un botón o un menú de una barra que no abre nada donde
/// escribir, se sigue tecleando en el terminal sin pulsar en él.
#[test]
fn the_bars_give_the_keyboard_back() {
    let mut desk = Desk::open(&[Some("uno"), Some("dos")]);
    desk.typed("primero");
    for (n, button) in [
        "A+",
        "A−",
        "⏺ Registrar",
        "⏺ Registrando",
        "🎬 Grabar",
        "🎬 Grabando",
        // (La pestaña que ya está a la vista.)
        "uno",
    ]
    .into_iter()
    .enumerate()
    {
        desk.screen.click(button);
        desk.typed(&format!("tras{n}"));
    }
    // Un menú: al cerrarlo.
    let entry = "Escribir a la vez en varios terminales";
    desk.screen.click("📡 Difusión");
    assert!(desk.screen.sees(entry));
    desk.type_text("perdido");
    desk.screen.key(Key::Escape, Modifiers::NONE);
    assert!(!desk.screen.sees(entry));
    desk.typed("cerrado");
    assert!(!desk.screen.sees("perdido"));
    // Lo que abre un campo se queda con el teclado: «Buscar».
    desk.screen.click("🔍");
    desk.type_text("buscado");
    desk.screen.settle();
    let field = desk.screen.all_texts().contains(&"buscado");
    assert!(field && !desk.screen.sees("cerradobuscado"));
}

/// Al salir el mosaico, el teclado sigue en la pestaña que se estaba usando; y
/// la que se elige en la paleta se queda con él, esté donde esté.
#[test]
fn the_palette_hands_the_keyboard_over_in_the_mosaic() {
    let mut desk = Desk::open(&[Some("uno"), Some("dos")]);
    desk.screen.click("⊞ Dividir");
    desk.screen.click("Ver varios terminales a la vez");
    desk.screen.key(Key::Escape, Modifiers::NONE);
    // (El título de cada uno va encima de su terminal.)
    let [left, right] = ["uno", "dos"].map(|title| desk.screen.rect_of(title).left());
    assert!(left + 100.0 < right);
    let in_the_right = |text: Rect| text.left() > (left + right) / 2.0;
    let choose = |desk: &mut Desk, tab: &str, text: &str| {
        desk.screen.key(Key::P, CTRL_SHIFT);
        desk.type_text(tab);
        desk.screen.settle();
        desk.screen.key(Key::Enter, Modifiers::NONE);
        in_the_right(desk.typed(text))
    };
    // («dos», que aún no se había enseñado, no se lo quita a «uno».)
    assert!(!in_the_right(desk.typed("empieza")), "sigue en «uno»");
    for round in ["primera", "segunda"] {
        assert!(choose(&mut desk, "dos", &format!("a{round}")), "a «dos»");
        assert!(!choose(&mut desk, "uno", &format!("b{round}")), "a «uno»");
    }
    // También con un menú abierto, que se cierra.
    desk.screen.click("⊞ Dividida");
    assert!(choose(&mut desk, "dos", "menu"));
    // Al cerrar uno, sigue el otro.
    desk.screen.click("×");
    desk.typed("queda");
}

/// Con una ventana abierta desde la paleta, lo que se teclea es para ella: a la
/// shell que hay detrás no le llega nada. Lo que no abre ninguna devuelve el
/// teclado al terminal.
#[test]
fn a_window_opened_from_the_palette_keeps_the_keyboard() {
    for (command, window) in [
        ("ajustes", "Apariencia"),
        ("disparadores", "Disparadores"),
        ("conexión temporal", "Conexión temporal"),
        // (Con el nombre del botón, y no solo con el de la orden.)
        ("nueva sesión", "Nueva sesión"),
        ("vista dividida", "⊞ Dividida"),
    ] {
        let mut desk = Desk::open(&[Some("uno")]);
        desk.typed("zz");
        desk.screen.key(Key::P, CTRL_SHIFT);
        desk.type_text(command);
        desk.screen.settle();
        desk.screen.key(Key::Enter, Modifiers::NONE);
        desk.screen.settle();
        let texts = desk.screen.all_texts();
        assert!(desk.screen.sees(window), "{command}: {texts:?}");
        if command == "vista dividida" {
            desk.typed("orden");
            assert!(desk.screen.sees("zzorden"));
            continue;
        }
        desk.type_text("secreto");
        // De vuelta en el terminal (por donde asoma, a la derecha), lo que se
        // teclea va justo detrás.
        let line = desk.screen.rect_of("zz");
        desk.screen.click_at(line.right_center() - vec2(8.0, 0.0));
        desk.typed("fin");
        assert!(desk.screen.sees("zzfin"), "{command}");
    }
}

/// Las filas y las columnas que ha dicho cada vez el terminal.
fn sizes(texts: &[(String, Rect)]) -> Vec<(u32, u32)> {
    let said = texts.iter().filter_map(|(text, _)| {
        let mut words = text.split_whitespace();
        words.find(|word| *word == "son")?;
        let mut number = || words.next()?.parse().ok();
        Some((number()?, number()?))
    });
    said.collect()
}

/// Una pestaña suelta hace lo mismo que las demás: «Pegar» en su menú pega,
/// y sus botones le devuelven el teclado.
#[test]
fn a_tab_in_its_own_window_works_the_same() {
    let mut desk = Desk::open(&[Some("uno"), Some("dos")]);
    allow_windows(&desk.screen.ctx);
    desk.typed("antes");
    desk.screen.key(Key::Enter, Modifiers::NONE);
    desk.screen
        .wait("el tamaño", |s| !sizes(&s.texts).is_empty());
    let (rows, columns) = sizes(&desk.screen.texts)[0];
    desk.screen.right_click("uno");
    desk.screen.click("Desacoplar en una ventana");
    desk.wait_loose("antes");

    // Con el mismo ancho, para que no se corte nada de lo escrito.
    desk.loose(Event::Text("suelta".into()));
    desk.wait_loose("suelta");
    for pressed in [true, false] {
        desk.loose(Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
    }
    let said = || LOOSE.with_borrow(|loose| sizes(&loose.texts));
    desk.screen.wait("el tamaño", |_| said().len() == 2);
    assert_eq!(said()[1].1, columns);
    assert!(said()[1].0 >= rows, "{:?}", said());

    desk.screen.clipboard = Some("pegado".into());
    desk.press_loose("antes", PointerButton::Secondary);
    desk.press_loose("Pegar", PointerButton::Primary);
    desk.wait_loose("pegado");
    assert!(!desk.screen.sees("pegado"));

    for (n, button) in ["A+", "A−", "🎬 Grabar"].into_iter().enumerate() {
        desk.press_loose(button, PointerButton::Primary);
        let text = format!("tras{n}");
        desk.loose(Event::Text(text.clone()));
        desk.wait_loose(&text);
    }

    // Y se acuerda del tamaño que se le da.
    let size = vec2(700.0, 500.0);
    LOOSE.with_borrow_mut(|loose| loose.size = Some(size));
    desk.screen.settle();
    desk.press_loose("Volver a la ventana principal", PointerButton::Primary);
    desk.screen.right_click("uno");
    desk.screen.click("Desacoplar en una ventana");
    assert_eq!(LOOSE.with_borrow(|loose| loose.asked), size);
}

/// Al cambiar de idioma, el título de fábrica cambia con él; el que se ha
/// puesto a mano, no.
#[test]
fn the_titles_follow_the_language() {
    let mut desk = Desk::open(&[None, Some("Terminal local 2")]);
    // (El botón de la barra de arriba dice lo mismo que la pestaña.)
    let twice = |desk: &Desk, title: &str| {
        let texts = desk.screen.all_texts();
        texts.iter().filter(|text| **text == title).count() == 2
    };
    assert!(twice(&desk, "💻 Terminal local"));
    desk.screen.click("⚙ Ajustes");
    desk.screen.click("Español");
    desk.screen.click("English");
    assert!(twice(&desk, "💻 Local terminal"));
    assert!(desk.screen.sees("💻 Terminal local 2"));
}
