//! Ejecución de una orden en varios equipos contra un `sshd` real.
//!
//! Se omite si falta `sshd` o no se ejecuta como root.
#![cfg(unix)]

mod common;

use std::process::Command;
use std::time::{Duration, Instant};

use common::{answers, find_program, free_port, is_root, prompter, start_sshd};
use godremote::fleet::{self, FleetRun, HostJob, HostState, MAX_OUTPUT};
use godremote::fleet_groups;
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{Credentials, Endpoint};

fn wait_finished(run: &mut FleetRun, limit: Duration) {
    let deadline = Instant::now() + limit;
    loop {
        run.poll();
        if run.is_finished() {
            return;
        }
        let states: Vec<&HostState> = run.hosts.iter().map(|h| &h.state).collect();
        assert!(Instant::now() < deadline, "no terminó: {states:?}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn a_command_runs_on_several_hosts() {
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: único test de este binario, antes de crear hilos.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };

    let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
    let authorized = dir.path().join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let (_sshd, port, _log) = start_sshd(dir.path(), &authorized, "MaxStartups 50\n");
    let user = String::from_utf8_lossy(&Command::new("id").arg("-un").output().unwrap().stdout)
        .trim()
        .to_string();
    let session = |name: &str, port: u16| Session {
        name: name.into(),
        host: "127.0.0.1".into(),
        port,
        username: user.clone(),
        auth: AuthMethod::Key,
        key_path: key.path.display().to_string(),
        ..Default::default()
    };
    let job = |name: &str, port: u16, command: &str| {
        let session = session(name, port);
        HostJob {
            id: session.id,
            name: name.into(),
            endpoint: Endpoint::direct(session, Credentials::default()),
            command: command.into(),
        }
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let start = |jobs: Vec<HostJob>, parallel: usize, timeout: u64| {
        fleet::run(
            rt.handle(),
            jobs,
            prompter(answers(true, &[])),
            parallel,
            Duration::from_secs(timeout),
        )
    };

    // --- 1. Salida, errores y códigos de cada equipo ------------------------
    let closed = free_port();
    let mut run = start(
        vec![
            job("uno", port, "echo hola-$((6*7)); echo aviso >&2"),
            job("dos", port, "echo antes; exit 3"),
            job("tres", port, "head -c 700000 /dev/zero | tr '\\0' 'x'"),
            job("apagado", closed, "echo nunca"),
            job("eñe", port, "printf 'caf\\303\\251 \\342\\202\\254\\n'"),
        ],
        4,
        30,
    );
    assert!(run.hosts.iter().all(|h| h.state == HostState::Waiting));
    wait_finished(&mut run, Duration::from_secs(40));
    let host = |name: &str| run.hosts.iter().find(|h| h.name == name).unwrap();
    assert_eq!(host("uno").state, HostState::Done(Some(0)));
    assert!(host("uno").output.contains("hola-42") && host("uno").output.contains("aviso"));
    assert_eq!(host("dos").state, HostState::Done(Some(3)));
    assert_eq!(host("dos").output, "antes\n");
    // La salida larga se recorta en lugar de comerse la memoria.
    assert_eq!(host("tres").state, HostState::Done(Some(0)));
    assert!(host("tres").truncated && host("tres").output.len() == MAX_OUTPUT);
    assert!(matches!(host("apagado").state, HostState::Failed(_)));
    assert!(host("apagado").output.is_empty());
    // Los caracteres de varios bytes llegan enteros.
    assert_eq!(host("eñe").output, "café €\n");
    assert_eq!(run.summary(), (3, 2, 0));
    let report = run.report();
    assert!(report.contains("===== dos (código 3) ====="), "{report}");
    assert!(report.contains("===== apagado (error: "), "{report}");
    assert!(report.contains("[salida recortada]"));

    // --- 2. No más de N a la vez ---------------------------------------------
    let began = Instant::now();
    let mut run = start(
        (0..4)
            .map(|i| job(&format!("turno-{i}"), port, "sleep 1; echo listo"))
            .collect(),
        2,
        30,
    );
    wait_finished(&mut run, Duration::from_secs(40));
    assert!(run.hosts.iter().all(|h| h.state.is_success()));
    let took = began.elapsed();
    assert!(
        took >= Duration::from_millis(1900),
        "cuatro de un segundo, de dos en dos, no pueden tardar {took:?}"
    );

    // --- 3. Tiempo máximo por equipo -----------------------------------------
    let mut run = start(
        vec![
            job("lento", port, "sleep 30"),
            job("rapido", port, "echo ya"),
        ],
        4,
        2,
    );
    wait_finished(&mut run, Duration::from_secs(20));
    match &run.hosts[0].state {
        HostState::Failed(error) => assert!(error.contains("no terminó"), "{error}"),
        other => panic!("debía agotar el tiempo: {other:?}"),
    }
    assert!(run.hosts[1].state.is_success());

    // --- 4. Cancelar ----------------------------------------------------------
    let mut run = start(
        vec![
            job("a", port, "echo empiezo; sleep 30"),
            job("b", port, "sleep 30"),
            job("en-cola", port, "sleep 30"),
        ],
        2,
        60,
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while !run.hosts[0].output.contains("empiezo") {
        run.poll();
        assert!(Instant::now() < deadline, "no llegó a empezar");
        std::thread::sleep(Duration::from_millis(30));
    }
    run.cancel();
    wait_finished(&mut run, Duration::from_secs(10));
    assert!(run.hosts.iter().all(|h| h.state == HostState::Cancelled));
    // Lo que ya había escrito se conserva.
    assert!(run.hosts[0].output.contains("empiezo"));

    // --- 5. Salidas agrupadas -------------------------------------------------
    // Varios «equipos» contestan a la misma orden; lo que dice cada uno sale
    // de un fichero suyo, como si fueran máquinas distintas.
    let replies = dir.path().join("respuestas");
    std::fs::create_dir_all(&replies).unwrap();
    let usual = "nginx 1.24.0\nworkers 4\nestado activo\n";
    for name in ["web01", "web02", "web03"] {
        std::fs::write(replies.join(name), usual).unwrap();
    }
    // Espacios al final de línea y líneas vacías finales: la misma salida.
    std::fs::write(
        replies.join("web04"),
        "nginx 1.24.0  \nworkers 4\t\nestado activo\n\n\n",
    )
    .unwrap();
    std::fs::write(replies.join("db01"), usual.replace("1.24.0", "1.18.0")).unwrap();
    // Bytes que no son UTF-8.
    std::fs::write(
        replies.join("raro"),
        b"nginx 1.24.0\nworkers 4\nestado \xff\xfe\n",
    )
    .unwrap();
    let reply =
        |name: &str, port: u16| job(name, port, &format!("cat {}/{name}", replies.display()));
    let (closed_a, closed_b) = (free_port(), free_port());
    let mut run = start(
        vec![
            reply("apagado1", closed_a),
            reply("web01", port),
            reply("db01", port),
            reply("web02", port),
            reply("raro", port),
            // Uno que no contesta a tiempo (y termina solo poco después,
            // para no dejar nada en marcha).
            job("lento", port, "sleep 14"),
            reply("web03", port),
            // No tiene fichero: `cat` protesta y sale con error.
            reply("roto", port),
            reply("web04", port),
            reply("apagado2", closed_b),
        ],
        10,
        8,
    );
    wait_finished(&mut run, Duration::from_secs(40));
    let answers = run.answers();
    let groups = fleet_groups::group(&answers);
    let seen: Vec<(String, String)> = groups
        .iter()
        .map(|g| (fleet_groups::member_names(g, &answers), g.kind.label()))
        .collect();
    let seen: Vec<(&str, &str)> = seen.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    assert_eq!(seen.len(), 6, "{seen:?}");
    // Del grupo más numeroso al menos; los dos apagados, juntos aunque cada
    // uno tenga su puerto.
    assert_eq!(seen[0], ("web01, web02, web03, web04", "código 0"));
    assert_eq!(seen[1].0, "apagado1, apagado2");
    assert!(
        seen[1].1.starts_with("error: ") && !seen[1].1.contains("127.0.0.1"),
        "{seen:?}"
    );
    assert_eq!(seen[2], ("db01", "código 0"));
    assert_eq!(seen[3], ("raro", "código 0"));
    assert_eq!(seen[4], ("roto", "código 1"));
    assert_eq!(seen[5], ("lento", "error: no terminó en 8 s"));
    assert!(groups[0].reference && groups[0].diff.is_none());
    let changes = |group: &fleet_groups::Group| -> Vec<String> {
        match group.diff.as_ref().expect("diferencias") {
            fleet_groups::Diff::TooBig => panic!("no es grande"),
            fleet_groups::Diff::Lines { lines, .. } => lines
                .iter()
                .map(|line| match line {
                    fleet_groups::DiffLine::Line(fleet_groups::Op::Same, t) => format!("  {t}"),
                    fleet_groups::DiffLine::Line(fleet_groups::Op::Added, t) => format!("+ {t}"),
                    fleet_groups::DiffLine::Line(fleet_groups::Op::Removed, t) => format!("- {t}"),
                    fleet_groups::DiffLine::Gap(n) => format!("… {n}"),
                })
                .collect(),
        }
    };
    assert_eq!(
        changes(&groups[2]),
        [
            "- nginx 1.24.0",
            "+ nginx 1.18.0",
            "  workers 4",
            "  estado activo"
        ]
    );
    assert_eq!(
        changes(&groups[3]),
        [
            "  nginx 1.24.0",
            "  workers 4",
            "- estado activo",
            "+ estado \u{fffd}\u{fffd}"
        ]
    );
    let broken = changes(&groups[4]);
    assert_eq!(broken.len(), 4, "{broken:?}");
    assert!(broken[3].starts_with("+ cat: "), "{broken:?}");
    assert!(groups[1].diff.is_none() && groups[5].diff.is_none());
    let report = run.grouped_report();
    assert!(
        report
            .starts_with("===== 4 equipos · código 0 =====\nEquipos: web01, web02, web03, web04\n"),
        "{report}"
    );
    assert!(
        report.contains("- nginx 1.24.0\n+ nginx 1.18.0\n"),
        "{report}"
    );
    assert!(
        report.contains("===== 1 equipo · error: no terminó en 8 s =====\nEquipos: lento\n"),
        "{report}"
    );
    // La vista sin agrupar sigue diciendo lo de cada uno.
    assert!(run.report().contains("===== db01 (código 0) ====="));
}
