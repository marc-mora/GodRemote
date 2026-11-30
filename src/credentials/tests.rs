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
}
