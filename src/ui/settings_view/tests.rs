use std::collections::HashSet;

use super::catalog::{Item, Search, normalize, words};
use super::*;
use crate::i18n::Lang;

/// Los apartados que coinciden con lo escrito, en un idioma.
fn found(query: &str, lang: Lang) -> Vec<Item> {
    let search = Search::new(query).expect("hay algo que buscar");
    Item::ALL
        .into_iter()
        .filter(|item| item.available() && search.matches_in(*item, lang))
        .collect()
}

#[test]
fn the_search_ignores_case_and_accents() {
    assert_eq!(normalize("Contraseña"), "contrasena");
    assert_eq!(normalize("ÁRBOL de Equipos"), "arbol de equipos");
    assert_eq!(normalize("Ç ü ò ê ã"), "c u o e a");
    assert_eq!(
        words("¿Ruta del «agente» SSH?"),
        ["ruta", "del", "agente", "ssh"]
    );
    // Lo vacío, o solo espacios, no es una búsqueda.
    assert_eq!(Search::new(""), None);
    assert_eq!(Search::new("  \t "), None);
    // Con o sin tildes, en mayúsculas o no, sale lo mismo.
    for query in ["árbol", "ARBOL", "Arbol"] {
        assert_eq!(found(query, Lang::Es), [Item::Tree], "{query}");
    }
    assert!(found("baul", Lang::Es).contains(&Item::VaultLock));
    assert!(found("BAÚL", Lang::Es).contains(&Item::VaultLock));
}

#[test]
fn every_word_has_to_be_there() {
    // Las palabras, en cualquier orden y sueltas, pero todas.
    assert_eq!(found("reconectar intentos", Lang::Es), [Item::Connection]);
    assert_eq!(found("intentos reconectar", Lang::Es), [Item::Connection]);
    assert!(found("reconectar zzz", Lang::Es).is_empty());
    assert!(found("xyzzy", Lang::Es).is_empty());
    // El principio de una palabra también vale…
    assert_eq!(found("keepaliv", Lang::Es), [Item::Connection]);
    assert_eq!(found("reconec", Lang::Es), [Item::Connection]);
    // …pero no un trozo de en medio: «tema» no es «sistema».
    assert_eq!(found("tema", Lang::Es), [Item::Themes]);
    // Los signos no cuentan.
    assert_eq!(found("«ssh://»", Lang::Es), found("ssh", Lang::Es));
    assert!(found("(osc 52)", Lang::Es).contains(&Item::Integration));
    // Lo que se lee en la casilla, tal cual.
    assert_eq!(
        found("Preguntar antes de pegar", Lang::Es),
        [Item::Protections]
    );
}

#[test]
fn synonyms_find_their_settings() {
    // «contraseña» lleva al baúl (y al proxy, que también pide una).
    let password = found("contraseña", Lang::Es);
    for item in [
        Item::VaultLock,
        Item::OsUnlock,
        Item::Bitwarden,
        Item::Proxy,
    ] {
        assert!(password.contains(&item), "{item:?} en {password:?}");
    }
    // «fuente» y «letra», a los temas.
    assert_eq!(found("fuente", Lang::Es), [Item::Themes]);
    assert!(found("letra", Lang::Es).contains(&Item::Themes));
    // Atajos por su nombre (salen de las acciones del teclado).
    assert_eq!(found("paleta de órdenes", Lang::Es), [Item::Keyboard]);
    // Nombres de programas y protocolos.
    assert_eq!(found("pageant", Lang::Es), [Item::Connection]);
    assert_eq!(found("dropbox", Lang::Es), [Item::Sync]);
    assert_eq!(found("vcxsrv", Lang::Es), [Item::X11]);
    // El nombre de la categoría trae todos sus apartados.
    let terminal: Vec<Item> = Category::Terminal.items().collect();
    for item in terminal {
        assert!(found("terminal", Lang::Es).contains(&item), "{item:?}");
    }
}

#[test]
fn the_search_follows_the_language_and_the_original() {
    // En inglés, por el texto que se ve…
    assert_eq!(found("Language", Lang::En), [Item::Language]);
    assert!(found("password", Lang::En).contains(&Item::Proxy));
    assert!(found("font", Lang::En).contains(&Item::Themes));
    assert!(found("Updates", Lang::En).contains(&Item::Updates));
    // …y también por el original en español.
    assert_eq!(found("idioma", Lang::En), [Item::Language]);
    assert_eq!(found("árbol de equipos", Lang::En), [Item::Tree]);
    // En español, las palabras clave en inglés también valen.
    assert!(found("clipboard", Lang::Es).contains(&Item::Integration));
}

#[test]
fn every_category_has_something_and_every_item_a_place() {
    for category in Category::ALL {
        assert!(category.items().next().is_some(), "{category:?} está vacía");
        assert_eq!(Category::from_id(category.id()), Some(category));
    }
    let ids: HashSet<_> = Category::ALL.iter().map(|c| c.id()).collect();
    assert_eq!(ids.len(), Category::ALL.len(), "nombre repetido");
    assert_eq!(Category::from_id("no_existe"), None);
    // Cada apartado, una vez y en su categoría (si se ofrece aquí).
    let items: HashSet<_> = Item::ALL.into_iter().collect();
    assert_eq!(items.len(), Item::ALL.len(), "apartado repetido");
    for item in Item::ALL {
        let listed = item.category().items().filter(|i| *i == item).count();
        assert_eq!(listed, usize::from(item.available()), "{item:?}");
    }
    // La primera es General y la última, «Acerca de».
    assert_eq!(Category::ALL[0], Category::General);
    assert_eq!(Category::ALL.last(), Some(&Category::About));
    assert_eq!(Category::About.items().collect::<Vec<_>>(), [Item::About]);
}

#[test]
fn the_category_is_remembered_and_about_goes_to_about() {
    let mut settings = Settings::default();
    // De fábrica, la primera.
    let mut window = SettingsWindow::default();
    assert_eq!(window.current(&settings), Category::General);
    // Elegir una la recuerda en los ajustes (y deja la búsqueda).
    window.query = "proxy".into();
    window.choose(Category::Connections, &mut settings);
    assert_eq!(settings.settings_category, "conexiones");
    assert!(window.query.is_empty());
    assert_eq!(
        SettingsWindow::default().current(&settings),
        Category::Connections
    );
    // «ℹ Acerca de» abre en su categoría sin cambiar la recordada…
    let about = SettingsWindow::at(Category::About);
    assert_eq!(about.current(&settings), Category::About);
    assert_eq!(settings.settings_category, "conexiones");
    // …y, con la ventana ya abierta, pasa a ella (sin búsqueda).
    window.query = "tema".into();
    window.go_to(Category::About);
    assert_eq!(window.current(&settings), Category::About);
    assert!(window.query.is_empty());
    // Un nombre que esta versión no conozca: la primera.
    settings.settings_category = "de_otra_version".into();
    assert_eq!(
        SettingsWindow::default().current(&settings),
        Category::General
    );
}

#[test]
fn the_about_command_opens_the_about_category() {
    let settings = Settings::default();
    // Con los ajustes cerrados, se abren en «Acerca de»…
    let mut window = None;
    open_at(&mut window, Category::About);
    assert_eq!(
        window.as_ref().map(|w| w.current(&settings)),
        Some(Category::About)
    );
    // …y abiertos en otra (buscando algo), pasan a ella y se traen al frente.
    let mut open = Some(SettingsWindow::at(Category::Connections));
    if let Some(w) = &mut open {
        w.query = "proxy".into();
    }
    open_at(&mut open, Category::About);
    let w = open.expect("sigue abierta");
    assert_eq!(w.current(&settings), Category::About);
    assert!(w.query.is_empty() && w.raise);
    // Una barra guardada con la acción «acerca_de» la sigue teniendo.
    let saved = super::super::menu_bar::action("acerca_de").expect("en el catálogo");
    assert_eq!(
        saved.action,
        super::super::menu_bar::MenuAction::Command(super::super::palette_view::Command::About)
    );
}

#[test]
fn the_icons_are_in_the_fonts() {
    let ctx = egui::Context::default();
    let mut missing = vec![];
    let mut output = ctx.run_ui(Default::default(), |ui| {
        let font = TextStyle::Body.resolve(ui.style());
        for category in Category::ALL {
            if !ui.ctx().fonts_mut(|f| f.has_glyphs(&font, category.icon())) {
                missing.push(category.icon());
            }
        }
    });
    output.textures_delta.clear();
    assert!(missing.is_empty(), "sin glifo en la letra: {missing:?}");
}

/// Pinta la ventana unos fotogramas, y comprueba que no cambia de tamaño
/// sola (lo que lleva dentro no la ensancha).
fn paint(window: &mut SettingsWindow, settings: &mut Settings) {
    let ctx = egui::Context::default();
    let vault = ProxyVault {
        open: false,
        stored: false,
    };
    let input = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            vec2(1400.0, 900.0),
        )),
        ..Default::default()
    };
    let mut sizes = vec![];
    for _ in 0..6 {
        let mut output = ctx.run_ui(input(), |ui| {
            let name = |_: uuid::Uuid| None;
            let hosts = crate::ui::browser_view::ProfileHosts { name: &name };
            let (open, _, _) = window.show(ui.ctx(), settings, vault, hosts);
            assert!(open);
        });
        output.textures_delta.clear();
        let id = egui::Id::unique("settings_window");
        sizes.push(ctx.memory(|m| m.area_rect(id)).map(|r| r.size()));
    }
    assert!(sizes[2].is_some());
    assert_eq!(sizes[2], sizes[5], "la ventana cambia de tamaño sola");
}

#[test]
fn every_category_and_the_results_can_be_painted() {
    let mut settings = Settings::default();
    // (Sin General ni el baúl: comprueban cosas del sistema, los enlaces
    // con xdg-mime y el desbloqueo con el llavero.)
    for category in Category::ALL {
        if matches!(category, Category::General | Category::Vault) {
            continue;
        }
        let mut window = SettingsWindow::at(category);
        paint(&mut window, &mut settings);
    }
    for query in ["fuente letra", "xyzzy"] {
        let mut window = SettingsWindow::at(Category::About);
        window.query = query.into();
        paint(&mut window, &mut settings);
    }
    // Pintar no cambia ningún ajuste.
    assert_eq!(settings, Settings::default());
}
