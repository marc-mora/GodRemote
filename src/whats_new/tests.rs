//! Los ficheros de `docs/novedades/`, cómo se leen y cuándo toca enseñarlos.

use std::collections::BTreeSet;

use super::*;

/// La carpeta de las novedades en el repositorio (el manifiesto de la edición
/// reforzada está una carpeta más abajo).
fn folder() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = if manifest.join("docs").is_dir() {
        manifest
    } else {
        manifest.parent().unwrap()
    };
    root.join("docs/novedades")
}

/// El texto de unos trozos, sin estilos.
fn text(spans: &[Span]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

/// Todos los trozos de texto de unas novedades.
fn all_spans(notes: &Notes) -> Vec<&Span> {
    fn blocks(blocks: &[Block]) -> impl Iterator<Item = &Span> {
        blocks.iter().flat_map(|block| match block {
            Block::Paragraph(spans) | Block::Bullet { text: spans, .. } => spans,
        })
    }
    let mut out: Vec<&Span> = notes.tagline.iter().chain(blocks(&notes.intro)).collect();
    for group in &notes.groups {
        out.extend(group.title.iter().chain(blocks(&group.body)));
        for item in &group.improvements {
            out.extend(item.title.iter().chain(blocks(&item.body)));
            out.extend(item.place.iter().flatten());
        }
    }
    out
}

/// De qué está hecho un texto, sin lo que dice: para comparar los idiomas.
fn shape(notes: &Notes) -> String {
    let blocks = |blocks: &[Block]| -> String {
        blocks
            .iter()
            .map(|block| match block {
                Block::Paragraph(_) => "p",
                Block::Bullet { nested: false, .. } => "-",
                Block::Bullet { nested: true, .. } => "+",
            })
            .collect()
    };
    let mut out = format!("entrada {}\n", blocks(&notes.intro));
    for group in &notes.groups {
        out += &format!("{} {}\n", group.icon, blocks(&group.body));
        for item in &group.improvements {
            let place = if item.place.is_some() { ">" } else { "" };
            out += &format!("  {}{place}\n", blocks(&item.body));
        }
    }
    out
}

#[test]
fn the_running_version_has_its_news() {
    assert_eq!(
        RELEASES.first().map(|release| release.version),
        Some(RUNNING),
        "la versión de Cargo.toml no tiene sus novedades: escribe \
         docs/novedades/{RUNNING}.es.md y {RUNNING}.en.md y ponla la primera en RELEASES \
         (src/whats_new.rs)"
    );
}

#[test]
fn every_file_of_the_folder_is_in_the_program_and_in_order() {
    let written: BTreeSet<String> = std::fs::read_dir(folder())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    let listed: BTreeSet<String> = RELEASES
        .iter()
        .flat_map(|release| ["es", "en"].map(|lang| format!("{}.{lang}.md", release.version)))
        .collect();
    assert_eq!(written, listed);
    let newest_first = RELEASES
        .windows(2)
        .all(|pair| is_newer(pair[0].version, pair[1].version));
    assert!(newest_first, "RELEASES va de la más nueva a la más vieja");
}

#[test]
fn both_languages_tell_the_same_in_both_editions() {
    for release in RELEASES {
        let version = release.version;
        assert!(parse_version(version).is_some(), "{version}");
        for full in [true, false] {
            let (es, en) = (release.notes(Lang::Es, full), release.notes(Lang::En, full));
            assert_eq!(shape(&es), shape(&en), "{version}, completa: {full}");
            for notes in [&es, &en] {
                assert!(!notes.tagline.is_empty(), "{version}: falta el lema");
                assert!(!notes.intro.is_empty(), "{version}: falta la entrada");
                for group in &notes.groups {
                    let title = text(&group.title);
                    assert!(
                        !group.icon.is_empty(),
                        "{version}: «{title}» no tiene icono"
                    );
                    for item in &group.improvements {
                        let title = text(&item.title);
                        assert!(!item.body.is_empty(), "{version}: «{title}» no dice nada");
                    }
                }
            }
        }
    }
}

/// Una marca mal puesta o sin cerrar se vería tal cual en la pestaña.
#[test]
fn no_mark_is_left_in_the_texts() {
    for release in RELEASES {
        for notes in [Lang::Es, Lang::En].map(|lang| release.notes(lang, true)) {
            for span in all_spans(&notes) {
                let clean = ["**", "`", "](", "{", "#  "]
                    .iter()
                    .all(|m| !span.text.contains(m));
                let code = span.style == Style::Code;
                assert!(clean || code, "{}: {:?}", release.version, span.text);
            }
        }
    }
}

#[test]
fn the_hardened_edition_leaves_out_what_it_does_not_have() {
    for release in RELEASES {
        for (lang, file) in [(Lang::Es, release.es), (Lang::En, release.en)] {
            let texts = |full| -> Vec<String> {
                let notes = release.notes(lang, full);
                all_spans(&notes).iter().map(|s| s.text.clone()).collect()
            };
            let (full, hardened) = (texts(true), texts(false));
            assert!(hardened.iter().all(|t| full.contains(t)));
            let marked = file.contains("{completa}");
            assert_eq!(hardened.len() < full.len(), marked, "{}", release.version);
        }
    }
}

const SAMPLE: &str = "\
# Un lema con **fuerza**

Primera línea
que sigue en otra.

Segundo párrafo.

## 💻 En el terminal

### Una mejora

Hace `esto` y
aquello.

- uno
  - dentro de uno,
    que sigue
- dos

> ⚙ Ajustes ➡
> General

### Solo en la completa {completa}

Algo.

> Aquí

## Sin icono

- un arreglo
- otro, solo de la completa {completa}

## 🔒 De la completa {completa}

### Dentro

Algo.
";

fn paragraph(text: &str) -> Block {
    Block::Paragraph(vec![span(text, Style::Plain)])
}

fn bullet(nested: bool, text: &str) -> Block {
    let text = vec![span(text, Style::Plain)];
    Block::Bullet { nested, text }
}

fn span(text: &str, style: Style) -> Span {
    Span {
        text: text.to_string(),
        style,
    }
}

#[test]
fn a_file_is_read_into_groups_and_improvements() {
    let notes = notes::parse(SAMPLE, true);
    assert_eq!(
        notes.tagline,
        [
            span("Un lema con ", Style::Plain),
            span("fuerza", Style::Strong)
        ]
    );
    // Las líneas partidas de un párrafo se juntan.
    assert_eq!(
        notes.intro,
        [
            paragraph("Primera línea que sigue en otra."),
            paragraph("Segundo párrafo.")
        ]
    );
    let titles: Vec<(&str, String, usize)> = notes
        .groups
        .iter()
        .map(|g| (g.icon.as_str(), text(&g.title), g.improvements.len()))
        .collect();
    assert_eq!(
        titles,
        [
            ("💻", "En el terminal".to_string(), 2),
            ("", "Sin icono".to_string(), 0),
            ("🔒", "De la completa".to_string(), 1)
        ]
    );
    let first = &notes.groups[0].improvements[0];
    assert_eq!(text(&first.title), "Una mejora");
    assert_eq!(
        first.body,
        [
            Block::Paragraph(vec![
                span("Hace ", Style::Plain),
                span("esto", Style::Code),
                span(" y aquello.", Style::Plain)
            ]),
            bullet(false, "uno"),
            bullet(true, "dentro de uno, que sigue"),
            bullet(false, "dos")
        ]
    );
    assert_eq!(text(first.place.as_ref().unwrap()), "⚙ Ajustes ➡ General");
    // Un grupo puede ser solo una lista.
    assert_eq!(notes.groups[1].body.len(), 2);
}

#[test]
fn what_is_marked_as_full_only_goes_with_everything_under_it() {
    let notes = notes::parse(SAMPLE, false);
    let shown: String = all_spans(&notes).iter().map(|s| s.text.as_str()).collect();
    for hidden in ["Solo en la completa", "Algo.", "Aquí", "Dentro", "otro"] {
        assert!(!shown.contains(hidden), "se ve «{hidden}»: {shown}");
    }
    // Lo de después de lo que se calla sigue en su sitio.
    let groups: Vec<String> = notes.groups.iter().map(|g| text(&g.title)).collect();
    assert_eq!(groups, ["En el terminal", "Sin icono"]);
    assert_eq!(notes.groups[0].improvements.len(), 1);
    assert_eq!(notes.groups[1].body, [bullet(false, "un arreglo")]);
    // Y con la completa no se ve la marca.
    let notes = notes::parse(SAMPLE, true);
    assert!(all_spans(&notes).iter().all(|s| !s.text.contains('{')));
}

#[test]
fn a_group_left_with_nothing_is_not_shown() {
    let notes = notes::parse("## 💻 Uno\n\n### Solo {completa}\n\nAlgo.\n", false);
    assert!(notes.groups.is_empty(), "{notes:?}");
}

#[test]
fn the_text_styles_are_read() {
    let read = |text: &str| -> Vec<Span> {
        match notes::parse(text, true).intro.remove(0) {
            Block::Paragraph(spans) | Block::Bullet { text: spans, .. } => spans,
        }
    };
    let link = || Style::Link("https://ejemplo.es/a?b=1".into());
    let cases = [
        (
            "**a** b",
            vec![span("a", Style::Strong), span(" b", Style::Plain)],
        ),
        ("`a*b*`", vec![span("a*b*", Style::Code)]),
        (
            "ve [aquí](https://ejemplo.es/a?b=1).",
            vec![
                span("ve ", Style::Plain),
                span("aquí", link()),
                span(".", Style::Plain),
            ],
        ),
        // Sin cerrar, vacío o escapado: tal cual.
        ("un ** suelto", vec![span("un ** suelto", Style::Plain)]),
        ("2 ** 3 ** 4", vec![span("2 ** 3 ** 4", Style::Plain)]),
        ("un ` suelto", vec![span("un ` suelto", Style::Plain)]),
        ("un * suelto", vec![span("un * suelto", Style::Plain)]),
        ("**** y ``", vec![span("**** y ``", Style::Plain)]),
        (r"\*\*a\*\* \`b\`", vec![span("**a** `b`", Style::Plain)]),
        (r"C:\Users\ana", vec![span(r"C:\Users\ana", Style::Plain)]),
        // Un enlace a medias, o que no se podría abrir, tampoco lo es.
        ("[a](https://b", vec![span("[a](https://b", Style::Plain)]),
        ("[a] (b)", vec![span("[a] (b)", Style::Plain)]),
        ("[a](otro.md)", vec![span("[a](otro.md)", Style::Plain)]),
        (
            "[a](file:///etc/passwd)",
            vec![span("[a](file:///etc/passwd)", Style::Plain)],
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(read(text), expected, "{text}");
    }
}

#[test]
fn files_with_windows_line_endings_read_the_same() {
    let windows = SAMPLE.replace('\n', "\r\n");
    assert_eq!(notes::parse(&windows, true), notes::parse(SAMPLE, true));
}

/// Versiones de mentira, de la más nueva a la más vieja.
static MADE_UP: [Release; 4] = [
    release_of("1.10.0"),
    release_of("1.9.1"),
    release_of("1.9.0"),
    release_of("1.2.0"),
];

const fn release_of(version: &'static str) -> Release {
    Release {
        version,
        es: "",
        en: "",
    }
}

#[test]
fn what_is_missing_depends_on_the_last_seen() {
    let missing = |running: &str, seen: Option<&str>| -> Vec<&str> {
        missing(&MADE_UP, running, seen)
            .into_iter()
            .map(|release| release.version)
            .collect()
    };
    // La siguiente, y varias de golpe.
    assert_eq!(missing("1.10.0", Some("1.9.1")), ["1.10.0"]);
    assert_eq!(
        missing("1.10.0", Some("1.2.0")),
        ["1.10.0", "1.9.1", "1.9.0"]
    );
    // La misma, o una copia más vieja que la última que se abrió.
    assert!(missing("1.10.0", Some("1.10.0")).is_empty());
    assert!(missing("1.9.0", Some("1.10.0")).is_empty());
    // De antes de que se apuntara: solo la de ahora.
    assert_eq!(missing("1.10.0", None), ["1.10.0"]);
    // Nunca las de una versión que aún no es esta.
    assert_eq!(missing("1.9.0", None), ["1.9.0"]);
    assert_eq!(missing("1.9.0", Some("1.2.0")), ["1.9.0"]);
}

fn saved(dir: &Path) -> Option<String> {
    std::fs::read_to_string(file(dir)).ok()
}

#[test]
fn a_new_installation_notes_the_version_and_shows_nothing() {
    let dir = tempfile::tempdir().unwrap();
    // (La carpeta puede no existir todavía.)
    let home = dir.path().join("godremote");
    assert!(at_startup(&home).is_empty());
    assert_eq!(seen(&home).as_deref(), Some(RUNNING));
    // Aunque la siguiente vez ya haya datos.
    std::fs::write(home.join("settings.json"), "{}").unwrap();
    assert!(at_startup(&home).is_empty());
}

#[test]
fn whoever_comes_from_an_earlier_version_sees_the_news_once() {
    for trace in TRACES {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(trace), "{}").unwrap();
        let shown = at_startup(dir.path());
        assert_eq!(shown, [&RELEASES[0]], "{trace}");
        // Hasta que no se ven, no se apuntan: si se cierra antes, vuelven.
        assert_eq!(saved(dir.path()), None);
        assert_eq!(at_startup(dir.path()).len(), 1);
        mark_seen(dir.path()).unwrap();
        assert!(at_startup(dir.path()).is_empty(), "{trace}");
    }
}

#[test]
fn a_file_that_cannot_be_understood_counts_as_not_seen() {
    for broken in [
        "",
        "{",
        "[]",
        "{}",
        r#"{"vista": 16}"#,
        r#"{"vista": "nueva"}"#,
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(file(dir.path()), broken).unwrap();
        assert_eq!(at_startup(dir.path()).len(), 1, "{broken}");
        mark_seen(dir.path()).unwrap();
        assert_eq!(seen(dir.path()).as_deref(), Some(RUNNING), "{broken}");
    }
}

#[test]
fn an_older_copy_neither_shows_nor_forgets_anything() {
    let dir = tempfile::tempdir().unwrap();
    mark_seen_as(dir.path(), "999.0.0").unwrap();
    let before = saved(dir.path());
    assert!(at_startup(dir.path()).is_empty());
    mark_seen(dir.path()).unwrap();
    assert_eq!(saved(dir.path()), before);
    // De menor a mayor, sí sube.
    mark_seen_as(dir.path(), "999.1.0").unwrap();
    assert_eq!(seen(dir.path()).as_deref(), Some("999.1.0"));
}

#[test]
fn each_version_links_to_its_own_page() {
    let release = release_of("1.2.0");
    assert_eq!(
        release.url(),
        "https://github.com/marc-mora/GodRemote/releases/tag/v1.2.0"
    );
    assert!(crate::highlight::is_safe_url(&release.url()));
}
