//! Imágenes en el terminal (sixel, kitty, iTerm2) con programas de verdad:
//!
//! - `chafa` e `img2sixel` en un terminal local (bash), y kitty e iTerm2
//!   desde `printf`;
//! - lo mismo por SSH contra un `sshd` real, comprobando que el tamaño en
//!   píxeles del terminal llega al servidor;
//! - dentro de tmux: sixel, que tmux 3.4 reenvía por su cuenta si el
//!   terminal lo anuncia, y kitty por el paso de tmux con
//!   `allow-passthrough on`;
//! - un sixel por Telnet.
//!
//! Lo que falte (chafa, img2sixel, sshd, tmux, telnetd, socat, ser root)
//! hace que su prueba (o esa parte) se omita.
#![cfg(unix)]

mod common;

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::{Killed, answers, find_program, free_port, is_root, prompter, start_sshd, wait_port};
use godremote::keys::{self, KeyAlgorithm};
use godremote::model::{AuthMethod, Session};
use godremote::ssh::{self, Credentials, Endpoint, Waker};
use godremote::terminal::{Protocol, TermBackend, TermInput, TerminalView};

/// Las pruebas con `sshd` o `telnetd` arrancan su servidor: de una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Celdas de 10×20 píxeles: lo que se cuenta al pseudoterminal y al
/// servidor SSH, y con lo que se miden las imágenes.
const CELL: (f32, f32) = (10.0, 20.0);

fn waker() -> Waker {
    std::sync::Arc::new(|| {})
}

/// Un terminal sin pintar no sabe el tamaño de su letra: se le da (y con
/// él, el que se cuenta a los pseudoterminales que se abran después).
fn sized(mut view: TerminalView) -> TerminalView {
    view.set_cell_pixels(CELL.0, CELL.1);
    view
}

fn remember_cell_size() {
    let (cmd, _) = tokio::sync::mpsc::unbounded_channel();
    let (_, events) = std::sync::mpsc::channel();
    sized(TerminalView::new(TermBackend { cmd, events }));
}

/// Espera a que se cumpla algo, atendiendo mientras tanto al terminal.
fn wait(view: &mut TerminalView, what: &str, mut done: impl FnMut(&mut TerminalView) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        view.poll();
        if done(view) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "no ha ocurrido: {what}\n--- pantalla ---\n{}\n--- imágenes ---\n{:?}",
            view.contents(),
            view.images()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn type_line(view: &mut TerminalView, line: &str) {
    view.apply_input(&TermInput::Bytes(format!("{line}\r").into_bytes()));
}

/// Ejecuta una orden y espera a que termine (a que escriba su marca).
fn run(view: &mut TerminalView, line: &str, mark: &str) {
    type_line(view, &format!("{line}; echo {mark}-$((40+2))"));
    let done = format!("{mark}-42");
    wait(view, &format!("el final de «{line}»"), |v| {
        v.contents().contains(&done)
    });
}

/// Espera a que haya `count` imágenes, todas ya decodificadas.
fn wait_images(view: &mut TerminalView, count: usize, what: &str) {
    wait(view, what, |v| {
        let images = v.images();
        images.len() == count && images.iter().all(|i| i.ready)
    });
}

/// Un PNG de 40×20 (rojo arriba, azul abajo) en `dir`.
fn png_file(dir: &Path) -> std::path::PathBuf {
    let path = dir.join("prueba.png");
    let image = image::RgbaImage::from_fn(40, 20, |_, y| {
        if y < 10 {
            image::Rgba([255, 0, 0, 255])
        } else {
            image::Rgba([0, 0, 255, 255])
        }
    });
    image.save(&path).unwrap();
    // Y en base64 al lado, para la orden de iTerm2 (`base64 -w0` no existe
    // en macOS y la alternativa portátil no cabe en una fila).
    use base64::Engine as _;
    let encoded = base64::engine::general_purpose::STANDARD.encode(std::fs::read(&path).unwrap());
    std::fs::write(dir.join("prueba.png.b64"), encoded).unwrap();
    path
}

/// Las órdenes que muestran imágenes con lo que haya instalado (el PNG
/// está en `$P`, para que ninguna orden ocupe más de una fila), y los
/// protocolos que deben salir, en orden.
fn image_commands() -> Vec<(String, Protocol)> {
    let png = "$P";
    let mut out = vec![];
    if find_program("chafa").is_some() {
        // Como mucho 10×4 celdas (chafa sabe el tamaño de la celda por el
        // pseudoterminal).
        out.push((format!("chafa -f sixel -s 10x4 {png}"), Protocol::Sixel));
        out.push((format!("chafa -f kitty -s 10x4 {png}"), Protocol::Kitty));
        out.push((format!("chafa -f iterm -s 10x4 {png}"), Protocol::Iterm));
    } else {
        eprintln!("(sin chafa: esa parte se omite)");
    }
    if find_program("img2sixel").is_some() {
        out.push((format!("img2sixel {png}"), Protocol::Sixel));
    } else {
        eprintln!("(sin img2sixel: esa parte se omite)");
    }
    // kitty (RGB de 2×1, sin respuesta) e iTerm2 desde printf.
    out.push((
        r"printf '\033_Ga=T,f=24,s=2,v=1,q=2;/wAAAAD/\033\\\n'".to_string(),
        Protocol::Kitty,
    ));
    out.push((
        format!(r#"printf '\033]1337;File=inline=1;width=4:%s\a\n' "$(cat {png}.b64)""#),
        Protocol::Iterm,
    ));
    out
}

/// Ejecuta las órdenes y comprueba que cada una deja su imagen, que el
/// texto de después sale debajo y que las de chafa caben en 10×4 celdas.
fn check_images(view: &mut TerminalView, png: &Path) {
    run(view, &format!("P={}; clear", png.display()), "limpio");
    for (n, (line, protocol)) in image_commands().into_iter().enumerate() {
        run(view, &line, &format!("hecho{n}"));
        wait_images(view, n + 1, &line);
        let image = view.images()[n].clone();
        assert_eq!(image.protocol, protocol, "{line}");
        if line.starts_with("chafa") {
            assert!(
                image.cells.0 <= 10.0 + f32::EPSILON && image.cells.1 <= 4.0 + f32::EPSILON,
                "{line}: {image:?}"
            );
        }
        // La marca del final sale debajo de la imagen, no encima.
        let mark = format!("hecho{n}-42");
        let screen = view.contents();
        let mark_row = screen
            .lines()
            .position(|l| l.contains(&mark))
            .unwrap_or_default() as i64;
        let below = image.screen_row + image.cells.1.ceil() as i64;
        assert!(
            mark_row >= below,
            "{line}: la marca en la fila {mark_row}, la imagen hasta la {below}\n{screen}"
        );
    }
}

#[test]
fn local_shell_shows_images_from_real_tools() {
    if find_program("bash").is_none() {
        eprintln!("OMITIDA: hace falta bash");
        return;
    }
    remember_cell_size();
    let dir = tempfile::tempdir().unwrap();
    let png = png_file(dir.path());
    let rc = dir.path().join("bashrc");
    std::fs::write(&rc, "PS1='prueba$ '\nunset HISTFILE\n").unwrap();
    let command = format!("bash --noprofile --rcfile {} -i", rc.display());
    let backend = godremote::terminal::spawn_local_command(&command, waker(), 100, 30).unwrap();
    let mut view = sized(TerminalView::new(backend));
    wait(&mut view, "el indicador de bash", |v| {
        v.contents().contains("prueba$ ")
    });
    check_images(&mut view, &png);
    // `clear` se las lleva.
    run(&mut view, "clear", "otra-vez");
    assert!(view.images().is_empty());
}

/// Un `known_hosts` nuevo para cada prueba (la variable de entorno se fija
/// con el candado tomado). Uno compartido haría fallar una prueba cuando el
/// sistema le da el puerto que ya usó otra, cuyo `sshd` tenía otra clave.
fn known_hosts() {
    static DIR: OnceLock<tempfile::TempDir> = OnceLock::new();
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = DIR.get_or_init(|| tempfile::tempdir().unwrap());
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.path().join(format!("known_hosts-{n}"));
    // SAFETY: con el candado tomado: ninguna otra prueba de este binario
    // conecta (ni lee el entorno) a la vez.
    unsafe { std::env::set_var("GODREMOTE_KNOWN_HOSTS", path) };
}

/// Un `sshd` de pruebas, con su propia carpeta de servidores de tmux.
struct Server {
    dir: tempfile::TempDir,
    _sshd: Killed,
    session: Session,
}

impl Server {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let key = keys::generate(dir.path(), "id", KeyAlgorithm::Ed25519, "", None).unwrap();
        let authorized = dir.path().join("authorized_keys");
        std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
        let sockets = dir.path().join("tmux");
        std::fs::create_dir(&sockets).unwrap();
        let config = format!(
            "SetEnv TMUX_TMPDIR={} HISTFILE=/dev/null\n",
            sockets.display()
        );
        let (sshd, port, _log) = start_sshd(dir.path(), &authorized, &config);
        let user = String::from_utf8_lossy(&Command::new("id").arg("-un").output().unwrap().stdout)
            .trim()
            .to_string();
        let session = Session {
            name: "imagenes".into(),
            host: "127.0.0.1".into(),
            port,
            username: user,
            auth: AuthMethod::Key,
            key_path: key.path.display().to_string(),
            ..Default::default()
        };
        Server {
            dir,
            _sshd: sshd,
            session,
        }
    }

    fn terminal(&self, rt: &tokio::runtime::Runtime) -> TerminalView {
        remember_cell_size();
        let backend: TermBackend = ssh::spawn_shell(
            rt.handle(),
            Endpoint::direct(self.session.clone(), Credentials::default()),
            prompter(answers(true, &[])),
            100,
            30,
        );
        let mut view = sized(TerminalView::new(backend));
        wait(&mut view, "la conexión SSH", |v| {
            v.is_connected() && !v.contents().trim().is_empty()
        });
        // Una shell conocida, con un indicador fácil de reconocer.
        type_line(
            &mut view,
            "exec env PS1='remoto$ ' bash --norc --noprofile -i",
        );
        wait(&mut view, "la shell remota", |v| {
            v.contents().contains("remoto$ ")
        });
        view
    }

    fn file(&self, name: &str, text: &str) -> std::path::PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .env("TMUX_TMPDIR", self.dir.path().join("tmux"))
            .args(["-L", "imagenes", "kill-server"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn ssh_available(tmux: bool) -> bool {
    let missing = find_program("sshd").is_none()
        || find_program("bash").is_none()
        || (tmux && find_program("tmux").is_none())
        || !is_root();
    if missing {
        eprintln!(
            "OMITIDA: hace falta sshd, bash{}, y ejecutar como root",
            if tmux { ", tmux" } else { "" }
        );
    }
    !missing
}

#[test]
fn images_over_ssh_with_the_pixel_size() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if !ssh_available(false) {
        return;
    }
    known_hosts();
    let server = Server::start();
    let png = png_file(server.dir.path());
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut view = server.terminal(&rt);
    // El servidor sabe el tamaño en píxeles (lo que chafa o tmux leen).
    if find_program("python3").is_some() {
        run(
            &mut view,
            "python3 -c 'import fcntl,termios,struct; print(\"px\", *struct.unpack(\"HHHH\", \
             fcntl.ioctl(0, termios.TIOCGWINSZ, bytes(8))))'",
            "pixeles",
        );
        assert!(
            view.contents().contains("px 30 100 1000 600"),
            "{}",
            view.contents()
        );
    }
    check_images(&mut view, &png);
}

#[test]
fn images_inside_tmux() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if !ssh_available(true) {
        return;
    }
    known_hosts();
    let server = Server::start();
    let png = png_file(server.dir.path());
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut view = server.terminal(&rt);
    let config = server.file(
        "tmux.conf",
        "set -g allow-passthrough on\nset -g default-command 'env PS1=\"tmux$ \" bash --norc'\n",
    );
    type_line(
        &mut view,
        &format!(
            "tmux -L imagenes -f {} new-session -s imagenes",
            config.display()
        ),
    );
    wait(&mut view, "la barra de estado de tmux", |v| {
        v.contents().contains("[imagenes]")
    });
    wait(&mut view, "la shell dentro de tmux", |v| {
        v.contents().contains("tmux$ ")
    });
    // Sixel: tmux 3.4 lo reenvía él mismo (si se compiló con sixel, como el
    // de Ubuntu, y el terminal lo anuncia en DA1).
    if find_program("img2sixel").is_some() {
        type_line(&mut view, &format!("img2sixel {}", png.display()));
        wait(&mut view, "el sixel reenviado por tmux", |v| {
            v.images().iter().any(|i| i.protocol == Protocol::Sixel)
        });
    }
    // kitty, por el paso de tmux (ESC duplicados).
    type_line(
        &mut view,
        r"printf '\033Ptmux;\033\033_Ga=T,f=24,s=2,v=1,q=2;/wAAAAD/\033\033\\\033\\'",
    );
    wait(&mut view, "la imagen de kitty por el paso de tmux", |v| {
        v.images().iter().any(|i| i.protocol == Protocol::Kitty)
    });
}

#[test]
fn a_sixel_over_telnet() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (Some(telnetd), Some(socat)) = (find_program("telnetd"), find_program("socat")) else {
        eprintln!("OMITIDA: hace falta telnetd y socat");
        return;
    };
    // socat hace de inetd: cada conexión lanza telnetd con una shell.
    let port = free_port();
    let child = Command::new(socat)
        .arg(format!("TCP-LISTEN:{port},bind=127.0.0.1,reuseaddr,fork"))
        .arg(format!("EXEC:{} -h -E /bin/sh,nofork", telnetd.display()))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _guard = Killed(child);
    wait_port(port);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let backend = godremote::telnet::spawn(rt.handle(), "127.0.0.1".into(), port, waker(), 100, 30);
    let mut view = sized(TerminalView::new(backend));
    wait(&mut view, "la conexión Telnet", |v| v.is_connected());
    // Un sixel de 20×12 píxeles en rojo.
    run(
        &mut view,
        r#"printf '\033Pq"1;1;20;12#1;2;100;0;0#1!20~-#1!20~\033\\'"#,
        "telnet",
    );
    wait_images(&mut view, 1, "el sixel por Telnet");
    let image = &view.images()[0];
    assert_eq!(image.protocol, Protocol::Sixel);
    assert_eq!(image.cells, (2.0, 0.6));
}
