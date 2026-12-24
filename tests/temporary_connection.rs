//! «⌛ Conexión temporal» en la ficha «Nueva sesión», usada como lo haría
//! quien la tiene delante: la ficha se pinta con egui sin ventana, se pulsa
//! sobre los textos que quedan a la vista y se mira con qué sesión se va a
//! conectar.
//!
//! - Sale como si el equipo se hubiera guardado en la carpeta elegida, pero
//!   ni el árbol ni el baúl ni los recientes cambian.
//! - Lleva consigo solo los secretos del método elegido, y ninguno acaba en
//!   un fichero ni en una traza.
//! - El botón está al crear y no al editar, y su fila cabe en español y en
//!   inglés.
//! - Conecta contra un `sshd` real (esto último se omite si no lo hay o si
//!   no se ejecuta como root).

mod common;

use std::sync::{Mutex, MutexGuard};

use egui::{Pos2, Rect, Vec2, vec2};
use godremote::i18n::{self, Lang};
use godremote::keepalive::Keepalive;
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Node, Protocol, Session, Tree};
use godremote::net_profile::{Active, JumpSource, jumps_for};
use godremote::recents::QuickHost;
use godremote::theme::{Rgb, Theme};
use godremote::ui::editor::{EditorResult, SessionEditor};
use godremote::vault::Vault;
use uuid::Uuid;

/// El idioma y las variables de entorno son de todo el proceso: las pruebas
/// van de una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    let guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set(Lang::Es);
    guard
}

const BUTTON: &str = "⌛ Conexión temporal";
const SAVE: &str = "Guardar";
const SAVE_AND_CONNECT: &str = "Guardar y conectar";
const PASSWORD_HINT: &str = "se pedirá al conectar si se deja vacía";
const TOTP_HINT: &str = "secreto TOTP: base32 u otpauth://… (opcional)";
const TOTP_SECRET: &str = "JBSWY3DPEHPK3PXP";

/// La ficha abierta en una ventana de GodRemote del tamaño que se diga.
struct Form {
    ctx: egui::Context,
    editor: SessionEditor,
    tree: Tree,
    vault: Option<Vault>,
    size: Vec2,
    /// Textos pintados en el último fotograma y dónde: los que se ven
    /// enteros (una lista con barra de desplazamiento recorta el resto).
    texts: Vec<(String, Rect)>,
    time: f64,
    /// Cómo se ha cerrado, si ya se ha cerrado.
    closed: Option<EditorResult>,
}

impl Form {
    fn open(editor: SessionEditor, tree: Tree, vault: Option<Vault>, size: Vec2) -> Self {
        let ctx = egui::Context::default();
        // El aspecto de fábrica: los márgenes y los tamaños de letra de
        // verdad, que son los que dicen qué cabe.
        Theme::builtins()[0].apply(&ctx);
        let mut form = Self {
            ctx,
            editor,
            tree,
            vault,
            size,
            texts: vec![],
            time: 0.0,
            closed: None,
        };
        form.settle();
        form
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 1.0 / 60.0;
        let screen = Rect::from_min_size(Pos2::ZERO, self.size);
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (editor, tree, vault) = (&mut self.editor, &mut self.tree, &mut self.vault);
        let mut closed = None;
        let mut output = self.ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            let result = editor.show(&ctx, tree, vault);
            if !matches!(result, EditorResult::Open) {
                closed = Some(result);
            }
        });
        output.textures_delta.clear();
        if closed.is_some() {
            self.closed = closed;
        }
        fn collect(shape: &egui::Shape, seen: Rect, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(text) => {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    if seen.contains_rect(rect) {
                        out.push((text.galley.text().to_string(), rect));
                    }
                }
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, seen, out)),
                _ => {}
            }
        }
        self.texts.clear();
        for clipped in &output.shapes {
            let seen = clipped.clip_rect.intersect(screen);
            collect(&clipped.shape, seen, &mut self.texts);
        }
    }

    /// Deja que la ventana acabe de colocarse: crece con lo que lleva dentro
    /// y se mueve para seguir centrada (el primer fotograma solo la mide).
    fn settle(&mut self) {
        for _ in 0..60 {
            let before = std::mem::take(&mut self.texts);
            self.frame(vec![]);
            if !before.is_empty() && self.texts == before {
                return;
            }
        }
        panic!("la ficha no se está quieta: {:?}", self.texts);
    }

    fn find(&self, text: &str) -> Option<Rect> {
        let mut found = self.texts.iter().filter(|(t, _)| t == text);
        found.next().map(|(_, rect)| *rect)
    }

    fn click(&mut self, text: &str) {
        let pos = match self.find(text) {
            Some(rect) => rect.center(),
            None => panic!("no se ve {text:?} entre {:?}", self.texts),
        };
        self.time += 1.0;
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![egui::Event::PointerMoved(pos)]);
        self.frame(vec![press(true)]);
        self.frame(vec![press(false)]);
        self.settle();
    }

    /// Escribe en el campo vacío que enseña `hint`.
    fn write(&mut self, hint: &str, text: &str) {
        self.click(hint);
        self.frame(vec![egui::Event::Paste(text.to_string())]);
        self.settle();
    }

    /// Pulsa «⌛ Conexión temporal» y devuelve la sesión con la que se va a
    /// conectar.
    fn connect(&mut self) -> Session {
        self.closed = None;
        self.click(BUTTON);
        match self.closed.take() {
            Some(EditorResult::ConnectTemporary(session)) => *session,
            _ => panic!("no conecta: {:?}", self.texts),
        }
    }
}

/// Una ventana en la que la ficha entera queda a la vista.
const ROOMY: Vec2 = vec2(1280.0, 1600.0);

fn host() -> Session {
    Session {
        name: "prueba".into(),
        host: "10.0.0.9".into(),
        username: "ana".into(),
        auth: AuthMethod::Password,
        ..Default::default()
    }
}

/// La ficha «Nueva sesión» de una carpeta (o de la raíz) con esos datos.
fn new_host(session: Session, parent: Option<Uuid>) -> SessionEditor {
    let mut editor = SessionEditor::new(parent);
    editor.session = session;
    editor
}

fn password_of(session: &Session) -> Option<&str> {
    let secrets = session.secrets.as_ref()?;
    (!secrets.password.is_empty()).then_some(secrets.password.as_str())
}

/// Pulsar el botón no añade nada a ningún sitio.
#[test]
fn nothing_is_saved() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("vault.json");
    let vault = Vault::create(&file, "maestra").unwrap();
    let mut tree = Tree::default();
    tree.upsert_session(None, Session::default());
    let mut form = Form::open(new_host(host(), None), tree, Some(vault), ROOMY);
    form.write(PASSWORD_HINT, "la-que-escribo");
    let written = |form: &Form| {
        (
            serde_json::to_string(&form.tree).unwrap(),
            std::fs::read(&file).unwrap(),
        )
    };
    let before = written(&form);
    let session = form.connect();
    assert!(written(&form) == before, "ha cambiado el árbol o el baúl");
    assert!(form.vault.as_ref().unwrap().is_empty());

    // Conecta con lo que se ha escrito…
    assert_eq!(session.host, "10.0.0.9");
    assert_eq!(password_of(&session), Some("la-que-escribo"));
    // … y es temporal: ni está en el árbol, ni entra en los recientes, ni se
    // ofrece guardar lo que se teclee al conectar.
    assert!(session.temporary && !session.can_save_secrets());
    assert!(form.tree.session(session.id).is_none());
    assert!(QuickHost::of(&session).is_none());
    // La contraseña no sale al escribir la sesión ni en una traza.
    for text in [
        serde_json::to_string(&session).unwrap(),
        format!("{session:?}"),
    ] {
        assert!(!text.contains("la-que-escribo"), "{text}");
    }

    // Lo que no vale se dice en la ficha, que sigue abierta.
    form.editor.session.host.clear();
    form.click(BUTTON);
    assert!(form.closed.is_none());
    form.editor.session.host = "10.0.0.9".into();

    // La misma ficha también se puede guardar.
    form.click(SAVE);
    assert!(matches!(
        form.closed,
        Some(EditorResult::Saved { connect: false })
    ));
    assert!(form.tree.session(session.id).is_some());
    assert_eq!(
        form.vault.as_ref().unwrap().get(&session.password_key()),
        Some("la-que-escribo")
    );
}

/// Con carpeta, la sesión es la misma que si se guardara en ella y se
/// conectara: usuario, autenticación, saltos, keepalive, color…
#[test]
fn it_is_like_a_host_saved_in_the_chosen_folder() {
    let _serial = serial();
    let mut tree = Tree::default();
    let bastion = Session {
        name: "bastión".into(),
        host: "10.0.0.1".into(),
        username: "salto".into(),
        ..Default::default()
    };
    tree.upsert_session(None, bastion.clone());
    let clients = tree.add_folder(None, "Clientes");
    let acme = tree.add_folder(Some(clients), "Acme");
    // La autenticación la pone la carpeta de fuera y el resto, la de dentro.
    let color = Rgb::parse("#c03030").unwrap();
    let keepalive = Keepalive {
        interval: 7,
        max: 3,
    };
    if let Some(Node::Folder(folder)) = tree.find_mut(clients) {
        folder.defaults.username = "despliegue".into();
        folder.defaults.auth = Some(AuthMethod::Password);
    }
    if let Some(Node::Folder(folder)) = tree.find_mut(acme) {
        folder.defaults.jumps = Some(vec![bastion.id]);
        folder.defaults.keepalive = Some(keepalive);
        folder.defaults.color = Some(color);
        folder.defaults.server_info = Some(false);
        folder.defaults.tags = vec!["acme".into()];
    }
    // La ficha nace heredando lo que define su carpeta.
    let session = Session {
        name: "web".into(),
        host: "10.0.0.9".into(),
        inherit_auth: true,
        inherit_jumps: true,
        ..Default::default()
    };
    let open =
        |session: Session| Form::open(new_host(session, Some(acme)), tree.clone(), None, ROOMY);
    let temporary = open(session.clone()).connect();
    let mut form = open(session.clone());
    form.click(SAVE);
    let saved = form.tree.resolved_session(session.id).expect("guardado");
    assert_eq!(
        temporary,
        Session {
            temporary: true,
            temporary_folder: Some(acme),
            ..saved
        }
    );
    // (Y no es que no se herede nada en ninguno de los dos.)
    assert_eq!(temporary.username, "despliegue");
    assert_eq!(temporary.jumps, [bastion.id]);
    assert_eq!(temporary.keepalive, Some(keepalive));
    assert_eq!(temporary.color, Some(color));
    assert!(!temporary.server_info);
    // Su contraseña es la de la carpeta que define la autenticación.
    assert_eq!(temporary.password_key(), format!("{clients}/password"));

    // Sin carpeta no hereda nada: se queda con lo de la ficha.
    let loose = Form::open(new_host(host(), None), tree.clone(), None, ROOMY).connect();
    assert_eq!(
        loose,
        Session {
            id: loose.id,
            temporary: true,
            ..host()
        }
    );
}

/// Una carpeta que pide «conexión directa» manda sobre los saltos que pone
/// el perfil de red.
#[test]
fn a_direct_folder_stays_direct_with_a_network_profile() {
    let _serial = serial();
    let bastion = Uuid::new_v4();
    let profile = Active {
        name: "Casa".into(),
        jumps: vec![bastion],
    };
    let mut tree = Tree::default();
    let direct = tree.add_folder(None, "Oficina");
    if let Some(Node::Folder(folder)) = tree.find_mut(direct) {
        folder.defaults.jumps = Some(vec![]);
    }
    let session = Session {
        inherit_jumps: true,
        ..host()
    };
    let editor = new_host(session, Some(direct));
    let session = Form::open(editor, tree.clone(), None, ROOMY).connect();
    assert_eq!(
        jumps_for(&session, Some(&profile)),
        (JumpSource::Folder, vec![])
    );
    // En la raíz nadie dice nada: valen los del perfil.
    let session = Form::open(new_host(host(), None), tree, None, ROOMY).connect();
    assert_eq!(
        jumps_for(&session, Some(&profile)),
        (JumpSource::Profile, vec![bastion])
    );
}

/// Una contraseña escrita antes de elegir otro método no se lleva: pisaría
/// la buena.
#[test]
fn only_the_secret_of_the_chosen_method_travels() {
    let _serial = serial();
    let mut tree = Tree::default();
    let folder = tree.add_folder(None, "Clientes");
    if let Some(Node::Folder(folder)) = tree.find_mut(folder) {
        folder.defaults.auth = Some(AuthMethod::Password);
    }
    let mut form = Form::open(new_host(host(), Some(folder)), tree, None, ROOMY);
    form.write(PASSWORD_HINT, "la-que-escribo");
    assert_eq!(password_of(&form.connect()), Some("la-que-escribo"));

    // Y después se cambia de idea.
    let with = |form: &mut Form, change: &dyn Fn(&mut Session)| {
        let written = form.editor.session.clone();
        change(&mut form.editor.session);
        form.settle();
        let session = form.connect();
        form.editor.session = written;
        form.settle();
        session
    };
    let folders = with(&mut form, &|s| s.inherit_auth = true);
    assert!(folders.secrets.is_none(), "la de la carpeta");
    assert_eq!(folders.password_key(), format!("{folder}/password"));
    let agent = with(&mut form, &|s| s.auth = AuthMethod::Agent);
    assert!(agent.secrets.is_none(), "el agente");
    let key = with(&mut form, &|s| {
        s.auth = AuthMethod::Key;
        s.key_path = "/claves/prod".into();
    });
    assert!(key.secrets.is_none(), "una clave");
    let credential = with(&mut form, &|s| s.credential = Some(Uuid::new_v4()));
    assert!(credential.secrets.is_none(), "una credencial del baúl");
    let telnet = with(&mut form, &|s| s.protocol = Protocol::Telnet);
    assert!(telnet.secrets.is_none(), "telnet no la usa");

    // La de los demás protocolos con contraseña sí va, aunque el equipo
    // naciera heredando la autenticación de SSH de su carpeta.
    for protocol in [Protocol::Rdp, Protocol::Vnc, Protocol::Ftp] {
        let session = with(&mut form, &|s| {
            s.protocol = protocol;
            s.inherit_auth = true;
        });
        assert_eq!(
            password_of(&session),
            Some("la-que-escribo"),
            "{protocol:?}"
        );
    }
    assert_eq!(password_of(&form.connect()), Some("la-que-escribo"));
}

/// Pega una clave en la ficha, como desde el portapapeles.
fn paste_key(form: &mut Form, text: &str, passphrase: &str) {
    form.click("Pegada en el baúl");
    form.click("🔑 Pegar una clave…");
    form.write("p. ej. clave de producción", "la de prueba");
    form.write("pega aquí el texto de la clave (-----BEGIN …)", text);
    if !passphrase.is_empty() {
        form.write("passphrase de la clave", passphrase);
    }
    form.click("Usar esta clave");
}

/// La clave pegada, su passphrase y el segundo factor también viajan, con el
/// baúl bloqueado, y ninguno sale en un fichero ni en una traza.
#[test]
fn the_pasted_key_and_the_second_factor_travel_in_memory() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let key = keys::generate(
        dir.path(),
        "id",
        KeyAlgorithm::Ed25519,
        "",
        Some("mi-frase"),
    )
    .unwrap();
    let text = std::fs::read_to_string(&key.path).unwrap();
    let session = Session {
        auth: AuthMethod::Key,
        ..host()
    };
    let mut form = Form::open(new_host(session, None), Tree::default(), None, ROOMY);
    paste_key(&mut form, &text, "mi-frase");
    form.write(TOTP_HINT, TOTP_SECRET);
    let session = form.connect();
    let secrets = session.secrets.clone().expect("lo escrito");
    assert_eq!(secrets.private_key.trim(), text.trim());
    assert_eq!(secrets.passphrase, "mi-frase");
    assert!(secrets.password.is_empty());
    let totp = secrets.totp.as_ref().expect("el segundo factor");
    let expected = godremote::totp::Totp::parse(TOTP_SECRET).unwrap();
    assert_eq!(totp.code_at(59), expected.code_at(59));
    assert!(session.totp_autofill);
    // El equipo sigue sin apuntar a ninguna credencial del baúl.
    assert!(session.key_credential.is_none() && session.credential.is_none());

    let body = text.lines().nth(1).unwrap();
    for shown in [
        serde_json::to_string(&session).unwrap(),
        format!("{session:?}"),
    ] {
        for secret in ["mi-frase", TOTP_SECRET, body] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }

    // Sin la casilla de rellenar el código, el segundo factor no va.
    form.click("Rellenar el código solo al conectar");
    let session = form.connect();
    assert!(session.secrets.unwrap().totp.is_none() && !session.totp_autofill);
}

/// Al editar un equipo que ya existe no está: su sesión llevaría el
/// identificador del guardado.
#[test]
fn the_button_is_only_there_when_creating() {
    let _serial = serial();
    let session = host();
    let mut tree = Tree::default();
    tree.upsert_session(None, session.clone());
    let edit = SessionEditor::edit(session.clone(), None);
    let form = Form::open(edit, tree.clone(), None, ROOMY);
    assert!(form.find(SAVE_AND_CONNECT).is_some());
    assert!(form.find(BUTTON).is_none());
    let form = Form::open(new_host(host(), None), tree, None, ROOMY);
    assert!(form.find(SAVE_AND_CONNECT).is_some());
    assert!(form.find(BUTTON).is_some());
}

/// La fila de botones se ve entera, también con la ventana de GodRemote en su
/// tamaño más pequeño: si no cabe en el ancho de la ficha, se parte en dos.
#[test]
fn the_row_of_buttons_fits_in_both_languages() {
    let _serial = serial();
    for lang in [Lang::Es, Lang::En] {
        i18n::set(lang);
        for size in [vec2(760.0, 480.0), vec2(1280.0, 800.0)] {
            let form = Form::open(new_host(host(), None), Tree::default(), None, size);
            let row: Vec<Rect> = [
                SAVE,
                SAVE_AND_CONNECT,
                BUTTON,
                "Cancelar",
                "🩺 Probar conexión…",
            ]
            .iter()
            .map(|text| {
                // (El icono de este último se dibuja aparte.)
                let text = i18n::tr(text).trim_start_matches("🩺 ");
                form.find(text)
                    .unwrap_or_else(|| panic!("no se ve {text:?}: {:?}", form.texts))
            })
            .collect();
            // Uno detrás de otro, como se leen, y en dos filas como mucho.
            let mut lines = 1;
            for pair in row.windows(2) {
                if pair[1].center().y > pair[0].bottom() {
                    lines += 1;
                } else {
                    assert!(
                        pair[1].left() > pair[0].right(),
                        "{lang:?} {size:?} {row:?}"
                    );
                }
            }
            assert!(lines <= 2, "{lang:?} {size:?} {row:?}");
            // El botón no ensancha la ficha: es como la de editar, que no lo
            // lleva.
            let edit = SessionEditor::edit(host(), None);
            let edit = Form::open(edit, Tree::default(), None, size);
            let column = |form: &Form| form.find(i18n::tr("Nombre")).map(|rect| rect.x_range());
            assert!(column(&form).is_some());
            assert_eq!(column(&form), column(&edit), "{lang:?} {size:?}");
        }
    }
    i18n::set(Lang::Es);
}

/// Y conecta: de la ficha a un `sshd` de verdad, con una clave pegada que no
/// está en ningún otro sitio.
#[cfg(unix)]
#[test]
fn it_connects_to_a_real_server() {
    use common::{answers, find_program, is_root, prompter, start_sshd};
    use godremote::ssh::{self, Credentials};

    let _serial = serial();
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: las pruebas de este fichero van de una en una.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", Some("frase")).unwrap();
    let text = std::fs::read_to_string(&key.path).unwrap();
    let authorized = dir.path().join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let (_sshd, port, _log) = start_sshd(dir.path(), &authorized, "");
    let user = std::process::Command::new("id")
        .arg("-un")
        .output()
        .unwrap();

    // El usuario lo pone la carpeta.
    let mut tree = Tree::default();
    let folder = tree.add_folder(None, "Pruebas");
    if let Some(Node::Folder(folder)) = tree.find_mut(folder) {
        folder.defaults.username = String::from_utf8_lossy(&user.stdout).trim().to_string();
    }
    let session = Session {
        host: "127.0.0.1".into(),
        port,
        auth: AuthMethod::Key,
        ..Default::default()
    };
    let mut form = Form::open(new_host(session, Some(folder)), tree, None, ROOMY);
    paste_key(&mut form, &text, "frase");
    let session = form.connect();

    let secrets = session.secrets.clone().expect("la clave pegada");
    let creds = Credentials {
        private_key: Some(secrets.private_key.clone()),
        passphrase: Some(secrets.passphrase.clone()),
        ..Default::default()
    };
    let asked = answers(true, &[]);
    let connected = tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(ssh::connect(
            &session,
            creds,
            &prompter(asked.clone()),
            &|_| {},
        ))
        .unwrap_or_else(|e| panic!("conexión temporal: {e:#}"));
    assert_eq!((asked.hosts(), asked.secrets_asked()), (1, 0));
    assert!(connected.to_save.is_empty());
}
