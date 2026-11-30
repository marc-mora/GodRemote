//! Barra de información del servidor contra un `sshd` real: la consulta
//! viaja por un canal aparte de la conexión, da datos coherentes con los de
//! este equipo y deja de ejecutarse en el servidor al soltarla. Los paneles
//! de detalle reciben lo suyo mientras se piden y lo dejan de pedir al
//! cerrarse.
//!
//! Se omite si no hay `sshd` o no se ejecuta como root.
#![cfg(unix)]

mod common;

use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::monitor::{self, Detail, DetailKind, Monitor, ServerBar, Stats};
use godremote::ssh::{self, Credentials, Endpoint};

/// Pide el detalle (como hace un panel abierto en cada fotograma) hasta que
/// llega una muestra que cumple la condición.
fn wait_detail(monitor: &mut Monitor, kind: DetailKind, ready: impl Fn(&Detail) -> bool) -> Detail {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        monitor.want_detail(kind);
        monitor.poll();
        if let Some(probe) = monitor.detail(kind) {
            if let Some(error) = &probe.error {
                panic!("{kind:?}: la consulta falló: {error}");
            }
            if let Some(detail) = probe.detail.as_ref().filter(|d| ready(d)) {
                return detail.clone();
            }
        }
        assert!(
            Instant::now() < deadline,
            "{kind:?}: sin datos a tiempo; último: {:?}",
            monitor.detail(kind).and_then(|p| p.detail.as_ref())
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Espera a que no quede en el servidor ninguna consulta de detalle de ese
/// tipo (las órdenes llevan `detalle=<tipo>` para reconocerlas), pidiendo
/// mientras tanto `keep` (otro panel abierto) o nada (panel cerrado).
fn wait_detail_gone(monitor: &mut Monitor, server: u32, marker: &str, keep: Option<DetailKind>) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(kind) = keep {
            monitor.want_detail(kind);
        }
        monitor.poll();
        if detail_probes(server, marker) == 0 {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{marker}: la consulta de detalle sigue en el servidor"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Lo de cada panel llega por la conexión real.
fn check_details(monitor: &mut Monitor, server: u32) {
    // Memoria y red salen de la consulta de la barra.
    let stats = wait_stats(monitor, "memoria y red", |s| {
        s.memory_info.is_some() && s.interfaces.iter().any(|i| i.rates.is_some())
    });
    let memory = stats.memory_info.unwrap();
    assert!(
        memory.total > 0 && memory.available <= memory.total && memory.free <= memory.total,
        "{memory:?}"
    );
    let lo = stats.interfaces.iter().find(|i| i.name == "lo");
    assert!(lo.is_some_and(|lo| !lo.counted), "{:?}", stats.interfaces);
    assert!(!monitor.history.is_empty());
    assert!(monitor.history.iter().any(|p| p.memory.is_some()));

    // Discos: todos, con su tipo.
    let disks = wait_detail(monitor, DetailKind::Disks, |_| true);
    let root = disks.disks.iter().find(|d| d.mount == "/");
    assert!(
        root.is_some_and(|d| !d.kind.is_empty() && d.total > 0),
        "{disks:?}"
    );

    // Al pasar a otro panel, la consulta anterior se suelta.
    assert!(detail_probes(server, "detalle=discos") >= 1);
    let procs = wait_detail(monitor, DetailKind::Processes, |d| !d.by_cpu.is_empty());
    wait_detail_gone(
        monitor,
        server,
        "detalle=discos",
        Some(DetailKind::Processes),
    );
    assert!(monitor.detail(DetailKind::Processes).is_some());
    assert!(procs.by_cpu.len() <= monitor::TOP_PROCESSES, "{procs:?}");
    assert!(!procs.by_memory.is_empty(), "{procs:?}");
    assert!(
        procs.by_memory.windows(2).all(|w| w[0].rss >= w[1].rss),
        "{procs:?}"
    );
    assert!(
        procs.by_cpu.windows(2).all(|w| w[0].cpu >= w[1].cpu),
        "{procs:?}"
    );
    assert!(
        procs
            .by_memory
            .iter()
            .all(|p| p.pid > 0 && !p.user.is_empty() && !p.command.is_empty()),
        "{procs:?}"
    );

    // CPU: el uso de cada núcleo llega con la segunda muestra.
    let cpu = wait_detail(monitor, DetailKind::Cpu, |d| !d.cores.is_empty());
    assert_eq!(cpu.cores.len(), cpu.core_count, "{cpu:?}");
    assert!(
        cpu.cores.iter().all(|c| (0.0..=100.0).contains(c)),
        "{cpu:?}"
    );
    assert!(cpu.core_count >= 1, "{cpu:?}");

    // Sistema: versión del núcleo y, si hay `ip`, las direcciones.
    let system = wait_detail(monitor, DetailKind::System, |_| true);
    assert!(!system.kernel_version.is_empty(), "{system:?}");
    if find_program("ip").is_some() {
        assert!(
            system
                .addresses
                .iter()
                .any(|a| a.address.starts_with("127.0.0.1") && a.interface == "lo"),
            "{system:?}"
        );
    }

    // Usuarios: llega la muestra (sin terminales con pty puede no haber
    // nadie anotado).
    let users = wait_detail(monitor, DetailKind::Users, |_| true);
    assert!(users.logins.len() <= monitor::MAX_LOGINS);

    // Al cerrar el panel, la consulta deja de ejecutarse en el servidor.
    assert!(detail_probes(server, "detalle=usuarios") >= 1);
    wait_detail_gone(monitor, server, "detalle=usuarios", None);
    assert!(monitor.detail(DetailKind::Users).is_none());
}

/// Espera a que la consulta entregue una muestra que cumpla la condición.
fn wait_stats(monitor: &mut Monitor, what: &str, ready: impl Fn(&Stats) -> bool) -> Stats {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        monitor.poll();
        if let Some(error) = &monitor.error {
            panic!("{what}: la consulta falló: {error}");
        }
        if let Some(stats) = monitor.stats.as_ref().filter(|s| ready(s)) {
            return stats.clone();
        }
        assert!(
            Instant::now() < deadline,
            "{what}: sin datos a tiempo; último: {:?}",
            monitor.stats
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Procesos del servidor que siguen ejecutando la consulta.
fn probes_running(marker: &str) -> usize {
    let out = Command::new("pgrep").args(["-f", marker]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().count()
}

/// `true` si el proceso `pid` desciende de `ancestor` (según /proc).
fn descends_from(pid: u32, ancestor: u32) -> bool {
    let mut pid = pid;
    for _ in 0..64 {
        if pid == ancestor {
            return true;
        }
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        // «pid (nombre) estado ppid …»; el nombre puede llevar espacios.
        let parent = stat
            .rsplit_once(") ")
            .and_then(|(_, rest)| rest.split_whitespace().nth(1))
            .and_then(|p| p.parse().ok());
        match parent {
            Some(parent) if parent > 1 => pid = parent,
            _ => return false,
        }
    }
    false
}

/// Consultas de detalle de ese tipo que ejecuta el `sshd` de la prueba (no
/// cuentan las de otro GodRemote que esté abierto en este equipo).
fn detail_probes(server: u32, marker: &str) -> usize {
    let out = Command::new("pgrep").args(["-f", marker]).output().unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .filter(|pid| descends_from(*pid, server))
        .count()
}

#[test]
fn server_info_over_a_real_connection() {
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: único test de este binario; aún no hay otros hilos.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
    let authorized = dir.path().join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let (sshd, port, _log) = start_sshd(dir.path(), &authorized, "");
    let user = String::from_utf8_lossy(&Command::new("id").arg("-un").output().unwrap().stdout)
        .trim()
        .to_string();
    let session = Session {
        host: "127.0.0.1".into(),
        port,
        username: user,
        auth: AuthMethod::Key,
        key_path: key.path.display().to_string(),
        ..Default::default()
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let connected = rt
        .block_on(ssh::connect_endpoint(
            &Endpoint::direct(session, Credentials::default()),
            &prompter(answers(true, &[])),
            &|_: String| {},
        ))
        .expect("conexión SSH");

    // Una ruta poco habitual sirve para reconocer el proceso de la consulta.
    let marker_dir = dir.path().join("disco-de-prueba");
    std::fs::create_dir(&marker_dir).unwrap();
    let marker = marker_dir.display().to_string();
    assert!(monitor::valid_disk(&marker), "{marker}");
    let config = ServerBar {
        interval: 1,
        disks: vec!["/".into(), marker.clone()],
        ..Default::default()
    };
    let waker: ssh::Waker = Arc::new(|| {});
    let mut probe = monitor::spawn(
        rt.handle(),
        connected.handle.clone(),
        &config,
        waker.clone(),
    );
    assert!(!probe.is_stale(&config));

    // Primera muestra: lo que no depende de comparar con otra.
    let first = wait_stats(&mut probe, "primera muestra", |_| true);
    let hostname = String::from_utf8_lossy(&Command::new("hostname").output().unwrap().stdout)
        .trim()
        .to_string();
    assert_eq!(first.host, hostname);
    assert!(first.kernel.starts_with("Linux"), "{first:?}");
    assert!(
        !first.time.is_empty() && !first.arch.is_empty(),
        "{first:?}"
    );
    let (used, total) = first.memory.expect("memoria");
    assert!(total > 100_000 && used > 0 && used < total, "{first:?}");
    let root = first
        .disks
        .iter()
        .find(|d| d.mount == "/")
        .expect("disco raíz");
    assert!(root.total > 0 && root.available <= root.total, "{root:?}");
    assert!(first.cores.is_some_and(|c| c >= 1), "{first:?}");
    assert!(
        first.uptime_secs.is_some() && first.load.is_some(),
        "{first:?}"
    );
    assert!(first.processes.is_some_and(|p| p > 3), "{first:?}");

    // Las siguientes ya traen el uso de CPU y el tráfico de red.
    let later = wait_stats(&mut probe, "segunda muestra", |s| s.cpu.is_some());
    let cpu = later.cpu.unwrap();
    assert!((0.0..=100.0).contains(&cpu), "{later:?}");
    if std::fs::read_to_string("/proc/net/dev").is_ok_and(|t| t.lines().count() > 3) {
        assert!(later.network.is_some(), "{later:?}");
    }
    eprintln!(
        "servidor: {} · {} · CPU {cpu:.0} % · memoria {}/{} · / libre {}",
        later.host,
        later.os,
        monitor::format_kb(used),
        monitor::format_kb(total),
        monitor::format_kb(root.available),
    );

    // Cambiar el intervalo o los discos obliga a relanzar la consulta.
    let changed = ServerBar {
        interval: 2,
        ..config.clone()
    };
    assert!(probe.is_stale(&changed));

    // Al soltarla, el bucle deja de ejecutarse en el servidor.
    assert!(
        probes_running(&marker) >= 1,
        "la consulta no está en marcha"
    );
    drop(probe);
    let deadline = Instant::now() + Duration::from_secs(15);
    while probes_running(&marker) > 0 {
        assert!(
            Instant::now() < deadline,
            "la consulta sigue ejecutándose en el servidor"
        );
        std::thread::sleep(Duration::from_millis(100));
    }

    // La conexión sigue sirviendo para otra consulta (y para el terminal).
    let mut again = monitor::spawn(rt.handle(), connected.handle.clone(), &changed, waker);
    wait_stats(&mut again, "consulta relanzada", |s| !s.host.is_empty());

    // Los paneles de detalle.
    check_details(&mut again, sshd.0.id());

    // Con la conexión cerrada, el detalle lo dice en lugar de esperar.
    drop(connected);
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        again.want_detail(DetailKind::Disks);
        again.poll();
        if again
            .detail(DetailKind::Disks)
            .is_some_and(|p| p.error.is_some())
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "sin conexión, el detalle no avisa"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}
