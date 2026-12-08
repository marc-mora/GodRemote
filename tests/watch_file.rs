//! Vigilar un fichero del servidor contra un `sshd` real de OpenSSH: se
//! cambia el fichero desde fuera (como lo haría otra persona) y se comprueba
//! que se avisa una sola vez por cambio, que un cambio que deja el mismo
//! tamaño y la misma fecha también se pilla y que la copia que se guarda
//! sirve para enseñar qué cambió.
//!
//! Se omiten si no hay `sshd` instalado o no se ejecutan como root (sshd
//! necesita root para abrir sesiones). El «servidor» es esta misma máquina,
//! así que lo remoto se cambia escribiendo directamente en el disco.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use common::{Killed, answers, find_program, is_root, prompter, start_sshd};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::sftp::watch::{self, Change, News, Watched};
use godremote::ssh::{Credentials, Endpoint};

/// Cada prueba arranca su `sshd` y fija `GODREMOTE_KNOWN_HOSTS`: van de una
/// en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Un `sshd` de usar y tirar con una sesión lista para conectarse a él.
struct Env {
    dir: tempfile::TempDir,
    session: Session,
    _sshd: Killed,
    _serial: std::sync::MutexGuard<'static, ()>,
}

impl Env {
    /// `None` (y la prueba se omite) si no se puede arrancar un `sshd`.
    fn start() -> Option<Self> {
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
        let sftp_server = [
            "/usr/lib/openssh/sftp-server",
            "/usr/libexec/openssh/sftp-server",
            "/usr/libexec/sftp-server",
        ]
        .into_iter()
        .find(|path| Path::new(path).exists())
        .unwrap_or("internal-sftp");
        let (sshd, port, _log) = start_sshd(
            dir.path(),
            &authorized,
            &format!("Subsystem sftp {sftp_server}\n"),
        );
        let user = std::process::Command::new("id")
            .arg("-un")
            .output()
            .unwrap();
        let session = Session {
            name: "sftp".into(),
            host: "127.0.0.1".into(),
            port,
            username: String::from_utf8_lossy(&user.stdout).trim().to_string(),
            auth: AuthMethod::Key,
            key_path: key.path.display().to_string(),
            ..Default::default()
        };
        Some(Self {
            dir,
            session,
            _sshd: sshd,
            _serial: serial,
        })
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn endpoint(&self) -> Endpoint {
        Endpoint::direct(self.session.clone(), Credentials::default())
    }
}

/// Mira el fichero como lo hace la aplicación: una conexión propia por
/// mirada, que se cierra al terminar. Devuelve qué ha pasado desde la
/// anterior y guarda la copia con la que se enseñan las diferencias.
fn look(
    rt: &tokio::runtime::Runtime,
    endpoint: &Endpoint,
    file: &mut Watched,
    copies: &Path,
    now: i64,
) -> News {
    let (seen, bytes) = rt.block_on(async {
        let mut peek = watch::RemotePeek::new(
            file.path.clone(),
            Box::new(endpoint.clone()),
            prompter(answers(true, &[])),
        );
        let seen = watch::inspect(&mut peek, watch::MAX_CONTENT).await;
        peek.hang_up().await;
        seen
    });
    let news = file.judge(&seen);
    if let Some(bytes) = &bytes {
        watch::keep_copy(copies, file.id, bytes, news.is_change()).unwrap();
    }
    let recorded = file.record(seen, now);
    assert_eq!(recorded, news, "lo que se anota es lo que se juzga");
    recorded
}

/// Escribe un fichero dejándole la fecha de modificación que se diga.
fn write_at(path: &Path, text: &str, mtime: Option<SystemTime>) {
    std::fs::write(path, text).unwrap();
    if let Some(mtime) = mtime {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    }
}

fn mtime_of(path: &Path) -> SystemTime {
    std::fs::metadata(path).unwrap().modified().unwrap()
}

#[test]
fn a_watched_file_tells_each_change_once_and_keeps_the_copy_of_before() {
    let Some(env) = Env::start() else {
        return;
    };
    let conf = env.path().join("nginx.conf");
    let copies = env.path().join("copias");
    write_at(&conf, "worker_processes 1;\n", None);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let endpoint = env.endpoint();
    let mut file = Watched::new(None, conf.display().to_string());

    // La primera mirada solo deja el punto de partida.
    assert_eq!(look(&rt, &endpoint, &mut file, &copies, 1), News::First);
    let first = file.seen.clone().unwrap();
    assert_eq!(first.size, 20);
    assert!(first.hashed(), "un fichero pequeño se comprueba entero");
    let (current, previous) = watch::copy_paths(&copies, file.id);
    assert_eq!(
        std::fs::read_to_string(&current).unwrap(),
        "worker_processes 1;\n"
    );
    assert!(!previous.exists(), "todavía no hay nada que comparar");

    // Nadie lo toca: no hay novedad.
    assert_eq!(look(&rt, &endpoint, &mut file, &copies, 2), News::Same);

    // Alguien lo cambia desde fuera: se avisa una vez, con qué cambió.
    std::thread::sleep(Duration::from_millis(1100));
    write_at(&conf, "worker_processes 4;\nkeepalive_timeout 65;\n", None);
    let news = look(&rt, &endpoint, &mut file, &copies, 3);
    let News::Changed(changes) = &news else {
        panic!("{news:?}");
    };
    assert!(
        changes.contains(&Change::Size { from: 20, to: 42 }),
        "{changes:?}"
    );
    assert!(changes.contains(&Change::Content), "{changes:?}");
    assert!(
        changes
            .iter()
            .any(|change| matches!(change, Change::Date { .. })),
        "{changes:?}"
    );
    // El aviso dice qué fichero, de qué equipo y qué cambió.
    let text = watch::news_text(&news, file.name(), "web01", true).unwrap();
    assert!(
        text.starts_with("«nginx.conf» de web01 ha cambiado: "),
        "{text}"
    );
    assert!(text.contains("tamaño, de 20 B a 42 B"), "{text}");
    // Y la copia de antes del cambio es la que queda para comparar.
    assert_eq!(
        std::fs::read_to_string(&previous).unwrap(),
        "worker_processes 1;\n"
    );
    assert_eq!(
        std::fs::read_to_string(&current).unwrap(),
        "worker_processes 4;\nkeepalive_timeout 65;\n"
    );

    // La siguiente mirada ya no vuelve a avisar del mismo cambio.
    assert_eq!(look(&rt, &endpoint, &mut file, &copies, 4), News::Same);
    assert_eq!(file.changed_at, Some(3));

    // Un cambio que deja el mismo tamaño y la misma fecha: solo lo pilla la
    // suma del contenido.
    let before = mtime_of(&conf);
    write_at(
        &conf,
        "worker_processes 8;\nkeepalive_timeout 65;\n",
        Some(before),
    );
    assert_eq!(mtime_of(&conf), before, "la fecha se queda como estaba");
    assert_eq!(
        look(&rt, &endpoint, &mut file, &copies, 5),
        News::Changed(vec![Change::Content])
    );
    assert_eq!(
        std::fs::read_to_string(&previous).unwrap(),
        "worker_processes 4;\nkeepalive_timeout 65;\n"
    );

    // Desaparece y vuelve: se avisa de cada cosa una sola vez.
    std::fs::remove_file(&conf).unwrap();
    assert_eq!(look(&rt, &endpoint, &mut file, &copies, 6), News::Gone);
    assert_eq!(look(&rt, &endpoint, &mut file, &copies, 7), News::StillGone);
    write_at(&conf, "de vuelta\n", None);
    let news = look(&rt, &endpoint, &mut file, &copies, 8);
    let News::Back(changes) = &news else {
        panic!("{news:?}");
    };
    assert!(changes.contains(&Change::Content), "{changes:?}");
    assert!(!file.gone);

    // Una carpeta no es un fichero vigilable, y se dice.
    let mut folder = Watched::new(None, env.path().display().to_string());
    let news = look(&rt, &endpoint, &mut folder, &copies, 9);
    assert_eq!(
        news,
        News::Trouble("es una carpeta, no un fichero".into()),
        "{news:?}"
    );

    // Y un fichero que no está se cuenta como desaparecido, no como fallo.
    let mut missing = Watched::new(None, env.path().join("no-existe").display().to_string());
    assert_eq!(look(&rt, &endpoint, &mut missing, &copies, 10), News::Gone);
}

#[test]
fn a_look_that_needs_a_password_does_not_wait_for_anyone() {
    let Some(env) = Env::start() else {
        return;
    };
    let conf = env.path().join("passwd.conf");
    write_at(&conf, "algo\n", None);
    let rt = tokio::runtime::Runtime::new().unwrap();

    // El equipo pide contraseña y en el baúl no hay ninguna: la mirada no
    // se queda esperando, dice que no se pudo hacer.
    let session = Session {
        auth: AuthMethod::Password,
        key_path: String::new(),
        ..env.session.clone()
    };
    let endpoint = Endpoint::direct(session, Credentials::default());
    let mut file = Watched::new(None, conf.display().to_string());
    let news = rt.block_on(async {
        let mut peek = watch::RemotePeek::new(
            file.path.clone(),
            Box::new(endpoint),
            // Un `Prompter` sin secretos que dar es lo que ve una mirada
            // que se hace sola: contesta que no a todo.
            prompter(answers(true, &[])),
        );
        let (look, _) = watch::inspect(&mut peek, watch::MAX_CONTENT).await;
        peek.hang_up().await;
        file.record(look, 1)
    });
    let News::Trouble(detail) = &news else {
        panic!("{news:?}");
    };
    assert!(!detail.is_empty());
    assert_eq!(file.seen, None, "no se ha visto nada del fichero");
    assert!(!file.gone, "no se sabe si está o no");

    // Con la clave de siempre sí se mira.
    let good = Endpoint::direct(env.session.clone(), Credentials::default());
    let mut file = Watched::new(None, conf.display().to_string());
    let news = look(&rt, &good, &mut file, &env.path().join("copias"), 2);
    assert_eq!(news, News::First);
}
