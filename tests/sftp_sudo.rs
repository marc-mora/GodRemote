//! Modo sudo del explorador SFTP contra un `sshd` real de OpenSSH.
//!
//! Se entra con un usuario de usar y tirar que no puede ver una carpeta de
//! root: sin sudo no la lista, y con sudo la lista, la lee, la escribe, la
//! renombra, le cambia los permisos y la borra. Dentro hay nombres hostiles
//! (comillas, `$(...)`, saltos de línea, acentos graves): la prueba
//! comprueba que ninguno ejecuta nada, porque las rutas no pasan por una
//! shell.
//!
//! Se omiten si no se ejecuta como root o si faltan `sshd`, `sudo`,
//! `useradd` o el `sftp-server` de OpenSSH.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use common::{Killed, answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::sftp::{self, SftpClient, SftpCmd, SftpEvent, SftpSource, sudo};
use godremote::ssh::{Credentials, Endpoint};

/// Cada prueba arranca su `sshd` y fija `GODREMOTE_KNOWN_HOSTS`: van de una
/// en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const PASSWORD: &str = "clave-de-sudo-de-prueba";

/// Nombres que intentarían ejecutar algo si acabaran dentro de una orden de
/// shell. Si algo se ejecutara dejaría un fichero llamado [`MARKER`]; como
/// no puede llevar barras (va dentro de un nombre de fichero), se busca
/// después en todas las carpetas en las que podría haber caído.
const NASTY: &[&str] = &[
    "con 'comillas' y \"dobles\"",
    "aqui-$(touch MARCA-SE-HA-EJECUTADO)-no",
    "aqui-`touch MARCA-SE-HA-EJECUTADO`-tampoco",
    "punto-y;coma touch MARCA-SE-HA-EJECUTADO",
    "--parece-una-opcion",
    "salto\nde linea",
];

/// El fichero que delataría que un nombre ha llegado a una shell.
const MARKER: &str = "MARCA-SE-HA-EJECUTADO";

/// Un usuario de usar y tirar con, o sin, derecho a usar sudo sin contraseña.
struct TestUser {
    name: String,
    home: PathBuf,
}

impl TestUser {
    fn create(name: &str) -> Option<Self> {
        let useradd = find_program("useradd")?;
        let home = PathBuf::from(format!("/home/{name}"));
        let ok = std::process::Command::new(useradd)
            .args(["-m", "-s", "/bin/sh", name])
            .status()
            .ok()?
            .success();
        if !ok {
            return None;
        }
        // La contraseña del usuario es la que pide sudo.
        let mut child = std::process::Command::new("chpasswd")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .ok()?;
        {
            use std::io::Write;
            let stdin = child.stdin.as_mut()?;
            stdin
                .write_all(format!("{name}:{PASSWORD}\n").as_bytes())
                .ok()?;
        }
        child.wait().ok()?;
        Some(Self {
            name: name.to_string(),
            home,
        })
    }

    fn sudoers(&self) -> PathBuf {
        PathBuf::from(format!("/etc/sudoers.d/{}", self.name))
    }

    /// Le da derecho a sudo: con o sin contraseña.
    fn allow_sudo(&self, password: bool) {
        let rule = if password {
            format!("{} ALL=(ALL:ALL) ALL\n", self.name)
        } else {
            format!("{} ALL=(ALL:ALL) NOPASSWD: ALL\n", self.name)
        };
        let path = self.sudoers();
        std::fs::write(&path, rule).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o440)).unwrap();
    }

    fn deny_sudo(&self) {
        let _ = std::fs::remove_file(self.sudoers());
    }
}

impl Drop for TestUser {
    fn drop(&mut self) {
        self.deny_sudo();
        if let Some(userdel) = find_program("userdel") {
            let _ = std::process::Command::new(userdel)
                .args(["-r", &self.name])
                .status();
        }
    }
}

struct Env {
    rt: tokio::runtime::Runtime,
    endpoint: Endpoint,
    user: TestUser,
    dir: tempfile::TempDir,
    next_id: u64,
    _sshd: Killed,
    _serial: MutexGuard<'static, ()>,
}

fn sftp_server() -> Option<&'static str> {
    sudo::SERVERS
        .iter()
        .copied()
        .find(|path| Path::new(path).exists())
}

fn wait<T>(client: &SftpClient, mut pick: impl FnMut(SftpEvent) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match client
            .events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            Ok(SftpEvent::Closed(e)) => panic!("SFTP cerrado: {e:?}"),
            Ok(ev) => {
                if let Some(v) = pick(ev) {
                    return v;
                }
            }
            Err(_) => panic!("tiempo de espera agotado en SFTP"),
        }
    }
}

impl Env {
    /// `None` (y la prueba se omite) si al entorno le falta algo.
    fn start() -> Option<Self> {
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        if !is_root() || find_program("sshd").is_none() || find_program("sudo").is_none() {
            eprintln!("OMITIDA: hacen falta sshd, sudo y ejecutar como root");
            return None;
        }
        let Some(server) = sftp_server() else {
            eprintln!("OMITIDA: no hay sftp-server de OpenSSH en este equipo");
            return None;
        };
        let name = format!("grsudo{}", std::process::id());
        let Some(user) = TestUser::create(&name) else {
            eprintln!("OMITIDA: no se ha podido crear un usuario de prueba");
            return None;
        };
        let dir = tempfile::tempdir().unwrap();
        // El usuario de prueba tiene que poder llegar a la carpeta.
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        // SAFETY: las pruebas van de una en una y esta aún no ha creado hilos.
        unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
        let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
        let authorized = dir.path().join("authorized_keys");
        std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
        std::fs::set_permissions(&authorized, std::fs::Permissions::from_mode(0o644)).unwrap();
        let (sshd, port, _log) = start_sshd(
            dir.path(),
            &authorized,
            &format!("Subsystem sftp {server}\nPermitTTY no\n"),
        );
        let session = Session {
            name: "sudo".into(),
            host: "127.0.0.1".into(),
            port,
            username: user.name.clone(),
            auth: AuthMethod::Key,
            key_path: key.path.display().to_string(),
            ..Default::default()
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        Some(Self {
            rt,
            endpoint: Endpoint::direct(session, Credentials::default()),
            user,
            dir,
            next_id: 1,
            _sshd: sshd,
            _serial: serial,
        })
    }

    /// Una conexión SFTP nueva, con las contraseñas que vaya a contestar el
    /// usuario (en orden).
    fn connect(&self, secrets: &[&str]) -> SftpClient {
        let client = sftp::spawn(
            self.rt.handle(),
            SftpSource::Connect(Box::new(self.endpoint.clone())),
            prompter(answers(true, secrets)),
        );
        wait(&client, |ev| {
            matches!(ev, SftpEvent::Ready { .. }).then_some(())
        });
        client
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

/// Enciende o apaga el modo sudo y espera la respuesta.
fn set_sudo(client: &SftpClient, on: bool) -> Result<(), String> {
    client.cmd.send(SftpCmd::Sudo(on)).unwrap();
    let error = wait(client, |ev| match ev {
        SftpEvent::Sudo { on: got, error } => {
            assert_eq!(got, on && error.is_none());
            Some(error)
        }
        _ => None,
    });
    match error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Lista una carpeta: los nombres que trae, o el error.
fn list(client: &SftpClient, path: &Path) -> Result<Vec<String>, String> {
    client
        .cmd
        .send(SftpCmd::List(path.display().to_string()))
        .unwrap();
    wait(client, |ev| match ev {
        SftpEvent::Listing { entries, .. } => {
            Some(Ok(entries.into_iter().map(|e| e.name).collect()))
        }
        SftpEvent::Error(e) => Some(Err(e)),
        _ => None,
    })
}

fn nasty_names() -> Vec<String> {
    NASTY.iter().map(|name| name.to_string()).collect()
}

/// Dónde podría haber caído [`MARKER`] si una shell hubiera ejecutado algo:
/// la carpeta de trabajo que tendrían el `sftp-server` o la shell del
/// usuario, y las carpetas de la prueba. Devuelve la primera que aparezca.
fn executed(env: &Env, dirs: &[&Path]) -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok();
    dirs.iter()
        .map(|dir| dir.to_path_buf())
        .chain([
            env.dir.path().to_path_buf(),
            env.user.home.clone(),
            PathBuf::from("/"),
            PathBuf::from("/tmp"),
        ])
        .chain(cwd)
        .map(|dir| dir.join(MARKER))
        .find(|marker| marker.exists())
}

#[test]
fn sudo_mode_sees_and_changes_what_the_user_cannot() {
    let Some(mut env) = Env::start() else {
        return;
    };
    // Una carpeta de root a la que el usuario no puede ni entrar, con
    // nombres hostiles dentro.
    let secret = env.dir.path().join("de-root");
    std::fs::create_dir(&secret).unwrap();
    let names = nasty_names();
    for name in &names {
        std::fs::write(secret.join(name), "contenido de root").unwrap();
    }
    std::fs::write(secret.join("normal.txt"), "normal").unwrap();
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o700)).unwrap();

    env.user.allow_sudo(false);
    let client = env.connect(&[]);

    // Sin sudo, el usuario no puede ni listarla.
    let error = list(&client, &secret).expect_err("debería no poder listarla");
    assert!(error.contains("No se pudo listar"), "{error}");

    // Con sudo, sí: y los nombres hostiles llegan tal cual.
    set_sudo(&client, true).expect("encender sudo");
    let mut listed = list(&client, &secret).expect("listar con sudo");
    listed.sort();
    let mut expected: Vec<String> = names.clone();
    expected.push("normal.txt".into());
    expected.sort();
    assert_eq!(listed, expected);

    // Se leen, se escriben, se renombran, se les cambian los permisos y se
    // borran, todos con su nombre hostil y sin que nada se ejecute.
    let here = env.dir.path().join("traido");
    std::fs::create_dir(&here).unwrap();
    for (n, name) in names.iter().enumerate() {
        // Leer (descargar).
        let id = env.id();
        client
            .cmd
            .send(SftpCmd::Download {
                id,
                remote: secret.join(name).display().to_string(),
                local: here.join(format!("copia-{n}")),
                on_conflict: godremote::sftp::OnConflict::Replace,
            })
            .unwrap();
        let error = wait(&client, |ev| match ev {
            SftpEvent::TransferFinished { id: of, error, .. } if of == id => Some(error),
            _ => None,
        });
        assert_eq!(error, None, "descargando {name:?}");
        assert_eq!(
            std::fs::read_to_string(here.join(format!("copia-{n}"))).unwrap(),
            "contenido de root"
        );

        // Permisos.
        client
            .cmd
            .send(SftpCmd::Chmod {
                path: secret.join(name).display().to_string(),
                mode: 0o604,
                recursive: false,
            })
            .unwrap();
        wait(&client, |ev| match ev {
            SftpEvent::Done(msg) => Some(msg),
            SftpEvent::Error(e) => panic!("permisos de {name:?}: {e}"),
            _ => None,
        });
        let mode = std::fs::metadata(secret.join(name)).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o604, "{name:?}");

        // Renombrar y borrar.
        let renamed = format!("{name}-movido");
        client
            .cmd
            .send(SftpCmd::Rename {
                from: secret.join(name).display().to_string(),
                to: secret.join(&renamed).display().to_string(),
            })
            .unwrap();
        wait(&client, |ev| match ev {
            SftpEvent::Done(msg) => Some(msg),
            SftpEvent::Error(e) => panic!("renombrando {name:?}: {e}"),
            _ => None,
        });
        assert!(secret.join(&renamed).exists(), "{renamed:?}");
        client
            .cmd
            .send(SftpCmd::Remove {
                path: secret.join(&renamed).display().to_string(),
                is_dir: false,
            })
            .unwrap();
        wait(&client, |ev| match ev {
            SftpEvent::Done(msg) => Some(msg),
            SftpEvent::Error(e) => panic!("borrando {renamed:?}: {e}"),
            _ => None,
        });
        assert!(!secret.join(&renamed).exists());
    }
    // Escribir (subir) con un nombre hostil.
    let hostile = &names[1];
    let local = env.dir.path().join("subido.txt");
    std::fs::write(&local, "subido con sudo").unwrap();
    let id = env.id();
    client
        .cmd
        .send(SftpCmd::Upload {
            id,
            local: local.clone(),
            remote: secret.join(hostile).display().to_string(),
            on_conflict: godremote::sftp::OnConflict::Replace,
        })
        .unwrap();
    let error = wait(&client, |ev| match ev {
        SftpEvent::TransferFinished { id: of, error, .. } if of == id => Some(error),
        _ => None,
    });
    assert_eq!(error, None);
    assert_eq!(
        std::fs::read_to_string(secret.join(hostile)).unwrap(),
        "subido con sudo"
    );

    // Nada de lo que llevaban los nombres se ha ejecutado.
    if let Some(marker) = executed(&env, &[secret.as_path(), here.as_path()]) {
        panic!(
            "un nombre de fichero ha ejecutado algo: {}",
            marker.display()
        );
    }

    // Y al apagarlo, se vuelve a lo que puede el usuario.
    set_sudo(&client, false).expect("apagar sudo");
    assert!(list(&client, &secret).is_err(), "sudo seguía encendido");
}

#[test]
fn sudo_asks_for_the_password_and_says_when_it_cannot() {
    let Some(env) = Env::start() else {
        return;
    };
    let secret = env.dir.path().join("de-root");
    std::fs::create_dir(&secret).unwrap();
    std::fs::write(secret.join("solo-root.txt"), "x").unwrap();
    std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o700)).unwrap();

    // Sin derecho a sudo: se dice y el explorador sigue como estaba.
    env.user.deny_sudo();
    let client = env.connect(&[PASSWORD]);
    let error = set_sudo(&client, true).expect_err("no tiene sudo");
    assert!(!error.is_empty(), "{error}");
    assert!(list(&client, &secret).is_err(), "no debería poder listarla");
    drop(client);

    // Con sudo pero pidiendo contraseña: se pregunta y se manda por la
    // entrada estándar.
    env.user.allow_sudo(true);
    let answers = answers(true, &[PASSWORD]);
    let client = sftp::spawn(
        env.rt.handle(),
        SftpSource::Connect(Box::new(env.endpoint.clone())),
        prompter(answers.clone()),
    );
    wait(&client, |ev| {
        matches!(ev, SftpEvent::Ready { .. }).then_some(())
    });
    set_sudo(&client, true).expect("encender sudo con contraseña");
    assert_eq!(answers.secrets_asked(), 1, "no ha pedido la contraseña");
    assert!(
        answers
            .messages
            .lock()
            .unwrap()
            .iter()
            .any(|m| m.contains("sudo")),
        "la pregunta no habla de sudo"
    );
    assert_eq!(
        list(&client, &secret).expect("listar con sudo"),
        ["solo-root.txt"]
    );
    drop(client);

    // Con una contraseña que no vale, se dice y no se enciende.
    let client = env.connect(&["esta-no-es"]);
    let error = set_sudo(&client, true).expect_err("la contraseña no vale");
    assert!(!error.is_empty(), "{error}");
    assert!(list(&client, &secret).is_err());
}
