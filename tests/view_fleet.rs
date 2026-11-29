//! «Ejecutar una orden en sus equipos» sobre una vista guardada, contra un
//! `sshd` real: la orden corre en los equipos SSH que cumplen la vista, estén
//! en la carpeta que estén, y en ninguno más.
//!
//! Se omite si falta `sshd` o no se ejecuta como root.
#![cfg(unix)]

mod common;

use std::process::Command;
use std::time::{Duration, Instant};

use common::{answers, find_program, is_root, prompter, start_sshd};
use godremote::fleet::{self, HostJob, HostState};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Node, Protocol, Session, Tree};
use godremote::ssh::{Credentials, Endpoint};
use godremote::views::{View, ssh_hosts};

#[test]
fn a_command_runs_on_the_hosts_of_a_view() {
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: único test de este binario, antes de crear hilos.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };

    let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
    let authorized = dir.path().join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let (_sshd, port, _log) = start_sshd(dir.path(), &authorized, "MaxStartups 50\n");
    let user = String::from_utf8_lossy(&Command::new("id").arg("-un").output().unwrap().stdout)
        .trim()
        .to_string();
    let host = |name: &str, tags: &[&str]| Session {
        name: name.into(),
        host: "127.0.0.1".into(),
        port,
        tags: tags.iter().map(|t| t.to_string()).collect(),
        ..Default::default()
    };

    // Dos carpetas; una da la etiqueta a los suyos y, además, el usuario y
    // la clave con los que se conecta (lo heredado también vale en la vista).
    let mut tree = Tree::default();
    let prod = tree.add_folder(None, "Producción");
    let other = tree.add_folder(None, "Otros");
    for folder in [prod, other] {
        if let Some(Node::Folder(f)) = tree.find_mut(folder) {
            f.defaults.username = user.clone();
            f.defaults.auth = Some(AuthMethod::Key);
            f.defaults.key_path = key.path.display().to_string();
        }
    }
    if let Some(Node::Folder(f)) = tree.find_mut(prod) {
        f.defaults.tags = vec!["lote".into()];
    }
    let inherit = |mut session: Session| {
        session.inherit_auth = true;
        session
    };
    tree.upsert_session(Some(prod), inherit(host("heredada", &[])));
    tree.upsert_session(Some(other), inherit(host("propia", &["LOTE"])));
    tree.upsert_session(Some(other), inherit(host("fuera", &["otra"])));
    let mut desktop = inherit(host("escritorio", &["lote"]));
    desktop.protocol = Protocol::Rdp;
    tree.upsert_session(Some(other), desktop);

    let view = View::new("El lote", "#lote");
    let chosen = ssh_hosts(&tree, None, Some(&view));
    let names: Vec<&str> = chosen.iter().map(|(_, path)| path.as_str()).collect();
    assert_eq!(names, ["Producción / heredada", "Otros / propia"]);

    // Lo que hace la ventana con los elegidos: un trabajo por equipo, con
    // el equipo tal como se conecta.
    let jobs: Vec<HostJob> = chosen
        .iter()
        .map(|(id, _)| {
            let session = tree.resolved_session(*id).unwrap();
            HostJob {
                id: *id,
                name: session.display_name(),
                command: format!("echo hecho-en-{}", session.display_name()),
                endpoint: Endpoint::direct(session, Credentials::default()),
            }
        })
        .collect();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut run = fleet::run(
        rt.handle(),
        jobs,
        prompter(answers(true, &[])),
        4,
        Duration::from_secs(30),
    );
    let deadline = Instant::now() + Duration::from_secs(40);
    loop {
        run.poll();
        if run.is_finished() {
            break;
        }
        let states: Vec<&HostState> = run.hosts.iter().map(|h| &h.state).collect();
        assert!(Instant::now() < deadline, "no terminó: {states:?}");
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(run.hosts.len(), 2);
    for host in &run.hosts {
        assert_eq!(host.state, HostState::Done(Some(0)), "{}", host.name);
        assert_eq!(host.output, format!("hecho-en-{}\n", host.name));
    }
    assert_eq!(run.summary(), (2, 0, 0));
}
