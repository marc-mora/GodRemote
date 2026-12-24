//! Modo sudo del explorador: ver y tocar en un servidor lo que el usuario
//! no puede.
//!
//! SFTP no tiene sudo, así que hay que ir por el canal de órdenes de la
//! misma conexión SSH. En lugar de traducir cada operación a una orden de
//! shell (que obligaría a meter rutas y nombres de fichero dentro de una
//! línea de órdenes), se lanza **otro `sftp-server` como root**:
//!
//! ```text
//! sudo -n -- /usr/lib/openssh/sftp-server
//! ```
//!
//! y se habla con él el mismo protocolo SFTP. Así:
//!
//! - las rutas y los nombres **nunca** pasan por una shell: viajan dentro
//!   del protocolo, como con la sesión normal. Un nombre con comillas,
//!   espacios, saltos de línea o `$(...)` no puede ejecutar nada porque no
//!   hay nada que lo interprete;
//! - la línea de órdenes solo lleva constantes nuestras (`sudo`, sus
//!   opciones y una de las rutas conocidas de [`SERVERS`]);
//! - funciona todo lo que hace el explorador (listar, entrar, leer,
//!   escribir, borrar, renombrar y permisos) sin escribir nada aparte.
//!
//! Se imita a los contenedores (`crate::containers`): primero se prueba con
//! `sudo -n`, y si sudo pide contraseña se pide al usuario y se manda por la
//! entrada estándar (nunca en la línea de órdenes ni en un fichero). La
//! contraseña se usa para arrancar ese `sftp-server` (y el ayudante que
//! copia lo que SFTP no sabe, véase [`super::attributes`]) y se suelta: no se
//! guarda ni en disco ni en memoria, así que al apagar el modo no queda nada.
//!
//! La sesión se presta a los ficheros que se abren desde el explorador
//! mientras está encendido (el editor, «Seguir», «Comparar»; véase
//! [`super::root`]): así van también como root sin preguntar otra vez. Si se
//! cierra la pestaña del explorador, la sesión dura lo que dure el último de
//! ellos.

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use russh::{ChannelMsg, Sig};
use russh_sftp::client::SftpSession;
use tokio::sync::watch;

use super::attributes::Keeper;
use super::link::{Ended, Listening};
use crate::containers::{Output, explain, remote_line};
use crate::i18n::tr;
use crate::ssh::{Prompter, SshHandle};
use crate::trf;

/// Rutas en las que las distribuciones ponen el `sftp-server` de OpenSSH.
/// Es una lista cerrada a propósito: lo que contesta el servidor solo puede
/// elegir una de ellas, nunca traer una ruta nueva.
pub const SERVERS: &[&str] = &[
    "/usr/lib/openssh/sftp-server",
    "/usr/libexec/openssh/sftp-server",
    "/usr/lib/ssh/sftp-server",
    "/usr/libexec/sftp-server",
    "/usr/lib/sftp-server",
    "/usr/local/libexec/sftp-server",
];

/// Cuánto se espera a que sudo conteste y a que arranque el `sftp-server`.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Tope de lo que se guarda de lo que escriben las órdenes de prueba.
const MAX_OUTPUT: usize = 64 * 1024;

/// Lo que tarda una conexión, como mucho, en enterarse de su propio corte
/// después de que se acabe la sesión que va por ella.
const SETTLE: Duration = Duration::from_millis(300);

/// Una sesión SFTP que corre como root. Al soltar la última copia se cierra.
pub struct RootSession {
    pub sftp: Arc<SftpSession>,
    /// La conexión por la que va: mientras alguien tenga la sesión, no se
    /// cierra.
    handle: SshHandle,
    ended: Ended,
    /// Se ha cerrado a propósito, apagando el modo sudo.
    dismissed: watch::Sender<bool>,
    keeper: Keeper,
}

impl RootSession {
    pub(super) fn keeper(&self) -> &Keeper {
        &self.keeper
    }

    pub fn is_open(&self) -> bool {
        !*self.dismissed.borrow() && !self.ended.now() && !self.handle.is_closed()
    }

    /// Espera a que se acabe y dice por qué.
    pub async fn lost(&self) -> String {
        let mut dismissed = self.dismissed.subscribe();
        let mut ended = self.ended.clone();
        tokio::select! {
            _ = dismissed.wait_for(|over| *over) => {}
            () = ended.wait() => {}
        }
        if *self.dismissed.borrow() {
            return tr("Se ha apagado el modo sudo del explorador").to_string();
        }
        let settled = async {
            while !self.handle.is_closed() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        match tokio::time::timeout(SETTLE, settled).await {
            Ok(()) => tr("Se ha perdido la conexión").to_string(),
            Err(_) => tr("El servidor ha cerrado la sesión de root").to_string(),
        }
    }

    /// Por qué ha fallado algo que se estaba haciendo con ella, si es que se ha
    /// acabado. (Quien estaba escribiendo puede enterarse un poco antes.)
    pub async fn why_lost(&self) -> Option<String> {
        tokio::time::timeout(2 * SETTLE, self.lost()).await.ok()
    }

    /// La cierra para todos los que la tengan.
    async fn dismiss(&self) {
        self.dismissed.send_replace(true);
        let _ = self.sftp.close().await;
    }
}

/// El modo sudo de una conexión: mientras está encendido, la sesión SFTP
/// que corre como root. Todas las operaciones del explorador van por ella.
#[derive(Default)]
pub struct Sudo {
    session: Mutex<Option<Arc<RootSession>>>,
    /// Las que se han abierto por esta conexión con el modo apagado, para un
    /// fichero concreto (véase [`Sudo::lend`]).
    apart: Mutex<Vec<Weak<RootSession>>>,
}

impl Sudo {
    fn root(&self) -> Option<Arc<RootSession>> {
        self.session.lock().ok()?.clone()
    }

    /// La sesión con sudo, si está encendido.
    pub fn session(&self) -> Option<Arc<SftpSession>> {
        self.root().map(|root| root.sftp.clone())
    }

    pub fn is_on(&self) -> bool {
        self.session.lock().is_ok_and(|s| s.is_some())
    }

    fn set(&self, session: Option<Arc<RootSession>>) -> Option<Arc<RootSession>> {
        match self.session.lock() {
            Ok(mut slot) => std::mem::replace(&mut *slot, session),
            Err(_) => None,
        }
    }

    /// Enciende el modo: arranca el `sftp-server` con sudo y lo deja puesto.
    /// `host` es el equipo, tal como se le nombra al usuario.
    pub async fn turn_on(
        &self,
        handle: &SshHandle,
        prompter: &Prompter,
        host: String,
    ) -> Result<()> {
        let what = What { path: None, host };
        let session = Arc::new(start(handle, prompter, &what).await?);
        if let Some(old) = self.set(Some(session)) {
            old.dismiss().await;
        }
        Ok(())
    }

    /// Lo apaga: se cierra esa sesión y el explorador vuelve a la normal. Lo
    /// que estuviera abierto con ella también se queda sin root.
    pub async fn turn_off(&self) {
        if let Some(old) = self.set(None) {
            old.dismiss().await;
        }
    }

    /// Una sesión de root para el fichero `what`: la del modo, si está
    /// encendido, o una aparte. Para esa, sudo puede pedir la contraseña.
    pub(super) async fn lend(
        &self,
        handle: &SshHandle,
        prompter: &Prompter,
        what: &What,
    ) -> Result<Arc<RootSession>> {
        if let Some(root) = self.root().filter(|root| root.is_open()) {
            return Ok(root);
        }
        let root = Arc::new(start(handle, prompter, what).await?);
        if let Ok(mut apart) = self.apart.lock() {
            apart.retain(|other| other.strong_count() > 0);
            apart.push(Arc::downgrade(&root));
        }
        Ok(root)
    }

    /// Hay algo abierto como root por esta conexión fuera del explorador.
    pub(super) fn is_lent(&self) -> bool {
        // (Una copia es la del propio modo.)
        let the_mode = self
            .session
            .lock()
            .is_ok_and(|root| root.as_ref().is_some_and(|r| Arc::strong_count(r) > 1));
        the_mode
            || self
                .apart
                .lock()
                .is_ok_and(|apart| apart.iter().any(|root| root.strong_count() > 0))
    }
}

/// Para qué se abre una sesión de root: se dice al pedir la contraseña.
#[derive(Debug, Clone)]
pub(super) struct What {
    /// El fichero; sin él, es para todo el explorador.
    pub(super) path: Option<String>,
    pub(super) host: String,
}

/// Las órdenes para buscar el `sftp-server`: `ls` de las rutas conocidas (de
/// las que existen escribe el nombre; de las demás, un error que no
/// importa). No hace falta shell ninguna, así que no hay nada que entrecomillar.
pub fn probe_argv() -> Vec<String> {
    let mut argv = vec!["ls".to_string(), "-1".to_string()];
    argv.extend(SERVERS.iter().map(|path| path.to_string()));
    argv
}

/// Qué `sftp-server` hay, según lo que contestó el equipo. La salida del
/// servidor es entrada no fiable: solo se acepta si es, letra por letra, una
/// de las rutas que conocemos.
pub fn server_path(stdout: &str) -> Option<&'static str> {
    stdout
        .lines()
        .map(str::trim)
        .find_map(|line| SERVERS.iter().copied().find(|known| *known == line))
}

/// La línea que lanza el `sftp-server` con sudo. `ask` es para cuando sudo
/// pide contraseña: con `-k` no vale la que tenga guardada (así se sabe
/// seguro que leerá una línea de la entrada, y solo una) y con `-S` la lee
/// de ahí. Sin contraseña, `-n`, como en los contenedores.
///
/// Todo lo que lleva son constantes de este fichero; `server` tiene que ser
/// una de [`SERVERS`] (lo asegura [`server_path`]).
pub fn launch_line(server: &str, ask: bool) -> Option<String> {
    let mut argv = vec!["sudo".to_string()];
    argv.extend(
        if ask {
            ["-k", "-S"].as_slice()
        } else {
            &["-n"]
        }
        .iter()
        .map(|opt| opt.to_string()),
    );
    argv.push("--".to_string());
    argv.push(server.to_string());
    remote_line(&argv, false)
}

/// Por qué no ha podido sudo, con lo que escribió él mismo. Lo que dice el
/// servidor no es de fiar: se recorta y se le quitan los caracteres de
/// control y los que invierten la escritura ([`crate::containers::shown`]).
///
/// No se usa `explain(out, true)` de los contenedores porque su consejo
/// para el caso de la contraseña habla de docker y podman, que aquí no
/// vienen a cuento; para lo demás sí vale tal cual.
///
/// Con `asked`, se le ha dado una contraseña.
fn why(out: &Output, asked: bool) -> String {
    let errors = String::from_utf8_lossy(&out.stderr);
    // La contraseña puede ser buena y no tener derecho a esto. Lo dice en la
    // misma línea en la que la ha pedido.
    let forbidden = errors.lines().find(|line| {
        ["sudoers", "not allowed", "no está autorizado"]
            .iter()
            .any(|words| line.contains(words))
    });
    if asked && let Some(line) = forbidden {
        let detail = line.rsplit(": ").next().unwrap_or(line);
        let detail = crate::containers::shown(detail, 200);
        return trf!("sudo no lo permite: {detalle}", detalle = detail);
    }
    let mut said = errors
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("sudo:"));
    // (Con una contraseña que no vale, antes se queja de que no le llega otra.)
    let detail = if asked { said.next_back() } else { said.next() };
    let detail = detail.map(|line| crate::containers::shown(line, 200));
    match (asked, detail) {
        (true, Some(detail)) => trf!("La contraseña de sudo no vale: {detalle}", detalle = detail),
        (true, None) => tr("La contraseña de sudo no vale").into(),
        (false, Some(detail)) => trf!("sudo no lo permite: {detalle}", detalle = detail),
        (false, None) => explain(out, false),
    }
}

/// `true` si el fallo de `sudo -n` es «hace falta la contraseña». Se mira
/// como en los contenedores, sobre lo que escribió sudo.
fn needs_password(stderr: &str) -> bool {
    let lower = stderr.to_lowercase();
    ["password", "contraseña", "terminal is required", "askpass"]
        .iter()
        .any(|word| lower.contains(word))
}

/// Con qué se pide la contraseña: para todo el explorador o para un fichero.
fn question(What { path, host }: &What) -> String {
    // (Sale tal cual en la pantalla: con el modo presentación, tapado.)
    let Some(path) = path else {
        return trf!(
            "sudo pide la contraseña para abrir {host} con permisos de root. No se guarda: se \
             usa para abrir la sesión y se olvida.",
            host = crate::mask::names(host)
        );
    };
    trf!(
        "sudo pide la contraseña para abrir como root {path}, en {host}. No se guarda: se usa \
         para abrir la sesión y se olvida.",
        path = crate::mask::names(path),
        host = crate::mask::names(host)
    )
}

/// Arranca un `sftp-server` como root por la conexión que se le da.
pub(super) async fn start(
    handle: &SshHandle,
    prompter: &Prompter,
    what: &What,
) -> Result<RootSession> {
    // 1. ¿Dónde está el sftp-server de este equipo?
    let found = run(handle, &probe_line()?, None).await?;
    let server = server_path(&String::from_utf8_lossy(&found.stdout)).ok_or_else(|| {
        anyhow!(
            "{}",
            tr(
                "No se ha encontrado el sftp-server de OpenSSH en el equipo: sin él no se \
                puede abrir una sesión del explorador con sudo"
            )
        )
    })?;
    let line = |ask| {
        launch_line(server, ask)
            .ok_or_else(|| anyhow!("{}", tr("La orden lleva caracteres no admitidos")))
    };

    // 2. ¿Deja sudo lanzarlo sin contraseña? Se prueba con él mismo, que con
    //    la entrada cerrada termina sin hacer nada, y no con otra orden: hay
    //    reglas que piden la contraseña para unas y no para otras, o que solo
    //    permiten esta.
    let probe = run(handle, &line(false)?, None).await?;
    let ask = if probe.success() {
        false
    } else if needs_password(&String::from_utf8_lossy(&probe.stderr)) {
        true
    } else {
        bail!("{}", why(&probe, false));
    };

    // 3. Si hace falta, se pide la contraseña y se comprueba que vale (así
    //    se puede decir qué pasa: lo que escribe sudo no llega por el canal
    //    del protocolo, que no lee la salida de errores).
    let password = match ask {
        false => None,
        true => {
            let answer = prompter
                .secret(tr("Contraseña de sudo"), &question(what), false, false)
                .await
                .ok_or_else(|| anyhow!("{}", tr("Cancelado")))?;
            let check = run(handle, &line(true)?, Some(&answer.value)).await?;
            if !check.success() {
                bail!("{}", why(&check, true));
            }
            Some(answer.value)
        }
    };

    // 4. Y se lanza, hablándole el mismo protocolo SFTP.
    let line = line(ask)?;
    let open = async {
        let channel = handle
            .channel_open_session()
            .await
            .context(tr("El servidor no dejó abrir otro canal"))?;
        channel
            .exec(true, line.as_bytes())
            .await
            .context(tr("No se pudo lanzar sudo"))?;
        if let Some(password) = &password {
            // Por la entrada estándar y solo esto: sudo lee una línea y le
            // deja al sftp-server el resto del canal.
            send_password(&channel, password).await?;
        }
        let (reader, writer) = tokio::io::split(channel.into_stream());
        let (reader, ended) = Listening::new(reader);
        let sftp = SftpSession::new(tokio::io::join(reader, writer))
            .await
            .map_err(|e| anyhow!("{e}"))
            .context(tr("sudo no dejó abrir el sftp-server"))?;
        anyhow::Ok((sftp, ended))
    };
    let (sftp, ended) = tokio::time::timeout(TIMEOUT, open).await.map_err(|_| {
        anyhow!(
            "{}",
            trf!("sudo no contestó en {secs} s", secs = TIMEOUT.as_secs())
        )
    })??;
    // 5. Lo último que se hace con la contraseña antes de soltarla.
    let keeper = match &password {
        Some(password) => Keeper::with_password(handle, password).await,
        None => Keeper::free(handle),
    };
    Ok(RootSession {
        sftp: Arc::new(sftp),
        handle: handle.clone(),
        ended,
        dismissed: watch::Sender::new(false),
        keeper,
    })
}

/// La orden que busca el `sftp-server`.
fn probe_line() -> Result<String> {
    remote_line(&probe_argv(), false)
        .ok_or_else(|| anyhow!("{}", tr("La orden lleva caracteres no admitidos")))
}

/// Manda la contraseña por la entrada estándar del canal, con su salto de
/// línea y nada más.
async fn send_password(channel: &russh::Channel<russh::client::Msg>, password: &str) -> Result<()> {
    let mut line = Vec::with_capacity(password.len() + 1);
    line.extend_from_slice(password.as_bytes());
    line.push(b'\n');
    channel
        .data(&line[..])
        .await
        .context(tr("No se pudo mandar la contraseña a sudo"))
}

/// Ejecuta una orden en un canal propio y recoge lo que escribe (salida y
/// errores) y su código, para poder explicar lo que pase. Si se le da una
/// contraseña, se la manda por la entrada antes de escuchar. Y ahí se acaba lo
/// que va a leer: si no vale, sudo no se queda esperando otra, y un
/// `sftp-server` termina.
async fn run(handle: &SshHandle, line: &str, password: Option<&str>) -> Result<Output> {
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    let expired = || {
        anyhow!(
            "{}",
            trf!("sudo no contestó en {secs} s", secs = TIMEOUT.as_secs())
        )
    };
    let open = async {
        let channel = handle
            .channel_open_session()
            .await
            .context(tr("El servidor no dejó abrir otro canal"))?;
        channel
            .exec(true, line.as_bytes())
            .await
            .context(tr("No se pudo lanzar la orden"))?;
        if let Some(password) = password {
            send_password(&channel, password).await?;
        }
        let _ = channel.eof().await;
        anyhow::Ok(channel)
    };
    let mut channel = tokio::time::timeout_at(deadline, open)
        .await
        .map_err(|_| expired())??;
    let mut out = Output::default();
    let keep = |buffer: &mut Vec<u8>, data: &[u8]| {
        let room = MAX_OUTPUT.saturating_sub(buffer.len());
        buffer.extend_from_slice(&data[..data.len().min(room)]);
    };
    loop {
        let message = tokio::select! {
            message = channel.wait() => message,
            _ = tokio::time::sleep_until(deadline) => {
                let stop = async {
                    let _ = channel.eof().await;
                    let _ = channel.signal(Sig::TERM).await;
                    let _ = channel.close().await;
                };
                let _ = tokio::time::timeout(Duration::from_secs(3), stop).await;
                return Err(expired());
            }
        };
        match message {
            Some(ChannelMsg::Data { data }) => keep(&mut out.stdout, &data),
            Some(ChannelMsg::ExtendedData { data, .. }) => keep(&mut out.stderr, &data),
            Some(ChannelMsg::ExitStatus { exit_status }) => out.code = Some(exit_status),
            Some(ChannelMsg::ExitSignal { .. }) => out.code = Some(128),
            Some(ChannelMsg::Close) | None => break,
            Some(_) => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lo que podría contestar un servidor que quisiera colar algo.
    const NASTY: &[&str] = &[
        "/usr/lib/openssh/sftp-server; rm -rf /",
        "$(id)",
        "'; id; '",
        "/usr/lib/openssh/sftp-serverx",
        "../../usr/lib/openssh/sftp-server",
        "/usr/lib/openssh/sftp-server\u{202e}",
        "/usr/bin/sudo",
        "",
    ];

    #[test]
    fn only_a_known_sftp_server_is_accepted() {
        assert_eq!(
            server_path("/usr/lib/openssh/sftp-server\n"),
            Some("/usr/lib/openssh/sftp-server")
        );
        // La primera que exista de la lista.
        assert_eq!(
            server_path("/usr/libexec/sftp-server\n/usr/lib/sftp-server\n"),
            Some("/usr/libexec/sftp-server")
        );
        // Nada de lo que escriba el servidor se toma por bueno.
        for nasty in NASTY {
            assert_eq!(server_path(nasty), None, "{nasty:?}");
        }
        assert_eq!(server_path("ls: cannot access /x: No such file"), None);
        // Los espacios de sobra de una línea no cuentan.
        assert_eq!(
            server_path("  /usr/lib/openssh/sftp-server  "),
            Some("/usr/lib/openssh/sftp-server")
        );
        // Y lo que devuelve, salga de donde salga, es siempre una de
        // nuestras constantes: nunca texto del servidor.
        for nasty in NASTY {
            let mixed = format!("{nasty}\n/usr/lib/openssh/sftp-server\n{nasty}");
            let found = server_path(&mixed);
            assert_eq!(found, Some("/usr/lib/openssh/sftp-server"), "{nasty:?}");
            assert!(SERVERS.contains(&found.unwrap()));
        }
    }

    #[test]
    fn the_command_carries_only_our_own_words() {
        let line = launch_line("/usr/lib/openssh/sftp-server", false).unwrap();
        assert!(line.contains("\"sudo\" \"-n\" \"--\""), "{line}");
        assert!(line.contains("\"/usr/lib/openssh/sftp-server\""), "{line}");
        let asking = launch_line("/usr/lib/openssh/sftp-server", true).unwrap();
        assert!(asking.contains("\"sudo\" \"-k\" \"-S\" \"--\""), "{asking}");
        // Ni rastro de nada que una shell pudiera interpretar aparte de lo
        // que ponemos nosotros (ni comillas simples, ni `$`, ni acentos
        // graves, ni barras invertidas).
        for line in [&line, &asking] {
            let body = line.strip_prefix("exec sh -c '").unwrap();
            let body = body.strip_suffix('\'').unwrap();
            // `$PATH` es lo único que lleva `$`, y es nuestro.
            let body = body.replace("PATH=\"$PATH:", "");
            assert!(
                !body.contains('\'') && !body.contains('$') && !body.contains('`'),
                "{body}"
            );
            assert!(!body.contains('\\') && !body.contains('!'), "{body}");
        }
    }

    /// Las rutas y los nombres de fichero no aparecen en ninguna orden: van
    /// dentro del protocolo SFTP. La única línea que se manda es la de
    /// arrancar el servidor, y no depende de ellos.
    #[test]
    fn paths_never_reach_a_shell() {
        let lines: Vec<String> = SERVERS
            .iter()
            .flat_map(|server| [launch_line(server, false), launch_line(server, true)])
            .map(|line| line.expect("la línea se arma con constantes nuestras"))
            .chain(probe_line().ok())
            .collect();
        for nasty in NASTY.iter().filter(|n| !n.is_empty()) {
            for line in &lines {
                assert!(!line.contains(nasty), "{nasty:?} en {line}");
            }
        }
        // Las órdenes de buscar el servidor tampoco llevan nada de fuera.
        let argv = probe_argv();
        assert_eq!(&argv[..2], &["ls".to_string(), "-1".to_string()]);
        assert!(argv[2..].iter().all(|a| SERVERS.contains(&a.as_str())));
    }

    /// Lo que escribe sudo acaba a la vista del usuario: se recorta y no
    /// pasa ningún carácter de control ni de los que invierten la escritura.
    #[test]
    fn what_sudo_writes_is_cut_down_before_being_shown() {
        let out = |stderr: &str| Output {
            stderr: stderr.as_bytes().to_vec(),
            code: Some(1),
            ..Output::default()
        };
        let said = why(
            &out("Sorry, try again.\nsudo: no password was provided\n\
                 sudo: 1 incorrect password attempt\n"),
            true,
        );
        assert!(said.contains("1 incorrect password attempt"), "{said}");
        // Sin nada que contar, se dice lo que se sabe.
        assert_eq!(why(&out(""), true), "La contraseña de sudo no vale");
        let said = why(&out("ana is not in the sudoers file."), false);
        assert!(said.contains("not in the sudoers file"), "{said}");
        // Que no tenga derecho no quiere decir que la contraseña no valga.
        for said_by_sudo in [
            "ana is not in the sudoers file.",
            "Sorry, user ana is not allowed to execute '/usr/lib/x' as root on web-01.",
        ] {
            let prompted = format!("[sudo] password for ana: {said_by_sudo}\n");
            let expected = format!("sudo no lo permite: {said_by_sudo}");
            assert_eq!(why(&out(&prompted), true), expected);
        }

        // Caracteres de control, de los que invierten la escritura, y de
        // más: nada de eso llega tal cual.
        let nasty = format!(
            "sudo: \u{202e}odanrob\u{7}\n\u{1b}[2Jborrado: {}",
            "x".repeat(400)
        );
        for wrong in [true, false] {
            let said = why(&out(&nasty), wrong);
            assert!(!said.contains('\u{202e}'), "{said}");
            assert!(!said.chars().any(char::is_control), "{said}");
            // Solo la línea de sudo, y acotada.
            assert!(!said.contains("borrado"), "{said}");
            assert!(said.chars().count() < 300, "{}", said.chars().count());
        }
    }

    #[test]
    fn a_password_prompt_is_recognised() {
        assert!(needs_password("sudo: a password is required"));
        assert!(needs_password(
            "sudo: no tty present and no askpass program specified"
        ));
        assert!(needs_password("[sudo] password for ana:"));
        assert!(!needs_password("sudo: command not found"));
        assert!(!needs_password("gr_s_nosudo is not in the sudoers file."));
    }
}
