use super::*;
use crate::model::Node;
use crate::ui::host_combo::tests::{Screen, id_of, note, sample};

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

/// El selector de la ficha, con la contraseña de cinco equipos y tres
/// credenciales con nombre: una la usa «escritorio», que es de la oficina.
fn picker_screen(dir: &tempfile::TempDir) -> Screen<(ReusePicker, Option<Uuid>, Tree, Vault)> {
    let mut vault = Vault::create(&dir.path().join("vault.json"), "maestra").unwrap();
    let mut tree = sample();
    for name in ["tienda", "mostrador", "correo", "bastión", "ficheros"] {
        let session = tree.session(id_of(&tree, name)).unwrap();
        vault.set(&session.own_password_key(), "s3cr3to").unwrap();
    }
    for name in ["una", "otra"] {
        credentials::create(&mut vault, name, "", "x").unwrap();
    }
    let used = credentials::create(&mut vault, "la de casa", "root", "x").unwrap();
    let desktop = id_of(&tree, "escritorio");
    if let Some(Node::Session(session)) = tree.find_mut(desktop) {
        session.credential = Some(used);
        session.tags = vec!["oficina".into()];
    }
    mask::learn_tree(&tree);
    let state = (ReusePicker::default(), None, tree, vault);
    Screen::new(state, |(picker, credential, tree, vault), ui| {
        tree_look_view::publish(ui.ctx(), tree, false);
        let own = None;
        let context = ReuseContext { tree, own, picker };
        let purpose = Purpose::Password;
        super::super::picker_ui(ui, credential, purpose, Some(vault), 320.0, context);
    })
}

const HINT: &str = "🔍 Nombre o #etiqueta…";

#[test]
fn a_credential_is_found_by_the_tags_of_who_uses_it() {
    mask::plain_mode(|| {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = picker_screen(&dir);
        screen.click("(sin elegir)");
        assert!(screen.sees(HINT) && screen.sees("Guardadas en otros equipos"));
        let shown = |screen: &Screen<_>| -> Vec<&str> {
            let all = [
                "una",
                "otra",
                "la de casa",
                "tienda",
                "mostrador",
                "correo",
                "bastión",
                "ficheros",
            ];
            let texts = Screen::texts(screen);
            let there = |name: &&str| {
                let host = format!("🖥 {name}");
                let is = |text: &&str| text.starts_with(*name) || text.starts_with(&host);
                texts.iter().any(is)
            };
            all.into_iter().filter(there).collect()
        };
        assert_eq!(shown(&screen).len(), 8);
        // Las etiquetas de sus carpetas, como en el árbol. A medias no hay
        // nada, y lo que se encuentra después sigue cabiendo a la vista.
        screen.write("#produ");
        assert!(shown(&screen).is_empty() && screen.sees("#producción"));
        screen.write("ccion");
        assert_eq!(shown(&screen), ["tienda", "mostrador", "correo"]);
        screen.write(" acme ana");
        assert_eq!(shown(&screen), ["mostrador"]);
        // Al elegir la de otro equipo, lo escrito se vacía: se decide debajo
        // qué hacer con ella.
        screen.click("🖥 mostrador");
        assert!(screen.sees("Contraseña de «mostrador»") && screen.state.0.filter.is_empty());
        screen.click("Cancelar");

        // Una con nombre, por las etiquetas de quien la usa.
        screen.click("(sin elegir)");
        screen.write("#ofi");
        screen.click("#oficina");
        assert_eq!(shown(&screen), ["la de casa"]);
        screen.click("la de casa (usuario root)");
        let chosen = screen.state.1.expect("elegida");
        let vault = &screen.state.3;
        assert_eq!(credentials::get(vault, chosen).unwrap().name, "la de casa");
        assert!(!screen.sees(HINT));
    });
}

#[test]
fn the_password_of_a_host_is_found_by_its_notes_too() {
    mask::plain_mode(|| {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = picker_screen(&dir);
        note(
            &mut screen.state.2,
            "bastión",
            "Es la de root en todo el rack 14",
        );
        screen.click("(sin elegir)");
        screen.write("rack");
        assert!(!screen.sees("tienda") && !screen.sees("la de casa"));
        // Se dice que es por la nota, que no se ve.
        let row = "🖥 bastiónen las notas · root@salto.example.org";
        assert!(screen.sees(row), "{:?}", screen.texts());
        assert!(!screen.sees("en todo el rack"));
        screen.click(row);
        assert!(screen.sees("Contraseña de «bastión»"));
        screen.click("Cancelar");
        // Por lo que se ve de él no hay nada que explicar.
        screen.click("(sin elegir)");
        screen.write("salto root");
        assert!(screen.sees("🖥 bastiónroot@salto.example.org"));
    });
}

#[test]
fn the_names_of_other_hosts_are_hidden_while_presenting() {
    mask::presenting(|| {
        let dir = tempfile::tempdir().unwrap();
        let mut screen = picker_screen(&dir);
        screen.click("(sin elegir)");
        let hidden = |screen: &Screen<_>| {
            for name in ["tienda", "despliegue", "192.168.7.5", "correo", "bastión"] {
                assert!(!Screen::sees(screen, name), "{name}");
            }
        };
        hidden(&screen);
        screen.write("tiend");
        hidden(&screen);
        // Se encuentra por el de verdad, y debajo también sale tapado.
        let row = screen.texts().into_iter().find(|t| t.starts_with("🖥 "));
        let row = row.expect("se encuentra").to_string();
        screen.click(&row);
        assert!(screen.sees("Contraseña de «"));
        let below = screen.texts().join("\n");
        assert!(!below.contains("de «tienda»"), "{below}");
    });
}
