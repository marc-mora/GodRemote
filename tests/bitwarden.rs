//! Credenciales sacadas de Bitwarden, de extremo a extremo: se conecta por
//! SSH (a un servidor de russh en el propio proceso, con contraseña y
//! segundo factor) y por VNC (a un `x11vnc`, si está instalado) con la
//! contraseña, el usuario y el TOTP de una entrada que da `bw`.
//!
//! - Siempre: con un `bw` de mentira (`tests/bitwarden/bw-falso.sh`), que
//!   contesta como el de verdad y apunta cómo se le llama.
//! - Contra un Bitwarden de verdad si se da `GODREMOTE_VAULTWARDEN_URL` (un
//!   servidor Vaultwarden con el registro abierto, por HTTPS: `bw` no admite
//!   otra cosa; con un certificado propio, `NODE_EXTRA_CA_CERTS`) y están
//!   `bw` y `node`: se registra una cuenta nueva con
//!   `tests/bitwarden/registrar.js`, se inicia sesión con `bw login`, se
//!   crean las entradas y se conecta. Sin la variable, esa parte se omite.
#![cfg(unix)]

mod common;

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{answers, prompter};
use godremote::bitwarden::{self, BitwardenRef};
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{self, Credentials};
use godremote::totp::{Totp, TotpAlgorithm};
use russh::server::{Auth, Response, Server as _};
use russh::{MethodKind, MethodSet};
use uuid::Uuid;

const PASSWORD: &str = "c0ntraseña-de-bitwarden";
/// La que acepta el `bw` de mentira.
const FAKE_MASTER: &str = "maestra de Bitwarden ñ";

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
    // El secreto en base32, tal como lo guardaría Bitwarden.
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

/// Un equipo SSH de 127.0.0.1 cuya contraseña sale de esa entrada (el
/// usuario no está en la ficha: lo pone la entrada).
fn host(port: u16, item: Uuid, name: &str) -> Session {
    Session {
        name: name.into(),
        host: "127.0.0.1".into(),
        port,
        username: String::new(),
        auth: AuthMethod::Password,
        bitwarden: Some(BitwardenRef {
            item,
            name: name.into(),
            no_totp: false,
        }),
        ..Default::default()
    }
}

// --- Con un `bw` de mentira -------------------------------------------------

/// La carpeta del `bw` de mentira.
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
        Self { dir }
    }

    fn program(&self) -> PathBuf {
        self.dir.join("bw")
    }

    /// Una entrada de inicio de sesión, como la imprime `bw get item`.
    fn add_item(&self, id: Uuid, name: &str, password: &str, totp: Option<&str>) {
        let item = serde_json::json!({
            "object": "item", "id": id.to_string(), "type": 1, "reprompt": 0,
            "name": name, "organizationId": null, "folderId": null,
            "login": {
                "username": "ana", "password": password, "totp": totp,
                "uris": [{"match": null, "uri": "ssh://127.0.0.1"}],
            },
            "passwordHistory": [], "deletedDate": null,
        });
        std::fs::write(self.dir.join(format!("item-{id}.json")), item.to_string()).unwrap();
    }

    fn remove_item(&self, id: Uuid) {
        std::fs::remove_file(self.dir.join(format!("item-{id}.json"))).unwrap();
    }

    fn state(&self) -> String {
        std::fs::read_to_string(self.dir.join("estado"))
            .unwrap()
            .trim()
            .to_string()
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("llamadas"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }
}

async fn ssh_with_a_fake_bw(dir: &Path) {
    let fake = FakeBw::new(dir);
    bitwarden::set_program(&fake.program().display().to_string());
    let (pam_port, pam_secret) = start(Mode::PasswordAndCode).await;
    let (plain_port, _) = start(Mode::Password).await;
    let (web, plain) = (Uuid::new_v4(), Uuid::new_v4());
    fake.add_item(web, "web-01", PASSWORD, Some(&pam_secret));
    fake.add_item(plain, "solo-contraseña", PASSWORD, None);

    // 1. Contraseña, usuario y código TOTP salen de la entrada: solo se
    //    pregunta la contraseña maestra de Bitwarden, y a la segunda
    //    acierta. Nada queda para el baúl de GodRemote.
    let (result, asked, notes) =
        connect(&host(pam_port, web, "web-01"), &["mala", FAKE_MASTER]).await;
    assert_eq!(result, Ok(vec![]), "{notes}");
    assert_eq!(
        asked,
        [
            "Contraseña maestra de Bitwarden (ana@example.com)",
            "Esa no es. Contraseña maestra de Bitwarden (ana@example.com)"
        ]
    );
    assert!(
        notes.contains("Credenciales leídas de Bitwarden («web-01»)"),
        "{notes}"
    );
    assert!(notes.contains("Autenticando como ana"), "{notes}");
    assert!(
        notes.contains("Código de verificación TOTP enviado"),
        "{notes}"
    );
    assert!(
        !notes.contains(PASSWORD) && !notes.contains(FAKE_MASTER),
        "{notes}"
    );
    assert!(bitwarden::store().is_unlocked());

    // 2. Otro equipo: ya no se pregunta nada, y se lee su entrada una sola
    //    vez (una sola llamada a `bw`).
    let before = fake.calls().len();
    let (result, asked, notes) = connect(&host(plain_port, plain, "solo-contraseña"), &[]).await;
    assert_eq!(result, Ok(vec![]), "{notes}");
    assert!(asked.is_empty(), "{asked:?}");
    let new_calls = fake.calls()[before..].to_vec();
    assert_eq!(new_calls.len(), 1, "{new_calls:?}");
    assert!(new_calls[0].starts_with(&format!("get item {plain}|")));

    // 3. La entrada ya no existe: se dice (también en la pregunta) y se pide
    //    a mano; lo tecleado sí puede ir al baúl, como siempre.
    fake.remove_item(plain);
    let mut lost = host(plain_port, plain, "solo-contraseña");
    lost.username = "ana".into();
    let (result, asked, notes) = connect(&lost, &[PASSWORD]).await;
    assert_eq!(
        result,
        Ok(vec![(lost.password_key(), PASSWORD.to_string())]),
        "{notes}"
    );
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0]
            .starts_with("No se ha podido usar Bitwarden: la entrada ya no está en Bitwarden.\n\n"),
        "{asked:?}"
    );
    assert!(
        asked[0].ends_with("Contraseña para ana@127.0.0.1"),
        "{asked:?}"
    );

    // 4. Al bloquear (el baúl de GodRemote se bloquea, o se cierra), se
    //    olvida la llave y se ejecuta `bw lock`.
    assert!(bitwarden::store().lock());
    assert_eq!(fake.state(), "locked");
    assert!(!bitwarden::store().is_unlocked());

    // La contraseña maestra nunca va en los argumentos de `bw`, ni la llave
    // de sesión (`--session`): las dos, solo en el entorno del hijo.
    let calls = fake.calls();
    assert!(calls.iter().any(|c| c.starts_with("lock|")));
    for call in &calls {
        assert!(
            !call.contains(FAKE_MASTER) && !call.contains("mala"),
            "{call}"
        );
        assert!(!call.contains("--session"), "{call}");
        assert_eq!(
            call.contains("|master=si|"),
            call.starts_with("unlock "),
            "{call}"
        );
    }
}

/// VNC con la contraseña de una entrada, contra un `x11vnc`. Devuelve
/// `false` si faltan los programas y no se ha podido probar.
fn vnc_with_a_fake_bw(rt: &tokio::runtime::Runtime, dir: &Path) -> bool {
    use godremote::desktop::{DesktopEvent, DesktopInput};
    use godremote::model::Protocol;

    const VNC_PASSWORD: &str = "secreto1";

    if ["Xvfb", "x11vnc"]
        .iter()
        .any(|program| common::find_program(program).is_none())
    {
        return false;
    }
    let fake = FakeBw::new(dir);
    bitwarden::set_program(&fake.program().display().to_string());
    let screen = Uuid::new_v4();
    fake.add_item(screen, "pantalla", VNC_PASSWORD, None);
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
        ..host(port, screen, "pantalla")
    };
    // Solo se pregunta la contraseña maestra; la de VNC sale de la entrada y
    // no hay nada que guardar en el baúl.
    let human = answers(false, &[FAKE_MASTER]);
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
    assert_eq!(asked, ["Contraseña maestra de Bitwarden (ana@example.com)"]);
    assert!(
        notes
            .iter()
            .any(|n| n.contains("Credenciales leídas de Bitwarden («pantalla»)")),
        "{notes:?}"
    );
    let _ = backend.input.send(DesktopInput::Close);
    assert!(bitwarden::store().lock());
    true
}

// --- Contra un Vaultwarden de verdad --------------------------------------

/// Ejecuta `bw` (el de verdad) como lo haría el usuario en su terminal.
fn bw(program: &Path, args: &[&str], stdin: Option<&str>, env: &[(&str, &str)]) -> String {
    let mut command = Command::new(program);
    command
        .args(args)
        .env("BW_NOINTERACTION", "true")
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = command.spawn().unwrap();
    if let Some(input) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "bw {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Crea una entrada con `bw create item` (el JSON, en base64, por la
/// entrada estándar) y devuelve su identificador.
fn create_item(program: &Path, session: &str, item: serde_json::Value) -> Uuid {
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(item.to_string());
    let created = bw(
        program,
        &["create", "item"],
        Some(&encoded),
        &[("BW_SESSION", session)],
    );
    let created: serde_json::Value = serde_json::from_str(&created).unwrap();
    Uuid::parse_str(created["id"].as_str().unwrap()).unwrap()
}

/// Un programa del PATH (npm los deja fuera de las carpetas del sistema).
fn in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
        .or_else(|| common::find_program(name))
}

/// Devuelve `false` si faltan `bw` o `node`.
async fn ssh_with_a_real_vaultwarden(dir: &Path, url: &str) -> bool {
    let (Some(program), Some(node)) = (in_path("bw"), in_path("node")) else {
        eprintln!("VAULTWARDEN OMITIDO: faltan bw o node");
        return false;
    };
    let master = format!("maestra de verdad ñ {}", Uuid::new_v4().simple());
    let email = format!("godremote-{}@example.com", Uuid::new_v4().simple());

    // Una cuenta nueva, registrada por la API con el cifrado del cliente.
    let registrar = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/bitwarden/registrar.js")
        .canonicalize()
        .or_else(|_| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../tests/bitwarden/registrar.js")
                .canonicalize()
        })
        .unwrap();
    let registered = Command::new(node)
        .arg(&registrar)
        .args([url, email.as_str()])
        .env("BW_TEST_PASSWORD", &master)
        .output()
        .unwrap();
    assert!(
        registered.status.success(),
        "registro: {}",
        String::from_utf8_lossy(&registered.stderr)
    );

    // Lo que el usuario hace una vez, a mano, en un terminal.
    bw(&program, &["config", "server", url], None, &[]);
    let session = bw(
        &program,
        &[
            "login",
            &email,
            "--passwordenv",
            "BW_TEST_PASSWORD",
            "--raw",
        ],
        None,
        &[("BW_TEST_PASSWORD", &master)],
    );
    let (pam_port, pam_secret) = start(Mode::PasswordAndCode).await;
    let (other_port, other_secret) = start(Mode::PasswordAndCode).await;
    let web = create_item(
        &program,
        &session,
        serde_json::json!({
            "type": 1, "name": "web-01 (Vaultwarden)", "notes": null,
            "login": {
                "username": "ana", "password": PASSWORD, "totp": pam_secret,
                "uris": [{"uri": "ssh://127.0.0.1"}],
            },
        }),
    );
    // La clave TOTP, como URI otpauth://.
    let other = create_item(
        &program,
        &session,
        serde_json::json!({
            "type": 1, "name": "web-02 (Vaultwarden)",
            "login": {
                "username": "ana", "password": PASSWORD,
                "totp": format!("otpauth://totp/Prueba:ana?secret={other_secret}&issuer=Prueba"),
            },
        }),
    );
    create_item(
        &program,
        &session,
        serde_json::json!({
            "type": 2, "name": "web-03, una nota", "secureNote": {"type": 0},
            "notes": "no es un inicio de sesión",
        }),
    );
    // El usuario deja `bw` bloqueado: GodRemote tiene que desbloquearlo.
    bw(&program, &["lock"], None, &[]);
    bitwarden::set_program(&program.display().to_string());

    // 1. Se pregunta la contraseña maestra (a la segunda acierta) y la
    //    contraseña, el usuario y el código salen de la entrada.
    let (result, asked, notes) = connect(&host(pam_port, web, "web-01"), &["mala", &master]).await;
    assert_eq!(result, Ok(vec![]), "{notes}");
    assert_eq!(
        asked,
        [
            format!("Contraseña maestra de Bitwarden ({email})"),
            format!("Esa no es. Contraseña maestra de Bitwarden ({email})"),
        ]
    );
    assert!(
        notes.contains("Credenciales leídas de Bitwarden («web-01 (Vaultwarden)»)"),
        "{notes}"
    );
    assert!(
        notes.contains("Código de verificación TOTP enviado"),
        "{notes}"
    );
    assert!(!notes.contains(PASSWORD) && !notes.contains(&master));

    // 2. La otra entrada (TOTP como URI), sin preguntar nada.
    let (result, asked, notes) = connect(&host(other_port, other, "web-02"), &[]).await;
    assert_eq!(result, Ok(vec![]), "{notes}");
    assert!(asked.is_empty(), "{asked:?}");

    // 3. El buscador de la ficha: solo las de inicio de sesión, con nombre,
    //    usuario y direcciones.
    let store = bitwarden::store();
    let listing = store.search("web-0").unwrap();
    let names: Vec<&str> = listing.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["web-01 (Vaultwarden)", "web-02 (Vaultwarden)"]);
    assert_eq!(listing.items[0].username, "ana");
    assert_eq!(listing.items[0].uris, ["ssh://127.0.0.1"]);
    assert!(listing.items.iter().all(|i| i.totp && i.password));
    assert!(store.search("no-existe-nada-así").unwrap().items.is_empty());
    store.sync().unwrap();
    let status = store.status().unwrap();
    assert_eq!(status.state, bitwarden::VaultState::Unlocked);
    assert_eq!(status.email, email);

    // 4. Bloquear: `bw lock` de verdad, que destruye la clave que `bw`
    //    guarda cifrada con la llave de sesión mientras está desbloqueado.
    //    Después se vuelve a preguntar.
    assert!(unlocked_on_disk(), "bw no guarda nada desbloqueado");
    assert!(store.lock());
    assert!(!unlocked_on_disk(), "bw sigue desbloqueado tras bw lock");
    let status: serde_json::Value =
        serde_json::from_str(&bw(&program, &["status"], None, &[])).unwrap();
    assert_eq!(status["status"], "locked");
    let (result, asked, notes) = connect(&host(pam_port, web, "web-01"), &[&master]).await;
    assert_eq!(result, Ok(vec![]), "{notes}");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(unlocked_on_disk());
    assert!(store.lock());
    assert!(!unlocked_on_disk());
    let _ = dir;
    true
}

/// `true` si `bw` tiene guardada la clave de la cuenta protegida con una
/// llave de sesión (`__PROTECTED__…`): lo está mientras sigue desbloqueado.
fn unlocked_on_disk() -> bool {
    let dir = std::env::var_os("BITWARDENCLI_APPDATA_DIR").unwrap();
    let data = std::fs::read_to_string(Path::new(&dir).join("data.json")).unwrap();
    let data: serde_json::Value = serde_json::from_str(&data).unwrap();
    data.as_object()
        .unwrap()
        .keys()
        .any(|key| key.starts_with("__PROTECTED__"))
}

#[test]
fn credentials_come_from_bitwarden() {
    let dir = tempfile::tempdir().unwrap();
    let url = std::env::var("GODREMOTE_VAULTWARDEN_URL")
        .ok()
        .filter(|u| !u.trim().is_empty());
    // SAFETY: único test de este binario; aún no hay otros hilos.
    unsafe {
        std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts"));
        // El `bw` de verdad guarda su sesión aquí, y no en la del usuario.
        std::env::set_var("BITWARDENCLI_APPDATA_DIR", dir.path().join("bw-datos"));
        // `bw` no hace caso de NO_PROXY: a un servidor de este equipo se va
        // directamente.
        if url
            .as_deref()
            .is_some_and(|u| u.contains("://127.0.0.1") || u.contains("://localhost"))
        {
            for name in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
                std::env::remove_var(name);
            }
        }
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(ssh_with_a_fake_bw(dir.path()));
    if !vnc_with_a_fake_bw(&rt, &dir.path().join("vnc")) {
        eprintln!("VNC OMITIDO: falta Xvfb o x11vnc");
    }
    match url {
        Some(url) => {
            let real = dir.path().join("real");
            std::fs::create_dir_all(&real).unwrap();
            if rt.block_on(ssh_with_a_real_vaultwarden(&real, &url)) {
                eprintln!("Probado contra el Vaultwarden de {url}");
            }
        }
        None => eprintln!("VAULTWARDEN OMITIDO: sin GODREMOTE_VAULTWARDEN_URL"),
    }
}
