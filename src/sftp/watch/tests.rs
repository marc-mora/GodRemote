use super::*;

/// Un fichero vigilado de un equipo cualquiera, listo para guardar.
fn watched(path: &str) -> Watched {
    Watched::new(Some(Uuid::new_v4()), path.to_string())
}

fn snapshot(size: u64, mtime: i64, text: &str) -> Snapshot {
    Snapshot {
        size,
        mtime: Some(mtime),
        hash: Some(sha256(text.as_bytes())),
    }
}

#[test]
fn a_change_is_the_date_the_size_or_the_contents() {
    let before = snapshot(100, 1_700_000_000, "antes");
    // Igual que estaba: nada que contar.
    let mut file = watched("/etc/nginx/nginx.conf");
    file.seen = Some(before.clone());
    assert_eq!(file.judge(&Look::Seen(before.clone())), News::Same);

    // Otra fecha.
    let later = Snapshot {
        mtime: Some(1_700_000_060),
        ..before.clone()
    };
    assert_eq!(
        file.judge(&Look::Seen(later)),
        News::Changed(vec![Change::Date {
            from: Some(1_700_000_000),
            to: Some(1_700_000_060),
        }])
    );
    // Otro tamaño (y, como el contenido es otro, también la suma).
    let bigger = snapshot(120, 1_700_000_000, "después");
    assert_eq!(
        file.judge(&Look::Seen(bigger)),
        News::Changed(vec![Change::Size { from: 100, to: 120 }, Change::Content,])
    );
    // Lo que no pillarían la fecha y el tamaño: mismo tamaño, misma fecha y
    // otro contenido. Para esto está la suma.
    let sneaky = snapshot(100, 1_700_000_000, "ANTES");
    assert_eq!(
        file.judge(&Look::Seen(sneaky)),
        News::Changed(vec![Change::Content])
    );

    // La primera mirada solo deja el punto de partida.
    let mut fresh = watched("/etc/hosts");
    assert_eq!(fresh.judge(&Look::Seen(before.clone())), News::First);
    assert_eq!(
        fresh.record(Look::Seen(before.clone()), 1_700_000_100),
        News::First
    );
    assert_eq!(fresh.seen, Some(before.clone()));
    assert_eq!(fresh.last, Some(1_700_000_100));
    assert_eq!(fresh.changed_at, None);
    // Y la siguiente ya compara.
    let news = fresh.record(
        Look::Seen(snapshot(100, 1_700_000_000, "otro")),
        1_700_000_200,
    );
    assert_eq!(news, News::Changed(vec![Change::Content]));
    assert_eq!(fresh.changed_at, Some(1_700_000_200));
}

#[test]
fn a_file_that_disappears_and_comes_back_is_told_once() {
    let mut file = watched("/var/log/servicio.log");
    let before = snapshot(10, 1_700_000_000, "hola\n");
    file.record(Look::Seen(before.clone()), 1);

    // Desaparece: se avisa una vez y las siguientes miradas callan.
    assert_eq!(file.record(Look::Gone, 2), News::Gone);
    assert!(file.gone);
    assert_eq!(file.record(Look::Gone, 3), News::StillGone);
    // Lo último que se vio no se olvida mientras no está.
    assert_eq!(file.seen, Some(before));

    // Vuelve, y se dice en qué ha quedado.
    let after = snapshot(16, 1_700_000_500, "hola de nuevo\n");
    let news = file.record(Look::Seen(after.clone()), 4);
    assert_eq!(
        news,
        News::Back(vec![
            Change::Date {
                from: Some(1_700_000_000),
                to: Some(1_700_000_500),
            },
            Change::Size { from: 10, to: 16 },
            Change::Content,
        ])
    );
    assert!(!file.gone);
    // Vuelve a desaparecer: otra vez es noticia.
    assert_eq!(file.record(Look::Gone, 5), News::Gone);
    // Y si vuelve igual que estaba, se dice que ha vuelto y nada más.
    file.record(Look::Seen(after.clone()), 6);
    file.record(Look::Gone, 7);
    assert_eq!(file.record(Look::Seen(after), 8), News::Back(vec![]));

    // Un problema de conexión no es un cambio y solo se cuenta una vez.
    let mut file = watched("/etc/hosts");
    file.record(Look::Seen(snapshot(1, 1, "a")), 1);
    let trouble = || Look::Failed("se perdió la conexión".into());
    assert_eq!(
        file.record(trouble(), 2),
        News::Trouble("se perdió la conexión".into())
    );
    assert_eq!(file.record(trouble(), 3), News::SameTrouble);
    assert_eq!(
        file.record(Look::Failed("permiso denegado".into()), 4),
        News::Trouble("permiso denegado".into())
    );
    assert_eq!(file.changed_at, None, "un fallo no es un cambio");
    // Y cuando se puede volver a mirar, se compara con lo de antes.
    assert_eq!(
        file.record(Look::Seen(snapshot(1, 1, "b")), 5),
        News::Changed(vec![Change::Content])
    );
    assert_eq!(file.trouble, None);
}

#[tokio::test]
async fn a_file_too_big_for_the_sum_is_watched_by_date_and_size() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grande.bin");
    std::fs::write(&path, vec![b'x'; 200]).unwrap();
    let mut peek = LocalPeek { path: path.clone() };

    // Dentro del tope: se lee entero y se calcula la suma.
    let (look, bytes) = inspect(&mut peek, 1024).await;
    let Look::Seen(small) = look else {
        panic!("{look:?}");
    };
    assert_eq!(small.size, 200);
    assert!(small.hashed());
    assert_eq!(bytes.unwrap().len(), 200);

    // Por encima del tope: solo fecha y tamaño, y se dice al avisar.
    let (look, bytes) = inspect(&mut peek, 100).await;
    let Look::Seen(big) = look else {
        panic!("{look:?}");
    };
    assert_eq!((big.size, big.hash.clone()), (200, None));
    assert!(bytes.is_none(), "de lo que no cabe no se guarda copia");
    let text = news_text(
        &News::Changed(vec![Change::Size { from: 1, to: 200 }]),
        "grande.bin",
        "web01",
        big.hashed(),
    )
    .unwrap();
    assert!(
        text.contains("solo se miran la fecha y el tamaño"),
        "{text}"
    );
    // Entre dos miradas sin suma, el contenido no cuenta (no se sabe).
    let mut file = watched("/x/grande.bin");
    file.seen = Some(Snapshot {
        size: 200,
        mtime: big.mtime,
        hash: None,
    });
    assert_eq!(file.judge(&Look::Seen(big)), News::Same);

    // Un fichero que no está, y una carpeta.
    let mut gone = LocalPeek {
        path: dir.path().join("no-existe"),
    };
    assert_eq!(inspect(&mut gone, 1024).await.0, Look::Gone);
    let mut folder = LocalPeek {
        path: dir.path().to_path_buf(),
    };
    assert_eq!(
        inspect(&mut folder, 1024).await.0,
        Look::Failed("es una carpeta, no un fichero".into())
    );
}

#[test]
fn the_clock_is_the_one_of_the_scheduled_checks() {
    let mut file = watched("/etc/hosts");
    // Nunca se ha mirado: le toca ya.
    assert_eq!(file.next_run(), Some(0));
    assert!(file.due(0));
    file.last = Some(1_000);
    assert_eq!(file.next_run(), Some(1_000 + i64::from(DEFAULT_EVERY)));
    assert!(!file.due(1_000 + i64::from(DEFAULT_EVERY) - 1));
    assert!(file.due(1_000 + i64::from(DEFAULT_EVERY)));
    // Desactivado o sin equipo, no le toca nunca.
    file.enabled = false;
    assert_eq!(file.next_run(), None);
    file.enabled = true;
    file.host = None;
    assert_eq!(file.next_run(), None);

    // A los que les toca, salvo los que ya se están mirando.
    let mut due = watched("/etc/hosts");
    due.last = Some(0);
    due.every = MIN_EVERY;
    let mut waiting = watched("/etc/fstab");
    waiting.last = Some(10_000);
    let files = vec![due.clone(), waiting];
    assert_eq!(due_now(&files, &BTreeSet::new(), 10_000), vec![due.id]);
    let running = BTreeSet::from([due.id]);
    assert!(due_now(&files, &running, 10_000).is_empty());
    assert_eq!(file.every_label(), "cada 5 min");
}

#[test]
fn watched_files_are_kept_within_bounds() {
    let mut file = Watched {
        path: "  /etc/nginx/nginx.conf\n ".into(),
        every: 1,
        trouble: Some("x".repeat(1000)),
        seen: Some(Snapshot {
            size: 1,
            mtime: None,
            // Una suma que no es una suma no vale para comparar.
            hash: Some("a mano".into()),
        }),
        ..watched("")
    };
    file.sanitize();
    assert_eq!(file.path, "/etc/nginx/nginx.conf");
    assert_eq!(file.every, MIN_EVERY);
    assert_eq!(file.trouble.as_deref().unwrap().chars().count(), MAX_DETAIL);
    assert_eq!(file.seen.as_ref().unwrap().hash, None);
    assert_eq!(file.problem(), None);
    assert_eq!(file.name(), "nginx.conf");

    // Lo que no se puede mirar no se guarda.
    let host = Some(Uuid::new_v4());
    let bad = |path: &str, host| Watched {
        host,
        ..Watched::new(host, path.to_string())
    };
    assert!(bad("", host).problem().is_some());
    assert!(bad("/var/log/", host).problem().is_some());
    assert!(bad("/etc/hosts", None).problem().is_some());
    assert!(bad(&"/x".repeat(MAX_PATH), host).problem().is_some());

    // La lista: fuera los que no valen, los repetidos (mismo equipo y
    // misma ruta) y lo que pase del tope.
    let mine = Watched::new(host, "/etc/hosts".into());
    let mut list = vec![
        mine.clone(),
        Watched::new(host, "/etc/hosts".into()),
        Watched::new(host, "".into()),
        Watched {
            path: "/etc/fstab".into(),
            ..mine.clone()
        },
        Watched::new(Some(Uuid::new_v4()), "/etc/hosts".into()),
    ];
    sanitize(&mut list);
    let left: Vec<&str> = list.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(left, ["/etc/hosts", "/etc/hosts"]);
    assert_eq!(list[0].id, mine.id);
    let mut many: Vec<Watched> = (0..200)
        .map(|n| Watched::new(host, format!("/etc/f{n}")))
        .collect();
    sanitize(&mut many);
    assert_eq!(many.len(), MAX_WATCHED);
}

#[test]
fn the_list_is_saved_with_readable_names_and_read_leniently() {
    let id = Uuid::new_v4();
    let host = Uuid::new_v4();
    let file = Watched {
        id,
        host: Some(host),
        path: "/etc/nginx/nginx.conf".into(),
        every: 60,
        alert: Alert::System,
        enabled: false,
        last: Some(1_700_000_000),
        changed_at: Some(1_700_000_000),
        seen: Some(Snapshot {
            size: 12,
            mtime: Some(1_699_999_000),
            hash: Some("a".repeat(64)),
        }),
        gone: false,
        trouble: None,
    };
    let json = serde_json::to_string(&file).unwrap();
    assert_eq!(
        json,
        format!(
            r#"{{"id":"{id}","equipo":"{host}","ruta":"/etc/nginx/nginx.conf","cada":60,"aviso":"sistema","activo":false,"ultima":1700000000,"ultimo_cambio":1700000000,"visto":{{"tamano":12,"fecha":1699999000,"suma":"{}"}},"desaparecido":false,"problema":null}}"#,
            "a".repeat(64)
        )
    );
    assert_eq!(serde_json::from_str::<Watched>(&json).unwrap(), file);

    // Con campos de menos valen los de fábrica; uno que no se entiende se
    // descarta sin llevarse por delante a los demás.
    let text = format!(
        r#"{{"ficheros":[
            {{"equipo":"{host}","ruta":"/etc/hosts"}},
            {{"equipo":"{host}","ruta":"/etc/fstab","aviso":"por_correo"}},
            {{"equipo":"{host}","ruta":"/etc/motd","cada":"mucho"}},
            "esto no es un fichero vigilado",
            {json}
        ]}}"#
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vigilados.json");
    std::fs::write(&path, &text).unwrap();
    let list = Watchlist::load(&path);
    assert_eq!(list.files.len(), 2, "{:?}", list.files);
    let first = &list.files[0];
    assert_eq!(first.path, "/etc/hosts");
    assert_eq!(
        (first.every, first.alert, first.enabled),
        (DEFAULT_EVERY, Alert::Both, true)
    );
    assert_eq!(list.files[1], file);
    assert_eq!(list.get(id), Some(&file));
    assert!(list.find(Some(host), "/etc/hosts").is_some());
    assert!(list.find(None, "/etc/hosts").is_none());

    // Lo que se guarda se vuelve a leer igual, y el fichero es privado.
    list.save(&path).unwrap();
    assert_eq!(Watchlist::load(&path), list);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // Y una lista ilegible no deja a nadie sin arrancar.
    std::fs::write(&path, "{").unwrap();
    assert!(Watchlist::load(&path).files.is_empty());
    assert!(
        Watchlist::load(&dir.path().join("no-existe"))
            .files
            .is_empty()
    );
}

#[test]
fn the_copy_of_before_the_change_is_the_one_kept_to_compare() {
    let dir = tempfile::tempdir().unwrap();
    let id = Uuid::new_v4();
    let (current, previous) = copy_paths(dir.path(), id);

    // La primera copia: no hay nada anterior con lo que comparar.
    keep_copy(dir.path(), id, b"uno\n", false).unwrap();
    assert_eq!(std::fs::read(&current).unwrap(), b"uno\n");
    assert!(!previous.exists());
    // Una mirada sin cambios no mueve nada.
    keep_copy(dir.path(), id, b"uno\n", false).unwrap();
    assert!(!previous.exists());
    // Con un cambio, lo que había pasa a ser la copia anterior.
    keep_copy(dir.path(), id, b"dos\n", true).unwrap();
    assert_eq!(std::fs::read(&previous).unwrap(), b"uno\n");
    assert_eq!(std::fs::read(&current).unwrap(), b"dos\n");
    // Y otro cambio deja la de antes de ese cambio.
    keep_copy(dir.path(), id, b"tres\n", true).unwrap();
    assert_eq!(std::fs::read(&previous).unwrap(), b"dos\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&current).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "una copia puede llevar contraseñas");
    }

    // Al dejar de vigilarlo no se queda nada en el disco.
    forget_copies(dir.path(), id);
    assert!(!current.exists() && !previous.exists());
    // Y olvidar lo que ya no está no falla.
    forget_copies(dir.path(), id);
}

#[test]
fn the_notice_says_which_file_which_host_and_what_changed() {
    let changes = vec![
        Change::Date {
            from: Some(1_700_000_000),
            to: Some(1_700_003_600),
        },
        Change::Size {
            from: 2_048,
            to: 4_096,
        },
    ];
    let text = news_text(&News::Changed(changes), "nginx.conf", "web01", true).unwrap();
    assert!(
        text.starts_with("«nginx.conf» de web01 ha cambiado: fecha, de "),
        "{text}"
    );
    assert!(text.contains("tamaño, de 2.0 KB a 4.0 KB"), "{text}");

    let gone = news_text(&News::Gone, "nginx.conf", "web01", true).unwrap();
    assert_eq!(gone, "«nginx.conf» de web01 ya no está o no se puede leer");
    let trouble = news_text(
        &News::Trouble("permiso denegado".into()),
        "nginx.conf",
        "web01",
        true,
    )
    .unwrap();
    assert_eq!(
        trouble,
        "«nginx.conf» de web01 no se pudo mirar: permiso denegado"
    );
    // De lo que no es noticia no hay nada que decir.
    for news in [News::First, News::Same, News::StillGone, News::SameTrouble] {
        assert_eq!(news_text(&news, "x", "y", true), None, "{news:?}");
        assert!(!news.worth_telling());
    }
    assert!(News::Gone.is_trouble() && News::Gone.is_change());
    assert!(!News::Trouble(String::new()).is_change());
    // Una fecha que el servidor no da se dice, no se inventa.
    let unknown = changes_text(&[Change::Date {
        from: None,
        to: Some(1_700_000_000),
    }]);
    assert!(
        unknown.starts_with("fecha, de fecha desconocida a "),
        "{unknown}"
    );
}

#[test]
fn how_the_alert_is_given() {
    assert!(Alert::Bar.in_bar() && !Alert::Bar.in_system());
    assert!(!Alert::System.in_bar() && Alert::System.in_system());
    assert!(Alert::Both.in_bar() && Alert::Both.in_system());
    assert_eq!(Alert::ALL.len(), 3);
    for alert in Alert::ALL {
        assert!(!alert.label().is_empty());
        let json = serde_json::to_string(&alert).unwrap();
        assert_eq!(serde_json::from_str::<Alert>(&json).unwrap(), alert);
    }
    assert_eq!(serde_json::to_string(&Alert::Both).unwrap(), "\"las_dos\"");
}
