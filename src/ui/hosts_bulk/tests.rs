use super::*;

/// Lo común de la ventana en las pruebas: SSH y un usuario para las líneas
/// que no lo traigan.
fn common() -> Common {
    Common {
        username: "ana".into(),
        ..Default::default()
    }
}

/// Un árbol con un equipo ya creado, para los repetidos y los saltos.
fn tree_with(session: Session) -> (Tree, Uuid) {
    let mut tree = Tree::default();
    let id = session.id;
    tree.upsert_session(None, session);
    (tree, id)
}

fn host(host: &str, user: &str, port: u16) -> Session {
    Session {
        protocol: Protocol::Ssh,
        host: host.into(),
        username: user.into(),
        port,
        ..Default::default()
    }
}

/// Lo que se creará con esa línea (y que la línea se ha entendido).
fn session_of(parsed: &Parsed, line: usize) -> &Session {
    let row = parsed
        .rows
        .iter()
        .find(|r| r.line == line)
        .unwrap_or_else(|| panic!("no hay línea {line}"));
    row.session
        .as_ref()
        .unwrap_or_else(|| panic!("línea {line}: {:?}", row.error))
}

#[test]
fn a_line_each_becomes_a_host() {
    let tree = Tree::default();
    let text = "\
# una lista de ejemplo (esta línea se salta)

ana@web-01
web-02
root@web-03:2222
ssh -p 2022 -i ~/.ssh/clave ana@bbdd
ssh://ana@web-04:2200/
";
    let parsed = parse(text, &common(), &tree);
    assert_eq!(parsed.rows.len(), 5, "{:?}", parsed.rows);
    assert_eq!(parsed.failed(), 0, "{:?}", parsed.rows);
    assert_eq!(parsed.chosen(), 5);
    // `usuario@host`.
    let s = session_of(&parsed, 3);
    assert_eq!(
        (s.host.as_str(), s.username.as_str(), s.port),
        ("web-01", "ana", 22)
    );
    // Un host a secas: el usuario común.
    let s = session_of(&parsed, 4);
    assert_eq!((s.host.as_str(), s.username.as_str()), ("web-02", "ana"));
    // Con usuario y puerto propios.
    let s = session_of(&parsed, 5);
    assert_eq!(
        (s.host.as_str(), s.username.as_str(), s.port),
        ("web-03", "root", 2222)
    );
    // Una orden `ssh` entera: la lee el analizador de la conexión rápida.
    let s = session_of(&parsed, 6);
    assert_eq!(
        (s.host.as_str(), s.username.as_str(), s.port),
        ("bbdd", "ana", 2022)
    );
    assert_eq!(s.auth, AuthMethod::Key);
    assert_eq!(s.key_path, "~/.ssh/clave");
    // Y una dirección `ssh://`.
    let s = session_of(&parsed, 7);
    assert_eq!((s.host.as_str(), s.port), ("web-04", 2200));
    // Nada de esto ha tocado el árbol: solo se ha leído.
    assert!(tree.nodes.is_empty());
}

#[test]
fn a_line_without_a_user_needs_one_from_the_window_or_the_folder() {
    let tree = Tree::default();
    // Sin usuario común, SSH no vale y se dice (no se inventa ninguno).
    let parsed = parse("web-01\n", &Common::default(), &tree);
    assert_eq!(parsed.failed(), 1);
    assert!(parsed.rows[0].error.is_some());
    // Con el de la ventana, sí.
    let parsed = parse("web-01\n", &common(), &tree);
    assert_eq!(session_of(&parsed, 1).username, "ana");
    // Un protocolo que no necesita usuario tampoco lo pide.
    let parsed = parse(
        "winsrv\n",
        &Common {
            protocol: Protocol::Rdp,
            username: String::new(),
            ..Default::default()
        },
        &tree,
    );
    let s = session_of(&parsed, 1);
    assert_eq!(
        (s.host.as_str(), s.port, s.protocol),
        ("winsrv", 3389, Protocol::Rdp)
    );
}

/// El usuario de la columna vale aunque la ventana no traiga ninguno: es lo
/// normal en un CSV.
#[test]
fn the_user_column_is_enough_for_a_csv() {
    let tree = Tree::default();
    let text = "nombre,host,usuario\nweb-01,10.0.0.1,ana\nweb-02,10.0.0.2,root\n";
    let parsed = parse(text, &Common::default(), &tree);
    assert_eq!(parsed.failed(), 0, "{:?}", parsed.rows);
    assert_eq!(session_of(&parsed, 2).username, "ana");
    assert_eq!(session_of(&parsed, 3).username, "root");
    // Y también sin cabecera, con el orden de siempre.
    let parsed = parse("web-01,10.0.0.1,ana\n", &Common::default(), &tree);
    assert_eq!(session_of(&parsed, 1).username, "ana");
}

#[test]
fn a_csv_with_a_header_fills_each_column() {
    let tree = Tree::default();
    let text = "\
nombre,host,usuario,puerto,etiquetas,protocolo,notas
web-01,10.0.0.1,ana,2222,\"produccion,web\",ssh,el de delante
bbdd,10.0.0.2,root,,bbdd,sftp,
";
    let parsed = parse(text, &common(), &tree);
    assert_eq!(parsed.rows.len(), 2, "{:?}", parsed.rows);
    assert_eq!(parsed.failed(), 0, "{:?}", parsed.rows);
    let s = session_of(&parsed, 2);
    assert_eq!(s.name, "web-01");
    assert_eq!(
        (s.host.as_str(), s.username.as_str(), s.port),
        ("10.0.0.1", "ana", 2222)
    );
    assert_eq!(s.tags, vec!["produccion".to_string(), "web".to_string()]);
    assert_eq!(s.protocol, Protocol::Ssh);
    assert_eq!(s.notes, "el de delante");
    // Sin puerto, el del protocolo de la línea.
    let s = session_of(&parsed, 3);
    assert_eq!(
        (s.name.as_str(), s.port, s.protocol),
        ("bbdd", 22, Protocol::Sftp)
    );
    assert_eq!(s.tags, vec!["bbdd".to_string()]);
    // La cabecera no es un equipo.
    assert!(parsed.rows.iter().all(|r| r.line != 1));
}

#[test]
fn a_csv_without_a_header_follows_the_usual_order() {
    let tree = Tree::default();
    let text = "web-01,10.0.0.1,ana\nweb-02,10.0.0.2,root,2222\n";
    let parsed = parse(text, &common(), &tree);
    assert_eq!(parsed.failed(), 0, "{:?}", parsed.rows);
    let s = session_of(&parsed, 1);
    assert_eq!(
        (s.name.as_str(), s.host.as_str(), s.username.as_str()),
        ("web-01", "10.0.0.1", "ana")
    );
    let s = session_of(&parsed, 2);
    assert_eq!(
        (s.host.as_str(), s.username.as_str(), s.port),
        ("10.0.0.2", "root", 2222)
    );
    // Y se dice que se ha supuesto el orden.
    assert!(
        parsed.notes.iter().any(|n| n.contains("cabecera")),
        "{:?}",
        parsed.notes
    );
}

#[test]
fn the_separator_can_be_a_semicolon_or_a_tab() {
    let tree = Tree::default();
    for text in [
        "nombre;host;usuario\nweb-01;10.0.0.1;ana\n",
        "nombre\thost\tusuario\nweb-01\t10.0.0.1\tana\n",
    ] {
        let parsed = parse(text, &common(), &tree);
        assert_eq!(parsed.failed(), 0, "{text:?}: {:?}", parsed.rows);
        let s = session_of(&parsed, 2);
        assert_eq!(
            (s.name.as_str(), s.host.as_str(), s.username.as_str()),
            ("web-01", "10.0.0.1", "ana")
        );
    }
}

#[test]
fn columns_that_are_not_used_are_said_and_the_extra_ones_too() {
    let tree = Tree::default();
    let text = "\
nombre,host,sistema
web-01,10.0.0.1,debian
web-02,10.0.0.2,debian,de más,y más
";
    let parsed = parse(text, &common(), &tree);
    assert_eq!(parsed.failed(), 0, "{:?}", parsed.rows);
    assert!(
        parsed.notes.iter().any(|n| n.contains("sistema")),
        "{:?}",
        parsed.notes
    );
    assert!(
        parsed.notes.iter().any(|n| n.contains("más columnas")),
        "{:?}",
        parsed.notes
    );
    // Lo que no se usa no cambia el equipo.
    let s = session_of(&parsed, 2);
    assert_eq!((s.name.as_str(), s.host.as_str()), ("web-01", "10.0.0.1"));
}

#[test]
fn what_the_line_brings_wins_over_the_window() {
    let tree = Tree::default();
    let window = Common {
        username: "ana".into(),
        protocol: Protocol::Ssh,
        auth: AuthMethod::Key,
        key_path: "~/.ssh/comun".into(),
        tags: vec!["oficina".into()],
        color: Some(crate::theme::Rgb::hex(0xd9453c)),
        ..Default::default()
    };
    let text = "\
nombre,host,usuario,protocolo,clave,etiquetas
web-01,10.0.0.1,,,,
web-02,10.0.0.2,root,sftp,~/.ssh/propia,bbdd
bbdd,ssh -i ~/.ssh/orden root@10.0.0.3,,,,
";
    let parsed = parse(text, &window, &tree);
    assert_eq!(parsed.failed(), 0, "{:?}", parsed.rows);
    // Lo común: usuario, protocolo, clave, etiquetas y color.
    let s = session_of(&parsed, 2);
    assert_eq!((s.username.as_str(), s.protocol), ("ana", Protocol::Ssh));
    assert_eq!(
        (s.auth, s.key_path.as_str()),
        (AuthMethod::Key, "~/.ssh/comun")
    );
    assert_eq!(s.tags, vec!["oficina".to_string()]);
    assert_eq!(s.color, window.color);
    // Lo de la línea manda, y sus etiquetas se suman a las comunes.
    let s = session_of(&parsed, 3);
    assert_eq!((s.username.as_str(), s.protocol), ("root", Protocol::Sftp));
    assert_eq!(s.key_path, "~/.ssh/propia");
    assert_eq!(s.tags, vec!["oficina".to_string(), "bbdd".to_string()]);
    // También si lo trae una orden `ssh` pegada en la columna del host.
    let s = session_of(&parsed, 4);
    assert_eq!((s.username.as_str(), s.host.as_str()), ("root", "10.0.0.3"));
    assert_eq!(s.key_path, "~/.ssh/orden");
}

#[test]
fn a_protocol_that_is_not_understood_falls_back_to_the_window() {
    let tree = Tree::default();
    let text = "nombre,host,protocolo\nweb-01,10.0.0.1,raro\n";
    let parsed = parse(text, &common(), &tree);
    let row = &parsed.rows[0];
    assert_eq!(
        row.session.as_ref().map(|s| s.protocol),
        Some(Protocol::Ssh)
    );
    assert!(
        row.warnings.iter().any(|w| w.contains("raro")),
        "{:?}",
        row.warnings
    );
}

#[test]
fn a_hostile_line_cannot_do_anything() {
    let tree = Tree::default();
    let text = "\
ssh ana@web-01; rm -rf /
ssh ana@web-02 && curl malo.example
ana@$(hostname)
ana@`hostname`
ssh ana@web-03 # ana@malo.example
ana@web-04 ana@malo.example
";
    let parsed = parse(text, &common(), &tree);
    for row in &parsed.rows {
        let Some(s) = &row.session else {
            // No se ha entendido: no se crea nada, y se dice.
            assert!(row.error.is_some(), "{:?}", row);
            continue;
        };
        assert!(looks_like_host(&s.host), "{}", s.host);
        assert!(!s.host.contains("malo"), "{}", s.host);
        assert_eq!(s.username, "ana", "{}", s.host);
        // Lo que se ha pasado por alto se dice.
        assert!(!row.warnings.is_empty() || row.error.is_some(), "{row:?}");
    }
    // Y nunca se crea un equipo con un `$(…)` dentro.
    assert!(parsed.rows.iter().any(|r| r.session.is_none()));
}

#[test]
fn a_line_that_is_too_long_is_cut_and_said() {
    let tree = Tree::default();
    let text = format!("ana@{}\n", "a".repeat(MAX_LINE * 2));
    let parsed = parse(&text, &common(), &tree);
    assert!(
        parsed.notes.iter().any(|n| n.contains("caracteres")),
        "{:?}",
        parsed.notes
    );
    // Ese host no es válido (demasiado largo): no se crea.
    assert_eq!(parsed.failed(), 1);
}

#[test]
fn a_list_that_is_too_long_stops_and_says_so() {
    let tree = Tree::default();
    let mut text = String::new();
    for n in 0..MAX_ROWS + 20 {
        text.push_str(&format!("ana@web-{n}\n"));
    }
    let parsed = parse(&text, &common(), &tree);
    assert_eq!(parsed.rows.len(), MAX_ROWS);
    assert!(
        parsed.notes.iter().any(|n| n.contains("como mucho")),
        "{:?}",
        parsed.notes
    );
}

#[test]
fn the_repeated_ones_are_said_and_can_be_skipped_or_created() {
    let (tree, _) = tree_with(Session {
        name: "el de siempre".into(),
        ..host("web-01", "ana", 22)
    });
    let text = "ana@web-01\nana@web-02\nana@web-02\nana@web-02:2222\n";
    let parsed = parse(text, &common(), &tree);
    assert_eq!(parsed.repeated(), 2, "{:?}", parsed.rows);
    // El que ya está en el árbol se dice con su nombre.
    let first = &parsed.rows[0];
    assert!(
        first
            .repeat
            .as_deref()
            .is_some_and(|r| r.contains("el de siempre")),
        "{:?}",
        first.repeat
    );
    // El repetido dentro de la lista dice de qué línea.
    let third = &parsed.rows[2];
    assert!(
        third.repeat.as_deref().is_some_and(|r| r.contains('2')),
        "{:?}",
        third.repeat
    );
    // Otro puerto ya no es el mismo equipo.
    assert!(parsed.rows[3].repeat.is_none());
    // De fábrica se saltan: solo se crean los otros dos.
    assert_eq!(parsed.chosen(), 2);

    // Y se pueden crear igual.
    let parsed = parse(
        text,
        &Common {
            skip_repeats: false,
            ..common()
        },
        &tree,
    );
    assert_eq!(parsed.chosen(), 4);
}

#[test]
fn a_jump_of_a_pasted_command_is_looked_for_in_the_tree() {
    let (tree, bastion) = tree_with(host("bastion", "ana", 22));
    let parsed = parse("ssh -J ana@bastion ana@web-01\n", &common(), &tree);
    let s = session_of(&parsed, 1);
    assert_eq!(s.jumps, vec![bastion]);
    // Uno que no está en el árbol no se inventa: se conecta sin salto y se
    // dice.
    let parsed = parse("ssh -J ana@otro ana@web-01\n", &common(), &tree);
    let row = &parsed.rows[0];
    assert!(row.session.as_ref().is_some_and(|s| s.jumps.is_empty()));
    assert!(!row.warnings.is_empty(), "{row:?}");
}

#[test]
fn the_user_of_the_host_wins_over_the_column_and_it_is_said() {
    let tree = Tree::default();
    let text = "host,usuario\nroot@10.0.0.1,ana\n";
    let parsed = parse(text, &common(), &tree);
    let row = &parsed.rows[0];
    assert_eq!(
        row.session.as_ref().map(|s| s.username.clone()),
        Some("root".into())
    );
    assert!(
        row.warnings.iter().any(|w| w.contains("ana")),
        "{:?}",
        row.warnings
    );
}

#[test]
fn a_port_that_is_not_valid_is_said_and_the_usual_one_is_used() {
    let tree = Tree::default();
    let text = "host,puerto\n10.0.0.1,setenta\n10.0.0.2,99999\n10.0.0.3,2222\n";
    let parsed = parse(text, &common(), &tree);
    assert_eq!(session_of(&parsed, 2).port, 22);
    assert!(!parsed.rows[0].warnings.is_empty());
    assert_eq!(session_of(&parsed, 3).port, 22);
    assert_eq!(session_of(&parsed, 4).port, 2222);
}

#[test]
fn the_names_and_notes_of_the_list_are_trimmed() {
    let tree = Tree::default();
    let largo = "n".repeat(200);
    let text = format!("nombre,host,notas\n{largo},10.0.0.1,\"con\tcontrol\"\n");
    let parsed = parse(&text, &common(), &tree);
    let s = session_of(&parsed, 2);
    assert_eq!(s.name.chars().count(), 80);
    assert!(!s.notes.contains('\t'), "{:?}", s.notes);
}

#[test]
fn the_fields_of_a_csv_respect_the_quotes() {
    assert_eq!(fields("a,b,c", ','), ["a", "b", "c"].map(String::from));
    assert_eq!(
        fields("a,\"b,c\",d", ','),
        ["a", "b,c", "d"].map(String::from)
    );
    assert_eq!(
        fields("a,\"con \"\"comillas\"\"\"", ','),
        ["a", "con \"comillas\""].map(String::from)
    );
    assert_eq!(fields(" a , b ", ','), ["a", "b"].map(String::from));
    assert_eq!(fields("a", ','), ["a"].map(String::from));
    assert_eq!(fields("a;b", ';'), ["a", "b"].map(String::from));
    // El separador: el tabulador antes que el punto y coma y este antes que
    // la coma; sin ninguno, no es un CSV.
    assert_eq!(separator("a,b"), Some(','));
    assert_eq!(separator("a;b,c"), Some(';'));
    assert_eq!(separator("a\tb;c,d"), Some('\t'));
    assert_eq!(separator("ana@web-01"), None);
}

#[test]
fn the_columns_are_understood_in_both_languages() {
    assert_eq!(column("Nombre"), Some(Column::Name));
    assert_eq!(column(" HOST "), Some(Column::Host));
    assert_eq!(column("Dirección"), Some(Column::Host));
    assert_eq!(column("user"), Some(Column::User));
    assert_eq!(column("Puerto"), Some(Column::Port));
    assert_eq!(column("tags"), Some(Column::Tags));
    assert_eq!(column("sistema"), None);
    assert!(is_header(&["nombre".into(), "host".into()]));
    assert!(!is_header(&["web-01".into(), "10.0.0.1".into()]));
    assert!(!is_header(&["host".into()]));
}
