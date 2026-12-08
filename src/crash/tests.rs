use super::*;

fn crash(message: &str) -> Crash {
    Crash {
        when: "2026-12-08 12:34:56 +0100".into(),
        thread: "main".into(),
        message: message.into(),
        location: Some("src/ui/mod.rs:120:5".into()),
        backtrace: Some("   0: godremote::ui::App::ui\n   1: eframe::run\n".into()),
    }
}

#[test]
fn the_report_says_what_happened_and_nothing_more() {
    let text = crash("index out of bounds: the len is 2 but the index is 7").text();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "GodRemote: informe de fallo");
    assert_eq!(lines[1], "Fecha: 2026-12-08 12:34:56 +0100");
    assert!(
        lines[2].starts_with(&format!("Versión: {} (Edición ", env!("CARGO_PKG_VERSION"))),
        "{}",
        lines[2]
    );
    assert!(lines[3].starts_with("Sistema: "), "{}", lines[3]);
    assert_eq!(lines[4], "Hilo: main");
    assert_eq!(
        lines[5],
        "Mensaje: index out of bounds: the len is 2 but the index is 7"
    );
    assert_eq!(lines[6], "Lugar: src/ui/mod.rs:120:5");
    assert_eq!(lines[7], "Traza:");
    assert!(text.contains("godremote::ui::App::ui"));
    assert!(
        text.ends_with(
            "Este informe se queda en tu equipo: GodRemote no lo envía a ninguna parte.\n"
        ),
        "{text}"
    );
    // Sin traza ni lugar se cuenta lo demás igual.
    let plain = Crash {
        location: None,
        backtrace: None,
        ..crash("algo")
    };
    let text = plain.text();
    assert!(
        !text.contains("Lugar:") && !text.contains("Traza:"),
        "{text}"
    );
}

#[test]
fn personal_paths_do_not_reach_the_report() {
    let home = crate::paths::home_dir().to_string_lossy().to_string();
    let data = crate::paths::data_dir().to_string_lossy().to_string();
    let message = format!("no se pudo leer {data}/vault.json ni {home}/secreto.txt");
    let clean = redact(&message);
    assert!(!clean.contains(&home), "{clean}");
    assert!(clean.contains("~/secreto.txt"), "{clean}");
    assert!(clean.contains("<datos>/vault.json"), "{clean}");
}

#[test]
fn a_huge_message_is_cut_down() {
    let long = "x".repeat(10_000);
    let short = shorten(&long, MAX_MESSAGE);
    assert_eq!(short.chars().count(), MAX_MESSAGE + 1);
    assert!(short.ends_with('…'));
    // Y el informe entero tiene un tope.
    let text = crash(&long).text();
    assert!(text.chars().count() <= MAX_REPORT + 1, "{}", text.len());
    // Recortar no parte un carácter por la mitad.
    assert_eq!(shorten("ñññññ", 2), "ññ…");
    assert_eq!(shorten("corto", 50), "corto");
}

#[test]
fn a_long_trace_is_cut_down() {
    let lines: String = (0..200).map(|n| format!("  {n}: funcion_{n}\n")).collect();
    let cut = trace(&lines).unwrap();
    assert_eq!(cut.lines().count(), MAX_TRACE_LINES + 1);
    assert!(cut.ends_with("(traza recortada)\n"), "{cut}");
    // Una traza desactivada no se guarda.
    assert_eq!(trace("disabled backtrace"), None);
    assert_eq!(trace("   "), None);
}

#[test]
fn only_our_own_files_count_as_reports() {
    assert!(is_report("fallo-20261208-123456-000.txt"));
    assert!(!is_report("vistos.json"));
    assert!(!is_report("notas.txt"));
    assert!(!is_report("fallo-../../etc/passwd.txt"));
    assert!(!is_report("fallo-20261208.txt.bak"));
}

#[test]
fn reports_are_saved_newest_first_and_the_oldest_go() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    assert!(list(dir).is_empty());
    assert!(unseen(dir).is_empty());

    // Más de los que caben: se quedan los KEEP más recientes.
    let mut saved = vec![];
    for n in 0..KEEP + 4 {
        saved.push(save(dir, &crash(&format!("fallo {n}"))).unwrap());
    }
    let names = list(dir);
    assert_eq!(names.len(), KEEP);
    assert_eq!(names[0], *saved.last().unwrap(), "el primero es el último");
    // Los primeros que se guardaron ya no están.
    for gone in &saved[..4] {
        assert!(!names.contains(gone), "{gone} debería haberse borrado");
        assert!(read(dir, gone).is_none());
    }
    // Se leen por su nombre, y solo los nuestros.
    assert!(read(dir, &names[0]).unwrap().contains("Mensaje: fallo 13"));
    assert_eq!(read(dir, "../settings.json"), None);

    // Solo para el usuario (en Unix).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.join(&names[0]))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{mode:o}");
    }
}

#[test]
fn only_the_new_ones_are_announced() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let first = save(dir, &crash("uno")).unwrap();
    assert_eq!(unseen(dir), vec![first.clone()]);
    // Vistos: ya no se avisa de ellos…
    mark_seen(dir);
    assert!(unseen(dir).is_empty());
    assert_eq!(list(dir).len(), 1, "verlos no los borra");
    // …pero sí de los que lleguen después.
    let second = save(dir, &crash("dos")).unwrap();
    assert_eq!(unseen(dir), vec![second.clone()]);
    mark_seen(dir);
    assert!(unseen(dir).is_empty());

    // Borrar uno a uno y del todo.
    assert!(remove(dir, &second));
    assert!(!remove(dir, "no-existe.txt"));
    assert_eq!(list(dir).len(), 1);
    assert_eq!(remove_all(dir), 1);
    assert!(list(dir).is_empty());
    // Sin informes no queda ni la marca de vistos.
    assert!(!dir.join(SEEN).exists());
    // Y lo que llegue después se vuelve a anunciar.
    save(dir, &crash("tres")).unwrap();
    assert_eq!(unseen(dir).len(), 1);
}

#[test]
fn a_damaged_mark_does_not_hide_the_reports() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    save(dir, &crash("uno")).unwrap();
    for bad in [
        "{",
        "{}",
        r#"{"ultimo": "../fuera.txt"}"#,
        r#"{"ultimo": 7}"#,
    ] {
        std::fs::write(dir.join(SEEN), bad).unwrap();
        assert_eq!(unseen(dir).len(), 1, "{bad}");
    }
}
