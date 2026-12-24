//! Pruebas de las reglas de resaltado en los ajustes, pintándolas de verdad
//! con egui: se leen los textos que quedan en pantalla y se pulsa en ellos.

use super::*;
use crate::mask::{plain_mode, presenting};

/// El apartado, a lo ancho que tiene en los ajustes.
struct Harness {
    ctx: egui::Context,
    part: HighlightPart,
    highlight: Highlight,
    /// Textos pintados en el último fotograma, dónde y de qué colores.
    texts: Vec<(String, Rect, Vec<Color32>)>,
    width: f32,
    /// Lo que se ha salido por la derecha.
    overflow: f32,
    time: f64,
}

impl Harness {
    fn new(rules: Vec<Rule>) -> Self {
        let mut h = Self {
            ctx: egui::Context::default(),
            part: HighlightPart::default(),
            highlight: Highlight {
                rules,
                ..Default::default()
            },
            texts: vec![],
            width: 640.0,
            overflow: 0.0,
            time: 0.0,
        };
        h.settle();
        h
    }

    fn frame_with(&mut self, events: Vec<egui::Event>) {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(self.width, 1400.0),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (part, highlight) = (&mut self.part, &mut self.highlight);
        let mut overflow = 0.0;
        let mut output = self.ctx.run_ui(input, |ui| {
            part.ui(ui, highlight);
            overflow = ui.min_rect().right() - ui.max_rect().right();
        });
        self.overflow = overflow;
        output.textures_delta.clear();
        fn collect(shape: &egui::Shape, out: &mut Vec<(String, Rect, Vec<Color32>)>) {
            match shape {
                egui::Shape::Text(text) => {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    let sections = &text.galley.job.sections;
                    let colors = sections.iter().map(|s| s.format.color).collect();
                    out.push((text.galley.text().to_string(), rect, colors));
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

    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame_with(vec![]);
        }
    }

    fn sees(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _, _)| t.contains(text))
    }

    fn count(&self, text: &str) -> usize {
        self.texts.iter().filter(|(t, _, _)| t == text).count()
    }

    /// Dónde está pintado un texto, entero (el `n`-ésimo de arriba abajo).
    fn rect_of(&self, text: &str, n: usize) -> Rect {
        let mut found: Vec<Rect> = self
            .texts
            .iter()
            .filter(|(t, _, _)| t == text)
            .map(|(_, rect, _)| *rect)
            .collect();
        found.sort_by(|a, b| a.top().total_cmp(&b.top()));
        match found.get(n) {
            Some(rect) => *rect,
            None => panic!(
                "no se ve {text:?} (n.º {n}) entre {:?}",
                self.texts.iter().map(|t| &t.0).collect::<Vec<_>>()
            ),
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

    fn click_at(&mut self, pos: egui::Pos2) {
        self.time += 1.0;
        self.frame_with(vec![egui::Event::PointerMoved(pos)]);
        self.frame_with(vec![Self::button(pos, true)]);
        self.frame_with(vec![Self::button(pos, false)]);
        self.settle();
    }

    fn click_nth(&mut self, text: &str, n: usize) {
        self.click_at(self.rect_of(text, n).center());
    }

    fn click(&mut self, text: &str) {
        self.click_nth(text, 0);
    }

    /// Fuera de todo.
    fn click_outside(&mut self) {
        self.click_at(pos2(self.width - 10.0, 1300.0));
    }

    /// Deja el ratón quieto encima de un texto.
    fn hover(&mut self, text: &str) {
        let pos = self.rect_of(text, 0).center();
        // (Recién pulsado algo no sale ningún texto flotante hasta mover el
        // ratón.)
        for pos in [pos + vec2(0.0, 300.0), pos] {
            self.time += 1.0;
            self.frame_with(vec![egui::Event::PointerMoved(pos)]);
        }
        self.time += 1.0;
        self.settle();
    }

    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        for pressed in [true, false] {
            self.frame_with(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        self.settle();
    }

    fn type_text(&mut self, text: &str) {
        self.frame_with(vec![egui::Event::Text(text.to_string())]);
        self.settle();
    }

    fn select_all(&mut self) {
        self.key(egui::Key::A, egui::Modifiers::COMMAND);
    }

    /// Dónde está una muestra del panel abierto: fila (0, las del tema; 1,
    /// las fijas) y número.
    fn swatch(&self, row: usize, n: usize) -> egui::Pos2 {
        let titles = [
            "Del tema: cambian con él",
            "Fijos: iguales en todos los temas",
        ];
        let title = self.rect_of(titles[row], 0);
        pos2(
            title.left() + n as f32 * (SWATCH + SWATCH_GAP) + SWATCH / 2.0,
            title.bottom() + SWATCH / 2.0 + 4.0,
        )
    }

    fn words(&self) -> Vec<&str> {
        let rules = &self.highlight.rules;
        rules.iter().map(|r| r.words.as_str()).collect()
    }

    fn colors(&self) -> Vec<HlColor> {
        self.highlight.rules.iter().map(|r| r.color).collect()
    }
}

fn rules(list: &[(&str, HlColor)]) -> Vec<Rule> {
    list.iter().map(|(w, c)| Rule::new(w, *c)).collect()
}

const ORANGE: HlColor = HlColor::FIXED[0].0;
const NONE: egui::Modifiers = egui::Modifiers::NONE;

/// «Añadir regla» ofrece las cuatro clases; cada una nace con un color que
/// ninguna otra usa y, si hay algo que escribir, con el teclado en su campo.
#[test]
fn each_kind_of_rule_can_be_added() {
    let mut h = Harness::new(Highlight::default_rules());
    for kind in [
        "Palabras",
        "Direcciones IP",
        "Direcciones MAC",
        "Expresión regular",
    ] {
        h.click("➕ Añadir regla");
        // (La del menú, que está debajo de las filas.)
        h.click_nth(kind, h.count(kind) - 1);
        match kind {
            "Palabras" => h.type_text("kernel, oom"),
            "Expresión regular" => h.type_text(r"\d+%"),
            _ => {}
        }
    }
    assert_eq!(
        h.words()[3..],
        ["kernel, oom", "{{ip}}", "{{mac}}", r"{{regex}}\d+%"]
    );
    let colors = h.colors();
    for (index, color) in colors.iter().enumerate() {
        assert!(!colors[..index].contains(color), "{colors:?}");
    }
    assert_eq!(colors[6], ORANGE);
    // Cada fila enseña el nombre de su color y qué busca.
    for text in [
        "Rojo",
        "Cian",
        "Magenta",
        "Azul",
        "Naranja",
        "IPv4 e IPv6",
        "Direcciones MAC",
    ] {
        assert!(h.sees(text), "{text}");
    }
    assert!(!h.sees("{{"), "el marcador no se enseña");
    // Solo IPv6.
    h.click("IPv4 e IPv6");
    h.click("Solo IPv6");
    assert_eq!(h.words()[4], "{{ipv6}}");
}

/// Hasta 32: después el menú se apaga y dice por qué.
#[test]
fn there_is_a_limit_of_rules() {
    let mut h = Harness::new(vec![Rule::new("{{mac}}", HlColor::Red); MAX_RULES - 1]);
    h.click("➕ Añadir regla");
    h.click_nth("Direcciones MAC", MAX_RULES - 1);
    assert_eq!(h.highlight.rules.len(), MAX_RULES);
    h.click("➕ Añadir regla");
    assert!(!h.sees("Palabras"));
    h.hover("➕ Añadir regla");
    assert!(h.sees("Caben 32 reglas como mucho"));
}

/// Un clic en una muestra elige y cierra; solo cambia esa regla.
#[test]
fn a_swatch_chooses_and_closes() {
    let mut h = Harness::new(rules(&[
        ("a", HlColor::Red),
        ("b", HlColor::Cyan),
        ("c", HlColor::Cyan),
        ("d", HlColor::Cyan),
    ]));
    h.click_nth("Cian", 1);
    assert!(h.sees("Del tema: cambian con él"));
    h.click_at(h.swatch(1, 0));
    assert!(!h.sees("Del tema: cambian con él"), "se cierra al elegir");
    let first = [HlColor::Red, HlColor::Cyan, ORANGE];
    assert_eq!(h.colors(), [first[0], first[1], first[2], HlColor::Cyan]);
    // Las catorce, una a una: cada cual está en su sitio.
    for (row, list) in [&HlColor::THEMED[..], &HlColor::FIXED[..]]
        .into_iter()
        .enumerate()
    {
        for (n, (color, name)) in list.iter().enumerate() {
            let shown = h.highlight.rules[3].color.label();
            h.click_nth(&shown, h.count(&shown) - 1);
            h.click_at(h.swatch(row, n));
            assert_eq!(h.highlight.rules[3].color, *color, "{name}");
            assert!(h.sees(name));
        }
    }
    assert_eq!(h.colors()[..3], first);
}

/// Con el selector y con el código sale cualquier color. El panel sigue
/// abierto hasta pulsar fuera, y arrastrando no se elige hasta soltar.
#[test]
fn any_color_can_be_chosen() {
    let mut h = Harness::new(rules(&[("a", HlColor::Red), ("b", HlColor::Cyan)]));
    let palette = crate::theme::terminal_palette();
    let [r, g, b, _] = HlColor::Cyan.resolve(&palette).to_array();
    let code = Rgb([r, g, b]).to_hex();
    h.click("Cian");
    // Pasar por el campo del código sin tocarlo no cambia el color.
    h.click(&code);
    h.click_outside();
    assert!(!h.sees("Código"), "se cierra al pulsar fuera");
    assert_eq!(h.colors(), [HlColor::Red, HlColor::Cyan]);

    h.click("Cian");
    let title = h.rect_of("O el que quieras", 0);
    let square = Rect::from_min_size(
        title.left_bottom() + vec2(0.0, 4.0),
        vec2(PANEL_WIDTH, 120.0),
    );
    let (from, to) = (square.center(), square.center() + vec2(40.0, -30.0));
    h.frame_with(vec![egui::Event::PointerMoved(from)]);
    h.frame_with(vec![Harness::button(from, true)]);
    h.frame_with(vec![egui::Event::PointerMoved(to)]);
    h.frame_with(vec![]);
    assert_eq!(h.colors()[1], HlColor::Cyan, "aún se está arrastrando");
    let dragged = h.part.picker.as_ref().unwrap().rgb;
    assert_eq!(h.count(&dragged.to_hex()), 2, "en la fila y en el código");
    h.frame_with(vec![Harness::button(to, false)]);
    h.settle();
    assert_eq!(h.colors(), [HlColor::Red, HlColor::Custom(dragged)]);
    assert!(h.sees("Código"), "sigue abierto");

    // La barra de los tonos.
    h.click_at(pos2(square.left() + 5.0, square.bottom() + 12.0));
    let turned = h.highlight.rules[1].color;
    assert_ne!(turned, HlColor::Custom(dragged));

    // El código a medias no vale; entero, al momento.
    h.click_nth(&turned.label(), 1);
    h.select_all();
    h.type_text("#3fa7d");
    assert_eq!(h.highlight.rules[1].color, turned);
    h.type_text("6");
    let chosen = HlColor::Custom(Rgb::hex(0x3fa7d6));
    assert_eq!(h.colors(), [HlColor::Red, chosen]);
    assert_eq!(h.count("#3fa7d6"), 2);
    // La forma corta, al dejar el campo.
    h.select_all();
    h.type_text("3ad");
    assert_eq!(h.highlight.rules[1].color, chosen);
    h.key(egui::Key::Enter, NONE);
    let short = HlColor::Custom(Rgb::hex(0x33aadd));
    assert_eq!(h.highlight.rules[1].color, short);
    // Lo que no es un color se deshace.
    h.click_nth("#33aadd", 1);
    h.select_all();
    h.type_text("cian");
    h.key(egui::Key::Enter, NONE);
    assert_eq!(h.highlight.rules[1].color, short);
    assert_eq!(h.count("#33aadd"), 2);
}

/// El código que enseña el panel es el del color de la regla, sin perder
/// nada por el camino.
#[test]
fn the_code_is_exact() {
    for value in [0x3fa7d6, 0x010203, 0xfefdfc, 0x808080, 0xe66900, 0x000000] {
        let rgb = Rgb::hex(value);
        let picker = Picker::new(0, rgb.color32());
        assert_eq!((picker.rgb, picker.code), (rgb, rgb.to_hex()));
    }
}

/// Un color que no se ve sobre el fondo del terminal se respeta, y se avisa.
#[test]
fn a_color_that_can_hardly_be_seen_is_kept_with_a_warning() {
    let palette = crate::theme::terminal_palette();
    let [r, g, b, _] = palette.background.to_array();
    let same = HlColor::Custom(Rgb([r, g, b]));
    let h = Harness::new(rules(&[("a", HlColor::Red), ("b", same)]));
    assert_eq!(h.count("⚠"), 1);
    assert_eq!(h.colors()[1], same);
    // Con los que se ofrecen no sale en ningún tema de la casa.
    for theme in crate::theme::Theme::builtins() {
        let palette = theme.terminal_palette();
        for (color, name) in HlColor::THEMED.iter().chain(&HlColor::FIXED) {
            let color = color.resolve(&palette);
            let contrast = crate::ui::chrome::contrast(color, palette.background);
            assert!(contrast >= FAINT, "{name} en {}: {contrast}", theme.name);
        }
    }
}

/// Una expresión mal escrita se guarda y dice por qué no pinta.
#[test]
fn a_wrong_expression_is_kept_and_explained() {
    let mut h = Harness::new(rules(&[
        (r"{{regex}}\d+", HlColor::Cyan),
        ("error", HlColor::Red),
    ]));
    let reason = "Falta cerrar un paréntesis.";
    assert!(!h.sees(reason));
    h.click(r"\d+");
    h.key(egui::Key::End, NONE);
    h.type_text("(a");
    assert_eq!(h.words(), [r"{{regex}}\d+(a", "error"]);
    assert!(h.sees(reason));
    // El teclado sigue en el campo.
    h.type_text(")");
    assert_eq!(h.words(), [r"{{regex}}\d+(a)", "error"]);
    assert!(!h.sees(reason));
    // El detalle, al acercarse.
    h.key(egui::Key::Backspace, NONE);
    h.hover(reason);
    assert!(h.sees("unclosed group"));
}

/// Todo cabe en la ventana más estrecha: ni los motivos, ni las filas con
/// aviso, ni el panel de color la ensanchan.
#[test]
fn everything_fits_in_the_narrowest_window() {
    let mut list = vec![];
    for source in [
        "(?=a)",
        "[z-a]",
        "a{3,1}",
        "*",
        r"\p{L}",
        r"(a)\1",
        r"\w{1,900}",
        r"\y",
        "a{",
        "bien",
    ] {
        let mut rule = Rule::new("", HlColor::Custom(Rgb::hex(0x121418)));
        rule.set_kind(Kind::Expression(source));
        list.push(rule);
    }
    list.extend(rules(&[
        ("{{ip}}", HlColor::Yellow),
        ("{{mac}}", HlColor::FIXED[5].0),
        ("error, aviso", HlColor::FIXED[2].0),
    ]));
    let mut h = Harness::new(list);
    h.width = 510.0;
    h.settle();
    assert_eq!(h.count("⚠"), 10);
    for rule in &h.highlight.rules[..9] {
        let Kind::Expression(source) = rule.kind() else {
            unreachable!()
        };
        let expression = Expression::get(source);
        assert!(h.sees(expression.problem().expect(source).reason()));
    }
    assert!(h.overflow <= 0.0, "se sale {} puntos", h.overflow);
    h.click("Azul vivo");
    assert!(h.sees("Código"));
    assert!(h.overflow <= 0.0, "se sale {} puntos", h.overflow);
}

/// Una expresión apagada lo dice, y se puede volver a probar.
#[test]
fn a_slow_expression_says_so_and_can_be_tried_again() {
    let _one = highlight::one_at_a_time();
    let source = "[bv]+ lenta en los ajustes";
    let mut rule = Rule::new("", HlColor::Cyan);
    rule.set_kind(Kind::Expression(source));
    let mut h = Harness::new(vec![rule]);
    let expression = Expression::get(source);
    assert!(!h.sees("Volver a probar"));
    expression.turn_off();
    h.settle();
    assert!(h.sees("Apagada: tardaba demasiado y frenaba la pantalla."));
    h.click("Volver a probar");
    assert!(!expression.is_off());
    assert!(!h.sees("Volver a probar"));
}

/// Las plantillas entran donde está el cursor, y el teclado se queda ahí.
#[test]
fn templates_are_inserted_at_the_cursor() {
    let mut h = Harness::new(rules(&[("{{regex}}ip= fin", HlColor::Cyan)]));
    h.click("ip= fin");
    h.key(egui::Key::Home, NONE);
    for _ in 0..3 {
        h.key(egui::Key::ArrowRight, NONE);
    }
    h.click("Plantillas");
    h.click("Fecha y hora");
    let pattern = TEMPLATES[3].1;
    assert_eq!(h.words(), [format!("{{{{regex}}}}ip={pattern} fin")]);
    h.type_text("?");
    assert_eq!(h.words(), [format!("{{{{regex}}}}ip={pattern}? fin")]);
    // Con todo seleccionado, en su lugar.
    h.select_all();
    h.click("Plantillas");
    h.click("Dirección IPv4");
    assert_eq!(h.words(), [format!("{{{{regex}}}}{}", TEMPLATES[0].1)]);
    // En una recién añadida, sin haber entrado en su campo.
    let mut h = Harness::new(rules(&[("{{regex}}", HlColor::Cyan)]));
    h.click("Plantillas");
    h.click("Dirección MAC");
    assert_eq!(h.words(), [format!("{{{{regex}}}}{}", TEMPLATES[1].1)]);
}

/// Las plantillas pintan lo que dice su nombre.
#[test]
fn templates_find_what_they_say() {
    let examples = [
        ("de 192.168.1.20 a", "192.168.1.20"),
        ("ether 00:1A:2b:3c:4d:5e brd", "00:1A:2b:3c:4d:5e"),
        (
            "id 0f8fad5b-d9cb-469f-a165-70867728950e.",
            "0f8fad5b-d9cb-469f-a165-70867728950e",
        ),
        ("el 2026-01-31T10:21:07.123Z", "2026-01-31T10:21:07"),
    ];
    for ((name, pattern), (line, expected)) in TEMPLATES.into_iter().zip(examples) {
        let mut rule = Rule::new("", HlColor::Cyan);
        rule.set_kind(Kind::Expression(pattern));
        let rules = Compiled::new(&Highlight {
            rules: vec![rule],
            ..Default::default()
        });
        let chars: Vec<char> = line.chars().collect();
        let spans = rules.spans(&chars, &[], &mut Clock::default());
        let found: Vec<String> = spans
            .into_iter()
            .map(|(range, _)| chars[range].iter().collect())
            .collect();
        assert_eq!(found, [expected], "{name}");
    }
}

/// Subir, bajar y quitar mueven la regla entera.
#[test]
fn rules_can_be_moved_and_removed() {
    let mut h = Harness::new(rules(&[
        ("uno", HlColor::Red),
        ("{{ip}}", HlColor::Cyan),
        ("tres", ORANGE),
    ]));
    h.click_nth("⬆", 2);
    assert_eq!(h.words(), ["uno", "tres", "{{ip}}"]);
    assert_eq!(h.colors(), [HlColor::Red, ORANGE, HlColor::Cyan]);
    h.click_nth("⬇", 0);
    assert_eq!(h.words(), ["tres", "uno", "{{ip}}"]);
    // La primera no sube ni la última baja.
    h.click_nth("⬆", 0);
    h.click_nth("⬇", 2);
    assert_eq!(h.words(), ["tres", "uno", "{{ip}}"]);
    h.click_nth("🗑", 1);
    assert_eq!(h.words(), ["tres", "{{ip}}"]);
    // Ctrl+Z en un campo no trae lo que hubo en otra regla.
    h.click("tres");
    h.key(egui::Key::End, NONE);
    h.type_text(" mil");
    assert_eq!(h.words()[0], "tres mil");
    h.highlight.rules.push(Rule::new("cuatro", HlColor::Blue));
    h.settle();
    h.click_nth("🗑", 0);
    h.click_nth("⬆", 1);
    h.click("cuatro");
    h.key(egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(h.words(), ["cuatro", "{{ip}}"]);
}

/// Volver a las reglas de fábrica se pregunta antes.
#[test]
fn resetting_asks_first() {
    let title = "Volver a las reglas de fábrica";
    let mine = rules(&[("mío", ORANGE)]);
    let mut h = Harness::new(mine.clone());
    h.click("Restablecer");
    assert!(h.sees(title));
    h.click("Cancelar");
    assert!(!h.sees(title));
    h.click("Restablecer");
    h.key(egui::Key::Escape, NONE);
    assert!(!h.sees(title));
    assert_eq!(h.highlight.rules, mine);
    h.click("Restablecer");
    // (El botón de la pregunta, que está debajo del de la lista.)
    h.click_nth("Restablecer", 1);
    assert_eq!(h.highlight.rules, Highlight::default_rules());
    // Con las de fábrica no hay nada que preguntar.
    h.click("Restablecer");
    assert!(!h.sees(title));
}

/// La línea de prueba sale pintada con las reglas que se están viendo.
#[test]
fn the_sample_line_is_painted_with_the_rules() {
    plain_mode(|| {
        let palette = crate::theme::terminal_palette();
        let mut h = Harness::new(Highlight::default_rules());
        // De cada tramo, su color.
        let colors = |h: &Harness, line: &str| -> Vec<Color32> {
            let (_, _, colors) = h.texts.iter().find(|t| t.0 == line).expect("la línea");
            colors.clone()
        };
        let cyan = HlColor::Cyan.resolve(&palette);
        let red = HlColor::Red.resolve(&palette);
        let sample = colors(&h, SAMPLE);
        for color in [HlColor::Red, HlColor::Green] {
            assert!(sample.contains(&color.resolve(&palette)), "{color:?}");
        }
        assert!(!sample.contains(&cyan));
        // Al añadir una regla se ve enseguida lo que pinta.
        h.highlight.rules.push(Rule::new("{{ip}}", HlColor::Cyan));
        h.settle();
        assert!(colors(&h, SAMPLE).contains(&cyan));
        // Se puede escribir en ella.
        h.click(SAMPLE);
        h.select_all();
        let line = "ñ error y http://error.example/error";
        h.type_text(line);
        let plain = palette.foreground;
        assert_eq!(colors(&h, line), [plain, red, plain]);
        // Con las reglas apagadas no se pinta nada.
        h.highlight.enabled = false;
        h.settle();
        assert_eq!(colors(&h, line).len(), 1);
    });
}

/// Con el modo presentación las direcciones no se pintan, y se dice.
#[test]
fn presentation_mode_is_explained() {
    let note = "Con el modo presentación puesto, las direcciones IP y MAC no se pintan.";
    presenting(|| {
        let mut h = Harness::new(Highlight::default_rules());
        assert!(!h.sees(note), "sin reglas de direcciones no viene a cuento");
        h.highlight.rules.push(Rule::new("{{mac}}", HlColor::Cyan));
        h.settle();
        assert!(h.sees(note));
    });
    plain_mode(|| {
        assert!(!Harness::new(rules(&[("{{mac}}", HlColor::Cyan)])).sees(note));
    });
}
