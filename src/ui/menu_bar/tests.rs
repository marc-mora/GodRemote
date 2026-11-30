use std::collections::HashSet;

use super::*;

#[test]
fn every_action_has_its_own_name() {
    let all = actions();
    assert_eq!(all.len(), COMMANDS.len() + 1);
    let mut ids = HashSet::new();
    for info in &all {
        assert!(ids.insert(info.id), "nombre repetido: {}", info.id);
        assert_eq!(action(info.id), Some(*info));
        // Lo que se guarda: minúsculas, números y guiones bajos.
        assert!(
            info.id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
            "{}",
            info.id
        );
        // Las que tienen atajo se llaman como en el mapa de teclas.
        if let Some(key) = info.shortcut() {
            assert_eq!(info.id, key.id());
        }
    }
    let commands: HashSet<_> = COMMANDS.iter().map(|c| format!("{c:?}")).collect();
    assert_eq!(commands.len(), COMMANDS.len(), "orden repetida en COMMANDS");
    assert_eq!(action("no_existe"), None);
}

#[test]
fn the_icons_are_in_the_fonts() {
    let ctx = egui::Context::default();
    let mut missing = vec![];
    let mut output = ctx.run_ui(Default::default(), |ui| {
        let font = egui::TextStyle::Button.resolve(ui.style());
        let mut check = |text: &str| {
            if !ui.ctx().fonts_mut(|f| f.has_glyphs(&font, text)) {
                missing.push(text.to_string());
            }
        };
        for info in actions() {
            check(info.icon);
        }
        for builtin in Builtin::ALL {
            check(builtin.label().split(' ').next().unwrap());
        }
        for icon in super::super::menu_editor::ICONS {
            check(icon);
        }
        // La flecha de los grupos dentro de grupos (en «Meter en»).
        check("➡");
    });
    output.textures_delta.clear();
    assert!(missing.is_empty(), "sin glifo en la letra: {missing:?}");
}
