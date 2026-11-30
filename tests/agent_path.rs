//! La ruta del agente SSH de los ajustes (la del agente de un gestor de
//! contraseñas: Bitwarden, 1Password…) contra un `ssh-agent` y un `sshd`
//! reales: con ella se autentica y se reenvía el agente que escucha ahí, y
//! no el de `SSH_AUTH_SOCK`.
//!
//! Se omite si falta `sshd`, `ssh-agent` o `ssh-add`, o si no se ejecuta
//! como root.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::{Killed, answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{self, Credentials, Endpoint};
use godremote::terminal::{TermBackend, TermCmd, TermEvent};

/// Envía una orden y espera su resultado. Lo que se teclea antes de que la
/// shell esté lista se pierde, así que se repite hasta que conteste.
fn ask(backend: &TermBackend, output: &mut String, line: &str, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !output.contains(needle) {
        assert!(
            Instant::now() < deadline,
            "no apareció {needle:?} en:\n{output}"
        );
        backend
            .cmd
            .send(TermCmd::Input(format!("{line}\n").into_bytes()))
            .unwrap();
        let retry = Instant::now() + Duration::from_millis(1500);
        while !output.contains(needle) {
            match backend
                .events
                .recv_timeout(retry.saturating_duration_since(Instant::now()))
            {
                Ok(TermEvent::Data(d)) => output.push_str(&String::from_utf8_lossy(&d)),
                Ok(TermEvent::Status(s)) => output.push_str(&format!("[{s}]\n")),
                Ok(TermEvent::Closed(e)) => panic!("sesión cerrada: {e:?}\n{output}"),
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
}

/// Arranca un `ssh-agent` que escucha en `socket` y espera a que esté.
fn start_agent(socket: &Path) -> Killed {
    let agent = Killed(
        Command::new("ssh-agent")
            .arg("-D")
            .arg("-a")
            .arg(socket)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while !socket.exists() {
        assert!(Instant::now() < deadline, "el agente no arrancó");
        std::thread::sleep(Duration::from_millis(30));
    }
    agent
}

/// Carga una clave en el agente de `socket` y devuelve su huella.
fn add_key(socket: &Path, key: &Path) -> String {
    let added = Command::new("ssh-add")
        .arg(key)
        .env("SSH_AUTH_SOCK", socket)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(added.success(), "ssh-add");
    let listed = Command::new("ssh-add")
        .arg("-l")
        .env("SSH_AUTH_SOCK", socket)
        .output()
        .unwrap();
    String::from_utf8_lossy(&listed.stdout)
        .split_whitespace()
        .find(|word| word.starts_with("SHA256:"))
        .expect("huella en ssh-add -l")
        .to_string()
}

#[test]
fn the_agent_at_the_path_of_the_settings_is_used() {
    let tools = ["sshd", "ssh-agent", "ssh-add"];
    if tools.iter().any(|p| find_program(p).is_none()) || !is_root() {
        eprintln!("OMITIDA: hace falta root y {tools:?}");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("casa");
    std::fs::create_dir_all(home.join(".gestor")).unwrap();
    // El agente «de siempre» (SSH_AUTH_SOCK) existe pero no tiene la clave;
    // el del gestor de contraseñas escucha en una ruta que no es la
    // habitual, bajo la carpeta personal.
    let usual = dir.path().join("habitual.sock");
    let custom = home.join(".gestor").join("agente ssh.sock");
    // SAFETY: único test de este binario, antes de crear hilos.
    unsafe {
        std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts"));
        std::env::set_var("SSH_AUTH_SOCK", &usual);
        std::env::set_var("HOME", &home);
    }
    let _usual_agent = start_agent(&usual);
    let _custom_agent = start_agent(&custom);
    let key = keys::generate(dir.path(), "del_gestor", KeyAlgorithm::Ed25519, "", None).unwrap();
    let fingerprint = add_key(&custom, &key.path);
    // La clave no se queda en disco: solo la tiene el agente del gestor.
    std::fs::remove_file(&key.path).unwrap();

    let authorized = dir.path().join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let (_sshd, port, _log) = start_sshd(dir.path(), &authorized, "AllowAgentForwarding yes\n");
    let user = String::from_utf8_lossy(&Command::new("id").arg("-un").output().unwrap().stdout)
        .trim()
        .to_string();
    let session = Session {
        name: "destino".into(),
        host: "127.0.0.1".into(),
        port,
        username: user,
        auth: AuthMethod::Agent,
        ..Default::default()
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let quiet = |_: String| {};
    let connect = |session: &Session| {
        rt.block_on(ssh::connect(
            session,
            Credentials::default(),
            &prompter(answers(true, &[])),
            &quiet,
        ))
        .map(|_| ())
        .map_err(|e| format!("{e:#}"))
    };

    // 1. Sin ruta en los ajustes se usa SSH_AUTH_SOCK, que no tiene la
    //    clave: no entra.
    godremote::agent::set_path("");
    assert!(connect(&session).is_err());

    // 2. Con la ruta (con «~» y un espacio), entra con la clave del gestor.
    //    El gestor de claves de GodRemote también la ve ahí.
    godremote::agent::set_path("~/.gestor/agente ssh.sock");
    assert_eq!(godremote::agent::custom_path(), Some(custom.clone()));
    connect(&session).expect("autenticación con el agente de la ruta");
    let listing = godremote::agent::list_blocking().expect("claves del agente");
    assert_eq!(listing.keys.len(), 1, "{listing:?}");
    assert_eq!(listing.keys[0].fingerprint, fingerprint);

    // 3. El reenvío (ssh -A) también es el de esa ruta: el equipo remoto ve
    //    la clave del gestor, no el agente vacío de SSH_AUTH_SOCK.
    let forwarding = Session {
        agent_forwarding: true,
        ..session.clone()
    };
    let backend = ssh::spawn_shell(
        rt.handle(),
        Endpoint::direct(forwarding, Credentials::default()),
        prompter(answers(true, &[])),
        100,
        30,
    );
    let mut output = String::new();
    ask(
        &backend,
        &mut output,
        "ssh-add -l; echo listado-$?-hecho",
        "listado-0-hecho",
    );
    assert!(output.contains("Reenvío del agente SSH activo"), "{output}");
    assert!(
        output.contains(&fingerprint),
        "{output}\n(esperaba {fingerprint})"
    );
    drop(backend);

    // 4. Una ruta donde no hay nada: se dice cuál.
    godremote::agent::set_path("~/no-hay-nada.sock");
    let error = connect(&session).unwrap_err();
    assert!(error.contains("no-hay-nada.sock"), "{error}");
    godremote::agent::set_path("");
}
