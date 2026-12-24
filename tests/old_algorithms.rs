//! Algoritmos SSH antiguos contra `sshd` de OpenSSH, que aún los habla si se le
//! pide: con quien solo admite los viejos no se conecta sin permiso, y se dice
//! por qué; con él se entra (también por SFTP, siguiendo un fichero o a través
//! de ese equipo), y con un servidor de ahora se sigue hablando lo de ahora.
//!
//! Vale para las dos ediciones: la «SSH reforzada» no los lleva, y lo dice.
//!
//! Se omite si falta `sshd` o `ssh-keygen`, o si no se ejecuta como root (lo
//! necesita `sshd` para abrir sesiones).
#![cfg(unix)]

mod common;

use std::io::Read;
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use common::{Answers, Killed, find_program, is_root, start_sshd};
use godremote::HAS_OLD_ALGORITHMS;
use godremote::diagnostics::{self, Plan, Status};
use godremote::fleet::{self, HostJob, HostState};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session, Tunnel, TunnelKind};
use godremote::old_algorithms::{self, Agreed, Notes, Refused, Remedy, What};
use godremote::sftp::follow::{self, FollowEvent, RemoteSource};
use godremote::sftp::{self, SftpClient, SftpEvent, SftpSource};
use godremote::ssh::{self, Credentials, Endpoint, Prompter, SshHandle};
use godremote::terminal::{TermBackend, TermCmd, TermEvent};
use godremote::tunnel_manager::{self, RunState};
use russh::ChannelMsg;
use uuid::Uuid;

/// Fijan `GODREMOTE_KNOWN_HOSTS`, que es de todo el proceso: de una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const PATIENCE: Duration = Duration::from_secs(30);

/// Un switch de los de antes.
const OLD: &str = "KexAlgorithms diffie-hellman-group1-sha1\n\
                   HostKeyAlgorithms ssh-rsa\n\
                   Ciphers 3des-cbc\n\
                   MACs hmac-sha1\n\
                   PubkeyAcceptedAlgorithms ssh-rsa\n";

/// Lo de una prueba: su carpeta, sus claves y sus servidores.
struct Rig {
    dir: tempfile::TempDir,
    rt: tokio::runtime::Runtime,
    user: String,
    asked: Arc<Answers>,
    prompter: Prompter,
    servers: Mutex<Vec<Killed>>,
    _serial: MutexGuard<'static, ()>,
}

impl Rig {
    /// `None` (y la prueba se omite) si no se puede arrancar un `sshd`.
    fn new() -> Option<Self> {
        if find_program("sshd").is_none() || find_program("ssh-keygen").is_none() || !is_root() {
            eprintln!("OMITIDA: hace falta sshd, ssh-keygen y ejecutar como root");
            return None;
        }
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: las pruebas van de una en una.
        unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
        let who = Command::new("id").arg("-un").output().unwrap();
        // (Las claves nuevas se aceptan; otra cosa no hace falta preguntarla.)
        let asked = common::answers(true, &[]);
        let rig = Self {
            rt: tokio::runtime::Runtime::new().unwrap(),
            user: String::from_utf8_lossy(&who.stdout).trim().to_string(),
            prompter: common::prompter(asked.clone()),
            asked,
            servers: Mutex::default(),
            _serial: serial,
            dir,
        };
        let client = keys::generate(rig.dir.path(), "cliente", KeyAlgorithm::Ed25519, "", None);
        rig.authorize(&client.unwrap().public_openssh);
        rig.rsa_key("rsa", 2048);
        Some(rig)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Deja entrar con esa clave.
    fn authorize(&self, public: &str) {
        use std::io::Write;
        let mut file = std::fs::File::options()
            .append(true)
            .create(true)
            .open(self.path("authorized_keys"))
            .unwrap();
        writeln!(file, "{}", public.trim()).unwrap();
    }

    /// Una clave RSA, que GodRemote no genera (pero usa si se tiene).
    fn rsa_key(&self, name: &str, bits: u32) -> String {
        let out = Command::new(find_program("ssh-keygen").unwrap())
            .args(["-q", "-t", "rsa", "-b", &bits.to_string(), "-N", "", "-f"])
            .arg(self.path(name))
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        std::fs::read_to_string(self.path(&format!("{name}.pub"))).unwrap()
    }

    /// Arranca un `sshd` con eso en su configuración y devuelve su puerto.
    fn sshd(&self, config: &str) -> u16 {
        self.sshd_with_key("rsa", config)
    }

    /// Lo mismo, con esa clave RSA además de una Ed25519.
    fn sshd_with_key(&self, key: &str, config: &str) -> u16 {
        let mut servers = self.servers.lock().unwrap();
        let dir = self.path(&format!("sshd-{}", servers.len()));
        std::fs::create_dir(&dir).unwrap();
        let config = format!(
            "HostKey {}\nSubsystem sftp internal-sftp\n{config}",
            self.path(key).display()
        );
        let (server, port, _) = start_sshd(&dir, &self.path("authorized_keys"), &config);
        servers.push(server);
        port
    }

    /// Un equipo en ese puerto, con permiso para los antiguos o sin él.
    fn host(&self, name: &str, port: u16, allowed: Option<bool>) -> Session {
        Session {
            name: name.into(),
            host: "127.0.0.1".into(),
            port,
            username: self.user.clone(),
            auth: AuthMethod::Key,
            key_path: self.path("cliente").display().to_string(),
            old_algorithms: allowed,
            ..Default::default()
        }
    }

    /// Lo mismo, entrando con la clave RSA: la Ed25519 no le vale a quien solo
    /// admite `ssh-rsa`.
    fn old_host(&self, name: &str, port: u16, allowed: Option<bool>) -> Session {
        if !self.path("usuario-rsa").exists() {
            let public = self.rsa_key("usuario-rsa", 2048);
            self.authorize(&public);
        }
        Session {
            key_path: self.path("usuario-rsa").display().to_string(),
            ..self.host(name, port, allowed)
        }
    }

    fn connect(&self, endpoint: &Endpoint) -> anyhow::Result<SshHandle> {
        let connected = ssh::connect_endpoint(endpoint, &self.prompter, &|_| {});
        Ok(self.rt.block_on(connected)?.handle)
    }

    /// Lo que devuelve `cat` de lo que se le manda: pasa por el cifrado y la
    /// integridad en los dos sentidos.
    fn echo(&self, handle: &SshHandle, sent: &[u8]) -> Vec<u8> {
        self.rt.block_on(async {
            let mut channel = handle.channel_open_session().await.unwrap();
            channel.exec(true, "cat").await.unwrap();
            channel.data(sent).await.unwrap();
            channel.eof().await.unwrap();
            let mut read = vec![];
            while let Some(message) = channel.wait().await {
                if let ChannelMsg::Data { data } = message {
                    read.extend_from_slice(&data);
                }
            }
            read
        })
    }

    fn terminal(&self, endpoint: Endpoint, notes: &Notes) -> TermBackend {
        let prompter = self.prompter.noting(notes);
        ssh::spawn_shell(self.rt.handle(), endpoint, prompter, 80, 24)
    }

    fn explorer(&self, endpoint: Endpoint) -> SftpClient {
        let source = SftpSource::Connect(Box::new(endpoint));
        sftp::spawn(self.rt.handle(), source, self.prompter.clone())
    }
}

fn direct(session: Session) -> Endpoint {
    Endpoint::direct(session, Credentials::default())
}

/// `target`, pasando por `hop`.
fn through(hop: Session, target: Session) -> Endpoint {
    Endpoint {
        via: Some(Box::new(direct(hop))),
        ..direct(target)
    }
}

fn agreed(handle: &SshHandle) -> Agreed {
    handle.shared.agreed.lock().unwrap().clone().unwrap()
}

/// Por qué no se ha conectado un terminal; `None` si sí.
fn why_closed(shell: &TermBackend) -> Option<String> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match shell.events.recv_timeout(left).expect("el terminal calla") {
            TermEvent::Connected { .. } => return None,
            TermEvent::Closed(error) => return Some(error.expect("dice por qué")),
            _ => {}
        }
    }
}

/// Lo que hace un explorador: listar la carpeta de inicio o cerrarse.
fn listing(client: &SftpClient) -> Result<String, String> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match client.events.recv_timeout(left).expect("SFTP calla") {
            SftpEvent::Ready { home } => return Ok(home),
            SftpEvent::Closed(error) => return Err(error.expect("dice por qué")),
            _ => {}
        }
    }
}

/// Qué se dice que se puede hacer con un equipo que solo habla los viejos.
fn expected(allowed: bool) -> Remedy {
    if HAS_OLD_ALGORITHMS {
        assert!(!allowed, "con permiso se entra");
        Remedy::Allow
    } else {
        Remedy::OtherEdition { allowed }
    }
}

#[test]
fn a_server_with_only_the_old_ones_needs_permission() {
    let Some(rig) = Rig::new() else { return };
    let port = rig.sshd(OLD);
    let connect = |allowed| rig.connect(&direct(rig.old_host("sw-planta-2", port, allowed)));
    for denied in [None, Some(false)] {
        let error = connect(denied).err().expect("no se le ha dado permiso");
        let refused = old_algorithms::refused(&error).unwrap_or_else(|| panic!("{error:#}"));
        assert_eq!(refused.name, "sw-planta-2");
        assert_eq!(refused.remedy, expected(false));
        // Dice lo que ofrece de aquello en lo que no coinciden (en la clave
        // del servidor, sí: `ssh-rsa` se admite siempre).
        assert_eq!(
            refused.offers(),
            "Ofrece: intercambio de claves (diffie-hellman-group1-sha1); cifrado (3des-cbc); \
             integridad (hmac-sha1)."
        );
        let text = format!("{error:#}");
        assert!(
            text.contains("solo admite algoritmos SSH antiguos"),
            "{text}"
        );
        assert!(!ssh::worth_retrying(&text), "{text}");
    }
    // Se ha parado antes de preguntar nada.
    assert_eq!((rig.asked.hosts(), rig.asked.secrets_asked()), (0, 0));

    let allowed = connect(Some(true));
    if !HAS_OLD_ALGORITHMS {
        let error = allowed.err().expect("no los lleva");
        let refused = old_algorithms::refused(&error).unwrap_or_else(|| panic!("{error:#}"));
        assert_eq!(refused.remedy, expected(true));
        let text = refused.to_string();
        assert!(text.contains("«SSH reforzada» no los lleva"), "{text}");
        return;
    }
    let handle = allowed.unwrap();
    assert_eq!(rig.echo(&handle, b"dentro"), b"dentro");
    let used = handle.algorithms.used();
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].name, "sw-planta-2");
    assert_eq!(
        used[0].agreed.algorithms(),
        [
            (What::Exchange, "diffie-hellman-group1-sha1"),
            (What::HostKey, "ssh-rsa"),
            (What::Cipher, "3des-cbc"),
            (What::Mac, "hmac-sha1"),
        ]
    );
    assert_eq!(handle.algorithms.refused(), None);
}

/// No basta con que estén en la lista: con cada uno se conecta y pasan datos.
#[test]
fn each_of_the_added_ones_works() {
    let Some(rig) = Rig::new() else { return };
    if !HAS_OLD_ALGORITHMS {
        return;
    }
    // Más de un paquete, y sin que las cuentas salgan redondas.
    let data: Vec<u8> = (0..300_001u32).map(|n| (n * 7 % 251) as u8).collect();
    for (exchange, cipher, mac) in [
        ("ecdh-sha2-nistp256", "aes256-cbc", "hmac-sha1"),
        (
            "ecdh-sha2-nistp384",
            "aes192-cbc",
            "hmac-sha1-etm@openssh.com",
        ),
        ("ecdh-sha2-nistp521", "aes128-cbc", "hmac-sha1"),
        ("diffie-hellman-group14-sha1", "3des-cbc", "hmac-sha1"),
        (
            "diffie-hellman-group-exchange-sha1",
            "aes128-cbc",
            "hmac-sha1",
        ),
        (
            "diffie-hellman-group1-sha1",
            "3des-cbc",
            "hmac-sha1-etm@openssh.com",
        ),
    ] {
        let port = rig.sshd(&format!(
            "KexAlgorithms {exchange}\nCiphers {cipher}\nMACs {mac}\n"
        ));
        let handle = rig
            .connect(&direct(rig.host("equipo", port, Some(true))))
            .unwrap_or_else(|e| panic!("{exchange}, {cipher}, {mac}: {e:#}"));
        let agreed = agreed(&handle);
        assert_eq!(
            (agreed.exchange.as_str(), agreed.cipher.as_str()),
            (exchange, cipher)
        );
        assert_eq!(agreed.mac, [mac, mac]);
        assert!(
            rig.echo(&handle, &data) == data,
            "{exchange}, {cipher}, {mac}: no vuelve lo que se manda"
        );
    }
}

#[test]
fn who_speaks_something_better_keeps_speaking_it() {
    let Some(rig) = Rig::new() else { return };
    // Uno de ahora, y otro que además admite todos los viejos.
    for config in [
        "",
        "KexAlgorithms +diffie-hellman-group1-sha1,diffie-hellman-group14-sha1\n\
         HostKeyAlgorithms +ssh-rsa\n\
         Ciphers +3des-cbc,aes128-cbc,aes256-cbc\n\
         MACs +hmac-sha1\n",
    ] {
        let port = rig.sshd(config);
        let [usual, allowed] = [None, Some(true)].map(|allowed| {
            let handle = rig.connect(&direct(rig.host("nuevo", port, allowed)));
            let handle = handle.unwrap_or_else(|e| panic!("{e:#}"));
            assert_eq!(rig.echo(&handle, b"dentro"), b"dentro");
            // Y no lleva marca.
            assert_eq!(handle.algorithms.used(), []);
            agreed(&handle)
        });
        assert_eq!(allowed, usual);
        for (_, name) in allowed.algorithms() {
            assert_eq!(old_algorithms::label(name), name);
        }
    }
}

/// Lo que se ve en cada tipo de pestaña: el terminal, el explorador y un
/// fichero que se sigue.
#[test]
fn every_kind_of_tab_says_it_and_connects_with_permission() {
    let Some(rig) = Rig::new() else { return };
    let port = rig.sshd(OLD);
    let host = |allowed| rig.old_host("sw-1", port, allowed);
    let told = |text: &str, notes: &Notes| {
        assert!(
            text.contains("solo admite algoritmos SSH antiguos"),
            "{text}"
        );
        let refused: Refused = notes.refused().expect("lo sabe la pestaña");
        assert_eq!(refused.remedy, expected(false));
    };

    let notes = Notes::default();
    let shell = rig.terminal(direct(host(None)), &notes);
    told(&why_closed(&shell).expect("sin permiso"), &notes);

    let client = rig.explorer(direct(host(None)));
    told(&listing(&client).unwrap_err(), &client.algorithms);

    let log = rig.path("registro.log");
    std::fs::write(&log, "primera línea\n").unwrap();
    let follow = |allowed, notes: &Notes| {
        let source = RemoteSource::new(
            log.display().to_string(),
            Box::new(direct(host(allowed))),
            rig.prompter.noting(notes),
        );
        follow::spawn(rig.rt.handle(), source, follow::TAIL_BYTES, Arc::new(|| {}))
    };
    let notes = Notes::default();
    let client = follow(None, &notes);
    let error = loop {
        match client.events.recv_timeout(PATIENCE).expect("se calla") {
            FollowEvent::Closed(error) => break error.expect("dice por qué"),
            FollowEvent::Text(text) => panic!("{text}"),
            FollowEvent::Note(_) | FollowEvent::Restart(_) | FollowEvent::SaveSecrets(_) => {}
        }
    };
    told(&error, &notes);
    // Y no lo vuelve a intentar.
    assert!(client.events.recv_timeout(Duration::from_secs(3)).is_err());

    if !HAS_OLD_ALGORITHMS {
        return;
    }
    let in_use = |notes: &Notes| {
        assert_eq!(notes.refused(), None);
        assert_eq!(notes.used().len(), 1);
    };
    let notes = Notes::default();
    let shell = rig.terminal(direct(host(Some(true))), &notes);
    assert_eq!(why_closed(&shell), None);
    in_use(&notes);
    let _ = shell.cmd.send(TermCmd::Close);

    let client = rig.explorer(direct(host(Some(true))));
    assert!(listing(&client).is_ok());
    in_use(&client.algorithms);
    // Otro explorador, sobre una conexión que ya estaba hecha.
    let handle = rig.connect(&direct(host(Some(true)))).unwrap();
    let source = SftpSource::Existing(handle);
    let client = sftp::spawn(rig.rt.handle(), source, rig.prompter.clone());
    assert!(listing(&client).is_ok());
    in_use(&client.algorithms);

    let notes = Notes::default();
    let client = follow(Some(true), &notes);
    loop {
        match client.events.recv_timeout(PATIENCE).expect("se calla") {
            FollowEvent::Text(text) => break assert_eq!(text, "primera línea\n"),
            FollowEvent::Closed(error) => panic!("{error:?}"),
            FollowEvent::Note(_) | FollowEvent::Restart(_) | FollowEvent::SaveSecrets(_) => {}
        }
    }
    in_use(&notes);
}

/// Lo que conecta sin pestaña: un túnel del gestor y una orden en varios
/// equipos.
#[test]
fn a_tunnel_and_a_command_on_several_hosts_use_it_too() {
    let Some(rig) = Rig::new() else { return };
    let port = rig.sshd(OLD);
    let host = |name: &str, allowed| direct(rig.old_host(name, port, allowed));
    let told = |state: String| {
        assert!(
            state.contains("solo admite algoritmos SSH antiguos"),
            "{state}"
        );
    };

    let listen_port = common::free_port();
    let tunnel = |allowed| {
        // Lleva al propio servidor, que saluda en cuanto se llega a él.
        let tunnel = Tunnel {
            kind: TunnelKind::Local,
            listen_host: "127.0.0.1".into(),
            listen_port,
            target_host: "127.0.0.1".into(),
            target_port: port,
        };
        let endpoint = host("sw-1", allowed);
        let prompter = rig.prompter.clone();
        let mut running = tunnel_manager::spawn(rig.rt.handle(), endpoint, tunnel, prompter);
        let deadline = Instant::now() + PATIENCE;
        while matches!(running.state, RunState::Connecting(_)) {
            assert!(Instant::now() < deadline, "{:?}", running.state);
            std::thread::sleep(Duration::from_millis(50));
            running.poll();
        }
        running
    };
    told(format!("{:?}", tunnel(None).state));

    let jobs = [("sin-permiso", None), ("con-permiso", Some(true))];
    let jobs = jobs.map(|(name, allowed)| HostJob {
        id: Uuid::new_v4(),
        name: name.into(),
        endpoint: host(name, allowed),
        command: "echo dentro".into(),
    });
    let mut run = fleet::run(
        rig.rt.handle(),
        jobs.into(),
        rig.prompter.clone(),
        2,
        PATIENCE,
    );
    while !run.is_finished() {
        std::thread::sleep(Duration::from_millis(50));
        run.poll();
    }
    let [denied, allowed] = [0, 1].map(|n| &run.hosts[n]);
    assert!(matches!(denied.state, HostState::Failed(_)));
    told(format!("{:?}", denied.state));

    if !HAS_OLD_ALGORITHMS {
        told(format!("{:?}", allowed.state));
        return;
    }
    assert!(allowed.state.is_success(), "{:?}", allowed.state);
    assert_eq!(allowed.output.trim(), "dentro");
    let running = tunnel(Some(true));
    assert_eq!(running.state, RunState::Active);
    let mut greeting = [0; 8];
    let mut stream = TcpStream::connect(("127.0.0.1", listen_port)).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    stream.read_exact(&mut greeting).unwrap();
    assert_eq!(&greeting, b"SSH-2.0-");
}

/// Cada equipo de la cadena, con su permiso.
#[test]
fn a_jump_host_needs_its_own_permission() {
    let Some(rig) = Rig::new() else { return };
    let (old, new) = (rig.sshd(OLD), rig.sshd(""));
    let route = |hop_allowed, target_allowed| {
        through(
            rig.old_host("salto-viejo", old, hop_allowed),
            rig.host("destino", new, target_allowed),
        )
    };
    // Que lo tenga el destino no le sirve al salto, y se dice cuál es.
    let endpoint = route(None, Some(true));
    let hop = endpoint.via.as_ref().unwrap().session.id;
    let notes = Notes::default();
    let shell = rig.terminal(endpoint, &notes);
    let error = why_closed(&shell).expect("el salto no tiene permiso");
    assert!(error.contains("salto-viejo"), "{error}");
    assert!(
        error.contains("solo admite algoritmos SSH antiguos"),
        "{error}"
    );
    assert!(!ssh::worth_retrying(&error), "{error}");
    let refused = notes.refused().expect("lo sabe la pestaña");
    assert_eq!((refused.host, refused.name.as_str()), (hop, "salto-viejo"));
    assert_eq!(refused.remedy, expected(false));

    // Al revés: el que solo habla los viejos es el destino.
    let endpoint = |allowed| {
        through(
            rig.host("salto-nuevo", new, None),
            rig.old_host("sw-lejano", old, allowed),
        )
    };
    let error = rig.connect(&endpoint(None)).err().expect("sin permiso");
    let refused = old_algorithms::refused(&error).unwrap_or_else(|| panic!("{error:#}"));
    assert_eq!(refused.name, "sw-lejano");

    if !HAS_OLD_ALGORITHMS {
        return;
    }
    // Con el del salto, el destino habla lo suyo.
    let handle = rig.connect(&route(Some(true), None)).unwrap();
    assert_eq!(rig.echo(&handle, b"dentro"), b"dentro");
    let used = handle.algorithms.used();
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].name, "salto-viejo");
    for (_, name) in agreed(&handle).algorithms() {
        assert_eq!(old_algorithms::label(name), name);
    }

    let handle = rig.connect(&endpoint(Some(true))).unwrap();
    assert_eq!(rig.echo(&handle, b"dentro"), b"dentro");
    let used = handle.algorithms.used();
    assert_eq!(used.len(), 1);
    assert_eq!(used[0].name, "sw-lejano");
}

/// La clave del usuario, contra un servidor que solo admite firmas `ssh-rsa`
/// (con SHA-1). No depende del permiso: la firma es del usuario, y se usa lo
/// mejor que admita el servidor.
#[test]
fn an_rsa_user_key_enters_where_only_ssh_rsa_is_known() {
    let Some(rig) = Rig::new() else { return };
    let port = rig.sshd("PubkeyAcceptedAlgorithms ssh-rsa\n");
    let handle = rig.connect(&direct(rig.old_host("equipo", port, None)));
    let handle = handle.unwrap_or_else(|e| panic!("{e:#}"));
    assert_eq!(rig.echo(&handle, b"dentro"), b"dentro");
}

/// Los equipos viejos tienen claves cortas.
#[test]
fn a_1024_bit_host_key_is_accepted() {
    let Some(rig) = Rig::new() else { return };
    rig.rsa_key("rsa-corta", 1024);
    let port = rig.sshd_with_key("rsa-corta", "HostKeyAlgorithms ssh-rsa\n");
    let handle = rig.connect(&direct(rig.host("equipo", port, Some(true))));
    let handle = handle.unwrap_or_else(|e| panic!("{e:#}"));
    assert_eq!(agreed(&handle).host_key, "ssh-rsa");
    // (La reforzada también admite `ssh-rsa`, pero ahí no hay nada permitido
    // que señalar.)
    let marked = !handle.algorithms.used().is_empty();
    assert_eq!(marked, HAS_OLD_ALGORITHMS);
}

#[test]
fn the_diagnosis_says_it() {
    let Some(rig) = Rig::new() else { return };
    let port = rig.sshd(OLD);
    let diagnose = |allowed| {
        let mut plan = Plan::new(rig.old_host("sw-1", port, allowed), Credentials::default());
        plan.test_auth = true;
        rig.rt
            .block_on(diagnostics::run(plan, &rig.prompter))
            .report
    };
    let report = diagnose(None);
    let text = report.text(false);
    let greeting = report
        .step("Saludo SSH")
        .unwrap_or_else(|| panic!("{text}"));
    assert_eq!(greeting.status, Status::Fail, "{text}");
    assert!(text.contains("cifrado (3des-cbc)"), "{text}");
    assert!(
        text.contains("solo admite algoritmos SSH antiguos"),
        "{text}"
    );
    let remedy = if HAS_OLD_ALGORITHMS {
        "«Permitir algoritmos SSH antiguos»"
    } else {
        "La edición completa sí"
    };
    assert!(text.contains(remedy), "{text}");
    assert!(
        !text.contains("Algoritmos SSH antiguos: permitidos"),
        "{text}"
    );

    let text = diagnose(Some(true)).text(false);
    if HAS_OLD_ALGORITHMS {
        assert!(
            text.contains("Algoritmos SSH antiguos: permitidos\n"),
            "{text}"
        );
        assert!(text.contains("Cifrado: 3des-cbc (antiguo)"), "{text}");
        assert!(text.contains("Todo correcto"), "{text}");
    } else {
        assert!(
            text.contains("permitidos, pero esta edición no los lleva"),
            "{text}"
        );
        assert!(text.contains("usa la edición completa"), "{text}");
    }
}
