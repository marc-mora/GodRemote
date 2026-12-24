//! Credenciales guardadas del baúl contra un `sshd` real de OpenSSH: la
//! passphrase de una clave cifrada sale de una credencial con nombre que
//! usan varios equipos (y una carpeta); cambiarla cambia la de todos, el
//! usuario puede venir de ella, y lo que se teclea al fallar no se ofrece
//! guardar (una credencial se cambia en el baúl, no al conectar).
//!
//! Y la passphrase que ya estaba guardada para un equipo, reutilizada en
//! otros: convertida en credencial compartida o copiada; y la conversión
//! viaja con la sincronización a otro equipo del usuario.
//!
//! Lo que necesita `sshd` se omite si no lo hay o no se ejecuta como root.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};

use common::{find_program, is_root, start_sshd};
use godremote::credentials::{self, Change, reuse};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Folder, FolderDefaults, Node, Session, Tree};
use godremote::ssh::{self, Credentials, PromptRequest, Prompter, SecretAnswer};
use godremote::sync::{self, Keyring, SyncConfig, SyncState};
use godremote::vault::Vault;

const PASSPHRASE: &str = "frase de la credencial";

/// Las pruebas con `sshd` fijan `GODREMOTE_KNOWN_HOSTS`: van de una en una
/// (y la de la sincronización, que no toca el entorno, tampoco a la vez).
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Lo que se le ha preguntado al usuario: (mensaje, se ofrecía guardar).
type Asked = Arc<Mutex<Vec<(String, bool)>>>;

/// Acepta la clave del servidor y contesta a los secretos con `answer`
/// (o cancela), anotando cada pregunta.
fn prompter(answer: Option<&'static str>) -> (Prompter, Asked) {
    let asked: Asked = Arc::default();
    let log = asked.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(request) = rx.recv() {
            match request {
                PromptRequest::HostKey { reply, .. } => {
                    let _ = reply.send(true);
                }
                PromptRequest::ChangedKey { .. } => {}
                PromptRequest::Secret {
                    message,
                    allow_save,
                    reply,
                    ..
                } => {
                    log.lock().unwrap().push((message, allow_save));
                    let _ = reply.send(answer.map(|value| SecretAnswer {
                        value: value.into(),
                        save: true,
                    }));
                }
            }
        }
    });
    (Prompter::new(tx, Arc::new(|| {})), asked)
}

/// Los secretos de un equipo tal como los saca la aplicación del baúl.
fn creds(vault: &Vault, session: &Session) -> Credentials {
    Credentials {
        passphrase: vault.get(&session.passphrase_key()).map(str::to_string),
        ..Default::default()
    }
}

fn whoami() -> String {
    String::from_utf8_lossy(
        &std::process::Command::new("id")
            .arg("-un")
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string()
}

#[test]
fn hosts_and_folders_share_a_vault_credential() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: las pruebas van de una en una y esta aún no ha creado hilos.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let key = keys::generate(
        dir.path(),
        "id_cifrada",
        KeyAlgorithm::Ed25519,
        "",
        Some(PASSPHRASE),
    )
    .unwrap();
    let authorized = dir.path().join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let (_sshd, port, _log) = start_sshd(dir.path(), &authorized, "");

    let mut vault = Vault::create(&dir.path().join("vault.json"), "maestra").unwrap();
    let user = whoami();
    let id = credentials::create(&mut vault, "clave del equipo", &user, PASSPHRASE).unwrap();

    // Dos equipos con la credencial (uno sin usuario: lo pone ella) y un
    // tercero que la hereda de su carpeta con la autenticación.
    let host = |name: &str| Session {
        name: name.into(),
        host: "127.0.0.1".into(),
        port,
        auth: AuthMethod::Key,
        key_path: key.path.display().to_string(),
        credential: Some(id),
        ..Default::default()
    };
    let with_user = Session {
        username: user.clone(),
        ..host("con-usuario")
    };
    let without_user = host("sin-usuario");
    let mut tree = Tree::default();
    let folder = tree.add_folder(None, "Carpeta");
    if let Some(Node::Folder(Folder { defaults, .. })) = tree.find_mut(folder) {
        *defaults = FolderDefaults {
            username: user.clone(),
            auth: Some(AuthMethod::Key),
            key_path: key.path.display().to_string(),
            credential: Some(id),
            ..Default::default()
        };
    }
    let inheriting = Session {
        inherit_auth: true,
        credential: None,
        key_path: String::new(),
        ..host("hereda")
    };
    tree.insert(Some(folder), Node::Session(inheriting.clone()));
    let inheriting = tree.resolved_session(inheriting.id).unwrap();
    assert_eq!(inheriting.credential, Some(id));

    let rt = tokio::runtime::Runtime::new().unwrap();
    let quiet = |_: String| {};
    let connect = |session: &Session, vault: &Vault, answer: Option<&'static str>| {
        let mut session = session.clone();
        credentials::fill_username(&mut session, Some(vault));
        let (prompter, asked) = prompter(answer);
        let result = rt.block_on(ssh::connect(
            &session,
            creds(vault, &session),
            &prompter,
            &quiet,
        ));
        (result.map(|c| c.to_save), asked)
    };

    // 1. Todos entran con la passphrase de la credencial, sin preguntar.
    for session in [&with_user, &without_user, &inheriting] {
        let (result, asked) = connect(session, &vault, None);
        let to_save = result.unwrap_or_else(|e| panic!("{}: {e:#}", session.name));
        assert!(to_save.is_empty());
        assert!(asked.lock().unwrap().is_empty(), "{}", session.name);
    }

    // 2. Se cambia la credencial (mal): vale para todos a la vez. Al no
    //    servir, se pregunta, pero sin ofrecer guardarla: lo tecleado no
    //    cambia la credencial.
    credentials::update(
        &mut vault,
        id,
        Change {
            secret: Some("otra frase"),
            ..Default::default()
        },
    )
    .unwrap();
    for session in [&with_user, &without_user, &inheriting] {
        let (result, asked) = connect(session, &vault, Some(PASSPHRASE));
        let to_save = result.unwrap_or_else(|e| panic!("{}: {e:#}", session.name));
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 1, "{}: {asked:?}", session.name);
        assert!(!asked[0].1, "no se ofrece guardar en la credencial");
        // Nada que guardar aunque la respuesta pidiera guardarla.
        assert!(to_save.is_empty(), "{to_save:?}");
    }
    assert_eq!(credentials::secret(&vault, id), Some("otra frase"));

    // 3. Se arregla en un solo sitio y vuelven a entrar todos.
    credentials::update(
        &mut vault,
        id,
        Change {
            secret: Some(PASSPHRASE),
            ..Default::default()
        },
    )
    .unwrap();
    for session in [&with_user, &without_user, &inheriting] {
        let (result, asked) = connect(session, &vault, None);
        assert!(result.is_ok(), "{}", session.name);
        assert!(asked.lock().unwrap().is_empty());
    }

    // 4. Con el baúl bloqueado (sin secretos ni usuario de la credencial) y
    //    sin usuario propio, se pregunta el usuario y luego la passphrase.
    let locked = rt.block_on(async {
        let (tx, rx) = std::sync::mpsc::channel();
        let asked: Asked = Arc::default();
        let log = asked.clone();
        let user = user.clone();
        std::thread::spawn(move || {
            while let Ok(request) = rx.recv() {
                match request {
                    PromptRequest::HostKey { reply, .. } => {
                        let _ = reply.send(true);
                    }
                    PromptRequest::ChangedKey { .. } => {}
                    PromptRequest::Secret {
                        message,
                        echo,
                        allow_save,
                        reply,
                        ..
                    } => {
                        log.lock().unwrap().push((message, allow_save));
                        let value = if echo {
                            user.clone()
                        } else {
                            PASSPHRASE.into()
                        };
                        let _ = reply.send(Some(SecretAnswer { value, save: true }));
                    }
                }
            }
        });
        let prompter = Prompter::new(tx, Arc::new(|| {}));
        let result = ssh::connect(&without_user, Credentials::default(), &prompter, &quiet).await;
        (result.map(|c| c.to_save), asked)
    });
    let (result, asked) = locked;
    let to_save = result.expect("con el usuario y la passphrase tecleados");
    assert!(to_save.is_empty());
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[0].0.contains("Usuario para 127.0.0.1"), "{asked:?}");
    assert!(!asked[1].1, "no se ofrece guardar en la credencial");
    drop(asked);

    // 5. Borrada (y quitada del árbol), el equipo vuelve a lo suyo: se le
    //    pregunta, y esta vez sí se ofrece guardar en el baúl.
    credentials::delete(&mut vault, id).unwrap();
    let mut tree_with_host = Tree::default();
    tree_with_host.insert(None, Node::Session(with_user.clone()));
    assert_eq!(credentials::forget_references(&mut tree_with_host, id), 1);
    let own = tree_with_host.resolved_session(with_user.id).unwrap();
    assert_eq!(own.credential, None);
    let (result, asked) = connect(&own, &vault, Some(PASSPHRASE));
    let to_save = result.unwrap();
    assert!(asked.lock().unwrap()[0].1);
    assert_eq!(
        to_save,
        vec![(own.passphrase_key(), PASSPHRASE.to_string())]
    );
}

fn no_share(_: uuid::Uuid) -> bool {
    false
}

#[test]
fn a_passphrase_saved_for_one_host_is_reused_by_others() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: las pruebas van de una en una y esta aún no ha creado hilos.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let key = keys::generate(
        dir.path(),
        "id_cifrada",
        KeyAlgorithm::Ed25519,
        "",
        Some(PASSPHRASE),
    )
    .unwrap();
    let authorized = dir.path().join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let (_sshd, port, _log) = start_sshd(dir.path(), &authorized, "");
    let user = whoami();
    let host = |name: &str| Session {
        name: name.into(),
        host: "127.0.0.1".into(),
        port,
        username: user.clone(),
        auth: AuthMethod::Key,
        key_path: key.path.display().to_string(),
        ..Default::default()
    };

    // Dos equipos con la passphrase guardada como suya (lo que hace la
    // ficha, o al conectar la primera vez).
    let origin = host("origen");
    let other = host("otro");
    let mut tree = Tree::default();
    let mut vault = Vault::create(&dir.path().join("vault.json"), "maestra").unwrap();
    for s in [&origin, &other] {
        tree.insert(None, Node::Session(s.clone()));
        vault.set(&s.own_passphrase_key(), PASSPHRASE).unwrap();
    }
    let tree_file = dir.path().join("sessions.json");
    tree.save(&tree_file).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let quiet = |_: String| {};
    let connect = |session: &Session, vault: &Vault, answer: Option<&'static str>| {
        let mut session = session.clone();
        credentials::fill_username(&mut session, Some(vault));
        let (prompter, asked) = prompter(answer);
        let result = rt.block_on(ssh::connect(
            &session,
            creds(vault, &session),
            &prompter,
            &quiet,
        ));
        let asked = asked.lock().unwrap().len();
        (result.map(|c| c.to_save), asked)
    };

    // 1. Un equipo nuevo elige «la de origen» y la convierte: los dos usan
    //    la credencial y entran sin preguntar.
    let shared = host("compartido");
    let found = reuse::candidates(&tree, &vault, Some(shared.id), no_share);
    let pick = found.iter().find(|c| c.name == "origen").unwrap();
    assert!(pick.passphrase && pick.username == user);
    let done = reuse::convert(
        &mut vault,
        &mut tree,
        &pick.key,
        &pick.proposed,
        &pick.username,
        no_share,
        |tree| tree.save(&tree_file),
    )
    .unwrap();
    let shared = Session {
        credential: Some(done.credential),
        ..shared
    };
    tree.insert(None, Node::Session(shared.clone()));
    assert!(!vault.contains(&origin.own_passphrase_key()));
    assert_eq!(
        Tree::load(&tree_file)
            .unwrap()
            .session(origin.id)
            .unwrap()
            .credential,
        Some(done.credential)
    );
    for id in [origin.id, shared.id] {
        let session = tree.resolved_session(id).unwrap();
        let (result, asked) = connect(&session, &vault, None);
        let to_save = result.unwrap_or_else(|e| panic!("{}: {e:#}", session.name));
        assert!(to_save.is_empty() && asked == 0, "{}", session.name);
    }
    // Elegirla otra vez no crea otra credencial.
    let again = reuse::convert(
        &mut vault,
        &mut tree,
        &pick.key,
        "otra",
        "",
        no_share,
        |tree| tree.save(&tree_file),
    )
    .unwrap();
    assert_eq!(again.credential, done.credential);
    assert_eq!(credentials::list(&vault).len(), 1);

    // 2. Otro equipo nuevo copia solo la de «otro»: entra con su copia.
    let copy = host("copia");
    let secret = reuse::copy(&vault, &other.own_passphrase_key()).unwrap();
    vault.set(&copy.own_passphrase_key(), &secret).unwrap();
    tree.insert(None, Node::Session(copy.clone()));
    let (result, asked) = connect(&copy, &vault, None);
    assert!(result.is_ok() && asked == 0);

    // 3. Cambian las de los otros (mal): la copia sigue entrando sola; los
    //    que usan la credencial, como «otro», preguntan.
    vault
        .set(&other.own_passphrase_key(), "otra frase")
        .unwrap();
    credentials::update(
        &mut vault,
        done.credential,
        Change {
            secret: Some("otra frase"),
            ..Default::default()
        },
    )
    .unwrap();
    let (result, asked) = connect(&copy, &vault, None);
    assert!(result.is_ok() && asked == 0);
    for id in [origin.id, shared.id, other.id] {
        let session = tree.resolved_session(id).unwrap();
        let (result, asked) = connect(&session, &vault, Some(PASSPHRASE));
        assert!(result.is_ok(), "{}", session.name);
        assert_eq!(asked, 1, "{}", session.name);
    }
}

/// Un «equipo» del usuario para la sincronización: su carpeta de
/// configuración.
struct Device {
    home: tempfile::TempDir,
    config: SyncConfig,
    keys: Keyring,
}

impl Device {
    fn new(name: &str, folder: &Path) -> Self {
        Self {
            home: tempfile::tempdir().unwrap(),
            config: SyncConfig {
                enabled: true,
                folder: folder.display().to_string(),
                name: name.to_string(),
                ..Default::default()
            },
            keys: Keyring::new("contraseña de sincronización"),
        }
    }

    fn file(&self, name: &str) -> std::path::PathBuf {
        self.home.path().join(name)
    }

    fn sync(&mut self) -> sync::Outcome {
        let mut state = SyncState::load(self.home.path());
        sync::sync_once(self.home.path(), &self.config, &mut state, &mut self.keys).unwrap()
    }
}

#[test]
fn a_converted_password_travels_to_the_other_computers() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let folder = tempfile::tempdir().unwrap();
    let mut a = Device::new("a", folder.path());
    let mut b = Device::new("b", folder.path());
    let web = Session {
        name: "web-01".into(),
        host: "web.interno.example".into(),
        username: "root".into(),
        ..Default::default()
    };
    let mut tree = Tree::default();
    tree.insert(None, Node::Session(web.clone()));
    tree.save(&a.file("sessions.json")).unwrap();
    let mut vault = Vault::create(&a.file("vault.json"), "maestra").unwrap();
    vault.set(&web.own_password_key(), "s3cr3to").unwrap();
    a.sync();
    b.sync();

    // En «a» se convierte y un equipo nuevo usa la credencial.
    let sessions = a.file("sessions.json");
    let done = reuse::convert(
        &mut vault,
        &mut tree,
        &web.own_password_key(),
        "web-01",
        "root",
        no_share,
        |tree| tree.save(&sessions),
    )
    .unwrap();
    let new = Session {
        name: "web-02".into(),
        host: "web2.interno.example".into(),
        credential: Some(done.credential),
        ..Default::default()
    };
    tree.insert(None, Node::Session(new.clone()));
    tree.save(&sessions).unwrap();
    a.sync();
    let out = b.sync();
    assert!(out.conflicts.is_empty(), "{:?}", out.conflicts);
    assert!(out.applied.vault);

    // En «b», lo mismo: los dos usan la credencial, con el mismo secreto,
    // y la copia propia del de origen ya no está.
    let tree_b = Tree::load(&b.file("sessions.json")).unwrap();
    let vault_b = Vault::unlock(&b.file("vault.json"), "maestra").unwrap();
    assert!(!vault_b.contains(&web.own_password_key()));
    assert_eq!(credentials::list(&vault_b).len(), 1);
    for id in [web.id, new.id] {
        let session = tree_b.resolved_session(id).unwrap();
        assert_eq!(session.credential, Some(done.credential));
        assert_eq!(vault_b.get(&session.password_key()), Some("s3cr3to"));
    }
}
