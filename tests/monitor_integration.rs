//! Barra de información del servidor contra un `sshd` real: la consulta
//! viaja por un canal aparte de la conexión, da datos coherentes con los de
//! este equipo y deja de ejecutarse en el servidor al soltarla. Los paneles
//! de detalle reciben lo suyo mientras se piden y lo dejan de pedir al
//! cerrarse.
//!
//! Con dos servidores: la ruta propia de un equipo solo se consulta en ese
//! equipo, y un disco lleno que nadie ha puesto en la lista (un ext4 en un
//! dispositivo de bucle, si se puede montar) sale en los avisos.
//!
//! Se omite si no hay `sshd` o no se ejecuta como root.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session, Tree};
use godremote::monitor::hosts::{self, Source};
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

/// Un sistema de ficheros ext4 de unos megas, montado en un dispositivo de
/// bucle y lleno hasta arriba. Al soltarlo se desmonta.
struct FullDisk {
    mount: PathBuf,
}

impl FullDisk {
    /// `None` si este equipo no deja (sin `mkfs.ext4`, sin dispositivos de
    /// bucle, en un contenedor sin permisos…).
    fn new(dir: &Path) -> Option<Self> {
        find_program("mkfs.ext4")?;
        let image = dir.join("lleno.img");
        let mount = dir.join("disco-lleno");
        std::fs::create_dir(&mount).ok()?;
        std::fs::File::create(&image)
            .ok()?
            .set_len(8 * 1024 * 1024)
            .ok()?;
        let ok = |cmd: &mut Command| cmd.output().is_ok_and(|o| o.status.success());
        if !ok(Command::new("mkfs.ext4").args(["-q", "-F"]).arg(&image)) {
            return None;
        }
        if !ok(Command::new("mount")
            .args(["-o", "loop"])
            .arg(&image)
            .arg(&mount))
        {
            return None;
        }
        let disk = Self { mount };
        // Hasta que no quepa más (también lo reservado: somos root).
        let _ = Command::new("dd")
            .args(["if=/dev/zero", "bs=64k"])
            .arg(format!("of={}", disk.mount.join("relleno").display()))
            .output();
        let _ = Command::new("sync").output();
        Some(disk)
    }
}

impl Drop for FullDisk {
    fn drop(&mut self) {
        let _ = Command::new("umount").arg("-l").arg(&self.mount).output();
    }
}

/// Dos equipos (dos servidores): uno con su propia configuración de la
/// barra y otro con la general. Cada ruta se consulta solo donde toca, y
/// cambiar la propia relanza solo la consulta de ese equipo.
fn per_host_bars(dir: &Path, rt: &tokio::runtime::Runtime, first: &Session, first_sshd: u32) {
    let second_dir = dir.join("segundo");
    std::fs::create_dir(&second_dir).unwrap();
    let (second_sshd, second_port, _log) =
        start_sshd(&second_dir, &dir.join("authorized_keys"), "");
    let mut tree = Tree::default();
    let folder = tree.add_folder(None, "Servidores");
    let own_host = Session {
        name: "propio".into(),
        ..first.clone()
    };
    let general_host = Session {
        name: "general".into(),
        port: second_port,
        id: uuid::Uuid::new_v4(),
        ..first.clone()
    };
    tree.upsert_session(Some(folder), own_host.clone());
    tree.upsert_session(Some(folder), general_host.clone());

    // Rutas poco habituales para reconocer cada consulta en el servidor.
    let path = |name: &str| {
        let p = dir.join(name);
        std::fs::create_dir_all(&p).unwrap();
        let p = p.display().to_string();
        assert!(monitor::valid_disk(&p), "{p}");
        p
    };
    let (own_path, general_path, changed_path) = (
        path("ruta-propia"),
        path("ruta-general"),
        path("ruta-cambiada"),
    );
    let general = ServerBar {
        interval: 1,
        disks: vec!["/".into(), general_path.clone()],
        ..Default::default()
    };
    assert!(hosts::set_host(
        &mut tree,
        own_host.id,
        Some(ServerBar {
            disks: vec!["/".into(), own_path.clone()],
            ..general.clone()
        })
    ));
    assert_eq!(
        hosts::for_session(&tree, &general, &own_host).1,
        Source::Host
    );
    assert_eq!(
        hosts::for_session(&tree, &general, &general_host).1,
        Source::General
    );

    // Un disco lleno que nadie ha puesto en la lista (antes de lanzar las
    // consultas: el primer repaso de todos los discos va en la primera
    // muestra).
    let full = FullDisk::new(dir);
    if full.is_none() {
        eprintln!("OMITIDO el disco lleno: no se puede montar un ext4 en un dispositivo de bucle");
    }

    let connect = |session: &Session| {
        rt.block_on(ssh::connect_endpoint(
            &Endpoint::direct(session.clone(), Credentials::default()),
            &prompter(answers(true, &[])),
            &|_: String| {},
        ))
        .expect("conexión SSH")
    };
    let (own_conn, general_conn) = (connect(&own_host), connect(&general_host));
    let waker: ssh::Waker = Arc::new(|| {});
    // Como hace la aplicación en cada vuelta: la configuración de cada uno
    // sale del árbol.
    let spawn = |tree: &Tree, session: &Session, conn: &ssh::Connected| {
        let config = hosts::for_session(tree, &general, session).0;
        monitor::spawn(rt.handle(), conn.handle.clone(), config, waker.clone())
    };
    let mut own_probe = spawn(&tree, &own_host, &own_conn);
    let mut general_probe = spawn(&tree, &general_host, &general_conn);
    wait_stats(&mut own_probe, "equipo con barra propia", |_| true);
    let stats = wait_stats(&mut general_probe, "equipo con la general", |s| {
        full.as_ref().is_none_or(|f| {
            let mount = f.mount.display().to_string();
            s.mounted.iter().any(|d| d.mount == mount)
        })
    });

    // Cada ruta, solo en su servidor.
    let (own_server, general_server) = (first_sshd, second_sshd.0.id());
    assert!(detail_probes(own_server, &own_path) >= 1);
    assert_eq!(detail_probes(general_server, &own_path), 0);
    assert!(detail_probes(general_server, &general_path) >= 1);
    assert_eq!(detail_probes(own_server, &general_path), 0);

    // El disco lleno sale en los avisos aunque no esté en la lista; la
    // raíz, que sí está, no se repite por salir también en el repaso.
    if let Some(full) = &full {
        let mount = full.mount.display().to_string();
        let config = hosts::for_session(&tree, &general, &general_host).0;
        let alerts = monitor::alerts::alerts(&stats, &general_probe.history, config);
        let alert = alerts.iter().find(|a| a.label == mount);
        assert!(
            alert.is_some_and(|a| a.unlisted && a.critical && a.percent >= 99.0),
            "{alerts:?}\n{:?}",
            stats.mounted
        );
        assert!(
            alerts.iter().filter(|a| a.label == "/").count() <= 1,
            "{alerts:?}"
        );
        // Sin avisar de los demás discos, no sale (ni se repasan).
        let quiet = ServerBar {
            other_disks: false,
            ..config.clone()
        };
        let alerts = monitor::alerts::alerts(&stats, &general_probe.history, &quiet);
        assert!(alerts.iter().all(|a| a.label != mount), "{alerts:?}");
        assert!(general_probe.is_stale(&quiet));
    }

    // Cambiar la propia relanza solo la consulta de ese equipo, con la ruta
    // nueva y en su servidor.
    let mut changed = hosts::for_session(&tree, &general, &own_host).0.clone();
    changed.disks = vec!["/".into(), changed_path.clone()];
    hosts::set_host(&mut tree, own_host.id, Some(changed));
    assert!(own_probe.is_stale(hosts::for_session(&tree, &general, &own_host).0));
    assert!(!general_probe.is_stale(hosts::for_session(&tree, &general, &general_host).0));
    drop(own_probe);
    let mut own_probe = spawn(&tree, &own_host, &own_conn);
    wait_stats(&mut own_probe, "consulta relanzada", |_| true);
    assert!(detail_probes(own_server, &changed_path) >= 1);
    assert_eq!(detail_probes(general_server, &changed_path), 0);
    let deadline = Instant::now() + Duration::from_secs(15);
    while detail_probes(own_server, &own_path) > 0 {
        assert!(
            Instant::now() < deadline,
            "la consulta vieja sigue en el servidor"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    // Volver a la general: la consulta pasa a preguntar lo de la general.
    hosts::set_host(&mut tree, own_host.id, None);
    let back = hosts::for_session(&tree, &general, &own_host);
    assert_eq!(back, (&general, Source::General));
    assert!(own_probe.is_stale(back.0));
    drop(full);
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
            &Endpoint::direct(session.clone(), Credentials::default()),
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

    // La barra propia de un equipo y los avisos de los demás discos.
    per_host_bars(dir.path(), &rt, &session, sshd.0.id());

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
