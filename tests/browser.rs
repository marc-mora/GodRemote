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
//! También, que un enlace pulsado en un terminal se abre en el navegador que
//! ya está abierto: con un programa de mentira que hace como Chromium y con
//! el Chromium de verdad, en una pantalla virtual.
//!
//! Se omite si falta `sshd`, si no se ejecuta como root o si no hay ningún
//! navegador basado en Chromium.
#![cfg(unix)]

mod common;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{Killed, answers, find_program, free_port, is_root, prompter, start_sshd};
use godremote::browser::{self, BrowserState, Launch, RunningBrowser, Source};
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{Credentials, Endpoint};

/// Lo que tiene que aparecer en la página para que la prueba la reconozca.
const MARK: &str = "GODREMOTE-TUNEL-OK";

/// Lo que le han pedido a la web: el equipo y la ruta de cada petición.
type Asked = Arc<Mutex<Vec<String>>>;

/// Servidor HTTP mínimo en 127.0.0.1 («el 8006 del servidor»): contesta
/// siempre la misma página. Devuelve su puerto y lo que le van pidiendo.
fn web_server() -> (u16, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Asked::default();
    let log = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || {
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0u8; 2048];
                let read = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..read]).to_string();
                let path = request.split(' ').nth(1).unwrap_or_default();
                let host = request
                    .lines()
                    .find_map(|line| line.strip_prefix("Host: "))
                    .unwrap_or_default();
                log.lock().unwrap().push(format!("{host}{path}"));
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
    (port, asked)
}

/// Deja un programa de pruebas (un guion de la shell) listo para ejecutarse.
fn script(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Espera a que se cumpla algo.
fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(90);
    while !done() {
        assert!(Instant::now() < deadline, "no llegó: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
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
    let (web, _) = web_server();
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
    // (También los nombres de localhost, que el servidor no sabe traducir.)
    assert!(socks5_connect(socks, "app.localhost", web).is_some());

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

/// Un enlace se abre en el navegador que ya está abierto: se lanza otra vez
/// con su perfil y su proxy, sin pedir otra ventana, y con la dirección
/// exacta. Y no se pierde aunque la ventana se acabe de cerrar. (Con un
/// programa que hace como Chromium: el primero se queda y los siguientes le
/// dejan el recado y terminan.)
#[test]
fn a_link_goes_to_the_browser_that_is_open() {
    const FIRST: &str = "http://localhost:3000/uno";
    const SECOND: &str = "http://localhost:3000/dos?a=1&b=2#c";
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (_sshd, session) = test_host(dir.path());
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (stub, log, window) = (
        dir.path().join("navegador.sh"),
        dir.path().join("lanzados.txt"),
        dir.path().join("ventana"),
    );
    script(
        &stub,
        &format!(
            "echo \"$*\" >> {log}\n\
             mkdir {window} 2>/dev/null || exit 0\n\
             while [ -d {window} ]; do sleep 0.1; done",
            log = log.display(),
            window = window.display(),
        ),
    );
    // Cada vez que se ha lanzado, con sus argumentos.
    let launches = || -> Vec<Vec<String>> {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        let words = |line: &str| line.split_whitespace().map(str::to_string).collect();
        text.lines().map(words).collect()
    };
    let mut running = browser::spawn(
        rt.handle(),
        Source::Connect(Box::new(Endpoint::direct(session, Credentials::default()))),
        stub.clone(),
        Launch {
            profile: dir.path().join("perfil"),
            url: FIRST.into(),
            no_address_bar: false,
        },
        prompter(answers(true, &[])),
    );
    // Pedido antes de que termine de abrirse: espera su turno.
    assert!(running.open(SECOND));
    let socks = match settle(&mut running) {
        BrowserState::Open(port) => port,
        other => panic!("el navegador no se abrió: {other:?}"),
    };
    wait_for("el segundo lanzamiento", || launches().len() == 2);
    // (Salen casi a la vez: cualquiera de los dos puede apuntarse antes.)
    let seen = launches();
    let new_window = |url: &str| {
        let flags = seen.iter().find(|flags| flags.last().unwrap() == url);
        let flags = flags.unwrap_or_else(|| panic!("falta {url} en {seen:?}"));
        flags.contains(&"--new-window".to_string())
    };
    assert!(new_window(FIRST));
    assert!(!new_window(SECOND));
    for flags in &seen {
        for flag in [
            format!("--user-data-dir={}", dir.path().join("perfil").display()),
            format!("--proxy-server=socks5://127.0.0.1:{socks}"),
            "--proxy-bypass-list=<-loopback>".to_string(),
        ] {
            assert!(flags.contains(&flag), "falta {flag} en {flags:?}");
        }
    }
    // El que ha dejado el recado ya ha terminado: el navegador sigue.
    std::thread::sleep(Duration::from_millis(1200));
    running.poll();
    assert_eq!(running.state, BrowserState::Open(socks));

    // Se cierra la ventana y, sin tiempo de notarlo, llega otro: se abre.
    std::fs::remove_dir(&window).unwrap();
    assert!(running.open("http://localhost:3000/tres"));
    wait_for("el tercer lanzamiento", || launches().len() == 3);
    std::thread::sleep(Duration::from_millis(1200));
    running.poll();
    assert_eq!(running.state, BrowserState::Open(socks));
    assert!(window.is_dir());

    // Si no se puede lanzar, se dice, y el que está abierto sigue.
    let away = dir.path().join("desinstalado.sh");
    std::fs::rename(&stub, &away).unwrap();
    assert!(running.open("http://localhost:3000/cuatro"));
    wait_for("el aviso", || {
        running.poll();
        !running.troubles.is_empty()
    });
    assert!(running.troubles[0].contains("navegador.sh"));
    assert_eq!(running.state, BrowserState::Open(socks));

    // Cerrado del todo, ya no atiende a nadie.
    std::fs::remove_dir(&window).unwrap();
    wait_for("el cierre", || {
        running.poll();
        running.state == BrowserState::Closed
    });
    assert!(!running.open("http://localhost:3000/cinco"));
    assert_eq!(launches().len(), 3);
}

/// Lo mismo con un Chromium de verdad: los enlaces llegan a la web del
/// servidor por el túnel, y el navegador sigue siendo uno.
#[test]
fn a_real_chromium_takes_the_links_that_come_later() {
    if find_program("sshd").is_none() || !is_root() {
        eprintln!("OMITIDA: hace falta sshd y ejecutar como root");
        return;
    }
    let (Some(program), Some(_)) = (chromium(), find_program("Xvfb")) else {
        eprintln!("OMITIDA: hace falta Xvfb y un navegador basado en Chromium");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (_sshd, session) = test_host(dir.path());
    let (web, asked) = web_server();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let xvfb = common::start_xvfb(common::free_display(), "1024x768x24", &[]);
    // (En esta máquina, «localhost» lleva a un puerto cerrado: si la página
    // llega es que ha ido por el túnel.)
    let wrapper = dir.path().join("chromium.sh");
    script(
        &wrapper,
        &format!(
            "DISPLAY={} exec {} --no-sandbox --disable-gpu --disable-dev-shm-usage \
             '--host-resolver-rules=MAP *localhost 127.0.0.1:{}' \"$@\"",
            xvfb.name(),
            program.display(),
            free_port(),
        ),
    );
    let mut running = browser::spawn(
        rt.handle(),
        Source::Connect(Box::new(Endpoint::direct(session, Credentials::default()))),
        wrapper,
        Launch {
            profile: dir.path().join("perfil"),
            url: format!("http://localhost:{web}/uno"),
            no_address_bar: false,
        },
        prompter(answers(true, &[])),
    );
    let arrives = |page: String| {
        wait_for(&page, || asked.lock().unwrap().contains(&page));
    };
    // Uno a la vez que se abre y otros con él ya abierto.
    assert!(running.open(&format!("http://localhost:{web}/dos?a=1&b=2")));
    arrives(format!("localhost:{web}/uno"));
    arrives(format!("localhost:{web}/dos?a=1&b=2"));
    assert!(running.open(&format!("http://app.localhost:{web}/tres")));
    arrives(format!("app.localhost:{web}/tres"));
    std::thread::sleep(Duration::from_millis(1200));
    running.poll();
    assert!(running.port().is_some(), "{:?}", running.state);
    assert!(running.troubles.is_empty(), "{:?}", running.troubles);
    // Y se cierra entero.
    running.stop();
    wait_for("el cierre", || {
        running.poll();
        running.state == BrowserState::Closed
    });
}
