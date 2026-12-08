use super::*;
use crate::model::{AuthMethod, Folder, FolderDefaults, Session};

fn vault(dir: &tempfile::TempDir) -> Vault {
    Vault::create(&dir.path().join("vault.json"), "maestra").unwrap()
}

#[test]
fn create_list_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let root = create(&mut v, "  root producción ", "root", "s3cr3to").unwrap();
    let admin = create(&mut v, "Administrador del dominio", "", "otra").unwrap();
    let listed = list(&v);
    assert_eq!(
        listed.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["Administrador del dominio", "root producción"]
    );
    assert_eq!(get(&v, root).unwrap().username, "root");
    assert_eq!(get(&v, admin).unwrap().username, "");
    assert_eq!(secret(&v, root), Some("s3cr3to"));
    // Van cifradas en el baúl: al abrirlo otra vez siguen ahí.
    drop(v);
    let v = Vault::unlock(&dir.path().join("vault.json"), "maestra").unwrap();
    assert_eq!(list(&v).len(), 2);
    let raw = std::fs::read_to_string(dir.path().join("vault.json")).unwrap();
    for plain in ["s3cr3to", "producción", "credencial"] {
        assert!(!raw.contains(plain), "{plain} en claro en el baúl");
    }
    // Las claves del baúl se reconocen.
    assert_eq!(parse_key(&secret_key(root)), Some((root, "secreto")));
    assert_eq!(parse_key("1234/password"), None);
    assert_eq!(parse_key("credencial/no-es-un-id/secreto"), None);
}

#[test]
fn names_are_required_and_unique() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    assert!(create(&mut v, "  ", "", "x").is_err());
    assert!(create(&mut v, "vacía", "", "").is_err());
    let first = create(&mut v, "Web", "", "x").unwrap();
    assert!(create(&mut v, "web", "", "y").is_err());
    let second = create(&mut v, "Base de datos", "", "y").unwrap();
    assert!(
        update(
            &mut v,
            second,
            Change {
                name: Some("WEB"),
                ..Default::default()
            }
        )
        .is_err()
    );
    // Renombrarla a su propio nombre vale.
    update(
        &mut v,
        first,
        Change {
            name: Some("Web"),
            ..Default::default()
        },
    )
    .unwrap();
    // Una línea, acotada.
    let long = create(&mut v, &format!("a\nb{}", "x".repeat(500)), "", "z").unwrap();
    let name = get(&v, long).unwrap().name;
    assert!(!name.contains('\n') && name.chars().count() <= MAX_NAME);
}

#[test]
fn changing_it_changes_it_for_every_host() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let id = create(&mut v, "root producción", "root", "vieja").unwrap();
    let a = Session {
        credential: Some(id),
        ..Default::default()
    };
    let b = Session {
        credential: Some(id),
        auth: AuthMethod::Key,
        ..Default::default()
    };
    // La contraseña (o la passphrase) de los dos es la de la credencial.
    assert_eq!(v.get(&a.password_key()), Some("vieja"));
    assert_eq!(v.get(&b.passphrase_key()), Some("vieja"));
    // Pero lo propio de cada uno sigue siendo suyo.
    assert_ne!(a.own_password_key(), b.own_password_key());
    update(
        &mut v,
        id,
        Change {
            secret: Some("nueva"),
            username: Some(" admin "),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(v.get(&a.password_key()), Some("nueva"));
    assert_eq!(v.get(&b.passphrase_key()), Some("nueva"));
    assert_eq!(get(&v, id).unwrap().username, "admin");
    // Sin usuario.
    update(
        &mut v,
        id,
        Change {
            username: Some(""),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(get(&v, id).unwrap().username, "");
    assert!(
        update(
            &mut v,
            id,
            Change {
                secret: Some(""),
                ..Default::default()
            }
        )
        .is_err()
    );
}

#[test]
fn the_username_comes_from_the_credential_if_the_host_has_none() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let id = create(&mut v, "root", "root", "x").unwrap();
    let mut empty = Session {
        credential: Some(id),
        ..Default::default()
    };
    // Vale sin usuario: lo pone la credencial.
    empty.host = "h".into();
    assert!(empty.validate().is_ok());
    fill_username(&mut empty, Some(&v));
    assert_eq!(empty.username, "root");
    let mut own = Session {
        credential: Some(id),
        username: "ana".into(),
        ..Default::default()
    };
    fill_username(&mut own, Some(&v));
    assert_eq!(own.username, "ana");
    // Con el baúl bloqueado no se sabe.
    let mut locked = Session {
        credential: Some(id),
        ..Default::default()
    };
    fill_username(&mut locked, None);
    assert_eq!(locked.username, "");
}

#[test]
fn deleting_tells_who_uses_it_and_leaves_them_without_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let id = create(&mut v, "root producción", "root", "x").unwrap();
    let other = create(&mut v, "otra", "", "y").unwrap();
    let mut tree = Tree::default();
    let prod = tree.add_folder(None, "Producción");
    if let Some(Node::Folder(Folder { defaults, .. })) = tree.find_mut(prod) {
        *defaults = FolderDefaults {
            auth: Some(AuthMethod::Password),
            credential: Some(id),
            ..Default::default()
        };
    }
    let web = Session {
        name: "web-01".into(),
        credential: Some(id),
        ..Default::default()
    };
    let db = Session {
        name: "db".into(),
        credential: Some(other),
        ..Default::default()
    };
    tree.insert(Some(prod), Node::Session(web.clone()));
    tree.insert(None, Node::Session(db.clone()));
    let users = users(&tree, id);
    assert_eq!(
        users
            .iter()
            .map(|u| (u.path.as_str(), u.folder))
            .collect::<Vec<_>>(),
        [("Producción / web-01", false), ("Producción", true)]
    );
    delete(&mut v, id).unwrap();
    assert!(get(&v, id).is_none());
    assert!(v.keys().all(|k| !k.contains(&id.to_string())));
    assert_eq!(forget_references(&mut tree, id), 2);
    assert!(users_of(&tree, id).is_empty());
    assert_eq!(tree.session(web.id).unwrap().credential, None);
    // La otra no se toca.
    assert_eq!(tree.session(db.id).unwrap().credential, Some(other));
    assert!(get(&v, other).is_some());
}

fn users_of(tree: &Tree, id: Uuid) -> Vec<User> {
    users(tree, id)
}

#[test]
fn hosts_inherit_the_credential_with_the_folder_authentication() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let id = create(&mut v, "dominio", "DOM\\admin", "secreto").unwrap();
    let mut tree = Tree::default();
    let folder = tree.add_folder(None, "Dominio");
    if let Some(Node::Folder(Folder { defaults, .. })) = tree.find_mut(folder) {
        *defaults = FolderDefaults {
            auth: Some(AuthMethod::Password),
            credential: Some(id),
            ..Default::default()
        };
    }
    let inheriting = Session {
        name: "hereda".into(),
        inherit_auth: true,
        ..Default::default()
    };
    let own = Session {
        name: "propia".into(),
        ..Default::default()
    };
    tree.insert(Some(folder), Node::Session(inheriting.clone()));
    tree.insert(Some(folder), Node::Session(own.clone()));
    let resolved = tree.resolved_session(inheriting.id).unwrap();
    assert_eq!(resolved.credential, Some(id));
    assert_eq!(v.get(&resolved.password_key()), Some("secreto"));
    // El que no hereda la autenticación tiene la suya.
    let resolved = tree.resolved_session(own.id).unwrap();
    assert_eq!(resolved.credential, None);
    assert_eq!(resolved.password_key(), format!("{}/password", own.id));
}

#[test]
fn json_names_and_old_files() {
    let id = Uuid::new_v4();
    let session = Session {
        credential: Some(id),
        ..Default::default()
    };
    let text = serde_json::to_string(&session).unwrap();
    assert!(text.contains(&format!(r#""credencial":"{id}""#)), "{text}");
    // Uno de antes, sin el campo.
    let old: Session = serde_json::from_str(r#"{"name":"viejo","host":"h"}"#).unwrap();
    assert_eq!(old.credential, None);
    assert!(!serde_json::to_string(&old).unwrap().contains("credencial"));

    // Y lo mismo con la clave privada pegada.
    let key = Uuid::new_v4();
    let session = Session {
        key_credential: Some(key),
        ..Default::default()
    };
    let text = serde_json::to_string(&session).unwrap();
    assert!(
        text.contains(&format!(r#""clave_credencial":"{key}""#)),
        "{text}"
    );
    assert_eq!(old.key_credential, None);
    assert!(
        !serde_json::to_string(&old)
            .unwrap()
            .contains("clave_credencial")
    );
}

/// El texto de una clave privada de prueba (Ed25519), con passphrase o sin
/// ella.
fn key_text(passphrase: Option<&str>) -> String {
    let dir = tempfile::tempdir().unwrap();
    let key = crate::keys::generate(
        dir.path(),
        "id",
        crate::keys::KeyAlgorithm::Ed25519,
        "yo@pc",
        passphrase,
    )
    .unwrap();
    std::fs::read_to_string(&key.path).unwrap()
}

#[test]
fn a_pasted_private_key_is_a_credential_too() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    // Con passphrase: se guardan las dos cosas, y la passphrase se
    // comprueba antes de guardarla.
    let text = key_text(Some("frase"));
    assert!(create_key(&mut v, "cifrada", &text, "mala").is_err());
    assert!(create_key(&mut v, "cifrada", &text, "").is_err());
    assert!(create_key(&mut v, "cifrada", "no soy una clave", "").is_err());
    let (enc, info) = create_key(&mut v, " cifrada ", &text, "frase").unwrap();
    assert_eq!(info.algorithm, "ssh-ed25519");
    assert!(info.encrypted);
    assert_eq!(private_key(&v, enc), Some(text.as_str()));
    assert_eq!(secret(&v, enc), Some("frase"));
    assert!(has_secret(&v, enc));
    let credential = get(&v, enc).unwrap();
    assert!(credential.private_key);
    assert_eq!(credential.name, "cifrada");

    // Sin passphrase: la credencial no tiene secreto y, aun así, existe.
    let plain_text = key_text(None);
    let (plain, _) = create_key(&mut v, "sin passphrase", &plain_text, "").unwrap();
    assert!(get(&v, plain).unwrap().private_key);
    assert_eq!(secret(&v, plain), None);
    assert!(!has_secret(&v, plain));

    // Las dos salen entre las claves, y ninguna entre las contraseñas.
    let password = create(&mut v, "contraseña", "", "x").unwrap();
    let listed = keys(&v);
    let names: Vec<&str> = listed.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["cifrada", "sin passphrase"]);
    assert_eq!(list(&v).len(), 3);
    assert!(!get(&v, password).unwrap().private_key);

    // Va cifrada en el baúl, como todo lo demás.
    drop(v);
    let raw = std::fs::read_to_string(dir.path().join("vault.json")).unwrap();
    assert!(!raw.contains("BEGIN OPENSSH PRIVATE KEY"), "clave en claro");
    assert!(!raw.contains("frase"));
    let mut v = Vault::unlock(&dir.path().join("vault.json"), "maestra").unwrap();
    assert_eq!(private_key(&v, enc), Some(text.as_str()));

    // Cambiarla: la clave nueva y su passphrase se comprueban juntas.
    let other = key_text(Some("otra frase"));
    let change = |text: Option<&'static str>, secret: Option<&'static str>| Change {
        private_key: text,
        secret,
        ..Default::default()
    };
    assert!(update(&mut v, enc, change(Some("basura"), None)).is_err());
    // La clave nueva con la passphrase vieja no se abre.
    let leaked: &'static str = Box::leak(other.clone().into_boxed_str());
    assert!(update(&mut v, enc, change(Some(leaked), None)).is_err());
    update(&mut v, enc, change(Some(leaked), Some("otra frase"))).unwrap();
    assert_eq!(private_key(&v, enc), Some(other.as_str()));
    assert_eq!(secret(&v, enc), Some("otra frase"));
    // Y una clave sin passphrase puede quedarse sin ella.
    let plain_leaked: &'static str = Box::leak(plain_text.clone().into_boxed_str());
    update(
        &mut v,
        enc,
        Change {
            private_key: Some(plain_leaked),
            secret: None,
            forget_secret: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(secret(&v, enc), None);
    assert!(get(&v, enc).unwrap().private_key);
    // A una credencial de contraseña no se le puede poner una clave, ni
    // dejarla sin secreto.
    assert!(update(&mut v, password, change(Some(plain_leaked), None)).is_err());
    assert!(
        update(
            &mut v,
            password,
            Change {
                forget_secret: true,
                ..Default::default()
            }
        )
        .is_err()
    );

    // Borrarla se lo lleva todo.
    delete(&mut v, enc).unwrap();
    assert!(get(&v, enc).is_none() && private_key(&v, enc).is_none());
}

#[test]
fn old_vaults_load_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.json");
    // Un baúl como los de antes: credenciales con un solo secreto.
    let mut v = Vault::create(&path, "maestra").unwrap();
    let id = create(&mut v, "root producción", "root", "s3cr3to").unwrap();
    let before = std::fs::read_to_string(&path).unwrap();
    drop(v);

    // Se lee igual que siempre, sin clave privada y sin tocar el fichero.
    let v = Vault::unlock(&path, "maestra").unwrap();
    let credential = get(&v, id).unwrap();
    assert_eq!(credential.name, "root producción");
    assert_eq!(credential.username, "root");
    assert!(!credential.private_key);
    assert_eq!(secret(&v, id), Some("s3cr3to"));
    assert!(private_key(&v, id).is_none());
    assert!(keys(&v).is_empty());
    assert_eq!(list(&v).len(), 1);
    drop(v);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
}

#[test]
fn hosts_with_a_pasted_key_are_counted_and_forgotten() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = vault(&dir);
    let (id, _) = create_key(&mut v, "clave", &key_text(None), "").unwrap();
    let mut tree = Tree::default();
    let web = Session {
        name: "web".into(),
        host: "web".into(),
        username: "ana".into(),
        auth: AuthMethod::Key,
        key_credential: Some(id),
        ..Default::default()
    };
    let db = Session {
        id: Uuid::new_v4(),
        name: "bbdd".into(),
        ..web.clone()
    };
    tree.insert(None, Node::Session(web.clone()));
    tree.insert(None, Node::Session(db.clone()));
    // La misma clave en dos equipos: los dos la usan.
    let found = users_of(&tree, id);
    let who: Vec<&str> = found.iter().map(|u| u.path.as_str()).collect();
    assert_eq!(who, ["bbdd", "web"]);
    // Su passphrase es la de la credencial (aunque no tenga).
    assert_eq!(web.passphrase_key(), secret_key(id));
    // Y la ficha vale sin ruta de fichero.
    assert_eq!(web.validate(), Ok(()));

    // Al borrarla, los equipos se quedan sin ella.
    delete(&mut v, id).unwrap();
    assert_eq!(forget_references(&mut tree, id), 2);
    assert_eq!(tree.session(web.id).unwrap().key_credential, None);
    assert!(users_of(&tree, id).is_empty());
    // Y entonces la ficha pide la clave.
    assert!(tree.session(web.id).unwrap().validate().is_err());
}
