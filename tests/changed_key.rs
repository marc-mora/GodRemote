//! Un servidor que no enseña la clave guardada, contra `sshd` de OpenSSH: a
//! quién se le pregunta y qué se le enseña, qué queda en `known_hosts` y si el
//! `ssh` del sistema, que usa el mismo fichero, entra después sin quejarse.
//!
//! Cada equipo es un puerto fijo detrás del que se pone un `sshd` u otro, como
//! cuando se reinstala una máquina (o cuando alguien ocupa su lugar).
//!
//! Se omite si falta `sshd` o no se ejecuta como root (lo necesita para abrir
//! sesiones).
#![cfg(unix)]

mod common;

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use common::{Killed, find_program, free_port, is_root, wait_port, write_sshd_config};
use godremote::changed_key::{Change, is_changed_key};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::sftp::follow::{self, FollowEvent, RemoteSource};
use godremote::ssh::{self, Credentials, Endpoint, PromptRequest, Prompter, Route};
use godremote::terminal::{TermBackend, TermCmd, TermEvent};
use russh::keys::{HashAlg, PublicKey};
use tokio::net::{TcpListener, TcpStream};

/// Fijan `GODREMOTE_KNOWN_HOSTS`, que es de todo el proceso: de una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const PATIENCE: Duration = Duration::from_secs(30);

/// Un puerto detrás del que hay un `sshd`, que se puede cambiar por otro.
struct Host {
    port: u16,
    target: Arc<AtomicU16>,
    cut: tokio::sync::watch::Sender<()>,
}

impl Host {
    fn new(rt: &tokio::runtime::Runtime, sshd: u16) -> Self {
        let listener = rt.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let port = listener.local_addr().unwrap().port();
        let target = Arc::new(AtomicU16::new(sshd));
        let cut = tokio::sync::watch::channel(()).0;
        let (to, cuts) = (target.clone(), cut.clone());
        rt.spawn(async move {
            while let Ok((mut client, _)) = listener.accept().await {
                let (port, mut cut) = (to.load(Ordering::SeqCst), cuts.subscribe());
                tokio::spawn(async move {
                    let mut server = TcpStream::connect(("127.0.0.1", port)).await?;
                    tokio::select! {
                        _ = tokio::io::copy_bidirectional(&mut client, &mut server) => {}
                        _ = cut.changed() => {}
                    }
                    std::io::Result::Ok(())
                });
            }
        });
        Self { port, target, cut }
    }

    /// Detrás pasa a estar otro servidor; lo que hubiera abierto se corta.
    fn becomes(&self, sshd: u16) {
        self.target.store(sshd, Ordering::SeqCst);
        let _ = self.cut.send(());
    }

    /// Cómo se escribe en `known_hosts`.
    fn name(&self) -> String {
        format!("[127.0.0.1]:{}", self.port)
    }
}

/// Lo de una prueba: su carpeta, sus claves y sus servidores.
struct Rig {
    dir: tempfile::TempDir,
    rt: tokio::runtime::Runtime,
    user: String,
    servers: Mutex<Vec<Killed>>,
    _serial: MutexGuard<'static, ()>,
}

impl Rig {
    /// `None` (y la prueba se omite) si no se puede arrancar un `sshd`.
    fn new() -> Option<Self> {
        if find_program("sshd").is_none() || !is_root() {
            eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
            return None;
        }
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: las pruebas van de una en una.
        unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
        let who = Command::new("id").arg("-un").output().unwrap();
        let rig = Self {
            rt: tokio::runtime::Runtime::new().unwrap(),
            user: String::from_utf8_lossy(&who.stdout).trim().to_string(),
            servers: Mutex::default(),
            _serial: serial,
            dir,
        };
        let client = rig.key("cliente");
        std::fs::write(rig.path("authorized_keys"), format!("{client}\n")).unwrap();
        Some(rig)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Una clave (`tipo base64`), que se crea la primera vez que se nombra. Es
    /// Ed25519, o ECDSA si lo dice su nombre.
    fn key(&self, name: &str) -> String {
        let public = self.path(&format!("{name}.pub"));
        if !public.exists() {
            let algorithm = if name.contains("ecdsa") {
                KeyAlgorithm::EcdsaP256
            } else {
                KeyAlgorithm::Ed25519
            };
            keys::generate(self.dir.path(), name, algorithm, "", None).unwrap();
        }
        let text = std::fs::read_to_string(public).unwrap();
        text.split_whitespace()
            .take(2)
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn fingerprint(&self, name: &str) -> String {
        let key = PublicKey::from_openssh(&self.key(name)).unwrap();
        key.fingerprint(HashAlg::Sha256).to_string()
    }

    /// Arranca un `sshd` que enseña esas claves y devuelve su puerto.
    fn sshd(&self, host_keys: &[&str]) -> u16 {
        let port = free_port();
        let mut config = format!(
            "Port {port}\nListenAddress 127.0.0.1\nPidFile none\nAuthorizedKeysFile {}\n\
             StrictModes no\nPermitRootLogin yes\nPasswordAuthentication no\n\
             KbdInteractiveAuthentication no\nUsePAM no\nSubsystem sftp internal-sftp\n",
            self.path("authorized_keys").display()
        );
        for name in host_keys {
            self.key(name);
            config += &format!("HostKey {}\n", self.path(name).display());
        }
        let sshd = find_program("sshd").unwrap();
        let file = self.path(&format!("sshd-{port}"));
        write_sshd_config(&sshd, &file, &config);
        let child = Command::new(sshd)
            .args(["-D", "-e", "-f"])
            .arg(&file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.servers.lock().unwrap().push(Killed(child));
        wait_port(port);
        port
    }

    fn host(&self, host_keys: &[&str]) -> Host {
        Host::new(&self.rt, self.sshd(host_keys))
    }

    fn known_hosts(&self) -> PathBuf {
        self.path("known_hosts")
    }

    /// Deja `known_hosts` con ese contenido (y sin copias de otras veces).
    fn write(&self, content: &str) {
        std::fs::write(self.known_hosts(), content).unwrap();
        let _ = std::fs::remove_file(self.path("known_hosts.old"));
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.known_hosts()).unwrap()
    }

    /// La copia que se deja al cambiar el fichero.
    fn copy(&self) -> Option<String> {
        std::fs::read_to_string(self.path("known_hosts.old")).ok()
    }

    fn endpoint(&self, name: &str, host: &Host) -> Endpoint {
        let session = Session {
            name: name.into(),
            host: "127.0.0.1".into(),
            port: host.port,
            username: self.user.clone(),
            auth: AuthMethod::Key,
            key_path: self.path("cliente").display().to_string(),
            ..Default::default()
        };
        Endpoint::direct(session, Credentials::default())
    }

    /// Conecta y abre un canal: se ha entrado de verdad. Si no, el error.
    fn connect(&self, endpoint: &Endpoint, prompter: &Prompter) -> Result<(), anyhow::Error> {
        self.rt.block_on(connect(endpoint, prompter))
    }

    /// Entra con el `ssh` del sistema, que usa el mismo fichero y no puede
    /// preguntar nada: si algo no le cuadra, no entra o se queja.
    fn system_ssh_enters(&self, host: &Host, address: &str) {
        let out = Command::new("ssh")
            .args(["-F", "none", "-p", &host.port.to_string()])
            .arg("-i")
            .arg(self.path("cliente"))
            .arg(format!(
                "-oUserKnownHostsFile={}",
                self.known_hosts().display()
            ))
            .args([
                "-oGlobalKnownHostsFile=/dev/null",
                "-oStrictHostKeyChecking=yes",
                "-oIdentitiesOnly=yes",
                "-oBatchMode=yes",
                "-oUpdateHostKeys=no",
            ])
            .arg(format!("{}@{address}", self.user))
            .arg("echo dentro")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let (stdout, stderr) = (
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        assert_eq!(stdout.trim(), "dentro", "{stderr}\n{}", self.text());
        assert_eq!(stderr, "", "{}", self.text());
    }
}

async fn connect(endpoint: &Endpoint, prompter: &Prompter) -> Result<(), anyhow::Error> {
    let connected = ssh::connect_endpoint(endpoint, prompter, &|_| {}).await?;
    connected.handle.channel_open_session().await?;
    Ok(())
}

/// Lo que se le ha preguntado a alguien.
#[derive(Default)]
struct Seen {
    changes: Mutex<Vec<Change>>,
    /// Ha llegado una pregunta con otra sin contestar.
    overlapped: std::sync::atomic::AtomicBool,
}

impl Seen {
    fn changes(&self) -> Vec<Change> {
        assert!(!self.overlapped.load(Ordering::SeqCst), "dos a la vez");
        self.changes.lock().unwrap().clone()
    }
}

/// Alguien que contesta `answer` a cada servidor que ha cambiado de clave (y
/// que no a cualquier otra cosa).
fn person(answer: impl Fn(&Change) -> bool + Send + 'static) -> (Prompter, Arc<Seen>) {
    let seen = Arc::new(Seen::default());
    let log = seen.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(request) = rx.recv() {
            if let PromptRequest::ChangedKey { change, reply } = request {
                log.changes.lock().unwrap().push(change.clone());
                let yes = answer(&change);
                if rx.try_recv().is_ok() {
                    log.overlapped.store(true, Ordering::SeqCst);
                }
                let _ = reply.send(yes);
            }
        }
    });
    (Prompter::new(tx, Arc::new(|| {})), seen)
}

/// Un `known_hosts` con de todo, y en medio la clave `key` del equipo.
fn crowded(rig: &Rig, host: &Host, key: &str) -> String {
    let other = rig.key("de-otros");
    format!(
        "# mis equipos\n\
         web.example.com,192.0.2.1 {other}\n\
         \n\
         {name} {key} puesta en enero\n\
         {name} {ecdsa}\n\
         @revoked {name} {other}\n\
         @cert-authority *.example.com {other} la autoridad\n\
         |1|F1E1KeoE/eEWhi10WpGv4OdiO6Y=|3988QV0VE8wmZL7suNrYQLITLCg= {other}\n\
         una línea que no es nada",
        name = host.name(),
        ecdsa = rig.key("otra-ecdsa"),
    )
}

#[test]
fn cancelling_leaves_everything_as_it_was() {
    let Some(rig) = Rig::new() else { return };
    let host = rig.host(&["nueva"]);
    let before = crowded(&rig, &host, &rig.key("vieja"));
    rig.write(&before);
    let (prompter, seen) = person(|_| false);
    let error = rig
        .connect(&rig.endpoint("web1", &host), &prompter.attended())
        .unwrap_err();
    assert!(is_changed_key(&error), "{error:#}");
    let error = format!("{error:#}");
    assert!(error.contains("no la has sustituido"), "{error}");
    // Se le ha enseñado qué equipo es, lo que había y lo que hay.
    let changes = seen.changes();
    let [change] = &changes[..] else {
        panic!("{changes:?}");
    };
    assert_eq!(
        (change.name.as_str(), change.host.as_str(), change.port),
        ("web1", "127.0.0.1", host.port)
    );
    assert!(!change.hop && !change.certificate);
    assert_eq!(change.saved.len(), 1);
    assert_eq!(change.saved[0].fingerprint, rig.fingerprint("vieja"));
    assert_eq!(change.received.fingerprint, rig.fingerprint("nueva"));
    assert_eq!(change.received.kind, "ssh-ed25519");
    // Y no se ha tocado nada.
    assert_eq!(rig.text(), before);
    assert_eq!(rig.copy(), None);
}

#[test]
fn replacing_changes_its_lines_and_connects() {
    let Some(rig) = Rig::new() else { return };
    let host = rig.host(&["nueva"]);
    let before = crowded(&rig, &host, &rig.key("vieja"));
    rig.write(&before);
    let web = rig.endpoint("web1", &host);
    let (prompter, seen) = person(|_| true);
    rig.connect(&web, &prompter.attended()).unwrap();
    // Ha cambiado la clave de su línea, se ha quitado la otra que tenía y ni
    // un byte más.
    let another = format!("{} {}\n", host.name(), rig.key("otra-ecdsa"));
    assert!(before.contains(&another));
    let expected = before
        .replacen(&rig.key("vieja"), &rig.key("nueva"), 1)
        .replacen(&another, "", 1);
    assert_eq!(rig.text(), expected);
    assert_eq!(rig.copy(), Some(before));
    rig.system_ssh_enters(&host, "127.0.0.1");
    // Y ya no se vuelve a preguntar.
    rig.connect(&web, &prompter.attended()).unwrap();
    rig.connect(&web, &prompter).unwrap();
    assert_eq!(seen.changes().len(), 1);
    assert_eq!(rig.text(), expected);
}

/// Las formas raras de `known_hosts`: qué queda en cada una, que el `ssh` del
/// sistema entre después y que los demás nombres sigan con su clave.
#[test]
fn every_shape_of_known_hosts_works_for_ssh_too() {
    let Some(rig) = Rig::new() else { return };
    let host = rig.host(&["nueva"]);
    let name = host.name();
    let other = format!("[otro.example.com]:{}", host.port);
    let (old, new) = (rig.key("vieja"), rig.key("nueva"));
    let shapes = [
        // Sin salto al final, y con los de Windows.
        (format!("{name} {old}"), format!("{name} {new}")),
        (
            format!("{name}\t{old} nota\r\n{other} {old}\r\n"),
            format!("{name}\t{new} nota\r\n{other} {old}\r\n"),
        ),
        // Con más nombres: los otros se quedan con la clave que tenían.
        (
            format!("{name},{other} {old} nota\n"),
            format!("{other} {old} nota\n{name} {new}\n"),
        ),
        // Con un comodín: sigue valiendo para los demás y no para este.
        (
            format!("[*]:{} {old}\n", host.port),
            format!("[*]:{port},!{name} {old}\n{name} {new}\n", port = host.port),
        ),
        // Repetida.
        (
            format!("{name} {old}\n{other} {old}\n{name} {old}\n"),
            format!("{name} {new}\n{other} {old}\n"),
        ),
    ];
    let web = rig.endpoint("web1", &host);
    for (before, expected) in shapes {
        rig.write(&before);
        let (prompter, seen) = person(|_| true);
        rig.connect(&web, &prompter.attended()).unwrap();
        assert_eq!(seen.changes().len(), 1, "{before}");
        assert_eq!(rig.text(), expected);
        assert_eq!(rig.copy(), Some(before));
        rig.system_ssh_enters(&host, "127.0.0.1");
        if expected.contains(&old) {
            let found = lines_for(&rig, &other);
            assert!(found.contains(&old) && !found.contains(&new), "{found}");
        }
    }

    // Con hash (el que pone `ssh-keygen -H`), que no dice de quién es: sigue
    // sin decirlo.
    rig.write(&format!("{other} {old}\n{name} {old}\n"));
    let hashed = Command::new("ssh-keygen")
        .arg("-H")
        .arg("-f")
        .arg(rig.known_hosts())
        .output()
        .unwrap();
    assert!(hashed.status.success());
    let before = rig.text();
    assert!(before.starts_with("|1|") && !before.contains(&name));
    let (prompter, seen) = person(|_| true);
    rig.connect(&web, &prompter.attended()).unwrap();
    assert_eq!(seen.changes().len(), 1);
    let (first, second) = before.split_once('\n').unwrap();
    assert_eq!(
        rig.text(),
        format!("{first}\n{}", second.replace(&old, &new))
    );
    rig.system_ssh_enters(&host, "127.0.0.1");
}

/// Lo que `ssh-keygen` encuentra en el fichero para ese nombre.
fn lines_for(rig: &Rig, name: &str) -> String {
    let out = Command::new("ssh-keygen")
        .args(["-F", name, "-f"])
        .arg(rig.known_hosts())
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn nobody_is_asked_if_nobody_is_waiting() {
    let Some(rig) = Rig::new() else { return };
    let host = rig.host(&["nueva"]);
    let before = format!("{} {}\n", host.name(), rig.key("vieja"));
    rig.write(&before);
    let (prompter, seen) = person(|_| true);
    let error = rig
        .connect(&rig.endpoint("web1", &host), &prompter)
        .unwrap_err();
    assert!(is_changed_key(&error), "{error:#}");
    let error = format!("{error:#}");
    // Dice qué hacer, y que no es algo que se arregle insistiendo.
    assert!(error.contains("Conéctate a él a mano"), "{error}");
    assert!(!ssh::worth_retrying(&error), "{error}");
    assert!(seen.changes().is_empty());
    assert_eq!(rig.text(), before);
}

/// Lo que va por saltos: cada equipo del camino se pregunta por separado, y se
/// dice cuál es un salto.
#[test]
fn each_hop_is_asked_about_on_its_own() {
    let Some(rig) = Rig::new() else { return };
    let (hop, target) = (rig.host(&["salto-nueva"]), rig.host(&["nueva"]));
    let before = format!(
        "{} {}\n{} {}\n",
        hop.name(),
        rig.key("salto-vieja"),
        target.name(),
        rig.key("vieja")
    );
    rig.write(&before);
    let mut endpoint = rig.endpoint("destino", &target);
    endpoint.via = Some(Box::new(rig.endpoint("bastión", &hop)));

    // Si nadie espera, el error dice que es el salto.
    let (prompter, seen) = person(|_| true);
    let error = format!("{:#}", rig.connect(&endpoint, &prompter).unwrap_err());
    assert!(error.contains("en el salto bastión"), "{error}");
    assert!(seen.changes().is_empty());

    // Aceptar el salto no acepta el destino.
    let (prompter, seen) = person(|change| change.hop);
    let error = rig.connect(&endpoint, &prompter.attended()).unwrap_err();
    assert!(is_changed_key(&error), "{error:#}");
    let asked: Vec<(String, u16, bool)> = seen
        .changes()
        .into_iter()
        .map(|c| (c.name, c.port, c.hop))
        .collect();
    assert_eq!(
        asked,
        [
            ("bastión".to_string(), hop.port, true),
            ("destino".to_string(), target.port, false)
        ]
    );
    let after_hop = before.replace(&rig.key("salto-vieja"), &rig.key("salto-nueva"));
    assert_eq!(rig.text(), after_hop);

    // Y con los dos aceptados, se llega.
    let (prompter, seen) = person(|_| true);
    rig.connect(&endpoint, &prompter.attended()).unwrap();
    assert_eq!(seen.changes().len(), 1);
    assert_eq!(
        rig.text(),
        after_hop.replace(&rig.key("vieja"), &rig.key("nueva"))
    );

    // El camino de un escritorio remoto o de un FTP son todo saltos.
    rig.write(&before);
    let (prompter, seen) = person(|_| true);
    let via = rig.endpoint("bastión", &hop);
    rig.rt
        .block_on(Route::establish(Some(&via), &prompter.attended(), &|_| {}))
        .map(|_| ())
        .unwrap();
    let changes = seen.changes();
    assert!(changes.len() == 1 && changes[0].hop, "{changes:?}");
}

/// Lo que se acepta es la huella enseñada: si el servidor cambia otra vez con la
/// pregunta abierta, se vuelve a preguntar.
#[test]
fn a_key_that_has_not_been_shown_is_never_accepted() {
    let Some(rig) = Rig::new() else { return };
    let host = Arc::new(rig.host(&["nueva"]));
    let third = rig.sshd(&["tercera"]);
    rig.write(&format!("{} {}\n", host.name(), rig.key("vieja")));
    let shown = rig.fingerprint("nueva");
    let (prompter, seen) = person({
        let host = host.clone();
        move |change| {
            // Mientras se mira la primera, el equipo pasa a ser otro.
            host.becomes(third);
            change.received.fingerprint == shown
        }
    });
    let error = rig
        .connect(&rig.endpoint("web1", &host), &prompter.attended())
        .unwrap_err();
    assert!(is_changed_key(&error), "{error:#}");
    let changes = seen.changes();
    let asked: Vec<(&str, &str)> = changes
        .iter()
        .map(|c| (&*c.saved[0].fingerprint, &*c.received.fingerprint))
        .collect();
    assert_eq!(
        asked,
        [
            (&*rig.fingerprint("vieja"), &*rig.fingerprint("nueva")),
            (&*rig.fingerprint("nueva"), &*rig.fingerprint("tercera"))
        ]
    );
    // Se guardó la que se aceptó, y no la otra.
    assert_eq!(
        rig.text(),
        format!("{} {}\n", host.name(), rig.key("nueva"))
    );
}

#[test]
fn two_tabs_at_once_are_asked_one_after_the_other() {
    let Some(rig) = Rig::new() else { return };
    let host = rig.host(&["nueva"]);
    let before = format!("{} {}\n", host.name(), rig.key("vieja"));
    let web = rig.endpoint("web1", &host);
    let both = |prompter: &Prompter| {
        let (one, two) = (prompter.attended(), prompter.attended());
        rig.rt
            .block_on(async { tokio::join!(connect(&web, &one), connect(&web, &two)) })
    };
    let slowly = |yes: bool| {
        move |_: &Change| {
            std::thread::sleep(Duration::from_millis(700));
            yes
        }
    };
    // Con la primera cancelada, la otra pregunta lo suyo.
    rig.write(&before);
    let (prompter, seen) = person(slowly(false));
    let (one, two) = both(&prompter);
    assert!(one.is_err() && two.is_err());
    assert_eq!(seen.changes().len(), 2);
    assert_eq!(rig.text(), before);
    // Con la primera aceptada ya no hay nada que preguntar: entran las dos.
    let (prompter, seen) = person(slowly(true));
    let (one, two) = both(&prompter);
    one.unwrap();
    two.unwrap();
    assert_eq!(seen.changes().len(), 1);
}

#[test]
fn a_key_of_another_type_is_not_a_way_around() {
    let Some(rig) = Rig::new() else { return };
    // Un servidor conocido por su clave ECDSA que también tiene una Ed25519
    // (que se le pediría antes): se le pide la conocida y no hay pregunta.
    let host = rig.host(&["nueva", "la-ecdsa"]);
    let saved = format!("{} {}\n", host.name(), rig.key("la-ecdsa"));
    rig.write(&saved);
    let web = rig.endpoint("web1", &host);
    let (prompter, seen) = person(|_| false);
    rig.connect(&web, &prompter.attended()).unwrap();
    assert!(seen.changes().is_empty());
    assert_eq!(rig.text(), saved);

    // Si ya no la tiene, no es un servidor nuevo: es que ha cambiado.
    host.becomes(rig.sshd(&["nueva"]));
    let error = rig.connect(&web, &prompter).unwrap_err();
    assert!(is_changed_key(&error), "{error:#}");
    let (prompter, seen) = person(|_| true);
    rig.connect(&web, &prompter.attended()).unwrap();
    let changes = seen.changes();
    assert_eq!(changes[0].saved[0].kind, "ecdsa-sha2-nistp256");
    assert_eq!(changes[0].received.kind, "ssh-ed25519");
    assert_eq!(
        rig.text(),
        format!("{} {}\n", host.name(), rig.key("nueva"))
    );
    rig.system_ssh_enters(&host, "127.0.0.1");
}

/// Un equipo del que se conocían dos claves cambia de las dos. Quien se
/// hubiera hecho con la que no se ha enseñado no puede ocupar su lugar.
#[test]
fn none_of_the_old_keys_is_good_any_more() {
    let Some(rig) = Rig::new() else { return };
    let host = rig.host(&["nueva"]);
    let line = |key: &str| format!("{} {}\n", host.name(), rig.key(key));
    rig.write(&(line("vieja") + &line("vieja-ecdsa")));
    let web = rig.endpoint("web1", &host);
    let (prompter, seen) = person(|_| true);
    rig.connect(&web, &prompter.attended()).unwrap();
    assert_eq!(seen.changes().len(), 1);
    assert_eq!(rig.text(), line("nueva"));
    host.becomes(rig.sshd(&["vieja-ecdsa"]));
    let error = rig.connect(&web, &prompter).unwrap_err();
    assert!(is_changed_key(&error), "{error:#}");
}

#[test]
fn a_revoked_key_is_not_even_asked_about() {
    let Some(rig) = Rig::new() else { return };
    let host = rig.host(&["nueva"]);
    let web = rig.endpoint("web1", &host);
    for saved in ["vieja", "nueva"] {
        let before = format!(
            "{} {}\n@revoked * {} robada\n",
            host.name(),
            rig.key(saved),
            rig.key("nueva")
        );
        rig.write(&before);
        let (prompter, seen) = person(|_| true);
        let error = rig.connect(&web, &prompter.attended()).unwrap_err();
        assert!(is_changed_key(&error), "{error:#}");
        assert!(format!("{error:#}").contains("revocada"), "{error:#}");
        assert!(seen.changes().is_empty());
        assert_eq!(rig.text(), before);
    }
}

#[test]
fn if_it_cannot_be_saved_it_does_not_connect() {
    use std::os::unix::fs::PermissionsExt;
    let Some(rig) = Rig::new() else { return };
    let host = rig.host(&["nueva"]);
    let before = format!("{} {}\n", host.name(), rig.key("vieja"));
    rig.write(&before);
    let mode = |mode| {
        std::fs::set_permissions(rig.known_hosts(), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0o444);
    let (prompter, seen) = person(|_| true);
    let error = rig
        .connect(&rig.endpoint("web1", &host), &prompter.attended())
        .unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("no se ha podido guardar"), "{error}");
    assert!(error.contains("solo lectura"), "{error}");
    assert!(!ssh::worth_retrying(&error), "{error}");
    assert_eq!(seen.changes().len(), 1);
    assert_eq!((rig.text(), rig.copy()), (before, None));
}

/// Lo que cuenta un terminal hasta que conecta o se cierra.
fn outcome(shell: &TermBackend) -> (Vec<String>, Option<Option<String>>) {
    let deadline = Instant::now() + PATIENCE;
    let mut status = vec![];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match shell.events.recv_timeout(left).expect("el terminal calla") {
            TermEvent::Status(text) => status.push(text),
            TermEvent::Connected { .. } => return (status, None),
            TermEvent::Closed(error) => return (status, Some(error)),
            _ => {}
        }
    }
}

/// Un terminal abierto a mano pregunta; cuando se corta y lo reconecta la
/// aplicación (que usa el mismo canal sin nadie que espere), no.
#[test]
fn a_reconnection_does_not_ask() {
    let Some(rig) = Rig::new() else { return };
    let host = rig.host(&["nueva"]);
    rig.write(&format!("{} {}\n", host.name(), rig.key("vieja")));
    let (prompter, seen) = person(|_| true);
    let open = |prompter: Prompter| {
        ssh::spawn_shell(
            rig.rt.handle(),
            rig.endpoint("web1", &host),
            prompter,
            80,
            24,
        )
    };
    let shell = open(prompter.attended());
    let (status, closed) = outcome(&shell);
    assert_eq!(closed, None, "{status:?}");
    let asked = status.iter().position(|s| s.contains("Esperando tu"));
    let replaced = status.iter().position(|s| s.contains("sustituida por"));
    assert!(asked.is_some() && asked < replaced, "{status:?}");
    assert_eq!(seen.changes().len(), 1);

    // Se corta, y al volver es otro.
    let before = rig.text();
    host.becomes(rig.sshd(&["tercera"]));
    let deadline = Instant::now() + PATIENCE;
    let error = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if let TermEvent::Closed(error) = shell.events.recv_timeout(left).unwrap() {
            break error.expect("se ha cortado");
        }
    };
    assert!(ssh::worth_retrying(&error), "{error}");
    let (_, closed) = outcome(&open(prompter.clone()));
    let error = closed.flatten().expect("no puede conectar");
    assert!(error.contains("no es la que tenías guardada"), "{error}");
    assert!(!ssh::worth_retrying(&error), "se reintentaría: {error}");
    assert_eq!(seen.changes().len(), 1);
    assert_eq!(rig.text(), before);
    let _ = shell.cmd.send(TermCmd::Close);
}

/// Quien cierra la pestaña ya no espera esa conexión: su pregunta se va con
/// ella, y la de la siguiente no se queda detrás.
#[test]
fn closing_the_terminal_takes_its_question_with_it() {
    let Some(rig) = Rig::new() else { return };
    let host = rig.host(&["nueva"]);
    let before = format!("{} {}\n", host.name(), rig.key("vieja"));
    rig.write(&before);
    let (tx, asked) = std::sync::mpsc::channel();
    let prompter = Prompter::new(tx, Arc::new(|| {})).attended();
    for _ in 0..2 {
        let shell = ssh::spawn_shell(
            rig.rt.handle(),
            rig.endpoint("web1", &host),
            prompter.clone(),
            80,
            24,
        );
        let Ok(PromptRequest::ChangedKey { mut reply, .. }) = asked.recv_timeout(PATIENCE) else {
            panic!("no pregunta por la clave");
        };
        drop(shell);
        rig.rt
            .block_on(async { tokio::time::timeout(PATIENCE, reply.closed()).await })
            .expect("sigue esperando la respuesta");
    }
    assert_eq!(rig.text(), before);
}

/// Seguir un fichero: la primera conexión la pide el usuario; las que se hacen
/// tras un corte, no, y ante otra clave se deja de seguir.
#[test]
fn a_followed_file_asks_once_and_gives_up_later() {
    let Some(rig) = Rig::new() else { return };
    let host = rig.host(&["nueva"]);
    rig.write(&format!("{} {}\n", host.name(), rig.key("vieja")));
    let log = rig.path("registro.log");
    std::fs::write(&log, "primera línea\n").unwrap();
    let (prompter, seen) = person(|_| true);
    let source = RemoteSource::new(
        log.display().to_string(),
        Box::new(rig.endpoint("web1", &host)),
        prompter.attended(),
    );
    let client = follow::spawn(rig.rt.handle(), source, follow::TAIL_BYTES, Arc::new(|| {}));
    let next = || client.events.recv_timeout(PATIENCE).expect("se calla");
    loop {
        match next() {
            FollowEvent::Text(text) => {
                assert_eq!(text, "primera línea\n");
                break;
            }
            FollowEvent::Closed(error) => panic!("{error:?}"),
            FollowEvent::Note(_) | FollowEvent::Restart(_) | FollowEvent::SaveSecrets(_) => {}
        }
    }
    assert_eq!(seen.changes().len(), 1);

    let before = rig.text();
    host.becomes(rig.sshd(&["tercera"]));
    let mut notes = vec![];
    let error = loop {
        match next() {
            FollowEvent::Closed(error) => break error.expect("dice por qué"),
            FollowEvent::Note(text) => notes.push(text),
            FollowEvent::Text(text) | FollowEvent::Restart(text) => panic!("{text}"),
            FollowEvent::SaveSecrets(_) => panic!("no hay ninguna contraseña"),
        }
    };
    assert!(error.contains("no es la que tenías guardada"), "{error}");
    // Lo cuenta también en la propia pestaña.
    assert_eq!(notes.last(), Some(&error), "{notes:?}");
    assert_eq!(seen.changes().len(), 1, "no se vuelve a preguntar");
    assert_eq!(rig.text(), before);
    // Y ahí se acaba: no lo intenta más.
    assert!(client.events.recv_timeout(Duration::from_secs(3)).is_err());
}
