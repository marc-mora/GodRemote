use std::cell::Cell;

use super::*;
use crate::credentials;
use crate::model::{AuthMethod, Folder, FolderDefaults, Protocol, Session};

fn vault(dir: &tempfile::TempDir) -> Vault {
    Vault::create(&dir.path().join("vault.json"), "maestra").unwrap()
}

fn host(name: &str, user: &str, address: &str) -> Session {
    Session {
        name: name.into(),
        username: user.into(),
        host: address.into(),
        ..Default::default()
    }
}

fn nobody(_: Uuid) -> bool {
    false
}

/// Guarda el árbol «en disco» (en una copia) y cuenta las veces.
fn saver<'a>(
    saved: &'a Cell<usize>,
    copy: &'a std::cell::RefCell<Tree>,
) -> impl Fn(&Tree) -> Result<()> + 'a {
    move |tree: &Tree| {
        saved.set(saved.get() + 1);
        *copy.borrow_mut() = tree.clone();
        Ok(())
    }
}

fn define_auth(tree: &mut Tree, folder: Uuid, defaults: FolderDefaults) {
    if let Some(Node::Folder(Folder { defaults: d, .. })) = tree.find_mut(folder) {
        *d = defaults;
    }
}

#[test]
fn own_keys_are_recognised_exactly() {
    let id = Uuid::new_v4();
    assert_eq!(parse_own_key(&format!("{id}/password")), Some((id, false)));
    assert_eq!(parse_own_key(&format!("{id}/passphrase")), Some((id, true)));
    for other in [
        format!("{id}/totp"),
        format!("{id}/terminal"),
        format!("{}/password", id.to_string().to_uppercase()),
        format!("{}/password", id.simple()),
        format!("urn:uuid:{id}/password"),
        format!("carpeta-compartida-{id}/password"),
        format!("carpeta-publicada-{id}/password"),
        format!("credencial/{id}/secreto"),
        "proxy/password".into(),
        "sincronización/password".into(),
        "keepass/~/claves.kdbx".into(),
    ] {
        assert_eq!(parse_own_key(&other), None, "{other}");
    }
}

#[test]
fn candidates_are_the_passwords_hosts_and_folders_use() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let mut tree = Tree::default();

    // Lo que entra: la contraseña de un equipo, la passphrase de otro y la
    // de una carpeta que da la autenticación a sus equipos.
    let web = host("web-01", "root", "10.0.0.1");
    let db = Session {
        auth: AuthMethod::Key,
        key_path: "~/.ssh/id".into(),
        ..host("", "postgres", "db.example.org")
    };
    let prod = tree.add_folder(None, "Producción");
    define_auth(
        &mut tree,
        prod,
        FolderDefaults {
            username: "admin".into(),
            auth: Some(AuthMethod::Password),
            ..Default::default()
        },
    );
    let heir = Session {
        inherit_auth: true,
        ..host("app-01", "", "10.0.0.2")
    };
    // Lo que no: el equipo de la ficha, el que usa una credencial (sale
    // como tal), los que sacan la contraseña de KeePass o Bitwarden, el que
    // la hereda de su carpeta y uno que ya no existe.
    let editing = host("nuevo", "root", "10.0.0.9");
    let credential = credentials::create(&mut v, "root producción", "root", "c").unwrap();
    let with_credential = Session {
        credential: Some(credential),
        ..host("con-credencial", "root", "10.0.0.3")
    };
    let with_keepass = Session {
        keepass: Some(Default::default()),
        ..host("con-keepass", "root", "10.0.0.4")
    };
    let with_bitwarden = Session {
        bitwarden: Some(Default::default()),
        ..host("con-bitwarden", "root", "10.0.0.5")
    };
    // Ni lo que sobra de equipos que no usan contraseña: con el agente, en
    // Telnet.
    let agent = Session {
        auth: AuthMethod::Agent,
        ..host("con-agente", "root", "10.0.0.6")
    };
    let telnet = Session {
        protocol: Protocol::Telnet,
        port: 23,
        ..host("telnet", "", "10.0.0.7")
    };
    tree.insert(None, Node::Session(web.clone()));
    tree.insert(None, Node::Session(db.clone()));
    tree.insert(Some(prod), Node::Session(heir.clone()));
    for s in [
        &editing,
        &with_credential,
        &with_keepass,
        &with_bitwarden,
        &agent,
        &telnet,
    ] {
        tree.insert(None, Node::Session(s.clone()));
    }
    // Una carpeta sin autenticación propia (o con la del agente) no tiene
    // contraseña que dar.
    let loose = tree.add_folder(None, "Suelta");
    let agent_folder = tree.add_folder(None, "Con agente");
    define_auth(
        &mut tree,
        agent_folder,
        FolderDefaults {
            auth: Some(AuthMethod::Agent),
            ..Default::default()
        },
    );
    let mut set = BTreeMap::new();
    for (key, value) in [
        (web.own_password_key(), "w"),
        (web.totp_key(), "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP"),
        (db.own_passphrase_key(), "d"),
        (format!("{prod}/password"), "p"),
        (heir.own_password_key(), "sobra"),
        (editing.own_password_key(), "e"),
        (with_credential.own_password_key(), "sobra"),
        (with_keepass.own_password_key(), "sobra"),
        (with_bitwarden.own_password_key(), "sobra"),
        (format!("{loose}/password"), "sobra"),
        (format!("{agent_folder}/password"), "sobra"),
        (agent.own_password_key(), "sobra"),
        (telnet.own_password_key(), "sobra"),
        (format!("{}/password", Uuid::new_v4()), "huérfana"),
        ("proxy/password".into(), "x"),
        ("sincronización/password".into(), "x"),
        (crate::keepass::vault_key("~/claves.kdbx"), "x"),
        (crate::share::password_key(Uuid::new_v4(), false), "x"),
        (crate::share::password_key(Uuid::new_v4(), true), "x"),
    ] {
        set.insert(key, value.to_string());
    }
    v.apply(&set, &[]).unwrap();

    let found = candidates(&tree, &v, Some(editing.id), nobody);
    let summary: Vec<_> = found
        .iter()
        .map(|c| {
            (
                c.name.as_str(),
                c.target.as_str(),
                c.username.as_str(),
                c.folder,
                c.passphrase,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                "postgres@db.example.org",
                "postgres@db.example.org",
                "postgres",
                false,
                true
            ),
            ("Producción", "", "admin", true, false),
            ("web-01", "root@10.0.0.1", "root", false, false),
        ]
    );
    let folder = &found[1];
    assert_eq!(folder.key, format!("{prod}/password"));
    assert_eq!(folder.heirs, ["app-01"]);
    assert_eq!(folder.proposed, "Producción");
    assert!(!folder.read_only);
    // Se busca por nombre, por usuario@host, por ruta y por los equipos que
    // heredan de la carpeta.
    let matches = |c: &Candidate, text: &str| c.matches(&Query::parse(text));
    assert!(matches(folder, "APP-01") && matches(folder, "prod") && matches(folder, " "));
    assert!(matches(&found[2], "10.0.0.1") && !matches(&found[2], "app"));
    // Sin excluir la ficha, también sale la suya.
    assert_eq!(candidates(&tree, &v, None, nobody).len(), 4);
}

#[test]
fn repeated_names_show_their_path_and_proposals_are_free() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let mut tree = Tree::default();
    let a = tree.add_folder(None, "Cliente A");
    let b = tree.add_folder(None, "Cliente B");
    let web_a = host("web", "root", "a.example.org");
    let web_b = host("WEB", "root", "b.example.org");
    let other = host("db", "root", "db.example.org");
    tree.insert(Some(a), Node::Session(web_a.clone()));
    tree.insert(Some(b), Node::Session(web_b.clone()));
    tree.insert(None, Node::Session(other.clone()));
    for s in [&web_a, &web_b, &other] {
        v.set(&s.own_password_key(), "x").unwrap();
    }
    // Ya hay una credencial «web»: se propone otro nombre.
    credentials::create(&mut v, "Web", "", "y").unwrap();
    let found = candidates(&tree, &v, None, nobody);
    let names: Vec<_> = found
        .iter()
        .map(|c| (c.name.as_str(), c.proposed.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("Cliente A / web", "web (2)"),
            ("Cliente B / WEB", "WEB (2)"),
            ("db", "db"),
        ]
    );
}

#[test]
fn shared_and_inventory_hosts_can_only_be_copied() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let mut tree = Tree::default();
    let inventory = tree.add_folder(None, "Inventario");
    if let Some(Node::Folder(f)) = tree.find_mut(inventory) {
        f.inventory = Some(Box::default());
        f.defaults.auth = Some(AuthMethod::Password);
    }
    let generated = Session {
        id: crate::inventory::session_id(inventory, "web"),
        ..host("web", "root", "10.0.0.1")
    };
    let by_hand = host("a mano", "root", "10.0.0.2");
    let shared = host("compartido", "root", "10.0.0.3");
    tree.insert(Some(inventory), Node::Session(generated.clone()));
    tree.insert(Some(inventory), Node::Session(by_hand.clone()));
    tree.insert(None, Node::Session(shared.clone()));
    for key in [
        generated.own_password_key(),
        by_hand.own_password_key(),
        shared.own_password_key(),
        format!("{inventory}/password"),
    ] {
        v.set(&key, "x").unwrap();
    }
    let is_shared = |id: Uuid| id == shared.id;
    let read_only: Vec<_> = candidates(&tree, &v, None, is_shared)
        .into_iter()
        .map(|c| (c.name, c.read_only))
        .collect();
    assert_eq!(
        read_only,
        [
            ("a mano".to_string(), false),
            ("compartido".to_string(), true),
            // (La carpeta de inventario es del usuario.)
            ("Inventario".to_string(), false),
            ("web".to_string(), true),
        ]
    );
    let (saved, copy_of_tree) = (Cell::new(0), std::cell::RefCell::default());
    for s in [&generated, &shared] {
        let e = convert(
            &mut v,
            &mut tree,
            &s.own_password_key(),
            "x",
            "",
            is_shared,
            saver(&saved, &copy_of_tree),
        )
        .unwrap_err();
        assert!(format!("{e:#}").contains("solo se puede copiar"), "{e:#}");
        assert_eq!(
            copy(&v, &s.own_password_key())
                .as_deref()
                .map(String::as_str),
            Some("x")
        );
    }
    assert_eq!(saved.get(), 0);
    assert!(credentials::list(&v).is_empty());
    assert!(tree.session(generated.id).unwrap().credential.is_none());
}

#[test]
fn converting_shares_one_credential_between_both_hosts() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let mut tree = Tree::default();
    let web = host("web-01", "root", "10.0.0.1");
    tree.insert(None, Node::Session(web.clone()));
    v.set(&web.own_password_key(), "s3cr3to").unwrap();
    let key = web.own_password_key();
    let (saved, on_disk) = (Cell::new(0), std::cell::RefCell::default());

    let done = convert(
        &mut v,
        &mut tree,
        &key,
        "web-01",
        "root",
        nobody,
        saver(&saved, &on_disk),
    )
    .unwrap();
    assert!(done.created && !done.leftover && !done.folder);
    assert_eq!(done.owner, web.id);
    // Se ha guardado el árbol con el de origen ya apuntando a la credencial.
    assert_eq!(saved.get(), 1);
    let origin = on_disk.borrow().session(web.id).unwrap().clone();
    assert_eq!(origin.credential, Some(done.credential));
    assert_eq!(
        tree.session(web.id).unwrap().credential,
        Some(done.credential)
    );
    // Su copia propia ha desaparecido; el secreto es el mismo.
    assert!(!v.contains(&key));
    assert_eq!(credentials::secret(&v, done.credential), Some("s3cr3to"));
    let c = credentials::get(&v, done.credential).unwrap();
    assert_eq!((c.name.as_str(), c.username.as_str()), ("web-01", "root"));
    // Los dos equipos conectan con ella.
    let new = Session {
        credential: Some(done.credential),
        ..host("web-02", "", "10.0.0.2")
    };
    tree.insert(None, Node::Session(new.clone()));
    for id in [web.id, new.id] {
        let resolved = tree.resolved_session(id).unwrap();
        assert_eq!(v.get(&resolved.password_key()), Some("s3cr3to"));
    }
    // Y cambiarla la cambia en los dos.
    credentials::update(
        &mut v,
        done.credential,
        credentials::Change {
            secret: Some("nueva"),
            ..Default::default()
        },
    )
    .unwrap();
    for id in [web.id, new.id] {
        let resolved = tree.resolved_session(id).unwrap();
        assert_eq!(v.get(&resolved.password_key()), Some("nueva"));
    }
    assert_eq!(credentials::users(&tree, done.credential).len(), 2);
    // Ya no sale como contraseña de otro equipo: sale su credencial.
    assert!(candidates(&tree, &v, None, nobody).is_empty());
    // Queda en disco (el baúl cifrado).
    drop(v);
    let v = Vault::unlock(&dir.path().join("vault.json"), "maestra").unwrap();
    assert!(!v.contains(&key));
    assert_eq!(credentials::list(&v).len(), 1);
}

#[test]
fn choosing_the_same_one_twice_does_not_repeat_the_credential() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let mut tree = Tree::default();
    let web = host("web-01", "root", "10.0.0.1");
    tree.insert(None, Node::Session(web.clone()));
    v.set(&web.own_password_key(), "x").unwrap();
    let (saved, on_disk) = (Cell::new(0), std::cell::RefCell::default());
    let key = web.own_password_key();
    let first = convert(
        &mut v,
        &mut tree,
        &key,
        "web-01",
        "",
        nobody,
        saver(&saved, &on_disk),
    )
    .unwrap();
    // (Con otra lista a la vista, o desde otra ficha: el mismo secreto.)
    let second = convert(
        &mut v,
        &mut tree,
        &key,
        "otra",
        "",
        nobody,
        saver(&saved, &on_disk),
    )
    .unwrap();
    assert_eq!(second.credential, first.credential);
    assert!(!second.created);
    assert_eq!(saved.get(), 1);
    assert_eq!(credentials::list(&v).len(), 1);
    // Copiar ya no puede: lo propio del equipo ya no existe.
    assert!(copy(&v, &key).is_none());
}

#[test]
fn a_folder_password_used_by_its_hosts_is_converted_in_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let mut tree = Tree::default();
    let prod = tree.add_folder(None, "Producción");
    define_auth(
        &mut tree,
        prod,
        FolderDefaults {
            username: "admin".into(),
            auth: Some(AuthMethod::Password),
            ..Default::default()
        },
    );
    let heir = Session {
        inherit_auth: true,
        ..host("app-01", "", "10.0.0.2")
    };
    tree.insert(Some(prod), Node::Session(heir.clone()));
    // La contraseña del equipo es la de su carpeta (`secret_owner`).
    let resolved = tree.resolved_session(heir.id).unwrap();
    assert_eq!(resolved.secret_owner, Some(prod));
    v.set(&resolved.own_password_key(), "de la carpeta")
        .unwrap();
    // Se busca por el equipo y sale la carpeta.
    let found = candidates(&tree, &v, None, nobody);
    assert_eq!(found.len(), 1);
    assert!(found[0].folder && found[0].matches(&Query::parse("app-01")));
    assert_eq!(found[0].key, resolved.own_password_key());

    let (saved, on_disk) = (Cell::new(0), std::cell::RefCell::default());
    let done = convert(
        &mut v,
        &mut tree,
        &found[0].key,
        &found[0].proposed,
        &found[0].username,
        nobody,
        saver(&saved, &on_disk),
    )
    .unwrap();
    assert!(done.folder && done.owner == prod);
    let Some(Node::Folder(folder)) = tree.find(prod) else {
        panic!("sin carpeta");
    };
    assert_eq!(folder.defaults.credential, Some(done.credential));
    assert!(!v.contains(&format!("{prod}/password")));
    let c = credentials::get(&v, done.credential).unwrap();
    assert_eq!(
        (c.name.as_str(), c.username.as_str()),
        ("Producción", "admin")
    );
    // El equipo que hereda sigue entrando, ahora con la credencial.
    let resolved = tree.resolved_session(heir.id).unwrap();
    assert_eq!(resolved.credential, Some(done.credential));
    assert_eq!(v.get(&resolved.password_key()), Some("de la carpeta"));
    // Un equipo nuevo que la elige usa el mismo secreto.
    let new = Session {
        credential: Some(done.credential),
        ..host("app-02", "", "10.0.0.3")
    };
    assert_eq!(v.get(&new.password_key()), Some("de la carpeta"));
}

#[test]
fn if_the_tree_cannot_be_saved_nothing_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let mut tree = Tree::default();
    let web = host("web-01", "root", "10.0.0.1");
    tree.insert(None, Node::Session(web.clone()));
    v.set(&web.own_password_key(), "x").unwrap();
    let before = tree.clone();
    let e = convert(
        &mut v,
        &mut tree,
        &web.own_password_key(),
        "web-01",
        "root",
        nobody,
        |_: &Tree| Err(anyhow::anyhow!("disco lleno")),
    )
    .unwrap_err();
    assert!(format!("{e:#}").contains("disco lleno"), "{e:#}");
    assert_eq!(tree, before);
    assert_eq!(v.get(&web.own_password_key()), Some("x"));
    assert!(credentials::list(&v).is_empty());
    // Lo que no es de un equipo, o ya no está, no se convierte.
    let (saved, on_disk) = (Cell::new(0), std::cell::RefCell::default());
    for key in [
        "proxy/password".to_string(),
        format!("{}/password", Uuid::new_v4()),
    ] {
        assert!(
            convert(
                &mut v,
                &mut tree,
                &key,
                "n",
                "",
                nobody,
                saver(&saved, &on_disk)
            )
            .is_err()
        );
    }
    assert_eq!(saved.get(), 0);
}

#[test]
fn copying_keeps_two_independent_passwords() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let mut tree = Tree::default();
    let web = host("web-01", "root", "10.0.0.1");
    tree.insert(None, Node::Session(web.clone()));
    v.set(&web.own_password_key(), "original").unwrap();
    let new = Session {
        protocol: Protocol::Rdp,
        port: 3389,
        ..host("escritorio", "root", "10.0.0.2")
    };
    // La ficha nueva guarda la copia como suya (lo hace al guardarse).
    let copied = copy(&v, &web.own_password_key()).unwrap();
    v.set(&new.own_password_key(), &copied).unwrap();
    tree.insert(None, Node::Session(new.clone()));
    // El de origen no cambia ni usa credencial alguna.
    assert_eq!(tree.session(web.id).unwrap().credential, None);
    assert!(credentials::list(&v).is_empty());
    // Cambiar una no cambia la otra.
    v.set(&web.own_password_key(), "cambiada").unwrap();
    assert_eq!(v.get(&new.password_key()), Some("original"));
    // Y las dos salen ya como contraseñas de otros equipos.
    assert_eq!(candidates(&tree, &v, None, nobody).len(), 2);
    // Solo se copian contraseñas de equipos.
    assert!(copy(&v, "proxy/password").is_none());
}

#[test]
fn shared_folders_and_sync_are_not_affected() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let mut tree = Tree::default();
    let published = tree.add_folder(None, "Publicada");
    let web = host("web-01", "root", "10.0.0.1");
    tree.insert(Some(published), Node::Session(web.clone()));
    v.set(&web.own_password_key(), "x").unwrap();
    let before_tree = tree.clone();
    let before_vault = v.entries().clone();
    let exported = crate::share::export(&tree, published).unwrap().unwrap();

    let (saved, on_disk) = (Cell::new(0), std::cell::RefCell::default());
    let done = convert(
        &mut v,
        &mut tree,
        &web.own_password_key(),
        "web-01",
        "root",
        nobody,
        saver(&saved, &on_disk),
    )
    .unwrap();
    // Lo que se publica no cambia (la referencia a la credencial no viaja):
    // ni se vuelve a publicar ni los compañeros ven nada distinto.
    let after = crate::share::export(&tree, published).unwrap().unwrap();
    assert_eq!(after.digest, exported.digest);
    assert_eq!(after.folder, exported.folder);

    // La sincronización lleva el baúl secreto a secreto: la credencial
    // nueva llega y la copia propia se borra en el otro lado.
    let plan = crate::sync::plan_vault_merge(
        Some(&before_vault),
        &before_vault,
        v.entries(),
        crate::sync::Side::Mine,
    );
    assert!(plan.clashes.is_empty());
    assert_eq!(plan.remove, [web.own_password_key()]);
    assert_eq!(
        plan.set.keys().cloned().collect::<BTreeSet<_>>(),
        ["nombre", "secreto", "usuario"]
            .iter()
            .map(|field| format!("{}{}/{field}", credentials::PREFIX, done.credential))
            .collect()
    );
    // Y el árbol solo cambia en la referencia del equipo de origen.
    let mut expected = before_tree;
    if let Some(Node::Session(s)) = expected.find_mut(web.id) {
        s.credential = Some(done.credential);
    }
    assert_eq!(tree, expected);
}
