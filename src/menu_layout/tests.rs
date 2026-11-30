use serde_json::json;

use super::*;

/// Los botones de una lista, por su nombre guardado (los grupos, con su
/// nombre entre corchetes; los separadores, «|»).
fn ids(items: &[Entry]) -> Vec<String> {
    items
        .iter()
        .map(|entry| match &entry.item {
            Item::Builtin(id) | Item::Action(id) => id.clone(),
            Item::Group(group) => format!("[{}]", group.name),
            Item::Separator => "|".into(),
            Item::Unknown(_) => "?".into(),
        })
        .collect()
}

fn path_of(layout: &MenuLayout, builtin: Builtin) -> Vec<usize> {
    find(&layout.entries(), builtin).expect("está")
}

const FACTORY: [&str; 11] = [
    "sesion",
    "carpeta",
    "terminal_local",
    "claves",
    "snippets",
    "herramientas",
    "tuneles",
    "espacios",
    "temas",
    "ajustes",
    "baul",
];

#[test]
fn the_factory_layout_is_the_usual_bar() {
    // Sesión, Carpeta ▸, Terminal local ▸, Claves, Snippets, Herramientas,
    // Túneles, Espacios, Temas, Ajustes y Baúl: la barra de siempre.
    assert_eq!(ids(&factory()), FACTORY);
    let labels: Vec<&str> = Builtin::ALL.iter().map(|b| b.label()).collect();
    assert_eq!(
        labels,
        [
            "➕ Sesión",
            "📁 Carpeta",
            "💻 Terminal local",
            "🔑 Claves",
            "⚡ Snippets",
            "🛠 Herramientas",
            "🔀 Túneles",
            "📑 Espacios",
            "🎨 Temas",
            "⚙ Ajustes",
            "🔐 Baúl",
        ]
    );
    let layout = MenuLayout::default();
    assert!(layout.is_factory());
    assert_eq!(layout.entries(), factory());
    assert_eq!(layout.bar(|_| true), factory());
    for builtin in Builtin::ALL {
        assert_eq!(Builtin::from_id(builtin.id()), Some(builtin));
    }
}

#[test]
fn the_settings_group_of_the_example_can_be_made() {
    let mut layout = MenuLayout::default();
    let group = layout
        .add(&[], Entry::group("Configuraciones", "⚙", vec![]))
        .unwrap();
    assert_eq!(group, [11]);
    // Temas, Ajustes y Herramientas, dentro (al final del grupo).
    for builtin in [Builtin::Themes, Builtin::Settings, Builtin::Tools] {
        let from = path_of(&layout, builtin);
        let group = find_group(&layout, "Configuraciones");
        let len = layout.entries()[group[0]].as_group().unwrap().items.len();
        layout.move_entry(&from, &group, len).unwrap();
    }
    // Claves y Snippets, ocultos.
    for builtin in [Builtin::Keys, Builtin::Snippets] {
        let path = path_of(&layout, builtin);
        layout.set_hidden(&path, true).unwrap();
    }
    // El grupo, delante del Baúl.
    let group = find_group(&layout, "Configuraciones");
    let vault = path_of(&layout, Builtin::Vault);
    layout.move_entry(&group, &[], vault[0]).unwrap();

    let bar = layout.bar(|_| true);
    assert_eq!(
        ids(&bar),
        [
            "sesion",
            "carpeta",
            "terminal_local",
            "tuneles",
            "espacios",
            "[Configuraciones]",
            "baul"
        ]
    );
    let inside = bar[5].as_group().unwrap();
    assert_eq!(inside.title(), "⚙ Configuraciones");
    assert_eq!(ids(&inside.items), ["temas", "ajustes", "herramientas"]);
    assert!(!layout.is_factory());
    assert!(!layout.settings_moved_to_end());
    // Lo oculto sigue en la disposición (para volver a mostrarlo).
    assert_eq!(count(&layout.entries()), 12);
}

fn find_group(layout: &MenuLayout, name: &str) -> Vec<usize> {
    fn walk(items: &[Entry], name: &str, path: &mut Vec<usize>) -> bool {
        for (index, entry) in items.iter().enumerate() {
            path.push(index);
            if let Some(group) = entry.as_group()
                && (group.name == name || walk(&group.items, name, path))
            {
                return true;
            }
            path.pop();
        }
        false
    }
    let mut path = vec![];
    assert!(walk(&layout.entries(), name, &mut path), "grupo {name}");
    path
}

#[test]
fn entries_move_before_after_and_in_and_out_of_groups() {
    let mut layout = MenuLayout::default();
    // Baúl al principio, y Sesión al final.
    layout.move_entry(&[10], &[], 0).unwrap();
    assert_eq!(ids(&layout.entries())[..2], ["baul", "sesion"]);
    layout.move_entry(&[1], &[], 11).unwrap();
    assert_eq!(ids(&layout.entries())[10], "sesion");
    // Soltarlo justo delante o detrás de sí mismo no cambia nada.
    let before = layout.clone();
    layout.move_entry(&[3], &[], 3).unwrap();
    layout.move_entry(&[3], &[], 4).unwrap();
    assert_eq!(layout, before);

    // Dentro de un grupo y otra vez fuera, delante del grupo.
    layout.reset();
    let group = layout.add(&[], Entry::group("Más", "", vec![])).unwrap();
    layout.move_entry(&[3], &group, 0).unwrap(); // Claves
    assert_eq!(
        ids(&layout.entries()[10].as_group().unwrap().items),
        ["claves"]
    );
    layout.move_entry(&[10, 0], &[], 10).unwrap();
    assert_eq!(ids(&layout.entries())[10..], ["claves", "[Más]"]);
    assert!(layout.entries()[11].as_group().unwrap().items.is_empty());
    // De la barra al grupo que está detrás (las rutas se corren).
    layout.move_entry(&[0], &[11], 0).unwrap();
    assert_eq!(
        ids(&layout.entries()[10].as_group().unwrap().items),
        ["sesion"]
    );
}

#[test]
fn groups_nest_but_not_inside_themselves_nor_too_deep() {
    let mut layout = MenuLayout::default();
    let outer = layout.add(&[], Entry::group("Uno", "", vec![])).unwrap();
    let inner = layout.add(&outer, Entry::group("Dos", "", vec![])).unwrap();
    assert_eq!(inner, [11, 0]);
    // Temas, en el submenú.
    layout.move_entry(&[8], &[11, 0], 0).unwrap();
    let bar = layout.bar(|_| true);
    let uno = bar.last().unwrap().as_group().unwrap();
    assert_eq!(uno.name, "Uno");
    let dos = uno.items[0].as_group().unwrap();
    assert_eq!(ids(&dos.items), ["temas"]);

    // Un grupo no cabe dentro de sí mismo ni de lo que lleva dentro.
    assert_eq!(
        layout.move_entry(&[10], &[10, 0], 0),
        Err(Refusal::IntoItself)
    );
    assert_eq!(layout.move_entry(&[10], &[10], 0), Err(Refusal::IntoItself));
    assert_eq!(layout.fits(Some(&[10]), &[10, 0]), Err(Refusal::IntoItself));

    // Hasta MAX_DEPTH niveles.
    let mut path = vec![10, 0];
    for level in 3..=MAX_DEPTH {
        path = layout
            .add(&path, Entry::group(&format!("Nivel {level}"), "", vec![]))
            .unwrap();
    }
    assert_eq!(path.len(), MAX_DEPTH);
    assert_eq!(
        layout.add(&path, Entry::group("Demasiado", "", vec![])),
        Err(Refusal::TooDeep)
    );
    // Lo que no es un grupo sí cabe en el último nivel.
    layout.add(&path, Entry::action("paleta")).unwrap();
    // Y el grupo de dos niveles no cabe dentro del tercero.
    assert_eq!(
        layout.move_entry(&[10], &path[..MAX_DEPTH - 1], 0),
        Err(Refusal::IntoItself)
    );
    let other = layout.add(&[], Entry::group("Otro", "", vec![])).unwrap();
    let deep = path[..MAX_DEPTH - 1].to_vec();
    layout.add(&other, Entry::group("Sub", "", vec![])).unwrap();
    assert_eq!(layout.fits(Some(&other), &deep), Err(Refusal::TooDeep));
    assert_eq!(layout.move_entry(&other, &deep, 0), Err(Refusal::TooDeep));
}

#[test]
fn deleting_a_group_leaves_its_contents_where_it_was() {
    let mut layout = MenuLayout::default();
    let group = layout
        .add(&[], Entry::group("Cosas", "📌", vec![]))
        .unwrap();
    layout.move_entry(&[8], &group, 0).unwrap(); // Temas
    layout.move_entry(&[8], &[10], 1).unwrap(); // Ajustes
    layout.add(&[9], Entry::action("paleta")).unwrap();
    layout.add(&[9], Entry::separator()).unwrap();
    // El grupo, entre Sesión y Carpeta.
    layout.move_entry(&[9], &[], 1).unwrap();
    assert_eq!(
        ids(&layout.entries())[..3],
        ["sesion", "[Cosas]", "carpeta"]
    );
    layout.set_hidden(&[1, 0], true).unwrap();

    layout.remove(&[1]).unwrap();
    let entries = layout.entries();
    assert_eq!(
        ids(&entries)[..6],
        ["sesion", "temas", "ajustes", "paleta", "|", "carpeta"]
    );
    // (Lo que estaba oculto sigue oculto.)
    assert!(entries[1].hidden);

    // Las acciones y los separadores se borran; los de fábrica, no.
    layout.remove(&[4]).unwrap();
    layout.remove(&[3]).unwrap();
    assert_eq!(layout.remove(&[0]), Err(Refusal::BuiltinStays));
    assert_eq!(layout.remove(&[40]), Err(Refusal::Gone));
    // Temas, ya visible y en su sitio, deja la barra como la de fábrica.
    layout.set_hidden(&[1], false).unwrap();
    layout.move_entry(&[1], &[], 10).unwrap();
    layout.move_entry(&[1], &[], 10).unwrap();
    assert!(layout.is_factory());
}

#[test]
fn hidden_entries_are_not_drawn_but_settings_always_is() {
    let mut layout = MenuLayout::default();
    layout.set_hidden(&[3], true).unwrap(); // Claves
    assert!(!ids(&layout.bar(|_| true)).contains(&"claves".to_string()));
    layout.set_hidden(&[3], false).unwrap();
    assert!(layout.is_factory());

    // ⚙ Ajustes no se oculta…
    assert_eq!(
        layout.set_hidden(&[9], true),
        Err(Refusal::SettingsStayVisible)
    );
    // …y si su grupo se oculta, sale al final de la barra.
    let group = layout.add(&[], Entry::group("Oculto", "", vec![])).unwrap();
    layout.move_entry(&[9], &group, 0).unwrap();
    layout.move_entry(&[9], &[10], 1).unwrap(); // Baúl también
    layout.set_hidden(&[9], true).unwrap();
    assert!(layout.settings_moved_to_end());
    let bar = layout.bar(|_| true);
    assert_eq!(ids(&bar)[8..], ["temas", "ajustes"]);
    assert!(!ids(&bar).contains(&"baul".to_string()));
    // Un fichero editado a mano con Ajustes oculto, igual.
    let edited = MenuLayout::from_json(&json!({"elementos": [
        {"tipo": "boton", "id": "ajustes", "oculto": true},
        {"tipo": "boton", "id": "sesion"},
    ]}));
    assert_eq!(ids(&edited.bar(|_| true)).last().unwrap(), "ajustes");
}

#[test]
fn separators_and_unknown_things_are_tidied_when_drawn() {
    let layout = MenuLayout::from_json(&json!({"elementos": [
        {"tipo": "separador"},
        {"tipo": "boton", "id": "sesion"},
        {"tipo": "separador"},
        {"tipo": "accion", "id": "de_una_version_nueva"},
        {"tipo": "separador"},
        {"tipo": "accion", "id": "paleta"},
        {"tipo": "boton", "id": "otro_boton_nuevo"},
        {"tipo": "cinta", "id": "x"},
        {"tipo": "separador"},
    ]}));
    let known = |id: &str| id == "paleta";
    let bar = ids(&layout.bar(known));
    // Los de fábrica que faltaban, detrás de Sesión; lo desconocido no se
    // pinta, y sin separadores al principio, seguidos ni al final.
    assert_eq!(bar[..2], ["sesion", "carpeta"]);
    assert_eq!(bar[10..], ["baul", "|", "paleta"]);
    // En la disposición se conserva todo.
    let entries = layout.entries();
    assert!(
        entries
            .iter()
            .any(|e| e.item == Item::Unknown(json!({"tipo": "cinta", "id": "x"})))
    );
    assert!(
        entries
            .iter()
            .any(|e| e.item == Item::Builtin("otro_boton_nuevo".into()))
    );
}

#[test]
fn missing_builtins_go_back_to_their_place() {
    // Una disposición sin Espacios ni Baúl (una versión anterior, o editada a
    // mano), con Túneles en un grupo y Sesión repetido.
    let layout = MenuLayout::from_json(&json!({"elementos": [
        {"tipo": "boton", "id": "sesion"},
        {"tipo": "grupo", "nombre": "Red", "elementos": [
            {"tipo": "boton", "id": "tuneles"},
            {"tipo": "boton", "id": "sesion"},
        ]},
        {"tipo": "boton", "id": "temas"},
    ]}));
    let entries = layout.entries();
    let top = ids(&entries);
    assert_eq!(
        top,
        [
            "sesion",
            "carpeta",
            "terminal_local",
            "claves",
            "snippets",
            "herramientas",
            "[Red]",
            "temas",
            "ajustes",
            "baul"
        ]
    );
    // Espacios va detrás de Túneles, dentro del grupo; Sesión, una vez.
    assert_eq!(
        ids(&entries[6].as_group().unwrap().items),
        ["tuneles", "espacios"]
    );
}

#[test]
fn reset_goes_back_to_the_factory_bar() {
    let mut layout = MenuLayout::default();
    layout.add(&[], Entry::action("paleta")).unwrap();
    layout.set_hidden(&[0], true).unwrap();
    assert!(!layout.is_factory());
    layout.reset();
    assert!(layout.is_factory());
    assert_eq!(layout.bar(|_| true), factory());
    // Lo mismo si la disposición vuelve a quedar como la de fábrica.
    layout.add(&[], Entry::separator()).unwrap();
    layout.remove(&[11]).unwrap();
    assert!(layout.is_factory());
}

#[test]
fn group_names_and_icons_are_cleaned() {
    let mut layout = MenuLayout::default();
    let long = "x".repeat(MAX_NAME + 20);
    let path = layout
        .add(&[], Entry::group("  Con\u{7}fig \n", " ⚙ ", vec![]))
        .unwrap();
    let group = layout.entries()[11].as_group().unwrap().clone();
    assert_eq!(group.name, "Config");
    assert_eq!(group.icon, "⚙");
    layout.rename_group(&path, &long, "").unwrap();
    let group = layout.entries()[11].as_group().unwrap().clone();
    assert_eq!(group.name.chars().count(), MAX_NAME);
    assert_eq!(group.title(), group.name);
    assert_eq!(
        layout.rename_group(&[0], "No es un grupo", ""),
        Err(Refusal::Gone)
    );
}

#[test]
fn the_layout_is_saved_with_spanish_names_and_read_back() {
    let mut layout = MenuLayout::default();
    let group = layout
        .add(&[], Entry::group("Configuraciones", "⚙", vec![]))
        .unwrap();
    layout.move_entry(&[8], &group, 0).unwrap();
    layout.add(&[10], Entry::separator()).unwrap();
    layout.add(&[10], Entry::action("bloquear_baul")).unwrap();
    layout.set_hidden(&[3], true).unwrap();
    let saved = serde_json::to_value(&layout).unwrap();
    let elements = saved["elementos"].as_array().unwrap();
    assert_eq!(elements[0], json!({"tipo": "boton", "id": "sesion"}));
    assert_eq!(
        elements[3],
        json!({"tipo": "boton", "id": "claves", "oculto": true})
    );
    assert_eq!(
        elements[10],
        json!({"tipo": "grupo", "nombre": "Configuraciones", "icono": "⚙", "elementos": [
            {"tipo": "boton", "id": "temas"},
            {"tipo": "separador"},
            {"tipo": "accion", "id": "bloquear_baul"},
        ]})
    );
    let read: MenuLayout = serde_json::from_value(saved).unwrap();
    assert_eq!(read, layout);
    // La de fábrica se guarda sin elementos.
    assert_eq!(
        serde_json::to_value(MenuLayout::default()).unwrap(),
        json!({"elementos": []})
    );
}

#[test]
fn a_layout_from_a_newer_version_keeps_what_it_does_not_know() {
    let future = json!({
        "elementos": [
            {"tipo": "boton", "id": "sesion"},
            {"tipo": "accion", "id": "acerca_de"},
            {"tipo": "widget", "reloj": true},
            {"tipo": "boton", "id": "radar"},
        ],
        "version": 3,
        "compacta": {"si": true},
    });
    let layout: MenuLayout = serde_json::from_value(future.clone()).unwrap();
    assert!(!layout.is_factory());
    // Se pinta lo que se conoce…
    let bar = layout.bar(|_| false);
    assert_eq!(ids(&bar)[..2], ["sesion", "carpeta"]);
    assert_eq!(bar.len(), 11);
    // …y al guardarla no se pierde nada de lo demás.
    let saved = serde_json::to_value(&layout).unwrap();
    assert_eq!(saved["version"], 3);
    assert_eq!(saved["compacta"], json!({"si": true}));
    assert_eq!(saved["elementos"], future["elementos"]);
}

#[test]
fn damaged_layouts_do_not_break_anything() {
    for broken in [
        json!(null),
        json!(42),
        json!("barra"),
        json!([1, 2, 3]),
        json!({"elementos": "no"}),
        json!({"elementos": [1, "dos", null, [], {}]}),
        json!({"elementos": [
            {"tipo": "boton"},
            {"tipo": "boton", "id": 7},
            {"tipo": "boton", "id": "Con Mayúsculas"},
            {"tipo": "accion", "id": ""},
            {"tipo": "grupo"},
            {"tipo": "grupo", "nombre": 5, "icono": [], "elementos": {}},
            {"tipo": "separador", "oculto": "sí"},
        ]}),
    ] {
        let layout: MenuLayout = serde_json::from_value(broken.clone()).unwrap();
        let bar = layout.bar(|_| true);
        for builtin in Builtin::ALL {
            assert!(contains(&bar, builtin), "{broken}: falta {builtin:?}");
        }
    }
    // Grupos sin fin: lo que pasa de MAX_DEPTH sube de nivel.
    let mut deep = json!({"tipo": "boton", "id": "temas"});
    for level in 0..50 {
        deep = json!({"tipo": "grupo", "nombre": format!("g{level}"), "elementos": [deep]});
    }
    let layout = MenuLayout::from_json(&json!({"elementos": [deep]}));
    let entries = layout.entries();
    let depth = |items: &[Entry]| items.iter().map(Entry::group_levels).max().unwrap_or(0);
    assert_eq!(depth(&entries), MAX_DEPTH);
    assert!(contains(&entries, Builtin::Themes));
    // Muchísimos elementos: se queda en el tope.
    let many: Vec<Value> = (0..5000)
        .map(|_| json!({"tipo": "accion", "id": "paleta"}))
        .collect();
    let layout = MenuLayout::from_json(&json!({ "elementos": many }));
    assert!(count(&layout.entries()) <= MAX_ENTRIES + Builtin::ALL.len());
    // Elementos desconocidos desmesurados: no se conservan.
    let huge = json!({"elementos": [{"tipo": "x", "relleno": "a".repeat(MAX_UNKNOWN)}]});
    assert!(MenuLayout::from_json(&huge).is_factory());
    // Y nada de esto estropea los demás ajustes.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(
        &path,
        r#"{"tema": "Nord", "barra_superior": [1, {"x": 2}]}"#,
    )
    .unwrap();
    let settings = crate::theme::Settings::load(&path);
    assert_eq!(settings.theme, "Nord");
    assert!(settings.top_bar.is_factory());
}

#[test]
fn old_settings_without_a_layout_get_the_factory_bar() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, r#"{"tema": "Nord"}"#).unwrap();
    assert!(crate::theme::Settings::load(&path).top_bar.is_factory());
}
