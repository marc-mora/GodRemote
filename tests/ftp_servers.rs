//! Explorador FTP contra un vsftpd real, arrancado por cada prueba con su
//! propia configuración en una carpeta temporal y un puerto libre: FTPS
//! explícito y FTPS implícito (con un certificado autofirmado generado aquí
//! y `require_ssl_reuse`, que obliga a reanudar la sesión TLS en los canales
//! de datos) y FTP sin cifrar.
//!
//! Se omiten solas si falta vsftpd (u openssl, para FTPS) o si no se
//! ejecutan como root: vsftpd necesita root, y las pruebas entran como root
//! con un servicio PAM propio (`/etc/pam.d/godremote-ftp-test`, que se
//! crea y se borra aquí) que comprueba la contraseña de prueba. El
//! servidor es esta misma máquina: lo remoto se comprueba en el disco.
#![cfg(all(unix, feature = "ftp"))]

mod common;

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

use common::{
    Answers, Killed, answers, find_program, free_port, is_root, prompter, start_sshd, wait_port,
};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, FtpSecurity, Protocol, Session};
use godremote::sftp::{
    ConflictAnswer, ConflictChoice, Features, OnConflict, RemoteEntry, SftpClient, SftpCmd,
    SftpEvent, SyncMode, SyncOp, SyncScan, SyncSummary, TransferStats, plan_sync,
};
use godremote::ssh::{Credentials, Endpoint};

/// Cada prueba arranca su vsftpd y usa el mismo servicio PAM: van de una
/// en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
/// Carpeta de datos de GodRemote de estas pruebas (huellas TLS aceptadas).
static HOME: OnceLock<tempfile::TempDir> = OnceLock::new();

const PAM_SERVICE: &str = "godremote-ftp-test";
const USER: &str = "root";
const PASSWORD: &str = "contraseña de prueba";

/// El servicio PAM de las pruebas: acepta a `root` con [`PASSWORD`].
struct PamService(PathBuf);

impl PamService {
    fn install(dir: &Path) -> Self {
        let check = dir.join("comprobar.sh");
        std::fs::write(
            &check,
            format!(
                "#!/bin/sh\npw=$(cat | tr -d '\\000')\n[ \"$PAM_USER\" = \"{USER}\" ] && [ \"$pw\" = \"{PASSWORD}\" ]\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&check, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = PathBuf::from("/etc/pam.d").join(PAM_SERVICE);
        let module = Path::new("/lib/x86_64-linux-gnu/security/pam_exec.so").exists()
            || Path::new("/usr/lib/x86_64-linux-gnu/security/pam_exec.so").exists()
            || Path::new("/lib/security/pam_exec.so").exists();
        let auth = if module {
            format!(
                "auth required pam_exec.so type=auth expose_authtok quiet {}\nauth optional pam_permit.so\n",
                check.display()
            )
        } else {
            eprintln!("(sin pam_exec: la contraseña no se comprueba)");
            "auth required pam_permit.so\n".to_string()
        };
        std::fs::write(
            &path,
            format!("{auth}account required pam_permit.so\nsession required pam_permit.so\n"),
        )
        .unwrap();
        Self(path)
    }
}

impl Drop for PamService {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Explicit,
    Implicit,
    Plain,
}

/// Un vsftpd de usar y tirar.
struct Server {
    _child: Killed,
    port: u16,
    log: PathBuf,
}

/// Lo de una prueba: su carpeta, el servidor y lo que se sirve.
struct Env {
    dir: tempfile::TempDir,
    /// Carpeta en la que entra el usuario.
    root: PathBuf,
    mode: Mode,
    server: Option<Server>,
    _pam: PamService,
    _serial: MutexGuard<'static, ()>,
}

fn generate_certificate(dir: &Path, name: &str) -> bool {
    std::process::Command::new("openssl")
        .args([
            "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2",
        ])
        .args(["-subj", "/CN=servidor-de-pruebas"])
        .arg("-keyout")
        .arg(dir.join(format!("{name}.key")))
        .arg("-out")
        .arg(dir.join(format!("{name}.pem")))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

impl Env {
    /// `None` (y la prueba se omite) si no se puede arrancar un vsftpd.
    fn start(mode: Mode) -> Option<Self> {
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        if find_program("vsftpd").is_none() || !is_root() {
            eprintln!("OMITIDA: hace falta vsftpd y ejecutar como root");
            return None;
        }
        let home = HOME.get_or_init(|| tempfile::tempdir().unwrap());
        // SAFETY: las pruebas van de una en una y la variable no cambia.
        unsafe { std::env::set_var("GODREMOTE_HOME", home.path()) };
        let dir = tempfile::tempdir().unwrap();
        if mode != Mode::Plain && !generate_certificate(dir.path(), "cert") {
            eprintln!("OMITIDA: hace falta openssl para el certificado de FTPS");
            return None;
        }
        let root = dir.path().join("raiz");
        std::fs::create_dir_all(&root).unwrap();
        let pam = PamService::install(dir.path());
        let mut env = Self {
            dir,
            root,
            mode,
            server: None,
            _pam: pam,
            _serial: serial,
        };
        env.launch(free_port(), "cert");
        Some(env)
    }

    /// Arranca vsftpd en `port` con el certificado `cert`.
    fn launch(&mut self, port: u16, cert: &str) {
        self.server = None;
        let dir = self.dir.path();
        let empty = dir.join("vacia");
        std::fs::create_dir_all(&empty).unwrap();
        let anon = dir.join("anonimo");
        std::fs::create_dir_all(&anon).unwrap();
        std::fs::write(anon.join("LEEME.txt"), "público\n").unwrap();
        std::fs::set_permissions(&anon, std::fs::Permissions::from_mode(0o755)).unwrap();
        let log = dir.join(format!("vsftpd-{port}-{cert}.log"));
        let mut config = format!(
            "listen=YES\nlisten_address=127.0.0.1\nlisten_port={port}\nbackground=NO\n\
             local_enable=YES\nwrite_enable=YES\nlocal_umask=022\nchmod_enable=YES\n\
             local_root={root}\npam_service_name={PAM_SERVICE}\nsecure_chroot_dir={empty}\n\
             seccomp_sandbox=NO\nisolate=NO\nisolate_network=NO\nmdtm_write=YES\n\
             vsftpd_log_file={log}\nlog_ftp_protocol=YES\nxferlog_enable=YES\n\
             dual_log_enable=YES\nuserlist_enable=NO\ntcp_wrappers=NO\n",
            root = self.root.display(),
            empty = empty.display(),
            log = log.display(),
        );
        match self.mode {
            Mode::Plain => config.push_str(&format!(
                "anonymous_enable=YES\nno_anon_password=YES\nanon_root={}\n",
                anon.display()
            )),
            Mode::Explicit | Mode::Implicit => {
                config.push_str(&format!(
                    "anonymous_enable=NO\nssl_enable=YES\nrsa_cert_file={dir}/{cert}.pem\n\
                     rsa_private_key_file={dir}/{cert}.key\nforce_local_logins_ssl=YES\n\
                     force_local_data_ssl=YES\nrequire_ssl_reuse=YES\nssl_ciphers=HIGH\n",
                    dir = dir.display()
                ));
                if self.mode == Mode::Implicit {
                    config.push_str("implicit_ssl=YES\n");
                }
            }
        }
        let conf = dir.join(format!("vsftpd-{port}.conf"));
        std::fs::write(&conf, config).unwrap();
        let stderr = std::fs::File::create(dir.join(format!("vsftpd-{port}.err"))).unwrap();
        let child = std::process::Command::new(find_program("vsftpd").unwrap())
            .arg(&conf)
            .stdout(std::process::Stdio::null())
            .stderr(stderr)
            .spawn()
            .unwrap();
        let child = Killed(child);
        wait_port(port);
        self.server = Some(Server {
            _child: child,
            port,
            log,
        });
    }

    fn port(&self) -> u16 {
        self.server.as_ref().unwrap().port
    }

    fn session(&self) -> Session {
        Session {
            name: "ftp".into(),
            protocol: Protocol::Ftp,
            host: "127.0.0.1".into(),
            port: self.port(),
            username: USER.into(),
            ftp: godremote::model::FtpOptions {
                security: match self.mode {
                    Mode::Explicit => FtpSecurity::Explicit,
                    Mode::Implicit => FtpSecurity::Implicit,
                    Mode::Plain => FtpSecurity::Plain,
                },
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// Ruta remota (absoluta) de algo de la carpeta del usuario.
    fn remote(&self, rel: &str) -> String {
        self.root.join(rel).display().to_string()
    }

    fn local(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join("local").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        path
    }

    fn server_log(&self) -> String {
        std::fs::read_to_string(&self.server.as_ref().unwrap().log).unwrap_or_default()
    }
}

/// Un cliente conectado (o conectándose).
struct Client {
    client: SftpClient,
    _rt: tokio::runtime::Runtime,
    answers: std::sync::Arc<Answers>,
    next_id: u64,
    /// Avisos de «sin cifrar» recibidos.
    plain_warnings: usize,
    /// Contestación a esos avisos.
    accept_plain: bool,
    features: Option<Features>,
    saved: Vec<(String, String)>,
    /// Transferencias terminadas que aún no se han mirado.
    finished: std::collections::HashMap<u64, (Option<String>, TransferStats)>,
}

impl Client {
    fn spawn(session: Session, password: Option<&str>, secrets: &[&str]) -> Self {
        Self::spawn_via(session, password, secrets, None)
    }

    /// Como [`Client::spawn`], a través de un salto SSH.
    fn spawn_via(
        session: Session,
        password: Option<&str>,
        secrets: &[&str],
        via: Option<Endpoint>,
    ) -> Self {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let answers = answers(true, secrets);
        let client = godremote::ftp::spawn(
            rt.handle(),
            session,
            password.map(str::to_string),
            via,
            prompter(answers.clone()),
        );
        Self {
            client,
            _rt: rt,
            answers,
            next_id: 1,
            plain_warnings: 0,
            accept_plain: true,
            features: None,
            saved: vec![],
            finished: Default::default(),
        }
    }

    /// Espera un evento; los avisos de paso se atienden aquí.
    fn wait<T>(&mut self, mut pick: impl FnMut(SftpEvent) -> Option<T>) -> T {
        self.try_wait(|ev| match ev {
            SftpEvent::Error(e) => panic!("error FTP: {e}"),
            SftpEvent::Closed(e) => panic!("FTP cerrado: {e:?}"),
            ev => pick(ev),
        })
    }

    /// El siguiente evento que no se atiende aquí. Los finales de las
    /// transferencias se guardan (puede haber varias a la vez): `None`.
    fn next(&mut self, deadline: Instant) -> Option<SftpEvent> {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.client.events.recv_timeout(left) {
                Ok(SftpEvent::PlainWarning { reply, .. }) => {
                    self.plain_warnings += 1;
                    let _ = reply.send(self.accept_plain);
                }
                Ok(SftpEvent::Features(features)) => self.features = Some(features),
                Ok(SftpEvent::SaveSecrets(secrets)) => self.saved.extend(secrets),
                Ok(SftpEvent::TransferFinished { id, error, stats }) => {
                    self.finished.insert(id, (error, stats));
                    return None;
                }
                Ok(ev) => return Some(ev),
                Err(_) => panic!("tiempo de espera agotado en FTP"),
            }
        }
    }

    fn try_wait<T>(&mut self, mut pick: impl FnMut(SftpEvent) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(ev) = self.next(deadline)
                && let Some(v) = pick(ev)
            {
                return v;
            }
        }
    }

    fn ready(&mut self) -> String {
        self.wait(|ev| match ev {
            SftpEvent::Ready { home } => Some(home),
            _ => None,
        })
    }

    fn closed(&mut self) -> Option<String> {
        self.try_wait(|ev| match ev {
            SftpEvent::Closed(e) => Some(e),
            _ => None,
        })
    }

    fn send(&self, cmd: SftpCmd) {
        self.client.cmd.send(cmd).unwrap();
    }

    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn list(&mut self, path: &str) -> (String, Vec<RemoteEntry>) {
        self.send(SftpCmd::List(path.to_string()));
        self.wait(|ev| match ev {
            SftpEvent::Listing { path, entries } => Some((path, entries)),
            _ => None,
        })
    }

    fn done(&mut self) -> String {
        self.wait(|ev| match ev {
            SftpEvent::Done(msg) => Some(msg),
            _ => None,
        })
    }

    fn error(&mut self) -> String {
        self.try_wait(|ev| match ev {
            SftpEvent::Error(e) => Some(e),
            SftpEvent::Done(msg) => panic!("se esperaba un error y ha ido bien: {msg}"),
            _ => None,
        })
    }

    /// Espera el final de la transferencia `id`; los conflictos se
    /// contestan con `answer`.
    fn finish(
        &mut self,
        id: u64,
        answer: Option<ConflictChoice>,
    ) -> (Option<String>, TransferStats) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(done) = self.finished.remove(&id) {
                return done;
            }
            match self.next(deadline) {
                Some(SftpEvent::Conflict(conflict)) if conflict.id == id => {
                    let choice = answer.expect("no se esperaba una pregunta");
                    conflict
                        .reply
                        .send(ConflictAnswer { choice, all: true })
                        .unwrap();
                }
                Some(SftpEvent::Error(e)) => panic!("error FTP: {e}"),
                Some(SftpEvent::Closed(e)) => panic!("FTP cerrado: {e:?}"),
                _ => {}
            }
        }
    }

    fn upload(
        &mut self,
        local: &Path,
        remote: &str,
        answer: Option<ConflictChoice>,
    ) -> TransferStats {
        let id = self.id();
        self.send(SftpCmd::Upload {
            id,
            local: local.to_path_buf(),
            remote: remote.to_string(),
            on_conflict: OnConflict::Ask,
        });
        let (error, stats) = self.finish(id, answer);
        assert!(error.is_none(), "subida: {error:?}");
        stats
    }

    fn download(
        &mut self,
        remote: &str,
        local: &Path,
        answer: Option<ConflictChoice>,
    ) -> TransferStats {
        let id = self.id();
        self.send(SftpCmd::Download {
            id,
            remote: remote.to_string(),
            local: local.to_path_buf(),
            on_conflict: OnConflict::Ask,
        });
        let (error, stats) = self.finish(id, answer);
        assert!(error.is_none(), "descarga: {error:?}");
        stats
    }

    fn scan(&mut self, local: &Path, remote: &str) -> SyncScan {
        let id = self.id();
        self.send(SftpCmd::SyncScan {
            id,
            local: local.to_path_buf(),
            remote: remote.to_string(),
        });
        self.wait(|ev| match ev {
            SftpEvent::SyncScanned { id: of, result } if of == id => Some(result),
            _ => None,
        })
        .expect("comparación")
    }
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 7 % 251) as u8).collect()
}

fn mode_of(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

fn set_mtime(path: &Path, secs: u64) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
        .unwrap();
}

/// Lo de siempre del explorador, en cualquiera de los tres modos.
fn exercise(env: &Env, c: &mut Client) {
    let root = env.root.display().to_string();
    // Lo que ya hay en el servidor, con nombres incómodos.
    std::fs::write(env.root.join("con espacios.txt"), "hola").unwrap();
    std::fs::create_dir_all(env.root.join("sub carpeta")).unwrap();
    std::fs::write(env.root.join(".oculto"), "x").unwrap();
    symlink("con espacios.txt", env.root.join("enlace")).unwrap();
    symlink("sub carpeta", env.root.join("enlace a carpeta")).unwrap();

    // --- Listar ---------------------------------------------------------
    let (path, entries) = c.list(&root);
    assert_eq!(path, root);
    let find = |entries: &[RemoteEntry], name: &str| -> RemoteEntry {
        entries
            .iter()
            .find(|e| e.name == name)
            .cloned()
            .unwrap_or_else(|| panic!("falta {name:?} en {entries:?}"))
    };
    let file = find(&entries, "con espacios.txt");
    assert!(!file.is_dir && !file.is_symlink && file.size == 4);
    assert_eq!(file.permissions.map(|p| p & 0o777), Some(0o644));
    assert!(find(&entries, "sub carpeta").is_dir);
    assert!(
        find(&entries, ".oculto").size == 1,
        "los ocultos también se ven"
    );
    let link = find(&entries, "enlace");
    assert!(link.is_symlink && !link.is_dir);
    let dir_link = find(&entries, "enlace a carpeta");
    assert!(dir_link.is_symlink && dir_link.is_dir, "{dir_link:?}");
    // Las carpetas, primero.
    assert!(entries[0].is_dir);

    // --- Subir y bajar (con espacios y acentos) --------------------------
    let content = pattern(3 * 1024 * 1024 + 17);
    let local = env.local("grande ñ.bin");
    std::fs::write(&local, &content).unwrap();
    let remote = env.remote("grande ñ.bin");
    let stats = c.upload(&local, &remote, None);
    assert_eq!((stats.copied, stats.bytes), (1, content.len() as u64));
    assert_eq!(
        std::fs::read(env.root.join("grande ñ.bin")).unwrap(),
        content
    );
    let back = env.local("bajado.bin");
    c.download(&remote, &back, None);
    assert_eq!(std::fs::read(&back).unwrap(), content);

    // --- Reanudar --------------------------------------------------------
    // Subida a medias: solo se envía lo que falta (APPE).
    std::fs::write(env.root.join("grande ñ.bin"), &content[..1_000_000]).unwrap();
    let stats = c.upload(&local, &remote, Some(ConflictChoice::Resume));
    assert_eq!(stats.resumed, 1);
    assert_eq!(stats.bytes, (content.len() - 1_000_000) as u64);
    assert_eq!(
        std::fs::read(env.root.join("grande ñ.bin")).unwrap(),
        content
    );
    // Descarga a medias: REST.
    std::fs::write(&back, &content[..2_000_000]).unwrap();
    let stats = c.download(&remote, &back, Some(ConflictChoice::Resume));
    assert_eq!(stats.resumed, 1);
    assert_eq!(stats.bytes, (content.len() - 2_000_000) as u64);
    assert_eq!(std::fs::read(&back).unwrap(), content);
    // Omitir no toca nada.
    let stats = c.upload(&local, &remote, Some(ConflictChoice::Skip));
    assert_eq!((stats.skipped, stats.copied), (1, 0));

    // --- Carpetas enteras, ida y vuelta -----------------------------------
    let tree = env.local("arbol");
    std::fs::create_dir_all(tree.join("a/b")).unwrap();
    std::fs::write(tree.join("a/uno.txt"), "1").unwrap();
    std::fs::write(tree.join("a/b/dos.txt"), "22").unwrap();
    std::fs::write(tree.join("vacío.txt"), "").unwrap();
    c.upload(&tree, &env.remote("arbol"), None);
    assert_eq!(
        std::fs::read_to_string(env.root.join("arbol/a/b/dos.txt")).unwrap(),
        "22"
    );
    assert_eq!(
        std::fs::metadata(env.root.join("arbol/vacío.txt"))
            .unwrap()
            .len(),
        0
    );
    let copy = env.local("copia");
    c.download(&env.remote("arbol"), &copy, None);
    assert_eq!(
        std::fs::read_to_string(copy.join("a/uno.txt")).unwrap(),
        "1"
    );
    assert_eq!(std::fs::metadata(copy.join("vacío.txt")).unwrap().len(), 0);

    // --- Crear, renombrar, permisos y borrar ------------------------------
    c.send(SftpCmd::Mkdir(env.remote("nueva")));
    c.done();
    assert!(env.root.join("nueva").is_dir());
    c.send(SftpCmd::Rename {
        from: env.remote("con espacios.txt"),
        to: env.remote("renombrado.txt"),
    });
    c.done();
    assert!(env.root.join("renombrado.txt").exists());
    c.send(SftpCmd::Chmod {
        path: env.remote("renombrado.txt"),
        mode: 0o640,
        recursive: false,
    });
    c.done();
    assert_eq!(mode_of(&env.root.join("renombrado.txt")), 0o640);
    c.send(SftpCmd::Chmod {
        path: env.remote("arbol"),
        mode: 0o700,
        recursive: true,
    });
    let msg = c.done();
    assert!(msg.contains("contenido"), "{msg}");
    assert_eq!(mode_of(&env.root.join("arbol/a/b/dos.txt")), 0o700);
    assert_eq!(mode_of(&env.root.join("arbol/a")), 0o700);
    // Lo que se ve en el listado son los permisos nuevos.
    let (_, entries) = c.list(&root);
    assert_eq!(
        find(&entries, "renombrado.txt")
            .permissions
            .map(|p| p & 0o777),
        Some(0o640)
    );

    c.send(SftpCmd::Remove {
        path: env.remote("renombrado.txt"),
        is_dir: false,
    });
    c.done();
    assert!(!env.root.join("renombrado.txt").exists());
    // Una carpeta con todo lo de dentro; el enlace se borra él, no su destino.
    symlink(
        env.root.join("sub carpeta"),
        env.root.join("arbol/a/enlace"),
    )
    .unwrap();
    c.send(SftpCmd::Remove {
        path: env.remote("arbol"),
        is_dir: true,
    });
    c.done();
    assert!(!env.root.join("arbol").exists());
    assert!(env.root.join("sub carpeta").is_dir());
    // Un error del servidor llega como error, con su texto.
    c.send(SftpCmd::Remove {
        path: env.remote("no-existe"),
        is_dir: false,
    });
    let error = c.error();
    assert!(error.contains("550"), "{error}");

    // --- Sincronizar: con la fecha bien puesta no queda nada que hacer ----
    let sync = env.local("sincro");
    std::fs::create_dir_all(sync.join("dentro")).unwrap();
    std::fs::write(sync.join("dentro/f.txt"), "contenido").unwrap();
    set_mtime(&sync.join("dentro/f.txt"), 1_600_000_123);
    std::fs::create_dir_all(env.root.join("sincro")).unwrap();
    let remote_sync = env.remote("sincro");
    let scan = c.scan(&sync, &remote_sync);
    let plan = plan_sync(&scan, SyncMode::Upload, false);
    let items: Vec<_> = plan.into_iter().filter(|i| i.op != SyncOp::None).collect();
    assert!(!items.is_empty());
    let id = c.id();
    c.send(SftpCmd::Sync {
        id,
        local: sync.clone(),
        remote: remote_sync.clone(),
        items,
    });
    let (error, _) = c.finish(id, None);
    assert!(error.is_none(), "{error:?}");
    let uploaded = env.root.join("sincro/dentro/f.txt");
    assert_eq!(std::fs::read_to_string(&uploaded).unwrap(), "contenido");
    let mtime = std::fs::metadata(&uploaded).unwrap().modified().unwrap();
    assert_eq!(
        mtime.duration_since(UNIX_EPOCH).unwrap().as_secs(),
        1_600_000_123
    );
    let again = c.scan(&sync, &remote_sync);
    let summary = SyncSummary::of(&plan_sync(&again, SyncMode::Upload, false));
    assert!(summary.nothing_to_do(), "{summary:?}");

    // --- Varias a la vez (otra conexión) y navegar mientras -----------------
    let big = env.local("varias.bin");
    std::fs::write(&big, pattern(8 * 1024 * 1024)).unwrap();
    let ids: Vec<u64> = (0..3)
        .map(|i| {
            let id = c.id();
            c.send(SftpCmd::Upload {
                id,
                local: big.clone(),
                remote: env.remote(&format!("varias-{i}.bin")),
                on_conflict: OnConflict::Replace,
            });
            id
        })
        .collect();
    let (_, entries) = c.list(&root);
    assert!(find(&entries, "sub carpeta").is_dir);
    for id in ids {
        let (error, _) = c.finish(id, None);
        assert!(error.is_none(), "{error:?}");
    }
    for i in 0..3 {
        assert_eq!(
            std::fs::metadata(env.root.join(format!("varias-{i}.bin")))
                .unwrap()
                .len(),
            8 * 1024 * 1024
        );
    }

    // --- Cancelar a medias no deja la conexión inservible -----------------
    let id = c.id();
    c.send(SftpCmd::Download {
        id,
        remote: env.remote("varias-0.bin"),
        local: env.local("cancelada.bin"),
        on_conflict: OnConflict::Replace,
    });
    c.send(SftpCmd::Cancel(id));
    let (error, _) = c.finish(id, None);
    let _ = error;
    let (_, entries) = c.list(&root);
    assert!(find(&entries, "varias-0.bin").size > 0);

    // Lo que no es de FTP se dice, no se cuelga.
    let id = c.id();
    c.send(SftpCmd::Checksums {
        id,
        local: sync.clone(),
        remote: remote_sync,
        files: vec![("dentro/f.txt".into(), 9)],
    });
    let result = c.wait(|ev| match ev {
        SftpEvent::Checksummed { id: of, result } if of == id => Some(result),
        _ => None,
    });
    assert!(result.is_err());
}

#[test]
fn explicit_ftps_with_session_reuse() {
    let Some(env) = Env::start(Mode::Explicit) else {
        return;
    };
    let mut c = Client::spawn(env.session(), Some(PASSWORD), &[]);
    let home = c.ready();
    assert_eq!(home, env.root.display().to_string());
    // Autofirmado: se pregunta una vez (y se recuerda).
    assert_eq!(c.answers.hosts(), 1);
    assert_eq!(c.plain_warnings, 0);
    exercise(&env, &mut c);
    let features = c.features.expect("la conexión dice lo que admite");
    assert_eq!(
        (features.protocol, features.ssh, features.chmod),
        ("FTPS", false, true)
    );
    // Todo fue cifrado: el servidor no vio nada en claro.
    let log = env.server_log();
    assert!(log.contains("AUTH TLS"), "{log}");
    // (La respuesta, entre comillas en el registro: «522» suelto puede ser
    // parte de un puerto.)
    assert!(
        !log.contains("\"522 "),
        "el servidor pidió reanudar TLS y no se hizo: {log}"
    );
    drop(c);

    // Otra vez: el certificado ya es de confianza.
    let mut c = Client::spawn(env.session(), Some(PASSWORD), &[]);
    c.ready();
    assert_eq!(c.answers.hosts(), 0);
}

#[test]
fn implicit_ftps() {
    let Some(env) = Env::start(Mode::Implicit) else {
        return;
    };
    let mut c = Client::spawn(env.session(), Some(PASSWORD), &[]);
    c.ready();
    assert_eq!(c.answers.hosts(), 1);
    exercise(&env, &mut c);
}

#[test]
fn plain_ftp_warns_before_sending_the_password() {
    let Some(env) = Env::start(Mode::Plain) else {
        return;
    };
    // Si se dice que no, no se llega a enviar nada.
    let mut c = Client::spawn(env.session(), Some(PASSWORD), &[]);
    c.accept_plain = false;
    let error = c.closed().unwrap_or_default();
    assert_eq!(c.plain_warnings, 1);
    assert!(error.contains("Cancelado"), "{error}");
    assert!(!env.server_log().contains("USER root"), "no se envió nada");

    let mut c = Client::spawn(env.session(), Some(PASSWORD), &[]);
    c.ready();
    assert_eq!(c.plain_warnings, 1);
    assert_eq!(c.answers.hosts(), 0, "sin TLS no hay certificado");
    assert_eq!(c.features.map(|f| f.protocol), Some("FTP"));
    exercise(&env, &mut c);

    // «No volver a avisar»: no pregunta.
    let mut session = env.session();
    session.ftp.plain_ok = true;
    let mut c = Client::spawn(session, Some(PASSWORD), &[]);
    c.ready();
    assert_eq!(c.plain_warnings, 0);
}

#[test]
fn anonymous_login() {
    let Some(env) = Env::start(Mode::Plain) else {
        return;
    };
    let mut session = env.session();
    session.ftp.anonymous = true;
    let mut c = Client::spawn(session, None, &[]);
    let home = c.ready();
    // Sin contraseña que proteger, no se avisa.
    assert_eq!(c.plain_warnings, 0);
    assert_eq!(c.answers.secrets_asked(), 0);
    let (_, entries) = c.list(&home);
    assert!(entries.iter().any(|e| e.name == "LEEME.txt"), "{entries:?}");
}

#[test]
fn wrong_password_is_asked_again_and_saved() {
    let Some(env) = Env::start(Mode::Explicit) else {
        return;
    };
    let mut c = Client::spawn(env.session(), Some("equivocada"), &[PASSWORD]);
    c.ready();
    assert_eq!(c.answers.secrets_asked(), 1);
    let message = c.answers.messages.lock().unwrap()[0].clone();
    assert!(message.contains("530"), "{message}");
    assert!(
        c.saved.iter().any(|(_, value)| value == PASSWORD),
        "se guarda la que ha valido"
    );
    // Sin contraseña guardada, se pregunta (y si se cancela, no conecta).
    let mut c = Client::spawn(env.session(), None, &[]);
    let error = c.closed().unwrap_or_default();
    assert!(error.contains("cancelada"), "{error}");
}

#[test]
fn changed_certificate_is_rejected() {
    let Some(mut env) = Env::start(Mode::Explicit) else {
        return;
    };
    let mut c = Client::spawn(env.session(), Some(PASSWORD), &[]);
    c.ready();
    drop(c);
    // El mismo servidor con otro certificado: posible suplantación.
    assert!(generate_certificate(env.dir.path(), "otro"));
    let port = env.port();
    env.launch(port, "otro");
    let mut c = Client::spawn(env.session(), Some(PASSWORD), &[]);
    let error = c.closed().unwrap_or_default();
    assert!(error.contains("HA CAMBIADO"), "{error}");
    assert_eq!(c.answers.hosts(), 0, "no se pregunta: se rechaza");
    assert!(
        !env.server_log().contains("PASS"),
        "no se envió la contraseña"
    );
}

#[test]
fn explicit_tls_is_never_downgraded() {
    let Some(env) = Env::start(Mode::Plain) else {
        return;
    };
    // Un servidor sin TLS: con «FTPS explícito» no se sigue en claro.
    let mut session = env.session();
    session.ftp.security = FtpSecurity::Explicit;
    let mut c = Client::spawn(session, Some(PASSWORD), &[]);
    let error = c.closed().unwrap_or_default();
    assert!(error.contains("AUTH TLS"), "{error}");
    assert!(!env.server_log().contains("USER root"), "no se envió nada");
}

#[test]
fn through_an_ssh_jump() {
    let Some(env) = Env::start(Mode::Explicit) else {
        return;
    };
    if find_program("sshd").is_none() {
        eprintln!("OMITIDA: hace falta sshd para el salto");
        return;
    }
    // SAFETY: las pruebas van de una en una.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", env.dir.path().join("known_hosts")) };
    let ssh_dir = env.dir.path().join("ssh");
    std::fs::create_dir_all(&ssh_dir).unwrap();
    let key = keys::generate(&ssh_dir, "id", KeyAlgorithm::Ed25519, "", None).unwrap();
    let authorized = ssh_dir.join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let (_sshd, ssh_port, _log) = start_sshd(&ssh_dir, &authorized, "");
    let jump = Session {
        name: "salto".into(),
        host: "127.0.0.1".into(),
        port: ssh_port,
        username: USER.into(),
        auth: AuthMethod::Key,
        key_path: key.path.display().to_string(),
        ..Default::default()
    };
    let via = Endpoint::direct(jump, Credentials::default());
    let mut c = Client::spawn_via(env.session(), Some(PASSWORD), &[], Some(via));
    let home = c.ready();
    // La clave del salto y el certificado del servidor FTP.
    assert_eq!(c.answers.hosts(), 2);
    // Cada canal de datos va por su propio «direct-tcpip» desde el salto.
    let content = pattern(600_000);
    let local = env.local("por el salto.bin");
    std::fs::write(&local, &content).unwrap();
    c.upload(&local, &env.remote("por el salto.bin"), None);
    assert_eq!(
        std::fs::read(env.root.join("por el salto.bin")).unwrap(),
        content
    );
    let (_, entries) = c.list(&home);
    assert!(
        entries
            .iter()
            .any(|e| e.name == "por el salto.bin" && e.size == 600_000)
    );
    let back = env.local("vuelta.bin");
    c.download(&env.remote("por el salto.bin"), &back, None);
    assert_eq!(std::fs::read(&back).unwrap(), content);
}
