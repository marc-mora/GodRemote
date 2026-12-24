use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::network::TcpFailure;
use super::probes::{Nego, x224};
use super::*;
use crate::model::Protocol;

fn private(values: &[(Kind, &str)]) -> Vec<(Kind, String)> {
    values.iter().map(|(k, v)| (*k, v.to_string())).collect()
}

#[test]
fn hiding_is_consistent_and_misses_no_address() {
    let mut redactor = Redactor::new(&private(&[
        (Kind::Host, "web.ejemplo.com"),
        (Kind::Host, "web"),
        (Kind::Host, "10.0.0.5"),
        (Kind::User, "ana"),
        (Kind::Folder, "Producción"),
        (Kind::Path, "/home/ana"),
    ]));
    // Un error del sistema con direcciones que nadie ha anunciado.
    let error = "No se pudo conectar a web.ejemplo.com:22: Connection refused (10.0.0.5:22, \
                 [2001:db8::7]:22, 192.168.1.20)";
    let hidden = "No se pudo conectar a equipo-1:22: Connection refused (ip-1:22, [ip-2]:22, ip-3)";
    assert_eq!(redactor.apply(&v(error)), hidden);
    // Las direcciones y los nombres con puntos se ocultan aunque no vengan
    // marcados.
    assert_eq!(redactor.apply(error), hidden);
    // El mismo valor, el mismo marcador (y los nombres sin distinguir
    // mayúsculas); otro valor, otro marcador.
    assert_eq!(
        redactor.apply(&format!(
            "{}, «{}» en {}, 10.0.0.5 y 2001:db8::7.",
            v("ana@WEB.ejemplo.com"),
            v("ana"),
            v("web")
        )),
        "usuario-1@equipo-1, «usuario-1» en equipo-2, ip-1 y ip-2."
    );
    // Rutas personales enteras, sin el punto de la frase, marcadas o no.
    assert_eq!(
        redactor.apply("elimina la línea 3 de /home/ana/.ssh/known_hosts."),
        "elimina la línea 3 de ruta-1."
    );
    assert_eq!(
        redactor.apply(&format!(
            "(clave {}: no existe) {}",
            v("~/.ssh/id_ed25519"),
            v("/home/ana/.ssh/known_hosts")
        )),
        "(clave ruta-2: no existe) ruta-1"
    );
    assert_eq!(
        redactor.apply(&format!("de la carpeta «{}»", v("Producción"))),
        "de la carpeta «carpeta-1»"
    );
    // Lo que solo se parece no se toca: otras palabras, horas, huellas,
    // versiones, ni una dirección que forma parte de otra cosa.
    for text in [
        "website anabel webs web-01 anaconda",
        "a las 10:22:03, SHA256:abcDEF09+/x, OpenSSH_9.6p1, versión 0.10.0",
        "tipo std::io::Error, ~usuario, /homeless",
        "1.2.3.4.5",
    ] {
        assert_eq!(redactor.apply(&v(text)), text);
    }
}

#[test]
fn names_that_are_words_only_go_where_they_are_marked() {
    // Equipos que se llaman como palabras del propio informe.
    let mut redactor = Redactor::new(&private(&[
        (Kind::Host, "destino"),
        (Kind::Host, "servidor"),
        (Kind::User, "proxy"),
    ]));
    assert_eq!(
        redactor.apply(&format!(
            "Destino: {} · El servidor se presenta · Proxy de salida: usuario {}",
            v("destino (servidor:22)"),
            v("proxy")
        )),
        "Destino: equipo-1 (equipo-2:22) · El servidor se presenta · Proxy de salida: usuario \
         usuario-1"
    );
    // Sin marcar, no se tocan.
    assert_eq!(
        redactor.apply("este destino, el servidor"),
        "este destino, el servidor"
    );
    // Y las marcas no se ven nunca.
    assert_eq!(plain(&v("destino")), "destino");
}

#[test]
fn an_unnamed_host_hides_its_user_and_address_apart() {
    let session = Session {
        host: "srv.lan".into(),
        username: "ana".into(),
        ..Default::default()
    };
    let text = Report::new(&Plan::new(session, Credentials::default())).text(true);
    assert!(text.contains("Equipo: usuario-1@equipo-1 (SSH)"), "{text}");
}

#[test]
fn short_values_are_hidden_only_where_they_are_names() {
    let mut redactor = Redactor::new(&private(&[(Kind::User, "jo"), (Kind::Host, "a")]));
    assert_eq!(
        redactor.apply(&v("Conectando a jo@a:22 a las tres")),
        "Conectando a usuario-1@equipo-1:22 a las tres"
    );
    assert_eq!(
        redactor.apply(&format!("Usuario: {}", v("jo"))),
        "Usuario: usuario-1"
    );
    assert_eq!(
        redactor.apply(&format!("Aceptada: Contraseña, como «{}»", v("jo"))),
        "Aceptada: Contraseña, como «usuario-1»"
    );
    assert_eq!(redactor.apply(&v("va a jo y a ella")), "va a jo y a ella");
}

fn sample_report() -> Report {
    let step = |title: &str, status: Status, elapsed: Option<u64>, lines: &[&str]| Step {
        title: title.into(),
        status,
        elapsed: elapsed.map(Duration::from_millis),
        lines: lines.iter().map(|l| l.to_string()).collect(),
        server_text: vec![],
        meaning: None,
        advice: None,
    };
    let mut tcp = step(
        "TCP",
        Status::Fail,
        Some(10_020),
        &["10.1.2.3:22: tiempo agotado"],
    );
    tcp.meaning = Some(format!("Nadie contesta en {}.", v("srv.casa")));
    tcp.advice = Some("Prueba desde otra red.".into());
    let mut greeting = step("Saludo SSH", Status::Ok, Some(35), &[]);
    greeting.server_text = vec!["Bienvenido a srv.casa".into()];
    let dns_lines = [
        format!("Direcciones de {}:", v("srv.casa")),
        format!("IPv4: {}", v("10.1.2.3")),
    ];
    let config_lines = [
        format!("Dirección: {}", v("srv.casa")),
        format!("Usuario: {}", v("ana")),
    ];
    Report {
        target: format!("{} (SSH)", v("srv.casa")),
        auth_tested: false,
        date: "2026-11-29 10:00:00".into(),
        sections: vec![
            Section {
                title: "Configuración".into(),
                steps: vec![step(
                    "Configuración resuelta",
                    Status::Info,
                    None,
                    &config_lines.each_ref().map(String::as_str),
                )],
            },
            Section {
                title: format!("Destino: {}", v("srv.casa")),
                steps: vec![
                    step(
                        "DNS",
                        Status::Ok,
                        Some(12),
                        &dns_lines.each_ref().map(String::as_str),
                    ),
                    greeting,
                    tcp,
                ],
            },
        ],
        finished: true,
        verdict: Some((
            Status::Fail,
            format!("Falla en «TCP» (Destino: {})", v("srv.casa")),
        )),
        private: private(&[(Kind::Host, "srv.casa"), (Kind::User, "ana")]),
    }
}

#[test]
fn the_report_has_its_header_steps_and_verdict() {
    let report = sample_report();
    let text = report.text(false);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "Diagnóstico de conexión de GodRemote");
    assert!(lines[1].chars().all(|c| c == '='));
    assert!(lines[2].starts_with("GodRemote ") && lines[2].contains("russh"));
    assert!(lines[3].starts_with("Sistema: "));
    for expected in [
        "Fecha: 2026-11-29 10:00:00",
        "Equipo: srv.casa (SSH)",
        "Autenticación: no probada",
        "== Configuración ==",
        "ℹ Configuración resuelta",
        "    Usuario: ana",
        "== Destino: srv.casa ==",
        "✔ DNS · 12 ms",
        "    IPv4: 10.1.2.3",
        "    > Bienvenido a srv.casa",
        "✖ TCP · 10,0 s",
        "    Qué suele significar: Nadie contesta en srv.casa.",
        "    Qué probar: Prueba desde otra red.",
        "Resultado: ✖ Falla en «TCP» (Destino: srv.casa)",
    ] {
        assert!(lines.contains(&expected), "falta {expected:?} en:\n{text}");
    }
    // Ocultando: sin nombres, direcciones ni textos del servidor, y con los
    // mismos marcadores en todo el informe.
    let hidden = report.text(true);
    for gone in ["srv.casa", "10.1.2.3", "ana", "Bienvenido"] {
        assert!(!hidden.contains(gone), "{gone} en:\n{hidden}");
    }
    for expected in [
        "Equipo: equipo-1 (SSH)",
        "    Usuario: usuario-1",
        "== Destino: equipo-1 ==",
        "    IPv4: ip-1",
        "    ip-1:22: tiempo agotado",
        "    (texto del servidor omitido)",
        "    Qué suele significar: Nadie contesta en equipo-1.",
        "Resultado: ✖ Falla en «TCP» (Destino: equipo-1)",
    ] {
        assert!(
            hidden.lines().any(|l| l == expected),
            "falta {expected:?} en:\n{hidden}"
        );
    }
}

#[test]
fn durations_read_well() {
    assert_eq!(duration_text(Duration::from_millis(35)), "35 ms");
    assert_eq!(duration_text(Duration::from_millis(2_440)), "2,4 s");
}

#[test]
fn known_secrets_never_reach_the_report() {
    let mut plan = Plan::new(Session::default(), Credentials::default());
    plan.creds.password = Some("muy-secreta-42".into());
    plan.creds.passphrase = Some("frase de paso".into());
    let report = Arc::new(Mutex::new(Report::default()));
    let rec = Recorder::new(
        &plan,
        report.clone(),
        Arc::new(Mutex::new(vec![])),
        Arc::new(|| {}),
    );
    let open = rec.begin("Paso con muy-secreta-42");
    rec.progress(open, "probando frase de paso".into());
    rec.end(
        open,
        Done::new(Status::Fail)
            .line("el servidor dijo muy-secreta-42")
            .hint("frase de paso", "nada"),
    );
    let text = lock(&report).text(false);
    assert!(
        !text.contains("muy-secreta") && !text.contains("frase de paso"),
        "{text}"
    );
    assert!(text.contains("••••"), "{text}");
}

/// Lo que dice el informe de cómo está configurado un equipo, con sus
/// nombres y ocultándolos.
fn configured(plan: &Plan) -> (String, String) {
    let report = Arc::new(Mutex::new(Report::new(plan)));
    let rec = Recorder::new(
        plan,
        report.clone(),
        Arc::new(Mutex::new(vec![])),
        Arc::new(|| {}),
    );
    configuration(plan, &rec);
    let report = lock(&report);
    (report.text(false), report.text(true))
}

/// La configuración resuelta dice de qué credencial guardada sale la
/// contraseña (sin el secreto) y su nombre se oculta al ocultar nombres.
#[test]
fn the_vault_credential_is_named_but_hidden_when_asked() {
    let session = Session {
        host: "web.lan".into(),
        username: "root".into(),
        auth: AuthMethod::Password,
        credential: Some(uuid::Uuid::new_v4()),
        ..Default::default()
    };
    let mut plan = Plan::new(session.clone(), Credentials::default());
    plan.creds.password = Some("secreto-de-la-credencial".into());
    plan.credential = Some("Administrador del dominio".into());
    let (shown, hidden) = configured(&plan);
    assert!(
        shown.contains("Contraseña: de la credencial «Administrador del dominio» del baúl"),
        "{shown}"
    );
    assert!(!shown.contains("secreto-de-la-credencial"), "{shown}");
    assert!(!hidden.contains("Administrador del dominio"), "{hidden}");
    assert!(hidden.contains("«entrada-1»"), "{hidden}");
    // Con el baúl bloqueado no se sabe cuál es: se dice que se preguntará.
    let plan = Plan::new(session, Credentials::default());
    let (shown, _) = configured(&plan);
    assert!(
        shown.contains("de una credencial del baúl que no se puede leer"),
        "{shown}"
    );
}

/// Lo que se escribió en la ficha de una conexión temporal no está en el
/// baúl: el informe dice de dónde sale, sin enseñarlo.
#[test]
fn what_was_typed_for_a_temporary_connection_is_not_from_the_vault() {
    let mut secrets = crate::temporary::Secrets::default();
    secrets.password = "la-escrita-42".into();
    secrets.passphrase = "la frase escrita".into();
    secrets.totp = crate::totp::Totp::parse("JBSWY3DPEHPK3PXP").ok();
    let mut session = Session {
        host: "web.lan".into(),
        username: "root".into(),
        auth: AuthMethod::Password,
        temporary: true,
        totp_autofill: true,
        secrets: secrets.clone().held(),
        ..Default::default()
    };
    let creds = Credentials {
        password: Some(secrets.password.clone()),
        passphrase: Some(secrets.passphrase.clone()),
        totp: secrets.totp.clone(),
        ..Default::default()
    };
    let hidden = ["la-escrita", "frase escrita", "JBSWY3DPEHPK3PXP"];
    let plan = Plan::new(session.clone(), creds.clone());
    let (text, _) = configured(&plan);
    assert!(text.contains("Contraseña: escrita en la ficha"), "{text}");
    assert!(text.contains("el código TOTP se rellena solo"), "{text}");
    assert!(!hidden.iter().any(|s| text.contains(s)), "{text}");

    session.auth = AuthMethod::Key;
    session.key_path = "/claves/prod".into();
    let (text, _) = configured(&Plan::new(session.clone(), creds.clone()));
    assert!(text.contains("Passphrase: escrita en la ficha"), "{text}");
    assert!(!hidden.iter().any(|s| text.contains(s)), "{text}");

    // La de un equipo guardado (o la de la carpeta de la temporal) sí sale
    // del baúl.
    session.auth = AuthMethod::Password;
    session.secrets = None;
    let (text, _) = configured(&Plan::new(session, creds));
    assert!(text.contains("Contraseña: guardada en el baúl"), "{text}");
}

#[test]
fn tcp_failures_are_told_apart() {
    use std::io::{Error, ErrorKind};
    assert_eq!(
        TcpFailure::from_error(&Error::from(ErrorKind::ConnectionRefused)),
        TcpFailure::Refused
    );
    assert_eq!(
        TcpFailure::from_error(&Error::from(ErrorKind::HostUnreachable)),
        TcpFailure::Unreachable
    );
    assert_eq!(
        TcpFailure::from_error(&Error::from(ErrorKind::NetworkUnreachable)),
        TcpFailure::Unreachable
    );
    assert_eq!(
        TcpFailure::from_error(&Error::from(ErrorKind::TimedOut)),
        TcpFailure::Timeout
    );
    assert!(TcpFailure::Refused.text().starts_with("rechazada"));
    assert!(TcpFailure::Unreachable.text().starts_with("sin respuesta"));
    assert!(TcpFailure::Timeout.text().starts_with("tiempo agotado"));
}

/// Un `Prompter` sin nadie al otro lado (estas pruebas no preguntan nada).
fn silent() -> Prompter {
    let (tx, _rx) = std::sync::mpsc::channel();
    Prompter::new(tx, Arc::new(|| {}))
}

fn local_session(protocol: Protocol, port: u16) -> Session {
    Session {
        name: "prueba".into(),
        protocol,
        host: "127.0.0.1".into(),
        port,
        ..Default::default()
    }
}

#[tokio::test]
async fn a_closed_port_is_refused() {
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let plan = Plan::new(
        local_session(Protocol::Telnet, port),
        Credentials::default(),
    );
    let report = run(plan, &silent()).await.report;
    let tcp = report.step("TCP").unwrap();
    assert_eq!(tcp.status, Status::Fail);
    assert!(tcp.lines[0].contains("rechazada"), "{:?}", tcp.lines);
    assert!(tcp.meaning.is_some() && tcp.advice.is_some());
    assert_eq!(report.verdict.unwrap().0, Status::Fail);
}

#[tokio::test]
async fn telnet_first_bytes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        // IAC DO TTYPE, y la pregunta del usuario.
        socket.write_all(&[255, 253, 24]).await.unwrap();
        socket.write_all(b"\r\nservidor login: ").await.unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
    });
    let plan = Plan::new(
        local_session(Protocol::Telnet, port),
        Credentials::default(),
    );
    let report = run(plan, &silent()).await.report;
    let first = report.step("Primeros bytes").unwrap();
    assert_eq!(first.status, Status::Ok, "{first:?}");
    assert!(first.lines.iter().any(|l| l.contains("negocia opciones")));
    assert_eq!(first.server_text, ["servidor login:"]);
    assert_eq!(report.step("DNS").unwrap().status, Status::Ok);
    assert_eq!(
        report.verdict.unwrap(),
        (Status::Ok, "Todo correcto".into())
    );
}

#[tokio::test]
async fn vnc_versions_and_security_types() {
    async fn serve(answer: Vec<u8>) -> Done {
        let (mut client, mut server) = tokio::io::duplex(1024);
        tokio::spawn(async move {
            server.write_all(b"RFB 003.008\n").await.unwrap();
            let mut version = [0u8; 12];
            server.read_exact(&mut version).await.unwrap();
            assert_eq!(&version, b"RFB 003.008\n");
            server.write_all(&answer).await.unwrap();
            tokio::time::sleep(Duration::from_secs(1)).await;
        });
        super::probes::rfb(&mut client).await.unwrap()
    }
    let done = serve(vec![2, 2, 18]).await;
    assert_eq!(done.status, Status::Ok);
    assert!(
        done.lines
            .contains(&"Versión del servidor: RFB 3.8".to_string())
    );
    assert!(done.lines.contains(
        &"Tipos de seguridad que ofrece: autenticación VNC (contraseña) (2), TLS (18)".to_string()
    ));
    assert!(
        done.lines
            .contains(&"Se usaría: autenticación VNC (contraseña)".to_string())
    );

    let done = serve(vec![1, 19]).await;
    assert_eq!(done.status, Status::Warn);
    assert!(done.meaning.is_some());

    let mut refusal = vec![0];
    refusal.extend_from_slice(&(17u32).to_be_bytes());
    refusal.extend_from_slice(b"Too many failures");
    let done = serve(refusal).await;
    assert_eq!(done.status, Status::Fail);
    assert!(
        done.lines
            .iter()
            .any(|l| plain(l).ends_with("Too many failures"))
    );

    // Lo que contesta otra cosa.
    let (mut client, mut server) = tokio::io::duplex(1024);
    tokio::spawn(async move {
        server.write_all(b"SSH-2.0-OpenSSH_9\r\n").await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
    });
    let done = super::probes::rfb(&mut client).await.unwrap();
    assert_eq!(done.status, Status::Fail);
    assert_eq!(done.lines, ["Lo que contesta no es un servidor VNC"]);
}

/// Contestación X.224 (Connection Confirm), con negociación si se da.
fn confirm(negotiation: Option<(u8, u32)>) -> Vec<u8> {
    let mut body = vec![0xD0, 0, 0, 0, 0, 0];
    if let Some((kind, value)) = negotiation {
        body.extend_from_slice(&[kind, 0, 8, 0]);
        body.extend_from_slice(&value.to_le_bytes());
    }
    let mut out = vec![3, 0];
    out.extend_from_slice(&((body.len() + 5) as u16).to_be_bytes());
    out.push(body.len() as u8);
    out.extend_from_slice(&body);
    out
}

#[tokio::test]
async fn rdp_negotiation_answers_are_read() {
    async fn ask(answer: Vec<u8>, requested: u32) -> anyhow::Result<Nego> {
        let (mut client, mut server) = tokio::io::duplex(1024);
        tokio::spawn(async move {
            let mut request = [0u8; 19];
            server.read_exact(&mut request).await.unwrap();
            assert_eq!(&request[..4], &[3, 0, 0, 19]);
            assert_eq!(request[5], 0xE0);
            assert_eq!(
                u32::from_le_bytes(request[15..19].try_into().unwrap()),
                requested
            );
            server.write_all(&answer).await.unwrap();
            tokio::time::sleep(Duration::from_secs(1)).await;
        });
        x224(&mut client, requested).await
    }
    assert_eq!(
        ask(confirm(Some((2, 2))), 11).await.unwrap(),
        Nego::Selected(2)
    );
    assert_eq!(
        ask(confirm(Some((3, 5))), 1).await.unwrap(),
        Nego::Failure(5)
    );
    assert_eq!(ask(confirm(None), 0).await.unwrap(), Nego::Plain);
    assert!(
        ask(b"HTTP/1.1 400 Bad Request\r\n\r\n".to_vec(), 11)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn rdp_steps_against_a_server_that_requires_nla() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        // Elige NLA si se pide; sin ella, la exige.
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut request = [0u8; 19];
            if socket.read_exact(&mut request).await.is_err() {
                continue;
            }
            let requested = u32::from_le_bytes(request[15..19].try_into().unwrap());
            let answer = if requested & 2 != 0 {
                confirm(Some((2, 2)))
            } else {
                // HYBRID_REQUIRED_BY_SERVER, con TLS solo o sin nada.
                confirm(Some((3, 5)))
            };
            let _ = socket.write_all(&answer).await;
        }
    });
    let mut session = local_session(Protocol::Rdp, port);
    session.username = "ana".into();
    let mut plan = Plan::new(session, Credentials::default());
    // Con el cliente externo no se negocia TLS.
    plan.embedded_rdp = false;
    let report = run(plan, &silent()).await.report;
    let nego = report.step("Negociación X.224").unwrap();
    assert_eq!(nego.status, Status::Ok, "{nego:?}");
    for expected in [
        "Pidiendo TLS o NLA, el servidor elige: TLS con NLA (CredSSP)",
        "Exige NLA: sí",
        "No admite la seguridad RDP estándar (sin TLS)",
    ] {
        assert!(
            nego.lines.iter().any(|l| l == expected),
            "falta {expected:?}: {:?}",
            nego.lines
        );
    }
    let tls = report.step("Certificado TLS").unwrap();
    assert_eq!(tls.status, Status::Skipped);
}

#[tokio::test]
async fn ssh_steps_stop_at_something_that_is_not_ssh() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        socket
            .write_all(b"HTTP/1.1 400 Bad Request\r\nServer: prueba\r\n\r\n")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
    });
    let plan = Plan::new(local_session(Protocol::Ssh, port), Credentials::default());
    let report = run(plan, &silent()).await.report;
    let greeting = report.step("Saludo SSH").unwrap();
    assert_eq!(greeting.status, Status::Fail, "{greeting:?}");
    assert!(
        greeting
            .lines
            .iter()
            .any(|l| l == "Lo que contesta no es un servidor SSH"),
        "{greeting:?}"
    );
    assert!(greeting.server_text[0].starts_with("HTTP/1.1 400"));
    assert!(report.step("Clave del servidor").is_none());
}

#[tokio::test]
async fn a_serial_port_that_does_not_exist() {
    let mut session = Session {
        protocol: Protocol::Serial,
        ..Default::default()
    };
    session.serial.device = if cfg!(windows) {
        "COM250".into()
    } else {
        "/dev/no-existe-ttyUSB9".into()
    };
    let report = run(Plan::new(session, Credentials::default()), &silent())
        .await
        .report;
    let exists = report.step("El puerto existe").unwrap();
    assert_eq!(exists.status, Status::Fail);
    assert!(report.step("Abrir el puerto").is_none());
}
