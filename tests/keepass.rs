//! Credenciales sacadas de KeePass, de extremo a extremo: se conecta por SSH
//! (a un servidor de russh en el propio proceso, con contraseña y segundo
//! factor) y por VNC (a un `x11vnc`, si está instalado) con la contraseña, el
//! usuario y el TOTP de una entrada de una base `.kdbx` generada aquí mismo.

mod common;

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{answers, prompter};
use godremote::keepass::KeePassRef;
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{self, Credentials};
use godremote::totp::{Totp, TotpAlgorithm};
use keepass::config::KdfConfig;
use keepass::db::fields;
use russh::server::{Auth, Response, Server as _};
use russh::{MethodKind, MethodSet};
use uuid::Uuid;

const PASSWORD: &str = "c0ntraseña-de-keepass";
const MASTER: &str = "maestra de la base";

// --- La base de KeePass ---------------------------------------------------

/// Una entrada de la base de pruebas.
struct Item {
    id: Uuid,
    title: &'static str,
    user: &'static str,
    password: String,
    /// Secreto TOTP en base32, si la entrada lo trae.
    otp: Option<String>,
}

/// Escribe una base con esas entradas, dentro del grupo «Servidores».
fn write_database(file: &Path, master: &str, items: &[Item]) {
    let mut db = keepass::Database::new();
    // Derivación rápida: aquí no se prueba su coste.
    db.config.kdf_config = KdfConfig::Aes { rounds: 64 };
    let mut root = db.root_mut();
    let mut group = root.add_group();
    group.name = "Servidores".into();
    for item in items {
        group.add_entry_with_id(item.id.into()).unwrap().edit(|e| {
            e.set_unprotected(fields::TITLE, item.title);
            e.set_unprotected(fields::USERNAME, item.user);
            e.set_protected(fields::PASSWORD, item.password.as_str());
            if let Some(secret) = &item.otp {
                e.set_protected(
                    fields::OTP,
                    format!(
                        "otpauth://totp/{}?secret={secret}&period=30&digits=6",
                        item.title
                    ),
                );
            }
        });
    }
    let mut out = Vec::new();
    db.save(&mut out, keepass::DatabaseKey::new().with_password(master))
        .unwrap();
    std::fs::write(file, out).unwrap();
}

fn reference(file: &Path, item: &Item) -> KeePassRef {
    KeePassRef {
        file: file.display().to_string(),
        entry: item.id,
        path: format!("Servidores / {}", item.title),
        ..Default::default()
    }
}

// --- El servidor SSH ------------------------------------------------------

/// Qué exige el servidor para dejar entrar.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Solo la contraseña.
    Password,
    /// Como PAM: contraseña y código, por keyboard-interactive.
    PasswordAndCode,
}

#[derive(Clone)]
struct TestServer {
    mode: Mode,
    totp: Totp,
    /// Códigos ya aceptados: no valen otra vez.
    used: Arc<Mutex<HashSet<String>>>,
}

fn only(method: MethodKind) -> Option<MethodSet> {
    Some(MethodSet::from(&[method][..]))
}

impl russh::server::Server for TestServer {
    type Handler = TestServer;
    fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self {
        self.clone()
    }
}

impl russh::server::Handler for TestServer {
    type Error = anyhow::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(match self.mode {
            Mode::Password if user == "ana" && password == PASSWORD => Auth::Accept,
            Mode::Password => Auth::Reject {
                proceed_with_methods: only(MethodKind::Password),
                partial_success: false,
            },
            Mode::PasswordAndCode => Auth::Reject {
                proceed_with_methods: only(MethodKind::KeyboardInteractive),
                partial_success: false,
            },
        })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _submethods: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        if self.mode != Mode::PasswordAndCode {
            return Ok(Auth::reject());
        }
        let Some(response) = response else {
            return Ok(Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![
                    ("Password: ".into(), false),
                    ("Verification code: ".into(), false),
                ]
                .into(),
            });
        };
        let got: Vec<String> = response
            .map(|b| String::from_utf8_lossy(&b).to_string())
            .collect();
        let now = self.totp.step_at(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        );
        let code = got.get(1).cloned().unwrap_or_default();
        let code_ok = (now.saturating_sub(5)..=now + 5)
            .any(|step| self.totp.code_for_step(step) == code)
            && self.used.lock().unwrap().insert(code);
        Ok(
            if user == "ana" && got.first().is_some_and(|p| p == PASSWORD) && code_ok {
                Auth::Accept
            } else {
                Auth::Reject {
                    proceed_with_methods: only(MethodKind::KeyboardInteractive),
                    partial_success: false,
                }
            },
        )
    }
}

/// Arranca un servidor con su propio secreto TOTP. Devuelve su puerto y el
/// secreto en base32.
async fn start(mode: Mode) -> (u16, String) {
    let mut secret = [0u8; 20];
    rand::fill(&mut secret);
    let totp = Totp::new(secret.to_vec(), TotpAlgorithm::Sha1, 6, 30).unwrap();
    // El secreto en base32, tal como lo guardaría KeePass.
    let base32 = totp
        .to_uri()
        .split("secret=")
        .nth(1)
        .and_then(|rest| rest.split('&').next())
        .unwrap()
        .to_string();
    let methods: &[MethodKind] = match mode {
        Mode::Password => &[MethodKind::Password],
        Mode::PasswordAndCode => &[MethodKind::KeyboardInteractive],
    };
    let config = Arc::new(russh::server::Config {
        methods: MethodSet::from(methods),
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
    let mut server = TestServer {
        mode,
        totp,
        used: Default::default(),
    };
    tokio::spawn(async move {
        let _ = server.run_on_socket(config, &socket).await;
    });
    (port, base32)
}

/// Conecta y devuelve el resultado (lo que habría que guardar en el baúl),
/// lo que se preguntó y los avisos.
async fn connect(
    session: &Session,
    typed: &[&str],
) -> (Result<Vec<(String, String)>, String>, Vec<String>, String) {
    let human = answers(true, typed);
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = notes.clone();
    let status = move |s: String| sink.lock().unwrap().push(s);
    let result = ssh::connect(
        session,
        Credentials::default(),
        &prompter(human.clone()),
        &status,
    )
    .await
    .map(|connected| connected.to_save)
    .map_err(|e| format!("{e:#}"));
    let asked = human.messages.lock().unwrap().clone();
    let notes = notes.lock().unwrap().join("\n");
    (result, asked, notes)
}

async fn ssh_with_keepass(dir: &Path) {
    let file = dir.join("equipo.kdbx");
    let (pam_port, pam_secret) = start(Mode::PasswordAndCode).await;
    let (other_port, other_secret) = start(Mode::PasswordAndCode).await;
    let (plain_port, _) = start(Mode::Password).await;
    let items = |web_password: &str| {
        vec![
            Item {
                id: Uuid::from_u128(1),
                title: "web-01",
                user: "ana",
                password: web_password.to_string(),
                otp: Some(pam_secret.clone()),
            },
            Item {
                id: Uuid::from_u128(2),
                title: "web-02",
                user: "ana",
                password: PASSWORD.to_string(),
                otp: Some(other_secret.clone()),
            },
            Item {
                id: Uuid::from_u128(3),
                title: "sin-totp",
                user: "ana",
                password: PASSWORD.to_string(),
                otp: None,
            },
        ]
    };
    let all = items(PASSWORD);
    write_database(&file, MASTER, &all);
    let host = |port: u16, item: &Item| Session {
        name: item.title.into(),
        host: "127.0.0.1".into(),
        port,
        // El usuario no está en la ficha: lo pone la entrada.
        username: String::new(),
        auth: AuthMethod::Password,
        keepass: Some(reference(&file, item)),
        ..Default::default()
    };

    // 1. Contraseña, usuario y código TOTP salen de la entrada: solo se
    //    pregunta la contraseña maestra de la base, y a la segunda acierta.
    let web = host(pam_port, &all[0]);
    let (result, asked, notes) = connect(&web, &["mala", MASTER]).await;
    assert_eq!(result, Ok(vec![]), "{notes}");
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(
        asked[0],
        "Contraseña maestra de la base de KeePass «equipo.kdbx»"
    );
    assert!(asked[1].starts_with("Esa no es."), "{asked:?}");
    assert!(
        notes.contains("Credenciales leídas de KeePass («Servidores / web-01»)"),
        "{notes}"
    );
    assert!(notes.contains("Autenticando como ana"), "{notes}");
    assert!(
        notes.contains("Código de verificación TOTP enviado"),
        "{notes}"
    );
    // Ni la contraseña ni la maestra salen en los avisos.
    assert!(
        !notes.contains(PASSWORD) && !notes.contains(MASTER),
        "{notes}"
    );

    // 2. Otro equipo de la misma base: ya no se pregunta nada.
    let (result, asked, notes) = connect(&host(other_port, &all[1]), &[]).await;
    assert_eq!(result, Ok(vec![]), "{notes}");
    assert_eq!(asked, Vec::<String>::new());

    // 3. Un servidor de solo contraseña, con una entrada sin TOTP.
    let plain = host(plain_port, &all[2]);
    let (result, asked, notes) = connect(&plain, &[]).await;
    assert_eq!(result, Ok(vec![]), "{notes}");
    assert_eq!(asked, Vec::<String>::new());
    assert!(!notes.contains("TOTP"), "{notes}");

    // 4. La entrada tiene una contraseña que ya no vale: el servidor la
    //    rechaza y se pregunta a mano, como con una del baúl.
    write_database(&file, MASTER, &items("caducada"));
    let (plain_stale_port, _) = start(Mode::Password).await;
    let mut stale = host(plain_stale_port, &all[0]);
    stale.keepass.as_mut().unwrap().no_totp = true;
    let (result, asked, notes) = connect(&stale, &[PASSWORD]).await;
    assert_eq!(
        result,
        Ok(vec![(stale.password_key(), PASSWORD.to_string())]),
        "{notes}"
    );
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].contains("Contraseña para ana@127.0.0.1"),
        "{asked:?}"
    );
    assert!(notes.contains("fue rechazada"), "{notes}");

    // 5. La entrada se ha borrado de la base: se dice (también en la
    //    pregunta) y se pide a mano. El usuario tampoco está: se pregunta.
    write_database(&file, MASTER, &all[1..]);
    let (result, asked, notes) =
        connect(&plain_with(plain_port, &file, &all[0]), &["ana", PASSWORD]).await;
    assert!(result.is_ok(), "{result:?}\n{notes}");
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(
        asked[0].starts_with(
            "No se ha podido usar KeePass: la entrada «Servidores / web-01» ya no está en la \
             base de KeePass «equipo.kdbx».\n\nUsuario para 127.0.0.1"
        ),
        "{asked:?}"
    );
    assert!(
        asked[1].contains("Contraseña para ana@127.0.0.1"),
        "{asked:?}"
    );
    assert!(notes.contains("No se ha podido usar KeePass"), "{notes}");

    // 6. La base no está: lo mismo, sin preguntar su contraseña maestra.
    let mut lost = plain.clone();
    lost.username = "ana".into();
    lost.keepass.as_mut().unwrap().file = dir.join("no-esta.kdbx").display().to_string();
    let (result, asked, notes) = connect(&lost, &[PASSWORD]).await;
    assert!(result.is_ok(), "{result:?}\n{notes}");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].starts_with("No se ha podido usar KeePass: no se puede leer la base de KeePass"),
        "{asked:?}"
    );
    assert!(
        asked[0].ends_with("Contraseña para ana@127.0.0.1"),
        "{asked:?}"
    );

    // 7. Otra base, truncada: se explica y se pide a mano.
    let cut = dir.join("cortada.kdbx");
    let whole = std::fs::read(&file).unwrap();
    std::fs::write(&cut, &whole[..whole.len() / 2]).unwrap();
    let mut broken = lost.clone();
    broken.keepass.as_mut().unwrap().file = cut.display().to_string();
    let (result, asked, notes) = connect(&broken, &[MASTER, PASSWORD]).await;
    assert!(result.is_ok(), "{result:?}\n{notes}");
    assert!(
        asked
            .last()
            .unwrap()
            .contains("la base de KeePass no es válida"),
        "{asked:?}"
    );

    // 8. No se da la contraseña maestra (otra base, aún sin abrir): se
    //    conecta igual, a mano.
    let second = dir.join("otra.kdbx");
    write_database(&second, MASTER, &all);
    let mut unopened = lost.clone();
    unopened.keepass.as_mut().unwrap().file = second.display().to_string();
    let human = answers(true, &[]);
    let quiet = |_: String| {};
    let error = ssh::connect(
        &unopened,
        Credentials::default(),
        &prompter(human.clone()),
        &quiet,
    )
    .await
    .err()
    .map(|e| format!("{e:#}"));
    // (Se cancelan las dos preguntas: la de KeePass y la de la contraseña.)
    assert_eq!(error.as_deref(), Some("Autenticación cancelada"));
    let asked = human.messages.lock().unwrap().clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(
        asked[1].starts_with("No se ha podido usar KeePass: no se ha dado la contraseña maestra"),
        "{asked:?}"
    );
}

/// Un equipo del servidor de solo contraseña cuya entrada es `item`.
fn plain_with(port: u16, file: &Path, item: &Item) -> Session {
    Session {
        host: "127.0.0.1".into(),
        port,
        keepass: Some(reference(file, item)),
        ..Default::default()
    }
}

// --- VNC --------------------------------------------------------------------

/// VNC con la contraseña de una entrada, contra un `x11vnc`. Devuelve
/// `false` si faltan los programas y no se ha podido probar.
#[cfg(unix)]
fn vnc_with_keepass(rt: &tokio::runtime::Runtime, dir: &Path) -> bool {
    use godremote::desktop::{DesktopEvent, DesktopInput};
    use godremote::model::Protocol;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    const VNC_PASSWORD: &str = "secreto1";

    if ["Xvfb", "x11vnc"]
        .iter()
        .any(|program| common::find_program(program).is_none())
    {
        return false;
    }
    let file: PathBuf = dir.join("escritorios.kdbx");
    let item = Item {
        id: Uuid::from_u128(7),
        title: "pantalla",
        user: "",
        password: VNC_PASSWORD.to_string(),
        otp: None,
    };
    write_database(&file, MASTER, std::slice::from_ref(&item));
    let xvfb = common::start_xvfb(common::free_display(), "640x480x24", &[]);
    let port = common::free_port();
    let _vnc = common::Killed(
        Command::new("x11vnc")
            .args(["-display", &xvfb.name()])
            .args(["-rfbport", &port.to_string(), "-localhost"])
            .args(["-passwd", VNC_PASSWORD, "-forever", "-shared", "-quiet"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    common::wait_port(port);
    let session = Session {
        protocol: Protocol::Vnc,
        host: "127.0.0.1".into(),
        port,
        keepass: Some(reference(&file, &item)),
        ..Default::default()
    };
    // Solo se pregunta la contraseña maestra de la base; la de VNC sale de
    // la entrada y no hay nada que guardar en el baúl.
    let human = answers(false, &[MASTER]);
    let backend = godremote::vnc::spawn(rt.handle(), session, None, prompter(human.clone()));
    let mut saved = vec![];
    let mut notes = vec![];
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        match backend
            .events
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
        {
            Ok(DesktopEvent::Connected) => break,
            Ok(DesktopEvent::SaveSecrets(secrets)) => saved.extend(secrets),
            Ok(DesktopEvent::Status(text)) => notes.push(text),
            Ok(DesktopEvent::Closed(e)) => panic!("VNC cerrado: {e:?}\n{notes:?}"),
            Ok(_) => {}
            Err(_) => panic!("VNC no conectó a tiempo\n{notes:?}"),
        }
    }
    assert_eq!(saved, vec![]);
    let asked = human.messages.lock().unwrap().clone();
    assert_eq!(
        asked,
        ["Contraseña maestra de la base de KeePass «escritorios.kdbx»"]
    );
    assert!(
        notes
            .iter()
            .any(|n| n.contains("Credenciales leídas de KeePass")),
        "{notes:?}"
    );
    let _ = backend.input.send(DesktopInput::Close);
    true
}

#[cfg(not(unix))]
fn vnc_with_keepass(_: &tokio::runtime::Runtime, _: &Path) -> bool {
    false
}

#[test]
fn credentials_come_from_keepass() {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: único test de este binario; aún no hay otros hilos.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(ssh_with_keepass(dir.path()));
    if !vnc_with_keepass(&rt, dir.path()) {
        eprintln!("VNC OMITIDO: falta Xvfb o x11vnc");
    }
}
