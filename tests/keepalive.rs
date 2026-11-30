//! Keepalive de las conexiones contra un `sshd` real de OpenSSH, con tiempos
//! cortos:
//!
//! - una sesión sin tráfico sigue viva más allá de un `ClientAliveInterval`
//!   corto del servidor (con el keepalive propio y sin él): GodRemote
//!   contesta a sus comprobaciones;
//! - con el keepalive propio, una conexión que deja de contestar (un proxy
//!   TCP en medio que deja de reenviar sin cerrar nada) se da por perdida en
//!   unos `intervalo × (máximo + 1)` segundos, con un error que la
//!   reconexión automática reintenta;
//! - con «0 sin respuesta» se siguen mandando, pero nunca se da por perdida;
//! - el keepalive de TCP de Telnet, VNC, RDP y FTP queda puesto en el
//!   socket.
//!
//! Se omite si no hay `sshd` o no se ejecuta como root.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::{answers, find_program, is_root, prompter, start_sshd};
use godremote::keepalive::Keepalive;
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{self, Credentials, Endpoint};
use godremote::terminal::{TermBackend, TermCmd, TermEvent};

/// Las pruebas de este fichero arrancan servidores en puertos libres.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Un `sshd` de pruebas con una clave para entrar.
struct Server {
    _sshd: common::Killed,
    _dir: tempfile::TempDir,
    port: u16,
    session: Session,
}

fn server(extra: &str) -> Option<Server> {
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
    let authorized = dir.path().join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let (sshd, port, _log) = start_sshd(dir.path(), &authorized, extra);
    let user = String::from_utf8_lossy(
        &std::process::Command::new("id")
            .arg("-un")
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();
    let session = Session {
        name: "keepalive".into(),
        host: "127.0.0.1".into(),
        port,
        username: user,
        auth: AuthMethod::Key,
        key_path: key.path.display().to_string(),
        ..Default::default()
    };
    Some(Server {
        _sshd: sshd,
        _dir: dir,
        port,
        session,
    })
}

/// Lee de la shell hasta que la salida contenga `needle`.
fn wait_output(backend: &TermBackend, output: &mut String, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !output.contains(needle) {
        match backend
            .events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            Ok(TermEvent::Data(d)) => output.push_str(&String::from_utf8_lossy(&d)),
            Ok(TermEvent::Status(s)) => output.push_str(&format!("[{s}]\n")),
            Ok(TermEvent::Connected(_)) => output.push_str("[Conectado]\n"),
            Ok(TermEvent::Closed(e)) => panic!("sesión cerrada: {e:?}\n{output}"),
            Ok(_) => {}
            Err(_) => panic!("no apareció {needle:?} en:\n{output}"),
        }
    }
}

/// Espera sin tráfico del usuario `idle` y falla si la sesión se cierra
/// entretanto.
fn stay_idle(backend: &TermBackend, output: &mut String, idle: Duration) {
    let until = Instant::now() + idle;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        match backend.events.recv_timeout(left) {
            Ok(TermEvent::Data(d)) => output.push_str(&String::from_utf8_lossy(&d)),
            Ok(TermEvent::Closed(e)) => {
                panic!("la sesión se cerró sin tráfico del usuario: {e:?}\n{output}")
            }
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return,
            Err(e) => panic!("{e}"),
        }
    }
}

fn shell(rt: &tokio::runtime::Runtime, session: Session) -> TermBackend {
    ssh::spawn_shell(
        rt.handle(),
        Endpoint::direct(session, Credentials::default()),
        prompter(answers(true, &[])),
        80,
        24,
    )
}

/// Comprueba que la shell sigue contestando.
fn still_alive(backend: &TermBackend, output: &mut String, tag: &str) {
    let command = format!("echo {tag}-$((40+2))\n");
    backend
        .cmd
        .send(TermCmd::Input(command.into_bytes()))
        .unwrap();
    wait_output(backend, output, &format!("{tag}-42"));
}

#[test]
fn idle_session_outlives_a_short_client_alive_interval() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // El servidor da por muerto al cliente que no contesta a 2 comprobaciones
    // seguidas, una por segundo.
    let Some(server) = server("ClientAliveInterval 1\nClientAliveCountMax 2\n") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: las pruebas de este fichero van de una en una.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let rt = tokio::runtime::Runtime::new().unwrap();
    for (tag, keepalive) in [
        // El de siempre (sin tráfico, el servidor pregunta antes).
        ("normal", Keepalive::default()),
        // Más rápido que el servidor.
        (
            "rapido",
            Keepalive {
                interval: 1,
                max: 3,
            },
        ),
        // Sin keepalive propio: solo se contesta al del servidor.
        ("sin", Keepalive::OFF),
    ] {
        let session = Session {
            keepalive: Some(keepalive),
            ..server.session.clone()
        };
        let backend = shell(&rt, session);
        let mut output = String::new();
        wait_output(&backend, &mut output, "[Conectado]");
        still_alive(&backend, &mut output, tag);
        // Mucho más que intervalo × máximo del servidor (2 s).
        stay_idle(&backend, &mut output, Duration::from_secs(8));
        still_alive(&backend, &mut output, tag);
        let _ = backend.cmd.send(TermCmd::Close);
    }
}

/// Proxy TCP que, al pedírselo, deja de reenviar en los dos sentidos sin
/// cerrar nada: lo que llega se lee y se tira, como una red que se ha caído
/// sin avisar.
struct BlackHole {
    port: u16,
    forward: Arc<AtomicBool>,
}

impl BlackHole {
    fn start(target: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let forward = Arc::new(AtomicBool::new(true));
        let flag = forward.clone();
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let Ok(upstream) = TcpStream::connect(("127.0.0.1", target)) else {
                    continue;
                };
                for (mut from, mut to) in [
                    (client.try_clone().unwrap(), upstream.try_clone().unwrap()),
                    (upstream, client),
                ] {
                    let flag = flag.clone();
                    std::thread::spawn(move || {
                        let mut buf = [0u8; 16 * 1024];
                        while let Ok(n) = from.read(&mut buf) {
                            if n == 0 {
                                break;
                            }
                            if flag.load(Ordering::SeqCst) && to.write_all(&buf[..n]).is_err() {
                                break;
                            }
                        }
                        // (Al acabar no se cierra el otro lado: las conexiones
                        // muertas se quedan así.)
                        std::thread::park();
                    });
                }
            }
        });
        Self { port, forward }
    }

    fn cut(&self) {
        self.forward.store(false, Ordering::SeqCst);
    }
}

/// Espera a que la sesión se cierre; devuelve el error y cuánto ha tardado.
fn wait_closed(backend: &TermBackend, limit: Duration) -> (Option<String>, Duration) {
    let started = Instant::now();
    loop {
        let left = limit.saturating_sub(started.elapsed());
        match backend.events.recv_timeout(left) {
            Ok(TermEvent::Closed(e)) => return (e, started.elapsed()),
            Ok(_) => {}
            Err(_) => panic!("la conexión cortada no se dio por perdida en {limit:?}"),
        }
    }
}

#[test]
fn a_connection_that_stops_answering_is_given_up() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let Some(server) = server("") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: las pruebas de este fichero van de una en una.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let hole = BlackHole::start(server.port);
    let keepalive = Keepalive {
        interval: 1,
        max: 2,
    };
    let session = Session {
        port: hole.port,
        keepalive: Some(keepalive),
        ..server.session.clone()
    };
    let backend = shell(&rt, session);
    let mut output = String::new();
    wait_output(&backend, &mut output, "[Conectado]");
    still_alive(&backend, &mut output, "antes");
    hole.cut();
    let (error, took) = wait_closed(&backend, Duration::from_secs(30));
    let error = error.expect("una conexión perdida acaba con un error");
    // Unos intervalo × (máximo + 1) = 3 s; con margen para una máquina
    // cargada, pero lejos de los minutos que tardaría TCP.
    assert!(took >= Duration::from_secs(2), "{took:?}");
    assert!(took < Duration::from_secs(15), "{took:?}");
    // La reconexión automática lo reintenta.
    assert!(ssh::worth_retrying(&error), "{error}");
    assert_eq!(keepalive.gives_up_after(), Some(Duration::from_secs(3)));
}

#[test]
fn zero_unanswered_never_gives_up() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let Some(server) = server("") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: las pruebas de este fichero van de una en una.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let hole = BlackHole::start(server.port);
    let session = Session {
        port: hole.port,
        keepalive: Some(Keepalive {
            interval: 1,
            max: 0,
        }),
        ..server.session.clone()
    };
    let backend = shell(&rt, session);
    let mut output = String::new();
    wait_output(&backend, &mut output, "[Conectado]");
    hole.cut();
    // Sin respuesta durante bastante más que varios intervalos: sigue.
    stay_idle(&backend, &mut output, Duration::from_secs(6));
    let _ = backend.cmd.send(TermCmd::Close);
}

/// Acepta cualquier clave de servidor (solo para la prueba de russh suelto).
struct AnyKey;

impl russh::client::Handler for AnyKey {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _key: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(true)
    }
}

/// russh cambia las claves de la sesión cada hora (como PuTTY); un servidor
/// que lo llevara mal cortaría las sesiones a la hora justa. Con OpenSSH no:
/// aquí se cambian cada segundo, con keepalive, durante una orden larga.
#[test]
fn rekeying_does_not_cut_a_quiet_session() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let Some(server) = server("") else {
        return;
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let out = rt.block_on(async {
        let mut config = Keepalive {
            interval: 1,
            max: 2,
        }
        .ssh_config();
        config.limits.rekey_time_limit = Duration::from_secs(1);
        let mut handle =
            russh::client::connect(Arc::new(config), ("127.0.0.1", server.port), AnyKey)
                .await
                .unwrap();
        let key = russh::keys::load_secret_key(&server.session.key_path, None).unwrap();
        let auth = handle
            .authenticate_publickey(
                &server.session.username,
                russh::keys::PrivateKeyWithHashAlg::new(Arc::new(key), None),
            )
            .await
            .unwrap();
        assert!(auth.success());
        let mut channel = handle.channel_open_session().await.unwrap();
        channel.exec(true, "sleep 6; echo fin").await.unwrap();
        let mut out = Vec::new();
        while let Some(msg) = channel.wait().await {
            if let russh::ChannelMsg::Data { data } = msg {
                out.extend_from_slice(&data);
            }
        }
        String::from_utf8_lossy(&out).to_string()
    });
    assert_eq!(out.trim(), "fin");
}

/// Una shell con TMOUT (habitual en servidores endurecidos) se va sola tras
/// un rato sin teclear: es un final ordenado, que el keepalive no puede
/// evitar ni la reconexión debe deshacer. El terminal lo explica.
#[test]
fn the_server_shell_logging_out_is_explained() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let Some(server) = server("") else {
        return;
    };
    if find_program("bash").is_none() {
        eprintln!("OMITIDA: hace falta bash");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: las pruebas de este fichero van de una en una.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let backend = shell(&rt, server.session.clone());
    let mut output = String::new();
    wait_output(&backend, &mut output, "[Conectado]");
    // (Las comillas partidas: el eco de la orden no es el indicador.)
    let command = "exec env TMOUT=2 PS1='prepa''rado$ ' bash --norc -i\n";
    backend
        .cmd
        .send(TermCmd::Input(command.as_bytes().to_vec()))
        .unwrap();
    wait_output(&backend, &mut output, "preparado$ ");
    let mut statuses = vec![];
    let deadline = Instant::now() + Duration::from_secs(20);
    let closed = loop {
        match backend
            .events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            Ok(TermEvent::Data(d)) => output.push_str(&String::from_utf8_lossy(&d)),
            Ok(TermEvent::Status(s)) => statuses.push(s),
            Ok(TermEvent::Closed(e)) => break e,
            Ok(_) => {}
            Err(_) => panic!("la shell con TMOUT no terminó:\n{output}"),
        }
    };
    assert!(output.contains("auto-logout"), "{output}");
    // Un final ordenado: no se reintenta.
    assert_eq!(closed, None);
    assert!(
        statuses.iter().any(|s| s.contains("TMOUT")),
        "falta la explicación: {statuses:?}"
    );
}
