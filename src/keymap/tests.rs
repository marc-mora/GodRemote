use super::*;

fn press(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

const CTRL_SHIFT: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: true,
    mac_cmd: false,
    command: true,
};

fn s(text: &str) -> Shortcut {
    Shortcut::parse(text).unwrap_or_else(|| panic!("{text}"))
}

#[test]
fn factory_shortcuts_are_the_ones_of_before() {
    let keymap = Keymap::default();
    for (text, action) in [
        ("Ctrl+Shift+P", Action::Palette),
        ("Ctrl+Tab", Action::NextTab),
        ("Ctrl+PageDown", Action::NextTab),
        ("Ctrl+Shift+Tab", Action::PreviousTab),
        ("Ctrl+PageUp", Action::PreviousTab),
        ("Ctrl+Shift+T", Action::NewTerminal),
        // Reabrir la pestaña cerrada no va en Ctrl+Mayús+T, como en los
        // navegadores, para no quitarle el sitio al terminal local.
        ("Ctrl+Shift+Z", Action::ReopenTab),
        ("Ctrl+Shift+W", Action::CloseTab),
        ("Ctrl+Shift+F", Action::Search),
        ("Ctrl+Shift+Up", Action::PreviousPrompt),
        ("Ctrl+Shift+Down", Action::NextPrompt),
        ("Ctrl+Shift+C", Action::Copy),
        ("Ctrl+Insert", Action::Copy),
        ("Ctrl+Shift+V", Action::Paste),
        ("Shift+Insert", Action::Paste),
        ("Ctrl+Shift+N", Action::Console),
    ] {
        assert_eq!(keymap.action(&s(text)), Some(action), "{text}");
    }
    // Copiar y pegar, además, con lo de cada sistema.
    let (copy, paste) = if cfg!(target_os = "macos") {
        ("Cmd+C", "Cmd+V")
    } else {
        ("Ctrl+C", "Ctrl+V")
    };
    assert_eq!(keymap.action(&s(copy)), Some(Action::Copy));
    assert_eq!(keymap.action(&s(paste)), Some(Action::Paste));
    // Las de la shell siguen libres.
    for text in ["Ctrl+W", "Ctrl+T", "Ctrl+R", "Alt+B", "Ctrl+Shift+K"] {
        assert_eq!(keymap.action(&s(text)), None, "{text}");
    }
    // Ninguna combinación de fábrica le quita nada al terminal, salvo
    // Ctrl+V, que pega desde siempre.
    for action in Action::ALL {
        for shortcut in action.defaults() {
            assert!(check_keys(action, &shortcut).is_ok(), "{shortcut}");
            let pastes = action == Action::Paste && shortcut == s("Ctrl+V");
            assert_eq!(warning(action, &shortcut).is_some(), pastes, "{shortcut}");
        }
    }
    assert_eq!(keymap.label(Action::NextTab), "Ctrl+Tab · Ctrl+AvPág");
    assert_eq!(keymap.first(Action::CloseTab), "Ctrl+Mayús+W");
    assert_eq!(
        keymap.with_shortcut("Buscar", Action::Search),
        "Buscar (Ctrl+Mayús+F)"
    );
}

#[test]
fn app_shortcuts_are_taken_from_the_events() {
    let keymap = Keymap::default();
    let mut events = vec![press(Key::A, Modifiers::NONE), press(Key::Tab, CTRL_SHIFT)];
    assert_eq!(
        keymap.take_app_action(&mut events),
        Some(Action::PreviousTab)
    );
    // La pulsación del atajo ya no está; lo demás sigue.
    assert_eq!(events.len(), 1);
    assert_eq!(keymap.take_app_action(&mut events), None);
    // Ctrl+W y Ctrl+T a secas son de la shell.
    let mut events = vec![
        press(Key::W, Modifiers::CTRL),
        press(Key::T, Modifiers::CTRL),
    ];
    assert_eq!(keymap.take_app_action(&mut events), None);
    assert_eq!(events.len(), 2);
    let mut events = vec![press(Key::W, CTRL_SHIFT)];
    assert_eq!(keymap.take_app_action(&mut events), Some(Action::CloseTab));
    // Las del terminal no se retiran aquí: las atiende él, y solo con el
    // foco puesto en él.
    let mut events = vec![press(Key::C, CTRL_SHIFT), press(Key::F, CTRL_SHIFT)];
    assert_eq!(keymap.take_app_action(&mut events), None);
    assert_eq!(events.len(), 2);
}

#[test]
fn chosen_shortcuts_replace_the_factory_ones() {
    let mut settings = KeyboardSettings::default();
    // Cerrar la pestaña con Ctrl+W, como en los navegadores.
    settings.set(Action::CloseTab, vec![s("Ctrl+W")]);
    let keymap = Keymap::new(&settings);
    assert_eq!(keymap.action(&s("Ctrl+W")), Some(Action::CloseTab));
    assert_eq!(keymap.action(&s("Ctrl+Shift+W")), None);
    let mut events = vec![press(Key::W, Modifiers::CTRL)];
    assert_eq!(keymap.take_app_action(&mut events), Some(Action::CloseTab));
    assert!(events.is_empty());
    assert!(!settings.is_default(Action::CloseTab));
    assert!(settings.is_default(Action::Palette));
    // Varias por acción, en su orden.
    settings.set(Action::CloseTab, vec![s("Ctrl+W"), s("Ctrl+F4")]);
    assert_eq!(
        Keymap::new(&settings).label(Action::CloseTab),
        "Ctrl+W · Ctrl+F4"
    );
    // Sin ninguna: la acción no tiene atajo, y eso también se guarda.
    settings.set(Action::Palette, vec![]);
    assert_eq!(Keymap::new(&settings).label(Action::Palette), "");
    assert_eq!(settings.custom.get("paleta"), Some(&vec![]));
    // Volver a las de fábrica deja de guardarlas (una versión nueva puede
    // cambiarlas a quien no las haya tocado).
    settings.set(Action::Palette, Action::Palette.defaults());
    assert!(!settings.custom.contains_key("paleta"));
    settings.reset_all();
    assert!(settings.custom.is_empty());
    assert_eq!(Keymap::new(&settings), Keymap::default());
}

#[test]
fn keyboard_settings_are_saved_and_old_files_still_load() {
    let mut settings = KeyboardSettings {
        right_click_paste: true,
        ..Default::default()
    };
    settings.set(Action::CloseTab, vec![s("Ctrl+W")]);
    let json = serde_json::to_string(&settings).unwrap();
    assert!(json.contains(r#""cerrar_pestana":["Ctrl+W"]"#), "{json}");
    assert!(json.contains(r#""boton_derecho_pega":true"#), "{json}");
    assert!(json.contains(r#""copiar_al_seleccionar":false"#), "{json}");
    let back: KeyboardSettings = serde_json::from_str(&json).unwrap();
    assert_eq!(back, settings);

    // Lo que no se entiende se descarta sin perder lo demás; lo de
    // acciones que esta versión no conoce se conserva para otras.
    let odd: KeyboardSettings = serde_json::from_str(
        r#"{"atajos": {
            "cerrar_pestana": ["Ctrl+W", "Hiper+Q", "A", 5, "Ctrl+W"],
            "paleta": "mal",
            "de_una_version_futura": ["Ctrl+K"]
        }, "copiar_al_seleccionar": true}"#,
    )
    .unwrap();
    assert_eq!(odd.shortcuts(Action::CloseTab), vec![s("Ctrl+W")]);
    assert_eq!(odd.shortcuts(Action::Palette), Action::Palette.defaults());
    assert!(odd.copy_on_select);
    let again: KeyboardSettings =
        serde_json::from_str(&serde_json::to_string(&odd).unwrap()).unwrap();
    assert!(again.custom.contains_key("de_una_version_futura"));
    let mut reset = again.clone();
    reset.reset_all();
    assert_eq!(reset.custom.len(), 1);
    // Aunque toda la lista esté rota.
    let broken: KeyboardSettings = serde_json::from_str(r#"{"atajos": 7}"#).unwrap();
    assert!(broken.custom.is_empty());
    // Una combinación que no vale para su acción (Ctrl+V solo puede pegar
    // o copiar), escrita a mano, se ignora.
    let mut wrong = KeyboardSettings::default();
    wrong
        .custom
        .insert("paleta".into(), vec!["Ctrl+V".into(), "Ctrl+Alt+P".into()]);
    assert_eq!(wrong.shortcuts(Action::Palette), vec![s("Ctrl+Alt+P")]);

    // Ajustes de antes (sin «teclado»): los atajos de siempre, y el
    // interruptor general sigue mandando.
    let old: crate::theme::Settings = serde_json::from_str(r#"{"atajos": false}"#).unwrap();
    assert!(!old.app_shortcuts);
    assert_eq!(old.keyboard, KeyboardSettings::default());
    assert_eq!(Keymap::new(&old.keyboard), Keymap::default());
}

#[test]
fn clashes_are_refused_and_terminal_keys_warned() {
    let settings = KeyboardSettings::default();
    let snippets = vec![(s("Ctrl+Alt+D"), "desplegar".to_string())];
    let check = |action, text| check_assign(action, &s(text), &settings, &snippets);

    // Ya la tiene otra acción, o un snippet.
    let e = check(Action::CloseTab, "Ctrl+Shift+P").unwrap_err();
    assert!(e.contains("Abrir la paleta de órdenes"), "{e}");
    let e = check(Action::CloseTab, "Ctrl+Alt+D").unwrap_err();
    assert!(e.contains("desplegar"), "{e}");
    // Lo que el sistema convierte en copiar y pegar solo vale para eso.
    for text in [
        "Ctrl+V",
        "Ctrl+C",
        "Ctrl+X",
        "Cmd+V",
        "Shift+Insert",
        "Ctrl+Insert",
    ] {
        let e = check(Action::NewTerminal, text).unwrap_err();
        assert!(e.contains("copiar, pegar y cortar"), "{text}: {e}");
    }
    // Una tecla sola (o con Mayús) ya no se podría escribir.
    assert!(check(Action::Search, "A").is_err());
    assert!(check(Action::Search, "Shift+A").is_err());
    assert!(check(Action::Search, "Enter").is_err());
    assert!(check(Action::Search, "Ctrl+ShiftLeft").is_err());

    // Libres y sin aviso.
    assert_eq!(check(Action::CloseTab, "Ctrl+Alt+W"), Ok(None));
    assert_eq!(check(Action::CloseTab, "Ctrl+Shift+W"), Ok(None));
    assert_eq!(check(Action::Copy, "Ctrl+Shift+C"), Ok(None));
    assert_eq!(check(Action::NextTab, "Ctrl+9"), Ok(None));
    // Copiar con Ctrl+C no le quita nada al terminal: sin selección le llega.
    if !cfg!(target_os = "macos") {
        assert_eq!(check(Action::Copy, "Ctrl+C"), Ok(None));
    }

    // Las que usa el terminal se aceptan, avisando de que ya no le llegan.
    let w = check(Action::CloseTab, "Ctrl+W").unwrap().unwrap();
    assert!(w.contains("borrar la palabra anterior"), "{w}");
    assert!(w.contains("escritorios remotos"), "{w}");
    let w = check(Action::Search, "F3").unwrap().unwrap();
    assert!(w.contains("mc"), "{w}");
    // (Las del terminal no actúan en los escritorios remotos.)
    assert!(!w.contains("escritorios remotos"), "{w}");
    let w = check(Action::Paste, "Ctrl+V").unwrap().unwrap();
    assert!(w.contains("tal cual"), "{w}");
    for text in ["Alt+F", "Ctrl+Left", "Shift+PageUp", "Ctrl+D"] {
        assert!(
            check(Action::Palette, text).unwrap().is_some(),
            "{text} debería avisar"
        );
    }
}

#[test]
fn snippets_cannot_take_assigned_shortcuts() {
    let keymap = Keymap::default();
    let e = keymap.reserved(&s("Ctrl+Shift+P")).unwrap();
    assert!(e.contains("paleta"), "{e}");
    assert!(keymap.reserved(&s("Ctrl+Tab")).is_some());
    let e = keymap.reserved(&s("Ctrl+Shift+F")).unwrap();
    assert!(e.contains("buscar en el terminal"), "{e}");
    let e = keymap.reserved(&s("Ctrl+Shift+Down")).unwrap();
    assert!(e.contains("saltar entre las órdenes"), "{e}");
    let e = keymap.reserved(&s("Ctrl+Shift+V")).unwrap();
    assert!(e.contains("pegar"), "{e}");
    assert_eq!(keymap.reserved(&s("Ctrl+Alt+P")), None);

    // Con el mapa real, no con una lista fija.
    let mut settings = KeyboardSettings::default();
    settings.set(Action::CloseTab, vec![s("Ctrl+W")]);
    let keymap = Keymap::new(&settings);
    let e = keymap.reserved(&s("Ctrl+W")).unwrap();
    assert!(e.contains("cerrar la pestaña"), "{e}");
    assert_eq!(keymap.reserved(&s("Ctrl+Shift+W")), None);
}

/// Una acción nueva no le quita su combinación a la que el usuario ya
/// hubiera elegido con ella.
#[test]
fn a_new_factory_shortcut_respects_the_chosen_ones() {
    for action in Action::ALL.into_iter().filter(|a| *a != Action::Console) {
        let mut settings = KeyboardSettings::default();
        settings.set(action, vec![s("Ctrl+Shift+N")]);
        let keymap = Keymap::new(&settings);
        assert_eq!(keymap.action(&s("Ctrl+Shift+N")), Some(action));
        assert_eq!(keymap.first(Action::Console), "", "{action:?}");
    }
}

#[test]
fn a_shortcut_in_two_actions_belongs_to_the_first() {
    // Un fichero editado a mano o traído por la sincronización.
    let mut settings = KeyboardSettings::default();
    settings
        .custom
        .insert("cerrar_pestana".into(), vec!["Ctrl+Alt+K".into()]);
    settings
        .custom
        .insert("paleta".into(), vec!["Ctrl+Alt+K".into()]);
    let keymap = Keymap::new(&settings);
    assert_eq!(keymap.action(&s("Ctrl+Alt+K")), Some(Action::Palette));
    assert_eq!(keymap.label(Action::CloseTab), "");
    assert_eq!(
        settings.owner(&s("Ctrl+Alt+K"), Action::CloseTab),
        Some(Action::Palette)
    );
}

#[test]
fn clipboard_events_tell_their_combination() {
    let combos = |event: &Event, modifiers| clipboard_combos(event, modifiers, false);
    let paste = Event::Paste("x".into());
    let mut ctrl_c = vec![s("Ctrl+C")];
    if cfg!(windows) {
        // Ctrl+Insert llega igual.
        ctrl_c.push(s("Ctrl+Insert"));
    }
    assert_eq!(combos(&Event::Copy, Modifiers::CTRL), ctrl_c);
    assert_eq!(combos(&paste, Modifiers::CTRL), vec![s("Ctrl+V")]);
    assert_eq!(combos(&Event::Cut, Modifiers::CTRL), vec![s("Ctrl+X")]);
    // macOS: con Comando.
    assert_eq!(combos(&paste, Modifiers::MAC_CMD), vec![s("Cmd+V")]);
    // Windows: Mayús+Insert pega y Mayús+Supr corta.
    assert_eq!(combos(&paste, Modifiers::SHIFT), vec![s("Shift+Insert")]);
    assert_eq!(
        combos(&Event::Cut, Modifiers::SHIFT),
        vec![s("Shift+Delete")]
    );
    // Si los modificadores no dicen nada (un fotograma lento que junta
    // pulsar y soltar Ctrl, las teclas propias de copiar y pegar), la del
    // sistema.
    let system = |letter| {
        if cfg!(target_os = "macos") {
            Shortcut::new(letter, Modifiers::MAC_CMD)
        } else {
            Shortcut::new(letter, Modifiers::CTRL)
        }
    };
    assert_eq!(combos(&Event::Copy, Modifiers::NONE), vec![system(Key::C)]);
    assert_eq!(combos(&Event::Copy, Modifiers::SHIFT), vec![system(Key::C)]);
    assert_eq!(combos(&paste, Modifiers::ALT), vec![system(Key::V)]);
    assert_eq!(combos(&Event::Cut, CTRL_SHIFT), vec![system(Key::X)]);
    assert!(combos(&Event::Text("c".into()), Modifiers::CTRL).is_empty());
    assert!(is_control_key(&s("Ctrl+C")));
    assert!(!is_control_key(&s("Ctrl+Shift+C")));
    assert!(!is_control_key(&s("Ctrl+Insert")));
    assert!(!is_control_key(&s("Cmd+C")));
}

#[test]
fn applying_the_same_settings_keeps_the_keymap() {
    // (Solo con los de fábrica: el mapa en vigor es de todo el programa y
    // las pruebas corren a la vez.)
    apply(&KeyboardSettings::default());
    let first = current();
    apply(&KeyboardSettings::default());
    assert!(Arc::ptr_eq(&first, &current()));
    assert_eq!(*first, Keymap::default());
}

#[test]
fn the_right_ctrl_can_have_its_own_shortcuts() {
    let right_w = Shortcut::pressed(Key::W, Modifiers::CTRL, true);
    // Se guarda, se lee y se enseña.
    assert_eq!(right_w.to_storage(), "RightCtrl+W");
    assert_eq!(right_w.to_string(), "Ctrl derecho+W");
    for text in ["RightCtrl+W", "Ctrl derecho + w", "ControlRight+W"] {
        assert_eq!(Shortcut::parse(text), Some(right_w), "{text}");
    }
    assert_ne!(right_w, s("Ctrl+W"));
    assert_eq!(right_w.either_ctrl(), s("Ctrl+W"));
    // Sin Ctrl no hay Ctrl derecho.
    assert!(!Shortcut::pressed(Key::W, Modifiers::ALT, true).right_ctrl);

    // Cerrar la pestaña con el Ctrl derecho+W: con el izquierdo, Ctrl+W
    // sigue siendo de la shell, así que no hay aviso.
    let mut settings = KeyboardSettings::default();
    assert_eq!(
        check_assign(Action::CloseTab, &right_w, &settings, &[]),
        Ok(None)
    );
    settings.set(Action::CloseTab, vec![right_w]);
    let keymap = Keymap::new(&settings);
    let ctrl_key = |key: Key, pressed| Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: Modifiers::CTRL,
    };
    let mut events = vec![
        ctrl_key(Key::ControlRight, true),
        press(Key::W, Modifiers::CTRL),
    ];
    assert_eq!(keymap.take_app_action(&mut events), Some(Action::CloseTab));
    let mut events = vec![
        ctrl_key(Key::ControlLeft, true),
        press(Key::W, Modifiers::CTRL),
    ];
    assert_eq!(keymap.take_app_action(&mut events), None);
    assert_eq!(events.len(), 2);
    // Soltado el derecho antes, en el mismo fotograma, la W ya no es suya.
    let mut events = vec![
        ctrl_key(Key::ControlRight, true),
        ctrl_key(Key::ControlRight, false),
        ctrl_key(Key::ControlLeft, true),
        press(Key::W, Modifiers::CTRL),
    ];
    assert_eq!(keymap.take_app_action(&mut events), None);
    let action = |right| {
        keymap
            .lookup(Key::W, Modifiers::CTRL, right)
            .map(|(_, a)| a)
    };
    assert_eq!(action(true), Some(Action::CloseTab));
    assert_eq!(action(false), None);

    // Una de Ctrl a secas vale con los dos, pero la del derecho va antes.
    settings.set(Action::Palette, vec![s("Ctrl+W")]);
    let keymap = Keymap::new(&settings);
    let action = |right| {
        keymap
            .lookup(Key::W, Modifiers::CTRL, right)
            .map(|(_, a)| a)
    };
    assert_eq!(action(true), Some(Action::CloseTab));
    assert_eq!(action(false), Some(Action::Palette));
    let mut events = vec![
        ctrl_key(Key::ControlRight, true),
        press(Key::W, Modifiers::CTRL),
    ];
    assert_eq!(keymap.take_app_action(&mut events), Some(Action::CloseTab));

    // Copiar y pegar convertidos por el sistema, también con el derecho.
    let mut combos = vec![
        Shortcut::pressed(Key::C, Modifiers::CTRL, true),
        s("Ctrl+C"),
    ];
    if cfg!(windows) {
        combos.push(s("Ctrl+Insert"));
    }
    assert_eq!(
        clipboard_combos(&Event::Copy, Modifiers::CTRL, true),
        combos
    );

    // Cómo se sigue el Ctrl derecho de un evento a otro.
    assert!(right_ctrl_after(&ctrl_key(Key::ControlRight, true), false));
    assert!(!right_ctrl_after(&ctrl_key(Key::ControlRight, false), true));
    assert!(right_ctrl_after(&ctrl_key(Key::ControlLeft, true), true));
    assert!(right_ctrl_after(&press(Key::W, Modifiers::CTRL), true));
    assert!(!right_ctrl_after(&press(Key::W, Modifiers::NONE), true));
    assert!(!right_ctrl_after(
        &Event::ModifiersChanged(Modifiers::NONE),
        true
    ));
    assert!(!right_ctrl_after(&Event::WindowFocused(false), true));
}

#[test]
fn option_shortcuts_are_warned_about_on_macos() {
    let mac = AltKeys {
        system: System::Mac,
        option: OptionKey::Characters,
    };
    let other = AltKeys {
        system: System::Other,
        option: OptionKey::Characters,
    };
    let meta = AltKeys {
        system: System::Mac,
        option: OptionKey::Meta,
    };
    // Alt+número para cambiar de pestaña: en macOS, Opción+2 escribe @.
    let warned = warning_with(mac, Action::NextTab, &s("Alt+2")).unwrap();
    assert!(
        warned.contains("Alt+2") && warned.contains("macOS"),
        "{warned}"
    );
    assert!(warning_with(other, Action::NextTab, &s("Alt+2")).is_none());
    assert!(warning_with(meta, Action::NextTab, &s("Alt+2")).is_none());
    // Alt+letra: en macOS, lo mismo; fuera, el aviso de siempre (bash).
    let warned = warning_with(mac, Action::Search, &s("Alt+F")).unwrap();
    assert!(warned.contains("macOS"), "{warned}");
    let warned = warning_with(other, Action::Search, &s("Alt+F")).unwrap();
    assert!(!warned.contains("macOS"), "{warned}");
    // Con Ctrl o Comando, o una tecla que no escribe, no.
    for text in ["Ctrl+Alt+2", "Alt+F4", "Cmd+Alt+T"] {
        let warned = warning_with(mac, Action::NextTab, &s(text));
        assert!(!warned.is_some_and(|w| w.contains("macOS")), "{text}");
    }
}
