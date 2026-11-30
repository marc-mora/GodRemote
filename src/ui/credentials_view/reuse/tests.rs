use super::*;
use crate::model::Node;

fn setup(dir: &tempfile::TempDir) -> (Vault, Tree, Session) {
    let mut vault = Vault::create(&dir.path().join("vault.json"), "maestra").unwrap();
    let mut tree = Tree::default();
    let web = Session {
        name: "web-01".into(),
        username: "root".into(),
        host: "10.0.0.1".into(),
        ..Default::default()
    };
    tree.insert(None, Node::Session(web.clone()));
    vault.set(&web.own_password_key(), "s3cr3to").unwrap();
    (vault, tree, web)
}

/// Elige en el selector la contraseña de `web` y pide `action`.
fn choose(picker: &mut ReusePicker, tree: &Tree, vault: &Vault, action: Action) {
    let candidate = others(tree, vault, None).remove(0);
    picker.chosen = Some(Choice::new(candidate));
    picker.requested = Some((action, Purpose::Password));
}

fn ok(_: &Tree) -> anyhow::Result<()> {
    Ok(())
}

#[test]
fn with_the_vault_locked_nothing_is_done() {
    let dir = tempfile::tempdir().unwrap();
    let (vault, mut tree, web) = setup(&dir);
    let mut picker = ReusePicker::default();
    choose(&mut picker, &tree, &vault, Action::Convert);
    let before = tree.clone();
    assert!(picker.apply_with(&mut tree, None, ok).is_none());
    assert_eq!(tree, before);
    // Se dice por qué, y lo elegido sigue a la vista.
    let choice = picker.chosen.as_ref().unwrap();
    assert!(choice.error.as_deref().unwrap().contains("Baúl bloqueado"));
    assert_eq!(vault.get(&web.own_password_key()), Some("s3cr3to"));
    assert!(picker.take_converted().is_empty());
}

#[test]
fn converting_from_the_form_uses_the_new_credential() {
    let dir = tempfile::tempdir().unwrap();
    let (mut vault, mut tree, web) = setup(&dir);
    let mut picker = ReusePicker::default();
    choose(&mut picker, &tree, &vault, Action::Convert);
    // El nombre y el usuario propuestos, y se pueden cambiar.
    let choice = picker.chosen.as_mut().unwrap();
    assert_eq!(
        (choice.name.as_str(), choice.username.as_str()),
        ("web-01", "root")
    );
    choice.name = "root web".into();
    let (purpose, reused) = picker.apply_with(&mut tree, Some(&mut vault), ok).unwrap();
    assert!(purpose == Purpose::Password);
    let Reused::Credential(id) = reused else {
        panic!("debía ser una credencial");
    };
    assert_eq!(credentials::get(&vault, id).unwrap().name, "root web");
    assert_eq!(tree.session(web.id).unwrap().credential, Some(id));
    assert!(picker.chosen.is_none());
    let (message, is_error) = picker.message.clone().unwrap();
    assert!(!is_error && message.contains("root web"), "{message}");
    // La aplicación se entera, para las pestañas abiertas.
    let converted = picker.take_converted();
    assert_eq!(converted.len(), 1);
    assert_eq!(converted[0].credential, id);
    assert!(picker.take_converted().is_empty());
}

#[test]
fn a_failed_conversion_keeps_the_choice_open_with_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let (mut vault, mut tree, web) = setup(&dir);
    credentials::create(&mut vault, "ocupado", "", "x").unwrap();
    let mut picker = ReusePicker::default();
    choose(&mut picker, &tree, &vault, Action::Convert);
    picker.chosen.as_mut().unwrap().name = "Ocupado".into();
    assert!(picker.apply_with(&mut tree, Some(&mut vault), ok).is_none());
    let choice = picker.chosen.as_ref().unwrap();
    assert!(
        choice
            .error
            .as_deref()
            .unwrap()
            .contains("Ya hay una credencial")
    );
    assert_eq!(vault.get(&web.own_password_key()), Some("s3cr3to"));
    assert_eq!(tree.session(web.id).unwrap().credential, None);
}

#[test]
fn copying_from_the_form_fills_the_field_and_says_where_from() {
    let dir = tempfile::tempdir().unwrap();
    let (mut vault, mut tree, web) = setup(&dir);
    let before = tree.clone();
    let mut picker = ReusePicker::default();
    choose(&mut picker, &tree, &vault, Action::Copy);
    let (_, reused) = picker.apply_with(&mut tree, Some(&mut vault), ok).unwrap();
    let Reused::Copy(secret) = reused else {
        panic!("debía ser una copia");
    };
    assert_eq!(secret.as_str(), "s3cr3to");
    // Nada cambia en el otro equipo, ni se crea credencial alguna.
    assert_eq!(tree, before);
    assert_eq!(vault.get(&web.own_password_key()), Some("s3cr3to"));
    assert!(credentials::list(&vault).is_empty());
    assert!(picker.take_converted().is_empty());
    let (origin, value) = picker.copied.as_ref().unwrap();
    assert_eq!((origin.as_str(), value.as_str()), ("web-01", "s3cr3to"));
}

#[test]
fn the_vault_window_converts_and_lists_only_what_can_be() {
    let dir = tempfile::tempdir().unwrap();
    let (mut vault, mut tree, web) = setup(&dir);
    vault
        .set(&web.totp_key(), "otpauth://totp/x?secret=A")
        .unwrap();
    vault.set("proxy/password", "x").unwrap();
    let convertible = ConvertPanel::convertible(&tree, &vault);
    assert_eq!(
        convertible.keys().cloned().collect::<Vec<_>>(),
        [web.own_password_key()]
    );
    let mut panel = ConvertPanel {
        open: Some(Choice::new(convertible[&web.own_password_key()].clone())),
        ..Default::default()
    };
    panel.convert_with(&mut vault, &mut tree, ok);
    assert!(panel.open.is_none());
    let converted = panel.take_converted();
    assert_eq!(converted.len(), 1);
    let id = converted[0].credential;
    assert_eq!(tree.session(web.id).unwrap().credential, Some(id));
    assert_eq!(credentials::secret(&vault, id), Some("s3cr3to"));
    assert!(!vault.contains(&web.own_password_key()));
    // Ya no hay nada que convertir.
    assert!(ConvertPanel::convertible(&tree, &vault).is_empty());
}

#[test]
fn open_tabs_of_converted_hosts_use_the_credential() {
    let credential = Uuid::new_v4();
    let host = Session::default();
    let folder = Uuid::new_v4();
    let done = Converted {
        credential,
        owner: host.id,
        folder: false,
        created: true,
        leftover: false,
    };
    let mut tab = host.clone();
    assert!(adopt(&mut tab, &done));
    assert_eq!(tab.credential, Some(credential));
    // Otro equipo, o el mismo heredando de su carpeta, no.
    let mut other = Session::default();
    assert!(!adopt(&mut other, &done));
    let mut inheriting = Session {
        secret_owner: Some(folder),
        ..host.clone()
    };
    assert!(!adopt(&mut inheriting, &done));
    // Convertida la de la carpeta: los que heredan de ella.
    let done = Converted {
        owner: folder,
        folder: true,
        ..done
    };
    assert!(adopt(&mut inheriting, &done));
    assert_eq!(inheriting.credential, Some(credential));
    let mut own = host;
    assert!(!adopt(&mut own, &done));
}

#[test]
fn an_open_form_of_the_converted_host_uses_the_credential_too() {
    let credential = Uuid::new_v4();
    let host = Session::default();
    let done = Converted {
        credential,
        owner: host.id,
        folder: false,
        created: true,
        leftover: false,
    };
    let mut form = super::super::super::editor::SessionEditor::edit(host.clone(), None);
    form.adopt_credential(&done);
    assert_eq!(form.session.credential, Some(credential));
    // La de otro equipo no se toca.
    let mut other = super::super::super::editor::SessionEditor::edit(Session::default(), None);
    other.adopt_credential(&done);
    assert_eq!(other.session.credential, None);
}
