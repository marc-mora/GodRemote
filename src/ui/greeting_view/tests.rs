//! Pruebas de la felicitación, sin ventana. (Lo que se queda con las teclas,
//! en `guard`; con la aplicación entera y un terminal, en
//! `tests/greeting.rs`.)

use egui::{Key, Modifiers, PointerButton, Pos2, Shape, ViewportId, pos2, vec2};

use super::*;

/// Un reloj parado en un día.
type Today = fn() -> NaiveDate;

fn eve() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()
}

fn new_year() -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()
}

/// Una ventana con un campo de texto, un botón y un menú, y la felicitación
/// encima.
struct Screen {
    ctx: Context,
    view: GreetingView,
    around: Around,
    minimized: bool,
    time: f64,
    /// Lo que se ha escrito en el campo, que tiene el foco.
    text: String,
    clicks: usize,
    button: Pos2,
    menu: Pos2,
    /// Lo que ha dejado pasar en el último fotograma.
    passed: Vec<Event>,
    /// Vértices de la felicitación en el último fotograma.
    painted: usize,
    /// Ha llegado a salir.
    came_out: bool,
    notices: Vec<(String, bool)>,
    /// Cuándo quiere volver a pintarse.
    next: Duration,
    dir: tempfile::TempDir,
}

impl Screen {
    /// Con el arranque terminado y nada entre manos.
    fn new(today: Today) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut view = GreetingView::new(dir.path().join("felicitacion.json"));
        view.today = today;
        let ctx = Context::default();
        // (Que el cursor del campo no pida repintar por su cuenta.)
        ctx.all_styles_mut(|style| style.visuals.text_cursor.blink = false);
        Self {
            ctx,
            view,
            around: Around {
                settled: true,
                question: false,
                connecting: false,
                presentation: false,
            },
            minimized: false,
            time: 100.0,
            text: String::new(),
            clicks: 0,
            button: Pos2::ZERO,
            menu: Pos2::ZERO,
            passed: vec![],
            painted: 0,
            came_out: false,
            notices: vec![],
            next: Duration::MAX,
            dir,
        }
    }

    /// Se cierra la aplicación y se vuelve a abrir.
    fn reopen(&mut self, today: Today) {
        self.view = GreetingView::new(self.view.path.clone());
        self.view.today = today;
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.frame_after(1.0 / 60.0, events);
    }

    fn frame_after(&mut self, seconds: f64, events: Vec<Event>) {
        self.time += seconds;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let window = input.viewports.entry(ViewportId::ROOT).or_default();
        window.minimized = Some(self.minimized);
        self.view.filter(&mut input);
        self.passed = input.events.clone();
        let mut output = self.ctx.run_ui(input, |ui| {
            let field = ui.add(egui::TextEdit::singleline(&mut self.text));
            if self.time < 100.15 {
                field.request_focus();
            }
            let button = ui.button("Conectar");
            self.button = button.rect.center();
            self.clicks += usize::from(button.clicked());
            let menu = ui.button("Ver");
            self.menu = menu.rect.center();
            egui::Popup::menu(&menu).show(|ui| ui.label("Todo"));
            if !self.view.idle() {
                let notice = self.view.frame(ui.ctx(), &self.around);
                self.notices.extend(notice);
            }
        });
        output.textures_delta.clear();
        self.painted = output
            .shapes
            .iter()
            .map(|clipped| match &clipped.shape {
                Shape::Mesh(mesh) => mesh.vertices.len(),
                _ => 0,
            })
            .sum();
        self.came_out |= self.shows();
        self.next = output.viewport_output[&ViewportId::ROOT].repaint_delay;
    }

    /// Pasan unos segundos sin que nadie toque nada.
    fn pass(&mut self, seconds: f64) {
        let end = self.time + seconds;
        while self.time < end - 1e-6 {
            self.frame_after((end - self.time).min(0.1), vec![]);
        }
    }

    /// Un clic entero.
    fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![click(at, true)]);
        self.frame(vec![click(at, false)]);
    }

    fn shows(&self) -> bool {
        matches!(self.view.state, State::Showing(_))
    }

    fn done(&self) -> bool {
        matches!(self.view.state, State::Done)
    }

    fn memory(&self) -> Memory {
        Memory::load(&self.view.path)
    }

    /// Ya está saliendo, y se ve.
    fn showing(today: Today) -> Self {
        let mut screen = Self::new(today);
        screen.pass(1.7);
        assert!(screen.shows() && screen.painted > 1000);
        screen
    }
}

fn key(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn typed(letter: Key, text: &str) -> Vec<Event> {
    vec![key(letter, true), Event::Text(text.into())]
}

fn click(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

// --- Cuándo sale -------------------------------------------------------------

#[test]
fn it_comes_out_plays_and_leaves_everything_as_it_was() {
    for (today, what, length) in [
        (eve as Today, Greeting::Christmas, christmas::LENGTH),
        (new_year, Greeting::NewYear, new_year::LENGTH),
    ] {
        let mut screen = Screen::new(today);
        screen.pass(0.3);
        assert!(!screen.shows() && screen.painted == 0);
        screen.pass(0.3);
        assert!(matches!(&screen.view.state, State::Showing(scene) if scene.what == what));
        // Apuntada desde que empieza: si se cierra a medias, ya ha salido.
        assert_eq!(screen.memory().last, today().to_string());
        // Entre 8 y 11 segundos, y mientras tanto pide repintar.
        assert!((8.0..=11.0).contains(&length));
        screen.pass(f64::from(length) - 0.5);
        assert!(screen.shows() && screen.painted > 1000);
        assert!(screen.next.is_zero());
        // Al acabar deja de pedirlo, y el foco sigue donde estaba.
        screen.pass(1.0);
        assert!(screen.done() && screen.painted == 0);
        assert_eq!(screen.next, Duration::MAX);
        screen.frame(typed(Key::H, "hola"));
        assert_eq!(screen.text, "hola");
        assert!(screen.notices.is_empty());
    }
}

#[test]
fn it_comes_out_once_a_day_and_only_on_its_dates() {
    let comes_out = |screen: &mut Screen, today| {
        screen.reopen(today);
        screen.pass(1.0);
        screen.shows()
    };
    let mut screen = Screen::new(eve);
    assert!(comes_out(&mut screen, eve));
    assert!(!comes_out(&mut screen, eve));
    assert!(comes_out(&mut screen, new_year));
    assert!(!comes_out(&mut screen, new_year));
    let after = || NaiveDate::from_ymd_opt(2027, 1, 10).unwrap();
    assert!(!comes_out(&mut screen, after));
    // Lo que no ha salido no se apunta.
    assert_eq!(screen.memory().last, "2027-01-01");
}

#[test]
fn it_waits_for_its_moment() {
    // Mientras arranca, con una pregunta o minimizada, espera lo que haga
    // falta: sale después.
    for name in ["arrancando", "con una pregunta", "minimizada"] {
        let mut screen = Screen::new(eve);
        let set = |screen: &mut Screen, on: bool| match name {
            "arrancando" => screen.around.settled = !on,
            "minimizada" => screen.minimized = on,
            _ => screen.around.question = on,
        };
        set(&mut screen, true);
        screen.pass(60.0);
        assert!(!screen.shows(), "{name}");
        assert_eq!(screen.memory(), Memory::default(), "{name}");
        set(&mut screen, false);
        screen.pass(1.0);
        assert!(screen.shows(), "{name}");
    }

    // A las pestañas que están conectando, que pueden preguntar algo, las
    // espera un poco.
    let mut screen = Screen::new(eve);
    screen.around.connecting = true;
    screen.pass(CONNECTING - 0.5);
    assert!(!screen.shows());
    screen.pass(1.0);
    assert!(screen.shows());

    // Un clic la retrasa: puede venir otro detrás.
    let mut screen = Screen::new(eve);
    screen.pass(0.2);
    screen.click(screen.button);
    assert_eq!(screen.clicks, 1);
    screen.pass(CALM_AFTER_CLICK - 0.2);
    assert!(!screen.shows());
    screen.pass(0.5);
    assert!(screen.shows());

    // Y con un menú desplegado, hasta que se cierra.
    let mut screen = Screen::new(eve);
    screen.pass(0.2);
    screen.click(screen.menu);
    screen.pass(5.0);
    assert!(!screen.shows());
    screen.click(pos2(900.0, 700.0));
    screen.pass(CALM_AFTER_CLICK - 0.2);
    assert!(!screen.shows());
    screen.pass(0.5);
    assert!(screen.shows());
}

#[test]
fn there_are_times_when_it_does_not_come_out() {
    /// Ni sale ni se apunta que haya salido, por mucho que se espere.
    fn stays_out(screen: &mut Screen) -> bool {
        screen.pass(20.0);
        assert!(screen.done());
        assert_eq!(screen.next, Duration::MAX);
        !screen.came_out && screen.memory().last.is_empty()
    }

    // En modo presentación.
    let mut screen = Screen::new(eve);
    screen.around.presentation = true;
    assert!(stays_out(&mut screen));

    // Abierta con un destino, o si llega otro antes de que salga.
    let mut screen = Screen::new(eve);
    screen.view.step_aside();
    assert!(stays_out(&mut screen));
    let mut screen = Screen::new(eve);
    screen.pass(0.2);
    screen.view.step_aside();
    assert!(stays_out(&mut screen));

    // Quien ya está escribiendo no quiere que le tapen lo que escribe.
    let mut screen = Screen::new(eve);
    screen.pass(0.2);
    screen.frame(typed(Key::L, "l"));
    assert!(stays_out(&mut screen));
    assert_eq!(screen.text, "l");

    // Si no encuentra el momento en un rato, ya no es «al abrir».
    let mut screen = Screen::new(eve);
    for _ in 0..30 {
        let at = screen.button;
        screen.frame(vec![Event::PointerMoved(at), click(at, true)]);
        screen.frame(vec![click(at, false)]);
        screen.pass(0.5);
    }
    assert!(stays_out(&mut screen));

    // Con «No volver a mostrar».
    let mut screen = Screen::new(eve);
    let memory = Memory {
        never: true,
        ..Default::default()
    };
    memory.save(&screen.view.path).unwrap();
    assert!(stays_out(&mut screen));

    // Si no se puede apuntar que ha salido: saldría cada vez que se abre.
    let mut screen = Screen::new(eve);
    let file = screen.dir.path().join("no-es-una-carpeta");
    std::fs::write(&file, b"").unwrap();
    screen.view.path = file.join("felicitacion.json");
    assert!(stays_out(&mut screen));

    // Fuera de fechas.
    let mut screen = Screen::new(|| NaiveDate::from_ymd_opt(2027, 7, 1).unwrap());
    assert!(stays_out(&mut screen));
}

// --- Cómo se quita -----------------------------------------------------------

#[test]
fn a_key_takes_it_away_and_goes_nowhere_else() {
    let mut screen = Screen::showing(eve);
    screen.frame(typed(Key::A, "a"));
    assert!(!screen.passed.iter().any(|e| matches!(e, Event::Text(_))));
    // Se va con un fundido corto; la tecla sigue apretada y se repite.
    assert!(screen.shows());
    for _ in 0..20 {
        screen.frame_after(0.03, typed(Key::A, "a"));
    }
    assert!(screen.done() && screen.painted == 0);
    screen.frame(vec![key(Key::A, false)]);
    assert_eq!(screen.text, "");
    // La siguiente ya es para lo de detrás, que no ha perdido el foco.
    screen.frame(typed(Key::B, "b"));
    assert_eq!(screen.text, "b");
}

#[test]
fn a_click_takes_it_away_and_presses_nothing() {
    let mut screen = Screen::showing(eve);
    let at = screen.button;
    screen.click(at);
    screen.pass(0.5);
    assert!(screen.done());
    assert_eq!(screen.clicks, 0);
    // Sin mover el ratón, el botón vuelve a estar debajo.
    screen.frame(vec![click(at, true)]);
    screen.frame(vec![click(at, false)]);
    assert_eq!(screen.clicks, 1);
    assert!(!screen.memory().never);
}

#[test]
fn never_again_is_pressed_apart() {
    let mut screen = Screen::showing(eve);
    let link = screen.view.link;
    assert!(link.is_positive());
    screen.click(link.center());
    screen.pass(0.5);
    assert!(screen.done());
    assert!(screen.memory().never);
    // Se dice una vez, y no como un error.
    assert_eq!(screen.notices.len(), 1);
    assert!(!screen.notices[0].1);
    // Ni mañana ni en Año Nuevo.
    screen.reopen(new_year);
    screen.pass(2.0);
    assert!(screen.done());

    // Si no se puede guardar, lo cuenta.
    let mut screen = Screen::showing(eve);
    let at = screen.view.link.center();
    std::fs::remove_file(&screen.view.path).unwrap();
    std::fs::create_dir(&screen.view.path).unwrap();
    screen.frame(vec![click(at, true)]);
    screen.pass(0.5);
    assert_eq!(screen.notices.len(), 1);
    assert!(screen.notices[0].1);
}

#[test]
fn a_question_takes_it_away_at_once() {
    let mut screen = Screen::showing(eve);
    screen.around.question = true;
    screen.frame(vec![]);
    // Sin fundido.
    assert!(screen.done() && screen.painted == 0);
    // Lo que se estaba pulsando iba para la felicitación, no para la
    // pregunta.
    screen.frame(typed(Key::Enter, "\n"));
    assert!(!screen.passed.iter().any(|e| matches!(e, Event::Key { .. })));
    screen.frame(vec![key(Key::Enter, false)]);
    screen.pass(0.7);
    screen.frame(typed(Key::Y, "y"));
    assert_eq!(screen.text, "y");

    // Y un destino que llega de fuera, o el modo presentación.
    let mut screen = Screen::showing(eve);
    screen.view.step_aside();
    screen.frame(vec![]);
    assert!(screen.done() && screen.painted == 0);
    let mut screen = Screen::showing(eve);
    screen.around.presentation = true;
    screen.frame(vec![]);
    assert!(screen.done() && screen.painted == 0);
}

#[test]
fn a_hiccup_does_not_eat_the_scene() {
    let mut screen = Screen::showing(eve);
    let age = |screen: &Screen| match &screen.view.state {
        State::Showing(scene) => scene.t,
        _ => panic!("ya no está"),
    };
    let before = age(&screen);
    screen.frame_after(30.0, vec![]);
    assert!(age(&screen) - before <= 0.251);

    // Si todos los fotogramas van así, el equipo no puede con ella: se va.
    for _ in 0..TOO_SLOW + 1 {
        screen.frame_after(0.6, vec![]);
    }
    screen.pass(0.1);
    assert!(screen.done() && !screen.memory().never);
}

#[test]
fn it_can_be_asked_for_from_the_palette() {
    let mut screen = Screen::new(eve);
    let memory = Memory {
        never: true,
        ..Default::default()
    };
    memory.save(&screen.view.path).unwrap();
    screen.pass(1.0);
    assert!(screen.done());
    // Espera a que se cierre la paleta. En modo presentación también: no
    // enseña nada de nadie.
    screen.view.ask();
    screen.around.question = true;
    screen.around.presentation = true;
    screen.pass(1.0);
    assert!(!screen.shows());
    screen.around.question = false;
    screen.pass(1.5);
    assert!(screen.shows() && screen.painted > 1000);
    // Ya se dijo que no volviera: no lo pregunta otra vez, ni se olvida.
    assert_eq!(screen.view.link, Rect::NOTHING);
    assert!(screen.memory().never);

    // Vista así, hoy ya no sale además sola.
    let mut screen = Screen::new(eve);
    screen.view.ask();
    screen.pass(1.5);
    assert!(screen.shows());
    screen.reopen(eve);
    screen.pass(2.0);
    assert!(screen.done());

    // Que antes llegara un destino de fuera, sin nada que quitar, da igual.
    let mut screen = Screen::new(eve);
    screen.pass(0.2);
    screen.frame(typed(Key::L, "l"));
    assert!(screen.done());
    screen.view.step_aside();
    screen.pass(1.0);
    screen.view.ask();
    screen.pass(1.5);
    assert!(screen.shows());

    // Fuera de fechas no hay nada que pedir.
    let mut screen = Screen::new(|| NaiveDate::from_ymd_opt(2027, 1, 10).unwrap());
    screen.pass(1.0);
    screen.view.ask();
    assert!(screen.view.current().is_none() && screen.view.idle());
}

// --- Lo que se ve ------------------------------------------------------------

const BOTH: [Greeting; 2] = [Greeting::Christmas, Greeting::NewYear];

/// Algo que se hace dentro de un fotograma de una ventana de este tamaño.
fn inside<T>(ctx: &Context, size: (f32, f32), mut paint: impl FnMut(Rect) -> T) -> T {
    let rect = Rect::from_min_size(Pos2::ZERO, size.into());
    let input = RawInput {
        screen_rect: Some(rect),
        ..Default::default()
    };
    let mut result = None;
    let mut output = ctx.run_ui(input, |_| result = Some(paint(rect)));
    output.textures_delta.clear();
    result.unwrap()
}

fn moment(ctx: &Context, rect: Rect, t: f32, font: f32) -> Moment<'_> {
    Moment {
        ctx,
        rect,
        t,
        seed: 24,
        font,
        light: false,
    }
}

const NOBODY: hint::Hand = hint::Hand {
    pointer: None,
    link: true,
};

#[test]
fn the_same_moment_always_looks_the_same() {
    let ctx = Context::default();
    for what in BOTH {
        let mesh = |t: f32, seed: u64| {
            inside(&ctx, (1280.0, 800.0), |rect| {
                let mut m = moment(&ctx, rect, t, 14.0);
                m.seed = seed;
                compose(what, &m, &NOBODY, 1.0).0
            })
        };
        // (La primera pasada llena el atlas de letras, que cambia al crecer.)
        let times = [0.8f32, 2.7, 4.4, 6.3, 8.9, 10.2];
        for t in times {
            mesh(t, 24);
            mesh(t, 25);
        }
        let first: Vec<_> = times.iter().map(|t| mesh(*t, 24)).collect();
        for (t, before) in times.iter().zip(&first).rev() {
            assert!(mesh(*t, 24) == *before, "{what:?} en {t}");
            assert!(mesh(*t, 25) != *before, "{what:?} en {t}: ¿y la semilla?");
        }
    }
}

/// Con esta variable, la prueba de abajo se hace en inglés.
const ENGLISH: &str = "GODREMOTE_PRUEBA_EN_INGLES";

#[test]
fn nothing_sticks_out_or_overlaps_at_any_size() {
    if std::env::var_os(ENGLISH).is_some() {
        crate::i18n::set(crate::i18n::Lang::En);
        assert_eq!(tr("¡Feliz Navidad!"), "Merry Christmas!");
    } else {
        // El idioma es de todo el proceso, y las demás pruebas van a la vez:
        // en inglés se hace en otro.
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "ui::greeting_view::tests::nothing_sticks_out_or_overlaps_at_any_size",
            ])
            .env(ENGLISH, "1")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && text.contains("1 passed"),
            "en inglés: {text}{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let ctx = Context::default();
    for size in [
        (760.0, 480.0),
        (800.0, 1200.0),
        (1280.0, 800.0),
        (3440.0, 1440.0),
        (3840.0, 2160.0),
        (2160.0, 3840.0),
    ] {
        // La letra más pequeña y la más grande que dejan los ajustes.
        for font in [8.0, 32.0] {
            for what in BOTH {
                for step in 1..=18 {
                    let t = step as f32 * 0.6;
                    let case = format!("{what:?} en {t:.1} s, {size:?}, letra {font}");
                    let (written, link) = inside(&ctx, size, |rect| {
                        let m = moment(&ctx, rect, t, font);
                        let mut stage = Stage::new(&ctx);
                        match what {
                            Greeting::Christmas => christmas::paint(&mut stage, &m),
                            Greeting::NewYear => new_year::paint(&mut stage, &m),
                        }
                        let link = hint::paint(&mut stage, &m, &NOBODY);
                        (stage.written, link)
                    });
                    let window = Rect::from_min_size(Pos2::ZERO, size.into());
                    assert!(t < 1.0 || window.contains_rect(link), "{case}: {link}");
                    for (n, area) in written.iter().enumerate() {
                        assert!(window.contains_rect(*area), "{case}: se sale {area}");
                        // (Una letra recién caída asoma un poco del renglón.)
                        let inner = area.shrink2(vec2(0.0, area.height() * 0.15));
                        for other in &written[..n] {
                            let other = other.shrink2(vec2(0.0, other.height() * 0.15));
                            let both = inner.intersect(other);
                            assert!(
                                both.width() < 1.0 || both.height() < 1.0,
                                "{case}: se pisan {area} y {other}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn it_is_cheap_to_build() {
    // Lo que cuesta un fotograma va con los vértices. En una pantalla enorme
    // no hay más cosas: son más grandes.
    let ctx = Context::default();
    for what in BOTH {
        for size in [(1280.0, 800.0), (3840.0, 2160.0), (2160.0, 3840.0)] {
            for step in 1..=10 {
                let vertices = inside(&ctx, size, |rect| {
                    let m = moment(&ctx, rect, step as f32, 14.0);
                    compose(what, &m, &NOBODY, 1.0).0.vertices.len()
                });
                assert!(vertices < 60_000, "{what:?}, {size:?}: {vertices}");
            }
        }
    }
}

#[test]
fn the_link_answers_to_the_pointer() {
    let ctx = Context::default();
    let paint = |hand: &hint::Hand| {
        inside(&ctx, (1280.0, 800.0), |rect| {
            let mut stage = Stage::new(&ctx);
            let link = hint::paint(&mut stage, &moment(&ctx, rect, 3.0, 14.0), hand);
            (stage.finish(&ctx, 1.0), link)
        })
    };
    paint(&NOBODY);
    let (quiet, link) = paint(&NOBODY);
    assert!(link.width() > 80.0 && link.height() > 14.0);
    let on = |pointer| hint::Hand {
        pointer: Some(pointer),
        link: true,
    };
    assert!(paint(&on(link.center())).0 != quiet);
    assert!(paint(&on(pos2(10.0, 10.0))).0 == quiet);
    let without = hint::Hand {
        pointer: None,
        link: false,
    };
    assert_eq!(paint(&without).1, Rect::NOTHING);
}
