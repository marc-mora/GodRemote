//! Diagnóstico de conexión con FTP y con Bitwarden:
//!
//! - FTP y FTPS contra un vsftpd real (`common::vsftpd`, solo en la edición
//!   completa): FTPS explícito e implícito con el certificado nuevo (que no
//!   se guarda sin probar la autenticación, y sí si se prueba y se acepta),
//!   el que coincide y el que ha cambiado; contraseña incorrecta con un
//!   solo intento; sin cifrar (la contraseña no se envía salvo que se haya
//!   aceptado para ese equipo); la entrada anónima; un servidor sin TLS
//!   (`AUTH TLS` rechazado, sin bajar a claro); algo que no es FTP; y a
//!   través de un salto SSH, con el canal de datos por el salto. Y que el
//!   informe no lleve la contraseña ni, al ocultar, el saludo del servidor,
//!   su carpeta ni los nombres del listado.
//! - En la edición reforzada, el paso de FTP dice que no lo tiene.
//! - Con el `bw` de mentira (`tests/bitwarden/bw-falso.sh`): «Probar también
//!   la autenticación» usa la entrada de Bitwarden (SSH contra un servidor
//!   de russh en el propio proceso y, en la completa, FTP), «Configuración
//!   resuelta» dice «de Bitwarden» y el informe no lleva nada de la entrada.
//!   Conectar por FTP también usa la entrada y su usuario.
//!
//! Lo que necesita vsftpd o sshd se omite solo si faltan o no se ejecuta
//! como root.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use common::{answers, prompter};
use godremote::bitwarden::{self, BitwardenRef};
use godremote::diagnostics::{self, Plan, Report, Status};
use godremote::model::{AuthMethod, Protocol, Session};
use godremote::ssh::Credentials;
use uuid::Uuid;

/// Las pruebas cambian variables de entorno y comparten el `bw` de mentira
/// (y vsftpd, su servicio PAM): van de una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
/// Carpeta de datos de GodRemote (huellas TLS) y `known_hosts` de SSH.
static HOME: OnceLock<tempfile::TempDir> = OnceLock::new();

fn serial() -> MutexGuard<'static, ()> {
    let guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let home = HOME.get_or_init(|| tempfile::tempdir().unwrap());
    // SAFETY: las pruebas van de una en una y las variables no cambian.
    unsafe {
        std::env::set_var("GODREMOTE_HOME", home.path().join("perfil"));
        std::env::set_var("GODREMOTE_KNOWN_HOSTS", home.path().join("known_hosts"));
    }
    guard
}

fn step<'a>(report: &'a Report, title: &str) -> &'a diagnostics::Step {
    report
        .step(title)
        .unwrap_or_else(|| panic!("no está el paso «{title}»:\n{}", report.text(false)))
}

fn has_line(report: &Report, title: &str, text: &str) -> bool {
    step(report, title)
        .lines
        .iter()
        .any(|line| diagnostics::plain(line).contains(text))
}

/// Todos los pasos en verde (o de solo información).
#[cfg(feature = "ftp")]
fn all_green(report: &Report) {
    for step in report.steps() {
        assert!(
            matches!(step.status, Status::Ok | Status::Info),
            "«{}» está en {:?}:\n{}",
            step.title,
            step.status,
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

// --- FTP contra vsftpd ----------------------------------------------------------

#[cfg(feature = "ftp")]
mod ftp {
    use super::*;
    use common::vsftpd::{Ftpd, Mode, PASSWORD, USER, generate_certificate};
    use godremote::model::FtpSecurity;

    const WRONG_PASSWORD: &str = "contraseña-de-prueba-incorrecta";

    struct Run {
        rt: tokio::runtime::Runtime,
        ask: Arc<common::Answers>,
        prompter: godremote::ssh::Prompter,
    }

    impl Run {
        fn new() -> Self {
            let ask = answers(true, &[]);
            Self {
                rt: tokio::runtime::Runtime::new().unwrap(),
                prompter: prompter(ask.clone()),
                ask,
            }
        }

        fn diagnose(&self, session: Session, password: Option<&str>, test_auth: bool) -> Report {
            let mut plan = Plan::new(
                session,
                Credentials {
                    password: password.map(str::to_string),
                    ..Default::default()
                },
            );
            plan.test_auth = test_auth;
            self.rt
                .block_on(diagnostics::run(plan, &self.prompter))
                .report
        }
    }

    /// Lo que hay en la carpeta del usuario.
    fn fill_root(ftpd: &Ftpd) {
        std::fs::write(ftpd.root.join("informe-secreto.txt"), "hola").unwrap();
        std::fs::create_dir_all(ftpd.root.join("proyecto-acme")).unwrap();
    }

    fn tls_known() -> String {
        std::fs::read_to_string(godremote::paths::tls_known_hosts_file()).unwrap_or_default()
    }

    #[test]
    fn explicit_ftps() {
        let _serial = serial();
        let Some(mut ftpd) = Ftpd::start(Mode::Explicit) else {
            return;
        };
        fill_root(&ftpd);
        let run = Run::new();
        let port = ftpd.port();

        // --- Sin probar la autenticación: el certificado nuevo ni se pregunta
        // ni se guarda, y no se envía el usuario.
        let report = run.diagnose(ftpd.session(), Some(PASSWORD), false);
        let titles: Vec<String> = report.steps().map(|s| s.title.clone()).collect();
        assert_eq!(
            titles,
            [
                "Configuración resuelta",
                "DNS",
                "TCP",
                "Saludo FTP",
                "Cifrado (AUTH TLS)",
                "Certificado TLS",
                "Cifrado de los canales de datos",
                "Funciones del servidor (FEAT)",
                "Autenticación",
                "Canal de datos (modo pasivo)",
            ],
            "{}",
            report.text(false)
        );
        assert!(has_line(
            &report,
            "Configuración resuelta",
            "Cifrado: FTPS explícito"
        ));
        assert!(has_line(&report, "Configuración resuelta", "Usuario: root"));
        assert!(has_line(
            &report,
            "Configuración resuelta",
            "Contraseña: guardada en el baúl"
        ));
        let greeting = step(&report, "Saludo FTP");
        assert_eq!(greeting.status, Status::Ok);
        assert!(
            greeting.server_text.iter().any(|t| t.contains("vsFTPd")),
            "{:?}",
            greeting.server_text
        );
        assert!(has_line(&report, "Cifrado (AUTH TLS)", "Acordado: TLS 1."));
        let cert = step(&report, "Certificado TLS");
        assert_eq!(cert.status, Status::Warn, "{}", report.text(false));
        assert!(has_line(&report, "Certificado TLS", "autofirmado"));
        assert!(has_line(&report, "Certificado TLS", "Nuevo"));
        assert!(has_line(
            &report,
            "Funciones del servidor (FEAT)",
            "Anuncia: EPSV"
        ));
        assert!(has_line(
            &report,
            "Funciones del servidor (FEAT)",
            "Sin MLSD"
        ));
        assert_eq!(step(&report, "Autenticación").status, Status::Skipped);
        assert_eq!(
            step(&report, "Canal de datos (modo pasivo)").status,
            Status::Skipped
        );
        assert_eq!(run.ask.hosts(), 0);
        assert!(
            !tls_known().contains(&port.to_string()),
            "el diagnóstico no debe guardar el certificado"
        );
        assert!(!ftpd.server_log().contains("USER root"), "no se envió nada");
        assert!(!report.auth_tested);
        // Al ocultar: ni la dirección ni el saludo del servidor.
        let hidden = report.text(true);
        assert!(
            !hidden.contains("127.0.0.1") && !hidden.contains("vsFTPd"),
            "{hidden}"
        );
        assert!(report.text(false).contains("vsFTPd"));

        // --- Probando la autenticación: se pregunta por el certificado (y se
        // guarda), se entra, se ve la carpeta y se abre un canal de datos.
        let report = run.diagnose(ftpd.session(), Some(PASSWORD), true);
        assert_eq!(run.ask.hosts(), 1);
        assert!(has_line(&report, "Certificado TLS", "lo has aceptado"));
        assert!(tls_known().contains(&port.to_string()));
        assert!(report.auth_tested);
        let auth = step(&report, "Autenticación");
        assert_eq!(auth.status, Status::Ok, "{}", report.text(false));
        assert!(has_line(&report, "Autenticación", "como «root»"));
        let home = step(&report, "Carpeta inicial");
        assert_eq!(
            home.server_text,
            [ftpd.root.display().to_string()],
            "{}",
            report.text(false)
        );
        let data = step(&report, "Canal de datos (modo pasivo)");
        assert_eq!(data.status, Status::Ok, "{}", report.text(false));
        assert!(has_line(
            &report,
            "Canal de datos (modo pasivo)",
            "EPSV: puerto"
        ));
        // vsftpd con `require_ssl_reuse`: el canal reanuda la sesión TLS.
        assert!(has_line(
            &report,
            "Canal de datos (modo pasivo)",
            "reanudando la sesión TLS"
        ));
        assert!(has_line(
            &report,
            "Canal de datos (modo pasivo)",
            "2 entradas"
        ));
        let names = data.server_text.join(" ");
        assert!(
            names.contains("informe-secreto.txt") && names.contains("proyecto-acme/"),
            "{names}"
        );

        // --- La segunda vez el certificado coincide y todo está en verde.
        let report = run.diagnose(ftpd.session(), Some(PASSWORD), true);
        assert_eq!(run.ask.hosts(), 1);
        all_green(&report);
        assert!(has_line(
            &report,
            "Certificado TLS",
            "Coincide con el guardado"
        ));
        for hide in [false, true] {
            let text = report.text(hide);
            assert!(!text.contains(PASSWORD), "{text}");
        }
        // Al ocultar no van la carpeta ni los nombres del listado.
        let hidden = report.text(true);
        for gone in [
            "127.0.0.1",
            "informe-secreto",
            "proyecto-acme",
            ftpd.root.to_str().unwrap(),
        ] {
            assert!(!hidden.contains(gone), "«{gone}» en:\n{hidden}");
        }
        assert!(hidden.contains("(texto del servidor omitido)"), "{hidden}");
        assert!(report.text(false).contains("informe-secreto.txt"));

        // --- Contraseña incorrecta: un solo intento, sin preguntar otra.
        let before = ftpd.server_log().matches("PASS").count();
        let report = run.diagnose(ftpd.session(), Some(WRONG_PASSWORD), true);
        let auth = step(&report, "Autenticación");
        assert_eq!(auth.status, Status::Fail, "{}", report.text(false));
        assert!(has_line(&report, "Autenticación", "530"));
        assert!(auth.meaning.is_some() && auth.advice.is_some());
        assert_eq!(ftpd.server_log().matches("PASS").count(), before + 1);
        assert_eq!(run.ask.secrets_asked(), 0);
        assert!(report.step("Canal de datos (modo pasivo)").is_none());
        for hide in [false, true] {
            assert!(!report.text(hide).contains(WRONG_PASSWORD));
        }

        // --- El certificado cambia: se dice, y no se sigue.
        assert!(generate_certificate(ftpd.dir.path(), "otro"));
        ftpd.launch(port, "otro");
        let report = run.diagnose(ftpd.session(), Some(PASSWORD), true);
        let cert = step(&report, "Certificado TLS");
        assert_eq!(cert.status, Status::Fail, "{}", report.text(false));
        assert!(has_line(
            &report,
            "Certificado TLS",
            "El guardado para este equipo es otro: SHA256:"
        ));
        assert!(report.step("Autenticación").is_none());
        assert!(!ftpd.server_log().contains("USER root"), "no se envió nada");
        assert_eq!(report.verdict.as_ref().unwrap().0, Status::Fail);
        assert!(
            !report
                .text(true)
                .contains(godremote::paths::tls_known_hosts_file().to_str().unwrap())
        );
    }

    #[test]
    fn implicit_ftps() {
        let _serial = serial();
        let Some(ftpd) = Ftpd::start(Mode::Implicit) else {
            return;
        };
        fill_root(&ftpd);
        let run = Run::new();
        let mut session = ftpd.session();
        session.ftp.security = FtpSecurity::Implicit;
        let report = run.diagnose(session.clone(), Some(PASSWORD), true);
        assert_eq!(run.ask.hosts(), 1);
        let titles: Vec<&str> = report.steps().map(|s| s.title.as_str()).collect();
        let position = |title: &str| titles.iter().position(|t| *t == title);
        // TLS antes del saludo, y sin AUTH TLS.
        assert!(
            position("TLS (FTPS implícito)") < position("Saludo FTP"),
            "{titles:?}"
        );
        assert!(position("Cifrado (AUTH TLS)").is_none());
        assert_eq!(step(&report, "Saludo FTP").status, Status::Ok);
        assert_eq!(
            step(&report, "Canal de datos (modo pasivo)").status,
            Status::Ok,
            "{}",
            report.text(false)
        );
        // La segunda vez, todo en verde.
        all_green(&run.diagnose(session, Some(PASSWORD), true));

        // Con FTPS explícito contra este servidor: no saluda (espera TLS).
        let mut explicit = ftpd.session();
        explicit.ftp.security = FtpSecurity::Explicit;
        let report = run.diagnose(explicit, Some(PASSWORD), true);
        let greeting = step(&report, "Saludo FTP");
        assert_eq!(greeting.status, Status::Fail, "{}", report.text(false));
        assert!(
            greeting
                .advice
                .as_deref()
                .unwrap()
                .contains("FTPS implícito"),
            "{:?}",
            greeting.advice
        );
    }

    #[test]
    fn plain_ftp_and_anonymous() {
        let _serial = serial();
        let Some(ftpd) = Ftpd::start(Mode::Plain) else {
            return;
        };
        let run = Run::new();

        // Sin cifrar, la contraseña no se envía salvo que se haya aceptado
        // para el equipo.
        let report = run.diagnose(ftpd.session(), Some(PASSWORD), true);
        assert_eq!(step(&report, "Cifrado").status, Status::Warn);
        let auth = step(&report, "Autenticación");
        assert_eq!(auth.status, Status::Skipped, "{}", report.text(false));
        assert!(has_line(&report, "Autenticación", "viajaría en claro"));
        assert!(!ftpd.server_log().contains("USER root"), "no se envió nada");
        assert!(report.step("Certificado TLS").is_none());

        // Aceptado («No volver a avisar»): se prueba, y se dice que viajó en
        // claro.
        let mut accepted = ftpd.session();
        accepted.ftp.plain_ok = true;
        let report = run.diagnose(accepted, Some(PASSWORD), true);
        let auth = step(&report, "Autenticación");
        assert_eq!(auth.status, Status::Warn, "{}", report.text(false));
        assert!(has_line(&report, "Autenticación", "sin cifrar"));
        assert_eq!(
            step(&report, "Canal de datos (modo pasivo)").status,
            Status::Ok,
            "{}",
            report.text(false)
        );

        // La entrada anónima: sin contraseña que proteger.
        let mut anonymous = ftpd.session();
        anonymous.username.clear();
        anonymous.ftp.anonymous = true;
        let report = run.diagnose(anonymous, None, true);
        assert!(has_line(
            &report,
            "Configuración resuelta",
            "Usuario: anonymous"
        ));
        assert_eq!(step(&report, "Cifrado").status, Status::Info);
        assert!(has_line(&report, "Autenticación", "entrada anónima"));
        let data = step(&report, "Canal de datos (modo pasivo)");
        assert_eq!(data.status, Status::Ok, "{}", report.text(false));
        assert!(has_line(
            &report,
            "Canal de datos (modo pasivo)",
            "1 entrada"
        ));
        assert_eq!(data.server_text, ["LEEME.txt"]);
        assert!(!report.text(true).contains("LEEME"));
        assert_eq!(run.ask.secrets_asked(), 0);

        // FTPS explícito contra un servidor sin TLS: falla, con el consejo de
        // no bajar a claro, y no se envía nada más.
        let mut explicit = ftpd.session();
        explicit.ftp.security = FtpSecurity::Explicit;
        let before = ftpd.server_log();
        let report = run.diagnose(explicit, Some(PASSWORD), true);
        let tls = step(&report, "Cifrado (AUTH TLS)");
        assert_eq!(tls.status, Status::Fail, "{}", report.text(false));
        assert!(
            tls.advice.as_deref().unwrap().contains("«Sin cifrar»"),
            "{:?}",
            tls.advice
        );
        assert!(report.step("Autenticación").is_none());
        // (vsftpd contesta «530 Please login with USER and PASS.».)
        assert!(!ftpd.server_log()[before.len()..].contains("USER root"));
    }

    /// Al probar una conexión temporal, lo que se teclee tampoco se ofrece
    /// guardarlo (ni se guarda).
    #[test]
    fn the_password_of_a_temporary_connection_is_never_saved() {
        let _serial = serial();
        let Some(ftpd) = Ftpd::start(Mode::Plain) else {
            return;
        };
        for temporary in [true, false] {
            let mut session = ftpd.session();
            session.temporary = temporary;
            session.ftp.plain_ok = true;
            let ask = answers(true, &[PASSWORD]);
            let mut plan = Plan::new(session, Credentials::default());
            plan.test_auth = true;
            let outcome = tokio::runtime::Runtime::new()
                .unwrap()
                .block_on(diagnostics::run(plan, &prompter(ask.clone())));
            assert_eq!(ask.secrets_asked(), 1, "{}", outcome.report.text(false));
            let offers = ask.save_offers.load(std::sync::atomic::Ordering::SeqCst);
            assert_eq!(
                (offers == 0, outcome.to_save.is_empty()),
                (temporary, temporary)
            );
        }
    }

    #[test]
    fn something_that_is_not_ftp() {
        let _serial = serial();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            use std::io::Write;
            for stream in listener.incoming().flatten().take(1) {
                let mut stream = stream;
                let _ = stream.write_all(b"SSH-2.0-OpenSSH_9.6\r\n");
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        let run = Run::new();
        let session = Session {
            name: "no-es-ftp".into(),
            protocol: Protocol::Ftp,
            host: "127.0.0.1".into(),
            port,
            username: "ana".into(),
            ..Default::default()
        };
        let report = run.diagnose(session, None, false);
        let greeting = step(&report, "Saludo FTP");
        assert_eq!(greeting.status, Status::Fail, "{}", report.text(false));
        assert!(has_line(&report, "Saludo FTP", "no es un servidor FTP"));
        assert_eq!(greeting.server_text, ["SSH-2.0-OpenSSH_9.6"]);
        assert!(!report.text(true).contains("OpenSSH"));
    }

    #[test]
    fn through_an_ssh_jump() {
        let _serial = serial();
        let Some(ftpd) = Ftpd::start(Mode::Explicit) else {
            return;
        };
        if common::find_program("sshd").is_none() {
            eprintln!("OMITIDA: hace falta sshd para el salto");
            return;
        }
        fill_root(&ftpd);
        let ssh_dir = ftpd.dir.path().join("ssh");
        std::fs::create_dir_all(&ssh_dir).unwrap();
        let key = godremote::keys::generate(
            &ssh_dir,
            "id",
            godremote::keys::KeyAlgorithm::Ed25519,
            "",
            None,
        )
        .unwrap();
        let authorized = ssh_dir.join("authorized_keys");
        std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
        let (_sshd, ssh_port, _log) = common::start_sshd(&ssh_dir, &authorized, "");
        let hop = Session {
            name: "salto".into(),
            host: "127.0.0.1".into(),
            port: ssh_port,
            username: USER.into(),
            auth: AuthMethod::Key,
            key_path: key.path.display().to_string(),
            ..Default::default()
        };
        let mut target = ftpd.session();
        target.name = "ficheros".into();
        target.jumps = vec![hop.id];
        let run = Run::new();
        let mut plan = Plan::new(
            target,
            Credentials {
                password: Some(PASSWORD.into()),
                ..Default::default()
            },
        );
        plan.hops = vec![(hop, Credentials::default())];
        plan.test_auth = true;
        let report = run
            .rt
            .block_on(diagnostics::run(plan, &run.prompter))
            .report;
        let destination = report.sections.last().unwrap();
        assert!(
            diagnostics::plain(&destination.title).starts_with("Destino: ficheros"),
            "{}",
            report.text(false)
        );
        assert_eq!(
            destination.steps[0].title,
            "Conexión desde el salto anterior"
        );
        assert!(destination.steps.iter().all(|s| s.title != "DNS"));
        // El canal de datos también va por el salto.
        let data = step(&report, "Canal de datos (modo pasivo)");
        assert_eq!(data.status, Status::Ok, "{}", report.text(false));
        assert!(has_line(
            &report,
            "Canal de datos (modo pasivo)",
            "2 entradas"
        ));
        // La clave del salto y el certificado.
        assert_eq!(run.ask.hosts(), 2);
    }
}

/// En la edición reforzada no hay FTP: se llega al puerto y se dice.
#[cfg(not(feature = "ftp"))]
#[test]
fn this_edition_has_no_ftp() {
    let _serial = serial();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let session = Session {
        name: "ficheros".into(),
        protocol: Protocol::Ftp,
        host: "127.0.0.1".into(),
        port,
        username: "ana".into(),
        ..Default::default()
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let prompter = prompter(answers(true, &[]));
    let mut plan = Plan::new(session, Credentials::default());
    plan.test_auth = true;
    let report = rt.block_on(diagnostics::run(plan, &prompter)).report;
    assert_eq!(step(&report, "TCP").status, Status::Ok);
    let ftp = step(&report, "FTP");
    assert_eq!(ftp.status, Status::Warn, "{}", report.text(false));
    assert!(has_line(&report, "FTP", "no tiene FTP"));
    assert!(!report.auth_tested);
    drop(listener);
}

// --- Bitwarden --------------------------------------------------------------

/// Contraseña de la entrada de Bitwarden.
const BW_PASSWORD: &str = "c0ntraseña-de-bitwarden";
/// La contraseña maestra que acepta el `bw` de mentira.
const FAKE_MASTER: &str = "maestra de Bitwarden ñ";
/// Nombre de la entrada: no debe salir al ocultar nombres.
const ENTRY_NAME: &str = "Cuenta personal de Marta";

/// El `bw` de mentira, en su carpeta.
struct FakeBw {
    dir: PathBuf,
}

impl FakeBw {
    fn new(dir: &Path) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let dir = dir.join("bw-falso");
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("bw");
        std::fs::write(&program, include_str!("bitwarden/bw-falso.sh")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("estado"), "locked").unwrap();
        bitwarden::set_program(&program.display().to_string());
        Self { dir }
    }

    /// Una entrada de inicio de sesión, como la imprime `bw get item`.
    fn add_item(&self, id: Uuid, user: &str, password: &str) {
        let item = serde_json::json!({
            "object": "item", "id": id.to_string(), "type": 1, "reprompt": 0,
            "name": ENTRY_NAME, "organizationId": null, "folderId": null,
            "login": {
                "username": user, "password": password, "totp": null,
                "uris": [{"match": null, "uri": "ssh://127.0.0.1"}],
            },
            "passwordHistory": [], "deletedDate": null,
        });
        std::fs::write(self.dir.join(format!("item-{id}.json")), item.to_string()).unwrap();
    }
}

/// Un servidor SSH en el propio proceso que solo deja entrar a `ana` con la
/// contraseña de la entrada.
#[derive(Clone)]
struct PasswordServer;

impl russh::server::Server for PasswordServer {
    type Handler = PasswordServer;
    fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self {
        self.clone()
    }
}

impl russh::server::Handler for PasswordServer {
    type Error = anyhow::Error;

    async fn auth_password(
        &mut self,
        user: &str,
        password: &str,
    ) -> Result<russh::server::Auth, Self::Error> {
        Ok(if user == "ana" && password == BW_PASSWORD {
            russh::server::Auth::Accept
        } else {
            russh::server::Auth::reject()
        })
    }
}

async fn start_ssh_server() -> u16 {
    use russh::server::Server as _;
    let config = Arc::new(russh::server::Config {
        methods: russh::MethodSet::from(&[russh::MethodKind::Password][..]),
        auth_rejection_time: Duration::from_millis(10),
        auth_rejection_time_initial: Some(Duration::ZERO),
        keys: vec![
            russh::keys::PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519)
                .unwrap(),
        ],
        ..Default::default()
    });
    let socket = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = socket.local_addr().unwrap().port();
    tokio::spawn(async move {
        let _ = PasswordServer.run_on_socket(config, &socket).await;
    });
    port
}

/// Lo que de la entrada no debe aparecer en el informe: su identificador
/// nunca; su nombre, al ocultar.
fn nothing_of_the_entry(report: &Report, item: Uuid, user: &str) {
    let shown = report.text(false);
    let hidden = report.text(true);
    for text in [&shown, &hidden] {
        assert!(!text.contains(&item.to_string()), "{text}");
        assert!(
            !text.contains(BW_PASSWORD) && !text.contains(FAKE_MASTER),
            "{text}"
        );
    }
    assert!(!hidden.contains(ENTRY_NAME), "{hidden}");
    assert!(
        !hidden.contains(&format!("«{user}»")),
        "el usuario de la entrada, oculto:\n{hidden}"
    );
}

#[test]
fn bitwarden_entries_in_the_diagnostics() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeBw::new(dir.path());
    let rt = tokio::runtime::Runtime::new().unwrap();
    // Solo se pregunta la contraseña maestra de Bitwarden (y la clave nueva
    // del servidor, que se acepta).
    let ask = answers(true, &[FAKE_MASTER]);
    let prompter = prompter(ask.clone());

    // --- SSH: el usuario y la contraseña salen de la entrada.
    let port = rt.block_on(start_ssh_server());
    let item = Uuid::new_v4();
    fake.add_item(item, "ana", BW_PASSWORD);
    let session = Session {
        name: "web".into(),
        host: "127.0.0.1".into(),
        port,
        username: String::new(),
        auth: AuthMethod::Password,
        bitwarden: Some(BitwardenRef {
            item,
            name: ENTRY_NAME.into(),
            no_totp: false,
        }),
        ..Default::default()
    };
    // Sin probar la autenticación: ni se lee la entrada.
    let report = rt
        .block_on(diagnostics::run(
            Plan::new(session.clone(), Credentials::default()),
            &prompter,
        ))
        .report;
    assert!(has_line(
        &report,
        "Configuración resuelta",
        "Usuario: el de la entrada de Bitwarden"
    ));
    assert!(has_line(
        &report,
        "Configuración resuelta",
        "Contraseña: de Bitwarden"
    ));
    assert!(!has_line(&report, "Configuración resuelta", "KeePass"));
    assert_eq!(ask.secrets_asked(), 0);
    nothing_of_the_entry(&report, item, "ana");

    let mut plan = Plan::new(session, Credentials::default());
    plan.test_auth = true;
    let report = rt.block_on(diagnostics::run(plan, &prompter)).report;
    let auth = step(&report, "Autenticación");
    assert_eq!(auth.status, Status::Ok, "{}", report.text(false));
    assert!(has_line(&report, "Autenticación", "como «ana»"));
    assert_eq!(
        *ask.messages.lock().unwrap(),
        ["Contraseña maestra de Bitwarden (ana@example.com)"]
    );
    nothing_of_the_entry(&report, item, "ana");
    assert!(report.text(true).contains("usuario-"));

    // --- FTP: lo mismo, y conectar también usa la entrada y su usuario.
    #[cfg(feature = "ftp")]
    {
        use common::vsftpd::{Ftpd, Mode, PASSWORD, USER};
        let Some(ftpd) = Ftpd::start(Mode::Explicit) else {
            return;
        };
        let ftp_item = Uuid::new_v4();
        fake.add_item(ftp_item, USER, PASSWORD);
        let mut session = ftpd.session();
        session.username.clear();
        session.bitwarden = Some(BitwardenRef {
            item: ftp_item,
            name: ENTRY_NAME.into(),
            no_totp: false,
        });
        assert!(session.validate().is_ok());
        let mut plan = Plan::new(session.clone(), Credentials::default());
        plan.test_auth = true;
        let report = rt.block_on(diagnostics::run(plan, &prompter)).report;
        assert!(has_line(
            &report,
            "Configuración resuelta",
            "Usuario: el de la entrada de Bitwarden"
        ));
        assert!(has_line(
            &report,
            "Configuración resuelta",
            "Contraseña: de Bitwarden"
        ));
        let auth = step(&report, "Autenticación");
        assert_eq!(auth.status, Status::Ok, "{}", report.text(false));
        assert!(has_line(&report, "Autenticación", "como «root»"));
        assert_eq!(
            step(&report, "Canal de datos (modo pasivo)").status,
            Status::Ok
        );
        let shown = report.text(false);
        assert!(!shown.contains(&ftp_item.to_string()) && !shown.contains(PASSWORD));
        assert!(!report.text(true).contains(ENTRY_NAME));
        // (Bitwarden ya estaba desbloqueado: no se ha preguntado nada más.)
        assert_eq!(ask.secrets_asked(), 1);

        // Conectar: el explorador entra con la entrada (usuario incluido).
        let client = godremote::ftp::spawn(rt.handle(), session, None, None, prompter.clone());
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        let home = loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match client.events.recv_timeout(left) {
                Ok(godremote::sftp::SftpEvent::Ready { home }) => break home,
                Ok(godremote::sftp::SftpEvent::Closed(e)) => panic!("FTP cerrado: {e:?}"),
                Ok(godremote::sftp::SftpEvent::Error(e)) => panic!("error FTP: {e}"),
                Ok(_) => {}
                Err(_) => panic!("tiempo de espera agotado en FTP"),
            }
        };
        assert_eq!(home, ftpd.root.display().to_string());
        assert_eq!(ask.secrets_asked(), 1, "no se ha preguntado la contraseña");
        let log = ftpd.server_log();
        assert!(log.contains("USER root"), "{log}");
    }
}
