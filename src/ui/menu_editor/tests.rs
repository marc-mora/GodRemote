use super::*;

/// La barra de fábrica con Claves oculto, un grupo «Configuraciones» (con
/// Temas y el grupo «Más» dentro) en [10], un separador y una acción.
fn sample() -> MenuLayout {
    let mut layout = MenuLayout::default();
    let outer = layout
        .add(&[], Entry::group("Configuraciones", "⚙", vec![]))
        .unwrap();
    layout.move_entry(&[8], &outer, 0).unwrap(); // Temas
    layout.add(&[10], Entry::group("Más", "", vec![])).unwrap();
    layout.add(&[], Entry::separator()).unwrap();
    layout.add(&[], Entry::action("bloquear_baul")).unwrap();
    layout.set_hidden(&[3], true).unwrap();
    layout
}

#[test]
fn the_pointer_height_picks_the_spot() {
    let rect = Rect::from_min_size(pos2(0.0, 100.0), vec2(300.0, 20.0));
    let row = |kind| Row {
        path: vec![2, 1],
        rect,
        left: 18.0,
        kind,
    };
    let plain = row(RowKind::Plain);
    assert_eq!(spot_in_row(&plain, 0.2), Spot::Before(vec![2, 1]));
    assert_eq!(spot_in_row(&plain, 0.8), Spot::After(vec![2, 1]));
    let group = row(RowKind::Group);
    assert_eq!(spot_in_row(&group, 0.1), Spot::Before(vec![2, 1]));
    assert_eq!(spot_in_row(&group, 0.5), Spot::Into(vec![2, 1]));
    assert_eq!(spot_in_row(&group, 0.9), Spot::First(vec![2, 1]));
    assert_eq!(
        spot_in_row(&row(RowKind::Empty), 0.1),
        Spot::Into(vec![2, 1])
    );
}

#[test]
fn each_spot_is_a_list_and_a_position() {
    let entries = sample().entries();
    assert_eq!(Spot::Before(vec![3]).place(&entries), Some((vec![], 3)));
    assert_eq!(Spot::After(vec![3]).place(&entries), Some((vec![], 4)));
    assert_eq!(
        Spot::After(vec![10, 0]).place(&entries),
        Some((vec![10], 1))
    );
    assert_eq!(Spot::First(vec![10]).place(&entries), Some((vec![10], 0)));
    assert_eq!(Spot::Into(vec![10]).place(&entries), Some((vec![10], 2)));
    assert_eq!(
        Spot::Into(vec![10, 1]).place(&entries),
        Some((vec![10, 1], 0))
    );
    assert_eq!(Spot::End.place(&entries), Some((vec![], entries.len())));
    // Un sitio que ya no existe, o que no es un grupo.
    assert_eq!(Spot::Into(vec![0]).place(&entries), None);
    assert_eq!(Spot::Into(vec![99]).place(&entries), None);
}

#[test]
fn groups_are_offered_with_their_parents() {
    let entries = sample().entries();
    let groups = group_list(&entries);
    let titles: Vec<&str> = groups.iter().map(|(_, title)| title.as_str()).collect();
    assert_eq!(titles, ["⚙ Configuraciones", "⚙ Configuraciones ➡ Más"]);
    assert_eq!(groups[1].0, [10, 1]);
}

#[test]
fn the_editor_draws_every_kind_of_entry() {
    let mut layout = sample();
    // Y algo de una versión más nueva.
    let mut json = serde_json::to_value(&layout).unwrap();
    json["elementos"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"tipo": "reloj"}));
    layout = serde_json::from_value(json).unwrap();
    let before = layout.clone();
    let mut editor = MenuEditor::default();
    let ctx = egui::Context::default();
    for frame in 0..3 {
        if frame == 1 {
            editor.form = Some(GroupForm {
                path: Some(vec![10]),
                name: "Configuraciones".into(),
                icon: "⚙".into(),
                focus: true,
            });
            editor.search = Some(("baúl".into(), false));
        }
        let mut output = ctx.run_ui(Default::default(), |ui| {
            editor.editor(ui, &mut layout);
        });
        output.textures_delta.clear();
    }
    // Pintarlo no cambia nada.
    assert_eq!(layout, before);
    assert_eq!(layout.entries().len(), 14);
    assert!(editor.message.is_none());
}
