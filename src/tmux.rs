//! tmux integrado: un terminal SSH puede entrar en una sesión de tmux del
//! servidor en lugar de abrir una shell suelta, y volver a ella tras un
//! corte con todo lo que tuviera en marcha.
//!
//! Cómo va:
//! - Antes de abrir la shell se pregunta al servidor, por un canal aparte de
//!   la misma conexión, qué sesiones tiene (`tmux list-sessions`), con la
//!   salida acotada y poco tiempo de espera. Si no tiene tmux se sigue con
//!   la shell normal.
//! - Según el ajuste del equipo se elige la sesión en un selector dentro de
//!   la pestaña o se va directo a la fijada, y el canal del terminal ejecuta
//!   «engancharse o crear» (`tmux new-session -A -s nombre`) en vez de la
//!   shell. Al reconectar se vuelve a la misma sin preguntar.
//! - Justo antes, esa misma orden intenta crear la sesión por su cuenta
//!   (`new-session -d`): tmux solo deja que lo consiga uno, así que su
//!   resultado dice sin dudas si la sesión es nueva, aunque dos pestañas
//!   lleguen a la vez. Lo cuenta, con el terminal de su cliente, en una
//!   secuencia OSC que el emulador recoge sin enseñarla. Las órdenes al
//!   conectar solo se envían a una sesión recién creada: en una que ya
//!   existía se teclearían dentro de lo que estuviera en marcha.
//!
//! Lo que llega del servidor (nombres de sesión, el terminal del cliente)
//! es entrada no fiable: en una orden solo entra lo que pasa una lista
//! blanca estricta ([`valid_name`], [`valid_client`]), y lo demás se enseña
//! saneado ([`shown`]) sin poder elegirse.

use std::time::Duration;

use russh::ChannelMsg;
use serde::{Deserialize, Deserializer, Serialize};
use tokio::sync::{mpsc, oneshot};

use crate::i18n::tr;
use crate::model::{Protocol, Session};
use crate::ssh::{SshHandle, Waker};
use crate::terminal::{TermCmd, TermEvent};
use crate::trf;

/// Qué hacer con tmux al conectar el terminal de un equipo SSH.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Shell normal, sin tmux.
    #[serde(rename = "no")]
    Off,
    /// Enseñar al conectar las sesiones del servidor y elegir una.
    #[serde(rename = "preguntar")]
    Ask,
    /// Entrar siempre en esta sesión (se crea si no existe).
    #[serde(rename = "siempre")]
    Always(String),
}

impl Mode {
    /// Nombre de la opción, para enseñarla.
    pub fn label(&self) -> String {
        match self {
            Mode::Off => tr("No").to_string(),
            Mode::Ask => tr("Preguntar al conectar").to_string(),
            Mode::Always(name) => trf!("Siempre la sesión «{name}»", name = shown(name)),
        }
    }
}

/// Para `#[serde(deserialize_with)]`: un valor que esta versión no entienda
/// se lee como «sin definir», en vez de impedir que cargue el fichero.
pub fn lenient<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Mode>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).ok())
}

/// Lo que hará el terminal de esta sesión (ya resuelta con lo que herede de
/// sus carpetas). Solo los terminales SSH usan tmux.
pub fn mode_of(session: &Session) -> Mode {
    if session.protocol != Protocol::Ssh {
        return Mode::Off;
    }
    session.tmux.clone().unwrap_or(Mode::Off)
}

// ----------------------------------------------------------------------
// Nombres
// ----------------------------------------------------------------------

/// Longitud máxima de un nombre de sesión.
pub const MAX_NAME: usize = 64;

/// ¿Puede ir este nombre de sesión en una orden? Solo letras y cifras ASCII,
/// `_`, `-` y `.`, sin empezar por `-` (parecería una opción) y con la
/// longitud acotada. Todo lo demás (espacios, comillas, `$`, `;`, letras de
/// otros alfabetos…) se rechaza: no hay nada que escapar.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// Un nombre escrito por el usuario como lo dejará tmux: sin espacios
/// alrededor y con los puntos y los dos puntos cambiados por `_` (tmux no
/// los admite en el nombre de una sesión y los cambia él mismo).
pub fn normalize(name: &str) -> String {
    name.trim().replace(['.', ':'], "_")
}

/// Un nombre tal como llega del servidor, listo para enseñarlo: sin
/// caracteres de control ni de formato (los que invierten el sentido del
/// texto, los invisibles) y recortado.
pub fn shown(name: &str) -> String {
    let invisible = |c: char| {
        c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
    };
    let mut out: String = name
        .chars()
        .map(|c| if invisible(c) { '?' } else { c })
        .take(MAX_NAME)
        .collect();
    if name.chars().count() > MAX_NAME {
        out.push('…');
    }
    out
}

/// ¿Es esto el terminal de un cliente de tmux (`/dev/pts/3`)? Lo cuenta el
/// servidor y va en la orden de cambiar de sesión: la misma desconfianza.
pub fn valid_client(tty: &str) -> bool {
    let Some(rest) = tty.strip_prefix("/dev/") else {
        return false;
    };
    tty.len() <= 64
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'.'))
        && rest
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Valida (y deja como lo usará tmux) el nombre de una opción «Siempre esta
/// sesión» escrita por el usuario.
pub fn clean(mode: &mut Option<Mode>) -> Result<(), String> {
    if let Some(Mode::Always(name)) = mode {
        *name = normalize(name);
        if !valid_name(name) {
            return Err(trf!(
                "El nombre de la sesión de tmux solo puede llevar letras sin acentos, cifras, \
                 «_» y «-» (hasta {max})",
                max = MAX_NAME
            ));
        }
    }
    Ok(())
}

// ----------------------------------------------------------------------
// Lista de sesiones
// ----------------------------------------------------------------------

/// Una sesión de tmux del servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// El nombre que anuncia el servidor, saneado para enseñarlo.
    pub shown: String,
    /// El nombre, si pasa la lista blanca: solo entonces se puede elegir.
    pub name: Option<String>,
    /// Ventanas que tiene.
    pub windows: u32,
    /// Clientes que la tienen abierta ahora mismo.
    pub attached: u32,
    /// Cuándo se creó (segundos Unix, según el reloj del servidor).
    pub created: Option<i64>,
}

/// Sesiones que como mucho se enseñan.
pub const MAX_LISTED: usize = 100;
/// Bytes que como mucho se leen de la lista.
const MAX_LISTING: usize = 64 * 1024;
/// Espera máxima de la consulta: la conexión ya está hecha y la orden es
/// inmediata; si tarda más, el servidor no está para tmux.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
/// Espera máxima para cambiar de sesión.
const SWITCH_TIMEOUT: Duration = Duration::from_secs(10);

/// Campos de cada línea de la lista. El nombre va primero y puede llevar
/// `|`: los demás se leen desde el final.
const FORMAT: &str = "#{session_name}|#{session_windows}|#{session_attached}|#{session_created}";

/// Orden que lista las sesiones. Sale con 127 si no hay tmux; sin servidor
/// de tmux en marcha la lista está vacía. Va por `sh -c '…'` para que
/// funcione con cualquier shell de inicio (fish, csh…).
pub fn list_command() -> String {
    format!(
        "sh -c 'command -v tmux >/dev/null 2>&1 || exit 127; \
         tmux list-sessions -F \"{FORMAT}\" 2>/dev/null; exit 0'"
    )
}

/// Lee la salida de [`list_command`]. Las líneas que no tienen la forma
/// esperada se descartan; los nombres que no pasan la lista blanca se
/// quedan para enseñarlos, pero sin poder elegirse.
pub fn parse_listing(output: &str) -> Vec<Listed> {
    let mut out = vec![];
    for line in output.lines() {
        if out.len() >= MAX_LISTED {
            break;
        }
        let mut fields = line.trim_end_matches('\r').rsplitn(4, '|');
        let (Some(created), Some(attached), Some(windows), Some(raw)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let (Ok(windows), Ok(attached)) = (windows.parse::<u32>(), attached.parse::<u32>()) else {
            continue;
        };
        if raw.is_empty() {
            continue;
        }
        out.push(Listed {
            shown: shown(raw),
            name: valid_name(raw).then(|| raw.to_string()),
            windows,
            attached,
            created: created.parse::<i64>().ok().filter(|t| *t > 0),
        });
    }
    out
}

/// Por qué no se ha podido saber qué sesiones hay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListError {
    /// El servidor no tiene tmux (o no tiene una shell POSIX con la que
    /// preguntarle).
    Missing,
    /// La consulta falló o no contestó a tiempo.
    Failed(String),
}

/// Ejecuta una orden corta en un canal aparte de la conexión y devuelve su
/// código de salida y lo que escribió (como mucho `limit` bytes).
async fn run(
    handle: &SshHandle,
    command: &str,
    limit: usize,
) -> anyhow::Result<(Option<u32>, Vec<u8>)> {
    let mut channel = handle.channel_open_session().await?;
    channel.exec(true, command.as_bytes()).await?;
    let mut output = vec![];
    let mut code = None;
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Data { data }) => {
                let room = limit.saturating_sub(output.len());
                output.extend_from_slice(&data[..data.len().min(room)]);
                if output.len() >= limit {
                    break;
                }
            }
            Some(ChannelMsg::ExitStatus { exit_status }) => code = Some(exit_status),
            Some(ChannelMsg::Failure) => {
                anyhow::bail!("{}", tr("El servidor no permite ejecutar órdenes"))
            }
            Some(ChannelMsg::Close) | None => break,
            Some(_) => {}
        }
    }
    let _ = channel.close().await;
    Ok((code, output))
}

/// Pregunta al servidor qué sesiones de tmux tiene.
pub async fn list(handle: &SshHandle) -> Result<Vec<Listed>, ListError> {
    let command = list_command();
    match tokio::time::timeout(LIST_TIMEOUT, run(handle, &command, MAX_LISTING)).await {
        Err(_) => Err(ListError::Failed(
            tr("el servidor no ha contestado a tiempo").into(),
        )),
        Ok(Err(e)) => Err(ListError::Failed(format!("{e:#}"))),
        Ok(Ok((Some(0), output))) => Ok(parse_listing(&String::from_utf8_lossy(&output))),
        // Una lista enorme se corta: se enseña lo que haya llegado.
        Ok(Ok((None, output))) if output.len() >= MAX_LISTING => {
            Ok(parse_listing(&String::from_utf8_lossy(&output)))
        }
        Ok(Ok(_)) => Err(ListError::Missing),
    }
}

/// Nombre que se propone para una sesión nueva: uno que no esté ya.
pub fn propose(sessions: &[Listed]) -> String {
    let taken = |name: &str| sessions.iter().any(|s| s.shown == name);
    let mut name = "godremote".to_string();
    let mut n = 2;
    while taken(&name) && n < 1000 {
        name = format!("godremote-{n}");
        n += 1;
    }
    name
}

// ----------------------------------------------------------------------
// Órdenes
// ----------------------------------------------------------------------

/// Primer parámetro de la secuencia OSC con la que la orden de enganche
/// cuenta si ha creado la sesión y en qué terminal está su cliente:
/// `ESC ] GodRemote ; tmux ; 1|0 ; /dev/pts/N BEL`.
pub const OSC_MARK: &[u8] = b"GodRemote";
/// Segundo parámetro de esa secuencia.
pub const OSC_KIND: &[u8] = b"tmux";

/// Orden del canal del terminal para entrar en la sesión `name`: la crea si
/// no existe (y lo cuenta) y se engancha a ella. `None` si el nombre no
/// pasa la lista blanca.
pub fn attach_command(name: &str, cols: u16, rows: u16) -> Option<String> {
    if !valid_name(name) {
        return None;
    }
    let (cols, rows) = (cols.clamp(2, 500), rows.clamp(1, 300));
    Some(format!(
        "sh -c 'c=0; tmux new-session -d -s {name} -x {cols} -y {rows} 2>/dev/null && c=1; \
         printf \"\\033]GodRemote;tmux;%s;%s\\007\" \"$c\" \"$(tty)\"; \
         exec tmux new-session -A -s {name}'"
    ))
}

/// Orden que pasa el cliente de tmux del terminal `client` a la sesión
/// `name`, creándola si no existe. Escribe `1` si la ha creado y `0` si ya
/// existía. `None` si el nombre o el terminal no pasan la lista blanca.
pub fn switch_command(name: &str, client: &str, cols: u16, rows: u16) -> Option<String> {
    if !valid_name(name) || !valid_client(client) {
        return None;
    }
    let (cols, rows) = (cols.clamp(2, 500), rows.clamp(1, 300));
    Some(format!(
        "sh -c 'c=0; tmux new-session -d -s {name} -x {cols} -y {rows} 2>/dev/null && c=1; \
         tmux switch-client -c {client} -t ={name} || exit 3; echo $c'"
    ))
}

// ----------------------------------------------------------------------
// Al conectar (lado de la conexión)
// ----------------------------------------------------------------------

/// Qué abre el canal del terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// La shell normal.
    Shell,
    /// Entrar en esta sesión de tmux.
    Attach(String),
}

impl Plan {
    /// La orden que se ejecuta en lugar de la shell, si la hay.
    pub fn command(&self, cols: u16, rows: u16) -> Option<String> {
        match self {
            Plan::Shell => None,
            Plan::Attach(name) => attach_command(name, cols, rows),
        }
    }
}

/// Lo que la conexión cuenta al terminal sobre tmux.
pub enum Event {
    /// No se usa tmux: el servidor no lo tiene o no se pudo consultar.
    Unavailable(String),
    /// Elegir una sesión: el terminal enseña el selector y contesta.
    Choose(Box<Choose>),
    /// Se entra en esta sesión.
    Attaching(String),
    /// El usuario ha preferido no usar tmux en esta pestaña.
    Declined,
}

/// Lo que necesita el selector de sesiones al conectar.
pub struct Choose {
    pub sessions: Vec<Listed>,
    /// Nombre propuesto para una sesión nueva.
    pub proposed: String,
    pub reply: oneshot::Sender<Choice>,
}

/// Lo que se elige en el selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// Entrar en esta sesión (o crearla).
    Attach(String),
    /// Seguir sin tmux.
    NoTmux,
}

/// Antes de abrir la shell de un terminal SSH ya conectado: decide si se
/// entra en tmux y en qué sesión, preguntando al usuario si hace falta.
/// Mientras se espera, atiende al terminal (`size` recoge los cambios de
/// tamaño). `None` si la pestaña se ha cerrado entretanto.
pub async fn prepare(
    handle: &SshHandle,
    session: &Session,
    cmd_rx: &mut mpsc::UnboundedReceiver<TermCmd>,
    size: &mut (u16, u16),
    emit: &(dyn Fn(TermEvent) + Send + Sync),
) -> Option<Plan> {
    let mode = mode_of(session);
    if mode == Mode::Off {
        return Some(Plan::Shell);
    }
    let fixed = matches!(&mode, Mode::Always(name) if valid_name(name));
    let sessions = match list(handle).await {
        Ok(sessions) => sessions,
        // Con una sesión fija (también al volver tras un corte) la lista no
        // hace falta: si solo ha fallado la consulta (un servidor lento
        // justo después de recuperar la red), se intenta entrar igualmente.
        Err(ListError::Failed(error)) if fixed => {
            emit(TermEvent::Status(trf!(
                "No se pudo consultar tmux en el servidor ({error}): se intenta entrar igualmente.",
                error
            )));
            vec![]
        }
        Err(error) => {
            let message = match error {
                ListError::Missing => {
                    tr("El servidor no tiene tmux: se abre la shell normal.").to_string()
                }
                ListError::Failed(error) => trf!(
                    "No se pudo consultar tmux en el servidor ({error}): se abre la shell normal.",
                    error
                ),
            };
            emit(TermEvent::Tmux(Event::Unavailable(message)));
            return Some(Plan::Shell);
        }
    };
    let name = match mode {
        Mode::Always(name) if valid_name(&name) => name,
        // (Un nombre fijo que no vale se trata como «preguntar».)
        _ => {
            let (reply, answer) = oneshot::channel();
            let proposed = propose(&sessions);
            emit(TermEvent::Tmux(Event::Choose(Box::new(Choose {
                sessions,
                proposed,
                reply,
            }))));
            match wait_choice(answer, cmd_rx, size).await? {
                Choice::Attach(name) if valid_name(&name) => name,
                _ => {
                    emit(TermEvent::Tmux(Event::Declined));
                    return Some(Plan::Shell);
                }
            }
        }
    };
    emit(TermEvent::Tmux(Event::Attaching(name.clone())));
    Some(Plan::Attach(name))
}

/// Espera a que el usuario elija, atendiendo mientras tanto al terminal.
async fn wait_choice(
    mut answer: oneshot::Receiver<Choice>,
    cmd_rx: &mut mpsc::UnboundedReceiver<TermCmd>,
    size: &mut (u16, u16),
) -> Option<Choice> {
    loop {
        tokio::select! {
            choice = &mut answer => return choice.ok(),
            cmd = cmd_rx.recv() => match cmd {
                Some(TermCmd::Resize { cols, rows }) => *size = (cols, rows),
                Some(TermCmd::Input(_)) => {}
                Some(TermCmd::Close) | None => return None,
            },
        }
    }
}

// ----------------------------------------------------------------------
// En la pestaña (lado del terminal)
// ----------------------------------------------------------------------

/// Una fila del selector que se puede elegir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// Una de las sesiones de la lista (su posición).
    Session(usize),
    /// Una sesión nueva, con el nombre del campo.
    New,
    /// Sin tmux (solo al conectar).
    NoTmux,
}

/// El selector de sesiones abierto en una pestaña.
pub struct Picker {
    pub sessions: Vec<Listed>,
    /// Nombre de la sesión nueva (el campo de texto).
    pub new_name: String,
    /// Fila elegida con el teclado (posición en [`Picker::rows`]).
    pub selected: usize,
    /// Se abrió con «Cambiar de sesión…» y no al conectar.
    pub switching: bool,
    /// Sesión en la que está ahora la pestaña (al cambiar).
    pub current: Option<String>,
    /// El nombre escrito no vale.
    pub error: Option<String>,
    /// Ya se ha dado el foco al campo del nombre al abrirse.
    pub focused: bool,
    reply: Option<oneshot::Sender<Choice>>,
}

impl Picker {
    fn new(
        sessions: Vec<Listed>,
        proposed: String,
        switching: bool,
        current: Option<String>,
        reply: Option<oneshot::Sender<Choice>>,
    ) -> Self {
        let mut picker = Self {
            sessions,
            new_name: proposed,
            selected: 0,
            switching,
            current,
            error: None,
            focused: false,
            reply,
        };
        // De entrada, la primera que nadie tenga abierta; si no hay, una nueva.
        let rows = picker.rows();
        picker.selected = rows
            .iter()
            .position(|row| {
                matches!(row, Row::Session(i)
                    if picker.sessions[*i].attached == 0
                        && picker.sessions[*i].name != picker.current)
            })
            .or_else(|| rows.iter().position(|row| *row == Row::New))
            .unwrap_or(0);
        picker
    }

    /// Filas que se pueden elegir, en el orden en que se enseñan.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows: Vec<Row> = self
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| s.name.is_some())
            .map(|(i, _)| Row::Session(i))
            .collect();
        rows.push(Row::New);
        if !self.switching {
            rows.push(Row::NoTmux);
        }
        rows
    }

    /// Fila elegida ahora mismo.
    pub fn selected_row(&self) -> Row {
        let rows = self.rows();
        rows[self.selected.min(rows.len() - 1)]
    }

    /// Mueve la fila elegida (con las flechas).
    pub fn step(&mut self, down: bool) {
        let count = self.rows().len();
        self.selected = if down {
            (self.selected + 1).min(count - 1)
        } else {
            self.selected.saturating_sub(1)
        };
    }

    /// Lo que supone elegir una fila; `None` si el nombre nuevo no vale (y
    /// entonces se explica en [`Picker::error`]).
    pub fn choice_for(&mut self, row: Row) -> Option<Choice> {
        match row {
            Row::Session(i) => self.sessions.get(i)?.name.clone().map(Choice::Attach),
            Row::NoTmux => Some(Choice::NoTmux),
            Row::New => {
                let mut mode = Some(Mode::Always(self.new_name.clone()));
                match clean(&mut mode) {
                    Ok(()) => match mode {
                        Some(Mode::Always(name)) => Some(Choice::Attach(name)),
                        _ => None,
                    },
                    Err(error) => {
                        self.error = Some(error);
                        None
                    }
                }
            }
        }
    }
}

/// Lo que ha pasado con tmux y el terminal tiene que hacer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Happened {
    /// Un error para la barra de avisos (con tmux en pantalla no se escribe
    /// en el terminal: estropearía lo que dibuja).
    Error(String),
    /// La sesión en la que se ha entrado se acaba de crear: tocan las
    /// órdenes al conectar.
    Created,
}

/// Resultado de una tarea en segundo plano de «Cambiar de sesión…».
enum TaskResult {
    Listed(Result<Vec<Listed>, ListError>),
    Switched(Result<(String, bool), String>),
}

/// Lo que una pestaña de terminal sabe de su sesión de tmux.
#[derive(Default)]
pub struct TabState {
    /// Sesión en la que está, o a la que volverá al reconectar.
    pub session: Option<String>,
    /// El usuario eligió no usar tmux: al reconectar tampoco se usa.
    pub declined: bool,
    /// Terminal del cliente de tmux en el servidor (para cambiar de sesión).
    pub client: Option<String>,
    /// Selector abierto, si lo hay.
    pub picker: Option<Picker>,
    /// Ya se ha avisado de que el servidor no tiene tmux.
    noted: bool,
    /// Esperando a la secuencia que dice si la sesión es nueva.
    awaiting: bool,
    /// Tarea de «Cambiar de sesión…» en marcha.
    task: Option<std::sync::mpsc::Receiver<TaskResult>>,
    /// Con qué lanzar la segunda parte del cambio de sesión.
    runtime: Option<(tokio::runtime::Handle, Waker)>,
}

impl TabState {
    /// Atiende a lo que cuenta la conexión. Devuelve un aviso para el
    /// terminal, si lo hay.
    pub fn event(&mut self, event: Event) -> Option<String> {
        match event {
            Event::Unavailable(message) => {
                self.session = None;
                (!std::mem::replace(&mut self.noted, true)).then_some(message)
            }
            Event::Choose(choose) => {
                let Choose {
                    sessions,
                    proposed,
                    reply,
                } = *choose;
                self.picker = Some(Picker::new(sessions, proposed, false, None, Some(reply)));
                None
            }
            Event::Attaching(name) => {
                self.session = Some(name);
                self.declined = false;
                self.client = None;
                self.awaiting = true;
                None
            }
            Event::Declined => {
                self.session = None;
                self.declined = true;
                None
            }
        }
    }

    /// Se espera la secuencia de la orden de enganche: hasta que llegue no
    /// se envían las órdenes al conectar.
    pub fn awaiting(&self) -> bool {
        self.awaiting
    }

    /// Ha llegado la secuencia de la orden de enganche. Solo cuenta la
    /// primera tras engancharse (una que mande el servidor en otro momento
    /// se ignora). Devuelve si la sesión se acaba de crear.
    pub fn marked(&mut self, created: bool, tty: &str) -> bool {
        if !std::mem::take(&mut self.awaiting) {
            return false;
        }
        self.client = valid_client(tty).then(|| tty.to_string());
        created
    }

    /// El terminal vuelve a conectar: lo que dependía de la conexión
    /// anterior ya no vale (se conserva a qué sesión volver).
    pub fn restarted(&mut self) {
        self.closed();
    }

    /// La conexión del terminal se ha cerrado.
    pub fn closed(&mut self) {
        self.picker = None;
        self.awaiting = false;
        self.client = None;
        self.task = None;
    }

    /// Hay algo en marcha (el selector o un cambio de sesión).
    pub fn busy(&self) -> bool {
        self.picker.is_some() || self.task.is_some()
    }

    /// Lo que se recuerda de esta pestaña para volver a abrirla: su sesión
    /// de tmux o que se eligió no usarlo.
    pub fn saved(&self) -> Option<Mode> {
        match &self.session {
            Some(name) => Some(Mode::Always(name.clone())),
            None if self.declined => Some(Mode::Off),
            None => None,
        }
    }

    /// Ajusta la sesión con la que se reconecta esta pestaña: a la misma
    /// sesión de tmux sin preguntar, o sin tmux si así se eligió.
    pub fn resume(&self, session: &mut Session) {
        if session.protocol == Protocol::Ssh
            && let Some(saved) = self.saved()
        {
            session.tmux = Some(saved);
        }
    }

    /// Empieza «Cambiar de sesión…»: pide la lista al servidor por la
    /// conexión del terminal; cuando llega se abre el selector.
    pub fn start_switch(
        &mut self,
        rt: &tokio::runtime::Handle,
        waker: Waker,
        ssh: Option<&SshHandle>,
    ) {
        let Some(handle) = ssh.cloned() else {
            return;
        };
        if self.busy() || self.client.is_none() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = waker.clone();
        rt.spawn(async move {
            let _ = tx.send(TaskResult::Listed(list(&handle).await));
            wake();
        });
        self.task = Some(rx);
        self.runtime = Some((rt.clone(), waker));
    }

    /// Lo elegido en el selector. Al conectar se contesta a la conexión; al
    /// cambiar de sesión se lanza el cambio.
    pub fn answer(
        &mut self,
        choice: Choice,
        ssh: Option<&SshHandle>,
        cols: u16,
        rows: u16,
    ) -> Vec<Happened> {
        let Some(mut picker) = self.picker.take() else {
            return vec![];
        };
        if let Some(reply) = picker.reply.take() {
            let _ = reply.send(choice);
            return vec![];
        }
        let Choice::Attach(name) = choice else {
            return vec![];
        };
        if self.session.as_deref() == Some(name.as_str()) {
            return vec![];
        }
        let (Some(handle), Some(client), Some((rt, waker))) =
            (ssh.cloned(), self.client.clone(), self.runtime.clone())
        else {
            return vec![Happened::Error(
                tr("No se puede cambiar de sesión: la conexión ya no está").into(),
            )];
        };
        let (tx, rx) = std::sync::mpsc::channel();
        rt.spawn(async move {
            let _ = tx.send(TaskResult::Switched(
                switch(&handle, name, &client, cols, rows).await,
            ));
            waker();
        });
        self.task = Some(rx);
        vec![]
    }

    /// Recoge lo que hayan terminado las tareas de «Cambiar de sesión…».
    pub fn poll(&mut self) -> Vec<Happened> {
        let Some(rx) = &self.task else {
            return vec![];
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return vec![],
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.task = None;
                return vec![];
            }
        };
        self.task = None;
        match result {
            TaskResult::Listed(Ok(sessions)) => {
                let proposed = propose(&sessions);
                let current = self.session.clone();
                self.picker = Some(Picker::new(sessions, proposed, true, current, None));
                vec![]
            }
            TaskResult::Listed(Err(error)) => {
                let error = match error {
                    ListError::Missing => tr("el servidor no tiene tmux").to_string(),
                    ListError::Failed(error) => error,
                };
                vec![Happened::Error(trf!(
                    "No se pudieron consultar las sesiones de tmux: {error}",
                    error
                ))]
            }
            TaskResult::Switched(Ok((name, created))) => {
                self.session = Some(name);
                if created {
                    vec![Happened::Created]
                } else {
                    vec![]
                }
            }
            TaskResult::Switched(Err(error)) => vec![Happened::Error(trf!(
                "No se pudo cambiar de sesión de tmux: {error}",
                error
            ))],
        }
    }
}

/// Pasa el cliente de tmux del terminal a otra sesión. Devuelve la sesión
/// y si se ha creado.
async fn switch(
    handle: &SshHandle,
    name: String,
    client: &str,
    cols: u16,
    rows: u16,
) -> Result<(String, bool), String> {
    let Some(command) = switch_command(&name, client, cols, rows) else {
        return Err(tr("el nombre de la sesión no es válido").into());
    };
    match tokio::time::timeout(SWITCH_TIMEOUT, run(handle, &command, 256)).await {
        Err(_) => Err(tr("el servidor no ha contestado a tiempo").into()),
        Ok(Err(e)) => Err(format!("{e:#}")),
        Ok(Ok((Some(0), output))) => Ok((name, String::from_utf8_lossy(&output).trim() == "1")),
        Ok(Ok((code, _))) => Err(trf!(
            "tmux no pudo hacerlo (código {code})",
            code = code.map_or("?".to_string(), |c| c.to_string())
        )),
    }
}

/// La sesión con la que se abre un duplicado de una pestaña: si esta usa
/// tmux, se pregunta (para no engancharse dos veces a la misma sin
/// querer; tmux lo permite, así que se puede elegir).
pub fn duplicated(mut session: Session, source: &TabState) -> Session {
    if session.protocol == Protocol::Ssh
        && (source.session.is_some() || mode_of(&session) != Mode::Off)
    {
        session.tmux = Some(Mode::Ask);
    }
    session
}

/// La sesión con la que se reabre al arrancar una pestaña, con lo que se
/// recordó de ella ([`TabState::saved`]): vuelve a la misma sesión de tmux
/// sin preguntar, o sin tmux si así se eligió (si el equipo sigue usando
/// tmux; si no, se queda sin él).
pub fn restored(mut session: Session, saved: Option<&Mode>) -> Session {
    if mode_of(&session) == Mode::Off {
        return session;
    }
    match saved {
        Some(Mode::Always(name)) if valid_name(name) => {
            session.tmux = Some(Mode::Always(name.clone()));
        }
        Some(Mode::Off) => session.tmux = Some(Mode::Off),
        _ => {}
    }
    session
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_names_are_checked_against_a_strict_whitelist() {
        for good in ["main", "web-01", "a_b", "v1.2", "X", &"a".repeat(MAX_NAME)] {
            assert!(valid_name(good), "{good:?}");
        }
        for bad in [
            "",
            "-t",
            "dos palabras",
            "a'b",
            "a\"b",
            "$(reboot)",
            "`id`",
            "a;b",
            "a|b",
            "a&b",
            "a\nb",
            "a\\b",
            "a/b",
            "a:b",
            "=a",
            "~a",
            "*",
            "ñandú",
            "e\u{1b}[31m",
            "a\u{202e}b",
            &"a".repeat(MAX_NAME + 1),
        ] {
            assert!(!valid_name(bad), "{bad:?}");
        }
        // Lo que escribe el usuario se deja como lo dejaría tmux.
        assert_eq!(normalize("  web.app:1 "), "web_app_1");
        let mut mode = Some(Mode::Always(" mi.sesion ".into()));
        assert_eq!(clean(&mut mode), Ok(()));
        assert_eq!(mode, Some(Mode::Always("mi_sesion".into())));
        let mut mode = Some(Mode::Always("con espacio".into()));
        assert!(clean(&mut mode).is_err());
        let mut mode = Some(Mode::Ask);
        assert_eq!(clean(&mut mode), Ok(()));
    }

    #[test]
    fn names_from_the_server_are_shown_sanitized() {
        assert_eq!(shown("normal"), "normal");
        assert_eq!(shown("e\u{1b}[31mvil"), "e?[31mvil");
        assert_eq!(shown("a\u{202e}b\u{200b}"), "a?b?");
        let long = "x".repeat(200);
        assert_eq!(shown(&long).chars().count(), MAX_NAME + 1);
        assert!(shown(&long).ends_with('…'));
    }

    #[test]
    fn client_terminals_are_checked() {
        assert!(valid_client("/dev/pts/3"));
        assert!(valid_client("/dev/ttyp1"));
        for bad in [
            "",
            "not a tty",
            "/dev/",
            "/dev/pts/../../etc/passwd",
            "/dev/pts//3",
            "/dev/pts/3;reboot",
            "/dev/pts/3 -t x",
            "/tmp/pts",
            "dev/pts/3",
        ] {
            assert!(!valid_client(bad), "{bad:?}");
        }
    }

    #[test]
    fn listings_are_parsed_and_bounded() {
        let output = "trabajo|3|0|1700000000\n\
                      build|1|2|1700000100\r\n\
                      x y|1|0|1700000200\n\
                      con|barra|2|1|1700000300\n\
                      e\\033[31mvil|1|0|1700000400\n\
                      basura sin campos\n\
                      mal|x|0|1\n\
                      |1|0|1\n\
                      sin-fecha|1|0|\n";
        let listed = parse_listing(output);
        let names: Vec<(&str, Option<&str>)> = listed
            .iter()
            .map(|s| (s.shown.as_str(), s.name.as_deref()))
            .collect();
        assert_eq!(
            names,
            [
                ("trabajo", Some("trabajo")),
                ("build", Some("build")),
                ("x y", None),
                ("con|barra", None),
                ("e\\033[31mvil", None),
                ("sin-fecha", Some("sin-fecha")),
            ]
        );
        assert_eq!(
            (listed[0].windows, listed[0].attached, listed[0].created),
            (3, 0, Some(1_700_000_000))
        );
        assert_eq!(listed[1].attached, 2);
        assert_eq!(listed[5].created, None);
        assert!(parse_listing("").is_empty());

        let many: String = (0..500).map(|i| format!("s{i}|1|0|1\n")).collect();
        assert_eq!(parse_listing(&many).len(), MAX_LISTED);
    }

    #[test]
    fn commands_only_take_whitelisted_names() {
        assert_eq!(
            attach_command("trabajo", 120, 40).unwrap(),
            "sh -c 'c=0; tmux new-session -d -s trabajo -x 120 -y 40 2>/dev/null && c=1; \
             printf \"\\033]GodRemote;tmux;%s;%s\\007\" \"$c\" \"$(tty)\"; \
             exec tmux new-session -A -s trabajo'"
        );
        assert_eq!(attach_command("a'; reboot; '", 80, 24), None);
        assert_eq!(attach_command("", 80, 24), None);
        // Tamaños absurdos se acotan.
        assert!(
            attach_command("a", 0, 9999)
                .unwrap()
                .contains("-x 2 -y 300")
        );
        assert_eq!(
            switch_command("otra", "/dev/pts/7", 80, 24).unwrap(),
            "sh -c 'c=0; tmux new-session -d -s otra -x 80 -y 24 2>/dev/null && c=1; \
             tmux switch-client -c /dev/pts/7 -t =otra || exit 3; echo $c'"
        );
        assert_eq!(switch_command("otra", "/dev/pts/7;id", 80, 24), None);
        assert_eq!(switch_command("$(id)", "/dev/pts/7", 80, 24), None);
        // La lista no lleva nada que venga de fuera.
        assert!(list_command().starts_with("sh -c 'command -v tmux"));
        assert_eq!(Plan::Shell.command(80, 24), None);
        assert_eq!(
            Plan::Attach("x".into()).command(80, 24),
            attach_command("x", 80, 24)
        );
    }

    #[test]
    fn modes_are_saved_with_spanish_names_and_read_leniently() {
        #[derive(Serialize, Deserialize, Default)]
        #[serde(default)]
        struct Holder {
            #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
            tmux: Option<Mode>,
        }
        let json = |mode: Mode| serde_json::to_string(&Holder { tmux: Some(mode) }).unwrap();
        assert_eq!(json(Mode::Off), r#"{"tmux":"no"}"#);
        assert_eq!(json(Mode::Ask), r#"{"tmux":"preguntar"}"#);
        assert_eq!(
            json(Mode::Always("main".into())),
            r#"{"tmux":{"siempre":"main"}}"#
        );
        let read = |text: &str| serde_json::from_str::<Holder>(text).unwrap().tmux;
        assert_eq!(read(r#"{"tmux":"preguntar"}"#), Some(Mode::Ask));
        assert_eq!(
            read(r#"{"tmux":{"siempre":"x"}}"#),
            Some(Mode::Always("x".into()))
        );
        assert_eq!(read("{}"), None);
        // Lo que no se entiende no impide cargar el resto.
        assert_eq!(read(r#"{"tmux":"quizas"}"#), None);
        assert_eq!(read(r#"{"tmux":{"siempre":7}}"#), None);
    }

    fn listed(name: &str, attached: u32) -> Listed {
        Listed {
            shown: shown(name),
            name: valid_name(name).then(|| name.to_string()),
            windows: 1,
            attached,
            created: None,
        }
    }

    #[test]
    fn the_picker_starts_on_a_free_session_and_walks_the_choosable_rows() {
        let sessions = vec![
            listed("abierta", 1),
            listed("rara rara", 0),
            listed("libre", 0),
        ];
        let proposed = propose(&sessions);
        assert_eq!(proposed, "godremote");
        let (reply, _answer) = oneshot::channel();
        let mut picker = Picker::new(sessions, proposed, false, None, Some(reply));
        assert_eq!(
            picker.rows(),
            [Row::Session(0), Row::Session(2), Row::New, Row::NoTmux]
        );
        assert_eq!(picker.selected_row(), Row::Session(2));
        picker.step(true);
        picker.step(true);
        picker.step(true);
        assert_eq!(picker.selected_row(), Row::NoTmux);
        picker.step(false);
        assert_eq!(picker.selected_row(), Row::New);
        assert_eq!(
            picker.choice_for(Row::New),
            Some(Choice::Attach("godremote".into()))
        );
        picker.new_name = "mal nombre".into();
        assert_eq!(picker.choice_for(Row::New), None);
        assert!(picker.error.is_some());
        picker.new_name = "bien.hecho".into();
        assert_eq!(
            picker.choice_for(Row::New),
            Some(Choice::Attach("bien_hecho".into()))
        );
        assert_eq!(
            picker.choice_for(Row::Session(0)),
            Some(Choice::Attach("abierta".into()))
        );
        // Al cambiar de sesión no hay «sin tmux», y sin sesiones libres se
        // empieza por una nueva.
        let switching = Picker::new(
            vec![listed("actual", 1)],
            "godremote".into(),
            true,
            Some("actual".into()),
            None,
        );
        assert_eq!(switching.rows(), [Row::Session(0), Row::New]);
        assert_eq!(switching.selected_row(), Row::New);
        assert_eq!(
            propose(&[listed("godremote", 0), listed("godremote-2", 0)]),
            "godremote-3"
        );
    }

    #[test]
    fn only_the_first_marker_after_attaching_counts() {
        let mut state = TabState::default();
        // Sin engancharse, una secuencia del servidor no hace nada.
        assert!(!state.marked(true, "/dev/pts/1"));
        assert_eq!(state.client, None);
        assert_eq!(state.event(Event::Attaching("main".into())), None);
        assert!(state.awaiting());
        assert!(state.marked(true, "/dev/pts/4"));
        assert_eq!(state.client.as_deref(), Some("/dev/pts/4"));
        assert!(!state.marked(true, "/dev/pts/4"));
        // Reenganchado: no es nueva; un terminal raro no se guarda.
        state.restarted();
        state.event(Event::Attaching("main".into()));
        assert!(!state.marked(false, "/dev/pts/9;id"));
        assert_eq!(state.client, None);

        // Al reconectar se vuelve a la misma sesión sin preguntar.
        let mut session = Session {
            tmux: Some(Mode::Ask),
            ..Default::default()
        };
        state.resume(&mut session);
        assert_eq!(session.tmux, Some(Mode::Always("main".into())));
        // Elegir «sin tmux» también se recuerda.
        state.event(Event::Declined);
        let mut session = Session {
            tmux: Some(Mode::Ask),
            ..Default::default()
        };
        state.resume(&mut session);
        assert_eq!(session.tmux, Some(Mode::Off));
        // El aviso de que no hay tmux se da una sola vez.
        assert!(state.event(Event::Unavailable("no hay".into())).is_some());
        assert!(state.event(Event::Unavailable("no hay".into())).is_none());
    }

    #[test]
    fn folders_give_their_tmux_to_hosts_without_one() {
        use crate::model::{Node, Tree};
        let mut tree = Tree::default();
        let prod = tree.add_folder(None, "Producción");
        let web = tree.add_folder(Some(prod), "Web");
        if let Some(Node::Folder(f)) = tree.find_mut(prod) {
            f.defaults.tmux = Some(Mode::Always("prod".into()));
        }
        let plain = Session::default();
        let ask = Session {
            tmux: Some(Mode::Ask),
            ..Default::default()
        };
        let off = Session {
            tmux: Some(Mode::Off),
            ..Default::default()
        };
        tree.upsert_session(Some(web), plain.clone());
        tree.upsert_session(Some(web), ask.clone());
        tree.upsert_session(Some(web), off.clone());
        let resolved = |tree: &Tree, id| mode_of(&tree.resolved_session(id).unwrap());
        assert_eq!(resolved(&tree, plain.id), Mode::Always("prod".into()));
        assert_eq!(resolved(&tree, ask.id), Mode::Ask);
        assert_eq!(resolved(&tree, off.id), Mode::Off);
        // La más cercana manda; y el editor sabe de dónde viene.
        if let Some(Node::Folder(f)) = tree.find_mut(web) {
            f.defaults.tmux = Some(Mode::Ask);
        }
        assert_eq!(resolved(&tree, plain.id), Mode::Ask);
        assert_eq!(
            tree.inherited(Some(web)).tmux,
            Some(("Web".to_string(), Mode::Ask))
        );
        // Sin carpeta que lo defina, no hay tmux.
        assert_eq!(mode_of(&Tree::default().resolve(&plain, None)), Mode::Off);
        // Se guarda y se vuelve a leer con el equipo y con la carpeta.
        let json = serde_json::to_string(&tree).unwrap();
        let back: Tree = serde_json::from_str(&json).unwrap();
        assert_eq!(back, tree);
        let old: Session = serde_json::from_str(r#"{"name":"viejo"}"#).unwrap();
        assert_eq!(old.tmux, None);
    }

    #[test]
    fn duplicates_ask_and_restored_tabs_go_back() {
        let mut attached = TabState::default();
        attached.event(Event::Attaching("main".into()));
        let session = Session {
            tmux: Some(Mode::Always("main".into())),
            ..Default::default()
        };
        assert_eq!(duplicated(session.clone(), &attached).tmux, Some(Mode::Ask));
        let plain = Session::default();
        assert_eq!(duplicated(plain.clone(), &TabState::default()).tmux, None);

        // Lo que se recuerda de cada pestaña al cerrar, y cómo se reabre.
        assert_eq!(attached.saved(), Some(Mode::Always("main".into())));
        let mut declined = TabState::default();
        declined.event(Event::Declined);
        assert_eq!(declined.saved(), Some(Mode::Off));
        assert_eq!(TabState::default().saved(), None);
        let asking = Session {
            tmux: Some(Mode::Ask),
            ..Default::default()
        };
        let main = Mode::Always("main".into());
        assert_eq!(
            restored(asking.clone(), attached.saved().as_ref()).tmux,
            Some(main.clone())
        );
        assert_eq!(
            restored(asking.clone(), declined.saved().as_ref()).tmux,
            Some(Mode::Off)
        );
        assert_eq!(restored(asking.clone(), None).tmux, Some(Mode::Ask));
        // Si el equipo ya no usa tmux, o el nombre no vale, no se fuerza.
        assert_eq!(restored(plain.clone(), Some(&main)).tmux, None);
        assert_eq!(
            restored(asking.clone(), Some(&Mode::Always("$(id)".into()))).tmux,
            Some(Mode::Ask)
        );
        // Solo SSH usa tmux.
        let telnet = Session {
            protocol: Protocol::Telnet,
            tmux: Some(Mode::Ask),
            ..Default::default()
        };
        assert_eq!(mode_of(&telnet), Mode::Off);
    }
}
