//! El portapapeles desde el servidor (OSC 52), los enlaces con texto (OSC 8)
//! y las órdenes marcadas por la shell (OSC 133) con programas de verdad:
//!
//! - bash y zsh con el fragmento de integración que da la ayuda (el mismo
//!   texto que aquí), en un terminal local;
//! - un `printf` de OSC 52 dentro de tmux, por SSH contra un `sshd` real,
//!   que llega al portapapeles de la aplicación solo con
//!   `set -g set-clipboard on`; y un enlace OSC 8 dentro de tmux con
//!   `terminal-features … hyperlinks`;
//! - OSC 52 por SSH sin tmux, y por Telnet contra un `telnetd` real.
//!
//! Lo que falte (bash, zsh, sshd, tmux, telnetd, socat, ser root) hace que
//! su prueba se omita.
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
use godremote::terminal::{TermBackend, TermInput, TerminalView};

/// Para bash (al final de `~/.bashrc`). Es el texto de la ayuda.
const BASH_SNIPPET: &str = r#"# GodRemote: la shell marca sus órdenes (OSC 133). Al final de ~/.bashrc.
if [[ $- == *i* ]]; then
  __godremote_osc133() {
    local s=$?
    printf '\e]133;D;%s\a' "$s"
    return $s
  }
  [[ $PROMPT_COMMAND == *__godremote_osc133* ]] ||
    PROMPT_COMMAND="__godremote_osc133${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
  [[ $PS0 == *'133;C'* ]] || PS0='\e]133;C\a'"$PS0"
  [[ $PS1 == *'133;A'* ]] || PS1='\[\e]133;A\a\]'"$PS1"'\[\e]133;B\a\]'
fi
"#;

/// Para zsh (al final de `~/.zshrc`). Es el texto de la ayuda.
const ZSH_SNIPPET: &str = r#"# GodRemote: la shell marca sus órdenes (OSC 133). Al final de ~/.zshrc.
if [[ -o interactive ]]; then
  __godremote_osc133_precmd() { print -n "\e]133;D;$?\a" }
  __godremote_osc133_preexec() { print -n "\e]133;C\a" }
  (( ${precmd_functions[(I)__godremote_osc133_precmd]} )) ||
    precmd_functions=(__godremote_osc133_precmd $precmd_functions)
  (( ${preexec_functions[(I)__godremote_osc133_preexec]} )) ||
    preexec_functions+=(__godremote_osc133_preexec)
  [[ $PS1 == *'133;A'* ]] || PS1=$'%{\e]133;A\a%}'"$PS1"$'%{\e]133;B\a%}'
fi
"#;

/// Las pruebas con `sshd` o `telnetd` arrancan su servidor: de una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn waker() -> Waker {
    std::sync::Arc::new(|| {})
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
            "no ha ocurrido: {what}\n--- pantalla ---\n{}",
            view.contents()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn type_line(view: &mut TerminalView, line: &str) {
    view.apply_input(&TermInput::Bytes(format!("{line}\r").into_bytes()));
}

/// Hace que el servidor copie `text` al portapapeles con OSC 52.
fn osc52_command(text: &str) -> String {
    format!(r#"printf '\033]52;c;%s\007' "$(printf '{text}' | base64)""#)
}

/// Espera a que llegue algo al portapapeles de la aplicación.
fn wait_clipboard(view: &mut TerminalView, what: &str) -> String {
    let mut copied = None;
    wait(view, what, |v| {
        copied = v.take_clipboard();
        copied.is_some()
    });
    copied.unwrap()
}

/// Lo que comprueban las dos shells: cada orden con su resultado, la
/// salida de la última, que `$?` sigue intacto y el portapapeles.
fn check_shell(view: &mut TerminalView, prompt: &str, shell: &str) {
    wait(view, &format!("el indicador de {shell}"), |v| {
        v.shell_marks_known() && v.contents().contains(prompt)
    });
    type_line(view, "true");
    wait(view, "el resultado de «true»", |v| {
        v.command_results() == [0]
    });
    type_line(view, "false");
    wait(view, "el resultado de «false»", |v| {
        v.command_results() == [0, 1]
    });
    // Un Intro en vacío no es una orden.
    type_line(view, "");
    type_line(view, "echo hola; echo adiós; (exit 7)");
    wait(view, "el resultado de la tercera", |v| {
        v.command_results() == [0, 1, 7]
    });
    assert_eq!(
        view.last_output().as_deref(),
        Some("hola\nadiós"),
        "{shell}"
    );
    // El fragmento no estropea `$?` para lo que venga detrás.
    type_line(view, "echo $?");
    wait(view, "el resultado de «echo $?»", |v| {
        v.command_results().len() == 4
    });
    assert_eq!(view.last_output().as_deref(), Some("7"), "{shell}");
    // Copiar la salida de la última orden.
    assert!(view.copy_last_output());
    assert_eq!(view.take_clipboard().as_deref(), Some("7"));
    // Leído dos veces (y con el indicador puesto otra vez entre medias),
    // cada marca sigue estando una sola vez.
    let (show, needles): (&str, &[&str]) = if shell == "bash" {
        (
            r#"printf '%s\n' "$PS1" "$PS0" "$PROMPT_COMMAND""#,
            &["133;A", "133;B", "133;C", "__godremote_osc133"],
        )
    } else {
        (
            "print -r -- ${(q+)PS1} $precmd_functions $preexec_functions",
            &["133;A", "133;B", "_precmd", "_preexec"],
        )
    };
    type_line(view, show);
    wait(view, "lo que hay en la configuración", |v| {
        v.command_results().len() == 5
    });
    let shown = view.last_output().unwrap_or_default();
    for needle in needles {
        assert_eq!(
            shown.matches(needle).count(),
            1,
            "{shell}: {needle} en {shown}"
        );
    }
    // Y el portapapeles desde la shell local.
    type_line(view, &osc52_command(&format!("desde {shell}")));
    assert_eq!(
        wait_clipboard(view, "el OSC 52 de la shell local"),
        format!("desde {shell}")
    );
}

#[test]
fn bash_with_the_help_snippet_marks_its_commands() {
    if find_program("bash").is_none() {
        eprintln!("OMITIDA: hace falta bash");
        return;
    }
    // El fragmento necesita PS0 (bash 4.4); macOS trae bash 3.2.
    let version = Command::new("bash")
        .args(["-c", "echo $((BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1]))"])
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u32>()
                .ok()
        })
        .unwrap_or(0);
    if version < 404 {
        eprintln!("OMITIDA: hace falta bash 4.4 o posterior (hay {version})");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let rc = dir.path().join("bashrc");
    // Como un ~/.bashrc que se lee dos veces (`. ~/.bashrc`), y que pone
    // el indicador antes del fragmento.
    let once = format!("PS1='prueba$ '\nunset HISTFILE\n{BASH_SNIPPET}");
    std::fs::write(&rc, format!("{once}{once}")).unwrap();
    let command = format!("bash --noprofile --rcfile {} -i", rc.display());
    let backend = godremote::terminal::spawn_local_command(&command, waker(), 100, 30).unwrap();
    let mut view = TerminalView::new(backend);
    check_shell(&mut view, "prueba$ ", "bash");
}

#[test]
fn zsh_with_the_help_snippet_marks_its_commands() {
    if find_program("zsh").is_none() {
        eprintln!("OMITIDA: hace falta zsh");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // Sin la configuración del sistema (solo la de la prueba), y en UTF-8
    // aunque quien ejecuta las pruebas no lo diga.
    std::fs::write(
        dir.path().join(".zshenv"),
        "setopt no_global_rcs\nexport LANG=C.UTF-8\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join(".zshrc"),
        format!("PS1='prueba%% '\nunset HISTFILE\n{ZSH_SNIPPET}PS1='prueba%% '\n{ZSH_SNIPPET}"),
    )
    .unwrap();
    let command = format!("env ZDOTDIR={} zsh -i", dir.path().display());
    let backend = godremote::terminal::spawn_local_command(&command, waker(), 100, 30).unwrap();
    let mut view = TerminalView::new(backend);
    check_shell(&mut view, "prueba% ", "zsh");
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
            name: "osc".into(),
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
        let backend: TermBackend = ssh::spawn_shell(
            rt.handle(),
            Endpoint::direct(self.session.clone(), Credentials::default()),
            prompter(answers(true, &[])),
            100,
            30,
        );
        let mut view = TerminalView::new(backend);
        wait(&mut view, "la conexión SSH", |v| {
            v.is_connected() && !v.contents().trim().is_empty()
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
        for socket in ["con", "sin"] {
            let _ = Command::new("tmux")
                .env("TMUX_TMPDIR", self.dir.path().join("tmux"))
                .args(["-L", socket, "kill-server"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

fn ssh_available(tmux: bool) -> bool {
    let missing =
        find_program("sshd").is_none() || (tmux && find_program("tmux").is_none()) || !is_root();
    if missing {
        eprintln!(
            "OMITIDA: hace falta sshd{}, y ejecutar como root",
            if tmux { ", tmux" } else { "" }
        );
    }
    !missing
}

/// Entra en una sesión nueva de tmux con esa configuración y espera a que
/// se vea su barra de estado.
fn enter_tmux(view: &mut TerminalView, socket: &str, config: &Path) {
    type_line(
        view,
        &format!(
            "tmux -L {socket} -f {} new-session -s {socket}",
            config.display()
        ),
    );
    wait(view, "la barra de estado de tmux", |v| {
        v.contents().contains(&format!("[{socket}]"))
    });
}

#[test]
fn osc52_inside_tmux_reaches_the_clipboard_with_set_clipboard_on() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if !ssh_available(true) {
        return;
    }
    known_hosts();
    let server = Server::start();
    let rt = tokio::runtime::Runtime::new().unwrap();

    // Con la configuración de fábrica de tmux, no lo deja pasar.
    let mut view = server.terminal(&rt);
    enter_tmux(&mut view, "sin", Path::new("/dev/null"));
    type_line(
        &mut view,
        &format!("{}; echo listo-$((1+1))", osc52_command("perdido")),
    );
    wait(&mut view, "el final de la orden", |v| {
        v.contents().contains("listo-2")
    });
    // (Un momento más, por si llegara tarde.)
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        view.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(view.take_clipboard(), None);
    drop(view);

    // Con «set -g set-clipboard on», sí; y los enlaces, con su
    // «terminal-features».
    let config = server.file(
        "tmux.conf",
        "set -g set-clipboard on\nset -as terminal-features ',xterm-256color:hyperlinks'\n",
    );
    let mut view = server.terminal(&rt);
    enter_tmux(&mut view, "con", &config);
    type_line(&mut view, &osc52_command("hola desde tmux"));
    assert_eq!(
        wait_clipboard(&mut view, "el OSC 52 reenviado por tmux"),
        "hola desde tmux"
    );
    assert!(
        view.take_infos()
            .iter()
            .any(|info| info.contains("15 caracteres"))
    );
    type_line(
        &mut view,
        r"printf '\033]8;;https://ejemplo.com/tmux\033\\enlace en tmux\033]8;;\033\\\n'",
    );
    wait(&mut view, "el enlace reenviado por tmux", |v| {
        v.visible_links()
            .iter()
            .any(|(uri, text)| uri == "https://ejemplo.com/tmux" && text == "enlace en tmux")
    });
    // Nunca se contesta a una lectura del portapapeles.
    type_line(&mut view, r"printf '\033]52;c;?\007'; echo leido-$((2+2))");
    wait(&mut view, "el final de la lectura", |v| {
        v.contents().contains("leido-4")
    });
    assert_eq!(view.take_clipboard(), None);
}

#[test]
fn osc52_over_plain_ssh() {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if !ssh_available(false) {
        return;
    }
    known_hosts();
    let server = Server::start();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut view = server.terminal(&rt);
    type_line(&mut view, &osc52_command("hola por ssh"));
    assert_eq!(
        wait_clipboard(&mut view, "el OSC 52 por SSH"),
        "hola por ssh"
    );
}

#[test]
fn osc52_over_telnet() {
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
    let mut view = TerminalView::new(backend);
    wait(&mut view, "la conexión Telnet", |v| v.is_connected());
    type_line(&mut view, &osc52_command("hola por telnet"));
    assert_eq!(
        wait_clipboard(&mut view, "el OSC 52 por Telnet"),
        "hola por telnet"
    );
}
