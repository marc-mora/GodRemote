//! Editor de ficheros remotos contra un `sshd` real de OpenSSH: cargar,
//! guardar y releer; permisos y dueño; finales de línea y BOM; rechazo de lo
//! que no es texto o no cabe; cambios en el servidor entre cargar y guardar;
//! guardado cuando no se puede sustituir el fichero; y conexión prestada por
//! otra pestaña o propia.
//!
//! Se omiten si no hay `sshd` instalado o no se ejecutan como root. El
//! «servidor» es esta misma máquina: lo remoto se comprueba en el disco.
#![cfg(unix)]

mod common;

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, UNIX_EPOCH};

use common::{Killed, answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::remote_edit::{
    self, EditClient, EditCmd, EditEvent, EditSource, Failure, LineEnding, Loaded, MAX_FILE_SIZE,
    Stamp,
};
use godremote::sftp::{self, SftpCmd, SftpEvent, SftpSource};
use godremote::ssh::{self, Credentials, Endpoint, SshHandle};

/// Cada prueba arranca su `sshd` y fija `GODREMOTE_KNOWN_HOSTS`: van de
/// una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const SFTP_SERVERS: [&str; 3] = [
    "/usr/lib/openssh/sftp-server",
    "/usr/libexec/openssh/sftp-server",
    "/usr/libexec/sftp-server",
];

/// Un `sshd` de usar y tirar y cómo conectar con él.
struct Env {
    rt: tokio::runtime::Runtime,
    endpoint: Endpoint,
    log: PathBuf,
    _sshd: Killed,
    dir: tempfile::TempDir,
    _serial: MutexGuard<'static, ()>,
}

impl Env {
    /// `None` (y la prueba se omite) si no se puede arrancar un `sshd`.
    /// `subsystem` es la línea `Subsystem sftp …` (vacía: el `sftp-server`
    /// del sistema) y `user`, con quién se entra (vacío: el actual).
    fn start(subsystem: &str, user: &str) -> Option<Self> {
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        if find_program("sshd").is_none() || !is_root() {
            eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
            return None;
        }
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: las pruebas van de una en una y esta aún no ha creado hilos.
        unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
        let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
        let authorized = dir.path().join("authorized_keys");
        std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
        let subsystem = if subsystem.is_empty() {
            let server = SFTP_SERVERS
                .into_iter()
                .find(|p| Path::new(p).exists())
                .unwrap_or("internal-sftp");
            format!("Subsystem sftp {server}")
        } else {
            subsystem.to_string()
        };
        let (sshd, port, log) = start_sshd(dir.path(), &authorized, &format!("{subsystem}\n"));
        let username = if user.is_empty() {
            let out = std::process::Command::new("id")
                .arg("-un")
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        } else {
            user.to_string()
        };
        let session = Session {
            name: "editor".into(),
            host: "127.0.0.1".into(),
            port,
            username,
            auth: AuthMethod::Key,
            key_path: key.path.display().to_string(),
            ..Default::default()
        };
        Some(Self {
            rt: tokio::runtime::Runtime::new().unwrap(),
            endpoint: Endpoint::direct(session, Credentials::default()),
            log,
            _sshd: sshd,
            dir,
            _serial: serial,
        })
    }

    /// Fichero nuevo en la carpeta de la prueba.
    fn file(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.dir.path().join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, content).unwrap();
        path
    }

    /// Un editor de `path` que conecta por su cuenta.
    fn editor(&self, path: &Path) -> Editor {
        self.editor_with(
            path,
            EditSource {
                endpoint: Some(Box::new(self.endpoint.clone())),
                ..Default::default()
            },
        )
    }

    fn editor_with(&self, path: &Path, source: EditSource) -> Editor {
        let client = remote_edit::spawn(
            self.rt.handle(),
            path.display().to_string(),
            source,
            prompter(answers(true, &[])),
        );
        Editor { client, next: 0 }
    }

    /// Una conexión SSH como la que tendría abierta un terminal.
    fn ssh(&self) -> SshHandle {
        let quiet = |_: String| {};
        self.rt
            .block_on(ssh::connect_endpoint(
                &self.endpoint,
                &prompter(answers(true, &[])),
                &quiet,
            ))
            .expect("conexión SSH")
            .handle
    }

    /// Cuántas veces se ha entrado en el servidor.
    fn logins(&self) -> usize {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .matches("Accepted publickey")
            .count()
    }
}

/// La pestaña de un editor, sin interfaz: órdenes y respuestas de su tarea.
struct Editor {
    client: EditClient,
    next: u64,
}

impl Editor {
    fn wait(&self) -> EditEvent {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match self
                .client
                .events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(EditEvent::Status(_) | EditEvent::SaveSecrets(_)) => {}
                Ok(event) => return event,
                Err(_) => panic!("tiempo de espera agotado en el editor"),
            }
        }
    }

    fn try_load(&self) -> Result<Loaded, Failure> {
        self.client.cmd.send(EditCmd::Load).unwrap();
        match self.wait() {
            EditEvent::Loaded(loaded) => Ok(*loaded),
            EditEvent::LoadFailed(failure) => Err(failure),
            _ => panic!("respuesta inesperada a la carga"),
        }
    }

    fn load(&self) -> Loaded {
        self.try_load()
            .unwrap_or_else(|f| panic!("no cargó: {f:?}"))
    }

    /// Envía un guardado y devuelve la respuesta (comprobada: es la suya).
    fn save(&mut self, data: &[u8], expected: Option<Stamp>, overwrite: bool) -> EditEvent {
        self.next += 1;
        let id = self.next;
        self.client
            .cmd
            .send(EditCmd::Save {
                id,
                data: data.to_vec(),
                expected,
                overwrite,
            })
            .unwrap();
        let event = self.wait();
        let answered = match &event {
            EditEvent::Saved { id, .. }
            | EditEvent::Changed { id, .. }
            | EditEvent::SaveFailed { id, .. } => *id,
            _ => panic!("respuesta inesperada al guardado"),
        };
        assert_eq!(answered, id);
        event
    }

    /// Guarda y devuelve la nueva marca y, si se sobrescribió en el sitio,
    /// el motivo.
    fn saved(&mut self, data: &[u8], expected: Option<Stamp>) -> (Stamp, Option<String>) {
        match self.save(data, expected, false) {
            EditEvent::Saved {
                stamp, in_place, ..
            } => (stamp, in_place),
            EditEvent::Changed { remote, .. } => panic!("cambiado en el servidor: {remote:?}"),
            EditEvent::SaveFailed { failure, .. } => panic!("no guardó: {failure:?}"),
            _ => unreachable!(),
        }
    }
}

/// Lo que hay en la carpeta, sin los ficheros de la prueba.
fn leftovers(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("godremote-tmp"))
        .collect();
    names.sort();
    names
}

fn set_mtime(path: &Path, secs: u64) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
        .unwrap();
}

#[test]
fn a_file_is_loaded_saved_and_read_back_with_its_owner_and_permissions() {
    let Some(env) = Env::start("", "") else {
        return;
    };
    let path = env.file("conf/nginx.conf", b"server {\n\tlisten 80;\n}\n");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    // De otro dueño: root puede dejárselo al fichero nuevo.
    std::os::unix::fs::chown(&path, Some(65534), Some(65534)).unwrap();
    let before = std::fs::metadata(&path).unwrap();

    let mut editor = env.editor(&path);
    let loaded = editor.load();
    assert_eq!(loaded.path, path.display().to_string());
    assert_eq!(loaded.text, "server {\n\tlisten 80;\n}\n");
    assert_eq!(loaded.format.eol, LineEnding::Lf);
    assert!(!loaded.format.bom);
    assert_eq!(loaded.stamp.size, before.len());
    assert_eq!(loaded.stamp.mtime, Some(before.mtime() as u32));

    let text = loaded.text.replace("80", "8080");
    let (stamp, in_place) = editor.saved(text.as_bytes(), Some(loaded.stamp));
    assert_eq!(in_place, None);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    let after = std::fs::metadata(&path).unwrap();
    assert_eq!(after.permissions().mode() & 0o7777, 0o640);
    assert_eq!((after.uid(), after.gid()), (65534, 65534));
    // Se ha sustituido por un fichero nuevo (nunca queda a medio escribir)
    // y no queda ningún temporal.
    assert_ne!(after.ino(), before.ino());
    assert!(leftovers(path.parent().unwrap()).is_empty());
    assert_eq!(stamp.size, text.len() as u64);

    // Releído, es lo guardado, con la marca que dio el guardado: el
    // siguiente guardado no ve un cambio que no hay.
    let again = editor.load();
    assert_eq!(again.text, text);
    assert_eq!(again.stamp, stamp);
    let (_, in_place) = editor.saved(b"server {}\n", Some(stamp));
    assert_eq!(in_place, None);
    assert_eq!(std::fs::read(&path).unwrap(), b"server {}\n");

    // Abierto por un enlace simbólico, se guarda en el fichero de verdad y
    // el enlace sigue siéndolo.
    let link = env.dir.path().join("enlace.conf");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let mut by_link = env.editor(&link);
    let loaded = by_link.load();
    assert_eq!(loaded.path, path.display().to_string());
    by_link.saved(b"por el enlace\n", Some(loaded.stamp));
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(std::fs::read(&path).unwrap(), b"por el enlace\n");
    let after = std::fs::metadata(&path).unwrap();
    assert_eq!(after.permissions().mode() & 0o7777, 0o640);
}

#[test]
fn line_endings_bom_and_the_final_newline_are_kept() {
    let Some(env) = Env::start("", "") else {
        return;
    };
    // Windows, con BOM y sin salto al final.
    let original = b"\xEF\xBB\xBF[app]\r\nnombre=web\r\npuerto=80";
    let path = env.file("app.ini", original);
    let mut editor = env.editor(&path);
    let loaded = editor.load();
    assert_eq!(loaded.text, "[app]\nnombre=web\npuerto=80");
    assert!(loaded.format.bom);
    assert_eq!(loaded.format.eol, LineEnding::Crlf);
    // Sin tocar nada, se escribe idéntico.
    let same = remote_edit::encode(&loaded.text, loaded.format);
    assert_eq!(same, original);
    let mut text = loaded.text.clone();
    text.push_str("80\nusuario=ana");
    let data = remote_edit::encode(&text, loaded.format);
    editor.saved(&data, Some(loaded.stamp));
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"\xEF\xBB\xBF[app]\r\nnombre=web\r\npuerto=8080\r\nusuario=ana"
    );

    // Unix, con salto final: se conserva tal cual.
    let path = env.file("hosts", "127.0.0.1 localhost\n::1 año\n".as_bytes());
    let mut editor = env.editor(&path);
    let loaded = editor.load();
    assert!(!loaded.format.bom);
    assert_eq!(loaded.format.eol, LineEnding::Lf);
    let text = format!("{}10.0.0.1 web\n", loaded.text);
    editor.saved(
        &remote_edit::encode(&text, loaded.format),
        Some(loaded.stamp),
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "127.0.0.1 localhost\n::1 año\n10.0.0.1 web\n"
    );

    // Mezclados: no se toca ninguno.
    let mixed = b"uno\r\ndos\ntres\r\n";
    let path = env.file("mezcla.txt", mixed);
    let mut editor = env.editor(&path);
    let loaded = editor.load();
    assert_eq!(loaded.format.eol, LineEnding::Mixed);
    let data = remote_edit::encode(&format!("{}cuatro\n", loaded.text), loaded.format);
    editor.saved(&data, Some(loaded.stamp));
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"uno\r\ndos\ntres\r\ncuatro\n"
    );
}

#[test]
fn what_is_not_text_or_is_too_big_is_refused() {
    let Some(env) = Env::start("", "") else {
        return;
    };
    let refused = |path: &Path| {
        let failure = env.editor(path).try_load().expect_err("se abrió");
        assert!(failure.rejected, "{failure:?}");
        assert!(!failure.connection, "{failure:?}");
        failure.message
    };
    let binary = env.file("programa", b"\x7fELF\x02\x01\x01\x00\x00\x00");
    let message = refused(&binary);
    assert!(message.contains("bytes nulos"), "{message}");
    // Propone la otra forma de editar.
    assert!(message.contains("«📝 Editar»"), "{message}");
    let latin1 = env.file("latin1.txt", b"a\xf1o nuevo\n");
    assert!(refused(&latin1).contains("UTF-8"));
    let big = env.file("grande.log", &vec![b'x'; MAX_FILE_SIZE + 1]);
    let message = refused(&big);
    assert!(message.contains("1,0 MB"), "{message}");
    let folder = env.dir.path().join("carpeta");
    std::fs::create_dir(&folder).unwrap();
    assert!(refused(&folder).contains("carpeta"));
    assert!(refused(Path::new("/dev/null")).contains("No es un fichero normal"));
    // Lo que no existe no es «no es para este editor»: se puede reintentar.
    let failure = env
        .editor(&env.dir.path().join("no-existe"))
        .try_load()
        .expect_err("se abrió");
    assert!(!failure.rejected && !failure.connection, "{failure:?}");
    assert!(failure.message.contains("no existe"), "{failure:?}");

    // Justo el máximo, en líneas corrientes, sí se abre.
    let mut text = "clave = valor de una línea\n".repeat(MAX_FILE_SIZE / 27 + 1);
    text.truncate(MAX_FILE_SIZE);
    let largest = env.file("justo.conf", text.as_bytes());
    let loaded = env.editor(&largest).load();
    assert_eq!(loaded.text.len(), MAX_FILE_SIZE);
}

#[test]
fn a_file_changed_on_the_server_is_not_overwritten_without_asking() {
    let Some(env) = Env::start("", "") else {
        return;
    };
    let path = env.file("crontab", b"0 3 * * * copia\n");
    set_mtime(&path, 1_700_000_000);
    let mut editor = env.editor(&path);
    let loaded = editor.load();
    assert_eq!(loaded.stamp.mtime, Some(1_700_000_000));

    // Alguien lo cambia (otro tamaño) mientras se edita.
    std::fs::write(&path, b"0 4 * * * copia y algo\n").unwrap();
    match editor.save(b"mio\n", Some(loaded.stamp), false) {
        EditEvent::Changed {
            remote: Some(now), ..
        } => assert_eq!(now.size, 23),
        _ => panic!("no vio el cambio"),
    }
    assert_eq!(std::fs::read(&path).unwrap(), b"0 4 * * * copia y algo\n");

    // Mismo tamaño, otra fecha: también se nota.
    std::fs::write(&path, b"0 3 * * * COPIA\n").unwrap();
    set_mtime(&path, 1_700_000_500);
    assert!(matches!(
        editor.save(b"mio\n", Some(loaded.stamp), false),
        EditEvent::Changed { .. }
    ));
    assert_eq!(std::fs::read(&path).unwrap(), b"0 3 * * * COPIA\n");

    // «Sobrescribir»: se guarda sin mirar.
    match editor.save(b"mio\n", Some(loaded.stamp), true) {
        EditEvent::Saved { stamp, .. } => assert_eq!(stamp.size, 4),
        _ => panic!("no guardó"),
    }
    assert_eq!(std::fs::read(&path).unwrap(), b"mio\n");

    // «Recargar»: lo que hay ahora.
    std::fs::write(&path, b"de otro\n").unwrap();
    set_mtime(&path, 1_700_001_000);
    let reloaded = editor.load();
    assert_eq!(reloaded.text, "de otro\n");
    let (_, in_place) = editor.saved(b"de otro y mio\n", Some(reloaded.stamp));
    assert_eq!(in_place, None);

    // Si lo borran, se dice; sobrescribiendo, se vuelve a crear (solo para
    // su dueño: no se sabe qué permisos tenía).
    std::fs::remove_file(&path).unwrap();
    assert!(matches!(
        editor.save(b"otra vez\n", Some(reloaded.stamp), false),
        EditEvent::Changed { remote: None, .. }
    ));
    assert!(!path.exists());
    assert!(matches!(
        editor.save(b"otra vez\n", Some(reloaded.stamp), true),
        EditEvent::Saved { .. }
    ));
    assert_eq!(std::fs::read(&path).unwrap(), b"otra vez\n");
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_server_that_refuses_to_rename_gets_the_file_overwritten() {
    // Un `sftp-server` al que se le prohíbe renombrar.
    let Some(server) = SFTP_SERVERS.into_iter().find(|p| Path::new(p).exists()) else {
        eprintln!("OMITIDA: no hay sftp-server");
        return;
    };
    let Some(env) = Env::start(
        &format!("Subsystem sftp {server} -P posix-rename,rename"),
        "",
    ) else {
        return;
    };
    let path = env.file("motd", b"hola\n");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let inode = std::fs::metadata(&path).unwrap().ino();
    let mut editor = env.editor(&path);
    let loaded = editor.load();
    let (stamp, in_place) = editor.saved(b"hola, mundo\n", Some(loaded.stamp));
    let why = in_place.expect("debía decir que ha sobrescrito");
    assert!(why.contains("renombrar"), "{why}");
    assert_eq!(std::fs::read(&path).unwrap(), b"hola, mundo\n");
    // El mismo fichero, con sus permisos, y sin temporales olvidados.
    let after = std::fs::metadata(&path).unwrap();
    assert_eq!(after.ino(), inode);
    assert_eq!(after.permissions().mode() & 0o777, 0o644);
    assert!(leftovers(env.dir.path()).is_empty());
    assert_eq!(stamp.size, 12);
    // Un texto más corto no deja restos del anterior.
    editor.saved(b"hi\n", Some(stamp));
    assert_eq!(std::fs::read(&path).unwrap(), b"hi\n");
}

/// `nobody` existe y puede entrar (con `internal-sftp` no hace falta su
/// shell).
fn nobody_can_log_in() -> bool {
    let listed = |file: &str, entry: &dyn Fn(&str) -> bool| {
        std::fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .any(entry)
    };
    // (Con la cuenta bloqueada, «!», sshd no le deja entrar.)
    listed("/etc/passwd", &|line| line.starts_with("nobody:x:65534:"))
        && !listed("/etc/shadow", &|line| line.starts_with("nobody:!"))
}

#[test]
fn a_read_only_folder_with_a_writable_file_is_saved_in_place() {
    if !nobody_can_log_in() {
        eprintln!("OMITIDA: no hay usuario nobody");
        return;
    }
    // Como root se puede escribir en cualquier carpeta: se entra como
    // `nobody`, que no puede crear ficheros en la de la prueba.
    let Some(env) = Env::start(
        "Subsystem sftp internal-sftp\nForceCommand internal-sftp",
        "nobody",
    ) else {
        return;
    };
    // `nobody` tiene que llegar a la carpeta y leer authorized_keys.
    for path in [
        env.dir.path().to_path_buf(),
        env.dir.path().join("authorized_keys"),
    ] {
        let mode = if path.is_dir() { 0o755 } else { 0o644 };
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    let folder = env.dir.path().join("solo-lectura");
    std::fs::create_dir(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = folder.join("app.conf");
    std::fs::write(&path, b"modo = lento\n").unwrap();
    std::os::unix::fs::chown(&path, Some(65534), Some(65534)).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    let inode = std::fs::metadata(&path).unwrap().ino();

    let mut editor = env.editor(&path);
    let loaded = editor.load();
    let (_, in_place) = editor.saved(b"modo = rapido\n", Some(loaded.stamp));
    let why = in_place.expect("debía decir que ha sobrescrito");
    assert!(why.contains("fichero temporal"), "{why}");
    assert_eq!(std::fs::read(&path).unwrap(), b"modo = rapido\n");
    let after = std::fs::metadata(&path).unwrap();
    assert_eq!(after.ino(), inode);
    assert_eq!(after.permissions().mode() & 0o777, 0o640);
    assert_eq!(after.uid(), 65534);
    assert!(leftovers(&folder).is_empty());

    // Un fichero que no se puede escribir no se toca, aunque la carpeta
    // dejara sustituirlo por otro.
    let open = env.dir.path().join("abierta");
    std::fs::create_dir(&open).unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
    let locked = open.join("ajeno.conf");
    std::fs::write(&locked, b"de root\n").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut editor = env.editor(&locked);
    let loaded = editor.load();
    match editor.save(b"de nobody\n", Some(loaded.stamp), false) {
        EditEvent::SaveFailed { failure, .. } => {
            assert!(!failure.connection, "{failure:?}");
            assert!(failure.message.contains("permiso"), "{failure:?}");
        }
        _ => panic!("no debía guardarse"),
    }
    assert_eq!(std::fs::read(&locked).unwrap(), b"de root\n");
    assert_eq!(std::fs::metadata(&locked).unwrap().uid(), 0);
    assert!(leftovers(&open).is_empty());
}

#[test]
fn the_connection_of_the_origin_tab_is_reused_and_replaced_when_it_drops() {
    let Some(env) = Env::start("", "") else {
        return;
    };
    let path = env.file("compose.yml", b"servicios:\n  web: {}\n");

    // La conexión de un terminal: el editor abre su canal SFTP sobre ella,
    // sin volver a entrar en el servidor.
    let handle = env.ssh();
    assert_eq!(env.logins(), 1);
    let mut editor = env.editor_with(
        &path,
        EditSource {
            shared: Some(handle.clone()),
            endpoint: Some(Box::new(env.endpoint.clone())),
            ..Default::default()
        },
    );
    let loaded = editor.load();
    let (stamp, _) = editor.saved(b"servicios: {}\n", Some(loaded.stamp));
    assert_eq!(env.logins(), 1);

    // El terminal se cierra: el editor conecta por su cuenta y el guardado
    // sale (el texto no se ha perdido).
    env.rt
        .block_on(handle.disconnect(russh::Disconnect::ByApplication, "", "es"))
        .unwrap();
    drop(handle);
    let deadline = Instant::now() + Duration::from_secs(10);
    let (stamp, _) = loop {
        match editor.save(b"servicios: {web: {}}\n", Some(stamp), false) {
            EditEvent::Saved {
                stamp, in_place, ..
            } => break (stamp, in_place),
            // Si el cierre llega a medio guardado, falla como fallo de
            // conexión, y se reintenta.
            EditEvent::SaveFailed { failure, .. } if failure.connection => {
                assert!(Instant::now() < deadline, "{failure:?}");
            }
            _ => panic!("respuesta inesperada"),
        }
    };
    assert_eq!(std::fs::read(&path).unwrap(), b"servicios: {web: {}}\n");
    assert_eq!(env.logins(), 2);
    assert_eq!(stamp.size, 21);

    // Sin cómo conectar por su cuenta, lo dice como fallo de conexión.
    let handle = env.ssh();
    let mut orphan = env.editor_with(
        &path,
        EditSource {
            shared: Some(handle.clone()),
            ..Default::default()
        },
    );
    let loaded = orphan.load();
    env.rt
        .block_on(handle.disconnect(russh::Disconnect::ByApplication, "", "es"))
        .unwrap();
    drop(handle);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match orphan.save(b"nada\n", Some(loaded.stamp), false) {
            EditEvent::SaveFailed { failure, .. } => {
                assert!(failure.connection, "{failure:?}");
                if failure.message.contains("pestaña de origen") {
                    break;
                }
                assert!(Instant::now() < deadline, "{failure:?}");
            }
            _ => panic!("no debía guardarse"),
        }
    }
    assert_eq!(std::fs::read(&path).unwrap(), b"servicios: {web: {}}\n");
}

#[test]
fn an_sftp_tab_lends_its_connection() {
    let Some(env) = Env::start("", "") else {
        return;
    };
    let path = env.file("notas.md", b"# notas\n");
    let client = sftp::spawn(
        env.rt.handle(),
        SftpSource::Connect(Box::new(env.endpoint.clone())),
        prompter(answers(true, &[])),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match client
            .events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            Ok(SftpEvent::Ready { .. }) => break,
            Ok(SftpEvent::Error(e)) => panic!("error SFTP: {e}"),
            Ok(_) => {}
            Err(_) => panic!("el SFTP no arrancó"),
        }
    }
    let logins = env.logins();
    let (reply, handle) = tokio::sync::oneshot::channel();
    client.cmd.send(SftpCmd::Share(reply)).unwrap();
    let mut editor = env.editor_with(
        &path,
        EditSource {
            pending: Some(handle),
            endpoint: Some(Box::new(env.endpoint.clone())),
            ..Default::default()
        },
    );
    let loaded = editor.load();
    assert_eq!(loaded.text, "# notas\n");
    editor.saved(b"# notas\n\n- una\n", Some(loaded.stamp));
    assert_eq!(std::fs::read(&path).unwrap(), b"# notas\n\n- una\n");
    assert_eq!(env.logins(), logins);
}
