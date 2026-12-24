//! Los ficheros que se abren **como root** desde un explorador con el modo sudo
//! encendido (editarlos, seguirlos, compararlos), contra un `sshd` real de
//! OpenSSH.
//!
//! Se entra con un usuario de usar y tirar que no puede tocarlos, y delante del
//! servidor hay un repetidor que corta la conexión cuando se le dice. Las
//! últimas pruebas lo hacen todo desde la aplicación entera, sin ventana.
//!
//! Se omiten si no se ejecuta como root o si faltan `sshd`, `sudo`, `useradd` o
//! el `sftp-server` de OpenSSH. El «servidor» es esta misma máquina: lo que ha
//! pasado se comprueba en el disco.
#![cfg(unix)]

#[path = "common/app.rs"]
mod app;
mod common;
#[path = "common/sudo_user.rs"]
mod sudo_user;

use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use app::{Relay, Screen, fill_profile, folder, save_tabs};
use common::{Answers, Killed, answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Node, Session, Tree};
use godremote::remote_edit::{
    self, EditClient, EditCmd, EditEvent, EditSource, Failure, Loaded, Stamp,
};
use godremote::sftp::follow::{self, FollowClient, FollowEvent};
use godremote::sftp::root::{PaneLink, RootAccess};
use godremote::sftp::{self, SftpClient, SftpCmd, SftpEvent, SftpSource};
use godremote::ssh::{Credentials, Endpoint};
use sudo_user::{PASSWORD, TestUser, sftp_server};

/// Cada prueba arranca su `sshd` y fija variables de entorno: van de una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const TURNED_OFF: &str = "Se ha apagado el modo sudo del explorador";
const CUT: &str = "Se ha perdido la conexión";

struct Env {
    rt: tokio::runtime::Runtime,
    endpoint: Endpoint,
    relay: Relay,
    user: TestUser,
    /// Una carpeta en la que, como en `/etc`, solo puede escribir root.
    etc: tempfile::TempDir,
    dir: tempfile::TempDir,
    _sshd: Killed,
    _serial: MutexGuard<'static, ()>,
}

impl Env {
    /// Con un usuario que puede usar sudo, escribiendo su contraseña o sin
    /// ella. `None` (y la prueba se omite) si al entorno le falta algo.
    fn start(password: bool) -> Option<Self> {
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        if !is_root() || find_program("sshd").is_none() || find_program("sudo").is_none() {
            eprintln!("OMITIDA: hacen falta sshd, sudo y ejecutar como root");
            return None;
        }
        let Some(server) = sftp_server() else {
            eprintln!("OMITIDA: no hay sftp-server de OpenSSH en este equipo");
            return None;
        };
        let Some(user) = TestUser::create("grraiz") else {
            eprintln!("OMITIDA: no se ha podido crear un usuario de prueba");
            return None;
        };
        user.allow_sudo(password);
        let dir = tempfile::tempdir().unwrap();
        let etc = tempfile::tempdir_in("/var/lib").unwrap();
        for folder in [&dir, &etc] {
            chmod(folder.path(), 0o755);
        }
        // SAFETY: las pruebas van de una en una y esta aún no ha creado hilos.
        unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
        godremote::i18n::set(godremote::i18n::Lang::Es);
        let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
        let authorized = dir.path().join("authorized_keys");
        std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
        chmod(&authorized, 0o644);
        let subsystem = format!("Subsystem sftp {server}");
        let (sshd, port, _log) = start_sshd(dir.path(), &authorized, &subsystem);
        let relay = Relay::start(port);
        let host_key = std::fs::read_to_string(dir.path().join("host_key.pub")).unwrap();
        let host_key: Vec<&str> = host_key.split_whitespace().take(2).collect();
        let known = format!("[127.0.0.1]:{} {}\n", relay.port, host_key.join(" "));
        std::fs::write(dir.path().join("known_hosts"), known).unwrap();
        let session = Session {
            name: "web-01".into(),
            host: "127.0.0.1".into(),
            port: relay.port,
            username: user.name.clone(),
            auth: AuthMethod::Key,
            key_path: key.path.display().to_string(),
            ..Default::default()
        };
        Some(Self {
            rt: tokio::runtime::Runtime::new().unwrap(),
            endpoint: Endpoint::direct(session, Credentials::default()),
            relay,
            user,
            etc,
            dir,
            _sshd: sshd,
            _serial: serial,
        })
    }

    /// Un fichero de root en la carpeta de root.
    fn file(&self, name: &str, content: &str, mode: u32) -> PathBuf {
        let path = self.etc.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        chmod(&path, mode);
        path
    }

    /// Un explorador conectado, con el modo sudo apagado. `secrets` es lo que
    /// se irá contestando, por orden, a lo que pregunte cualquiera.
    fn explorer(&self, secrets: &[&str]) -> Explorer {
        let answers = answers(true, secrets);
        let client = sftp::spawn(
            self.rt.handle(),
            SftpSource::Connect(Box::new(self.endpoint.clone())),
            prompter(answers.clone()),
        );
        wait(&client, |ev| {
            matches!(ev, SftpEvent::Ready { .. }).then_some(())
        });
        Explorer {
            client,
            link: PaneLink::default(),
            answers,
        }
    }

    fn access(&self, from: &Explorer, path: &Path) -> RootAccess {
        RootAccess::new(
            from.link.clone(),
            Some(Box::new(self.endpoint.clone())),
            path.display().to_string(),
            "web-01".into(),
        )
    }

    /// El editor de `path`, como root o como el usuario.
    fn editor(&self, from: &Explorer, path: &Path, as_root: bool) -> Editor {
        let source = EditSource {
            endpoint: Some(Box::new(self.endpoint.clone())),
            root: as_root.then(|| self.access(from, path)),
            ..Default::default()
        };
        let path = path.display().to_string();
        let prompter = prompter(from.answers.clone());
        Editor {
            client: remote_edit::spawn(self.rt.handle(), path, source, prompter),
            next: 0,
            stamp: None,
            told: vec![],
        }
    }

    /// La aplicación entera, con el equipo «web-01» y esas pestañas de la
    /// última vez.
    fn app(&self, tabs: serde_json::Value) -> Screen {
        let session = self.endpoint.session.clone();
        let tree = Tree {
            nodes: vec![Node::Session(session)],
        };
        fill_profile(self.dir.path(), &tree);
        save_tabs(self.dir.path(), tabs);
        Screen::open(self.dir.path())
    }

    fn id(&self) -> uuid::Uuid {
        self.endpoint.session.id
    }

    /// La tarea que sigue `path` como root.
    fn follow(&self, from: &Explorer, path: &Path) -> FollowClient {
        let access = self.access(from, path);
        let prompter = prompter(from.answers.clone());
        let source = follow::RootSource::new(path.display().to_string(), access, prompter);
        follow::spawn(self.rt.handle(), source, 4096, Arc::new(|| {}))
    }
}

fn chmod(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

/// Dueño, grupo y permisos.
fn owner_and_mode(path: &Path) -> (u32, u32, u32) {
    let meta = std::fs::symlink_metadata(path).unwrap();
    (meta.uid(), meta.gid(), meta.mode() & 0o7777)
}

fn leftovers(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir).unwrap().flatten();
    let names = entries.map(|e| e.file_name().to_string_lossy().into_owned());
    names
        .filter(|name| name.contains("godremote-tmp"))
        .collect()
}

/// Pone a un fichero atributos que SFTP no sabe copiar, y devuelve los que
/// tiene. (Con Python porque la biblioteca de Rust no los toca; sin él, o donde
/// el disco no los admita, no se comprueban.)
fn attributes(path: &Path, set: bool) -> Vec<String> {
    attributes_after(path, if set { "pon" } else { "ver" })
}

/// Lo mismo tras hacer con ellos lo que diga `what`: `pon`, `ver` o, con una
/// carpeta, `reparte` (una ACL de las que hereda lo que se cree dentro).
fn attributes_after(path: &Path, what: &str) -> Vec<String> {
    const SCRIPT: &str = r#"
import os, struct, sys
path, what = sys.argv[1:]
who = 0xFFFFFFFF
def acl(user):
    return struct.pack("<I", 2) + b"".join(
        struct.pack("<HHI", *entry)
        for entry in [(1, 6, who), (2, 4, user), (4, 4, who), (16, 4, who), (32, 0, who)]
    )
for name, value in {
    "ver": [],
    "pon": [
        ("user.prueba", b"valor"),
        ("security.selinux", b"system_u:object_r:shadow_t:s0\0"),
        ("system.posix_acl_access", acl(1234)),
    ],
    "reparte": [("system.posix_acl_default", acl(4321))],
}[what]:
    try:
        os.setxattr(path, name, value)
    except OSError:
        pass
for name in sorted(os.listxattr(path)):
    print(name, os.getxattr(path, name).hex())
"#;
    let Some(python) = find_program("python3") else {
        return vec![];
    };
    let out = std::process::Command::new(python)
        .args(["-I", "-c", SCRIPT])
        .arg(path)
        .arg(what)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().map(String::from).collect()
}

fn wait<T>(client: &SftpClient, mut pick: impl FnMut(SftpEvent) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match client.events.recv_timeout(left) {
            Ok(ev) => {
                if let Some(v) = pick(ev) {
                    return v;
                }
            }
            Err(_) => panic!("tiempo de espera agotado en el explorador"),
        }
    }
}

/// El explorador desde el que se abren los ficheros.
struct Explorer {
    client: SftpClient,
    link: PaneLink,
    answers: Arc<Answers>,
}

impl Explorer {
    /// Enciende o apaga el modo sudo, como su botón.
    fn sudo(&self, on: bool) {
        let host = "web-01".to_string();
        self.client.cmd.send(SftpCmd::Sudo { on, host }).unwrap();
        wait(&self.client, |ev| match ev {
            SftpEvent::Sudo { on: got, error } => {
                assert_eq!((got, error), (on, None));
                Some(())
            }
            _ => None,
        });
        if on {
            self.link.renew(&self.client);
        }
    }

    /// Cuántas veces se ha preguntado algo.
    fn asked(&self) -> usize {
        self.answers.secrets_asked()
    }

    fn last_question(&self) -> String {
        let messages = self.answers.messages.lock().unwrap();
        messages.last().cloned().unwrap_or_default()
    }
}

struct Editor {
    client: EditClient,
    next: u64,
    stamp: Option<Stamp>,
    /// Lo que ha dicho de los guardados que han ido bien.
    told: Vec<String>,
}

impl Editor {
    fn wait(&mut self) -> EditEvent {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.client.events.recv_timeout(left) {
                Ok(EditEvent::Status(_) | EditEvent::SaveSecrets(_)) => {}
                Ok(EditEvent::Notice(text)) => self.told.push(text),
                Ok(event) => return event,
                Err(_) => panic!("tiempo de espera agotado en el editor"),
            }
        }
    }

    fn load(&mut self) -> Result<Loaded, Failure> {
        self.client.cmd.send(EditCmd::Load).unwrap();
        match self.wait() {
            EditEvent::Loaded(loaded) => {
                self.stamp = Some(loaded.stamp);
                Ok(*loaded)
            }
            EditEvent::LoadFailed(failure) => Err(failure),
            _ => panic!("respuesta inesperada a la carga"),
        }
    }

    /// Guarda y devuelve lo que contesta.
    fn send(&mut self, text: &str) -> EditEvent {
        self.next += 1;
        let save = EditCmd::Save {
            id: self.next,
            data: text.as_bytes().to_vec(),
            expected: self.stamp,
            overwrite: false,
        };
        self.client.cmd.send(save).unwrap();
        let event = self.wait();
        if let EditEvent::Saved { stamp, .. } = &event {
            self.stamp = Some(*stamp);
        }
        event
    }

    /// Guarda, sustituyendo el fichero por uno nuevo.
    fn save(&mut self, text: &str) -> Result<(), Failure> {
        match self.send(text) {
            EditEvent::Saved { in_place, .. } => {
                assert_eq!(in_place, None);
                Ok(())
            }
            EditEvent::SaveFailed { failure, .. } => Err(failure),
            EditEvent::Changed { remote, .. } => panic!("ha cambiado en el servidor: {remote:?}"),
            _ => panic!("respuesta inesperada al guardado"),
        }
    }

    /// Espera a que diga que se ha quedado sin la sesión de root.
    fn lost(&mut self) -> String {
        match self.wait() {
            EditEvent::RootLost(why) => why,
            _ => panic!("se esperaba que dijera que se ha perdido la sesión de root"),
        }
    }
}

/// Un fichero que el usuario no puede ni leer se lee y se guarda, y sigue siendo
/// de quien era, con sus permisos y sus atributos.
#[test]
fn a_root_file_is_saved_with_everything_it_had() {
    let Some(env) = Env::start(false) else {
        return;
    };
    let secret = env.file("app/secreto.conf", "clave = vieja\n", 0o640);
    std::os::unix::fs::chown(&secret, Some(0), Some(4321)).unwrap();
    let kept = attributes(&secret, true);
    let before = std::fs::metadata(&secret).unwrap();
    let explorer = env.explorer(&[]);

    // Con el modo apagado, el error de siempre: nada se eleva por su cuenta.
    let mut plain = env.editor(&explorer, &secret, false);
    let failure = plain.load().expect_err("no debería poder leerlo");
    assert!(failure.message.contains("ermiso"), "{failure:?}");
    assert!(!failure.connection);
    // Uno que sí puede leer, no lo puede guardar.
    let public = env.file("app/publico.conf", "a = 1\n", 0o644);
    let mut plain = env.editor(&explorer, &public, false);
    plain.load().unwrap();
    let failure = plain.save("a = 2\n").expect_err("no debería poder guardar");
    assert!(failure.message.contains("no tienes permiso"), "{failure:?}");
    assert_eq!(read(&public), "a = 1\n");

    explorer.sudo(true);
    let connections = env.relay.connections();
    let mut editor = env.editor(&explorer, &secret, true);
    assert_eq!(editor.load().unwrap().text, "clave = vieja\n");
    editor.save("clave = nueva\nmás = sí\n").unwrap();
    assert_eq!(read(&secret), "clave = nueva\nmás = sí\n");
    assert_eq!(owner_and_mode(&secret), (0, 4321, 0o640));
    assert_eq!(attributes(&secret, false), kept);
    // Es otro fichero, puesto en el sitio del viejo de una vez, y no una copia
    // con la fecha del viejo.
    let after = std::fs::metadata(&secret).unwrap();
    assert_ne!(after.ino(), before.ino());
    assert!(after.modified().unwrap() > before.modified().unwrap());
    assert!(leftovers(secret.parent().unwrap()).is_empty());
    assert_eq!(editor.told, [""; 0]);
    // Y otra vez, con lo que ya sabe.
    editor.save("clave = otra\n").unwrap();
    assert_eq!(read(&secret), "clave = otra\n");
    // Todo por la conexión del explorador, y sin preguntar nada.
    assert_eq!(env.relay.connections(), connections);
    assert_eq!(explorer.asked(), 0);

    // Si lo cambia otro entretanto, se dice y no se pisa.
    std::fs::write(&secret, "lo ha tocado otro\n").unwrap();
    assert!(matches!(
        editor.send("lo mío\n"),
        EditEvent::Changed {
            remote: Some(_),
            ..
        }
    ));
    assert_eq!(read(&secret), "lo ha tocado otro\n");
}

/// Se escribe en el destino del enlace, que sigue siéndolo; y si la ruta pasa a
/// ser un enlace a otra parte, no se escribe en ninguna.
#[test]
fn a_link_is_still_a_link() {
    let Some(env) = Env::start(false) else {
        return;
    };
    let real = env.file("disponibles/web.conf", "puerto = 80\n", 0o600);
    let link = env.etc.path().join("activos.conf");
    std::os::unix::fs::symlink("disponibles/web.conf", &link).unwrap();
    let explorer = env.explorer(&[]);
    explorer.sudo(true);
    let mut editor = env.editor(&explorer, &link, true);
    let loaded = editor.load().unwrap();
    assert_eq!(loaded.path, real.display().to_string());
    editor.save("puerto = 443\n").unwrap();
    assert_eq!(
        std::fs::read_link(&link).unwrap(),
        Path::new("disponibles/web.conf")
    );
    assert_eq!(read(&real), "puerto = 443\n");
    assert_eq!(owner_and_mode(&real), (0, 0, 0o600));

    let other = env.file("otro.conf", "puerto = 443\n", 0o600);
    std::fs::remove_file(&real).unwrap();
    std::os::unix::fs::symlink(&other, &real).unwrap();
    let failure = editor.save("lo mío\n").unwrap_err();
    assert!(failure.message.contains("es un enlace a"), "{failure:?}");
    assert_eq!(read(&other), "puerto = 443\n");
    assert!(std::fs::symlink_metadata(&real).unwrap().is_symlink());
}

/// Donde puede escribir alguien más que root no se copian los atributos (podría
/// aprovecharlo), pero el fichero se guarda igual, con su dueño y sus permisos.
#[test]
fn a_file_in_someone_elses_folder_is_saved_too() {
    let Some(env) = Env::start(false) else {
        return;
    };
    let folder = env.user.home.join("compartido");
    std::fs::create_dir(&folder).unwrap();
    std::os::unix::fs::chown(&folder, Some(1234), Some(1234)).unwrap();
    let file = folder.join("de-root.conf");
    std::fs::write(&file, "a = 1\n").unwrap();
    chmod(&file, 0o600);
    let own = attributes(&file, true);
    let before = owner_and_mode(&file);
    // (Lo que se cree en la carpeta sí hereda lo que ella reparta, como pasa
    // con el `/home` de las máquinas del CI.)
    attributes_after(&folder, "reparte");
    let explorer = env.explorer(&[]);
    explorer.sudo(true);
    let mut editor = env.editor(&explorer, &file, true);
    editor.load().unwrap();
    editor.save("a = 2\n").unwrap();
    assert_eq!(read(&file), "a = 2\n");
    assert_eq!(owner_and_mode(&file), before);
    let after = attributes(&file, false);
    assert!(after.iter().all(|a| !own.contains(a)), "{after:?}");
}

/// Hay reglas de sudo que piden la contraseña para unas órdenes y no para `sh`,
/// que es con lo que se copian los atributos: la que se le manda no la lee nadie,
/// y no puede acabar tomada por una ruta.
#[test]
fn a_password_that_the_shell_does_not_need_is_not_taken_for_a_path() {
    let Some(env) = Env::start(true) else {
        return;
    };
    env.user.sudo_rules(&[
        "ALL=(ALL:ALL) ALL",
        "ALL=(ALL:ALL) NOPASSWD: /bin/sh, /usr/bin/sh",
    ]);
    let file = env.file("uno.conf", "uno\n", 0o640);
    let kept = attributes(&file, true);
    let explorer = env.explorer(&[PASSWORD]);
    explorer.sudo(true);
    let mut editor = env.editor(&explorer, &file, true);
    editor.load().unwrap();
    for text in ["guardado\n", "guardado otra vez\n"] {
        editor.save(text).unwrap();
        assert_eq!(read(&file), text);
        assert_eq!(attributes(&file, false), kept);
    }
    assert_eq!(editor.told, [""; 0]);
    assert_eq!(explorer.asked(), 1);
}

/// La contraseña se escribe al encender el modo y no se vuelve a pedir mientras
/// siga encendido. Apagado, guardar la pide una vez, diciendo para qué fichero;
/// si no vale, no se insiste.
#[test]
fn the_password_is_asked_once_while_the_mode_is_on() {
    let Some(env) = Env::start(true) else {
        return;
    };
    let first = env.file("uno.conf", "uno\n", 0o600);
    let second = env.file("dos.conf", "dos\n", 0o640);
    let kept = attributes(&second, true);
    let explorer = env.explorer(&[PASSWORD, PASSWORD, "esta-no-es"]);
    explorer.sudo(true);
    let mut editors = [&first, &second].map(|path| {
        let mut editor = env.editor(&explorer, path, true);
        editor.load().unwrap();
        editor.save("guardado\n").unwrap();
        editor.save("guardado otra vez\n").unwrap();
        assert_eq!(read(path), "guardado otra vez\n");
        editor
    });
    assert_eq!(attributes(&second, false), kept);
    let follow = env.follow(&explorer, &first);
    expect(&follow, "guardado otra vez");
    assert_eq!(explorer.asked(), 1, "solo al encender el modo");

    explorer.sudo(false);
    for editor in &mut editors {
        assert_eq!(editor.lost(), TURNED_OFF);
    }
    assert_eq!(over(&follow).as_deref(), Some(TURNED_OFF));
    assert_eq!(explorer.asked(), 1, "sin sudo no se eleva nada solo");

    let [mut editor, mut other] = editors;
    editor.save("con el modo apagado\n").unwrap();
    assert_eq!(read(&first), "con el modo apagado\n");
    assert_eq!(explorer.asked(), 2);
    let question = explorer.last_question();
    assert!(
        question.contains(&first.display().to_string()) && question.contains("web-01"),
        "{question}"
    );
    editor.save("y otra\n").unwrap();
    assert_eq!(explorer.asked(), 2, "su sesión de root sigue abierta");
    assert_eq!(env.relay.connections(), 1, "por la conexión del explorador");

    // La que no vale: se dice, no se repite y el fichero sigue como estaba.
    let failure = other.save("no\n").unwrap_err();
    assert!(
        failure.message.contains("La contraseña de sudo no vale") && !failure.connection,
        "{failure:?}"
    );
    assert_eq!(explorer.asked(), 3);
    // Y si se cancela la pregunta, tampoco.
    let failure = other.save("no\n").unwrap_err();
    assert!(
        failure.message.contains("Cancelado") && !failure.connection,
        "{failure:?}"
    );
    assert_eq!(explorer.asked(), 4);
    assert_eq!(read(&second), "guardado otra vez\n");

    // Con el modo otra vez encendido no hace falta preguntar por el fichero.
    explorer
        .answers
        .secrets
        .lock()
        .unwrap()
        .push(PASSWORD.into());
    explorer.sudo(true);
    other.save("de vuelta\n").unwrap();
    assert_eq!(read(&second), "de vuelta\n");
    assert_eq!(explorer.asked(), 5);
}

/// La conexión se corta, con el fichero abierto y a mitad de guardarlo: se dice,
/// el del servidor queda entero y guardar otra vez vuelve a elevarse.
#[test]
fn a_cut_loses_nothing() {
    let Some(env) = Env::start(true) else {
        return;
    };
    let file = env.file("grande.conf", "la de antes\n", 0o600);
    let explorer = env.explorer(&[PASSWORD, PASSWORD, PASSWORD]);
    explorer.sudo(true);
    let mut editor = env.editor(&explorer, &file, true);
    editor.load().unwrap();
    env.relay.cut(false);
    assert_eq!(editor.lost(), CUT);
    assert_eq!(explorer.asked(), 1, "sola no se eleva");
    editor.save("después del corte\n").unwrap();
    assert_eq!(read(&file), "después del corte\n");
    assert_eq!(explorer.asked(), 2);
    assert!(explorer.last_question().contains("grande.conf"));

    let big = "una línea cualquiera\n".repeat(200_000);
    env.relay.cut_after(1_500_000);
    let failure = editor.save(&big).unwrap_err();
    assert!(failure.connection && failure.message == CUT, "{failure:?}");
    assert_eq!(read(&file), "después del corte\n", "nunca a medias");
    assert_eq!(explorer.asked(), 2);
    editor.save(&big).unwrap();
    assert!(read(&file) == big);
    assert_eq!(owner_and_mode(&file), (0, 0, 0o600));
    assert_eq!(explorer.asked(), 3);
}

/// Cerrar el explorador no deja a medias lo que se abrió desde él.
#[test]
fn closing_the_explorer_keeps_its_files_open() {
    let Some(env) = Env::start(false) else {
        return;
    };
    let file = env.file("uno.conf", "uno\n", 0o600);
    let explorer = env.explorer(&[]);
    explorer.sudo(true);
    let mut editor = env.editor(&explorer, &file, true);
    editor.load().unwrap();
    drop(explorer.client);
    std::thread::sleep(Duration::from_secs(1));
    editor.save("dos\n").unwrap();
    assert_eq!(read(&file), "dos\n");
    assert_eq!(env.relay.connections(), 1);
}

/// Lo que se va recibiendo de un fichero seguido, hasta que salga `text`.
fn expect(client: &FollowClient, text: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut seen = String::new();
    while !seen.contains(text) {
        let left = deadline.saturating_duration_since(Instant::now());
        match client.events.recv_timeout(left) {
            Ok(FollowEvent::Text(got)) => seen.push_str(&got),
            Ok(FollowEvent::Closed(why)) => panic!("se ha dejado de seguir: {why:?}"),
            Ok(_) => {}
            Err(_) => panic!("no ha llegado {text:?}: {seen:?}"),
        }
    }
}

/// Espera a que se deje de seguir, y devuelve por qué.
fn over(client: &FollowClient) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match client.events.recv_timeout(left) {
            Ok(FollowEvent::Closed(why)) => return why,
            Ok(_) => {}
            Err(_) => panic!("se sigue siguiendo"),
        }
    }
}

/// Un registro que solo lee root se sigue, también cuando lo rotan; tras un
/// corte se dice y no vuelve solo.
#[test]
fn a_log_only_root_can_read_is_followed() {
    let Some(env) = Env::start(true) else {
        return;
    };
    let log = env.file("log/auth.log", "primera\n", 0o600);
    let append = |text: &str| {
        let mut file = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    };
    let explorer = env.explorer(&[PASSWORD]);
    explorer.sudo(true);
    let follow = env.follow(&explorer, &log);
    expect(&follow, "primera");
    append("segunda\n");
    expect(&follow, "segunda");
    std::fs::rename(&log, log.with_extension("1")).unwrap();
    env.file("log/auth.log", "nuevo\n", 0o600);
    expect(&follow, "nuevo");
    assert_eq!(explorer.asked(), 1);

    let connections = env.relay.connections();
    env.relay.cut(false);
    assert_eq!(over(&follow).as_deref(), Some(CUT));
    append("mientras tanto\n");
    std::thread::sleep(Duration::from_secs(3));
    assert!(follow.events.try_recv().is_err());
    assert_eq!(explorer.asked(), 1);
    assert_eq!(env.relay.connections(), connections);
}

// --- Desde la aplicación ----------------------------------------------------------

const MARK: &str = "⚠ como root";
const QUESTION: &str = "sudo pide la contraseña";

/// Enciende el modo sudo del explorador que se ve, con la contraseña.
fn elevate(s: &mut Screen) {
    s.click("sudo");
    s.wait("la contraseña de sudo", |s| s.sees(QUESTION));
    s.enter(PASSWORD);
    s.wait("el modo sudo", |s| s.sees("⚠ con sudo"));
}

/// Con el modo sudo encendido, lo que se abre desde el explorador va como root y
/// lo dice siempre; con él apagado, todo es como siempre.
#[test]
fn what_is_opened_from_a_sudo_panel_says_so() {
    let Some(env) = Env::start(true) else {
        return;
    };
    let conf = env.file("app.conf", "clave = vieja\n", 0o600);
    let mine = folder(env.dir.path(), "perfil/personal/proyecto", &[]);
    std::fs::write(mine.join("app.conf"), "clave = mía\n").unwrap();
    let mut s = env.app(serde_json::json!([{
        "sesion": env.id(), "tipo": "sftp",
        "ruta": env.etc.path(), "carpeta_local": "~/proyecto",
    }]));
    let explorer = "📂 web-01 (SFTP)";
    s.wait("la carpeta", |s| {
        s.sees("⬅ Descargar") && s.sees("app.conf")
    });

    s.right_click("📄 app.conf");
    s.click("📝 Editar aquí");
    s.wait("el error de siempre", |s| s.sees("No se pudo abrir"));
    assert!(!s.sees("root"), "{:?}", s.all_texts());
    s.click(explorer);
    elevate(&mut s);

    // (La pestaña del usuario se queda donde estaba: esta es otra.)
    s.right_click("📄 app.conf");
    s.click("📝 Editar aquí");
    s.wait("el fichero", |s| s.sees("clave = vieja"));
    assert!(s.sees(MARK) && s.sees("⚠ root 📝 app.conf · web-01"));
    s.key(egui::Key::A, egui::Modifiers::COMMAND);
    s.frame_with(|i| i.events.push(egui::Event::Text("clave = nueva\n".into())));
    s.wait("los cambios", |s| s.sees("⚠ root 📝 • app.conf"));
    s.click("💾 Guardar");
    s.wait("el guardado", |s| s.sees("Guardado a las"));
    assert_eq!(read(&conf), "clave = nueva\n");
    assert_eq!(owner_and_mode(&conf), (0, 0, 0o600));

    s.click(explorer);
    s.right_click("📄 app.conf");
    s.click("📜 Seguir");
    s.wait("el fichero seguido", |s| s.sees("clave = nueva"));
    assert!(s.sees(MARK) && s.sees("⚠ root 📜 app.conf · web-01"));

    s.click(explorer);
    s.right_click("📄 app.conf");
    s.click("🔍 Comparar con el otro panel…");
    s.wait("los dos ficheros", |s| {
        s.sees("clave = nueva") && s.sees("clave = mía")
    });
    let marks = s.all_texts().iter().filter(|t| **t == MARK).count();
    assert_eq!(marks, 1, "solo uno de los dos lados es de root");
    assert!(s.sees("⚠ root 🔍"));
    s.click("➡ Copiar el fichero entero a la derecha");
    s.wait("la copia", |s| s.sees("Copiado."));
    assert_eq!(read(&conf), "clave = mía\n");
    assert_eq!(owner_and_mode(&conf), (0, 0, 0o600));
    assert!(!s.sees(QUESTION));

    // Con el modo apagado se avisa, y lo escrito sigue ahí.
    s.click(explorer);
    s.click("⚠ sudo");
    s.click("⚠ root 📝 app.conf");
    s.wait("el aviso", |s| {
        s.sees("Se ha apagado el modo sudo del explorador")
    });
    assert!(s.sees("clave = nueva") && s.sees(MARK));
    s.click("⚠ root 📜 app.conf");
    s.wait("el aviso", |s| {
        s.sees("Se ha dejado de seguir: Se ha apagado el modo sudo del explorador")
    });
    assert!(s.sees("▶ Seguir como root") && !s.sees(QUESTION));
}

/// Un corte con cambios sin guardar: no se pierden, se dice, y al guardar se
/// pregunta otra vez, por la conexión del explorador que ha vuelto.
#[test]
fn unsaved_changes_survive_a_cut() {
    let Some(env) = Env::start(true) else {
        return;
    };
    let conf = env.file("app.conf", "clave = vieja\n", 0o600);
    let mut s = env.app(serde_json::json!([
        { "sesion": env.id(), "tipo": "sftp", "ruta": env.etc.path() }
    ]));
    s.wait("la carpeta", |s| {
        s.sees("⬅ Descargar") && s.sees("app.conf")
    });
    elevate(&mut s);
    s.right_click("📄 app.conf");
    s.click("📝 Editar aquí");
    s.wait("el fichero", |s| s.sees("clave = vieja"));
    s.key(egui::Key::A, egui::Modifiers::COMMAND);
    s.frame_with(|i| i.events.push(egui::Event::Text("clave = nueva\n".into())));
    env.relay.cut(false);
    s.wait("el aviso", |s| s.sees("Se ha perdido la conexión"));
    assert!(s.sees("Lo que hayas escrito sigue aquí") && s.sees("clave = nueva"));
    s.click("📂 web-01 (SFTP)");
    s.connected("app.conf");
    assert_eq!(env.relay.connections(), 2);
    assert!(!s.sees(QUESTION), "nada se eleva por su cuenta");

    s.click("⚠ root 📝 • app.conf");
    s.click("💾 Guardar");
    let named = format!("como root {}, en web-01", conf.display());
    s.wait("la pregunta", |s| s.sees(&named));
    s.enter("esta-no-es");
    s.wait("el error", |s| {
        s.sees("No se pudo guardar: La contraseña de sudo no vale")
    });
    s.never("no insiste", Duration::from_secs(1), |s| s.sees(QUESTION));
    assert_eq!(read(&conf), "clave = vieja\n");
    s.click("⟳ Reintentar");
    s.wait("la pregunta", |s| s.sees(&named));
    s.enter(PASSWORD);
    s.wait("el guardado", |s| s.sees("Guardado a las"));
    assert_eq!(read(&conf), "clave = nueva\n");
    assert_eq!(env.relay.connections(), 2);
}

/// La pestaña de un fichero que se seguía como root vuelve, parada: hasta que se
/// pide no se conecta ni se pregunta nada.
#[test]
fn a_followed_root_file_comes_back_waiting() {
    let Some(env) = Env::start(true) else {
        return;
    };
    let log = env.file("auth.log", "una línea\n", 0o600);
    let tabs = serde_json::json!([{
        "sesion": env.id(), "tipo": "seguir", "ruta": log, "como_root": true,
    }]);
    let mut s = env.app(tabs.clone());
    s.wait("la pestaña", |s| s.sees("⚠ root 📜 auth.log · web-01"));
    s.never("no se ha pedido", Duration::from_secs(2), |s| {
        s.sees(QUESTION) || s.sees("una línea")
    });
    assert!(s.sees(MARK) && s.sees("eso no se reabre solo"));
    assert_eq!(env.relay.connections(), 0);
    assert_eq!(s.saved(), tabs);
    s.click("▶ Seguir como root");
    s.wait("la pregunta", |s| s.sees(QUESTION));
    s.enter(PASSWORD);
    s.wait("el fichero", |s| s.sees("una línea"));
    assert!(s.sees("✖ Dejar de seguir"));
    assert_eq!(s.saved(), tabs);
}
