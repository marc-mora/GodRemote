//! Contenedores de un equipo: Docker, Podman y Kubernetes.
//!
//! Se pregunta al equipo (por SSH, en canales propios sin terminal, o en
//! este mismo equipo) con las herramientas que tenga: `docker ps`,
//! `podman ps` y `kubectl get pods`, en JSON. De ahí salen la lista para la
//! ventana y las órdenes para entrar en un contenedor (`exec -it`), seguir
//! su registro (`logs -f`) o arrancarlo, pararlo y reiniciarlo.
//!
//! Todo lo que contesta el servidor (identificadores, nombres, imágenes,
//! espacios de nombres…) es entrada no fiable. Antes de ponerlo en una
//! orden se valida con una lista blanca estricta (identificadores
//! hexadecimales; nombres de Kubernetes con su juego de caracteres) y se
//! entrecomilla; lo que no pasa se enseña saneado y sin acciones. Las
//! salidas se acotan en tamaño y en número de elementos, y cada orden tiene
//! su tiempo máximo. Nunca se buscan contenedores por la red: solo se
//! pregunta al equipo al que ya se accede.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use russh::{ChannelMsg, Disconnect, Sig};
use serde_json::{Map, Value};
use tokio::sync::{mpsc, oneshot};

use crate::i18n::tr;
use crate::ssh::{Endpoint, Prompter, SshHandle, while_open};
use crate::terminal::{TermBackend, TermCmd, TermEvent};
use crate::{mark, trf};

/// Salida que se acepta de `docker ps` / `podman ps`.
pub const MAX_LIST_OUTPUT: usize = 8 * 1024 * 1024;
/// Salida que se acepta de `kubectl get pods -o json` (es mucho más prolija).
pub const MAX_PODS_OUTPUT: usize = 32 * 1024 * 1024;
/// Salida de las órdenes pequeñas (contexto, espacios de nombres, acciones)
/// y de los errores.
const MAX_SMALL_OUTPUT: usize = 256 * 1024;
/// Contenedores que se enseñan de cada herramienta.
pub const MAX_CONTAINERS: usize = 1000;
/// Pods que se enseñan.
pub const MAX_PODS: usize = 2000;
/// Contenedores que se enseñan de cada pod.
const MAX_POD_CONTAINERS: usize = 32;
/// Espacios de nombres que se ofrecen.
pub const MAX_NAMESPACES: usize = 1000;
/// Puertos que se enseñan de cada contenedor.
const MAX_PORTS: usize = 24;
/// Líneas del registro que se piden al abrirlo, antes de seguirlo.
pub const LOG_TAIL: u32 = 200;

/// Tiempo para saber qué herramientas hay.
const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
/// Tiempo para cada lista.
const LIST_TIMEOUT: Duration = Duration::from_secs(30);
/// Tiempo para arrancar, parar o reiniciar (`docker stop` espera 10 s a que
/// el contenedor termine por las buenas).
const ACTION_TIMEOUT: Duration = Duration::from_secs(90);

/// Carpetas que se añaden al final del `PATH` en el equipo: las de las
/// instalaciones habituales que una sesión SSH sin terminal no siempre
/// tiene (macOS, snap, Homebrew).
pub(crate) const EXTRA_PATH: &str = "/usr/local/bin:/usr/local/sbin:/snap/bin:/opt/homebrew/bin";

/// Orden de dentro del contenedor que abre bash si lo hay y si no sh.
const SHELL_PICK: &str = "if command -v bash >/dev/null 2>&1; then exec bash; else exec sh; fi";
/// Lo mismo para Kubernetes, que no pasa la variable TERM al contenedor
/// (Docker y Podman ponen `xterm`).
const KUBE_SHELL_PICK: &str =
    "TERM=xterm; export TERM; if command -v bash >/dev/null 2>&1; then exec bash; else exec sh; fi";

// ----------------------------------------------------------------------
// Herramientas y datos
// ----------------------------------------------------------------------

/// Motor de contenedores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Engine {
    Docker,
    Podman,
}

impl Engine {
    pub const ALL: [Engine; 2] = [Engine::Docker, Engine::Podman];

    /// Nombre del programa.
    pub fn program(self) -> &'static str {
        match self {
            Engine::Docker => "docker",
            Engine::Podman => "podman",
        }
    }

    /// Nombre para enseñar.
    pub fn label(self) -> &'static str {
        match self {
            Engine::Docker => "Docker",
            Engine::Podman => "Podman",
        }
    }
}

/// Lo que se puede hacer con un contenedor de Docker o Podman.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Start,
    Stop,
    Restart,
}

impl Action {
    pub const ALL: [Action; 3] = [Action::Start, Action::Stop, Action::Restart];

    fn verb(self) -> &'static str {
        match self {
            Action::Start => "start",
            Action::Stop => "stop",
            Action::Restart => "restart",
        }
    }

    /// Nombre del botón (sin traducir: se traduce al pintarlo).
    pub fn label(self) -> &'static str {
        match self {
            Action::Start => mark!("Arrancar"),
            Action::Stop => mark!("Parar"),
            Action::Restart => mark!("Reiniciar"),
        }
    }

    /// Signo del botón.
    pub fn icon(self) -> &'static str {
        match self {
            Action::Start => "▶",
            Action::Stop => "⏹",
            Action::Restart => "⟳",
        }
    }

    /// Tiene sentido en un contenedor en este estado.
    pub fn applies(self, state: &RunState) -> bool {
        match self {
            // (Uno en pausa no se arranca: se reanuda, y eso no se ofrece.)
            Action::Start => !matches!(
                state,
                RunState::Running | RunState::Paused | RunState::Restarting | RunState::Removing
            ),
            Action::Stop | Action::Restart => {
                matches!(
                    state,
                    RunState::Running | RunState::Paused | RunState::Restarting
                )
            }
        }
    }
}

/// Estado de un contenedor de Docker o Podman.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Running,
    Paused,
    Restarting,
    Created,
    Exited,
    Dead,
    Removing,
    /// Otro (saneado, tal como lo dio el servidor).
    Other(String),
}

impl RunState {
    /// Del campo `State` (o, en versiones antiguas sin él, de `Status`).
    fn parse(state: &str, status: &str) -> Self {
        let state = state.trim().to_ascii_lowercase();
        let from_status = || {
            let status = status.trim().to_ascii_lowercase();
            if status.contains("(paused)") {
                RunState::Paused
            } else if status.starts_with("up") {
                RunState::Running
            } else if status.starts_with("exited") {
                RunState::Exited
            } else if status.starts_with("created") {
                RunState::Created
            } else if status.starts_with("restarting") {
                RunState::Restarting
            } else {
                RunState::Other(shown(&status, 24))
            }
        };
        match state.as_str() {
            "running" => RunState::Running,
            "paused" => RunState::Paused,
            "restarting" => RunState::Restarting,
            "created" | "configured" | "initialized" => RunState::Created,
            "exited" | "stopped" => RunState::Exited,
            "dead" => RunState::Dead,
            "removing" => RunState::Removing,
            "" => from_status(),
            other => RunState::Other(shown(other, 24)),
        }
    }

    /// Nombre para enseñar, en el idioma en uso.
    pub fn label(&self) -> String {
        match self {
            RunState::Running => tr("en marcha").into(),
            RunState::Paused => tr("en pausa").into(),
            RunState::Restarting => tr("reiniciándose").into(),
            RunState::Created => tr("creado").into(),
            RunState::Exited => tr("parado").into(),
            RunState::Dead => tr("muerto").into(),
            RunState::Removing => tr("eliminándose").into(),
            RunState::Other(text) => text.clone(),
        }
    }

    pub fn is_running(&self) -> bool {
        *self == RunState::Running
    }
}

/// Un contenedor de Docker o Podman, ya saneado.
#[derive(Debug, Clone, PartialEq)]
pub struct Container {
    pub engine: Engine,
    /// Identificador validado (hexadecimal). `None` si el servidor dio uno
    /// que no lo es: el contenedor se enseña, pero sin acciones.
    pub id: Option<String>,
    pub name: String,
    pub image: String,
    pub state: RunState,
    /// Lo que dice el servidor («Up 2 hours», «Exited (2) 5 minutes ago»).
    pub status: String,
    pub ports: String,
    /// Cuándo se creó (segundos desde 1970), si se ha podido leer.
    pub created: Option<i64>,
    /// La antigüedad como la da el servidor, si no hay fecha.
    pub running_for: String,
}

impl Container {
    /// Identificador corto, como lo enseña `docker ps`.
    pub fn short_id(&self) -> &str {
        self.id.as_deref().map(|id| &id[..12]).unwrap_or("")
    }

    /// Admite acciones (su identificador ha pasado la lista blanca).
    pub fn actionable(&self) -> bool {
        self.id.is_some()
    }
}

/// Un contenedor de un pod.
#[derive(Debug, Clone, PartialEq)]
pub struct PodContainer {
    pub name: String,
    /// Su nombre pasa la lista blanca de Kubernetes.
    pub valid: bool,
    /// «running», el motivo de la espera («CrashLoopBackOff») o del final.
    pub state: String,
    pub running: bool,
    pub ready: bool,
    pub restarts: u64,
}

/// Un pod de Kubernetes, ya saneado.
#[derive(Debug, Clone, PartialEq)]
pub struct Pod {
    pub namespace: String,
    pub name: String,
    /// El espacio de nombres y el nombre pasan la lista blanca.
    pub valid: bool,
    /// Como la columna STATUS de `kubectl get pods`.
    pub status: String,
    pub ready: usize,
    pub restarts: u64,
    pub created: Option<i64>,
    pub containers: Vec<PodContainer>,
}

/// Qué pods se piden.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum KubeScope {
    /// Los del espacio de nombres del contexto (sin `-n`).
    #[default]
    Context,
    /// Todos (`--all-namespaces`).
    All,
    /// Los de uno (validado).
    Namespace(String),
}

/// La lista de una herramienta (Docker o Podman).
#[derive(Debug, Clone, PartialEq)]
pub struct EngineList {
    pub engine: Engine,
    /// El programa con el que se llama (en este equipo puede ser una ruta).
    pub program: String,
    pub containers: Vec<Container>,
    /// Lo que salió mal al pedir la lista.
    pub error: Option<String>,
    /// Había más de lo que se enseña.
    pub truncated: bool,
}

/// Lo que se sabe de Kubernetes.
#[derive(Debug, Clone, PartialEq)]
pub struct KubeList {
    pub program: String,
    /// Contexto actual (solo para enseñarlo: nunca se pasa a una orden).
    pub context: Option<String>,
    /// Espacio de nombres del contexto.
    pub context_namespace: String,
    pub namespaces: Vec<String>,
    pub namespaces_error: Option<String>,
    pub scope: KubeScope,
    pub pods: Vec<Pod>,
    pub error: Option<String>,
    pub truncated: bool,
}

/// Lo que corre en un equipo.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Inventory {
    /// Solo las herramientas que están instaladas.
    pub engines: Vec<EngineList>,
    pub kube: Option<KubeList>,
}

impl Inventory {
    /// No hay ninguna herramienta.
    pub fn is_empty(&self) -> bool {
        self.engines.is_empty() && self.kube.is_none()
    }
}

/// Programas encontrados en el equipo, con el nombre o la ruta con la que
/// hay que llamarlos.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tools {
    pub docker: Option<String>,
    pub podman: Option<String>,
    pub kubectl: Option<String>,
}

// ----------------------------------------------------------------------
// Saneado y listas blancas
// ----------------------------------------------------------------------

/// Caracteres invisibles o que cambian el sentido de la escritura: con ellos
/// un nombre puede hacerse pasar por otro.
fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Un texto del servidor, listo para enseñarlo: una sola línea, sin
/// caracteres de control ni invisibles y como mucho `max` caracteres.
pub fn shown(text: &str, max: usize) -> String {
    let mut out = String::new();
    for (count, c) in text.chars().enumerate() {
        if count == max {
            out.push('…');
            break;
        }
        out.push(match c {
            '\n' | '\r' | '\t' => ' ',
            c if c.is_control() || is_invisible(c) => '·',
            c => c,
        });
    }
    out.trim().to_string()
}

/// Identificador de contenedor de Docker o Podman: hexadecimal en
/// minúsculas, de 12 (corto) a 64 caracteres.
pub fn is_container_id(id: &str) -> bool {
    (12..=64).contains(&id.len()) && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Etiqueta DNS (RFC 1123), como los espacios de nombres y los nombres de
/// los contenedores de Kubernetes: minúsculas, cifras y guiones, sin guion
/// al principio ni al final, hasta 63 caracteres.
pub fn is_dns_label(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 63
        && bytes
            .iter()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
        && bytes[0] != b'-'
        && bytes[bytes.len() - 1] != b'-'
}

/// Subdominio DNS (RFC 1123), como los nombres de los pods: etiquetas
/// separadas por puntos, hasta 253 caracteres.
pub fn is_dns_subdomain(name: &str) -> bool {
    !name.is_empty() && name.len() <= 253 && name.split('.').all(is_dns_label)
}

/// Un argumento entre comillas dobles para `sh`. Solo pasan caracteres que
/// dentro de ellas no significan nada (ni `$`, ni comillas, ni barras
/// invertidas, ni acentos graves) y que tampoco significan nada dentro de
/// las comillas simples con las que la shell de entrada del usuario recibe
/// la orden (`!` en csh). Lo demás no se compone: se rechaza.
fn sh_quote(arg: &str) -> Option<String> {
    let unsafe_char = |c: char| {
        c.is_control() || is_invisible(c) || matches!(c, '"' | '\'' | '$' | '`' | '\\' | '!')
    };
    (!arg.is_empty() && !arg.chars().any(unsafe_char)).then(|| format!("\"{arg}\""))
}

/// La orden que se manda al equipo por SSH para ejecutar `argv` (con
/// `sudo -n` delante si se pide). La interpreta la shell de entrada del
/// usuario, que puede ser cualquiera: solo tiene que lanzar `sh` con un
/// guion entre comillas simples, sin comillas simples dentro. `None` si
/// algún argumento no es seguro.
pub fn remote_line(argv: &[String], sudo: bool) -> Option<String> {
    if argv.is_empty() {
        return None;
    }
    let mut words = vec![];
    if sudo {
        words.push(sh_quote("sudo")?);
        words.push(sh_quote("-n")?);
    }
    for arg in argv {
        words.push(sh_quote(arg)?);
    }
    Some(format!(
        "exec sh -c 'PATH=\"$PATH:{EXTRA_PATH}\"; export PATH; exec {}'",
        words.join(" ")
    ))
}

/// La orden para un terminal de este equipo (la lee
/// [`crate::shells::split_command`]): cada argumento entre comillas dobles.
pub fn local_line(argv: &[String]) -> Option<String> {
    if argv.is_empty() {
        return None;
    }
    argv.iter()
        .map(|arg| {
            (!arg.contains('"') && !arg.chars().any(char::is_control)).then(|| format!("\"{arg}\""))
        })
        .collect::<Option<Vec<_>>>()
        .map(|words| words.join(" "))
}

// ----------------------------------------------------------------------
// Órdenes
// ----------------------------------------------------------------------

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| part.to_string()).collect()
}

/// `docker ps` / `podman ps` en JSON (`--all` con los parados).
pub fn ps_argv(program: &str, engine: Engine, all: bool) -> Vec<String> {
    let mut argv = match engine {
        // Una línea JSON por contenedor (vale desde Docker 1.13).
        Engine::Docker => strings(&[program, "ps", "--no-trunc", "--format", "{{json .}}"]),
        // Una lista JSON.
        Engine::Podman => strings(&[program, "ps", "--format", "json"]),
    };
    if all {
        argv.push("--all".into());
    }
    argv
}

/// Arrancar, parar o reiniciar un contenedor. `None` si el identificador
/// no es válido.
pub fn action_argv(program: &str, action: Action, id: &str) -> Option<Vec<String>> {
    is_container_id(id).then(|| strings(&[program, action.verb(), id]))
}

/// Shell dentro de un contenedor: bash si lo tiene, si no sh.
pub fn shell_argv(program: &str, id: &str) -> Option<Vec<String>> {
    is_container_id(id).then(|| strings(&[program, "exec", "-it", id, "sh", "-c", SHELL_PICK]))
}

/// Las últimas líneas del registro de un contenedor, y seguirlo.
pub fn logs_argv(program: &str, id: &str) -> Option<Vec<String>> {
    let tail = LOG_TAIL.to_string();
    is_container_id(id).then(|| strings(&[program, "logs", "-f", "--tail", &tail, id]))
}

fn kube_names_valid(namespace: &str, pod: &str, container: &str) -> bool {
    is_dns_label(namespace) && is_dns_subdomain(pod) && is_dns_label(container)
}

/// Shell dentro de un contenedor de un pod.
pub fn kube_shell_argv(
    program: &str,
    namespace: &str,
    pod: &str,
    container: &str,
) -> Option<Vec<String>> {
    kube_names_valid(namespace, pod, container).then(|| {
        strings(&[
            program,
            "exec",
            "-it",
            "-n",
            namespace,
            pod,
            "-c",
            container,
            "--",
            "sh",
            "-c",
            KUBE_SHELL_PICK,
        ])
    })
}

/// Registro de un contenedor de un pod, y seguirlo.
pub fn kube_logs_argv(
    program: &str,
    namespace: &str,
    pod: &str,
    container: &str,
) -> Option<Vec<String>> {
    let tail = format!("--tail={LOG_TAIL}");
    kube_names_valid(namespace, pod, container).then(|| {
        strings(&[
            program, "logs", "-f", &tail, "-n", namespace, pod, "-c", container,
        ])
    })
}

/// Los pods que se piden. `None` si el espacio de nombres no es válido.
pub fn pods_argv(program: &str, scope: &KubeScope) -> Option<Vec<String>> {
    let mut argv = strings(&[
        program,
        "get",
        "pods",
        "-o",
        "json",
        "--request-timeout=20s",
    ]);
    match scope {
        KubeScope::Context => {}
        KubeScope::All => argv.push("--all-namespaces".into()),
        KubeScope::Namespace(namespace) if is_dns_label(namespace) => {
            argv.push("-n".into());
            argv.push(namespace.clone());
        }
        KubeScope::Namespace(_) => return None,
    }
    Some(argv)
}

fn context_argv(program: &str) -> Vec<String> {
    strings(&[program, "config", "current-context"])
}

fn context_namespace_argv(program: &str) -> Vec<String> {
    strings(&[
        program,
        "config",
        "view",
        "--minify",
        "-o",
        "jsonpath={..namespace}",
    ])
}

fn namespaces_argv(program: &str) -> Vec<String> {
    strings(&[
        program,
        "get",
        "namespaces",
        "-o",
        "jsonpath={.items[*].metadata.name}",
        "--request-timeout=20s",
    ])
}

/// Guion que dice qué herramientas hay en el equipo: una por línea, y
/// `docker=podman` si `docker` es en realidad Podman (el paquete
/// `podman-docker`), para no enseñar dos veces lo mismo.
fn probe_line() -> String {
    format!(
        "exec sh -c 'PATH=\"$PATH:{EXTRA_PATH}\"; export PATH; \
         for t in docker podman kubectl; do \
         if command -v \"$t\" >/dev/null 2>&1; then echo \"$t\"; fi; done; \
         if docker --version 2>/dev/null | grep -i podman >/dev/null 2>&1; \
         then echo docker=podman; fi'"
    )
}

/// Lo que contesta el guion de [`probe_line`].
fn parse_probe(text: &str) -> Tools {
    let found: BTreeSet<&str> = text.lines().map(str::trim).collect();
    let has = |name: &str| found.contains(name).then(|| name.to_string());
    Tools {
        docker: has("docker").filter(|_| !found.contains("docker=podman")),
        podman: has("podman"),
        kubectl: has("kubectl"),
    }
}

// ----------------------------------------------------------------------
// Lectura de las listas
// ----------------------------------------------------------------------

fn field<'a>(object: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter()
        .find_map(|key| object.get(*key))
        .filter(|value| !value.is_null())
}

/// Un valor como texto (las listas, separadas por comas), sin sanear.
fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Array(items)) => items
            .iter()
            .take(16)
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    }
}

fn number_of(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// Una fecha de las que dan las herramientas, en segundos desde 1970:
/// un número (Podman), RFC 3339 (Kubernetes, Podman con plantilla) o la
/// de Docker («2026-11-29 14:30:33 +0000 UTC»).
fn timestamp(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if value.is_number() {
        // (Podman da -62135596800 para «nunca».)
        return number_of(Some(value)).filter(|secs| *secs > 0);
    }
    let text = value.as_str()?.trim();
    if let Ok(date) = chrono::DateTime::parse_from_rfc3339(text) {
        return Some(date.timestamp()).filter(|secs| *secs > 0);
    }
    let parts: Vec<&str> = text.split_whitespace().take(3).collect();
    if parts.len() == 3 {
        let joined = parts.join(" ");
        for format in ["%Y-%m-%d %H:%M:%S %z", "%Y-%m-%d %H:%M:%S%.f %z"] {
            if let Ok(date) = chrono::DateTime::parse_from_str(&joined, format) {
                return Some(date.timestamp()).filter(|secs| *secs > 0);
            }
        }
    }
    None
}

/// Los puertos de Podman (lista de objetos), escritos como los de Docker.
fn podman_ports(items: &[Value]) -> String {
    let mut out = vec![];
    for item in items.iter().take(MAX_PORTS) {
        let Some(port) = item.as_object() else {
            continue;
        };
        let host_ip = text_of(field(port, &["host_ip", "hostIP", "hostIp"]));
        let host_port = number_of(field(port, &["host_port", "hostPort"])).unwrap_or(0);
        let container_port =
            number_of(field(port, &["container_port", "containerPort"])).unwrap_or(0);
        let range = number_of(field(port, &["range"]))
            .unwrap_or(1)
            .clamp(1, 65536);
        let protocol = text_of(field(port, &["protocol"]));
        let protocol = if protocol.is_empty() {
            "tcp".to_string()
        } else {
            protocol
        };
        let span = |start: i64| {
            if range > 1 {
                format!("{start}-{}", start + range - 1)
            } else {
                start.to_string()
            }
        };
        let published = if host_port > 0 {
            let ip = if host_ip.is_empty() {
                "0.0.0.0"
            } else {
                &host_ip
            };
            format!("{ip}:{}->", span(host_port))
        } else {
            String::new()
        };
        out.push(format!("{published}{}/{protocol}", span(container_port)));
    }
    if items.len() > MAX_PORTS {
        out.push("…".into());
    }
    out.join(", ")
}

/// Un contenedor de la salida de `docker ps` o `podman ps`. Admite las dos
/// formas (y la de Podman llamado como `docker`): `ID` o `Id`, `Names`
/// como texto o como lista, `Ports` como texto o como lista de objetos,
/// `Created` como número o como fecha. `None` si no parece un contenedor o
/// es el de infraestructura de un pod de Podman.
fn container_from(engine: Engine, value: &Value) -> Option<Container> {
    let object = value.as_object()?;
    if field(object, &["IsInfra"]).and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let raw_id = text_of(field(object, &["ID", "Id", "id"]));
    let names = match field(object, &["Names", "Name", "names"]) {
        Some(Value::Array(items)) => items
            .first()
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        other => text_of(other)
            .split(',')
            .next()
            .unwrap_or_default()
            .to_string(),
    };
    if raw_id.is_empty() && names.is_empty() {
        return None;
    }
    let status = text_of(field(object, &["Status", "status"]));
    let state = text_of(field(object, &["State", "state"]));
    let ports = match field(object, &["Ports", "ports"]) {
        Some(Value::Array(items)) => podman_ports(items),
        other => text_of(other),
    };
    let created =
        timestamp(field(object, &["Created"])).or_else(|| timestamp(field(object, &["CreatedAt"])));
    let name = names.trim().trim_start_matches('/');
    Some(Container {
        engine,
        id: Some(raw_id.trim().to_string()).filter(|id| is_container_id(id)),
        name: shown(if name.is_empty() { &raw_id } else { name }, 128),
        image: shown(&text_of(field(object, &["Image", "image"])), 160),
        state: RunState::parse(&state, &status),
        status: shown(&status, 80),
        ports: shown(&ports, 400),
        created,
        running_for: shown(&text_of(field(object, &["RunningFor"])), 40),
    })
}

/// Lee la salida de `docker ps --format '{{json .}}'` (una línea JSON por
/// contenedor) o de `podman ps --format json` (una lista). Lo que no se
/// entiende se salta. Devuelve los contenedores y si había más de
/// [`MAX_CONTAINERS`].
pub fn parse_containers(engine: Engine, text: &str) -> (Vec<Container>, bool) {
    let mut out = vec![];
    let mut more = false;
    let mut add = |value: &Value| {
        if let Some(container) = container_from(engine, value) {
            if out.len() < MAX_CONTAINERS {
                out.push(container);
            } else {
                more = true;
            }
        }
    };
    let trimmed = text.trim_start();
    if trimmed.starts_with('[') {
        if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(trimmed) {
            items.iter().for_each(&mut add);
        }
    } else {
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('{')
                && let Ok(value) = serde_json::from_str::<Value>(line)
            {
                add(&value);
            }
        }
    }
    (out, more)
}

/// El estado de un contenedor de un pod: («running», motivo, en marcha).
fn container_state(status: Option<&Map<String, Value>>) -> (String, bool) {
    let Some(state) = status
        .and_then(|s| s.get("state"))
        .and_then(Value::as_object)
    else {
        return ("Waiting".into(), false);
    };
    if state.contains_key("running") {
        return ("Running".into(), true);
    }
    for (key, fallback) in [("waiting", "Waiting"), ("terminated", "Terminated")] {
        if let Some(inner) = state.get(key).and_then(Value::as_object) {
            let reason = text_of(field(inner, &["reason"]));
            if !reason.is_empty() {
                return (shown(&reason, 40), false);
            }
            if let Some(code) = number_of(field(inner, &["exitCode"])) {
                return (format!("ExitCode:{code}"), false);
            }
            return (fallback.into(), false);
        }
    }
    ("Unknown".into(), false)
}

fn pod_from(item: &Value) -> Option<Pod> {
    let item = item.as_object()?;
    let metadata = item.get("metadata")?.as_object()?;
    let name = text_of(field(metadata, &["name"]));
    let namespace = text_of(field(metadata, &["namespace"]));
    if name.is_empty() {
        return None;
    }
    let spec = item.get("spec").and_then(Value::as_object);
    let status = item.get("status").and_then(Value::as_object);
    let statuses: Vec<&Map<String, Value>> = status
        .and_then(|s| s.get("containerStatuses"))
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default();
    let mut containers = vec![];
    let specs = spec
        .and_then(|s| s.get("containers"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for container in specs.iter().take(MAX_POD_CONTAINERS) {
        let Some(container) = container.as_object() else {
            continue;
        };
        let cname = text_of(field(container, &["name"]));
        let found = statuses
            .iter()
            .find(|s| text_of(field(s, &["name"])) == cname)
            .copied();
        let (state, running) = container_state(found);
        containers.push(PodContainer {
            valid: is_dns_label(&cname),
            name: shown(&cname, 63),
            state,
            running,
            ready: found
                .and_then(|s| s.get("ready"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            restarts: found
                .and_then(|s| number_of(s.get("restartCount")))
                .unwrap_or(0)
                .max(0) as u64,
        });
    }
    // La columna STATUS de kubectl: la fase, o lo que retiene a un
    // contenedor (CrashLoopBackOff, ImagePullBackOff, Completed…).
    let phase = text_of(status.and_then(|s| field(s, &["phase"])));
    let mut shown_status = text_of(status.and_then(|s| field(s, &["reason"])));
    if shown_status.is_empty() {
        shown_status = if phase.is_empty() {
            "Unknown".into()
        } else {
            phase.clone()
        };
    }
    if !(phase == "Running" && containers.iter().all(|c| c.running)) {
        for container in &containers {
            if !container.running && container.state != "Waiting" {
                shown_status = container.state.clone();
            }
        }
    }
    if field(metadata, &["deletionTimestamp"]).is_some() {
        shown_status = "Terminating".into();
    }
    Some(Pod {
        valid: is_dns_label(&namespace) && is_dns_subdomain(&name),
        namespace: shown(&namespace, 63),
        name: shown(&name, 253),
        status: shown(&shown_status, 40),
        ready: containers.iter().filter(|c| c.ready).count(),
        restarts: containers.iter().map(|c| c.restarts).sum(),
        created: timestamp(field(metadata, &["creationTimestamp"])),
        containers,
    })
}

/// Lee la salida de `kubectl get pods -o json`. Devuelve los pods y si había
/// más de [`MAX_PODS`].
pub fn parse_pods(text: &str) -> Result<(Vec<Pod>, bool)> {
    let value: Value = serde_json::from_str(text)
        .map_err(|_| anyhow!("{}", tr("kubectl contestó algo que no se entiende")))?;
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("{}", tr("kubectl contestó algo que no se entiende")))?;
    let pods: Vec<Pod> = items.iter().take(MAX_PODS).filter_map(pod_from).collect();
    Ok((pods, items.len() > MAX_PODS))
}

/// Los espacios de nombres que da `kubectl get namespaces -o jsonpath=…`
/// (separados por espacios), solo los válidos.
pub fn parse_namespaces(text: &str) -> Vec<String> {
    let mut names: Vec<String> = text
        .split_whitespace()
        .filter(|name| is_dns_label(name))
        .take(MAX_NAMESPACES)
        .map(str::to_string)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Antigüedad corta: «45 s», «12 min», «5 h», «3 d».
pub fn age(created: i64, now: i64) -> String {
    let secs = (now - created).max(0);
    match secs {
        0..60 => format!("{secs} s"),
        60..3600 => format!("{} min", secs / 60),
        3600..172_800 => format!("{} h", secs / 3600),
        _ => format!("{} d", secs / 86_400),
    }
}

// ----------------------------------------------------------------------
// Ejecutar órdenes
// ----------------------------------------------------------------------

/// Lo que devuelve una orden.
#[derive(Debug, Default)]
pub struct Output {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Código de salida (`None` si no lo dio).
    pub code: Option<u32>,
    /// La salida pasaba del tope y se cortó.
    pub truncated: bool,
}

impl Output {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }

    fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
}

fn keep(buffer: &mut Vec<u8>, data: &[u8], limit: usize) -> bool {
    let room = limit.saturating_sub(buffer.len());
    buffer.extend_from_slice(&data[..data.len().min(room)]);
    data.len() > room
}

/// Dónde se ejecutan las órdenes.
#[derive(Clone)]
pub enum Runner {
    /// En un equipo, por una conexión SSH ya abierta (un canal por orden).
    Remote(SshHandle),
    /// En este equipo.
    Local,
}

impl Runner {
    /// Ejecuta una orden y recoge lo que escribe. Como mucho `limit` bytes de
    /// salida y `timeout` de tiempo.
    pub async fn run(
        &self,
        argv: &[String],
        sudo: bool,
        limit: usize,
        timeout: Duration,
    ) -> Result<Output> {
        match self {
            Runner::Remote(handle) => {
                let line = remote_line(argv, sudo)
                    .ok_or_else(|| anyhow!("{}", tr("La orden lleva caracteres no admitidos")))?;
                run_remote(handle, &line, limit, timeout).await
            }
            Runner::Local => {
                let mut argv = argv.to_vec();
                if sudo {
                    argv.splice(0..0, strings(&["sudo", "-n"]));
                }
                tokio::task::spawn_blocking(move || run_local(&argv, limit, timeout))
                    .await
                    .map_err(|e| anyhow!("{e}"))?
            }
        }
    }

    /// Qué herramientas hay.
    pub async fn tools(&self) -> Result<Tools> {
        match self {
            Runner::Remote(handle) => {
                let out =
                    run_remote(handle, &probe_line(), MAX_SMALL_OUTPUT, PROBE_TIMEOUT).await?;
                Ok(parse_probe(&out.stdout_text()))
            }
            Runner::Local => tokio::task::spawn_blocking(local_tools)
                .await
                .map_err(|e| anyhow!("{e}")),
        }
    }
}

/// Ejecuta una orden en un canal propio de la conexión, sin terminal.
async fn run_remote(
    handle: &SshHandle,
    line: &str,
    limit: usize,
    timeout: Duration,
) -> Result<Output> {
    let deadline = tokio::time::Instant::now() + timeout;
    let expired = || {
        anyhow!(
            "{}",
            trf!("no contestó en {secs} s", secs = timeout.as_secs())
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
        anyhow::Ok(channel)
    };
    let mut channel = tokio::time::timeout_at(deadline, open)
        .await
        .map_err(|_| expired())??;
    let mut out = Output::default();
    let mut accepted = false;
    loop {
        let message = tokio::select! {
            message = channel.wait() => message,
            _ = tokio::time::sleep_until(deadline) => {
                // Se pide parar la orden y se cierra el canal: no se queda
                // nada esperando en el servidor.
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
            Some(ChannelMsg::Success) => accepted = true,
            Some(ChannelMsg::Failure) if !accepted => {
                bail!("{}", tr("el servidor no aceptó ejecutar la orden"))
            }
            Some(ChannelMsg::Data { data }) => {
                if keep(&mut out.stdout, &data, limit) {
                    out.truncated = true;
                    let _ = channel.close().await;
                    break;
                }
            }
            Some(ChannelMsg::ExtendedData { data, .. }) => {
                keep(&mut out.stderr, &data, MAX_SMALL_OUTPUT);
            }
            Some(ChannelMsg::ExitStatus { exit_status }) => out.code = Some(exit_status),
            Some(ChannelMsg::ExitSignal { .. }) => out.code = Some(128),
            Some(ChannelMsg::Close) | None => break,
            Some(_) => {}
        }
    }
    Ok(out)
}

/// Lee de un flujo hasta el final, guardando como mucho `limit` bytes (lo
/// demás se lee y se tira, para que el programa no se quede bloqueado).
fn read_capped(mut from: impl std::io::Read, limit: usize) -> (Vec<u8>, bool) {
    let mut kept = vec![];
    let mut cut = false;
    let mut buffer = [0u8; 16 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => cut |= keep(&mut kept, &buffer[..n], limit),
        }
    }
    (kept, cut)
}

/// Ejecuta una orden en este equipo, sin shell de por medio.
fn run_local(argv: &[String], limit: usize, timeout: Duration) -> Result<Output> {
    use std::process::{Command, Stdio};
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| anyhow!("{}", tr("La orden lleva caracteres no admitidos")))?;
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: sin una consola que aparezca y desaparezca.
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .spawn()
        .with_context(|| trf!("No se pudo ejecutar {program}", program))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let readers = (
        std::thread::spawn(move || stdout.map(|s| read_capped(s, limit)).unwrap_or_default()),
        std::thread::spawn(move || {
            stderr
                .map(|s| read_capped(s, MAX_SMALL_OUTPUT))
                .unwrap_or_default()
        }),
    );
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let (stdout, truncated) = readers.0.join().unwrap_or_default();
    let (stderr, _) = readers.1.join().unwrap_or_default();
    let Some(status) = status else {
        bail!(
            "{}",
            trf!("no contestó en {secs} s", secs = timeout.as_secs())
        );
    };
    Ok(Output {
        stdout,
        stderr,
        code: Some(status.code().map(|c| c as u32).unwrap_or(128)),
        truncated,
    })
}

/// Carpetas donde se buscan las herramientas en este equipo, además de las
/// del `PATH` (una aplicación abierta desde el Finder de macOS, por
/// ejemplo, no tiene en el `PATH` las de Homebrew ni las de Docker Desktop).
fn local_search_path() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    let home = crate::paths::home_dir();
    if cfg!(windows) {
        for base in ["ProgramFiles", "ProgramW6432"] {
            if let Some(base) = std::env::var_os(base) {
                let base = PathBuf::from(base);
                dirs.push(
                    base.join("Docker")
                        .join("Docker")
                        .join("resources")
                        .join("bin"),
                );
                dirs.push(base.join("RedHat").join("Podman"));
            }
        }
    } else {
        for dir in [
            "/usr/local/bin",
            "/opt/homebrew/bin",
            "/snap/bin",
            "/opt/podman/bin",
            "/usr/bin",
            "/bin",
        ] {
            dirs.push(PathBuf::from(dir));
        }
        for dir in [".docker/bin", ".rd/bin", ".local/bin", "bin"] {
            dirs.push(home.join(dir));
        }
    }
    dirs
}

/// Busca un programa en este equipo y devuelve con qué llamarlo: su nombre
/// si está en el `PATH`, su ruta si está en otra de las carpetas.
fn find_local(name: &str) -> Option<String> {
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    let in_path: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    let dir = local_search_path()
        .into_iter()
        .find(|dir| dir.join(&file).is_file())?;
    Some(if in_path.contains(&dir) {
        name.to_string()
    } else {
        dir.join(&file).display().to_string()
    })
}

/// Las herramientas de este equipo.
fn local_tools() -> Tools {
    let mut tools = Tools {
        docker: find_local("docker"),
        podman: find_local("podman"),
        kubectl: find_local("kubectl"),
    };
    // `docker` puede ser Podman disfrazado (el paquete podman-docker).
    if let Some(docker) = &tools.docker
        && let Ok(out) = run_local(
            &[docker.clone(), "--version".into()],
            MAX_SMALL_OUTPUT,
            Duration::from_secs(10),
        )
        && out.stdout_text().to_ascii_lowercase().contains("podman")
    {
        tools.docker = None;
    }
    tools
}

/// Explica por qué ha fallado una orden, con lo que escribió en la salida
/// de errores y una pista si se reconoce el caso.
pub fn explain(out: &Output, sudo: bool) -> String {
    let errors = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<&str> = errors
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let lower = errors.to_lowercase();
    if sudo && let Some(line) = lines.iter().find(|line| line.starts_with("sudo:")) {
        let detail = shown(line, 200);
        if ["password", "contraseña", "terminal is required", "askpass"]
            .iter()
            .any(|word| lower.contains(word))
        {
            return trf!(
                "sudo pide contraseña en este equipo y GodRemote no la teclea: permite «sudo -n» \
                 sin contraseña para docker/podman (NOPASSWD) o añade el usuario a su grupo \
                 ({detalle})",
                detalle = detail
            );
        }
        return trf!("sudo no lo permite: {detalle}", detalle = detail);
    }
    if sudo && out.code == Some(127) && lower.contains("sudo") {
        return tr("sudo no está instalado en este equipo").into();
    }
    let detail = lines
        .iter()
        .find(|line| !line.to_ascii_lowercase().starts_with("emulate docker cli"))
        .map(|line| shown(line, 300));
    if let Some(detail) = &detail {
        if lower.contains("permission denied") && lower.contains("docker") && !sudo {
            return trf!(
                "Sin permiso para hablar con Docker (¿el usuario no está en el grupo docker?): \
                 prueba con «Usar sudo para docker/podman» ({detalle})",
                detalle = detail
            );
        }
        if lower.contains("cannot connect to the docker daemon")
            || lower.contains("failed to connect to the docker api")
        {
            return trf!(
                "El servicio de Docker no contesta (¿está en marcha?): {detalle}",
                detalle = detail
            );
        }
        return detail.clone();
    }
    match out.code {
        Some(code) => trf!("terminó con código {code}", code),
        None => tr("terminó sin dar su código").into(),
    }
}

// ----------------------------------------------------------------------
// Consultas
// ----------------------------------------------------------------------

/// Qué se pregunta al equipo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Query {
    /// También los contenedores parados.
    pub all: bool,
    pub scope: KubeScope,
    /// `sudo -n` delante de docker y podman.
    pub sudo: bool,
}

async fn list_engine(
    runner: &Runner,
    engine: Engine,
    program: String,
    query: &Query,
) -> EngineList {
    let argv = ps_argv(&program, engine, query.all);
    let mut list = EngineList {
        engine,
        program,
        containers: vec![],
        error: None,
        truncated: false,
    };
    match runner
        .run(&argv, query.sudo, MAX_LIST_OUTPUT, LIST_TIMEOUT)
        .await
    {
        Ok(out) if out.success() || (out.truncated && !out.stdout.is_empty()) => {
            let (containers, more) = parse_containers(engine, &out.stdout_text());
            list.containers = containers;
            list.truncated = more || out.truncated;
        }
        Ok(out) => list.error = Some(explain(&out, query.sudo)),
        Err(e) => list.error = Some(format!("{e:#}")),
    }
    list
}

async fn list_kube(runner: &Runner, program: String, scope: &KubeScope) -> KubeList {
    let small = |argv: Vec<String>| async move {
        runner
            .run(&argv, false, MAX_SMALL_OUTPUT, LIST_TIMEOUT)
            .await
    };
    let pods = async {
        match pods_argv(&program, scope) {
            Some(argv) => {
                runner
                    .run(&argv, false, MAX_PODS_OUTPUT, LIST_TIMEOUT)
                    .await
            }
            None => Err(anyhow!("{}", tr("Espacio de nombres no válido"))),
        }
    };
    let (context, context_namespace, namespaces, pods) = tokio::join!(
        small(context_argv(&program)),
        small(context_namespace_argv(&program)),
        small(namespaces_argv(&program)),
        pods
    );
    let mut list = KubeList {
        context: context
            .ok()
            .filter(Output::success)
            .map(|out| shown(out.stdout_text().trim(), 200))
            .filter(|name| !name.is_empty()),
        context_namespace: context_namespace
            .ok()
            .filter(Output::success)
            .map(|out| out.stdout_text().trim().to_string())
            .filter(|name| is_dns_label(name))
            .unwrap_or_else(|| "default".into()),
        namespaces: vec![],
        namespaces_error: None,
        scope: scope.clone(),
        pods: vec![],
        error: None,
        truncated: false,
        program,
    };
    match namespaces {
        Ok(out) if out.success() => list.namespaces = parse_namespaces(&out.stdout_text()),
        Ok(out) => list.namespaces_error = Some(explain(&out, false)),
        Err(e) => list.namespaces_error = Some(format!("{e:#}")),
    }
    match pods {
        Ok(out) if out.truncated => {
            list.error = Some(
                tr("La lista de pods es demasiado grande: elige un espacio de nombres").into(),
            );
        }
        Ok(out) if out.success() => match parse_pods(&out.stdout_text()) {
            Ok((pods, more)) => {
                list.pods = pods;
                list.truncated = more;
            }
            Err(e) => list.error = Some(format!("{e:#}")),
        },
        Ok(out) => list.error = Some(explain(&out, false)),
        Err(e) => list.error = Some(format!("{e:#}")),
    }
    list
}

/// Pregunta al equipo qué contenedores y pods tiene.
pub async fn inventory(runner: &Runner, query: &Query) -> Result<Inventory> {
    let tools = runner.tools().await?;
    let docker = async {
        match tools.docker.clone() {
            Some(program) => Some(list_engine(runner, Engine::Docker, program, query).await),
            None => None,
        }
    };
    let podman = async {
        match tools.podman.clone() {
            Some(program) => Some(list_engine(runner, Engine::Podman, program, query).await),
            None => None,
        }
    };
    let kube = async {
        match tools.kubectl.clone() {
            Some(program) => Some(list_kube(runner, program, &query.scope).await),
            None => None,
        }
    };
    let (docker, podman, kube) = tokio::join!(docker, podman, kube);
    Ok(Inventory {
        engines: [docker, podman].into_iter().flatten().collect(),
        kube,
    })
}

/// Arranca, para o reinicia un contenedor.
pub async fn act(
    runner: &Runner,
    program: &str,
    action: Action,
    id: &str,
    sudo: bool,
) -> Result<(), String> {
    let argv = action_argv(program, action, id)
        .ok_or_else(|| tr("Identificador de contenedor no válido").to_string())?;
    match runner
        .run(&argv, sudo, MAX_SMALL_OUTPUT, ACTION_TIMEOUT)
        .await
    {
        Ok(out) if out.success() => Ok(()),
        Ok(out) => Err(explain(&out, sudo)),
        Err(e) => Err(format!("{e:#}")),
    }
}

// ----------------------------------------------------------------------
// Trabajo en segundo plano para la ventana
// ----------------------------------------------------------------------

/// De dónde salen las órdenes de una ventana.
pub enum Source {
    /// Este equipo.
    Local,
    /// Un equipo por SSH: la conexión de un terminal, si la hay, y cómo
    /// abrir una propia si no (o si se cae).
    Remote {
        shared: Option<SshHandle>,
        endpoint: Box<Endpoint>,
    },
}

/// Lo que se le pide al trabajo de fondo.
pub enum Job {
    Refresh(Query),
    Act {
        program: String,
        action: Action,
        id: String,
        /// Nombre del contenedor, para el mensaje.
        name: String,
        sudo: bool,
    },
}

/// Lo que cuenta el trabajo de fondo.
pub enum Event {
    /// Progreso de la conexión.
    Status(String),
    /// Conexión abierta (la pueden aprovechar las pestañas que se abran).
    Connected(SshHandle),
    Listed(Result<Box<Inventory>, String>),
    Acted {
        name: String,
        action: Action,
        result: Result<(), String>,
    },
    /// Secretos validados que el usuario pidió guardar en el baúl.
    SaveSecrets(Vec<(String, String)>),
}

/// El trabajo de fondo de una ventana de contenedores: atiende sus
/// peticiones de una en una. Al soltarlo se detiene.
pub struct Explorer {
    jobs: mpsc::UnboundedSender<Job>,
    events: std::sync::mpsc::Receiver<Event>,
    _stop: oneshot::Sender<()>,
}

impl Explorer {
    pub fn start(rt: &tokio::runtime::Handle, source: Source, prompter: Prompter) -> Self {
        let (jobs, mut job_rx) = mpsc::unbounded_channel::<Job>();
        let (event_tx, events) = std::sync::mpsc::channel();
        let (stop, stop_rx) = oneshot::channel::<()>();
        let waker = prompter.waker();
        let emit: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(move |event| {
            let _ = event_tx.send(event);
            waker();
        });
        rt.spawn(async move {
            let work = async {
                let mut runner = match &source {
                    Source::Local => Some(Runner::Local),
                    Source::Remote {
                        shared: Some(handle),
                        ..
                    } => Some(Runner::Remote(handle.clone())),
                    Source::Remote { shared: None, .. } => None,
                };
                while let Some(job) = job_rx.recv().await {
                    let ready = match ready_runner(&mut runner, &source, &prompter, &emit).await {
                        Ok(ready) => ready,
                        Err(error) => {
                            emit(match job {
                                Job::Refresh(_) => Event::Listed(Err(error)),
                                Job::Act { name, action, .. } => Event::Acted {
                                    name,
                                    action,
                                    result: Err(error),
                                },
                            });
                            continue;
                        }
                    };
                    match job {
                        Job::Refresh(query) => {
                            let result = inventory(&ready, &query).await;
                            emit(Event::Listed(
                                result.map(Box::new).map_err(|e| format!("{e:#}")),
                            ));
                        }
                        Job::Act {
                            program,
                            action,
                            id,
                            name,
                            sudo,
                        } => {
                            let result = act(&ready, &program, action, &id, sudo).await;
                            emit(Event::Acted {
                                name,
                                action,
                                result,
                            });
                        }
                    }
                }
            };
            tokio::select! {
                _ = work => {}
                _ = stop_rx => {}
            }
        });
        Self {
            jobs,
            events,
            _stop: stop,
        }
    }

    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Lo ocurrido desde la última llamada.
    pub fn poll(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
}

/// La conexión con la que trabajar: la que hay si sigue viva, y si no una
/// nueva.
async fn ready_runner(
    runner: &mut Option<Runner>,
    source: &Source,
    prompter: &Prompter,
    emit: &Arc<dyn Fn(Event) + Send + Sync>,
) -> Result<Runner, String> {
    if let Some(current) = runner {
        match current {
            Runner::Remote(handle) if handle.is_closed() => {}
            _ => return Ok(current.clone()),
        }
    }
    let Source::Remote { endpoint, .. } = source else {
        return Ok(Runner::Local);
    };
    let status = {
        let emit = emit.clone();
        move |text: String| emit(Event::Status(text))
    };
    let connected = crate::ssh::connect_endpoint(endpoint, prompter, &status)
        .await
        .map_err(|e| format!("{e:#}"))?;
    if !connected.to_save.is_empty() {
        emit(Event::SaveSecrets(connected.to_save));
    }
    emit(Event::Connected(connected.handle.clone()));
    let ready = Runner::Remote(connected.handle);
    *runner = Some(ready.clone());
    Ok(ready)
}

// ----------------------------------------------------------------------
// Terminal dentro de un contenedor
// ----------------------------------------------------------------------

/// Abre en segundo plano un terminal que ejecuta `line` en el equipo (con
/// pseudo-terminal, como `ssh -t equipo 'orden'`): por la conexión `shared`
/// si sigue viva, o por una nueva hacia `endpoint`. Sin túneles, reenvíos
/// ni barra de información: eso es de la shell del propio equipo.
pub fn spawn_remote_terminal(
    rt: &tokio::runtime::Handle,
    shared: Option<SshHandle>,
    endpoint: Endpoint,
    line: String,
    prompter: Prompter,
    cols: u16,
    rows: u16,
) -> TermBackend {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, ev_rx) = std::sync::mpsc::channel();
    let waker = prompter.waker();
    rt.spawn(async move {
        let emit: Arc<dyn Fn(TermEvent) + Send + Sync> = Arc::new(move |event| {
            let _ = ev_tx.send(event);
            waker();
        });
        let result = run_terminal(
            shared,
            &endpoint,
            &line,
            &prompter,
            cmd_rx,
            (cols, rows),
            emit.clone(),
        )
        .await;
        emit(TermEvent::Closed(result.err().map(|e| format!("{e:#}"))));
    });
    TermBackend {
        cmd: cmd_tx,
        events: ev_rx,
    }
}

async fn run_terminal(
    shared: Option<SshHandle>,
    endpoint: &Endpoint,
    line: &str,
    prompter: &Prompter,
    mut cmd_rx: mpsc::UnboundedReceiver<TermCmd>,
    mut size: (u16, u16),
    emit: Arc<dyn Fn(TermEvent) + Send + Sync>,
) -> Result<()> {
    let status = {
        let emit = emit.clone();
        move |text: String| emit(TermEvent::Status(text))
    };
    let mut opened = None;
    if let Some(handle) = shared.filter(|handle| !handle.is_closed()) {
        match crate::console::join(crate::console::Link::Open(handle)).await {
            Ok(joined) => opened = Some(joined),
            Err(reason) => status(tr(reason).into()),
        }
    }
    let (handle, channel) = match opened {
        Some(opened) => opened,
        None => {
            let connecting = crate::ssh::connect_endpoint(endpoint, prompter, &status);
            let Some(connected) = while_open(&mut cmd_rx, &mut size, connecting).await else {
                return Ok(());
            };
            let connected = connected?;
            if !connected.to_save.is_empty() {
                emit(TermEvent::SaveSecrets(connected.to_save));
            }
            let channel = connected.handle.channel_open_session().await?;
            (connected.handle, channel)
        }
    };
    let mut channel = channel;
    // El tamaño puede haber cambiado mientras se conectaba.
    let (mut cols, mut rows) = size;
    while let Ok(cmd) = cmd_rx.try_recv() {
        match cmd {
            TermCmd::Resize { cols: c, rows: r } => (cols, rows) = (c, r),
            TermCmd::Close => {
                // (La conexión puede seguir, con otras pestañas.)
                let _ = channel.close().await;
                return Ok(());
            }
            TermCmd::Input(_) => {}
        }
    }
    channel
        .request_pty(true, "xterm-256color", cols as u32, rows as u32, 0, 0, &[])
        .await?;
    channel.exec(true, line.as_bytes()).await?;
    // (Sin la conexión: así ni la barra de información ni SFTP se abren
    // sobre ella, que son del equipo y no del contenedor. «Otra consola
    // aquí» sí va por ella, y es otra shell en el mismo contenedor.)
    emit(TermEvent::Carrier(Arc::downgrade(&handle)));
    emit(TermEvent::Connected(None));

    let mut exit_status = None;
    let mut closed_by_user = false;
    let mut accepted = false;
    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                Some(TermCmd::Input(data)) => channel.data(&data[..]).await?,
                Some(TermCmd::Resize { cols, rows }) => {
                    channel.window_change(cols as u32, rows as u32, 0, 0).await?
                }
                Some(TermCmd::Close) | None => {
                    closed_by_user = true;
                    break;
                }
            },
            msg = channel.wait() => match msg {
                Some(ChannelMsg::Success) => accepted = true,
                Some(ChannelMsg::Failure) if !accepted => {
                    bail!("{}", tr("el servidor no aceptó ejecutar la orden"))
                }
                Some(ChannelMsg::Data { data }) => emit(TermEvent::Data(data.to_vec())),
                Some(ChannelMsg::ExtendedData { data, .. }) => {
                    emit(TermEvent::Data(data.to_vec()))
                }
                Some(ChannelMsg::ExitStatus { exit_status: code }) => exit_status = Some(code),
                Some(ChannelMsg::ExitSignal { .. }) => exit_status = Some(128),
                Some(ChannelMsg::Close) | None => break,
                Some(_) => {}
            },
        }
    }
    let _ = channel.close().await;
    tokio::task::yield_now().await;
    // Si la ventana u otra pestaña usan la conexión, sigue viva.
    if Arc::strong_count(&handle) == 1 {
        let _ = handle.disconnect(Disconnect::ByApplication, "", "es").await;
    }
    match exit_status {
        None if !closed_by_user => bail!("{}", tr("Se perdió la conexión con el servidor")),
        Some(0) | None => Ok(()),
        Some(code) => {
            emit(TermEvent::Status(trf!(
                "La orden terminó con código {code}",
                code
            )));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests;
