use super::*;

fn notifier(settings: SystemNotices, focused: bool) -> Notifier {
    let mut notifier = Notifier::default();
    notifier.configure(&settings, focused);
    notifier
}

#[test]
fn the_factory_settings_only_warn_without_the_focus() {
    let settings = SystemNotices::default();
    assert!(settings.enabled && settings.only_unfocused);
    assert!(Event::ALL.iter().all(|event| settings.wants(*event)));

    let now = Instant::now();
    // Con la ventana delante no se molesta.
    let mut focused = notifier(settings.clone(), true);
    assert!(!focused.accepts(Event::CommandDone, "a", now));
    // Detrás de otra ventana, sí.
    let mut hidden = notifier(settings.clone(), false);
    assert!(hidden.accepts(Event::CommandDone, "a", now));

    // Con «solo sin foco» apagado avisa también estando delante.
    let always = SystemNotices {
        only_unfocused: false,
        ..settings
    };
    let mut always = notifier(always, true);
    assert!(always.accepts(Event::CommandDone, "a", now));
}

#[test]
fn switched_off_nothing_goes_out() {
    let now = Instant::now();
    let off = SystemNotices {
        enabled: false,
        ..Default::default()
    };
    let mut off = notifier(off, false);
    for event in Event::ALL {
        assert!(!off.accepts(event, "a", now), "{event:?}");
    }

    // Y cada suceso se puede apagar por su cuenta.
    let only_commands = SystemNotices {
        trigger: false,
        check_failed: false,
        transfer_done: false,
        disconnected: false,
        ..Default::default()
    };
    let mut only = notifier(only_commands, false);
    assert!(only.accepts(Event::CommandDone, "a", now));
    assert!(!only.accepts(Event::Trigger, "b", now));
    assert!(!only.accepts(Event::Disconnected, "c", now));
}

#[test]
fn the_same_notice_is_given_once() {
    let mut notifier = notifier(SystemNotices::default(), false);
    let start = Instant::now();
    assert!(notifier.accepts(Event::CommandDone, "web-01: lista", start));
    // Diez iguales seguidos: uno.
    for n in 1..10 {
        let now = start + Duration::from_secs(n);
        assert!(
            !notifier.accepts(Event::CommandDone, "web-01: lista", now),
            "repetido {n}"
        );
    }
    assert_eq!(notifier.silenced(), 9);
    // Otro texto sí sale.
    assert!(notifier.accepts(Event::CommandDone, "web-02: lista", start));
    // Pasado un rato, el primero vuelve a valer.
    assert!(notifier.accepts(Event::CommandDone, "web-01: lista", start + SAME_AGAIN));
}

#[test]
fn a_burst_does_not_fill_the_desktop() {
    let mut notifier = notifier(SystemNotices::default(), false);
    let start = Instant::now();
    for n in 0..MAX_IN_WINDOW {
        let now = start + Duration::from_millis(n as u64);
        assert!(
            notifier.accepts(Event::Trigger, &format!("aviso {n}"), now),
            "{n}"
        );
    }
    // A partir del tope se callan, aunque sean distintos.
    for n in MAX_IN_WINDOW..MAX_IN_WINDOW + 5 {
        let now = start + Duration::from_millis(n as u64);
        assert!(
            !notifier.accepts(Event::Trigger, &format!("aviso {n}"), now),
            "{n}"
        );
    }
    assert_eq!(notifier.silenced(), 5);
    // Pasada la ventana de tiempo, otra vez.
    assert!(notifier.accepts(Event::Trigger, "otro más", start + WINDOW));
}

#[test]
fn the_text_that_leaves_is_one_short_line() {
    // Saltos de línea y tabuladores, un solo espacio.
    assert_eq!(
        clean("web-01:\n  la orden\tha terminado", 100),
        "web-01: la orden ha terminado"
    );
    // Nada de marcado: algunos escritorios lo interpretan.
    assert_eq!(clean("<b>ojo</b>", 100), "b ojo /b");
    // Se recorta a lo que se le diga.
    assert_eq!(clean("0123456789", 4), "0123…");
    assert_eq!(clean("mucho texto aquí", 6), "mucho…");
    // Caracteres no ASCII: se cuentan como uno.
    assert_eq!(clean("ñññññ", 3), "ñññ…");
    assert_eq!(clean("  de sobra  ", 100), "de sobra");
    assert_eq!(clean("\u{1b}]0;título\u{7}", 100), "]0;título");
}

#[test]
fn a_clicked_notice_wakes_the_window_and_says_which_tab() {
    let woken = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = woken.clone();
    install(std::sync::Arc::new(move || {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    assert_eq!(take_activation(), None, "sin pulsar, nada que hacer");
    activated(Some(7));
    assert_eq!(woken.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(take_activation(), Some(Activation { tab: Some(7) }));
    // Se recoge una sola vez.
    assert_eq!(take_activation(), None);
    // Un aviso sin pestaña solo trae la ventana al frente.
    activated(None);
    assert_eq!(take_activation(), Some(Activation { tab: None }));
}

#[test]
fn the_settings_checkboxes_point_at_their_field() {
    let mut settings = SystemNotices::default();
    for event in Event::ALL {
        *settings.wants_mut(event) = false;
        assert!(!settings.wants(event), "{event:?}");
        *settings.wants_mut(event) = true;
        assert!(settings.wants(event), "{event:?}");
    }
    // Cada casilla es la suya.
    settings.trigger = false;
    assert!(settings.command_done && !settings.trigger);
}
