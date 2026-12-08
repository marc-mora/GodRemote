//! Pruebas de las copias programadas: cuándo toca, qué se guarda y que dos
//! pasadas de la misma tarea no se solapan.

use super::*;

fn task() -> CopyTask {
    CopyTask {
        name: "copia nocturna".into(),
        host: Some(Uuid::from_u128(7)),
        remote: "/var/datos".into(),
        local: "/copias/datos".into(),
        every: 60,
        ..CopyTask::new()
    }
}

#[test]
fn a_task_is_due_when_its_time_has_passed() {
    let mut task = task();
    // Nunca ejecutada: le toca en cuanto se mira.
    assert_eq!(task.next_run(), Some(0));
    assert!(task.due(1_000));
    // Tras una pasada, espera su intervalo.
    task.last = Some(10_000);
    assert_eq!(task.next_run(), Some(10_000 + 3_600));
    assert!(!task.due(13_599));
    assert!(task.due(13_600));
    assert!(task.due(99_999));
    // Desactivada no le toca nunca…
    task.enabled = false;
    assert_eq!(task.next_run(), None);
    assert!(!task.due(99_999));
    // …ni a la que no se puede ejecutar.
    task.enabled = true;
    task.remote.clear();
    assert_eq!(task.next_run(), None);
    assert_eq!(task.problem(), Some("Falta la carpeta del servidor"));
    let mut sin_equipo = CopyTask {
        host: None,
        ..task.clone()
    };
    assert_eq!(sin_equipo.problem(), Some("Falta el equipo"));
    sin_equipo.host = Some(Uuid::from_u128(1));
    sin_equipo.remote = "/x".into();
    sin_equipo.local = "  ".into();
    assert_eq!(
        sin_equipo.problem(),
        Some("Falta la carpeta de este equipo")
    );
}

#[test]
fn two_passes_of_the_same_task_never_overlap() {
    let first = task();
    let second = CopyTask {
        name: "otra".into(),
        ..task()
    };
    let tasks = vec![first.clone(), second.clone()];
    let none = BTreeSet::new();
    assert_eq!(due_now(&tasks, &none, 1_000), [first.id, second.id]);
    // Mientras una se está ejecutando, no se vuelve a lanzar; la otra sí.
    let running = BTreeSet::from([first.id]);
    assert_eq!(due_now(&tasks, &running, 1_000), [second.id]);
    let both = BTreeSet::from([first.id, second.id]);
    assert!(due_now(&tasks, &both, 1_000).is_empty());
}

#[test]
fn tasks_are_kept_within_bounds() {
    let mut edited = CopyTask {
        name: "  copia\tde noche\n ".into(),
        remote: "  /var/datos\u{1b}  ".into(),
        local: " /copias ".into(),
        every: 1,
        direction: Direction::Both,
        delete: true,
        ..task()
    };
    edited.sanitize();
    assert_eq!(edited.name, "copia de noche");
    assert_eq!(edited.remote, "/var/datos");
    assert_eq!(edited.local, "/copias");
    assert_eq!(edited.every, MIN_EVERY);
    // En los dos sentidos no sobra nada: la casilla de borrar no vale.
    assert!(!edited.delete);
    assert!(!Direction::Both.can_delete());
    assert!(Direction::Download.can_delete() && Direction::Upload.can_delete());
    // Sin nombre, se llama como la carpeta del servidor.
    let mut unnamed = CopyTask {
        name: String::new(),
        every: 99 * 24 * 60,
        ..edited.clone()
    };
    unnamed.sanitize();
    assert_eq!(unnamed.name, "/var/datos");
    assert_eq!(unnamed.every, MAX_EVERY);

    // La lista: fuera las que no se pueden ejecutar y las repetidas, y no
    // más del tope.
    let good = |name: &str| CopyTask {
        name: name.into(),
        ..task()
    };
    let first = good("una");
    let mut list = vec![
        first.clone(),
        CopyTask {
            remote: "  ".into(),
            ..good("sin carpeta")
        },
        CopyTask {
            name: "repetida".into(),
            ..first.clone()
        },
        CopyTask {
            host: None,
            ..good("sin equipo")
        },
        good("dos"),
    ];
    sanitize(&mut list);
    let names: Vec<&str> = list.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["una", "dos"]);
    let mut many: Vec<CopyTask> = (0..100).map(|i| good(&format!("c{i}"))).collect();
    sanitize(&mut many);
    assert_eq!(many.len(), MAX_TASKS);

    assert_eq!(every_label(24 * 60), "cada día");
    assert_eq!(every_label(48 * 60), "cada 2 días");
    assert_eq!(every_label(12 * 60), "cada 12 h");
    assert_eq!(every_label(30), "cada 30 min");
}

#[test]
fn tasks_are_saved_with_readable_names_and_read_leniently() {
    #[derive(Deserialize)]
    struct Holder {
        #[serde(deserialize_with = "lenient")]
        tasks: Vec<CopyTask>,
    }
    let id = Uuid::new_v4();
    let host = Uuid::new_v4();
    let saved = CopyTask {
        id,
        host: Some(host),
        name: "nocturna".into(),
        remote: "/var/datos".into(),
        local: "/copias/datos".into(),
        direction: Direction::Download,
        delete: true,
        every: 720,
        enabled: false,
        last: Some(1_700_000_000),
        last_result: Some(Outcome {
            ok: true,
            detail: "3 ficheros".into(),
        }),
    };
    let json = serde_json::to_string(&saved).unwrap();
    assert_eq!(
        json,
        format!(
            r#"{{"id":"{id}","nombre":"nocturna","equipo":"{host}","carpeta_servidor":"/var/datos","carpeta_local":"/copias/datos","sentido":"del_servidor","borrar_lo_que_sobra":true,"cada_minutos":720,"activa":false,"ultima":1700000000,"ultimo_resultado":{{"bien":true,"detalle":"3 ficheros"}}}}"#
        )
    );
    assert_eq!(serde_json::from_str::<CopyTask>(&json).unwrap(), saved);
    // Con campos de menos valen los de fábrica; una que no se entiende se
    // descarta sin llevarse a las demás por delante.
    let text = format!(
        r#"{{"tasks":[
            {{"id":"{id}","carpeta_servidor":"/x"}},
            {{"id":"{id}","sentido":"de_lado"}},
            {{"cada_minutos":"mucho"}},
            "esto no es una tarea",
            {json}
        ]}}"#
    );
    let holder: Holder = serde_json::from_str(&text).unwrap();
    assert_eq!(holder.tasks.len(), 2);
    let first = &holder.tasks[0];
    assert_eq!(
        (first.every, first.enabled, first.direction),
        (DEFAULT_EVERY, true, Direction::Download)
    );
    assert_eq!((first.last, first.host.is_none()), (None, true));
    assert_eq!(&holder.tasks[1], &saved);
    // Y si no es una lista, no hay ninguna.
    let holder: Holder = serde_json::from_str(r#"{"tasks":{"a":1}}"#).unwrap();
    assert!(holder.tasks.is_empty());
}

#[test]
fn copy_tasks_stay_in_this_machine_and_do_not_travel() {
    use crate::theme::Settings;

    // Las rutas locales son de cada máquina: no se sincronizan.
    assert!(crate::sync::LOCAL_SETTINGS.contains(&"copias_programadas"));
    // Y el que no se sincroniza no necesita nombre para los conflictos.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut settings = Settings::default();
    settings.copy_tasks.push(task());
    settings.save(&path).unwrap();
    let read = Settings::load(&path);
    assert_eq!(read.copy_tasks, settings.copy_tasks);
    // Al leer se sanean (y se cae la que no se puede ejecutar).
    let broken = r#"{"copias_programadas":[{"nombre":"rota"}]}"#;
    std::fs::write(&path, broken).unwrap();
    assert!(Settings::load(&path).copy_tasks.is_empty());
}
