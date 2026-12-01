//! Navegador tunelizado, de verdad: un servidor HTTP mínimo hace de «web
//! del servidor», GodRemote levanta su proxy SOCKS5 sobre un `sshd` real y
//! un Chromium de verdad, en modo headless y con las banderas que construye
//! [`godremote::browser::flags`], entra en `http://localhost:PUERTO` y
//! recibe esa página.
//!
//! Y la parte que protege el truco: con las MISMAS banderas menos
//! `--proxy-bypass-list=<-loopback>`, la página NO llega, porque Chromium no
//! manda `localhost` al proxy y lo resuelve él.
//!
//! Se omite si falta `sshd`, si no se ejecuta como root o si no hay ningún
//! navegador basado en Chromium.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::{Killed, answers, find_program, free_port, is_root, prompter, start_sshd};
use godremote::browser::{self, BrowserState, Launch, RunningBrowser, Source};
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{Credentials, Endpoint};

/// Lo que tiene que aparecer en la página para que la prueba la reconozca.
const MARK: &str = "GODREMOTE-TUNEL-OK";

/// Servidor HTTP mínimo en 127.0.0.1 («el 8006 del servidor»): contesta
/// siempre la misma página. Devuelve su puerto.
fn web_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                // Basta con leer algo: la petición no se interpreta.
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let body = format!(
                    "<html><head><title>{MARK}</title></head><body><h1 id=\"marca\">{MARK}</h1></body></html>"
                );
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            });
        }
    });
    port
}

/// El Chromium con el que se prueba: el de este entorno o el que haya
/// instalado.
fn chromium() -> Option<PathBuf> {
    let bundled = Path::new("/opt/pw-browsers/chromium");
    if bundled.is_file() {
        return Some(bundled.to_path_buf());
    }
    browser::detect()
}

/// Lanza el navegador en modo headless con las banderas indicadas y
/// devuelve el HTML que ha recibido.
fn dump_dom(program: &Path, flags: &[String], rules: &str, out: &Path) -> String {
    let file = std::fs::File::create(out).unwrap();
    let mut child = Killed(
        Command::new(program)
            .args([
                "--headless",
                "--dump-dom",
                "--no-sandbox",
                "--disable-gpu",
                "--disable-dev-shm-usage",
            ])
            // Harness de la prueba: en ESTA máquina, «localhost» apunta a un
            // puerto cerrado. Así el camino directo (sin el proxy) se
            // distingue del que pasa por el túnel, donde el nombre lo
            // resuelve el servidor y la regla no se aplica.
            .arg(rules)
            .args(flags)
            .stdin(Stdio::null())
            .stdout(Stdio::from(file))
            .stderr(Stdio::null())
            .spawn()
            .expect("chromium"),
    );
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        if child.0.try_wait().unwrap().is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "el navegador no terminó");
        std::thread::sleep(Duration::from_millis(100));
    }
    std::fs::read_to_string(out).unwrap_or_default()
}

/// Espera a que el navegador llegue a un estado que no sea «abriéndose».
fn settle(running: &mut RunningBrowser) -> BrowserState {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        running.poll();
        if !matches!(running.state, BrowserState::Starting(_)) {
            return running.state.clone();
        }
        assert!(
            Instant::now() < deadline,
            "el navegador se quedó en {:?}",
            running.state
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Pide al proxy SOCKS5 una conexión con `host:port` y devuelve si la ha
/// aceptado.
fn socks5_connect(socks: u16, host: &str, port: u16) -> Option<TcpStream> {
    let mut stream = TcpStream::connect(("127.0.0.1", socks)).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    stream.write_all(&[5, 1, 0]).ok()?;
    let mut hello = [0u8; 2];
    stream.read_exact(&mut hello).ok()?;
    assert_eq!(hello, [5, 0]);
    let mut request = vec![5, 1, 0, 3, host.len() as u8];
    request.extend_from_slice(host.as_bytes());
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request).ok()?;
    let mut reply = [0u8; 10];
    stream.read_exact(&mut reply).ok()?;
    (reply[1] == 0).then_some(stream)
}

/// Una sesión SSH de pruebas con su clave, y el `sshd` que la atiende.
fn test_host(dir: &Path) -> (Killed, Session) {
    let key =
        godremote::keys::generate(dir, "id", godremote::keys::KeyAlgorithm::Ed25519, "", None)
            .unwrap();
    let authorized = dir.join("authorized_keys");
    std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
    let (sshd, port, _log) = start_sshd(dir, &authorized, "AllowTcpForwarding yes\n");
    let user = String::from_utf8_lossy(&Command::new("id").arg("-un").output().unwrap().stdout)
        .trim()
        .to_string();
    let session = Session {
        name: "servidor".into(),
        host: "127.0.0.1".into(),
        port,
        username: user,
        auth: AuthMethod::Key,
        key_path: key.path.display().to_string(),
        ..Default::default()
    };
    (sshd, session)
}

/// Lo que pide el usuario: en el navegador, `localhost:PUERTO` es el del
/// servidor elegido.
#[test]
fn localhost_in_the_browser_is_the_servers() {
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let Some(program) = chromium() else {
        eprintln!("OMITIDA: no hay ningún navegador basado en Chromium");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: antes de crear hilos propios de la prueba.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", dir.path().join("known_hosts")) };
    let (_sshd, session) = test_host(dir.path());

    // «La web del servidor» y el proxy SOCKS5 de GodRemote sobre el sshd.
    let web = web_server();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let endpoint = Endpoint::direct(session.clone(), Credentials::default());
    // Un programa que no es un navegador: solo mantiene el túnel abierto
    // mientras la prueba lanza el Chromium de verdad con sus banderas.
    let stub = dir.path().join("stub.sh");
    std::fs::write(&stub, "#!/bin/sh\nexec sleep 300\n").unwrap();
    let mut permissions = std::fs::metadata(&stub).unwrap().permissions();
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(0o755);
    }
    std::fs::set_permissions(&stub, permissions).unwrap();
    let launch = Launch {
        profile: dir.path().join("perfil-tunel"),
        url: String::new(),
        no_address_bar: false,
    };
    let mut running = browser::spawn(
        rt.handle(),
        Source::Connect(Box::new(endpoint)),
        stub.clone(),
        launch.clone(),
        prompter(answers(true, &[])),
    );
    let socks = match settle(&mut running) {
        BrowserState::Open(port) => port,
        other => panic!("el navegador no se abrió: {other:?}"),
    };
    // El proxy escucha solo en 127.0.0.1 y pasa el nombre al servidor.
    assert!(socks5_connect(socks, "localhost", web).is_some());

    // --- Las banderas de verdad, con un Chromium de verdad -----------------
    let closed = free_port();
    let rules = format!("--host-resolver-rules=MAP localhost 127.0.0.1:{closed}");
    let url = format!("http://localhost:{web}/");

    // 1. Con el bypass de loopback: la página del servidor llega.
    let good = Launch {
        profile: dir.path().join("perfil-con-bypass"),
        url: url.clone(),
        no_address_bar: false,
    };
    let flags = browser::flags(&good, socks);
    assert!(flags.contains(&"--proxy-bypass-list=<-loopback>".to_string()));
    let dom = dump_dom(&program, &flags, &rules, &dir.path().join("con.html"));
    assert!(
        dom.contains(MARK),
        "la página del servidor no llegó por el túnel:\n{dom}"
    );

    // 2. Sin él: Chromium no manda «localhost» al proxy, lo resuelve él
    //    (donde la regla de la prueba apunta a un puerto cerrado) y no llega
    //    nada. Las mismas banderas menos esa.
    let without: Vec<String> = browser::flags(
        &Launch {
            profile: dir.path().join("perfil-sin-bypass"),
            ..good.clone()
        },
        socks,
    )
    .into_iter()
    .filter(|flag| !flag.starts_with("--proxy-bypass-list"))
    .collect();
    let dom = dump_dom(&program, &without, &rules, &dir.path().join("sin.html"));
    assert!(
        !dom.contains(MARK),
        "sin --proxy-bypass-list la página NO debía llegar:\n{dom}"
    );

    // 3. Y que lo de arriba no pasa por un navegador que no arranca: con las
    //    mismas banderas sin el bypass, pero con la regla apuntando al
    //    servidor de verdad, el camino directo sí trae la página. O sea, sin
    //    el bypass Chromium resuelve y conecta él, que es justo el problema.
    let direct: Vec<String> = browser::flags(
        &Launch {
            profile: dir.path().join("perfil-directo"),
            ..good
        },
        socks,
    )
    .into_iter()
    .filter(|flag| !flag.starts_with("--proxy-bypass-list"))
    .collect();
    let dom = dump_dom(
        &program,
        &direct,
        &format!("--host-resolver-rules=MAP localhost 127.0.0.1:{web}"),
        &dir.path().join("directo.html"),
    );
    assert!(
        dom.contains(MARK),
        "el navegador no llegó ni por el camino directo: ¿arrancó?\n{dom}"
    );

    // --- Al cerrarlo, el túnel se va con él --------------------------------
    running.stop();
    let deadline = Instant::now() + Duration::from_secs(20);
    while TcpStream::connect(("127.0.0.1", socks)).is_ok() {
        assert!(
            Instant::now() < deadline,
            "el proxy SOCKS5 sigue escuchando en {socks}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// El navegador se cierra solo cuando se cierra su ventana, y entonces su
/// túnel también. (Con un programa de pruebas en lugar de un navegador: lo
/// que se comprueba es el ciclo de vida.)
#[test]
fn closing_the_window_closes_the_tunnel() {
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (_sshd, session) = test_host(dir.path());
    let rt = tokio::runtime::Runtime::new().unwrap();

    // Un «navegador» que apunta sus banderas en un fichero y termina
    // enseguida: como si el usuario cerrara su ventana.
    let stub = dir.path().join("stub.sh");
    let args = dir.path().join("banderas.txt");
    std::fs::write(
        &stub,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > {}\nsleep 1\n",
            args.display()
        ),
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&stub).unwrap().permissions();
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(0o755);
    }
    std::fs::set_permissions(&stub, permissions).unwrap();

    let mut running = browser::spawn(
        rt.handle(),
        Source::Connect(Box::new(Endpoint::direct(session, Credentials::default()))),
        stub,
        Launch {
            profile: dir.path().join("perfil"),
            url: "https://localhost:8006".into(),
            no_address_bar: false,
        },
        prompter(answers(true, &[])),
    );
    let socks = match settle(&mut running) {
        BrowserState::Open(port) => port,
        other => panic!("el navegador no se abrió: {other:?}"),
    };
    // Las banderas que ha recibido el programa son las de verdad.
    let deadline = Instant::now() + Duration::from_secs(20);
    let flags = loop {
        if let Ok(text) = std::fs::read_to_string(&args)
            && text.contains("--proxy-server")
        {
            break text;
        }
        assert!(Instant::now() < deadline, "el programa no escribió nada");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(flags.contains(&format!("--proxy-server=socks5://127.0.0.1:{socks}")));
    assert!(flags.contains("--proxy-bypass-list=<-loopback>"));
    assert!(flags.contains("--user-data-dir="));
    assert!(flags.contains("https://localhost:8006"));

    // Cuando el programa termina (ventana cerrada), el navegador queda
    // cerrado y su túnel deja de escuchar.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        running.poll();
        if running.state == BrowserState::Closed {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "no se notó el cierre: {:?}",
            running.state
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while TcpStream::connect(("127.0.0.1", socks)).is_ok() {
        assert!(
            Instant::now() < deadline,
            "el proxy SOCKS5 sigue escuchando en {socks}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}
