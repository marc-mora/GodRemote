//! Otra consola en un equipo por una conexión SSH que ya está abierta: sin
//! volver a entrar, sin pasar otra vez por los saltos y en la carpeta en la
//! que se estaba.
//!
//! Cómo va:
//! - Una conexión SSH lleva varias sesiones a la vez, cada una en su canal:
//!   la consola nueva abre otro en la que ya hay ([`join`]). Si el servidor
//!   no admite más (`MaxSessions`), o esa conexión ya no contesta, se
//!   conecta de nuevo y se dice.
//! - Para empezar en una carpeta no se pide la shell a secas, sino una orden
//!   que entra en ella y deja paso a la shell del usuario, abierta como la
//!   abre el servidor ([`Place::command`]). Justo antes lo cuenta con una
//!   secuencia que se recoge aquí ([`start`]): hasta que llega no se enseña
//!   nada, y si el servidor no tiene con qué ejecutarla se abre la shell de
//!   siempre.
//! - Lo que es uno por conexión se comparte: los túneles del equipo
//!   ([`crate::tunnels::Carried`]), el reenvío de las aplicaciones gráficas
//!   y el del agente. La consola nueva se suma a lo que haya sin tocarlo.
//!
//! La carpeta la cuenta el servidor (o es un nombre que está en él): en la
//! orden solo entran letras sin acentos, cifras, `/`, `.`, `_` y `-`; todo lo
//! demás va escrito con su código, así que no hay nada que pueda leerse como
//! parte de la orden.

use std::fmt::Write as _;
use std::time::Duration;

use anyhow::Result;
use russh::{Channel, ChannelMsg, client};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use crate::mark;
use crate::ssh::SshHandle;
use crate::terminal::{TermCmd, pixel_size};

/// Una consola que se abre por una conexión que ya está.
pub struct Guest {
    pub link: Link,
    /// Dónde empieza; `None`: en la carpeta de inicio.
    pub place: Option<Place>,
    /// La carpeta la ha elegido el usuario: si no se puede entrar en ella,
    /// se le dice. (La que solo se hereda de otra consola, no.)
    pub chosen: bool,
}

/// De dónde sale la conexión.
pub enum Link {
    /// La de un terminal abierto.
    Open(SshHandle),
    /// La de un explorador de ficheros, que la presta cuando se le pide.
    Lent(oneshot::Receiver<SshHandle>),
}

/// Dónde empieza una consola.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// En esta carpeta del servidor. Puede empezar por `~`, la de inicio.
    Folder(String),
    /// En la del panel que se ve en este cliente de tmux (`/dev/pts/3`).
    Pane(String),
}

/// Lo que se espera a que la conexión que ya hay abra otro canal. Una que
/// se ha quedado colgada tarda mucho más en darse por perdida.
const JOIN_TIMEOUT: Duration = Duration::from_secs(10);
/// Lo que se espera a la secuencia de la orden si no llega nada…
const SILENCE: Duration = Duration::from_secs(6);
/// …y si llega otra cosa (un servidor que obliga a ejecutar su propio
/// programa, un perfil lento que escribe algo).
const CHATTER: Duration = Duration::from_millis(1500);
/// Salida que como mucho se guarda sin enseñar mientras se espera.
const MAX_HELD: usize = 64 * 1024;

/// La secuencia con la que la orden cuenta si ha entrado en la carpeta:
/// `ESC ] GodRemote ; dir ; 1|0 BEL`. (Si se escapara al terminal, este no
/// la enseña.)
const MARK: &[u8] = b"\x1b]GodRemote;dir;";

/// Abre la shell del usuario como lo hace el servidor al entrar: de inicio
/// de sesión y sin rastro de la que ha ejecutado esta orden (`SHLVL`). No
/// todas las `sh` entienden `-l`: se prueba antes. Y lo que no se conoce (un
/// menú, otro programa) se abre tal cual, una sola vez.
const LOGIN_SHELL: &str = "unset SHLVL; case ${SHELL##*/} in \
                           bash|zsh|fish|csh|tcsh) exec \"$SHELL\" -l;; \
                           sh|ash|dash|*ksh*) \"$SHELL\" -l -c : </dev/null >/dev/null 2>&1 \
                           && exec \"$SHELL\" -l;; esac; exec \"$SHELL\"";

impl Place {
    /// La orden que abre ahí la shell del usuario. `None` si esa carpeta no
    /// se puede pedir así: no es una ruta entera, es de un servidor Windows
    /// (`/C:/…`) o el cliente de tmux no lo parece.
    ///
    /// Va por `sh -c '…'` para que valga con cualquier shell de inicio
    /// (fish, csh…), que solo tiene que entender las comillas simples.
    fn command(&self) -> Option<String> {
        let find = match self {
            Place::Folder(path) => {
                let as_told = find_folder(path)?;
                match spelled_out(path).and_then(|real| find_folder(&real)) {
                    // (Puede llamarse así de verdad: primero, tal cual.)
                    Some(real) => format!("{as_told}; [ -d \"$gr_d\" ] || {{ {real}; }}"),
                    None => as_told,
                }
            }
            // (Sin `-u`, y sin el idioma puesto, cambia los acentos por «_».)
            Place::Pane(client) if crate::tmux::valid_client(client) => format!(
                "gr_d=$(tmux -u list-clients -F \"#{{client_tty}} #{{pane_current_path}}\" \
                 2>/dev/null | while IFS= read -r gr_l; do \
                 [ \"${{gr_l%% *}}\" = {client} ] && printf %s \"${{gr_l#* }}\"; done)"
            ),
            Place::Pane(_) => return None,
        };
        Some(format!(
            "sh -c '[ -n \"$SHELL\" ] || exit 1; {find}; gr_n=0; \
             [ -n \"$gr_d\" ] && cd \"$gr_d\" 2>/dev/null && gr_n=1; \
             printf \"\\033]GodRemote;dir;%s\\007\" $gr_n; {LOGIN_SHELL}'"
        ))
    }
}

/// Deja esa carpeta en `gr_d`, si es una ruta que se pueda pedir.
fn find_folder(path: &str) -> Option<String> {
    let (home, rest) = match path.strip_prefix('~') {
        Some(rest) => ("$HOME", rest),
        None => ("", path),
    };
    let whole = rest.starts_with('/') || (rest.is_empty() && !home.is_empty());
    if !whole || rest.contains('\0') || on_a_drive(rest) {
        return None;
    }
    // (La «x» conserva un salto de línea al final del nombre, que «$(…)» se
    // comería.)
    Some(format!(
        "gr_d=$(printf %b \"{}x\"); gr_d={home}${{gr_d%x}}",
        escaped(rest)
    ))
}

/// En un servidor sin el idioma puesto, bash escribe los acentos del título
/// letra a letra: `Año` es `AM-CM-1o`. Devuelve la carpeta que sería.
fn spelled_out(path: &str) -> Option<String> {
    let (mut real, mut rest) = (vec![], path.as_bytes());
    while !rest.is_empty() {
        let (byte, used) = match rest {
            [b'M', b'-', low, ..] if low.is_ascii() => (low | 0x80, 3),
            _ => (rest[0], 1),
        };
        real.push(byte);
        rest = &rest[used..];
    }
    String::from_utf8(real).ok().filter(|real| real != path)
}

/// `/C:/Users/ana`: así llegan las carpetas de un servidor Windows.
fn on_a_drive(path: &str) -> bool {
    matches!(path.as_bytes(), [b'/', drive, b':', rest @ ..]
        if drive.is_ascii_alphabetic() && matches!(rest, [] | [b'/', ..]))
}

/// La ruta para `printf %b` entre comillas dobles: lo que no es una letra
/// sin acentos, una cifra, `/`, `.`, `_` o `-` va como `\0ooo`.
fn escaped(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'_' | b'-') {
            out.push(byte as char);
        } else {
            let _ = write!(out, "\\0{byte:03o}");
        }
    }
    out
}

/// Abre otro canal en la conexión que ya hay. Si no se puede, dice por qué
/// (sin traducir): toca conectar de nuevo.
pub(crate) async fn join(
    link: Link,
) -> std::result::Result<(SshHandle, Channel<client::Msg>), &'static str> {
    const GONE: &str = mark!("La conexión que ya había no responde: se abre una nueva.");
    let open = async {
        let handle = match link {
            Link::Open(handle) => handle,
            Link::Lent(lent) => lent.await.map_err(|_| GONE)?,
        };
        match handle.channel_open_session().await {
            Ok(channel) => Ok((handle, channel)),
            Err(russh::Error::ChannelOpenFailure(_)) => Err(mark!(
                "El servidor no admite otra consola en la misma conexión: se abre una nueva."
            )),
            Err(_) => Err(GONE),
        }
    };
    let opened = tokio::time::timeout(JOIN_TIMEOUT, open).await;
    opened.unwrap_or(Err(GONE))
}

/// Cómo ha quedado el canal tras pedirle la shell en una carpeta.
pub(crate) enum Started {
    /// La shell está en marcha y esto es lo que ya ha escrito. `entered`: si
    /// está en la carpeta (`None`: no lo ha dicho).
    Shell {
        output: Vec<u8>,
        entered: Option<bool>,
    },
    /// El servidor no ha podido con la orden y el canal ya no sirve: hay que
    /// abrir otro con la shell de siempre.
    Useless,
    /// Se ha cerrado la pestaña.
    Closed,
}

/// Pide en el canal (ya con su terminal) la shell del usuario en ese sitio y
/// espera a que esté lista, atendiendo mientras a la pestaña (`size` recoge
/// los cambios de tamaño). `None`: ese sitio no se puede pedir; el canal
/// sigue igual.
pub(crate) async fn start(
    channel: &mut Channel<client::Msg>,
    place: &Place,
    cmd_rx: &mut mpsc::UnboundedReceiver<TermCmd>,
    size: &mut (u16, u16),
) -> Result<Option<Started>> {
    let Some(command) = place.command() else {
        return Ok(None);
    };
    channel.exec(true, command).await?;
    let mut held: Vec<u8> = vec![];
    // El servidor contesta a la petición del terminal y a la de la orden.
    let mut answers = 0;
    let mut deadline = Instant::now() + SILENCE;
    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                // Lo que se teclee ya lo leerá la shell.
                Some(TermCmd::Input(data)) => channel.data(&data[..]).await?,
                Some(TermCmd::Resize { cols, rows }) => {
                    *size = (cols, rows);
                    let (width, height) = pixel_size(cols, rows);
                    channel.window_change(cols as u32, rows as u32, width, height).await?
                }
                Some(TermCmd::Close) | None => return Ok(Some(Started::Closed)),
            },
            () = tokio::time::sleep_until(deadline) => {
                return Ok(Some(Started::Shell { output: held, entered: None }));
            }
            msg = channel.wait() => match msg {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    if held.is_empty() {
                        deadline = deadline.min(Instant::now() + CHATTER);
                    }
                    held.extend_from_slice(&data);
                    if let Some((entered, end)) = find_mark(&held) {
                        // Lo de antes (lo que escriba el perfil del usuario)
                        // lo repite la shell al empezar.
                        let output = held.split_off(end);
                        return Ok(Some(Started::Shell { output, entered: Some(entered) }));
                    }
                    if held.len() > MAX_HELD {
                        return Ok(Some(Started::Shell { output: held, entered: None }));
                    }
                }
                Some(ChannelMsg::Success) => answers += 1,
                Some(ChannelMsg::Failure) => {
                    answers += 1;
                    // Solo deja abrir una shell: en este mismo canal.
                    if answers == 2 {
                        channel.request_shell(true).await?;
                        return Ok(Some(Started::Shell { output: held, entered: Some(false) }));
                    }
                }
                Some(ChannelMsg::Close) | None => return Ok(Some(Started::Useless)),
                Some(_) => {}
            },
        }
    }
}

/// Busca la secuencia de la orden: si ha entrado en la carpeta y dónde
/// acaba.
fn find_mark(held: &[u8]) -> Option<(bool, usize)> {
    let at = held.windows(MARK.len()).position(|w| w == MARK)? + MARK.len();
    match held.get(at..at + 2)? {
        [answer @ (b'0' | b'1'), 0x07] => Some((*answer == b'1', at + 2)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(path: &str) -> Option<String> {
        Place::Folder(path.into()).command()
    }

    /// Lo que se puede pedir y lo que no.
    #[test]
    fn only_whole_paths_are_asked_for() {
        for path in ["/", "/srv/web", "~", "~/proyecto", "/d:atos", "/c"] {
            assert!(folder(path).is_some(), "{path}");
        }
        for path in [
            "",
            "srv/web",
            "~ana/proyecto",
            "-",
            "/con\0nulo",
            "/C:/Users/ana",
            "/c:",
        ] {
            assert_eq!(folder(path), None, "{path:?}");
        }
        assert!(Place::Pane("/dev/pts/3".into()).command().is_some());
        for client in ["", "/dev/../x", "/dev/pts/3; id", "pts/3"] {
            assert_eq!(Place::Pane(client.into()).command(), None, "{client:?}");
        }
    }

    /// Un nombre de carpeta puede llevar cualquier cosa: en la orden no
    /// queda nada que se pueda leer como parte de ella, ni una comilla que
    /// la cierre antes de tiempo.
    #[test]
    fn nothing_in_a_name_reaches_the_command() {
        let evil = "/x'; rm -rf ~; $(id) `id` \"!\\ \n%s%b;Ñandú€";
        let command = folder(evil).unwrap();
        let path = command
            .split_once("printf %b \"")
            .and_then(|(_, rest)| rest.split_once("x\");"))
            .map(|(path, _)| path)
            .unwrap();
        assert!(
            path.bytes().all(
                |b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-' | b'\\')
            ),
            "{path}"
        );
        for place in [
            Place::Folder(evil.into()),
            Place::Folder("~/a b".into()),
            Place::Folder("/AM-CM-1o'; $(id) \"!\\".into()),
            Place::Pane("/dev/pts/3".into()),
        ] {
            let command = place.command().unwrap();
            // Las dos comillas simples de «sh -c '…'», ninguna más, y ni un
            // salto de línea (csh no los admite) ni dos barras seguidas (que
            // fish convierte en una).
            assert_eq!(command.matches('\'').count(), 2, "{command}");
            assert!(command.starts_with("sh -c '") && command.ends_with('\''));
            assert!(!command.contains(['\n', '!']), "{command}");
            assert!(!command.contains("\\\\"), "{command}");
        }
    }

    /// La orden de verdad, con las shells que haya en esta máquina: entra en
    /// la carpeta, lo dice y deja una shell de inicio de sesión en ella.
    #[cfg(unix)]
    #[test]
    fn the_command_leaves_a_login_shell_in_the_folder() {
        use std::process::Command;

        let home = tempfile::tempdir().unwrap();
        let names = [
            "llano",
            "con espacios y acentos: Ñandú",
            "co'mi\"llas $(id) `id` \\0101",
            "acaba en salto\n",
            "-guion",
        ];
        for name in names {
            std::fs::create_dir(home.path().join(name)).unwrap();
        }
        // Cada shell saluda desde su perfil de inicio de sesión.
        for profile in [".profile", ".bash_profile", ".zprofile"] {
            std::fs::write(home.path().join(profile), "echo SALUDO\n").unwrap();
        }
        let base = std::fs::canonicalize(home.path()).unwrap();
        // La de Alpine y la de muchos routers: BusyBox hace de todo, también
        // de la `sh` que ejecuta la orden.
        let tools = tempfile::tempdir().unwrap();
        let ash = tools.path().join("ash");
        let busybox = ["/bin/busybox", "/usr/bin/busybox"];
        if let Some(busybox) = busybox.iter().find(|b| std::path::Path::new(b).exists()) {
            for name in [&ash, &tools.path().join("sh")] {
                std::os::unix::fs::symlink(busybox, name).unwrap();
            }
        }
        let ash = ash.to_str().unwrap();
        let run = |shell: &str, place: Place| {
            let mut command = Command::new(shell);
            if shell == ash {
                command.env("PATH", tools.path());
            }
            let output = command
                .args(["-c", &place.command().unwrap()])
                .env("HOME", &base)
                .env("SHELL", shell)
                .env("SHLVL", "7")
                .env_remove("ENV")
                .env_remove("BASH_ENV")
                .current_dir("/")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .and_then(|mut child| {
                    use std::io::Write as _;
                    let mut input = child.stdin.take().unwrap();
                    input.write_all(b"pwd; echo \"nivel $SHLVL\"\n")?;
                    drop(input);
                    child.wait_with_output()
                })
                .unwrap();
            assert!(output.status.success(), "{shell}: {output:?}");
            output.stdout
        };
        let shells = ["/bin/sh", "/bin/bash", "/bin/dash", "/usr/bin/zsh", ash];
        let present = shells
            .into_iter()
            .filter(|s| std::path::Path::new(s).exists());
        for shell in present {
            for name in names {
                for (place, folder) in [
                    (format!("{}/{name}", base.display()), base.join(name)),
                    (format!("~/{name}"), base.join(name)),
                    ("~".to_string(), base.clone()),
                ] {
                    let output = run(shell, Place::Folder(place.clone()));
                    let (entered, end) = find_mark(&output).unwrap();
                    assert!(entered, "{shell}: {place:?}");
                    let rest = String::from_utf8_lossy(&output[end..]);
                    let (said, level) = rest.rsplit_once("nivel ").unwrap();
                    assert_eq!(
                        said,
                        format!("SALUDO\n{}\n", folder.display()),
                        "{shell}: {place:?}"
                    );
                    // (dash no cuenta los niveles: no dice nada o, si la `sh`
                    // que la abre es bash, como en macOS, el 0 que deja ella.)
                    assert!(["1\n", "\n", "0\n"].contains(&level), "{shell}: {level:?}");
                }
            }
            // Una que no existe: lo dice y se queda en la de inicio, que es
            // donde deja el servidor.
            let output = run(shell, Place::Folder("/no/existe".into()));
            assert!(!find_mark(&output).unwrap().0, "{shell}");
        }

        // Los acentos como los cuenta una shell sin idioma; pero si hay una
        // que se llama así, es esa.
        let told = "AM-CM-1o nuevo";
        for name in ["Año nuevo", told] {
            std::fs::create_dir(home.path().join(name)).unwrap();
            let output = run("/bin/sh", Place::Folder(format!("~/{told}")));
            let output = String::from_utf8_lossy(&output);
            assert!(output.contains(&format!("/{name}\n")), "{output}");
        }
        for name in ["/srv/web", "/srv/COM-1", "/srv/M-", "/srv/Año", "~"] {
            assert_eq!(spelled_out(name), None, "{name}");
        }
    }

    /// Una shell que no entiende `-l` (dash antiguo, ksh88) se abre sin él, y
    /// lo que no es una shell conocida se ejecuta una sola vez.
    #[cfg(unix)]
    #[test]
    fn a_shell_without_login_option_still_opens() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;

        let dir = tempfile::tempdir().unwrap();
        for (name, runs) in [("ksh88", "xx"), ("menu", "x")] {
            let shell = dir.path().join(name);
            let log = dir.path().join(format!("{name}.veces"));
            std::fs::write(
                &shell,
                format!(
                    "#!/bin/sh\nprintf x >> {}\n\
                     [ \"$1\" = -l ] && {{ echo no entiendo -l; exit 2; }}\necho abierta\n",
                    log.display()
                ),
            )
            .unwrap();
            std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
            let output = Command::new("sh")
                .args(["-c", &folder("/").unwrap()])
                .env("SHELL", &shell)
                .output()
                .unwrap();
            let (entered, end) = find_mark(&output.stdout).unwrap();
            assert!(entered);
            assert_eq!(&output.stdout[end..], b"abierta\n", "{name}");
            assert_eq!(std::fs::read_to_string(&log).unwrap(), runs, "{name}");
        }
        // Sin saber qué shell es la del usuario (un servidor Windows con un
        // `sh` a mano) no se abre otra en su lugar. (bash la averigua solo.)
        if std::fs::canonicalize("/bin/sh").is_ok_and(|sh| sh.ends_with("dash")) {
            let output = Command::new("sh")
                .args(["-c", &folder("/").unwrap()])
                .env_remove("SHELL")
                .output()
                .unwrap();
            assert!(!output.status.success());
            assert_eq!(find_mark(&output.stdout), None);
        }
    }

    #[test]
    fn the_mark_is_found_even_in_pieces() {
        let sequence = b"hola\r\n\x1b]GodRemote;dir;1\x07$ ";
        for cut in 0..sequence.len() - 2 {
            let found = find_mark(&sequence[..cut]);
            assert_eq!(found, None, "{cut}");
        }
        assert_eq!(find_mark(sequence), Some((true, sequence.len() - 2)));
        assert_eq!(find_mark(b"\x1b]GodRemote;dir;0\x07"), Some((false, 18)));
        assert_eq!(find_mark(b"\x1b]GodRemote;dir;x\x07"), None);
        assert_eq!(find_mark(b"\x1b]GodRemote;tmux;1;/dev/pts/0\x07"), None);
    }
}
