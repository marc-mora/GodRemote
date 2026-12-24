//! Abrir GodRemote desde fuera: destinos de la línea de órdenes y enlaces
//! `ssh://`, `sftp://`, `rdp://`, `vnc://` y `telnet://`.
//!
//! - `godremote ssh://ana@equipo:2222` (y los demás esquemas): un enlace.
//! - `godremote ssh ana@equipo[:puerto]`: lo mismo, tecleado a mano.
//! - `godremote --abrir "Nombre"`: un equipo guardado en el árbol.
//! - `godremote --espacio "Nombre"`: un espacio de trabajo guardado
//!   ([`crate::workspaces`]).
//!
//! Un enlace puede venir de una página web, así que se trata como entrada
//! hostil: no se ejecuta nada de lo que traiga ni se acepta nada que cambie
//! el comportamiento (los parámetros de consulta y los de conexión se
//! ignoran), el equipo solo puede ser un nombre ASCII o una dirección IP
//! (nada que empiece por `-`, ni espacios, ni caracteres de control o
//! invisibles), la contraseña que traiga (`usuario:clave@`) se ignora y se
//! avisa, y antes de conectar se pide confirmación (eso lo hace la
//! interfaz). Lo que se teclea en la línea de órdenes pasa por las mismas
//! comprobaciones, pero no se confirma.
//!
//! El sistema entrega los enlaces con `--enlace URL` (así lo registran el
//! `.desktop` de Linux y el registro de Windows): detrás de esa marca solo
//! puede haber un enlace, para que unas comillas metidas en la dirección no
//! puedan colar más argumentos.

pub mod instance;
pub mod register;

use std::net::Ipv6Addr;

use uuid::Uuid;

use crate::i18n::tr;
use crate::model::{AuthMethod, Protocol, Session, Tree};
use crate::trf;

/// Esquemas de enlace que se entienden, con su protocolo.
pub const SCHEMES: [(&str, Protocol); 5] = [
    ("ssh", Protocol::Ssh),
    ("sftp", Protocol::Sftp),
    ("rdp", Protocol::Rdp),
    ("vnc", Protocol::Vnc),
    ("telnet", Protocol::Telnet),
];

/// Marca con la que el sistema pasa un enlace.
pub const LINK_FLAG: &str = "--enlace";
/// Destinos que se abren como mucho de una vez.
pub const MAX_TARGETS: usize = 16;
/// Argumentos que se leen como mucho (también los que llegan de otro
/// proceso).
pub const MAX_ARGS: usize = 64;
const MAX_URL: usize = 2048;
const MAX_HOST: usize = 253;
const MAX_USER: usize = 128;
const MAX_PATH: usize = 1024;
const MAX_NAME: usize = 512;
/// Trozos `clave=valor` de un enlace `rdp://` al estilo de Microsoft.
const MAX_RDP_FIELDS: usize = 64;

/// De dónde viene una petición.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Un enlace (`ssh://…`): puede venir de cualquier parte, así que se
    /// confirma antes de conectar.
    Link,
    /// Tecleado en la línea de órdenes (`godremote ssh ana@equipo`).
    Typed,
}

/// Un destino de red ya comprobado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub protocol: Protocol,
    /// Usuario (vacío si no se ha dicho).
    pub user: String,
    /// Nombre o dirección del equipo (una IPv6, sin corchetes).
    pub host: String,
    /// Puerto, si se ha dicho.
    pub port: Option<u16>,
    /// Carpeta remota en la que abrir SFTP (`~/…` es relativa a la carpeta
    /// personal).
    pub path: Option<String>,
}

/// Algo que el enlace traía y no se ha hecho.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// Traía una contraseña.
    Password,
    /// Traía parámetros (de consulta, de conexión…).
    Parameters,
    /// Traía una ruta que este protocolo no usa.
    Path,
}

/// Qué hay que abrir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Un equipo por su dirección.
    Address(Address),
    /// Un equipo guardado, por su nombre, su ruta o su identificador.
    Saved(String),
    /// Un espacio de trabajo, por su nombre o su identificador.
    Workspace(String),
}

/// Una pestaña que se ha pedido abrir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub target: Target,
    pub origin: Origin,
    pub notices: Vec<Notice>,
}

/// Lo que se pide en la línea de órdenes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Escribir la ayuda y salir.
    Help,
    /// Escribir la versión y salir.
    Version,
    /// Abrir la ventana con estas pestañas (ninguna: como siempre).
    Open(Vec<Request>),
}

/// Lo que la ventana recibe al arrancar: sus propios destinos y el canal
/// por el que le llegarán los de las siguientes invocaciones.
#[derive(Default)]
pub struct Startup {
    pub requests: Vec<Request>,
    pub listener: Option<instance::Listener>,
}

impl Notice {
    /// Aviso para el usuario.
    pub fn text(self) -> &'static str {
        match self {
            Notice::Password => tr("El enlace traía una contraseña: se ha ignorado."),
            Notice::Parameters => tr("Se han ignorado los parámetros que traía el enlace."),
            Notice::Path => tr("Se ha ignorado la ruta que traía el enlace."),
        }
    }
}

impl Address {
    /// El puerto al que se conectará.
    pub fn port(&self) -> u16 {
        self.port.unwrap_or(self.protocol.default_port())
    }

    /// La dirección escrita como enlace, rehecha a partir de lo comprobado
    /// (no del texto que llegó): siempre con el puerto y con el usuario
    /// codificado, para que nada en él se pueda confundir con el equipo.
    pub fn url(&self) -> String {
        let mut out = format!("{}://", scheme_of(self.protocol));
        if !self.user.is_empty() {
            out.push_str(&encode(&self.user, "@:/;?#[]%"));
            out.push('@');
        }
        if self.host.contains(':') {
            out.push('[');
            out.push_str(&self.host);
            out.push(']');
        } else {
            out.push_str(&self.host);
        }
        out.push_str(&format!(":{}", self.port()));
        if let Some(path) = &self.path {
            if !path.starts_with('/') {
                out.push('/');
            }
            out.push_str(&encode(path, "?#%"));
        }
        out
    }

    /// La sesión de una conexión rápida a esta dirección (sin nada
    /// guardado), como la de la pantalla de inicio.
    pub fn session(&self) -> Session {
        Session {
            name: String::new(),
            protocol: self.protocol,
            host: self.host.clone(),
            port: self.port(),
            username: self.user.clone(),
            auth: AuthMethod::Password,
            ..Default::default()
        }
    }
}

/// El esquema de enlace de un protocolo.
pub fn scheme_of(protocol: Protocol) -> &'static str {
    SCHEMES
        .iter()
        .find(|(_, p)| *p == protocol)
        .map(|(scheme, _)| *scheme)
        .unwrap_or("ssh")
}

fn protocol_of(word: &str) -> Option<Protocol> {
    SCHEMES
        .iter()
        .find(|(scheme, _)| scheme.eq_ignore_ascii_case(word))
        .map(|(_, p)| *p)
}

/// Caracteres que no se ven o que cambian cómo se ve el texto que los
/// rodea: de control, de formato (marcas de dirección, espacios de anchura
/// cero…) y separadores de línea. Con ellos un nombre podría disimular otro.
fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{600}'..='\u{605}'
                | '\u{61c}'
                | '\u{6dd}'
                | '\u{70f}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0001}'
                | '\u{e0020}'..='\u{e007f}'
        )
        || (c.is_whitespace() && c != ' ')
}

/// Un texto que llega de fuera, apto para enseñarlo en un mensaje: sin
/// caracteres invisibles y recortado.
pub fn shown(text: &str) -> String {
    let mut out: String = text
        .chars()
        .take(80)
        .map(|c| if is_hidden(c) { '\u{fffd}' } else { c })
        .collect();
    if text.chars().count() > 80 {
        out.push('…');
    }
    out
}

/// Codifica con `%` los caracteres de `special`, los espacios y lo que no
/// se vería.
fn encode(text: &str, special: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c == ' ' || is_hidden(c) || special.contains(c) {
            let mut buffer = [0u8; 4];
            for byte in c.encode_utf8(&mut buffer).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Deshace la codificación `%XX` (que debe dar UTF-8 válido).
fn decode(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .filter(|h| h.chars().all(|c| c.is_ascii_hexdigit()))
                .ok_or_else(|| tr("El enlace lleva una codificación «%» no válida").to_string())?;
            out.push(u8::from_str_radix(hex, 16).map_err(|e| e.to_string())?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| tr("El enlace lleva una codificación «%» no válida").into())
}

/// Comprueba el nombre o la dirección de un equipo.
fn check_host(host: &str) -> Result<(), String> {
    if host.is_empty() {
        return Err(tr("Falta el equipo al que conectar").into());
    }
    if host.len() > MAX_HOST {
        return Err(tr("El nombre del equipo es demasiado largo").into());
    }
    if host.starts_with('-') || host.starts_with('.') {
        return Err(trf!(
            "«{equipo}» no es un nombre de equipo válido",
            equipo = shown(host)
        ));
    }
    if !host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
    {
        return Err(trf!(
            "«{equipo}» no es un nombre de equipo válido: solo puede llevar letras sin acentos, \
             números, «-», «.» y «_» (un nombre con acentos, en su forma xn--…)",
            equipo = shown(host)
        ));
    }
    Ok(())
}

/// Comprueba un usuario.
fn check_user(user: &str) -> Result<(), String> {
    if user.chars().count() > MAX_USER {
        return Err(tr("El usuario es demasiado largo").into());
    }
    if user.chars().any(is_hidden) || user.starts_with('-') || user.trim() != user {
        return Err(trf!(
            "«{usuario}» no es un usuario válido",
            usuario = shown(user)
        ));
    }
    Ok(())
}

fn parse_port(text: &str) -> Result<Option<u16>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    if text.len() > 5 || !text.chars().all(|c| c.is_ascii_digit()) {
        return Err(tr("Puerto no válido").into());
    }
    match text.parse::<u16>() {
        Ok(port) if port > 0 => Ok(Some(port)),
        _ => Err(tr("Puerto no válido").into()),
    }
}

/// `equipo[:puerto]`, `[IPv6][:puerto]` o, si `bare_ipv6`, una IPv6 sin
/// corchetes (y entonces sin puerto).
fn parse_host_port(text: &str, bare_ipv6: bool) -> Result<(String, Option<u16>), String> {
    if let Some(inner) = text.strip_prefix('[') {
        let (address, tail) = inner
            .split_once(']')
            .ok_or_else(|| tr("Dirección IPv6 mal formada").to_string())?;
        let address: Ipv6Addr = address
            .parse()
            .map_err(|_| tr("Dirección IPv6 mal formada").to_string())?;
        let port = match tail {
            "" => None,
            tail => parse_port(
                tail.strip_prefix(':')
                    .ok_or_else(|| tr("Dirección IPv6 mal formada").to_string())?,
            )?,
        };
        return Ok((address.to_string(), port));
    }
    let (host, port) = match text.matches(':').count() {
        0 => (text, None),
        1 => {
            let (host, port) = text.split_once(':').unwrap_or((text, ""));
            (host, parse_port(port)?)
        }
        _ => {
            return match text.parse::<Ipv6Addr>() {
                Ok(address) if bare_ipv6 => Ok((address.to_string(), None)),
                _ => Err(tr("Una dirección IPv6 va entre corchetes: [2001:db8::1]:22").into()),
            };
        }
    };
    check_host(host)?;
    Ok((host.to_string(), port))
}

/// Separa `usuario[;parámetros][:contraseña]`: devuelve el usuario sin
/// decodificar y anota lo que se ignora.
fn split_userinfo<'a>(info: &'a str, notices: &mut Vec<Notice>) -> &'a str {
    let info = match info.split_once(':') {
        Some((info, password)) => {
            if !password.is_empty() {
                notices.push(Notice::Password);
            }
            info
        }
        None => info,
    };
    match info.split_once(';') {
        Some((user, params)) => {
            if !params.is_empty() {
                notices.push(Notice::Parameters);
            }
            user
        }
        None => info,
    }
}

fn dedup(mut notices: Vec<Notice>) -> Vec<Notice> {
    let mut seen = Vec::new();
    notices.retain(|n| {
        let new = !seen.contains(n);
        seen.push(*n);
        new
    });
    notices
}

/// Lee un enlace (`ssh://usuario@equipo:puerto`, `sftp://…/ruta`…).
pub fn parse_url(text: &str) -> Result<Request, String> {
    if text.len() > MAX_URL {
        return Err(tr("El enlace es demasiado largo").into());
    }
    // Los enlaces van en ASCII: lo demás (espacios incluidos) se codifica
    // con «%». Así no puede haber nada invisible en el texto.
    if !text.chars().all(|c| c.is_ascii_graphic()) {
        return Err(tr(
            "El enlace lleva espacios o caracteres no válidos (deben ir codificados con «%»)",
        )
        .into());
    }
    let (scheme, rest) = text
        .split_once(':')
        .ok_or_else(|| trf!("No se entiende el enlace «{enlace}»", enlace = shown(text)))?;
    let protocol = protocol_of(scheme).ok_or_else(|| {
        trf!(
            "GodRemote no abre los enlaces «{esquema}:» (sí ssh, sftp, rdp, vnc y telnet)",
            esquema = shown(scheme)
        )
    })?;
    let rest = rest
        .strip_prefix("//")
        .ok_or_else(|| trf!("No se entiende el enlace «{enlace}»", enlace = shown(text)))?;
    let mut notices = Vec::new();
    // Fragmento y parámetros de consulta: se ignoran.
    let rest = match rest.split_once('#') {
        Some((rest, _)) => {
            notices.push(Notice::Parameters);
            rest
        }
        None => rest,
    };
    let rest = match rest.split_once('?') {
        Some((rest, _)) => {
            notices.push(Notice::Parameters);
            rest
        }
        None => rest,
    };
    if protocol == Protocol::Rdp && is_microsoft_rdp(rest) {
        return parse_microsoft_rdp(rest, notices);
    }
    let (authority, path) = match rest.find('/') {
        Some(at) => rest.split_at(at),
        None => (rest, ""),
    };
    // Una «@» de más en el usuario debe ir codificada: con dos, no se
    // sabe dónde acaba el usuario y empieza el equipo.
    if authority.matches('@').count() > 1 {
        return Err(tr("El enlace lleva más de una «@»: no se sabe cuál es el equipo").into());
    }
    let (user, host_port) = match authority.split_once('@') {
        Some((info, host_port)) => (decode(split_userinfo(info, &mut notices))?, host_port),
        None => (String::new(), authority),
    };
    check_user(&user)?;
    let (host, port) = parse_host_port(host_port, false)?;
    let path = match path {
        "" | "/" => None,
        path => {
            let path = decode(path)?;
            if path.chars().count() > MAX_PATH || path.chars().any(is_hidden) {
                return Err(tr("La ruta del enlace no es válida").into());
            }
            if protocol == Protocol::Sftp {
                // `sftp://equipo/~/datos` es relativa a la carpeta personal.
                Some(match path.strip_prefix("/~") {
                    Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
                    _ => path,
                })
            } else {
                notices.push(Notice::Path);
                None
            }
        }
    };
    Ok(Request {
        target: Target::Address(Address {
            protocol,
            user,
            host,
            port,
            path,
        }),
        origin: Origin::Link,
        notices: dedup(notices),
    })
}

/// ¿Es un enlace `rdp://` al estilo de Microsoft
/// (`rdp://full%20address=s:equipo:3389&username=s:ana&…`)?
fn is_microsoft_rdp(rest: &str) -> bool {
    let first = rest.split('&').next().unwrap_or_default();
    let Ok(first) = decode(first) else {
        return false;
    };
    first.split_once('=').is_some_and(|(key, value)| {
        !key.is_empty()
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ')
            && value.len() >= 2
            && matches!(&value[..2], "s:" | "i:" | "b:")
    })
}

/// De un enlace `rdp://` al estilo de Microsoft solo se toman el equipo
/// (`full address`), el puerto (`server port`) y el usuario (`username`);
/// lo demás (programas que arrancar, carpetas que compartir…) se ignora.
fn parse_microsoft_rdp(rest: &str, mut notices: Vec<Notice>) -> Result<Request, String> {
    let mut address = None;
    let mut port = None;
    let mut user = String::new();
    for (index, field) in rest.split('&').enumerate() {
        if index >= MAX_RDP_FIELDS {
            notices.push(Notice::Parameters);
            break;
        }
        let field = decode(field)?;
        let (key, value) = field.split_once('=').unwrap_or((&field, ""));
        let value = value.get(2..).unwrap_or_default();
        match key.trim().to_ascii_lowercase().as_str() {
            "full address" if address.is_none() => address = Some(parse_host_port(value, false)?),
            "server port" if port.is_none() => port = parse_port(value)?,
            "username" if user.is_empty() => {
                check_user(value)?;
                user = value.to_string();
            }
            "" => {}
            "password 51" => notices.push(Notice::Password),
            _ => notices.push(Notice::Parameters),
        }
    }
    let (host, own_port) =
        address.ok_or_else(|| tr("El enlace rdp:// no dice a qué equipo conectar").to_string())?;
    Ok(Request {
        target: Target::Address(Address {
            protocol: Protocol::Rdp,
            user,
            host,
            port: own_port.or(port),
            path: None,
        }),
        origin: Origin::Link,
        notices: dedup(notices),
    })
}

/// Lee un destino tecleado: `[usuario@]equipo[:puerto]`.
pub fn parse_target(protocol: Protocol, text: &str) -> Result<Request, String> {
    if text.len() > MAX_URL || text.chars().any(is_hidden) {
        return Err(trf!(
            "«{destino}» no es un destino válido",
            destino = shown(text)
        ));
    }
    let mut notices = Vec::new();
    let (user, host_port) = match text.rsplit_once('@') {
        Some((info, host_port)) => (split_userinfo(info, &mut notices), host_port),
        None => ("", text),
    };
    check_user(user)?;
    let (host, port) = parse_host_port(host_port, true)?;
    Ok(Request {
        target: Target::Address(Address {
            protocol,
            user: user.to_string(),
            host,
            port,
            path: None,
        }),
        origin: Origin::Typed,
        notices: dedup(notices),
    })
}

fn saved(name: &str) -> Result<Request, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(is_hidden) {
        return Err(trf!(
            "«{nombre}» no es un nombre de equipo válido",
            nombre = shown(name)
        ));
    }
    Ok(Request {
        target: Target::Saved(name.to_string()),
        origin: Origin::Typed,
        notices: vec![],
    })
}

/// `--espacio "Nombre"`: un espacio de trabajo.
fn workspace(name: &str) -> Result<Request, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(is_hidden) {
        return Err(trf!(
            "«{nombre}» no es un nombre de espacio de trabajo válido",
            nombre = shown(name)
        ));
    }
    Ok(Request {
        target: Target::Workspace(name.to_string()),
        origin: Origin::Typed,
        notices: vec![],
    })
}

/// Lee los argumentos de la línea de órdenes (sin el del programa).
pub fn parse_args<S: AsRef<str>>(args: &[S]) -> Result<Command, String> {
    if args.len() > MAX_ARGS {
        return Err(tr("Demasiados argumentos").into());
    }
    let mut help = false;
    let mut version = false;
    let mut requests = Vec::new();
    let mut args = args.iter().map(AsRef::as_ref);
    while let Some(arg) = args.next() {
        match arg {
            "-h" | "--help" | "--ayuda" => help = true,
            "-V" | "--version" => version = true,
            LINK_FLAG | "--link" => {
                // Lo que pasa el sistema: un enlace, o nada (al abrir la
                // aplicación desde el menú). Con más, alguien ha colado
                // argumentos dentro de la dirección.
                let rest: Vec<&str> = args.by_ref().collect();
                match rest.as_slice() {
                    [] => {}
                    [url] => requests.push(parse_url(url)?),
                    _ => {
                        return Err(trf!(
                            "Detrás de {marca} solo puede ir un enlace",
                            marca = LINK_FLAG
                        ));
                    }
                }
            }
            "--abrir" | "--open" => {
                let name = args.next().ok_or_else(|| {
                    trf!(
                        "Falta el nombre del equipo detrás de {opcion}",
                        opcion = arg
                    )
                })?;
                requests.push(saved(name)?);
            }
            _ if arg.starts_with("--abrir=") || arg.starts_with("--open=") => {
                let (_, name) = arg.split_once('=').unwrap_or_default();
                requests.push(saved(name)?);
            }
            "--espacio" | "--workspace" => {
                let name = args.next().ok_or_else(|| {
                    trf!(
                        "Falta el nombre del espacio de trabajo detrás de {opcion}",
                        opcion = arg
                    )
                })?;
                requests.push(workspace(name)?);
            }
            _ if arg.starts_with("--espacio=") || arg.starts_with("--workspace=") => {
                let (_, name) = arg.split_once('=').unwrap_or_default();
                requests.push(workspace(name)?);
            }
            _ if arg.starts_with('-') => {
                return Err(trf!("Opción desconocida: {opcion}", opcion = shown(arg)));
            }
            _ if arg.contains("://") => requests.push(parse_url(arg)?),
            _ => match protocol_of(arg) {
                Some(protocol) => {
                    let target = args.next().ok_or_else(|| {
                        trf!(
                            "Falta el destino detrás de «{protocolo}»: {protocolo} usuario@equipo[:puerto]",
                            protocolo = arg
                        )
                    })?;
                    requests.push(parse_target(protocol, target)?);
                }
                None => {
                    return Err(trf!(
                        "No se entiende «{argumento}»: escribe un enlace (ssh://usuario@equipo) \
                         o un protocolo y un destino (ssh usuario@equipo)",
                        argumento = shown(arg)
                    ));
                }
            },
        }
        if requests.len() > MAX_TARGETS {
            return Err(trf!(
                "Como mucho se abren {max} pestañas de una vez",
                max = MAX_TARGETS
            ));
        }
    }
    Ok(if help {
        Command::Help
    } else if version {
        Command::Version
    } else {
        Command::Open(requests)
    })
}

/// Los argumentos del programa, como texto. Uno que no sea UTF-8 válido no
/// se puede comprobar: es un error.
pub fn args_as_text(
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> Result<Vec<String>, String> {
    args.into_iter()
        .take(MAX_ARGS + 1)
        .map(|arg| {
            arg.into_string().map_err(|arg| {
                trf!(
                    "Argumento no válido: {argumento}",
                    argumento = shown(&arg.to_string_lossy())
                )
            })
        })
        .collect()
}

// --- Equipos guardados -------------------------------------------------------

/// Partes de una ruta «Carpeta / Sub / Nombre», sin espacios alrededor.
fn path_parts(path: &str) -> Vec<String> {
    path.split('/')
        .map(|part| part.trim().to_string())
        .collect()
}

/// El equipo guardado que se pide con `--abrir`: por su identificador, por
/// su ruta en el árbol (`Carpeta/Sub/Nombre`) o por su nombre, primero tal
/// cual y luego sin distinguir mayúsculas. Si hay varios, es un error.
pub fn find_saved(tree: &Tree, query: &str) -> Result<Uuid, String> {
    let query = query.trim();
    if let Ok(id) = Uuid::parse_str(query)
        && tree.session(id).is_some()
    {
        return Ok(id);
    }
    let paths = tree.session_paths();
    let wanted = path_parts(query);
    let candidates = |same: &dyn Fn(&str, &str) -> bool| -> Vec<Uuid> {
        paths
            .iter()
            .filter(|(id, path)| {
                let parts = path_parts(path);
                let by_path = parts.len() == wanted.len()
                    && parts.iter().zip(&wanted).all(|(a, b)| same(a, b));
                let by_name = tree
                    .session(*id)
                    .is_some_and(|s| same(s.display_name().trim(), query));
                by_path || by_name
            })
            .map(|(id, _)| *id)
            .collect()
    };
    let mut found = candidates(&|a, b| a == b);
    if found.is_empty() {
        found = candidates(&|a, b| a.to_lowercase() == b.to_lowercase());
    }
    match found.as_slice() {
        [id] => Ok(*id),
        [] => Err(trf!(
            "No hay ningún equipo guardado que se llame «{nombre}»",
            nombre = shown(query)
        )),
        several => Err(trf!(
            "Hay {n} equipos guardados que se llaman «{nombre}»: escribe su ruta \
             (Carpeta/Sub/Nombre) o su identificador",
            n = several.len(),
            nombre = shown(query)
        )),
    }
}

/// Comprueba que los equipos guardados que se piden existen.
pub fn check_saved(requests: &[Request], tree: &Tree) -> Result<(), String> {
    for request in requests {
        if let Target::Saved(name) = &request.target {
            find_saved(tree, name)?;
        }
    }
    Ok(())
}

/// Comprueba que los espacios de trabajo que se piden existen.
pub fn check_workspaces(
    requests: &[Request],
    store: &crate::workspaces::WorkspaceStore,
) -> Result<(), String> {
    for request in requests {
        if let Target::Workspace(name) = &request.target {
            store.find(name)?;
        }
    }
    Ok(())
}

/// Un equipo de la misma familia de protocolos (SSH y SFTP van juntos).
fn same_family(a: Protocol, b: Protocol) -> bool {
    a == b || (a.is_ssh() && b.is_ssh())
}

/// El equipo guardado que coincide con una dirección: el mismo equipo (sin
/// distinguir mayúsculas), el mismo puerto si se ha dicho y el mismo
/// usuario si se ha dicho (con lo heredado de sus carpetas). Antes los del
/// mismo protocolo, y entre ellos el primero del árbol.
pub fn find_match(tree: &Tree, address: &Address) -> Option<Uuid> {
    let unbracket = |host: &str| {
        host.trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_ascii_lowercase()
    };
    let host = unbracket(&address.host);
    let matches: Vec<Session> = tree
        .session_paths()
        .into_iter()
        .filter_map(|(id, _)| tree.resolved_session(id))
        .filter(|s| {
            same_family(s.protocol, address.protocol)
                && unbracket(&s.host) == host
                && address.port.is_none_or(|port| s.port == port)
                && (address.user.is_empty() || s.username.trim() == address.user)
        })
        .collect();
    matches
        .iter()
        .find(|s| s.protocol == address.protocol)
        .or(matches.first())
        .map(|s| s.id)
}

// --- Al arrancar -------------------------------------------------------------

/// Qué hacer al arrancar, según la línea de órdenes.
pub enum Launch {
    /// Abrir la ventana.
    Window(Startup),
    /// Terminar ya, con este código (la ayuda, un error, o los destinos ya
    /// están en la ventana que estaba abierta).
    Done(std::process::ExitCode),
}

/// Lee la línea de órdenes y, si GodRemote ya está abierto (y
/// `single_window`), le pasa los destinos. `relaunched`: este proceso lo ha
/// lanzado otro de GodRemote que no pudo abrir su ventana (véase
/// `main.rs`); los destinos son suyos, así que no se pasan a nadie.
pub fn startup(single_window: bool, relaunched: bool) -> Launch {
    let args = match args_as_text(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(e) => return Launch::Done(fail(&e)),
    };
    let requests = match parse_args(&args) {
        Ok(Command::Help) => {
            say(&help(&program_name()));
            return Launch::Done(std::process::ExitCode::SUCCESS);
        }
        Ok(Command::Version) => {
            say(&version());
            return Launch::Done(std::process::ExitCode::SUCCESS);
        }
        Ok(Command::Open(requests)) => requests,
        Err(e) => return Launch::Done(fail(&e)),
    };
    if requests
        .iter()
        .any(|r| matches!(r.target, Target::Saved(_)))
    {
        let tree = Tree::load(&crate::paths::sessions_file()).unwrap_or_default();
        if let Err(e) = check_saved(&requests, &tree) {
            return Launch::Done(fail(&e));
        }
    }
    if requests
        .iter()
        .any(|r| matches!(r.target, Target::Workspace(_)))
    {
        use crate::workspaces::WorkspaceStore;
        let file = WorkspaceStore::file(&crate::paths::data_dir());
        let store = WorkspaceStore::load_lenient(&file)
            .map(|(store, _)| store)
            .unwrap_or_default();
        if let Err(e) = check_workspaces(&requests, &store) {
            return Launch::Done(fail(&e));
        }
    }
    // Con la prueba de arranque, cada ventana va por su cuenta.
    let channel = single_window && std::env::var_os(crate::ui::probe::ENV).is_none();
    if channel && !relaunched && !requests.is_empty() {
        match instance::forward(&args) {
            instance::Forward::Delivered => return Launch::Done(std::process::ExitCode::SUCCESS),
            instance::Forward::NoInstance => {}
            instance::Forward::Failed(e) => {
                eprintln!("No se pudo pasar la petición a la ventana abierta ({e}): se abre otra")
            }
        }
    }
    let listener = if channel {
        instance::Listener::start()
            .inspect_err(|e| eprintln!("Sin canal entre ventanas: {e}"))
            .ok()
    } else {
        None
    };
    Launch::Window(Startup { requests, listener })
}

/// Nombre con el que se ha llamado al programa.
fn program_name() -> String {
    std::env::args_os()
        .next()
        .map(std::path::PathBuf::from)
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "godremote".into())
}

/// Escribe la ayuda o la versión. El ejecutable de Windows no tiene
/// consola: si su salida no va a ninguna parte (no se ha redirigido), se
/// enseña en un cuadro de diálogo.
fn say(text: &str) {
    if has_stdout() {
        print!("{text}");
        if !text.ends_with('\n') {
            println!();
        }
    } else {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Info)
            .set_title("GodRemote")
            .set_description(text)
            .show();
    }
}

/// Un error en los argumentos: se escribe y, si nadie lo va a ver en una
/// consola (lo ha lanzado el navegador o el escritorio), también se enseña
/// en un cuadro de diálogo. No se abre nada.
fn fail(message: &str) -> std::process::ExitCode {
    use std::io::IsTerminal;
    eprintln!("GodRemote: {message}");
    if !std::io::stderr().is_terminal() {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("GodRemote")
            .set_description(trf!("No se abre nada: {error}", error = message))
            .show();
    }
    std::process::ExitCode::from(2)
}

#[cfg(windows)]
fn has_stdout() -> bool {
    use std::os::windows::io::AsRawHandle;
    let handle = std::io::stdout().as_raw_handle();
    !handle.is_null() && handle as isize != -1
}

#[cfg(not(windows))]
fn has_stdout() -> bool {
    true
}

// --- Ayuda y versión ---------------------------------------------------------

/// La versión, como la enseña `--version`.
///
/// También la lee la versión anterior cuando se actualiza sola, para saber
/// que ha bajado la buena y que funciona en ese equipo
/// (`crate::updater::install`): si cambia cómo empieza, las que ya están
/// instaladas no se podrán actualizar a esta.
pub fn version() -> String {
    let edition = if crate::HAS_EMBEDDED_RDP {
        tr("Edición completa")
    } else {
        tr("Edición SSH reforzada")
    };
    format!(
        "GodRemote {} · {}",
        env!("CARGO_PKG_VERSION"),
        trf!(
            "{edition} · librería SSH russh {version}",
            edition,
            version = crate::RUSSH_VERSION
        )
    )
}

/// La ayuda de `--help`. `program` es el nombre con el que se ha llamado.
pub fn help(program: &str) -> String {
    let mut out = format!("{}\n\n", version());
    out.push_str(&trf!(
        "Uso:\n  {programa} [DESTINO…]\n\nCada destino abre una pestaña:\n  \
         ssh://usuario@equipo:puerto    un enlace; también sftp://, rdp://, vnc:// y telnet://\n  \
         ssh usuario@equipo[:puerto]    lo mismo, con sftp, rdp, vnc o telnet\n  \
         --abrir \"Nombre\"               un equipo guardado, por su nombre, su ruta\n                                 \
         (Carpeta/Sub/Nombre) o su identificador (también --open)\n\nOpciones:\n  \
         -h, --help, --ayuda            esta ayuda\n  \
         -V, --version                  la versión\n  \
         --enlace URL                   lo usa el sistema para pasar un enlace\n",
        programa = program
    ));
    out.push_str(&format!(
        "  {:<31}{}\n",
        tr("--espacio \"Nombre\""),
        tr("un espacio de trabajo guardado, por su nombre (también --workspace)")
    ));
    for line in [
        tr("Los enlaces se confirman antes de conectar, y la contraseña que traigan se ignora."),
        tr("Si GodRemote ya está abierto, las pestañas se abren en esa ventana."),
    ] {
        out.push('\n');
        out.push_str(line);
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests;
