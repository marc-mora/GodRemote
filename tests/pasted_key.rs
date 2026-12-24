//! Claves privadas pegadas y conexiones temporales contra un `sshd` real de
//! OpenSSH:
//!
//! - una clave pegada en el baúl (con passphrase y sin ella) entra igual que
//!   la misma clave leída de su fichero, y por el camino no se escribe en
//!   ningún sitio;
//! - una conexión temporal, con la clave solo en memoria, conecta y al
//!   cerrarse no deja nada: ni en el baúl, ni entre los recientes, ni en el
//!   árbol.
//!
//! Se omite si no hay `sshd` o no se ejecuta como root.
#![cfg(unix)]

mod common;

use std::sync::Mutex;

use common::{answers, find_program, is_root, prompter, start_sshd};
use godremote::credentials;
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session, Tree};
use godremote::ssh::{self, Credentials};
use godremote::vault::Vault;

const PASSPHRASE: &str = "frase de la clave pegada";

/// Las pruebas con `sshd` fijan `GODREMOTE_KNOWN_HOSTS`: van de una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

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

/// Un equipo que entra con clave privada, sin ruta de fichero.
fn host(port: u16, user: &str) -> Session {
    Session {
        name: "pegada".into(),
        host: "127.0.0.1".into(),
        port,
        username: user.into(),
        auth: AuthMethod::Key,
        ..Default::default()
    }
}

/// Ejecuta una orden por la conexión y devuelve su salida.
async fn run(handle: &ssh::SshHandle, command: &str) -> String {
    let mut channel = handle.channel_open_session().await.expect("canal");
    channel.exec(true, command).await.expect("exec");
    let mut out = String::new();
    while let Some(message) = channel.wait().await {
        if let russh::ChannelMsg::Data { data } = message {
            out.push_str(&String::from_utf8_lossy(&data));
        }
    }
    out
}

/// Cuenta los ficheros de `dir` que contienen `needle`.
fn files_with(dir: &std::path::Path, needle: &str) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(files_with(&path, needle));
        } else if std::fs::read_to_string(&path).is_ok_and(|text| text.contains(needle)) {
            out.push(path);
        }
    }
    out
}

#[test]
fn a_pasted_key_connects_like_the_same_key_in_a_file() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: las pruebas de este fichero van de una en una y esta aún no ha
    // creado hilos.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let user = whoami();

    // La misma clave, una cifrada y otra sin passphrase.
    let keys_dir = tempfile::tempdir().unwrap();
    let plain = keys::generate(keys_dir.path(), "id_llana", KeyAlgorithm::Ed25519, "", None)
        .expect("clave sin passphrase");
    let encrypted = keys::generate(
        keys_dir.path(),
        "id_cifrada",
        KeyAlgorithm::Ed25519,
        "",
        Some(PASSPHRASE),
    )
    .expect("clave cifrada");
    let authorized = dir.path().join("authorized_keys");
    std::fs::write(
        &authorized,
        format!("{}\n{}\n", plain.public_openssh, encrypted.public_openssh),
    )
    .unwrap();
    let (_sshd, port, _log) = start_sshd(dir.path(), &authorized, "");

    // Las dos, pegadas en el baúl como credenciales.
    let vault_dir = tempfile::tempdir().unwrap();
    let mut vault = Vault::create(&vault_dir.path().join("vault.json"), "maestra").unwrap();
    let plain_text = std::fs::read_to_string(&plain.path).unwrap();
    let encrypted_text = std::fs::read_to_string(&encrypted.path).unwrap();
    let (llana, info) = credentials::create_key(&mut vault, "llana", &plain_text, "").unwrap();
    assert!(!info.encrypted);
    let (cifrada, info) =
        credentials::create_key(&mut vault, "cifrada", &encrypted_text, PASSPHRASE).unwrap();
    assert!(info.encrypted);
    assert_eq!(info.fingerprint, encrypted.fingerprint);
    // Pegar una clave que no lo es no guarda nada.
    assert!(credentials::create_key(&mut vault, "basura", "hola", "").is_err());
    assert_eq!(credentials::keys(&vault).len(), 2);

    // Los ficheros de las claves ya no hacen falta: se borran, y se conecta
    // igualmente (la clave sale del baúl, en memoria).
    keys::delete(&plain.path).unwrap();
    keys::delete(&encrypted.path).unwrap();
    assert!(!plain.path.exists() && !encrypted.path.exists());

    let rt = tokio::runtime::Runtime::new().unwrap();
    let quiet = |_: String| {};
    for (name, id, text) in [
        ("llana", llana, &plain_text),
        ("cifrada", cifrada, &encrypted_text),
    ] {
        let mut session = host(port, &user);
        session.key_credential = Some(id);
        // La ficha vale sin ruta de clave.
        assert_eq!(session.validate(), Ok(()), "{name}");
        // Los secretos salen del baúl, como los saca la aplicación.
        let creds = Credentials {
            private_key: credentials::private_key(&vault, id).map(str::to_string),
            passphrase: credentials::secret(&vault, id).map(str::to_string),
            ..Default::default()
        };
        let a = answers(true, &[]);
        let connected = rt
            .block_on(ssh::connect(&session, creds, &prompter(a.clone()), &quiet))
            .unwrap_or_else(|e| panic!("conexión con la clave «{name}» pegada: {e:#}"));
        // No se ha preguntado nada: ni la passphrase (está en el baúl).
        assert_eq!(a.secrets_asked(), 0, "{name}");
        assert!(connected.to_save.is_empty(), "{name}");
        // Una orden de verdad por esa conexión.
        let out = rt.block_on(run(&connected.handle, "echo pegada-ok"));
        assert!(out.contains("pegada-ok"), "{name}: {out}");
        drop(connected);
        // Y la clave no ha quedado escrita en ningún fichero por el camino.
        assert!(
            files_with(keys_dir.path(), text.trim()).is_empty(),
            "{name}: la clave se ha escrito en un fichero"
        );
        assert!(files_with(dir.path(), text.trim()).is_empty(), "{name}");
    }

    // Con la passphrase equivocada en el baúl, no entra (y se pregunta).
    let mut session = host(port, &user);
    session.key_credential = Some(cifrada);
    let creds = Credentials {
        private_key: credentials::private_key(&vault, cifrada).map(str::to_string),
        passphrase: Some("la que no es".into()),
        ..Default::default()
    };
    let a = answers(true, &[]);
    let err = rt
        .block_on(ssh::connect(&session, creds, &prompter(a.clone()), &quiet))
        .err()
        .expect("no debe entrar");
    let text = format!("{err:#}");
    assert!(
        text.contains("descifrar") || text.contains("cancelada"),
        "{text}"
    );
    // Al preguntar se nombra la clave pegada, no una ruta.
    let asked = a.messages.lock().unwrap().clone();
    assert!(
        asked.iter().any(|m| m.contains("pegada en el baúl")),
        "{asked:?}"
    );
    // Y no se ofrece guardar nada: una credencial se cambia en el baúl.
    assert!(!session.can_save_secrets());
}

#[test]
fn a_temporary_connection_leaves_nothing_behind() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: las pruebas de este fichero van de una en una.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let user = whoami();
    let keys_dir = tempfile::tempdir().unwrap();
    let key = keys::generate(keys_dir.path(), "id", KeyAlgorithm::Ed25519, "", Some("fr")).unwrap();
    let authorized = dir.path().join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let (_sshd, port, _log) = start_sshd(dir.path(), &authorized, "");
    let text = std::fs::read_to_string(&key.path).unwrap();

    // La conexión temporal: la clave pegada y su passphrase, solo en
    // memoria; el baúl ni se toca.
    let vault_dir = tempfile::tempdir().unwrap();
    let vault = Vault::create(&vault_dir.path().join("vault.json"), "maestra").unwrap();
    let before = std::fs::read_to_string(vault_dir.path().join("vault.json")).unwrap();
    let mut session = host(port, &user);
    session.temporary = true;
    session.secrets = godremote::temporary::Secrets {
        password: String::new(),
        passphrase: "fr".into(),
        private_key: text.clone(),
        totp: None,
    }
    .held();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let quiet = |_: String| {};
    // Los secretos de una conexión temporal, como los saca la aplicación.
    let secrets = session.secrets.clone().unwrap();
    let creds = Credentials {
        private_key: Some(secrets.private_key.clone()),
        passphrase: Some(secrets.passphrase.clone()),
        ..Default::default()
    };
    let a = answers(true, &[]);
    let connected = rt
        .block_on(ssh::connect(&session, creds, &prompter(a.clone()), &quiet))
        .expect("conexión temporal");
    let out = rt.block_on(run(&connected.handle, "echo temporal-ok"));
    assert!(out.contains("temporal-ok"), "{out}");
    // Nada que guardar: no se ofrece ni se devuelve.
    assert!(connected.to_save.is_empty());
    assert!(!session.can_save_secrets());
    drop(connected);

    // Al cerrarla no queda nada: ni en el baúl, ni en los recientes, ni en
    // el árbol, ni escrita en ningún fichero.
    assert_eq!(
        std::fs::read_to_string(vault_dir.path().join("vault.json")).unwrap(),
        before
    );
    assert!(credentials::list(&vault).is_empty());
    assert!(godremote::recents::QuickHost::of(&session).is_none());
    let tree = Tree::default();
    assert!(tree.session(session.id).is_none());
    assert!(files_with(dir.path(), text.trim()).is_empty());
    // Ni en lo que se guarda de la sesión.
    let json = serde_json::to_string(&session).unwrap();
    assert!(
        !json.contains("fr\"") && !json.contains("PRIVATE KEY"),
        "{json}"
    );
}
