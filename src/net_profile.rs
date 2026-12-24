//! Perfiles de red: la oficina, casa, una VPN… Cada perfil guarda en bloque
//! el proxy de salida, los saltos por defecto y el agente SSH, y se cambia de
//! uno a otro en un clic (la barra de estado y ⚙ Ajustes → Conexiones).
//!
//! Reglas:
//! - Lo que un equipo tenga en su ficha manda sobre el perfil, y lo que
//!   herede de su carpeta también: el perfil solo rellena lo que nadie dice
//!   (véase [`jumps_for`]).
//! - Mientras hay un perfil activo, su proxy sustituye al general de los
//!   ajustes (aunque sea «sin proxy»: así se sale directo desde casa).
//! - Las conexiones abiertas no se tocan: el cambio vale para las
//!   siguientes.
//! - La detección es opcional y solo mira la configuración de esta máquina
//!   (sufijos DNS, nombre de la red inalámbrica) y, si se le indica, si un
//!   nombre interno resuelve. No escanea la red. Lo elegido a mano manda
//!   sobre lo detectado hasta que se vuelva a pedir la detección.
//!
//! Los perfiles se guardan en los ajustes («perfiles_red») y se sincronizan;
//! cuál está activo y si se detecta solo son de cada máquina (véase
//! `sync::LOCAL_SETTINGS`).

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::agent::AgentChoice;
use crate::model::Session;
use crate::proxy::ProxySettings;
use crate::theme::Settings;

/// Perfiles que se admiten (también en un fichero de ajustes de fuera).
pub const MAX_PROFILES: usize = 20;
/// Largo del nombre de un perfil, en caracteres.
const MAX_NAME: usize = 60;
/// Largo de cada regla de detección, en caracteres.
const MAX_RULE: usize = 300;
/// Cada cuánto se vuelven a mirar las señales de la red, con la detección
/// puesta.
const EVERY: Duration = Duration::from_secs(300);

/// Agente SSH que elige un perfil (en Windows, cuál; en todos, su ruta).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSetup {
    #[serde(rename = "cual")]
    pub choice: AgentChoice,
    /// Socket o tubería del agente; vacía, la de siempre.
    #[serde(rename = "ruta")]
    pub path: String,
}

/// Lo que se sabe de la red por la configuración de este equipo. No sale de
/// aquí ningún escaneo: son datos propios de la máquina.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Signals {
    /// Sufijos DNS de este equipo (`search` y `domain` de su configuración).
    pub domains: Vec<String>,
    /// Nombre de la red inalámbrica a la que está conectado.
    pub wifi: Option<String>,
    /// De los nombres que los perfiles vigilan, los que resuelven ahora.
    pub resolved: Vec<String>,
}

impl Signals {
    /// Los nombres que se han visto de la red.
    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.domains.iter().chain(&self.wifi).chain(&self.resolved)
    }
    /// Como se le enseñan al usuario, para que sepa qué poner en las reglas.
    pub fn describe(&self) -> String {
        let mut parts = vec![];
        if !self.domains.is_empty() {
            parts.push(crate::trf!(
                "sufijos DNS: {lista}",
                lista = self.domains.join(", ")
            ));
        }
        if let Some(wifi) = &self.wifi {
            parts.push(crate::trf!("red inalámbrica: {nombre}", nombre = wifi));
        }
        if !self.resolved.is_empty() {
            parts.push(crate::trf!(
                "resuelven: {lista}",
                lista = self.resolved.join(", ")
            ));
        }
        if parts.is_empty() {
            return crate::i18n::tr("no se ha reconocido nada de esta red").to_string();
        }
        parts.join(" · ")
    }
}

/// Cómo se reconoce una red. Todo vacío: este perfil no se detecta solo.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Detect {
    /// Sufijos DNS que la reconocen («corp.empresa.com»), separados por
    /// comas.
    #[serde(rename = "dominios")]
    pub domains: String,
    /// Nombres de red inalámbrica que la reconocen, separados por comas.
    #[serde(rename = "redes_wifi")]
    pub wifi: String,
    /// Nombres que solo resuelven en ella, separados por comas.
    #[serde(rename = "resuelve")]
    pub resolves: String,
}

/// Los trozos de una lista separada por comas, sin espacios ni vacíos y en
/// minúsculas.
fn pieces(list: &str) -> Vec<String> {
    list.split([',', ';', '\n'])
        .map(|piece| piece.trim().trim_start_matches('.').to_lowercase())
        .filter(|piece| !piece.is_empty())
        .collect()
}

impl Detect {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Los nombres de red que lleva escritos (dominios, redes inalámbricas y
    /// equipos): dicen de quién es la red.
    pub fn names(&self) -> impl Iterator<Item = String> {
        [&self.domains, &self.wifi, &self.resolves]
            .into_iter()
            .flat_map(|list| pieces(list))
    }

    /// Nombres que hay que preguntarle al sistema para decidir.
    pub fn hosts(&self) -> Vec<String> {
        pieces(&self.resolves)
    }

    /// Las señales del equipo reconocen esta red: basta con que cuadre una
    /// de las reglas puestas (se puede llegar a la oficina por cable o por
    /// la red inalámbrica).
    pub fn matches(&self, signals: &Signals) -> bool {
        let domain = pieces(&self.domains).into_iter().any(|rule| {
            signals
                .domains
                .iter()
                .map(|d| d.trim_matches('.').to_lowercase())
                .any(|d| d == rule || d.ends_with(&format!(".{rule}")))
        });
        let wifi = signals.wifi.as_ref().is_some_and(|name| {
            let name = name.trim().to_lowercase();
            pieces(&self.wifi).contains(&name)
        });
        let resolves = pieces(&self.resolves)
            .into_iter()
            .any(|name| signals.resolved.iter().any(|ok| ok.to_lowercase() == name));
        domain || wifi || resolves
    }
}

/// Un perfil de red con nombre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetProfile {
    pub id: Uuid,
    #[serde(rename = "nombre")]
    pub name: String,
    /// Proxy de salida mientras está activo (su contraseña va al baúl).
    #[serde(rename = "proxy")]
    pub proxy: ProxySettings,
    /// Saltos por defecto de los equipos que no indiquen los suyos ni los
    /// hereden de su carpeta.
    #[serde(rename = "saltos")]
    pub jumps: Vec<Uuid>,
    /// Agente SSH de este perfil; sin él, el de los ajustes.
    #[serde(rename = "agente", skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentSetup>,
    /// Vista guardada con la que se acota el árbol al activarlo (véase
    /// [`crate::views`]).
    #[serde(rename = "vista", skip_serializing_if = "Option::is_none")]
    pub view: Option<Uuid>,
    /// Cómo se reconoce esta red.
    #[serde(rename = "deteccion")]
    pub detect: Detect,
}

impl Default for NetProfile {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: String::new(),
            proxy: ProxySettings::default(),
            jumps: vec![],
            agent: None,
            view: None,
            detect: Detect::default(),
        }
    }
}

impl NetProfile {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            ..Self::default()
        }
    }

    /// Como se le nombra al usuario (un perfil sin nombre no se queda sin
    /// nada que pulsar).
    pub fn title(&self) -> String {
        if self.name.trim().is_empty() {
            crate::i18n::tr("Perfil sin nombre").to_string()
        } else {
            self.name.trim().to_string()
        }
    }

    /// Clave del baúl donde va la contraseña de su proxy.
    pub fn password_key(&self) -> String {
        format!("perfil_red/{}/proxy", self.id)
    }

    /// Deja los textos en una línea y con un tamaño razonable.
    pub fn sanitize(&mut self) {
        let line = |text: &str, max: usize| -> String {
            text.chars()
                .map(|c| if c.is_whitespace() { ' ' } else { c })
                .filter(|c| !c.is_control())
                .take(max)
                .collect::<String>()
                .trim()
                .to_string()
        };
        self.name = line(&self.name, MAX_NAME);
        self.detect.domains = line(&self.detect.domains, MAX_RULE);
        self.detect.wifi = line(&self.detect.wifi, MAX_RULE);
        self.detect.resolves = line(&self.detect.resolves, MAX_RULE);
        self.proxy.host = line(&self.proxy.host, MAX_RULE);
        self.proxy.username = line(&self.proxy.username, MAX_RULE);
        self.proxy.exceptions = line(&self.proxy.exceptions, MAX_RULE);
        self.jumps.truncate(crate::model::MAX_JUMPS);
        if let Some(agent) = &mut self.agent {
            agent.path = line(&agent.path, MAX_RULE);
        }
    }
}

/// Deja la lista de perfiles en condiciones: sin repetidos, con los textos
/// acotados y como mucho [`MAX_PROFILES`].
pub fn sanitize(profiles: &mut Vec<NetProfile>) {
    let mut seen = std::collections::BTreeSet::new();
    profiles.retain_mut(|profile| {
        profile.sanitize();
        seen.insert(profile.id)
    });
    profiles.truncate(MAX_PROFILES);
}

/// El perfil activo de unos ajustes, si lo hay (uno que ya no exista es
/// como no tener ninguno).
pub fn active_of(settings: &Settings) -> Option<&NetProfile> {
    let id = settings.net_profile?;
    settings.net_profiles.iter().find(|p| p.id == id)
}

/// El proxy que vale ahora y la clave del baúl de su contraseña: el del
/// perfil activo o, sin perfil, el general de los ajustes.
pub fn proxy_of(settings: &Settings) -> (&ProxySettings, String) {
    match active_of(settings) {
        Some(profile) => (&profile.proxy, profile.password_key()),
        None => (&settings.proxy, crate::proxy::PASSWORD_KEY.to_string()),
    }
}

/// El agente SSH que vale ahora: el del perfil activo o el de los ajustes.
pub fn agent_of(settings: &Settings) -> (AgentChoice, &str) {
    match active_of(settings).and_then(|p| p.agent.as_ref()) {
        Some(agent) => (agent.choice, agent.path.as_str()),
        None => (settings.agent, settings.ssh_agent_path.as_str()),
    }
}

// --- Lo que está en vigor ----------------------------------------------------

/// Resumen del perfil activo que leen las conexiones y las fichas de los
/// equipos. Lo pone la interfaz en cada fotograma.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Active {
    pub name: String,
    pub jumps: Vec<Uuid>,
}

static CURRENT: RwLock<Option<Arc<Active>>> = RwLock::new(None);

/// Pone en vigor el perfil (o lo quita).
pub fn set(active: Option<Active>) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = active.map(Arc::new);
}

/// El perfil en vigor, si hay alguno.
pub fn current() -> Option<Arc<Active>> {
    CURRENT.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// De dónde salen los saltos de un equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JumpSource {
    /// Los de su ficha.
    Own,
    /// Los que hereda de su carpeta (aunque sea «sin saltos»).
    Folder,
    /// Los que pone el perfil de red por defecto.
    Profile,
    /// Nadie dice nada: conexión directa.
    Direct,
}

/// Qué saltos valen para un equipo ya resuelto con su carpeta (véase
/// [`crate::model::Tree::resolve`]) y de dónde salen: manda su ficha, luego
/// su carpeta y, si nadie dice nada, el perfil de red.
pub fn jumps_for(session: &Session, profile: Option<&Active>) -> (JumpSource, Vec<Uuid>) {
    if !session.jumps.is_empty() {
        let source = if session.inherit_jumps {
            JumpSource::Folder
        } else {
            JumpSource::Own
        };
        return (source, session.jumps.clone());
    }
    // Quien dice «los de mi carpeta» se queda con lo que diga la carpeta,
    // aunque sea conexión directa.
    if session.inherit_jumps {
        return (JumpSource::Folder, vec![]);
    }
    // Un equipo no puede saltar a través de sí mismo. Un escritorio remoto
    // que se abre con el cliente del sistema no sabe de saltos: ahí el
    // perfil no pone ninguno (lo pedido en su ficha sigue avisando como
    // siempre).
    let external_rdp = session.protocol == crate::model::Protocol::Rdp && !session.rdp.embedded;
    let from_profile: Vec<Uuid> = match profile {
        Some(active) if !external_rdp => active
            .jumps
            .iter()
            .copied()
            .filter(|jump| *jump != session.id)
            .collect(),
        _ => vec![],
    };
    if from_profile.is_empty() {
        return (JumpSource::Direct, vec![]);
    }
    (JumpSource::Profile, from_profile)
}

/// Rellena en un equipo los saltos que ponga el perfil en vigor, si su ficha
/// y su carpeta no dicen nada. Devuelve el nombre del perfil si ha puesto
/// alguno (para avisar de dónde sale el camino).
pub fn fill(session: &mut Session) -> Option<String> {
    let active = current();
    let (source, jumps) = jumps_for(session, active.as_deref());
    if source != JumpSource::Profile {
        return None;
    }
    session.jumps = jumps;
    active.map(|active| active.name.clone())
}

// --- Detección ---------------------------------------------------------------

/// El primer perfil que reconoce esta red.
pub fn choose(profiles: &[NetProfile], signals: &Signals) -> Option<Uuid> {
    profiles
        .iter()
        .find(|profile| !profile.detect.is_empty() && profile.detect.matches(signals))
        .map(|profile| profile.id)
}

/// Nombres que vigilan todos los perfiles juntos.
pub fn watched_hosts(profiles: &[NetProfile]) -> Vec<String> {
    let mut names: Vec<String> = profiles.iter().flat_map(|p| p.detect.hosts()).collect();
    names.sort();
    names.dedup();
    names.truncate(MAX_PROFILES);
    names
}

/// Un programa del sistema del que solo interesa lo que escribe. `None` si
/// no está o falla: entonces esa señal no se conoce, y no pasa nada.
fn run(program: &str, args: &[&str]) -> Option<String> {
    let mut command = std::process::Command::new(program);
    command.args(args);
    // En C: así los textos que se leen no cambian con el idioma.
    command.env("LC_ALL", "C");
    command.stdin(std::process::Stdio::null());
    command.stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        // Sin la ventana de consola que abriría un programa de texto.
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    (!text.trim().is_empty()).then_some(text)
}

/// Sufijos DNS de un `resolv.conf` (`domain uno` y `search uno dos`).
#[cfg(any(not(windows), test))]
fn resolv_conf_domains(text: &str) -> Vec<String> {
    let mut out = vec![];
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let mut words = line.split_whitespace();
        match words.next() {
            Some("domain") | Some("search") => {
                for name in words.take(8) {
                    let name = name.trim_matches('.').to_string();
                    if !name.is_empty() && name != "." && !out.contains(&name) {
                        out.push(name);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// El nombre de la red de `nmcli -t -f active,ssid dev wifi`: la línea de la
/// red activa («yes:MiRed»).
#[cfg(any(target_os = "linux", test))]
fn wifi_from_nmcli(text: &str) -> Option<String> {
    text.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(active, _)| active.trim().eq_ignore_ascii_case("yes"))
        .map(|(_, ssid)| ssid.trim().to_string())
        .filter(|ssid| !ssid.is_empty())
}

/// El nombre de la red de `netsh wlan show interfaces` (Windows): la línea
/// «SSID : MiRed», que no es la «BSSID».
#[cfg(any(windows, test))]
fn wifi_from_netsh(text: &str) -> Option<String> {
    text.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case("SSID"))
        .map(|(_, ssid)| ssid.trim().to_string())
        .filter(|ssid| !ssid.is_empty())
}

/// El nombre de la red de `networksetup -getairportnetwork` (macOS).
#[cfg(any(target_os = "macos", test))]
fn wifi_from_networksetup(text: &str) -> Option<String> {
    let line = text.lines().next()?.trim();
    if line.to_lowercase().contains("not associated") {
        return None;
    }
    let (_, ssid) = line.split_once(": ")?;
    let ssid = ssid.trim().to_string();
    (!ssid.is_empty()).then_some(ssid)
}

/// Sufijos DNS de este equipo, tal como los tiene configurados.
fn system_domains() -> Vec<String> {
    #[cfg(windows)]
    {
        // En un equipo metido en un dominio, el suyo. (Windows no guarda la
        // lista de búsqueda en ningún fichero que se pueda leer sin más.)
        std::env::var("USERDNSDOMAIN")
            .ok()
            .map(|d| d.trim_matches('.').to_lowercase())
            .filter(|d| !d.is_empty())
            .into_iter()
            .collect()
    }
    #[cfg(not(windows))]
    {
        std::fs::read_to_string("/etc/resolv.conf")
            .map(|text| resolv_conf_domains(&text))
            .unwrap_or_default()
    }
}

/// Nombre de la red inalámbrica de este equipo, si está en una.
fn wifi_name() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        if let Some(ssid) = run("iwgetid", &["-r"]) {
            let ssid = ssid.trim().to_string();
            if !ssid.is_empty() {
                return Some(ssid);
            }
        }
        run("nmcli", &["-t", "-f", "active,ssid", "dev", "wifi"])
            .as_deref()
            .and_then(wifi_from_nmcli)
    }
    #[cfg(target_os = "macos")]
    {
        // La interfaz inalámbrica suele ser en0 o en1.
        ["en0", "en1"].into_iter().find_map(|port| {
            run("networksetup", &["-getairportnetwork", port])
                .as_deref()
                .and_then(wifi_from_networksetup)
        })
    }
    #[cfg(windows)]
    {
        run("netsh", &["wlan", "show", "interfaces"])
            .as_deref()
            .and_then(wifi_from_netsh)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        None
    }
}

/// Ese nombre resuelve desde aquí. Es una consulta de nombres como la de
/// cualquier conexión: no se mira ni un puerto.
fn resolves(name: &str) -> bool {
    use std::net::ToSocketAddrs;
    let name = name.trim();
    if name.is_empty() || name.len() > 253 {
        return false;
    }
    (name, 0u16)
        .to_socket_addrs()
        .is_ok_and(|mut addresses| addresses.next().is_some())
}

/// Recoge las señales de esta máquina. Puede tardar (lanza un programa y
/// pregunta por unos nombres): va en un hilo aparte.
pub fn gather(names: &[String]) -> Signals {
    Signals {
        domains: system_domains(),
        wifi: wifi_name(),
        resolved: names
            .iter()
            .filter(|name| resolves(name))
            .cloned()
            .collect(),
    }
}

/// Lleva la recogida de señales: una cada vez, en un hilo, y como mucho
/// cada [`EVERY`] mientras la detección esté puesta.
#[derive(Default)]
pub struct Detector {
    /// Hilo en marcha, esperando sus señales.
    waiting: Option<Receiver<Signals>>,
    /// Cuándo se recogieron las últimas.
    last: Option<Instant>,
    /// El usuario ha pedido mirar ahora.
    asked: bool,
    /// La recogida en marcha (o la última) la pidió el usuario: entonces sí
    /// se le contesta, aunque no haya nada que contar.
    on_demand: bool,
}

impl Detector {
    /// El usuario pide reconocer la red ahora mismo.
    pub fn ask(&mut self) {
        self.asked = true;
    }

    /// Hay una recogida en marcha.
    pub fn busy(&self) -> bool {
        self.waiting.is_some()
    }

    /// Las últimas señales se recogieron porque el usuario lo pidió.
    pub fn on_demand(&self) -> bool {
        self.on_demand
    }

    /// Recoge lo que haya llegado y, si toca, pide otra recogida con
    /// `gather` (que se ejecuta en un hilo aparte). `wanted`: la detección
    /// está puesta.
    pub fn tick<F>(&mut self, now: Instant, wanted: bool, gather: F) -> Option<Signals>
    where
        F: FnOnce() -> Signals + Send + 'static,
    {
        if let Some(rx) = &self.waiting {
            match rx.try_recv() {
                Ok(signals) => {
                    self.waiting = None;
                    self.last = Some(now);
                    return Some(signals);
                }
                // El hilo murió sin contestar: se podrá volver a intentar.
                Err(TryRecvError::Disconnected) => self.waiting = None,
                Err(TryRecvError::Empty) => return None,
            }
        }
        let due = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= EVERY);
        let asked = std::mem::take(&mut self.asked);
        if !asked && !(wanted && due) {
            return None;
        }
        self.on_demand = asked;
        let (tx, rx) = channel();
        if std::thread::Builder::new()
            .name("red".into())
            .spawn(move || {
                let _ = tx.send(gather());
            })
            .is_ok()
        {
            self.waiting = Some(rx);
        } else {
            // Sin hilo no se puede mirar; que no se intente sin parar.
            self.last = Some(now);
        }
        None
    }
}

#[cfg(test)]
mod tests;
