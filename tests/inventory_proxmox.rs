//! Carpeta de inventario de Proxmox contra un `sshd` real que hace de nodo:
//! un `pvesh` de pega (en el PATH de las sesiones del servidor) contesta
//! con JSON grabado con el formato de la API de Proxmox VE (véase de dónde
//! sale cada ejemplo en `inventory.rs`).
//!
//! Se omite si falta `sshd` o no se ejecuta como root.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use common::{answers, find_program, is_root, prompter, start_sshd};
use godremote::inventory::{self, FailureKind, Inventory, SourceKind, proxmox, session_id};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Node, Session, Tree};
use godremote::ssh::{Credentials, Endpoint};

#[test]
fn proxmox_folder_through_a_node() {
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: único test de este binario, antes de crear hilos.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };

    // El pvesh de pega: lo que contestaría un nodo de verdad.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let fixtures = [
        root.join("tests/inventario"),
        root.join("../tests/inventario"),
    ]
    .into_iter()
    .find(|dir| dir.is_dir())
    .expect("carpeta de ejemplos");
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let log = dir.path().join("pvesh.log");
    let script = format!(
        "#!/bin/sh\n\
         echo \"$*\" >> {log}\n\
         case \"$2\" in\n\
           /cluster/resources) cat {f}/pve-cluster-resources.json ;;\n\
           /nodes/pve1/qemu/100/agent/network-get-interfaces) cat {f}/pve-qemu-100-agent.json ;;\n\
           /nodes/pve2/lxc/101/interfaces) cat {f}/pve-lxc-101-interfaces.json ;;\n\
           *) echo 'QEMU guest agent is not running' >&2; exit 2 ;;\n\
         esac\n",
        log = log.display(),
        f = fixtures.display()
    );
    std::fs::write(bin.join("pvesh"), script).unwrap();
    std::fs::set_permissions(bin.join("pvesh"), std::fs::Permissions::from_mode(0o755)).unwrap();

    let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
    let authorized = dir.path().join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let (_sshd, port, _log) = start_sshd(
        dir.path(),
        &authorized,
        &format!("SetEnv PATH={}:/usr/bin:/bin\n", bin.display()),
    );
    let user = String::from_utf8_lossy(&Command::new("id").arg("-un").output().unwrap().stdout)
        .trim()
        .to_string();
    let node = Session {
        name: "pve1".into(),
        host: "127.0.0.1".into(),
        port,
        username: user,
        auth: AuthMethod::Key,
        key_path: key.path.display().to_string(),
        ..Default::default()
    };
    let mut tree = Tree::default();
    tree.upsert_session(None, node.clone());
    let folder = tree.add_folder(None, "Proxmox");
    let definition = Inventory {
        kind: SourceKind::Proxmox,
        node: Some(node.id),
        ..Default::default()
    };
    if let Some(Node::Folder(f)) = tree.find_mut(folder) {
        f.inventory = Some(Box::new(definition.clone()));
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let ask = |definition: Inventory, accept: bool| {
        let endpoint = Endpoint::direct(node.clone(), Credentials::default());
        rt.block_on(proxmox::harvest(
            endpoint,
            prompter(answers(accept, &[])),
            definition,
        ))
    };

    // --- Con el agente invitado ------------------------------------------
    let (result, _) = ask(definition.clone(), true);
    let harvest = result.unwrap();
    let applied = inventory::apply(&mut tree, folder, &harvest).unwrap();
    // La plantilla no es una máquina.
    assert_eq!(applied.hosts, 4);
    let host = |key: &str| tree.session(session_id(folder, key)).unwrap().clone();
    // Dirección del agente (la de la interfaz principal, no la de Docker).
    assert_eq!(host("qemu/100").host, "192.168.10.50");
    assert_eq!(host("qemu/100").tags, ["prod", "web"]);
    assert_eq!(
        host("qemu/100").notes,
        "Proxmox VE · qemu 100 · pve1 · running"
    );
    assert_eq!(host("lxc/101").host, "192.168.10.53");
    assert_eq!(host("lxc/101").tags, ["pool=infra"]);
    // Apagada, o sin agente: el nombre hace de dirección.
    assert_eq!(host("qemu/102").host, "db01");
    assert!(applied.stopped.contains(&session_id(folder, "qemu/102")));
    assert_eq!(host("qemu/103").host, "sin-agente");
    // Solo se ha preguntado a las encendidas.
    let asked = std::fs::read_to_string(&log).unwrap();
    assert!(asked.contains("get /cluster/resources --type vm --output-format json"));
    assert!(asked.contains("/nodes/pve2/qemu/103/agent/network-get-interfaces"));
    assert!(!asked.contains("/qemu/102/"), "{asked}");
    assert!(!asked.contains("/qemu/9000/"), "{asked}");

    // --- Sin el agente: solo la primera orden ------------------------------
    std::fs::write(&log, "").unwrap();
    let (result, _) = ask(
        Inventory {
            guest_agent: false,
            ..definition.clone()
        },
        true,
    );
    let harvest = result.unwrap();
    assert!(harvest.hosts.iter().all(|f| f.host == f.name));
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);

    // --- Un nodo que no responde, o que no es de Proxmox -------------------
    let mut closed = node.clone();
    closed.port = common::free_port();
    let endpoint = Endpoint::direct(closed, Credentials::default());
    let (result, _) = rt.block_on(proxmox::harvest(
        endpoint,
        prompter(answers(true, &[])),
        definition.clone(),
    ));
    assert_eq!(result.unwrap_err().kind, FailureKind::Connection);
    std::fs::remove_file(bin.join("pvesh")).unwrap();
    let (result, _) = ask(definition, true);
    let failure = result.unwrap_err();
    assert_eq!(failure.kind, FailureKind::Missing, "{failure:?}");
    assert_eq!(failure.command, proxmox::RESOURCES);
}
