//! Pruebas de las reglas: las clases que hay y cómo se guardan, qué pinta
//! cada una cuando chocan, los colores de las nuevas y el tiempo que gastan
//! las expresiones.

use std::time::{Duration, Instant};

use super::*;
use crate::mask::{plain_mode, presenting};
use crate::theme::{Settings, Theme};

fn compiled(rules: &[(&str, HlColor)]) -> Compiled {
    Compiled::new(&Highlight {
        enabled: true,
        links: true,
        rules: rules
            .iter()
            .map(|(words, color)| Rule::new(words, *color))
            .collect(),
    })
}

/// Lo que se pinta en `text`, con los enlaces reconocidos y sin prisa.
fn painted(rules: &Compiled, text: &str) -> Vec<(String, HlColor)> {
    let line: Vec<char> = text.chars().collect();
    let mut clock = Clock::new(Duration::from_secs(60));
    let spans = rules.spans(&line, &find_links(&line), &mut clock);
    assert!(!clock.is_cut());
    spans
        .into_iter()
        .map(|(range, color)| (line[range].iter().collect(), color))
        .collect()
}

fn seen(texts: &[(&str, HlColor)]) -> Vec<(String, HlColor)> {
    texts.iter().map(|(t, c)| (t.to_string(), *c)).collect()
}

#[test]
fn the_kind_of_a_rule_goes_inside_its_words() {
    for (words, kind) in [
        ("{{ip}}", Kind::Ips(Ips::Both)),
        ("{{ipv4}}", Kind::Ips(Ips::V4)),
        ("{{ipv6}}", Kind::Ips(Ips::V6)),
        ("{{mac}}", Kind::Macs),
        (r"{{regex}}\d+, \w", Kind::Expression(r"\d+, \w")),
        ("{{regex}}", Kind::Expression("")),
        ("error, aviso", Kind::Words("error, aviso")),
        ("", Kind::Words("")),
        // Un marcador que no existe es un texto como otro cualquiera.
        ("{{ipx}}", Kind::Words("{{ipx}}")),
        ("{{ip}}, error", Kind::Words("{{ip}}, error")),
    ] {
        let mut rule = Rule::new("otra cosa", HlColor::Red);
        assert_eq!(Rule::new(words, HlColor::Red).kind(), kind, "{words}");
        rule.set_kind(kind);
        assert_eq!(rule.words, words);
    }
    // Un fichero retocado a mano, con espacios.
    let rule = Rule::new("  {{ip}} ", HlColor::Red);
    assert_eq!(rule.kind(), Kind::Ips(Ips::Both));
    let rule = Rule::new(" {{regex}} a ", HlColor::Red);
    assert_eq!(rule.kind(), Kind::Expression(" a "));
}

#[test]
fn addresses_and_expressions_are_painted_with_the_words() {
    let rules = compiled(&[
        ("failed", HlColor::Red),
        ("{{ip}}", HlColor::Cyan),
        ("{{mac}}", HlColor::Magenta),
        (r"{{regex}}port \d+", HlColor::Blue),
    ]);
    plain_mode(|| {
        assert_eq!(
            painted(
                &rules,
                "Failed from 10.0.0.7 port 22 (00:1a:2b:3c:4d:5e, fe80::1/64)"
            ),
            seen(&[
                ("Failed", HlColor::Red),
                ("10.0.0.7", HlColor::Cyan),
                ("port 22", HlColor::Blue),
                ("00:1a:2b:3c:4d:5e", HlColor::Magenta),
                ("fe80::1/64", HlColor::Cyan),
            ])
        );
        // Dentro de una dirección web no se pinta nada.
        assert!(painted(&rules, "http://10.0.0.7/failed/00:1a:2b:3c:4d:5e").is_empty());
        // Solo una de las dos clases de IP.
        let v6 = compiled(&[("{{ipv6}}", HlColor::Cyan)]);
        assert_eq!(
            painted(&v6, "10.0.0.7 ::1"),
            seen(&[("::1", HlColor::Cyan)])
        );
        let v4 = compiled(&[("{{ipv4}}", HlColor::Cyan)]);
        assert_eq!(
            painted(&v4, "10.0.0.7 ::1"),
            seen(&[("10.0.0.7", HlColor::Cyan)])
        );
    });
}

#[test]
fn the_first_rule_wins() {
    let line = "error en 10.0.0.7: https://a.example/error y error";
    // Una expresión de línea entera pinta lo que le dejan las de antes, y
    // se salta solo la dirección web.
    let last = compiled(&[
        ("error", HlColor::Red),
        ("{{ip}}", HlColor::Cyan),
        ("{{regex}}^error.*$", HlColor::Yellow),
    ]);
    plain_mode(|| {
        assert_eq!(
            painted(&last, line),
            seen(&[
                ("error", HlColor::Red),
                (" en ", HlColor::Yellow),
                ("10.0.0.7", HlColor::Cyan),
                (": ", HlColor::Yellow),
                (" y ", HlColor::Yellow),
                ("error", HlColor::Red),
            ])
        );
        // Delante, se lo lleva todo.
        let first = compiled(&[
            ("{{regex}}^error.*$", HlColor::Yellow),
            ("error", HlColor::Red),
            ("{{ip}}", HlColor::Cyan),
        ]);
        assert_eq!(
            painted(&first, line),
            seen(&[
                ("error en 10.0.0.7: ", HlColor::Yellow),
                (" y error", HlColor::Yellow),
            ])
        );
        // Una dirección no se pinta a trozos.
        let part = compiled(&[("192", HlColor::Red), ("{{ip}}", HlColor::Cyan)]);
        assert_eq!(
            painted(&part, "192.168.1.1"),
            seen(&[("192", HlColor::Red)])
        );
    });
}

#[test]
fn a_wrong_expression_does_not_stop_the_others() {
    let long = format!("{{{{regex}}}}{}", "a".repeat(expr::MAX_CHARS + 1));
    let rules = compiled(&[
        ("{{regex}}(sin cerrar", HlColor::Red),
        ("{{regex}}", HlColor::Red),
        (r"{{regex}}\w{1,500}", HlColor::Red),
        (&long, HlColor::Red),
        ("{{regex}}bien", HlColor::Green),
        ("también", HlColor::Blue),
    ]);
    assert_eq!(
        painted(&rules, "sin cerrar aaaa: bien y también"),
        seen(&[("bien", HlColor::Green), ("también", HlColor::Blue)])
    );
    // Se guarda igual, y al leerla no se convierte en otra más corta que sí
    // se pueda usar.
    let mut settings = Highlight {
        rules: vec![Rule::new(&long, HlColor::Red)],
        ..Default::default()
    };
    settings.sanitize();
    assert_eq!(settings.rules[0].words, long);
    settings.rules[0].words.push_str(&"a".repeat(5000));
    settings.sanitize();
    let Kind::Expression(cut) = settings.rules[0].kind() else {
        panic!("{:?}", settings.rules[0]);
    };
    assert!(Expression::get(cut).problem().is_some());
}

/// Con el modo presentación, las direcciones no se señalan; al quitarlo,
/// vuelven, y lo que se había calculado deja de valer.
#[test]
fn presentation_mode_does_not_point_at_the_addresses() {
    let rules = compiled(&[
        ("host", HlColor::Red),
        ("{{ip}}", HlColor::Cyan),
        ("{{mac}}", HlColor::Magenta),
    ]);
    let line = "host 10.0.0.7 00:1a:2b:3c:4d:5e";
    let on = presenting(|| {
        assert_eq!(painted(&rules, line), seen(&[("host", HlColor::Red)]));
        rules.stamp()
    });
    plain_mode(|| {
        assert_eq!(painted(&rules, line).len(), 3);
        assert_ne!(rules.stamp(), on);
    });
}

/// Cada regla nueva, con un color que no pinte ya otra.
#[test]
fn new_rules_get_a_color_nobody_uses() {
    let palette = Theme::base().terminal_palette();
    let mut rules = Highlight::default_rules();
    for _ in 0..11 {
        let color = HlColor::for_new_rule(&rules, &palette);
        assert!(rules.iter().all(|r| r.color != color), "{color:?}");
        rules.push(Rule::new("", color));
    }
    let colors: Vec<HlColor> = rules.iter().map(|r| r.color).collect();
    assert_eq!(
        colors[3..6],
        [HlColor::Cyan, HlColor::Magenta, HlColor::Blue]
    );
    assert_eq!(colors[6..], HlColor::FIXED.map(|(color, _)| color));
    // Están todos: el que menos se repite.
    assert_eq!(HlColor::for_new_rule(&rules, &palette), HlColor::Cyan);
    rules.push(Rule::new("", HlColor::Cyan));
    assert_eq!(HlColor::for_new_rule(&rules, &palette), HlColor::Magenta);
    // Al quitar una regla, su color queda libre para la siguiente.
    rules.remove(8);
    assert_eq!(HlColor::for_new_rule(&rules, &palette), colors[8]);
    assert_eq!(HlColor::for_new_rule(&[], &palette), HlColor::Cyan);
}

/// En algún tema, dos de sus colores son el mismo, y el azul es el del
/// texto corriente: esos no valen para una regla nueva.
#[test]
fn new_rules_never_look_like_another_in_any_theme() {
    for theme in Theme::builtins() {
        let palette = theme.terminal_palette();
        let mut rules = Highlight::default_rules();
        for _ in 0..8 {
            let color = HlColor::for_new_rule(&rules, &palette);
            let painted = color.resolve(&palette);
            assert_ne!(painted, palette.foreground, "{}: {color:?}", theme.name);
            assert!(
                rules.iter().all(|r| r.color.resolve(&palette) != painted),
                "{}: {color:?}",
                theme.name
            );
            rules.push(Rule::new("", color));
        }
    }
}

/// Los colores fijos se leen sobre cualquier tema de la casa y no se
/// confunden entre sí ni con los del tema.
#[test]
fn the_fixed_colors_can_be_read_and_told_apart() {
    let apart = |a: Color32, b: Color32| {
        let square = |x: u8, y: u8| (i32::from(x) - i32::from(y)).pow(2);
        f64::from(square(a.r(), b.r()) + square(a.g(), b.g()) + square(a.b(), b.b())).sqrt()
    };
    for theme in Theme::builtins() {
        let palette = theme.terminal_palette();
        let themed = HlColor::THEMED.map(|(color, _)| color.resolve(&palette));
        for (index, (color, name)) in HlColor::FIXED.iter().enumerate() {
            let color = color.resolve(&palette);
            let contrast = crate::ui::chrome::contrast(color, palette.background);
            assert!(contrast >= 3.0, "{name} en {}: {contrast:.2}", theme.name);
            for other in themed.iter().chain(
                HlColor::FIXED[..index]
                    .iter()
                    .map(|(c, _)| c.resolve(&palette))
                    .collect::<Vec<_>>()
                    .iter(),
            ) {
                assert!(
                    apart(color, *other) > 45.0,
                    "{name} en {}: {other:?}",
                    theme.name
                );
            }
        }
    }
    // Se guardan por su código.
    for (color, name) in HlColor::FIXED {
        assert!(matches!(color, HlColor::Custom(_)));
        assert!(color.to_storage().starts_with('#'), "{name}");
        assert_eq!(color.label(), crate::i18n::tr(name));
        assert_eq!(HlColor::parse(&color.to_storage()), Some(color));
    }
    assert_eq!(HlColor::Custom(Rgb::hex(0x3fa7d6)).label(), "#3fa7d6");
}

/// Un color propio en la primera regla, en la cuarta y en la novena: cada
/// uno se queda donde se puso al guardar y volver a leer.
#[test]
fn free_colors_survive_saving() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut settings = Settings::default();
    let palette = Theme::base().terminal_palette();
    while settings.highlight.rules.len() < 9 {
        let color = HlColor::for_new_rule(&settings.highlight.rules, &palette);
        settings.highlight.rules.push(Rule::new("{{mac}}", color));
    }
    for (index, value) in [(0, 0x0015ff), (3, 0x3fa7d6), (8, 0xabcdef)] {
        settings.highlight.rules[index].color = HlColor::Custom(Rgb::hex(value));
    }
    settings.save(&path).unwrap();
    let loaded = Settings::load(&path);
    assert_eq!(loaded, settings);
    let labels: Vec<String> = loaded
        .highlight
        .rules
        .iter()
        .map(|r| r.color.label())
        .collect();
    assert_eq!(
        [&labels[0], &labels[3], &labels[8]],
        ["#0015ff", "#3fa7d6", "#abcdef"]
    );
}

/// Lo que sabía leer y escribir la 0.15, copiado de ella.
mod v015 {
    use super::Rgb;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum HlColor {
        Red,
        Yellow,
        Green,
        Blue,
        Magenta,
        Cyan,
        Custom(Rgb),
    }

    impl Serialize for HlColor {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_str(&match self {
                HlColor::Red => "rojo".into(),
                HlColor::Yellow => "amarillo".into(),
                HlColor::Green => "verde".into(),
                HlColor::Blue => "azul".into(),
                HlColor::Magenta => "magenta".into(),
                HlColor::Cyan => "cian".into(),
                HlColor::Custom(rgb) => rgb.to_hex(),
            })
        }
    }

    impl<'de> Deserialize<'de> for HlColor {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let text = String::deserialize(deserializer)?;
            Ok(match text.trim().to_lowercase().as_str() {
                "rojo" => HlColor::Red,
                "amarillo" => HlColor::Yellow,
                "verde" => HlColor::Green,
                "azul" => HlColor::Blue,
                "magenta" => HlColor::Magenta,
                "cian" => HlColor::Cyan,
                other => HlColor::Custom(
                    Rgb::parse(other)
                        .ok_or_else(|| serde::de::Error::custom("color desconocido"))?,
                ),
            })
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Rule {
        #[serde(rename = "palabras")]
        pub words: String,
        #[serde(rename = "color")]
        pub color: HlColor,
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Highlight {
        #[serde(rename = "activo")]
        pub enabled: bool,
        #[serde(rename = "enlaces")]
        pub links: bool,
        #[serde(rename = "reglas")]
        pub rules: Vec<Rule>,
    }

    impl Highlight {
        pub fn sanitize(&mut self) {
            self.rules.truncate(32);
            for rule in &mut self.rules {
                if rule.words.chars().count() > 600 {
                    rule.words = rule.words.chars().take(600).collect();
                }
            }
        }
    }
}

/// Un equipo con la 0.15 que sincronice con este lee las reglas nuevas, no
/// pierde nada y las devuelve como estaban.
#[test]
fn the_0_15_keeps_the_new_rules() {
    let mut settings = Highlight::default();
    for words in [
        "{{ip}}",
        "{{ipv4}}",
        "{{ipv6}}",
        "{{mac}}",
        r"{{regex}}\b\d{1,3}, \w+$",
    ] {
        let palette = Theme::base().terminal_palette();
        let color = HlColor::for_new_rule(&settings.rules, &palette);
        settings.rules.push(Rule::new(words, color));
    }
    for (color, _) in HlColor::THEMED.into_iter().chain(HlColor::FIXED) {
        settings.rules.push(Rule::new("x", color));
    }
    let longest = format!("{EXPRESSION}{}", "ñ".repeat(expr::MAX_CHARS));
    settings
        .rules
        .push(Rule::new(&longest, HlColor::Custom(Rgb::hex(0x010203))));
    let sent = serde_json::to_value(&settings).unwrap();
    let mut old: v015::Highlight = serde_json::from_value(sent.clone()).unwrap();
    old.sanitize();
    assert_eq!(old.rules.len(), settings.rules.len());
    let back = serde_json::to_value(&old).unwrap();
    assert_eq!(back, sent);
    assert_eq!(serde_json::from_value::<Highlight>(back).unwrap(), settings);
}

/// Un settings.json de la 0.15, con reglas propias: se lee entero, las
/// reglas siguen siendo de palabras y se guardan igual.
#[test]
fn settings_from_the_0_15_are_read_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let written = r##"{
        "tema": "Nord",
        "tema_automatico": false,
        "reintentos": 6,
        "resaltado": {
            "activo": true,
            "enlaces": true,
            "reglas": [
                {"palabras": "error, errors, fail, failed", "color": "rojo"},
                {"palabras": "warn, timed out", "color": "amarillo"},
                {"palabras": "ok, success", "color": "verde"},
                {"palabras": "prueba-morada", "color": "#0015ff"},
                {"palabras": "", "color": "cian"},
                {"palabras": "[a-z]+, 10.0.0.1", "color": "cian"},
                {"palabras": "", "color": "#ff8800"}
            ]
        },
        "lineas_seguidas": 5000
    }"##;
    std::fs::write(&path, written).unwrap();
    let settings = Settings::load(&path);
    assert_eq!(
        (settings.theme.as_str(), settings.follow_lines),
        ("Nord", 5000)
    );
    let rules = &settings.highlight.rules;
    assert_eq!(rules.len(), 7);
    assert!(rules.iter().all(|r| matches!(r.kind(), Kind::Words(_))));
    assert_eq!(rules[3].color, HlColor::Custom(Rgb::hex(0x0015ff)));
    // Lo escrito con aspecto de expresión sigue siendo un texto.
    assert_eq!(
        painted(
            &Compiled::new(&settings.highlight),
            "[A-Z]+ abc 10.0.0.1 prueba-morada"
        ),
        seen(&[
            ("[A-Z]+", HlColor::Cyan),
            ("10.0.0.1", HlColor::Cyan),
            ("prueba-morada", HlColor::Custom(Rgb::hex(0x0015ff))),
        ])
    );
    settings.save(&path).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let before: serde_json::Value = serde_json::from_str(written).unwrap();
    assert_eq!(saved["resaltado"], before["resaltado"]);
}

/// Aplicar lo mismo no recalcula nada; aplicar otra cosa, sí.
#[test]
fn applying_the_same_rules_changes_nothing() {
    let _one = one_at_a_time();
    let mut settings = Highlight::default();
    settings
        .rules
        .push(Rule::new("{{regex}}solo una vez", HlColor::Cyan));
    set(&settings);
    let applied = current();
    set(&settings.clone());
    assert!(Arc::ptr_eq(&applied, &current()));
    settings.rules[0].color = HlColor::Blue;
    set(&settings);
    assert_ne!(applied.version, current().version);
    set(&Highlight::default());
}

/// Una expresión se apaga tras varios recálculos seguidos que agotan su
/// tiempo por su culpa, y no por uno suelto. Se puede volver a probar.
#[test]
fn an_expression_is_turned_off_only_after_several_overruns() {
    let _one = one_at_a_time();
    let settings = Highlight {
        enabled: true,
        links: false,
        rules: vec![
            Rule::new("error", HlColor::Red),
            Rule::new("{{regex}}[aá]+ lenta de esta prueba", HlColor::Cyan),
            Rule::new("{{regex}}otra de esta prueba", HlColor::Blue),
        ],
    };
    set(&settings);
    let rules = current();
    let slow = rules.expression(1).unwrap().clone();
    let other = rules.expression(2).unwrap().clone();
    let line: Vec<char> = "error: aá lenta de esta prueba".chars().collect();
    // Un recálculo con el tiempo justo, gastado por la que se diga.
    let recalculation = |budget: Duration, culprit: usize| {
        let mut clock = Clock::new(budget);
        rules.spans(&line, &[], &mut clock);
        clock.spend(culprit, Duration::from_secs(1));
        if budget > Duration::from_secs(1) {
            assert!(!clock.is_cut());
        }
        clock
    };
    let (short, plenty) = (Duration::from_nanos(1), Duration::from_secs(3600));
    let mut watch = Watch::default();
    for _ in 0..20 {
        // Cuatro seguidos y uno bien: era la máquina.
        for _ in 0..4 {
            watch.note(&rules, &recalculation(short, 1));
        }
        watch.note(&rules, &recalculation(plenty, 1));
        // Cuatro de una y uno de otra, tampoco.
        for _ in 0..4 {
            watch.note(&rules, &recalculation(short, 1));
        }
        watch.note(&rules, &recalculation(short, 2));
    }
    assert!(!slow.is_off() && !other.is_off());
    assert!(Arc::ptr_eq(&rules, &current()));
    for _ in 0..5 {
        watch.note(&rules, &recalculation(short, 1));
    }
    // Apagada ella y solo ella, en todas partes: hay que repintar.
    assert!(slow.is_off() && !other.is_off());
    let renewed = current();
    assert_ne!(rules.stamp(), renewed.stamp());
    assert_eq!(painted(&renewed, "error: aá lenta de esta prueba").len(), 1);
    assert!(Expression::get("[aá]+ lenta de esta prueba").is_off());
    // Volver a guardar los ajustes no la enciende; pedirlo, sí.
    set(&Highlight {
        links: true,
        ..settings.clone()
    });
    assert!(current().expression(1).unwrap().is_off());
    slow.retry();
    assert!(!current().expression(1).unwrap().is_off());
    assert_eq!(
        painted(&current(), "error: aá lenta de esta prueba").len(),
        2
    );
    set(&Highlight::default());
}

/// Si el tiempo no llega, las palabras y las direcciones se pintan igual.
#[test]
fn running_out_of_time_only_drops_the_expressions() {
    let rules = compiled(&[
        ("{{regex}}.*", HlColor::Yellow),
        ("error", HlColor::Red),
        ("{{ip}}", HlColor::Cyan),
    ]);
    let line: Vec<char> = "error 10.0.0.7".chars().collect();
    plain_mode(|| {
        let mut clock = Clock::new(Duration::ZERO);
        let spans = rules.spans(&line, &[], &mut clock);
        assert_eq!(spans, [(0..5, HlColor::Red), (6..14, HlColor::Cyan)]);
        assert!(clock.is_cut());
    });
}

/// Treinta y dos reglas sobre un terminal enorme lleno de texto.
#[test]
fn a_full_screen_is_quick_with_the_usual_expressions() {
    let mut rules = Highlight::default();
    for words in [
        "{{ip}}",
        "{{mac}}",
        r"{{regex}}\b\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2}\b",
        r"{{regex}}\b[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\b",
        r"{{regex}}[\w.+-]+@[\w-]+\.[\w.-]+",
    ] {
        rules.rules.push(Rule::new(words, HlColor::Cyan));
    }
    let rules = Compiled::new(&rules);
    let row = "2026-12-24 10:21:07 web sshd[2211]: Failed password for ana@example.com from \
               203.0.113.9 port 40022 00:1a:2b:3c:4d:5e ";
    let line: Vec<char> = row.chars().cycle().take(300).collect();
    plain_mode(|| {
        let mut best = Duration::MAX;
        for _ in 0..5 {
            let mut clock = Clock::default();
            let started = Instant::now();
            for _ in 0..100 {
                assert!(rules.spans(&line, &[], &mut clock).len() > 10);
            }
            best = best.min(started.elapsed());
        }
        // (Sin optimizar y con la máquina ocupada; de verdad son un par de
        // milisegundos.)
        assert!(best < Duration::from_millis(700), "{best:?}");
    });
}
