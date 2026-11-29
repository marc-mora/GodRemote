//! Carpetas de inventario de punta a punta, con herramientas de pega en el
//! PATH (`aws`, `az`, `gcloud`, `ansible-inventory`) que devuelven JSON
//! grabado con el formato real, y los inventarios de Ansible de ejemplo
//! comparados con lo que da `ansible-inventory --list` si está instalado.
//!
//! De dónde sale cada ejemplo (`tests/inventario/`):
//!
//! - `aws-describe-instances.json`: el «Example 1» de la referencia de la
//!   AWS CLI (`aws ec2 describe-instances`,
//!   <https://docs.aws.amazon.com/cli/latest/reference/ec2/describe-instances.html>),
//!   recortado, con la IP privada corregida (el ejemplo trae «10-0-0-157») y
//!   con una instancia Windows parada y una terminada añadidas con los
//!   mismos campos.
//! - `azure-vm-list.json`: la forma de `az vm list --show-details -o json`
//!   (los campos de `Microsoft.Compute/virtualMachines` más los que añade
//!   `--show-details`: `powerState`, `publicIps`, `privateIps`, `fqdns` y
//!   `macAddresses`, con las direcciones separadas por comas;
//!   <https://learn.microsoft.com/cli/azure/vm#az-vm-list>).
//! - `gcloud-instances-list.json`: el recurso `Instance` de la API de
//!   Compute Engine, que es lo que escribe `gcloud compute instances list
//!   --format=json`
//!   (<https://cloud.google.com/compute/docs/reference/rest/v1/instances>).
//! - `pve-*.json`: la API de Proxmox VE (`/cluster/resources`,
//!   `/nodes/{nodo}/qemu/{id}/agent/network-get-interfaces` y
//!   `/nodes/{nodo}/lxc/{id}/interfaces`;
//!   <https://pve.proxmox.com/pve-docs/api-viewer/>), en una línea, como la
//!   escribe `pvesh … --output-format json`. Se usan en
//!   `inventory_proxmox.rs`.
//! - `ansible/*`: escritos para estas pruebas.
//!
//! Lo que estas pruebas no hacen: hablar con nubes de verdad.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use godremote::inventory::{
    self, AddressChoice, FailureKind, Harvest, Inventory, SourceKind, StoppedChoice, Tools,
    ansible, session_id,
};
use godremote::model::{Node, Protocol, Tree};
use uuid::Uuid;

/// Carpeta de los ejemplos, se compile la edición que se compile (la
/// reforzada tiene su manifiesto en una subcarpeta).
fn fixtures() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    [
        root.join("tests/inventario"),
        root.join("../tests/inventario"),
    ]
    .into_iter()
    .find(|dir| dir.is_dir())
    .expect("carpeta de ejemplos")
}

fn fixture(name: &str) -> PathBuf {
    fixtures().join(name)
}

fn read_fixture(name: &str) -> String {
    std::fs::read_to_string(fixture(name)).unwrap()
}

/// Herramientas de pega: cada una apunta sus argumentos y devuelve lo que
/// se le haya dejado preparado (o falla con el error preparado).
struct Fake {
    dir: tempfile::TempDir,
}

impl Fake {
    fn new(tools: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for tool in tools {
            let path = dir.path().join(tool);
            std::fs::write(
                &path,
                "#!/bin/sh\n\
                 d=\"$(dirname \"$0\")\"\n\
                 n=\"$(basename \"$0\")\"\n\
                 : > \"$d/$n.args\"\n\
                 for a in \"$@\"; do printf '%s\\n' \"$a\" >> \"$d/$n.args\"; done\n\
                 if [ -f \"$d/$n.err\" ]; then cat \"$d/$n.err\" >&2; exit \"$(cat \"$d/$n.code\")\"; fi\n\
                 cat \"$d/$n.json\"\n",
            )
            .unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self { dir }
    }

    fn reply(&self, tool: &str, json: &str) {
        let _ = std::fs::remove_file(self.dir.path().join(format!("{tool}.err")));
        std::fs::write(self.dir.path().join(format!("{tool}.json")), json).unwrap();
    }

    fn fail(&self, tool: &str, stderr: &str, code: i32) {
        std::fs::write(self.dir.path().join(format!("{tool}.err")), stderr).unwrap();
        std::fs::write(
            self.dir.path().join(format!("{tool}.code")),
            code.to_string(),
        )
        .unwrap();
    }

    fn args(&self, tool: &str) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join(format!("{tool}.args")))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn tools(&self) -> Tools {
        Tools::in_dirs(vec![self.dir.path().to_path_buf()])
    }
}

/// Una carpeta de inventario nueva en el árbol.
fn add_inventory(tree: &mut Tree, parent: Option<Uuid>, name: &str, definition: Inventory) -> Uuid {
    let id = tree.add_folder(parent, name);
    if let Some(Node::Folder(folder)) = tree.find_mut(id) {
        folder.inventory = Some(Box::new(definition));
    }
    id
}

fn definition(tree: &Tree, folder: Uuid) -> Inventory {
    match tree.find(folder) {
        Some(Node::Folder(f)) => (**f.inventory.as_ref().unwrap()).clone(),
        _ => panic!("no es una carpeta"),
    }
}

fn set_definition(tree: &mut Tree, folder: Uuid, change: impl FnOnce(&mut Inventory)) {
    if let Some(Node::Folder(f)) = tree.find_mut(folder) {
        change(f.inventory.as_mut().unwrap());
    }
}

/// Pregunta a la fuente de la carpeta y lo pone en el árbol, como hace la
/// aplicación.
fn refresh(tree: &mut Tree, folder: Uuid, tools: &Tools) -> inventory::Applied {
    let harvest = inventory::harvest_local(&definition(tree, folder), tools).unwrap();
    inventory::apply(tree, folder, &harvest).unwrap()
}

#[test]
fn aws_folder_fills_updates_and_reports_failures() {
    let fake = Fake::new(&["aws"]);
    fake.reply("aws", &read_fixture("aws-describe-instances.json"));
    let mut tree = Tree::default();
    let cloud = tree.add_folder(None, "Nube");
    let folder = add_inventory(
        &mut tree,
        Some(cloud),
        "AWS",
        Inventory {
            kind: SourceKind::Aws,
            profile: "prod".into(),
            region: "us-west-2".into(),
            every_minutes: 15,
            ..Default::default()
        },
    );

    // --- Se rellena ----------------------------------------------------
    let applied = refresh(&mut tree, folder, &fake.tools());
    // Las opciones van como argumentos sueltos.
    assert_eq!(
        fake.args("aws"),
        [
            "ec2",
            "describe-instances",
            "--output",
            "json",
            "--profile",
            "prod",
            "--region",
            "us-west-2"
        ]
    );
    // La terminada no cuenta.
    assert_eq!(applied.hosts, 2);
    assert!(applied.changed);
    let web_id = session_id(folder, "i-1234567890abcdef0");
    let win_id = session_id(folder, "i-0fedcba9876543210");
    let web = tree.session(web_id).unwrap();
    assert_eq!(web.name, "my-instance");
    assert_eq!((web.host.as_str(), web.port), ("34.253.223.13", 22));
    assert_eq!(web.protocol, Protocol::Ssh);
    // Las etiquetas de la nube, sin las del sistema (aws:…) ni el nombre.
    assert_eq!(web.tags, ["env=prod"]);
    assert_eq!(
        web.notes,
        "AWS EC2 · i-1234567890abcdef0 · t3.nano · us-west-2a · running"
    );
    assert_eq!(tree.parent_of(web_id), Some(folder));
    let win = tree.session(win_id).unwrap();
    // Un salto de línea en el nombre no llega al árbol.
    assert_eq!(win.name, "Escritorio de pruebas");
    // Windows, por RDP; sin IP pública, la privada.
    assert_eq!((win.protocol, win.port), (Protocol::Rdp, 3389));
    assert_eq!(win.host, "10.0.1.20");
    assert_eq!(win.tags, ["equipo=soporte-técnico"]);
    assert!(applied.stopped.contains(&win_id) && !applied.stopped.contains(&web_id));
    // Los generados son de la carpeta; ella, no.
    assert!(inventory::origin(&tree, web_id).unwrap().generated);
    assert!(!inventory::origin(&tree, folder).unwrap().generated);
    assert!(inventory::origin(&tree, cloud).is_none());
    // Heredan de la carpeta lo que esta defina.
    if let Some(Node::Folder(f)) = tree.find_mut(folder) {
        f.defaults.username = "ec2-user".into();
    }
    assert_eq!(tree.resolved_session(web_id).unwrap().username, "ec2-user");

    // --- Privadas, y las paradas fuera -----------------------------------
    set_definition(&mut tree, folder, |d| {
        d.address = AddressChoice::Private;
        d.stopped = StoppedChoice::Hidden;
    });
    let applied = refresh(&mut tree, folder, &fake.tools());
    assert_eq!(tree.session(web_id).unwrap().host, "10.0.0.157");
    assert!(tree.session(win_id).is_none());
    assert_eq!(applied.removed.len(), 1);
    set_definition(&mut tree, folder, |d| d.stopped = StoppedChoice::Dimmed);
    refresh(&mut tree, folder, &fake.tools());
    assert!(tree.session(win_id).is_some());

    // --- Identidad estable y equipo que desaparece -----------------------
    if let Some(Node::Session(s)) = tree.find_mut(web_id) {
        s.favorite = true;
    }
    let mut changed: serde_json::Value =
        serde_json::from_str(&read_fixture("aws-describe-instances.json")).unwrap();
    changed["Reservations"][0]["Instances"][0]["PrivateIpAddress"] = "10.0.0.200".into();
    changed["Reservations"].as_array_mut().unwrap().remove(1);
    fake.reply("aws", &changed.to_string());
    let applied = refresh(&mut tree, folder, &fake.tools());
    assert_eq!(
        applied.removed,
        [(win_id, "Escritorio de pruebas".to_string())]
    );
    assert!(applied.added.is_empty());
    let web = tree.session(web_id).unwrap();
    assert_eq!(web.host, "10.0.0.200");
    assert!(web.favorite, "el favorito es del usuario y se conserva");
    // Sin cambios, nada que guardar.
    assert!(!refresh(&mut tree, folder, &fake.tools()).changed);

    // --- Sesión caducada ---------------------------------------------------
    fake.fail(
        "aws",
        "\nAn error occurred (ExpiredToken) when calling the DescribeInstances operation: The \
         security token included in the request is expired\n",
        254,
    );
    let failure = inventory::harvest_local(&definition(&tree, folder), &fake.tools()).unwrap_err();
    assert_eq!(failure.kind, FailureKind::Login);
    assert_eq!(failure.code, Some(254));
    assert_eq!(
        failure.command,
        "aws ec2 describe-instances --output json --profile prod --region us-west-2"
    );
    assert!(
        failure.detail.contains("ExpiredToken"),
        "{}",
        failure.detail
    );
    assert!(failure.hint().unwrap().contains("aws sso login"));
    let full = failure.full();
    assert!(
        full.contains("ha caducado") && full.contains("Orden: aws ec2"),
        "{full}"
    );

    // --- Otro error, salida que no es JSON y herramienta que no está ------
    fake.fail(
        "aws",
        "aws: error: argument --region: Invalid choice\n",
        252,
    );
    let failure = inventory::harvest_local(&definition(&tree, folder), &fake.tools()).unwrap_err();
    assert_eq!(failure.kind, FailureKind::Failed);
    fake.reply("aws", "<html>no es JSON</html>");
    let failure = inventory::harvest_local(&definition(&tree, folder), &fake.tools()).unwrap_err();
    assert_eq!(failure.kind, FailureKind::BadOutput);
    let failure =
        inventory::harvest_local(&definition(&tree, folder), &Tools::in_dirs(vec![])).unwrap_err();
    assert_eq!(failure.kind, FailureKind::Missing);
    assert!(failure.summary().contains("«aws» no está instalado"));
    // Lo que había sigue ahí: un fallo no vacía la carpeta.
    assert!(tree.session(web_id).is_some());

    // Una opción que parece otra opción no llega a lanzarse.
    set_definition(&mut tree, folder, |d| {
        d.profile = "--endpoint-url=http://x".into()
    });
    let failure = inventory::harvest_local(&definition(&tree, folder), &fake.tools()).unwrap_err();
    assert_eq!(failure.kind, FailureKind::Source);
}

#[test]
fn what_clouds_return_is_bounded() {
    let fake = Fake::new(&["aws"]);
    let mut instances = vec![];
    for i in 0..(inventory::MAX_HOSTS + 300) {
        instances.push(serde_json::json!({
            "InstanceId": format!("i-{i:08}"),
            "State": {"Name": "running"},
            "PrivateIpAddress": format!("10.{}.{}.{}", i / 65536, (i / 256) % 256, i % 256),
            "Tags": [{"Key": "Name", "Value": "x".repeat(500)}]
        }));
    }
    instances.push(serde_json::json!({
        "InstanceId": "i-malo",
        "State": {"Name": "running"},
        "PublicIpAddress": "-oProxyCommand=touch /tmp/x",
        "Tags": [{"Key": "Name", "Value": "a\u{1b}[31mrojo"}]
    }));
    fake.reply(
        "aws",
        &serde_json::json!({"Reservations": [{"Instances": instances}]}).to_string(),
    );
    let mut tree = Tree::default();
    let folder = add_inventory(
        &mut tree,
        None,
        "Muchas",
        Inventory {
            kind: SourceKind::Aws,
            ..Default::default()
        },
    );
    let applied = refresh(&mut tree, folder, &fake.tools());
    assert_eq!(applied.hosts, inventory::MAX_HOSTS);
    let Some(Node::Folder(f)) = tree.find(folder) else {
        panic!()
    };
    let Node::Session(first) = &f.children[0] else {
        panic!()
    };
    assert_eq!(first.name.chars().count(), 120);
    assert!(tree.session(session_id(folder, "i-malo")).is_none());
}

#[test]
fn azure_and_google_cloud() {
    let fake = Fake::new(&["az", "gcloud"]);
    fake.reply("az", &read_fixture("azure-vm-list.json"));
    fake.reply("gcloud", &read_fixture("gcloud-instances-list.json"));
    let mut tree = Tree::default();
    let azure = add_inventory(
        &mut tree,
        None,
        "Azure",
        Inventory {
            kind: SourceKind::Azure,
            subscription: "Mi suscripción".into(),
            resource_group: "RG-WEB".into(),
            ..Default::default()
        },
    );
    let applied = refresh(&mut tree, azure, &fake.tools());
    assert_eq!(
        fake.args("az"),
        [
            "vm",
            "list",
            "-d",
            "-o",
            "json",
            "--subscription",
            "Mi suscripción",
            "--resource-group",
            "RG-WEB"
        ]
    );
    assert_eq!(applied.hosts, 2);
    let web = tree
        .session(session_id(azure, "11111111-2222-3333-4444-555555555555"))
        .unwrap();
    assert_eq!(
        (web.name.as_str(), web.host.as_str()),
        ("web-azure", "20.50.1.2")
    );
    assert_eq!(web.tags, ["app=tienda", "entorno=producción"]);
    let win_id = session_id(azure, "66666666-7777-8888-9999-000000000000");
    let win = tree.session(win_id).unwrap();
    assert_eq!(
        (win.protocol, win.host.as_str()),
        (Protocol::Rdp, "10.2.0.5")
    );
    assert!(applied.stopped.contains(&win_id));
    assert!(win.notes.contains("VM deallocated"));

    let gcp = add_inventory(
        &mut tree,
        None,
        "Google",
        Inventory {
            kind: SourceKind::Gcloud,
            project: "mi-proyecto-123".into(),
            address: AddressChoice::Private,
            ..Default::default()
        },
    );
    let applied = refresh(&mut tree, gcp, &fake.tools());
    assert_eq!(
        fake.args("gcloud"),
        [
            "compute",
            "instances",
            "list",
            "--format=json",
            "--project",
            "mi-proyecto-123"
        ]
    );
    let web = tree
        .session(session_id(gcp, "4917391275329473822"))
        .unwrap();
    assert_eq!(web.host, "10.132.0.2");
    assert_eq!(
        web.tags,
        ["entorno=pre", "equipo=web", "http-server", "https-server"]
    );
    assert_eq!(
        web.notes,
        "Google Cloud · europe-west1-b · e2-medium · RUNNING"
    );
    let win_id = session_id(gcp, "1234567890123456789");
    assert_eq!(tree.session(win_id).unwrap().protocol, Protocol::Rdp);
    assert!(applied.stopped.contains(&win_id));
    // Los mismos identificadores de instancia en dos carpetas no chocan.
    assert_ne!(session_id(azure, "x"), session_id(gcp, "x"));

    fake.fail(
        "gcloud",
        "ERROR: (gcloud.compute.instances.list) You do not currently have an active account \
         selected.\nPlease run:\n\n  $ gcloud auth login\n",
        1,
    );
    let failure = inventory::harvest_local(&definition(&tree, gcp), &fake.tools()).unwrap_err();
    assert_eq!(failure.kind, FailureKind::Login);
    assert!(failure.hint().unwrap().contains("gcloud auth login"));
    fake.fail("az", "ERROR: Please run 'az login' to setup account.\n", 1);
    let failure = inventory::harvest_local(&definition(&tree, azure), &fake.tools()).unwrap_err();
    assert_eq!(failure.kind, FailureKind::Login);
}

// ----------------------------------------------------------------------
// Ansible
// ----------------------------------------------------------------------

/// Lo que da `ansible-inventory --list`: variables de cada equipo y todos
/// sus grupos (también los de arriba), sin `all` ni `ungrouped`.
fn closure_from_list(list: &serde_json::Value) -> Vec<(String, serde_json::Value, Vec<String>)> {
    let groups = list.as_object().unwrap();
    let mut parents: std::collections::HashMap<String, Vec<String>> = Default::default();
    for (name, group) in groups {
        for child in group["children"].as_array().into_iter().flatten() {
            parents
                .entry(child.as_str().unwrap().to_string())
                .or_default()
                .push(name.clone());
        }
    }
    let mut out = vec![];
    // (Los equipos sin variables no salen en «hostvars».)
    let hostvars = list["_meta"]["hostvars"].as_object().unwrap();
    let mut hosts: std::collections::BTreeSet<String> = hostvars.keys().cloned().collect();
    for group in groups.values() {
        for host in group["hosts"].as_array().into_iter().flatten() {
            hosts.insert(host.as_str().unwrap().to_string());
        }
    }
    let empty = serde_json::json!({});
    for host in &hosts {
        let vars = hostvars.get(host).unwrap_or(&empty);
        let mut member = std::collections::BTreeSet::new();
        let mut stack: Vec<String> = groups
            .iter()
            .filter(|(_, g)| {
                g["hosts"]
                    .as_array()
                    .is_some_and(|h| h.iter().any(|x| x == host.as_str()))
            })
            .map(|(name, _)| name.clone())
            .collect();
        while let Some(group) = stack.pop() {
            if member.insert(group.clone()) {
                stack.extend(parents.get(&group).cloned().unwrap_or_default());
            }
        }
        member.remove("all");
        member.remove("ungrouped");
        out.push((host.clone(), vars.clone(), member.into_iter().collect()));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[test]
fn ansible_files_resolve_like_ansible_inventory() {
    let samples = ["rangos.ini", "variado.ini", "anidado.yml", "claves.yaml"];
    let real = Tools::system().find("ansible-inventory");
    if real.is_none() {
        eprintln!("OMITIDA la comparación: no está ansible-inventory");
    }
    for sample in samples {
        let path = fixture(&format!("ansible/{sample}"));
        let text = std::fs::read_to_string(&path).unwrap();
        let ansible::Format::Parsed(parsed) = ansible::parse_text(&text).unwrap() else {
            panic!("{sample} no es un inventario")
        };
        let hosts = ansible::resolve(&parsed).unwrap();
        assert!(!hosts.is_empty(), "{sample}");
        let Some(program) = &real else {
            continue;
        };
        let output = std::process::Command::new(program)
            .args(["-i".as_ref(), path.as_os_str(), "--list".as_ref()])
            .env("ANSIBLE_NOCOLOR", "1")
            .env("ANSIBLE_LOCAL_TEMP", std::env::temp_dir())
            .output()
            .unwrap();
        assert!(output.status.success(), "{sample}: {output:?}");
        let list: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let theirs = closure_from_list(&list);
        let mut ours: Vec<(String, serde_json::Value, Vec<String>)> = hosts
            .iter()
            .map(|h| {
                let mut groups = h.groups.clone();
                groups.sort();
                (
                    h.name.clone(),
                    serde_json::Value::Object(h.vars.clone()),
                    groups,
                )
            })
            .collect();
        ours.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(ours, theirs, "{sample}: distinto de ansible-inventory");
    }
}

#[test]
fn ansible_folders_with_groups_and_dynamic_sources() {
    let mut tree = Tree::default();
    let folder = add_inventory(
        &mut tree,
        None,
        "Ansible",
        Inventory {
            kind: SourceKind::Ansible,
            path: fixture("ansible/variado.ini").display().to_string(),
            ..Default::default()
        },
    );
    // Un fichero se lee sin ninguna herramienta.
    let applied = refresh(&mut tree, folder, &Tools::in_dirs(vec![]));
    assert_eq!(applied.hosts, 11);
    // Grupos → subcarpetas generadas; cada equipo, en su grupo más hondo.
    let app1 = session_id(folder, "app1.example.com");
    let cache = inventory::group_id(folder, "cache");
    assert_eq!(tree.parent_of(app1), Some(cache));
    assert_eq!(
        tree.parent_of(cache),
        Some(inventory::group_id(folder, "datos"))
    );
    assert!(inventory::origin(&tree, cache).unwrap().generated);
    let s = tree.session(app1).unwrap();
    assert_eq!((s.username.as_str(), s.port), ("redis", 6379));
    assert_eq!(s.tags, ["app", "cache", "datos", "todo"]);
    let bastion = session_id(folder, "bastion.example.com");
    let b = tree.session(bastion).unwrap();
    assert_eq!((b.host.as_str(), b.port), ("bastion.example.com", 2201));
    assert_eq!(tree.parent_of(bastion), Some(folder));
    // «-J bastion.example.com», y está en el inventario: es su salto.
    let redis = tree.session(session_id(folder, "redis")).unwrap();
    assert_eq!(redis.jumps, [bastion]);
    assert!(!redis.inherit_jumps);
    let nas = tree.session(session_id(folder, "nas01")).unwrap();
    assert_eq!(nas.key_path, "/srv/claves/nas");
    assert_eq!(nas.auth, godremote::model::AuthMethod::Key);

    // Lo que no se entiende no se obedece: ni ProxyCommand ni nada más.
    let mut other = Tree::default();
    let claves = add_inventory(
        &mut other,
        None,
        "Claves",
        Inventory {
            kind: SourceKind::Ansible,
            path: fixture("ansible/claves.yaml").display().to_string(),
            ..Default::default()
        },
    );
    let harvest =
        inventory::harvest_local(&definition(&other, claves), &Tools::in_dirs(vec![])).unwrap();
    assert_eq!(harvest.unresolved_jumps, 2);
    assert!(harvest.hosts.iter().all(|f| f.jump.is_none()));

    // Un directorio va a ansible-inventory (aquí, uno de pega).
    let fake = Fake::new(&["ansible-inventory"]);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("hosts"), "web1\n").unwrap();
    fake.reply(
        "ansible-inventory",
        r#"{"_meta": {"hostvars": {"web1": {"ansible_host": "192.0.2.1", "ansible_user": "de_group_vars"}}},
            "all": {"children": ["ungrouped", "web"]}, "web": {"hosts": ["web1"]}}"#,
    );
    set_definition(&mut tree, folder, |d| {
        d.path = dir.path().display().to_string();
    });
    let applied = refresh(&mut tree, folder, &fake.tools());
    assert_eq!(
        fake.args("ansible-inventory"),
        ["-i", &dir.path().display().to_string(), "--list"]
    );
    assert_eq!(applied.hosts, 1);
    assert_eq!(applied.removed.len(), 11);
    let web1 = tree.session(session_id(folder, "web1")).unwrap();
    assert_eq!(web1.username, "de_group_vars");
    assert_eq!(
        tree.parent_of(web1.id),
        Some(inventory::group_id(folder, "web"))
    );
    // Sin ansible-inventory, se dice qué falta.
    let failure =
        inventory::harvest_local(&definition(&tree, folder), &Tools::in_dirs(vec![])).unwrap_err();
    assert_eq!(failure.kind, FailureKind::Missing);
    assert!(failure.hint().unwrap().contains("ansible-inventory"));
    // Un fichero que no está.
    set_definition(&mut tree, folder, |d| {
        d.path = "/no/existe/hosts.ini".into()
    });
    let failure =
        inventory::harvest_local(&definition(&tree, folder), &Tools::in_dirs(vec![])).unwrap_err();
    assert_eq!(failure.kind, FailureKind::Source);
    assert!(failure.detail.contains("no existe"), "{}", failure.detail);

    // Con el ansible-inventory de verdad, también lee group_vars.
    if Tools::system().find("ansible-inventory").is_some() {
        std::fs::write(
            dir.path().join("hosts"),
            "[web]\nweb1 ansible_host=192.0.2.1\n",
        )
        .unwrap();
        std::fs::create_dir(dir.path().join("group_vars")).unwrap();
        std::fs::write(
            dir.path().join("group_vars/web.yml"),
            "ansible_user: desde_group_vars\n",
        )
        .unwrap();
        set_definition(&mut tree, folder, |d| {
            d.path = dir.path().display().to_string();
        });
        refresh(&mut tree, folder, &Tools::system());
        let web1 = tree.session(session_id(folder, "web1")).unwrap();
        assert_eq!(web1.username, "desde_group_vars");
        assert_eq!(web1.host, "192.0.2.1");
    } else {
        eprintln!("OMITIDO: no está ansible-inventory");
    }
}

// ----------------------------------------------------------------------
// Sincronización y carpetas compartidas
// ----------------------------------------------------------------------

fn sample_harvest() -> Harvest {
    let mut harvest = Harvest::default();
    for (key, host) in [("i-1", "10.0.0.1"), ("i-2", "10.0.0.2")] {
        harvest.hosts.push(inventory::Found {
            key: key.into(),
            name: key.into(),
            host: host.into(),
            ..Default::default()
        });
    }
    harvest
}

#[test]
fn sync_carries_the_definition_not_the_contents() {
    use godremote::sync::{self, Keyring, SyncConfig, SyncState};
    let folder_dir = tempfile::tempdir().unwrap();
    let device = |name: &str| {
        (
            tempfile::tempdir().unwrap(),
            SyncConfig {
                enabled: true,
                folder: folder_dir.path().display().to_string(),
                name: name.to_string(),
                ..Default::default()
            },
        )
    };
    let (a, config_a) = device("sobremesa");
    let (b, config_b) = device("portátil");
    let sessions = |dir: &Path| dir.join("sessions.json");
    let sync = |dir: &Path, config: &SyncConfig| {
        let mut state = SyncState::load(dir);
        sync::sync_once(
            dir,
            config,
            &mut state,
            &mut Keyring::new("clave de prueba"),
        )
        .unwrap()
    };

    // En A: una carpeta de inventario ya rellena, y un equipo normal.
    let mut tree = Tree::default();
    let folder = add_inventory(
        &mut tree,
        None,
        "AWS",
        Inventory {
            kind: SourceKind::Aws,
            region: "eu-west-1".into(),
            ..Default::default()
        },
    );
    inventory::apply(&mut tree, folder, &sample_harvest()).unwrap();
    tree.upsert_session(
        None,
        godremote::model::Session {
            name: "normal".into(),
            host: "normal.example.com".into(),
            ..Default::default()
        },
    );
    tree.save(&sessions(a.path())).unwrap();
    sync(a.path(), &config_a);
    sync(b.path(), &config_b);

    // B tiene la carpeta y su definición, pero no lo que la fuente dio en A.
    let in_b = Tree::load(&sessions(b.path())).unwrap();
    assert_eq!(definition(&in_b, folder).region, "eu-west-1");
    let Some(Node::Folder(f)) = in_b.find(folder) else {
        panic!("la carpeta no ha llegado")
    };
    assert!(f.children.is_empty());
    assert!(in_b.session_paths().iter().any(|(_, p)| p == "normal"));

    // B la rellena por su cuenta (con los mismos identificadores) y lo
    // suyo no viaja ni choca con lo de A.
    let mut in_b = in_b;
    let mut harvest = sample_harvest();
    harvest.hosts.pop();
    inventory::apply(&mut in_b, folder, &harvest).unwrap();
    in_b.save(&sessions(b.path())).unwrap();
    let outcome = sync(b.path(), &config_b);
    assert!(outcome.conflicts.is_empty());
    sync(a.path(), &config_a);
    let in_a = Tree::load(&sessions(a.path())).unwrap();
    assert!(in_a.session(session_id(folder, "i-2")).is_some());

    // Un cambio de la definición o del nombre en A llega a B, que conserva
    // lo suyo.
    let mut in_a = in_a;
    if let Some(Node::Folder(f)) = in_a.find_mut(folder) {
        f.name = "AWS Irlanda".into();
        f.inventory.as_mut().unwrap().every_minutes = 30;
    }
    in_a.save(&sessions(a.path())).unwrap();
    sync(a.path(), &config_a);
    sync(b.path(), &config_b);
    let in_b = Tree::load(&sessions(b.path())).unwrap();
    assert_eq!(definition(&in_b, folder).every_minutes, 30);
    assert_eq!(in_b.find(folder).unwrap().name(), "AWS Irlanda");
    assert!(in_b.session(session_id(folder, "i-1")).is_some());
    assert!(in_b.session(session_id(folder, "i-2")).is_none());

    // Y borrarla en A la borra en B.
    let mut in_a = Tree::load(&sessions(a.path())).unwrap();
    in_a.remove(folder);
    in_a.save(&sessions(a.path())).unwrap();
    sync(a.path(), &config_a);
    sync(b.path(), &config_b);
    let in_b = Tree::load(&sessions(b.path())).unwrap();
    assert!(in_b.find(folder).is_none());
    assert!(in_b.session(session_id(folder, "i-1")).is_none());
}

#[test]
fn inventory_folders_are_not_published() {
    use godremote::share::{self, ShareError};
    let mut tree = Tree::default();
    let clients = tree.add_folder(None, "Clientes");
    tree.upsert_session(
        Some(clients),
        godremote::model::Session {
            name: "web".into(),
            host: "web.example.com".into(),
            username: "ana".into(),
            ..Default::default()
        },
    );
    let folder = add_inventory(
        &mut tree,
        Some(clients),
        "AWS",
        Inventory {
            kind: SourceKind::Aws,
            ..Default::default()
        },
    );
    inventory::apply(&mut tree, folder, &sample_harvest()).unwrap();
    // La carpeta de inventario no se publica, y se dice por qué.
    let e = share::export(&tree, folder).unwrap().unwrap_err();
    assert!(matches!(e, ShareError::NotPublishable(_)), "{e}");
    assert!(
        e.to_string().contains("es una carpeta de inventario"),
        "{e}"
    );
    // La de arriba sí, pero sin ella.
    let export = share::export(&tree, clients).unwrap().unwrap();
    assert_eq!(export.report.inventories, 1);
    assert_eq!(export.report.sessions, 1);
    assert!(export.folder.children.iter().all(|n| n.id() != folder));
    // Y una que llegue de fuera con una definición no la conserva.
    let mut hostile = export.folder.clone();
    hostile.inventory = Some(Box::new(Inventory {
        kind: SourceKind::Ansible,
        path: "/tmp/inventario-dinamico.sh".into(),
        use_ansible: true,
        ..Default::default()
    }));
    let report = share::clean(&mut hostile).unwrap();
    assert!(hostile.inventory.is_none());
    assert_eq!(report.inventories, 1);
}
