//! Diagnóstico de conexión contra un `sshd` real de OpenSSH: conexión
//! correcta (todos los pasos en verde), clave nueva sin guardarla, puerto
//! cerrado, nombre que no resuelve, clave de host cambiada, contraseña
//! incorrecta y a través de un salto; y que el informe no lleve la
//! contraseña ni, al ocultarlas, las direcciones.
//!
//! Se omite si no hay `sshd` o no se ejecuta como root.
#![cfg(unix)]

mod common;

use common::{answers, find_program, free_port, is_root, prompter, start_sshd};
use godremote::diagnostics::{self, Plan, Report, Status};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Protocol, Session};
use godremote::ssh::Credentials;

/// Contraseña que se prueba (y que el servidor rechaza: root no tiene).
const WRONG_PASSWORD: &str = "contraseña-de-prueba-incorrecta";

fn statuses(report: &Report) -> Vec<(String, Status)> {
    report
        .steps()
        .map(|step| (step.title.clone(), step.status))
        .collect()
}

fn step<'a>(report: &'a Report, title: &str) -> &'a diagnostics::Step {
    report
        .step(title)
        .unwrap_or_else(|| panic!("no está el paso «{title}»:\n{}", report.text(false)))
}

/// Todos los pasos en verde (o de solo información).
fn all_green(report: &Report) {
    for (title, status) in statuses(report) {
        assert!(
            matches!(status, Status::Ok | Status::Info),
            "«{title}» está en {status:?}:\n{}",
            report.text(false)
        );
    }
    assert_eq!(
        report.verdict,
        Some((Status::Ok, "Todo correcto".into())),
        "{}",
        report.text(false)
    );
}

#[test]
fn diagnostics_against_sshd() {
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ser root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let known_hosts = dir.path().join("known_hosts");
    // SAFETY: única prueba de este binario; aún no hay otros hilos.
    unsafe {
        std::env::set_var("GODREMOTE_KNOWN_HOSTS", &known_hosts);
        std::env::set_var("GODREMOTE_HOME", dir.path().join("perfil"));
    }
    let key = keys::generate(
        dir.path(),
        "id_cliente",
        KeyAlgorithm::Ed25519,
        "prueba",
        None,
    )
    .unwrap();
    let authorized = dir.path().join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    // SFTP, y contraseña para root (que no tiene ninguna: siempre falla).
    let (_sshd, port, _log) = start_sshd(
        dir.path(),
        &authorized,
        "Subsystem sftp internal-sftp\nMatch Address 127.0.0.1\n  PasswordAuthentication yes\n  \
         PermitRootLogin yes\n",
    );
    let user = std::process::Command::new("id")
        .arg("-un")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap();
    let session = |name: &str, protocol: Protocol| Session {
        name: name.into(),
        protocol,
        host: "127.0.0.1".into(),
        port,
        username: user.clone(),
        auth: AuthMethod::Key,
        key_path: key.path.display().to_string(),
        ..Default::default()
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let ask = answers(true, &[]);
    let prompter = prompter(ask.clone());
    let diagnose = |plan: Plan| rt.block_on(diagnostics::run(plan, &prompter));

    // --- Clave nueva, sin probar la autenticación: ni se pregunta ni se
    // guarda, y no se envía nada más que el usuario.
    let report = diagnose(Plan::new(
        session("web", Protocol::Ssh),
        Credentials::default(),
    ))
    .report;
    assert_eq!(step(&report, "Clave del servidor").status, Status::Warn);
    assert_eq!(step(&report, "Saludo SSH").status, Status::Ok);
    assert!(
        step(&report, "Saludo SSH").lines[0].contains("SSH-2.0-OpenSSH"),
        "{}",
        report.text(false)
    );
    let methods = step(&report, "Métodos de autenticación");
    assert_eq!(methods.status, Status::Ok);
    assert!(
        methods.lines[0].contains("publickey"),
        "{:?}",
        methods.lines
    );
    assert_eq!(step(&report, "Autenticación").status, Status::Skipped);
    assert_eq!(
        step(&report, "Canal de sesión y orden de prueba").status,
        Status::Skipped
    );
    assert_eq!(ask.hosts(), 0);
    assert!(
        !known_hosts.exists(),
        "el diagnóstico no debe guardar la clave"
    );

    // --- Probando la autenticación, la clave nueva se pregunta (y se guarda,
    // como al conectar); la segunda vez ya coincide y todo está en verde.
    let mut plan = Plan::new(session("web", Protocol::Ssh), Credentials::default());
    plan.test_auth = true;
    let first = diagnose(plan.clone()).report;
    assert_eq!(ask.hosts(), 1);
    assert_eq!(step(&first, "Clave del servidor").status, Status::Ok);
    let report = diagnose(plan.clone()).report;
    assert_eq!(ask.hosts(), 1);
    all_green(&report);
    assert!(
        step(&report, "Clave del servidor").lines[1].contains("Coincide"),
        "{:?}",
        step(&report, "Clave del servidor").lines
    );
    let algorithms = step(&report, "Algoritmos acordados");
    assert!(
        algorithms
            .lines
            .iter()
            .any(|l| l.starts_with("Intercambio de claves: ")),
        "{:?}",
        algorithms.lines
    );
    assert_eq!(
        step(&report, "Canal de sesión y orden de prueba").lines,
        ["El servidor ha abierto un canal y ha ejecutado «true» (código 0)"]
    );
    // El informe, ocultando: ni direcciones, ni el usuario, ni rutas.
    let hidden = report.text(true);
    for gone in ["127.0.0.1", key.path.to_str().unwrap(), "web"] {
        assert!(!hidden.contains(gone), "«{gone}» en:\n{hidden}");
    }
    assert!(
        !hidden.contains(&format!("«{user}»")) && !hidden.contains(&format!("Usuario: {user}")),
        "{hidden}"
    );
    for marker in ["ip-1", "equipo-1", "usuario-1", "ruta-1"] {
        assert!(hidden.contains(marker), "falta {marker} en:\n{hidden}");
    }
    let shown = report.text(false);
    assert!(shown.contains("127.0.0.1") && shown.contains("Resultado: ✔ Todo correcto"));

    // --- SFTP: el subsistema en lugar de la orden.
    let mut sftp = Plan::new(session("ficheros", Protocol::Sftp), Credentials::default());
    sftp.test_auth = true;
    let report = diagnose(sftp).report;
    all_green(&report);
    assert_eq!(
        step(&report, "Canal SFTP").lines,
        ["El servidor ha abierto el subsistema SFTP"]
    );

    // --- Puerto cerrado.
    let mut closed = session("cerrado", Protocol::Ssh);
    closed.port = free_port();
    let report = diagnose(Plan::new(closed, Credentials::default())).report;
    let tcp = step(&report, "TCP");
    assert_eq!(tcp.status, Status::Fail);
    assert!(
        tcp.lines.iter().any(|l| l.contains("rechazada")),
        "{:?}",
        tcp.lines
    );
    assert!(report.step("Saludo SSH").is_none());
    assert_eq!(report.verdict.as_ref().unwrap().0, Status::Fail);
    assert!(report.verdict.as_ref().unwrap().1.contains("«TCP»"));

    // --- Un nombre que no existe.
    let mut nowhere = session("ninguno", Protocol::Ssh);
    nowhere.host = "no-existe.invalid".into();
    let report = diagnose(Plan::new(nowhere, Credentials::default())).report;
    let dns = step(&report, "DNS");
    assert_eq!(dns.status, Status::Fail, "{}", report.text(false));
    assert!(dns.meaning.is_some() && dns.advice.is_some());
    assert!(report.step("TCP").is_none());
    assert!(!report.text(true).contains("no-existe.invalid"));

    // --- Clave de host cambiada: se dice cuál había, y no se sigue.
    let saved = std::fs::read(&known_hosts).unwrap();
    let other = keys::generate(dir.path(), "otra_clave", KeyAlgorithm::Ed25519, "", None).unwrap();
    let other_key = russh::keys::PublicKey::from_openssh(&other.public_openssh).unwrap();
    std::fs::remove_file(&known_hosts).unwrap();
    russh::keys::known_hosts::learn_known_hosts_path("127.0.0.1", port, &other_key, &known_hosts)
        .unwrap();
    let report = diagnose(Plan::new(
        session("web", Protocol::Ssh),
        Credentials::default(),
    ))
    .report;
    let host_key = step(&report, "Clave del servidor");
    assert_eq!(host_key.status, Status::Fail, "{}", report.text(false));
    let old = other_key.fingerprint(russh::keys::HashAlg::Sha256);
    assert!(
        host_key
            .lines
            .iter()
            .any(|l| l.contains(&format!("La guardada en known_hosts es otra: {old}"))),
        "{:?}",
        host_key.lines
    );
    // El consejo es conectar y decidir allí, no tocar el fichero a mano.
    let advice = host_key.advice.as_deref().unwrap();
    assert!(
        advice.contains("conéctate a ese equipo") && !advice.contains("ssh-keygen"),
        "{advice}"
    );
    assert_eq!(step(&report, "Saludo SSH").status, Status::Ok);
    assert!(report.step("Métodos de autenticación").is_none());
    // Y una marcada como revocada tampoco vale, aunque sea la suya.
    let mut revoked = b"@revoked * ".to_vec();
    revoked.extend(saved.split_inclusive(|b| *b == b' ').skip(1).flatten());
    std::fs::write(&known_hosts, revoked).unwrap();
    let report = diagnose(Plan::new(
        session("web", Protocol::Ssh),
        Credentials::default(),
    ))
    .report;
    let host_key = step(&report, "Clave del servidor");
    assert_eq!(host_key.status, Status::Fail, "{}", report.text(false));
    assert!(
        host_key.lines.iter().any(|l| l.contains("@revoked")),
        "{:?}",
        host_key.lines
    );
    assert!(report.step("Métodos de autenticación").is_none());
    std::fs::write(&known_hosts, saved).unwrap();

    // --- Contraseña incorrecta: un solo intento, sin preguntar otra, y la
    // contraseña no sale en el informe.
    let mut by_password = session("web", Protocol::Ssh);
    by_password.auth = AuthMethod::Password;
    by_password.key_path.clear();
    let mut plan = Plan::new(
        by_password,
        Credentials {
            password: Some(WRONG_PASSWORD.into()),
            ..Default::default()
        },
    );
    plan.test_auth = true;
    let report = diagnose(plan).report;
    let auth = step(&report, "Autenticación");
    assert_eq!(auth.status, Status::Fail, "{}", report.text(false));
    assert!(
        auth.lines
            .iter()
            .any(|l| l.contains("contraseña incorrecta")),
        "{:?}",
        auth.lines
    );
    assert!(auth.advice.is_some());
    assert_eq!(ask.secrets_asked(), 0);
    assert!(step(&report, "Métodos de autenticación").lines[0].contains("password"));
    for hide in [false, true] {
        let text = report.text(hide);
        assert!(!text.contains(WRONG_PASSWORD), "{text}");
        assert!(text.contains("Contraseña: guardada en el baúl"), "{text}");
    }
    assert!(report.step("Canal de sesión y orden de prueba").is_none());

    // --- A través de un salto (el mismo servidor hace de bastión).
    let hop = session("bastión", Protocol::Ssh);
    let mut target = session("destino", Protocol::Ssh);
    target.jumps = vec![hop.id];
    let mut plan = Plan::new(target, Credentials::default());
    plan.hops = vec![(hop, Credentials::default())];
    plan.test_auth = true;
    let report = diagnose(plan.clone()).report;
    all_green(&report);
    let titles: Vec<String> = report
        .sections
        .iter()
        .map(|s| diagnostics::plain(&s.title))
        .collect();
    assert_eq!(
        titles,
        [
            "Configuración".to_string(),
            format!("Salto 1 de 1: bastión (127.0.0.1:{port})"),
            format!("Destino: destino (127.0.0.1:{port})"),
        ]
    );
    let destination = &report.sections[2];
    assert_eq!(
        destination.steps[0].title,
        "Conexión desde el salto anterior"
    );
    assert!(destination.steps.iter().all(|s| s.title != "DNS"));
    assert!(
        report.sections[1]
            .steps
            .iter()
            .any(|s| s.title == "Autenticación"),
        "{}",
        report.text(false)
    );
    let hidden = report.text(true);
    assert!(
        !hidden.contains("127.0.0.1") && !hidden.contains("bastión"),
        "{hidden}"
    );
    assert!(hidden.contains("Salto 1 de 1: equipo-"), "{hidden}");
    // «destino» es también una palabra del informe: solo cambia el nombre.
    assert!(hidden.contains("== Destino: equipo-"), "{hidden}");

    // Sin probar la autenticación no se pasa del salto.
    plan.test_auth = false;
    let report = diagnose(plan).report;
    assert_eq!(report.sections.len(), 2, "{}", report.text(false));
    assert_eq!(
        step(&report, "Seguir hasta el destino").status,
        Status::Skipped
    );
}
