//! Comprobaciones programadas del panel de estado contra `sshd` reales:
//! órdenes que pasan o fallan según lo que la prueba pone y quita en el
//! «servidor», avisos tras varios fallos y al recuperarse, tiempo máximo,
//! condiciones por texto y por número, un equipo que cae y que el panel no
//! abre más conexiones que las suyas.
//!
//! Se omite si falta `sshd` o no se ejecuta como root.
#![cfg(unix)]

mod common;

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::{Killed, answers, find_program, free_port, is_root, prompter, start_sshd};
use godremote::checks::{self, CheckSpec, Condition, Launch, Verdict};
use godremote::dashboard::{
    AlertEvent, AlertKind, CheckStatus, Dashboard, DashboardSettings, HostJob, HostRow, Link,
    Options, State, Thresholds, summarize,
};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{Credentials, Endpoint};
use uuid::Uuid;

/// Reenvía un puerto local al del `sshd`; «caído», corta lo que tenía y no
/// deja pasar nada: un equipo que deja de responder y luego vuelve.
struct Relay {
    port: u16,
    up: Arc<AtomicBool>,
    cut: tokio::sync::watch::Sender<u64>,
}

impl Relay {
    fn start(rt: &tokio::runtime::Runtime, target: u16) -> Self {
        let listener = rt
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let up = Arc::new(AtomicBool::new(true));
        let cut = tokio::sync::watch::channel(0u64).0;
        rt.spawn({
            let (up, cut) = (up.clone(), cut.clone());
            async move {
                while let Ok((mut inbound, _)) = listener.accept().await {
                    if !up.load(Ordering::SeqCst) {
                        continue;
                    }
                    let mut cut = cut.subscribe();
                    tokio::spawn(async move {
                        let Ok(mut outbound) =
                            tokio::net::TcpStream::connect(("127.0.0.1", target)).await
                        else {
                            return;
                        };
                        tokio::select! {
                            _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound) => {}
                            _ = cut.changed() => {}
                        }
                    });
                }
            }
        });
        Self { port, up, cut }
    }

    fn down(&self) {
        self.up.store(false, Ordering::SeqCst);
        self.cut.send_modify(|n| *n += 1);
    }

    fn up(&self) {
        self.up.store(true, Ordering::SeqCst);
    }
}

/// (pid, pid del padre, línea de órdenes) de todos los procesos.
fn processes() -> Vec<(u32, u32, String)> {
    let out = Command::new("ps")
        .args(["-eo", "pid=,ppid=,args="])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next()?.parse().ok()?;
            let parent = parts.next()?.parse().ok()?;
            Some((pid, parent, parts.collect::<Vec<_>>().join(" ")))
        })
        .collect()
}

/// Conexiones que el `sshd` tiene abiertas (un proceso hijo por cada una).
fn connections(sshd: &Killed) -> usize {
    let root = sshd.0.id();
    processes()
        .iter()
        .filter(|(_, parent, _)| *parent == root)
        .count()
}

/// Conexiones que el `sshd` ha aceptado desde que arrancó.
fn accepted(log: &Path) -> usize {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains("Accepted publickey"))
        .count()
}

/// Procesos en marcha con exactamente esa línea de órdenes.
fn running(command: &str) -> usize {
    processes()
        .iter()
        .filter(|(_, _, args)| args == command)
        .count()
}

/// Deja un fichero con ese contenido de una vez: quien lo lea ve el de
/// antes o el nuevo, nunca uno a medias.
fn put(path: &Path, content: &str) {
    let draft = path.with_extension("nuevo");
    std::fs::write(&draft, content).unwrap();
    std::fs::rename(&draft, path).unwrap();
}

fn describe(state: &State) -> String {
    let mut text: String = state
        .hosts
        .iter()
        .map(|h| {
            let checks: Vec<String> = h
                .checks
                .iter()
                .map(|c| {
                    format!(
                        "{}={:?}/{:?} racha={} avisada={} «{}»",
                        c.spec.name,
                        c.status,
                        h.check_status(c),
                        c.streak,
                        c.alerted,
                        c.detail
                    )
                })
                .collect();
            format!("\n  {}: {:?} {}", h.name, h.link, checks.join(" · "))
        })
        .collect();
    for event in &state.history {
        text.push_str(&format!(
            "\n  [{}] {} {:?} {} {}",
            event.at.format("%H:%M:%S%.3f"),
            event.name,
            event.kind,
            if event.raised { "ALERTA" } else { "resuelto" },
            event.detail
        ));
    }
    text
}

fn host<'a>(state: &'a State, name: &str) -> &'a HostRow {
    state
        .hosts
        .iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("no hay equipo {name}"))
}

/// Cómo se ve una comprobación en un equipo.
fn shown(state: &State, name: &str, check: &CheckSpec) -> CheckStatus {
    let host = host(state, name);
    let row = host
        .check(check.id)
        .unwrap_or_else(|| panic!("{name} no tiene «{}»", check.name));
    host.check_status(row)
}

/// Espera a que el estado del panel cumpla la condición.
fn wait_for(dash: &Dashboard, what: &str, ready: impl Fn(&State) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        {
            let state = dash.state();
            if ready(&state) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "no se llegó a «{what}»:{}",
                describe(&state)
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Espera a que la comprobación se ejecute `count` veces más en cada equipo
/// nombrado.
fn wait_runs(dash: &Dashboard, names: &[&str], check: &CheckSpec, count: usize) {
    let mut seen: Vec<BTreeSet<i64>> = vec![BTreeSet::new(); names.len()];
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        {
            let state = dash.state();
            for (index, name) in names.iter().enumerate() {
                if let Some(at) = host(&state, name).check(check.id).and_then(|row| row.ran) {
                    seen[index].insert(at.timestamp_micros());
                }
            }
            // (La que ya tenían al empezar a mirar no cuenta.)
            if seen.iter().all(|s| s.len() > count) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "«{}» no se ejecutó {count} veces más en {names:?}:{}",
                check.name,
                describe(&state)
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Espera a una condición de fuera del panel (procesos, registros).
fn wait_until(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ready() {
        assert!(Instant::now() < deadline, "no se llegó a «{what}»");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Alertas de comprobaciones del historial: (equipo, comprobación, salta).
fn check_events(state: &State) -> Vec<(String, String, bool)> {
    state
        .history
        .iter()
        .filter(|e| e.kind == AlertKind::Check)
        .map(|e| {
            (
                e.name.clone(),
                e.check.clone().unwrap_or_default(),
                e.raised,
            )
        })
        .collect()
}

fn options() -> Options {
    Options {
        retry_delays: [300, 600, 1200, 2000]
            .into_iter()
            .map(Duration::from_millis)
            .collect(),
        ..Default::default()
    }
}

#[test]
fn scheduled_checks_run_over_the_dashboard_connections() {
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
    let (sshd, port, log) = start_sshd(dir.path(), &authorized, "MaxStartups 50\n");
    let user = String::from_utf8_lossy(&Command::new("id").arg("-un").output().unwrap().stdout)
        .trim()
        .to_string();
    let job = |name: &str, port: u16| {
        let session = Session {
            name: name.into(),
            host: "127.0.0.1".into(),
            port,
            username: user.clone(),
            auth: AuthMethod::Key,
            key_path: key.path.display().to_string(),
            ..Default::default()
        };
        HostJob {
            id: session.id,
            name: session.name.clone(),
            target: session.target(),
            search: Default::default(),
            tags: vec![],
            endpoint: Endpoint::direct(session, Credentials::default()),
        }
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let relay = Relay::start(&rt, port);
    // Aquí solo importan las comprobaciones: los umbrales, apagados.
    let settings = DashboardSettings {
        interval: DashboardSettings::MIN_INTERVAL,
        thresholds: Thresholds {
            cpu: 0.0,
            load: 0.0,
            memory: 0.0,
            disk: 0.0,
            ..Default::default()
        },
        ..Default::default()
    };

    // Lo que hay en el «servidor», que la prueba pone y quita.
    let server = dir.path().join("servidor");
    std::fs::create_dir_all(&server).unwrap();
    let queue = server.join("cola");
    let service = server.join("servicio-arriba");
    let status = server.join("estado");
    let stuck = server.join("atascada");
    let runs = server.join("ejecuciones");
    std::fs::write(&service, "").unwrap();
    put(&status, "estado: activo\n");
    put(&queue, "un mensaje\n");

    // Con tiempos de prueba: en la aplicación van de 30 segundos para arriba.
    let spec = |name: &str, command: String, condition: Condition, failures: u32| CheckSpec {
        id: Uuid::new_v4(),
        name: name.into(),
        command,
        every: Duration::from_millis(400),
        retry: Duration::from_millis(150),
        timeout: Duration::from_secs(10),
        condition,
        failures,
    };
    // Pasa o falla según exista un fichero; de paso, cuenta sus ejecuciones.
    let by_file = spec(
        "servicio",
        format!(
            "echo x >> {}; test -e {}",
            runs.display(),
            service.display()
        ),
        Condition::ExitZero,
        2,
    );
    let by_text = spec(
        "estado",
        format!("cat {}", status.display()),
        Condition::Contains("activo".into()),
        1,
    );
    let by_number = spec(
        "cola",
        format!("wc -l < {}", queue.display()),
        Condition::Below(3.0),
        1,
    );
    // Una que, a ratos, no termina.
    let slow = CheckSpec {
        timeout: Duration::from_secs(1),
        ..spec(
            "lenta",
            format!(
                "if test -e {}; then sleep 31337; fi; echo lista",
                stuck.display()
            ),
            Condition::ExitZero,
            1,
        )
    };
    let all = [
        by_file.clone(),
        by_text.clone(),
        by_number.clone(),
        slow.clone(),
    ];

    // --- 0. Una ejecución suelta, con vigilante y sin él ----------------------
    let direct = rt
        .block_on(godremote::ssh::connect_endpoint(
            &job("directo", port).endpoint,
            &prompter(answers(true, &[])),
            &|_| {},
        ))
        .unwrap()
        .handle;
    let once = |command: &str, condition: Condition, timeout_ms: u64, launch: Launch| {
        let spec = CheckSpec {
            timeout: Duration::from_millis(timeout_ms),
            ..spec("suelta", command.to_string(), condition, 1)
        };
        rt.block_on(checks::run(&direct, &spec, launch))
    };
    for launch in [Launch::Plain, Launch::Guarded] {
        // Salida, errores y código.
        let report = once(
            "echo hola; echo aviso >&2; exit 3",
            Condition::ExitZero,
            10_000,
            launch,
        );
        assert_eq!(
            (report.verdict, report.detail.as_str()),
            (Verdict::Fail, "código 3"),
            "{launch:?}"
        );
        assert!(
            report.output.contains("hola") && report.output.contains("aviso"),
            "{launch:?}: {report:?}"
        );
        // Comillas, barras, varias líneas y letras de fuera del ASCII
        // llegan a la shell tal como se escribieron.
        let report = once(
            "printf '%s\\n' \"it's \\\\ ñ €\"\necho 'dos líneas' # y un comentario",
            Condition::Contains("dos líneas".into()),
            10_000,
            launch,
        );
        assert_eq!(report.verdict, Verdict::Pass, "{launch:?}: {report:?}");
        assert_eq!(report.output, "it's \\ ñ €\ndos líneas", "{launch:?}");
        // Lo que escribe el servidor se acota y no se interpreta.
        let report = once(
            "printf '\\033[31mrojo\\033[0m\\n\\377\\n'; head -c 300000 /dev/zero | tr '\\0' x",
            Condition::ExitZero,
            10_000,
            launch,
        );
        assert_eq!(report.verdict, Verdict::Pass, "{launch:?}: {report:?}");
        assert!(
            report.output.starts_with("·[31mrojo·[0m\n\u{fffd}\nxxxx"),
            "{launch:?}: {:?}",
            &report.output[..40]
        );
        assert_eq!(report.output.chars().count(), checks::MAX_SHOWN + 1);
        // Algo que la orden deja en marcha con la salida cogida no tiene
        // a la comprobación esperando hasta agotar su tiempo. Con vigilante,
        // además, no se queda en el servidor; sin él, sí (por eso termina
        // sola enseguida).
        let leftover = match launch {
            Launch::Plain => "sleep 7",
            Launch::Guarded => "sleep 31339",
        };
        let began = Instant::now();
        let report = once(
            &format!("({leftover} &); echo lanzado"),
            Condition::ExitZero,
            20_000,
            launch,
        );
        assert_eq!(
            (report.verdict, report.output.as_str()),
            (Verdict::Pass, "lanzado"),
            "{launch:?}"
        );
        assert!(began.elapsed() < Duration::from_secs(6), "{launch:?}");
        if launch == Launch::Guarded {
            wait_until("lo que dejó en marcha muere", || running(leftover) == 0);
        }
        // Cada ejecución suelta su canal: caben muchas más que sesiones
        // deja abrir el servidor a la vez en una conexión.
        for round in 0..110 {
            let report = once("true", Condition::ExitZero, 10_000, launch);
            assert_eq!(
                report.verdict,
                Verdict::Pass,
                "{launch:?} {round}: {report:?}"
            );
        }
    }
    // Con vigilante la orden no hereda la entrada: quien la lea no se queda
    // esperando.
    let report = once(
        "cat; echo fin",
        Condition::ExitZero,
        10_000,
        Launch::Guarded,
    );
    assert_eq!(
        (report.verdict, report.output.as_str()),
        (Verdict::Pass, "fin")
    );
    // Tiempo agotado: con vigilante, lo que la orden lanzó muere con ella.
    let report = once(
        "echo empiezo; sleep 31338; echo nunca",
        Condition::ExitZero,
        800,
        Launch::Guarded,
    );
    assert_eq!(
        (
            report.verdict,
            report.detail.as_str(),
            report.output.as_str()
        ),
        (Verdict::Fail, "no terminó en 1 s", "empiezo")
    );
    wait_until("la orden atascada muere", || running("sleep 31338") == 0);
    // Sin él solo se le puede pedir al servidor (esta termina sola enseguida).
    let report = once("sleep 4", Condition::ExitZero, 500, Launch::Plain);
    assert_eq!(
        (report.verdict, report.detail.as_str()),
        (Verdict::Fail, "no terminó en 1 s")
    );
    // Y la conexión sigue sirviendo.
    let report = once(
        "echo sigo",
        Condition::Contains("sigo".into()),
        10_000,
        Launch::Plain,
    );
    assert_eq!(report.verdict, Verdict::Pass);
    drop(direct);
    wait_until("la conexión suelta se cierra", || connections(&sshd) == 0);
    let direct_connections = accepted(&log);
    assert_eq!(direct_connections, 1);

    // --- 1. Se ejecutan en cada equipo, por la conexión que ya tiene ---------
    let closed = free_port();
    let dash = Dashboard::start(
        rt.handle(),
        vec![
            job("uno", port),
            job("dos", port),
            job("inestable", relay.port),
            job("apagado", closed),
        ],
        prompter(answers(true, &[])),
        &settings,
        options(),
    );
    // La lenta solo le toca a «uno»; las demás, a todos.
    let first = dash.state().hosts[0].id;
    dash.set_checks(&all, |host, check| check != slow.id || host == first);
    let up = ["uno", "dos", "inestable"];
    wait_for(&dash, "todas bien donde hay conexión", |state| {
        up.iter().all(|name| {
            let h = host(state, name);
            h.link == Link::Online
                && h.stats.is_some()
                && h.checks.iter().all(|row| row.status == CheckStatus::Ok)
        }) && host(state, "apagado").failures >= 2
    });
    {
        let state = dash.state();
        assert_eq!(state.checks.len(), 4, "una columna por comprobación");
        assert_eq!(host(&state, "uno").checks.len(), 4);
        assert_eq!(host(&state, "dos").checks.len(), 3);
        let one = host(&state, "uno");
        let text = one.check(by_text.id).unwrap();
        assert_eq!(text.output, "estado: activo");
        assert_eq!(text.detail, "la salida contiene «activo»");
        assert!(text.since.is_some() && text.ran.is_some());
        assert_eq!(one.check(by_number.id).unwrap().detail, "1 es menor que 3");
        assert_eq!(one.check(by_file.id).unwrap().detail, "código 0");
        assert_eq!(one.check(slow.id).unwrap().output, "lista");
        assert!(!one.has_problem() && !one.alerts.any());
        // Un equipo al que no se llega no tiene comprobaciones en fallo:
        // no se sabe.
        let off = host(&state, "apagado");
        assert!(matches!(off.link, Link::Down(_)));
        for row in &off.checks {
            assert_eq!(off.check_status(row), CheckStatus::Unknown);
            assert!(row.ran.is_none() && !row.alerted);
        }
        assert!(check_events(&state).is_empty(), "{}", describe(&state));
        assert_eq!(state.failing_checks(), 0);
    }
    // Ni una conexión de más: las tres del panel, por muchas veces que se
    // ejecuten las comprobaciones.
    wait_runs(&dash, &up, &by_file, 4);
    wait_runs(&dash, &up, &by_number, 2);
    assert_eq!(accepted(&log), 1 + 3, "una conexión por equipo");
    assert_eq!(connections(&sshd), 3);
    let executed = std::fs::read_to_string(&runs).unwrap().lines().count();
    assert!(executed >= 12, "se ejecutan una y otra vez: {executed}");

    // --- 2. Deja de pasar: aviso tras dos fallos seguidos, y una sola vez ----
    dash.take_news();
    std::fs::remove_file(&service).unwrap();
    wait_for(&dash, "el servicio falla en los tres", |state| {
        up.iter()
            .all(|name| host(state, name).check(by_file.id).unwrap().alerted)
    });
    {
        let state = dash.state();
        let mut events = check_events(&state);
        events.sort();
        let expected: Vec<(String, String, bool)> = ["dos", "inestable", "uno"]
            .iter()
            .map(|name| (name.to_string(), "servicio".to_string(), true))
            .collect();
        assert_eq!(events, expected, "{}", describe(&state));
        let one = host(&state, "uno");
        let row = one.check(by_file.id).unwrap();
        assert_eq!(one.check_status(row), CheckStatus::Failing);
        assert!(row.streak >= 2 && row.detail == "código 1", "{row:?}");
        assert!(one.alerts.is_active(AlertKind::Check) && one.has_problem());
        assert_eq!(one.active_alerts(), 1);
        // Las demás siguen bien.
        assert_eq!(shown(&state, "uno", &by_text), CheckStatus::Ok);
        assert_eq!(shown(&state, "uno", &by_number), CheckStatus::Ok);
        assert_eq!(state.failing_checks(), 3);
        assert_eq!(state.alerting(), 4, "tres por el servicio y el apagado");
        let alert = state
            .history
            .iter()
            .find(|e| e.kind == AlertKind::Check)
            .unwrap();
        assert_eq!(alert.detail, "servicio: código 1 (2 fallos seguidos)");
    }
    let news: Vec<AlertEvent> = dash
        .take_news()
        .into_iter()
        .filter(|e| e.kind == AlertKind::Check)
        .collect();
    assert_eq!(news.len(), 3, "{news:?}");
    let (notice, bad) = summarize(&news).unwrap();
    assert!(bad && notice.starts_with("3 alertas nuevas: "), "{notice}");
    assert!(notice.contains("uno (servicio)"), "{notice}");
    // Mientras siga mal, ni un aviso más.
    wait_runs(&dash, &up, &by_file, 5);
    {
        let state = dash.state();
        assert_eq!(check_events(&state).len(), 3, "{}", describe(&state));
        assert!(host(&state, "dos").check(by_file.id).unwrap().streak >= 6);
    }
    assert!(
        !dash.take_news().iter().any(|e| e.kind == AlertKind::Check),
        "no se avisa otra vez de lo mismo"
    );
    // …y se recupera: un aviso por equipo.
    std::fs::write(&service, "").unwrap();
    wait_for(&dash, "el servicio se recupera", |state| {
        up.iter().all(|name| {
            let row = host(state, name).check(by_file.id).unwrap();
            row.status == CheckStatus::Ok && !row.alerted
        })
    });
    {
        let state = dash.state();
        let events = check_events(&state);
        assert_eq!(events.len(), 6, "{}", describe(&state));
        assert_eq!(events.iter().filter(|(_, _, raised)| !raised).count(), 3);
        assert!(!host(&state, "uno").alerts.any());
        assert_eq!(state.failing_checks(), 0);
        let back = state.history.back().unwrap();
        assert_eq!(back.detail, "servicio: vuelve a estar bien (código 0)");
    }
    let news = dash.take_news();
    let (notice, bad) = summarize(&news).unwrap();
    assert!(
        !bad && notice.starts_with("3 alertas resueltas: "),
        "{notice}"
    );

    // --- 3. Condición por texto y por número ---------------------------------
    put(&status, "estado: parado\n");
    put(&queue, "uno\ndos\ntres\ncuatro\n");
    wait_for(&dash, "fallan el estado y la cola", |state| {
        up.iter().all(|name| {
            let h = host(state, name);
            h.check(by_text.id).unwrap().alerted && h.check(by_number.id).unwrap().alerted
        })
    });
    {
        let state = dash.state();
        let two = host(&state, "dos");
        let text = two.check(by_text.id).unwrap();
        assert_eq!(text.detail, "la salida no contiene «activo»");
        assert_eq!(text.output, "estado: parado");
        assert_eq!(
            two.check(by_number.id).unwrap().detail,
            "4 no es menor que 3"
        );
        assert_eq!(two.active_alerts(), 2);
        // El aviso lleva lo que dijo la orden.
        let details: Vec<&str> = state
            .history
            .iter()
            .filter(|e| e.name == "dos" && e.raised)
            .map(|e| e.detail.as_str())
            .collect();
        assert!(
            details.contains(&"estado: la salida no contiene «activo» · «estado: parado»"),
            "{details:?}"
        );
        assert!(
            details.contains(&"cola: 4 no es menor que 3 · «4»"),
            "{details:?}"
        );
        assert_eq!(shown(&state, "dos", &by_file), CheckStatus::Ok);
    }
    put(&status, "estado: activo\n");
    put(&queue, "un mensaje\n");
    wait_for(&dash, "el estado y la cola se recuperan", |state| {
        up.iter().all(|name| !host(state, name).alerts.any())
    });

    // --- 4. Tiempo máximo agotado --------------------------------------------
    let events_before = check_events(&dash.state()).len();
    std::fs::write(&stuck, "").unwrap();
    wait_for(&dash, "la lenta agota su tiempo", |state| {
        host(state, "uno").check(slow.id).unwrap().alerted
    });
    {
        let state = dash.state();
        let row = host(&state, "uno").check(slow.id).unwrap();
        assert_eq!(row.status, CheckStatus::Failing);
        assert_eq!(row.detail, "no terminó en 1 s");
        let alert = state.history.back().unwrap();
        assert_eq!(
            (alert.name.as_str(), alert.check.as_deref(), alert.raised),
            ("uno", Some("lenta"), true)
        );
        assert_eq!(alert.detail, "lenta: no terminó en 1 s");
    }
    // Las demás comprobaciones del equipo siguen a lo suyo, y la que se
    // atasca no se queda en marcha en el servidor ni se amontona.
    wait_runs(&dash, &["uno"], &slow, 3);
    wait_runs(&dash, &["uno"], &by_file, 2);
    let left = running("sleep 31337");
    assert!(left <= 2, "las órdenes atascadas se amontonan: {left}");
    std::fs::remove_file(&stuck).unwrap();
    wait_for(&dash, "la lenta se recupera", |state| {
        let row = host(state, "uno").check(slow.id).unwrap();
        row.status == CheckStatus::Ok && !row.alerted
    });
    wait_until("ninguna orden atascada en el servidor", || {
        running("sleep 31337") == 0
    });
    assert_eq!(
        check_events(&dash.state()).len(),
        events_before + 2,
        "una alerta y su resolución"
    );
    assert_eq!(accepted(&log), 1 + 3, "agotar el tiempo no reconecta");
    assert_eq!(connections(&sshd), 3);

    // --- 5. Un equipo cae: sus comprobaciones no se saben, no fallan ---------
    dash.take_news();
    let events_before = check_events(&dash.state()).len();
    relay.down();
    wait_for(&dash, "el inestable cae", |state| {
        let h = host(state, "inestable");
        matches!(h.link, Link::Down(_)) && h.alerts.is_active(AlertKind::Unreachable)
    });
    // Mientras está caído, el servicio se para en todos.
    std::fs::remove_file(&service).unwrap();
    wait_for(&dash, "falla donde hay conexión", |state| {
        ["uno", "dos"]
            .iter()
            .all(|name| host(state, name).check(by_file.id).unwrap().alerted)
    });
    wait_runs(&dash, &["uno", "dos"], &by_file, 3);
    {
        let state = dash.state();
        let down = host(&state, "inestable");
        for check in [&by_file, &by_text, &by_number] {
            assert_eq!(shown(&state, "inestable", check), CheckStatus::Unknown);
        }
        let row = down.check(by_file.id).unwrap();
        assert!(!row.alerted && row.streak == 0, "{row:?}");
        assert!(!down.alerts.is_active(AlertKind::Check));
        assert!(down.alerts.is_active(AlertKind::Unreachable));
        let events = check_events(&state);
        assert_eq!(events.len(), events_before + 2, "{}", describe(&state));
        assert!(
            events[events_before..]
                .iter()
                .all(|(name, _, _)| name != "inestable")
        );
        assert_eq!(state.failing_checks(), 2);
    }
    // Vuelve: se le ejecutan otra vez y, como sigue mal, salta también allí.
    relay.up();
    wait_for(&dash, "el inestable vuelve y su servicio falla", |state| {
        let h = host(state, "inestable");
        h.link == Link::Online && h.check(by_file.id).unwrap().alerted
    });
    assert_eq!(
        accepted(&log),
        1 + 4,
        "una sola conexión nueva: la del que volvió"
    );
    std::fs::write(&service, "").unwrap();
    wait_for(&dash, "todo bien otra vez", |state| {
        up.iter().all(|name| !host(state, name).alerts.any())
    });
    {
        let state = dash.state();
        let events = check_events(&state);
        assert_eq!(events.len(), events_before + 6, "{}", describe(&state));
        assert_eq!(state.failing_checks(), 0);
    }

    // --- 6. Quitar una comprobación deja de ejecutarla -----------------------
    dash.set_checks(std::slice::from_ref(&by_text), |_, _| true);
    {
        let state = dash.state();
        assert_eq!(state.checks.len(), 1);
        assert!(state.hosts.iter().all(|h| h.checks.len() == 1));
    }
    // (La que estuviera a medias termina; después, ni una más.)
    wait_runs(&dash, &up, &by_text, 2);
    let executed = std::fs::read_to_string(&runs).unwrap().lines().count();
    wait_runs(&dash, &up, &by_text, 4);
    assert_eq!(
        std::fs::read_to_string(&runs).unwrap().lines().count(),
        executed,
        "la comprobación quitada se sigue ejecutando"
    );
    // «Comprobar ahora» no espera al intervalo.
    let lazy = CheckSpec {
        every: Duration::from_secs(3600),
        ..by_file.clone()
    };
    dash.set_checks(std::slice::from_ref(&lazy), |_, _| true);
    wait_for(&dash, "la perezosa se ejecuta al llegar", |state| {
        up.iter()
            .all(|name| host(state, name).check(lazy.id).unwrap().status == CheckStatus::Ok)
    });
    let executed = std::fs::read_to_string(&runs).unwrap().lines().count();
    dash.check_now(None);
    wait_runs(&dash, &up, &lazy, 1);
    assert_eq!(
        std::fs::read_to_string(&runs).unwrap().lines().count(),
        executed + 3
    );
    assert_eq!(accepted(&log), 1 + 4);
    assert_eq!(connections(&sshd), 3);
    drop(dash);
    wait_until("ninguna conexión abierta", || connections(&sshd) == 0);

    // --- 7. Con más equipos que conexiones, se ejecutan cuando les toca ------
    let before = accepted(&log);
    let names = ["a", "b", "c", "d", "e"];
    let dash = Dashboard::start(
        rt.handle(),
        names.iter().map(|name| job(name, port)).collect(),
        prompter(answers(true, &[])),
        &DashboardSettings {
            max_connections: 2,
            ..settings.clone()
        },
        options(),
    );
    std::fs::remove_file(&service).unwrap();
    dash.set_checks(std::slice::from_ref(&by_file), |_, _| true);
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        {
            let state = dash.state();
            let busy = state
                .hosts
                .iter()
                .filter(|h| matches!(h.link, Link::Connecting(_) | Link::Online))
                .count();
            assert!(busy <= 2, "más conexiones que el tope:{}", describe(&state));
            // Cada equipo, en sus turnos, confirma el fallo y avisa; y lo
            // que se supo se sigue viendo mientras espera el siguiente.
            if state.hosts.iter().all(|h| {
                let row = h.check(by_file.id).unwrap();
                row.alerted && h.check_status(row) == CheckStatus::Failing
            }) && accepted(&log) >= before + 7
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "no se turnan:{}",
                describe(&state)
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(connections(&sshd) <= 2);
    {
        let state = dash.state();
        let events = check_events(&state);
        assert_eq!(events.len(), 5, "un aviso por equipo:{}", describe(&state));
        assert_eq!(state.failing_checks(), 5);
    }
    drop(dash);
    wait_until("ninguna conexión abierta", || connections(&sshd) == 0);
}
