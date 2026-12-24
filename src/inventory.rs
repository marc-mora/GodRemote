//! Carpetas de inventario: carpetas del árbol cuyos equipos salen de una
//! fuente externa y se actualizan solos.
//!
//! Fuentes: un inventario de Ansible (INI o YAML, leído aquí, o lo que dé
//! `ansible-inventory --list`), AWS, Azure y Google Cloud a través de su
//! herramienta oficial ya instalada y con la sesión iniciada en este equipo
//! (GodRemote no guarda credenciales de nube ni habla con sus API), y
//! Proxmox, preguntando por SSH a un nodo que ya esté en el árbol. Cada
//! fuente es un adaptador pequeño (orden → JSON → [`Found`]); añadir otra
//! es escribir uno más.
//!
//! - La **definición** (fuente, opciones, cada cuánto) va en la carpeta
//!   ([`crate::model::Folder::inventory`]): se sincroniza y entra en la copia
//!   de seguridad. Lo que la fuente pone dentro, no: cada equipo del usuario
//!   la rellena por su cuenta ([`strangers`], [`keep_contents`]).
//! - Los equipos generados son de **solo lectura** y su identificador sale
//!   de la fuente ([`session_id`]): las contraseñas guardadas, los favoritos
//!   y los recientes sobreviven a las actualizaciones. Además ese
//!   identificador lleva un sello que solo cuadra con su carpeta
//!   ([`is_generated`]): así se distingue, sin guardar nada más, lo generado
//!   de lo que el usuario haya metido dentro a mano.
//! - Lo que devuelven las herramientas es de fiar a medias (los nombres y
//!   las etiquetas de las instancias los pone cualquiera con permisos en la
//!   nube): textos de una línea y acotados, direcciones con caracteres de
//!   dirección, número de equipos acotado. Del inventario nunca se ejecuta
//!   nada: `ansible_connection` o `ansible_ssh_common_args` no se obedecen
//!   (como mucho se saca un salto, si casa con un patrón estricto).

pub mod ansible;
pub mod cloud;
pub mod proxmox;
pub mod run;
pub mod yaml;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::i18n::tr;
use crate::model::{AuthMethod, Folder, Node, Protocol, Session, Tree};
use crate::{mark, trf};

pub use run::Tools;

/// Equipos que caben en una carpeta de inventario.
pub const MAX_HOSTS: usize = 5_000;
/// Niveles de subcarpetas (grupos de Ansible).
pub const MAX_DEPTH: usize = 16;
/// Tamaño máximo de un fichero de inventario.
pub const MAX_FILE: u64 = 8 * 1024 * 1024;
const MAX_NAME: usize = 120;
const MAX_HOST: usize = 253;
const MAX_PATH: usize = 1024;
const MAX_KEY: usize = 512;
const MAX_FACT: usize = 120;
const MAX_OPTION: usize = 128;
/// Minutos entre dos actualizaciones automáticas, como mucho (un día).
pub const MAX_MINUTES: u32 = 24 * 60;

// ----------------------------------------------------------------------
// Definición
// ----------------------------------------------------------------------

/// De dónde salen los equipos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SourceKind {
    #[default]
    #[serde(rename = "ansible")]
    Ansible,
    #[serde(rename = "aws")]
    Aws,
    #[serde(rename = "azure")]
    Azure,
    #[serde(rename = "gcloud")]
    Gcloud,
    #[serde(rename = "proxmox")]
    Proxmox,
}

impl SourceKind {
    pub const ALL: [SourceKind; 5] = [
        SourceKind::Ansible,
        SourceKind::Aws,
        SourceKind::Azure,
        SourceKind::Gcloud,
        SourceKind::Proxmox,
    ];

    /// Nombre para la interfaz, sin traducir (`tr` al pintarlo).
    pub fn label(self) -> &'static str {
        match self {
            SourceKind::Ansible => mark!("Inventario de Ansible"),
            SourceKind::Aws => "AWS (aws)",
            SourceKind::Azure => "Azure (az)",
            SourceKind::Gcloud => "Google Cloud (gcloud)",
            SourceKind::Proxmox => mark!("Proxmox (por SSH)"),
        }
    }

    /// Las nubes y Proxmox dan el estado de cada máquina.
    pub fn has_state(self) -> bool {
        self != SourceKind::Ansible
    }

    /// Las nubes dan dirección pública y privada.
    pub fn is_cloud(self) -> bool {
        matches!(
            self,
            SourceKind::Aws | SourceKind::Azure | SourceKind::Gcloud
        )
    }
}

/// Qué dirección usar de las instancias de una nube.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AddressChoice {
    /// La pública (si no tiene, la privada).
    #[default]
    #[serde(rename = "publica")]
    Public,
    /// La privada (si no tiene, la pública).
    #[serde(rename = "privada")]
    Private,
}

/// Qué hacer con las máquinas paradas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StoppedChoice {
    /// Se enseñan, tenues.
    #[default]
    #[serde(rename = "tenues")]
    Dimmed,
    /// No se enseñan.
    #[serde(rename = "fuera")]
    Hidden,
}

/// La definición de una carpeta de inventario: lo que se guarda en la
/// carpeta y viaja con la sincronización. Las opciones que no son de su
/// fuente se conservan (por si se vuelve a ella) pero no se usan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Inventory {
    #[serde(rename = "fuente")]
    pub kind: SourceKind,
    /// Ansible: fichero (INI o YAML), directorio o inventario dinámico.
    #[serde(rename = "ruta", skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// Ansible: leer siempre con `ansible-inventory` (también lee
    /// `group_vars` y `host_vars`).
    #[serde(
        rename = "con_ansible_inventory",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub use_ansible: bool,
    /// AWS: perfil (vacío: el de siempre).
    #[serde(rename = "perfil", skip_serializing_if = "String::is_empty")]
    pub profile: String,
    /// AWS: región (vacía: la del perfil).
    #[serde(rename = "region", skip_serializing_if = "String::is_empty")]
    pub region: String,
    /// Azure: suscripción (vacía: la activa).
    #[serde(rename = "suscripcion", skip_serializing_if = "String::is_empty")]
    pub subscription: String,
    /// Azure: grupo de recursos (vacío: todos).
    #[serde(rename = "grupo_recursos", skip_serializing_if = "String::is_empty")]
    pub resource_group: String,
    /// Google Cloud: proyecto (vacío: el configurado).
    #[serde(rename = "proyecto", skip_serializing_if = "String::is_empty")]
    pub project: String,
    /// Proxmox: equipo del árbol (SSH) en el que preguntar.
    #[serde(rename = "nodo", skip_serializing_if = "Option::is_none")]
    pub node: Option<Uuid>,
    /// Proxmox: pedir las direcciones al agente invitado de cada máquina.
    #[serde(rename = "agente_invitado")]
    pub guest_agent: bool,
    #[serde(rename = "direccion")]
    pub address: AddressChoice,
    #[serde(rename = "paradas")]
    pub stopped: StoppedChoice,
    /// Minutos entre actualizaciones mientras la aplicación está abierta;
    /// 0: solo a mano.
    #[serde(rename = "cada_minutos")]
    pub every_minutes: u32,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            kind: SourceKind::Ansible,
            path: String::new(),
            use_ansible: false,
            profile: String::new(),
            region: String::new(),
            subscription: String::new(),
            resource_group: String::new(),
            project: String::new(),
            node: None,
            guest_agent: true,
            address: AddressChoice::Public,
            stopped: StoppedChoice::Dimmed,
            every_minutes: 0,
        }
    }
}

impl Inventory {
    /// Deja una definición (la propia o la que llega de otro equipo) con
    /// textos de una línea y valores en su sitio.
    pub fn sanitize(&mut self) {
        line_in_place(&mut self.path, MAX_PATH);
        for option in [
            &mut self.profile,
            &mut self.region,
            &mut self.subscription,
            &mut self.resource_group,
            &mut self.project,
        ] {
            line_in_place(option, MAX_OPTION);
        }
        self.every_minutes = self.every_minutes.min(MAX_MINUTES);
    }

    /// Huella de lo que decide qué equipos salen: si cambia, hay que volver
    /// a preguntar a la fuente. (Cada cuánto se actualiza no cuenta.)
    pub fn source_digest(&self) -> String {
        let mut relevant = Inventory {
            kind: self.kind,
            every_minutes: 0,
            ..Default::default()
        };
        match self.kind {
            SourceKind::Ansible => {
                relevant.path = self.path.clone();
                relevant.use_ansible = self.use_ansible;
            }
            SourceKind::Aws => {
                relevant.profile = self.profile.clone();
                relevant.region = self.region.clone();
            }
            SourceKind::Azure => {
                relevant.subscription = self.subscription.clone();
                relevant.resource_group = self.resource_group.clone();
            }
            SourceKind::Gcloud => relevant.project = self.project.clone(),
            SourceKind::Proxmox => {
                relevant.node = self.node;
                relevant.guest_agent = self.guest_agent;
            }
        }
        if self.kind.is_cloud() {
            relevant.address = self.address;
        }
        if self.kind.has_state() {
            relevant.stopped = self.stopped;
        }
        let data = serde_json::to_vec(&relevant).unwrap_or_default();
        crate::sync::fingerprint(&data)
    }
}

// ----------------------------------------------------------------------
// Lo que da una fuente
// ----------------------------------------------------------------------

/// Un equipo tal como lo da una fuente, antes de ir al árbol.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// Lo que lo identifica en la fuente (id de instancia, nombre en el
    /// inventario): de aquí sale su identificador en el árbol.
    pub key: String,
    pub name: String,
    pub host: String,
    /// 0: el de su protocolo.
    pub port: u16,
    pub protocol: Protocol,
    pub username: String,
    pub key_path: String,
    /// Otro equipo de la misma fuente (su `key`) por el que saltar.
    pub jump: Option<String>,
    pub tags: Vec<String>,
    /// Subcarpetas en las que va (los grupos de Ansible), de fuera a dentro.
    pub groups: Vec<String>,
    /// La máquina está parada.
    pub stopped: bool,
    /// Datos de la fuente para sus notas (tipo, zona, estado…), tal cual.
    pub facts: Vec<String>,
}

impl Default for Found {
    fn default() -> Self {
        Self {
            key: String::new(),
            name: String::new(),
            host: String::new(),
            port: 0,
            protocol: Protocol::Ssh,
            username: String::new(),
            key_path: String::new(),
            jump: None,
            tags: vec![],
            groups: vec![],
            stopped: false,
            facts: vec![],
        }
    }
}

/// Lo que ha dado una fuente.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Harvest {
    pub hosts: Vec<Found>,
    /// Equipos que se han dejado fuera: sin una dirección válida, repetidos
    /// o de más.
    pub dropped: usize,
    /// Saltos que pedía el inventario y no se han podido usar.
    pub unresolved_jumps: usize,
}

// ----------------------------------------------------------------------
// Textos que llegan de fuera
// ----------------------------------------------------------------------

/// Texto de una línea: los caracteres de control (saltos de línea
/// incluidos) pasan a ser espacios, y se recorta.
pub fn line(text: &str, max: usize) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

fn line_in_place(text: &mut String, max: usize) {
    let clean = line(text, max);
    if clean != *text {
        *text = clean;
    }
}

/// Una dirección: nombre o IP, solo con caracteres de dirección (nada que
/// un cliente externo pudiera leer como una opción).
pub fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= MAX_HOST
        && !host.starts_with(['-', '.'])
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '%'))
}

/// Parece un error de sesión (caducada o sin iniciar) de esa herramienta.
pub fn looks_like_login(program: &str, detail: &str) -> bool {
    let text = detail.to_lowercase();
    let patterns: &[&str] = match program {
        "aws" => &[
            "expiredtoken",
            "token has expired",
            "token is expired",
            "sso session",
            "unable to locate credentials",
            "error loading sso token",
            "the security token included in the request is invalid",
            "invalidclienttokenid",
            "aws sso login",
            "unrecognizedclientexception",
        ],
        "az" => &[
            "az login",
            "aadsts",
            "refresh token has expired",
            "interactive authentication is needed",
            "token has expired",
        ],
        "gcloud" => &[
            "gcloud auth login",
            "reauthentication",
            "do not currently have an active account",
            "refresh your current auth tokens",
            "invalid_grant",
            "gcloud auth application-default login",
        ],
        _ => &[],
    };
    patterns.iter().any(|p| text.contains(p))
}

// ----------------------------------------------------------------------
// Errores de una fuente
// ----------------------------------------------------------------------

/// Qué ha ido mal al preguntar a una fuente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FailureKind {
    /// La herramienta no está instalada (o no se encuentra).
    #[serde(rename = "sin_herramienta")]
    Missing,
    /// Sesión caducada o sin iniciar.
    #[serde(rename = "sesion")]
    Login,
    #[serde(rename = "tiempo")]
    Timeout,
    /// Ha escrito más de lo que se admite.
    #[serde(rename = "demasiado")]
    TooBig,
    /// Lo que devuelve no se entiende.
    #[serde(rename = "salida")]
    BadOutput,
    /// La orden ha terminado con error.
    #[serde(rename = "orden")]
    Failed,
    /// El inventario o las opciones no valen (fichero que no está, que no se
    /// entiende, opción no válida).
    #[serde(rename = "fuente")]
    Source,
    /// No se ha podido conectar con el nodo Proxmox.
    #[serde(rename = "conexion")]
    Connection,
}

/// Por qué no se ha podido actualizar una carpeta de inventario.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    #[serde(rename = "tipo")]
    pub kind: FailureKind,
    /// Programa: `aws`, `az`, `gcloud`, `ansible-inventory`, `pvesh`…
    #[serde(rename = "programa", default)]
    pub tool: String,
    /// La orden que ha fallado, como se enseña (vacía si no se lanzó).
    #[serde(rename = "orden", default)]
    pub command: String,
    #[serde(rename = "codigo", default)]
    pub code: Option<i32>,
    /// Su error, acotado: el texto de la herramienta (no se traduce) o, en
    /// los errores propios, el texto en el idioma que había al fallar.
    #[serde(rename = "detalle", default)]
    pub detail: String,
}

impl Failure {
    /// Un error del inventario o de las opciones.
    pub fn source(detail: impl Into<String>) -> Self {
        Self {
            kind: FailureKind::Source,
            tool: String::new(),
            command: String::new(),
            code: None,
            detail: detail.into(),
        }
    }

    /// Lo que devuelve la herramienta no se entiende.
    pub fn bad_output(tool: &str, command: &str, detail: impl Into<String>) -> Self {
        Self {
            kind: FailureKind::BadOutput,
            tool: tool.to_string(),
            command: command.to_string(),
            code: None,
            detail: detail.into(),
        }
    }

    /// Resumen de una línea, en el idioma en uso.
    pub fn summary(&self) -> String {
        let tool = &self.tool;
        match self.kind {
            FailureKind::Missing => trf!("«{tool}» no está instalado en este equipo", tool),
            FailureKind::Login => trf!(
                "La sesión de «{tool}» ha caducado o no se ha iniciado en este equipo",
                tool
            ),
            FailureKind::Timeout => trf!("«{tool}» no ha terminado a tiempo", tool),
            FailureKind::TooBig => trf!("«{tool}» ha devuelto demasiado", tool),
            FailureKind::BadOutput => trf!("No se entiende lo que devuelve «{tool}»", tool),
            FailureKind::Failed => match self.code {
                Some(code) => trf!(
                    "«{tool}» ha terminado con error (código {code})",
                    tool,
                    code
                ),
                None => trf!("«{tool}» ha fallado", tool),
            },
            FailureKind::Source => tr("No se ha podido leer la fuente").to_string(),
            FailureKind::Connection => {
                tr("No se ha podido conectar con el nodo Proxmox").to_string()
            }
        }
    }

    /// Qué puede hacer el usuario, si hay algo claro.
    pub fn hint(&self) -> Option<String> {
        match (self.kind, self.tool.as_str()) {
            (FailureKind::Missing, "aws") => Some(tr(
                "Instala la AWS CLI e inicia sesión con «aws configure» o «aws sso login».",
            )),
            (FailureKind::Missing, "az") => {
                Some(tr("Instala la CLI de Azure e inicia sesión con «az login»."))
            }
            (FailureKind::Missing, "gcloud") => Some(tr(
                "Instala el SDK de Google Cloud e inicia sesión con «gcloud auth login».",
            )),
            (FailureKind::Missing, "ansible-inventory") => Some(tr(
                "Para un directorio o un inventario dinámico hace falta Ansible (ansible-inventory) \
                 instalado; un fichero INI o YAML se lee sin él.",
            )),
            (FailureKind::Login, "aws") => Some(tr(
                "Ejecuta «aws sso login» (o «aws configure») en un terminal y pulsa «Actualizar \
                 ahora».",
            )),
            (FailureKind::Login, "az") => Some(tr(
                "Ejecuta «az login» en un terminal y pulsa «Actualizar ahora».",
            )),
            (FailureKind::Login, "gcloud") => Some(tr(
                "Ejecuta «gcloud auth login» en un terminal y pulsa «Actualizar ahora».",
            )),
            _ => None,
        }
        .map(str::to_string)
    }

    /// Todo lo que se sabe, en varias líneas: resumen, qué hacer, la orden
    /// y lo que contestó.
    pub fn full(&self) -> String {
        let mut out = vec![self.summary()];
        if let Some(hint) = self.hint() {
            out.push(hint);
        }
        if !self.command.is_empty() {
            out.push(trf!("Orden: {command}", command = self.command));
        }
        if !self.detail.is_empty() {
            out.push(self.detail.clone());
        }
        out.join("\n")
    }
}

// ----------------------------------------------------------------------
// Identificadores
// ----------------------------------------------------------------------

fn sealed(folder: Uuid, head: [u8; 8]) -> Uuid {
    let mut hasher = Sha256::new();
    hasher.update(b"godremote-inventario-sello-v1");
    hasher.update(folder.as_bytes());
    hasher.update(head);
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&head);
    bytes[8..].copy_from_slice(&digest[..8]);
    uuid::Builder::from_custom_bytes(bytes).into_uuid()
}

fn derived(folder: Uuid, domain: &str, key: &str) -> Uuid {
    let mut hasher = Sha256::new();
    hasher.update(b"godremote-inventario-v1");
    hasher.update(folder.as_bytes());
    hasher.update(domain.as_bytes());
    hasher.update([0]);
    hasher.update(key.as_bytes());
    let digest = hasher.finalize();
    let mut head = [0u8; 8];
    head.copy_from_slice(&digest[..8]);
    // Los bits de versión ya puestos: el sello se calcula sobre lo que
    // queda guardado.
    head[6] = (head[6] & 0x0f) | 0x80;
    sealed(folder, head)
}

/// Identificador en el árbol del equipo que la fuente identifica con `key`.
/// Es el mismo en cada actualización y en cada equipo del usuario (la
/// carpeta tiene el mismo identificador en todos).
pub fn session_id(folder: Uuid, key: &str) -> Uuid {
    derived(folder, "equipo", key)
}

/// Identificador de la subcarpeta de un grupo.
pub fn group_id(folder: Uuid, group: &str) -> Uuid {
    derived(folder, "grupo", group)
}

/// `true` si `id` lo ha generado la carpeta de inventario `folder`.
pub fn is_generated(folder: Uuid, id: Uuid) -> bool {
    let mut head = [0u8; 8];
    head.copy_from_slice(&id.as_bytes()[..8]);
    sealed(folder, head) == id
}

// ----------------------------------------------------------------------
// En el árbol
// ----------------------------------------------------------------------

/// De qué carpeta de inventario es un nodo del árbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Origin {
    /// La carpeta de inventario.
    pub root: Uuid,
    /// El nodo lo ha generado ella (si no, es la propia carpeta o algo
    /// que el usuario ha metido dentro).
    pub generated: bool,
}

/// La carpeta de inventario que contiene a `id` (o que es `id`).
pub fn origin(tree: &Tree, id: Uuid) -> Option<Origin> {
    if let Some(Node::Folder(folder)) = tree.find(id)
        && folder.inventory.is_some()
    {
        return Some(Origin {
            root: id,
            generated: false,
        });
    }
    let root = tree
        .ancestors(tree.parent_of(id))
        .into_iter()
        .find(|f| f.inventory.is_some())?
        .id;
    Some(Origin {
        root,
        generated: is_generated(root, id),
    })
}

/// `true` si no se puede crear ni meter nada en la carpeta `folder`: es de
/// inventario o la ha generado una.
pub fn is_closed(tree: &Tree, folder: Uuid) -> bool {
    origin(tree, folder).is_some_and(|o| o.generated || o.root == folder)
}

/// Lo que el usuario ha metido a mano en una carpeta de inventario (a
/// cualquier profundidad), sacado de lo generado. `None` si la carpeta no
/// es de inventario.
pub fn strangers(folder: &Folder) -> Option<Vec<Node>> {
    folder.inventory.as_ref()?;
    fn go(nodes: &[Node], root: Uuid, out: &mut Vec<Node>) {
        for node in nodes {
            if !is_generated(root, node.id()) {
                out.push(node.clone());
            } else if let Node::Folder(child) = node {
                go(&child.children, root, out);
            }
        }
    }
    let mut out = vec![];
    go(&folder.children, folder.id, &mut out);
    Some(out)
}

/// Lo generado de una carpeta de inventario, sin lo que se haya metido a
/// mano.
fn generated_children(folder: &Folder) -> Vec<Node> {
    fn go(nodes: &[Node], root: Uuid) -> Vec<Node> {
        nodes
            .iter()
            .filter(|n| is_generated(root, n.id()))
            .map(|node| match node {
                Node::Folder(child) => {
                    let mut child = child.clone();
                    child.children = go(&child.children, root);
                    Node::Folder(child)
                }
                other => other.clone(),
            })
            .collect()
    }
    go(&folder.children, folder.id)
}

fn for_each_folder_mut(nodes: &mut [Node], visit: &mut impl FnMut(&mut Folder)) {
    for node in nodes {
        if let Node::Folder(folder) = node {
            visit(folder);
            for_each_folder_mut(&mut folder.children, visit);
        }
    }
}

fn for_each_folder<'a>(nodes: &'a [Node], visit: &mut impl FnMut(&'a Folder)) {
    for node in nodes {
        if let Node::Folder(folder) = node {
            visit(folder);
            for_each_folder(&folder.children, visit);
        }
    }
}

/// Las carpetas de inventario del árbol, con su definición.
pub fn folders(tree: &Tree) -> Vec<(Uuid, String, Inventory)> {
    let mut out = vec![];
    for_each_folder(&tree.nodes, &mut |folder| {
        if let Some(inventory) = &folder.inventory {
            out.push((folder.id, folder.name.clone(), (**inventory).clone()));
        }
    });
    out
}

/// La sincronización ha reconstruido el árbol (`tree`) a partir de lo que
/// viaja, que de cada carpeta de inventario solo lleva la definición (y lo
/// que el usuario metiera dentro): se le devuelve lo que la fuente había
/// puesto en este equipo (`current`).
pub fn keep_contents(tree: &mut Tree, current: &Tree) {
    let mut contents: BTreeMap<Uuid, Vec<Node>> = BTreeMap::new();
    for_each_folder(&current.nodes, &mut |folder| {
        if folder.inventory.is_some() {
            contents.insert(folder.id, generated_children(folder));
        }
    });
    for_each_folder_mut(&mut tree.nodes, &mut |folder| {
        if folder.inventory.is_some()
            && let Some(generated) = contents.remove(&folder.id)
        {
            let own = std::mem::take(&mut folder.children);
            folder.children = generated;
            folder.children.extend(own);
        }
    });
}

/// La primera carpeta de inventario de `folder` (ella misma o una de sus
/// subcarpetas), por su nombre.
pub fn first_inventory(folder: &Folder) -> Option<String> {
    if folder.inventory.is_some() {
        return Some(folder.name.clone());
    }
    folder.children.iter().find_map(|node| match node {
        Node::Folder(child) => first_inventory(child),
        Node::Session(_) => None,
    })
}

/// Saca de las carpetas de inventario lo que el usuario haya metido dentro
/// (al elegir carpeta en el editor, por ejemplo): va justo detrás de la
/// carpeta, en la de arriba. Devuelve cuántos nodos.
pub fn rescue(tree: &mut Tree) -> usize {
    let mut moved: Vec<(Uuid, Option<Uuid>, Vec<Node>)> = vec![];
    for (id, ..) in folders(tree) {
        let Some(Node::Folder(folder)) = tree.find(id) else {
            continue;
        };
        let Some(own) = strangers(folder) else {
            continue;
        };
        if own.is_empty() {
            continue;
        }
        moved.push((id, tree.parent_of(id), own));
    }
    let mut count = 0;
    for (id, parent, own) in moved {
        if let Some(Node::Folder(folder)) = tree.find_mut(id) {
            folder.children = generated_children(folder);
        }
        for node in own {
            count += 1;
            tree.insert(parent, node);
        }
    }
    count
}

/// Lo que ha cambiado al poner en el árbol lo que ha dado una fuente.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// Ha cambiado algo (hay que guardar el árbol).
    pub changed: bool,
    pub added: Vec<String>,
    /// Los que ya no están: identificador y nombre.
    pub removed: Vec<(Uuid, String)>,
    /// Equipos que hay ahora en la carpeta.
    pub hosts: usize,
    /// Los parados (solo cuentan si se enseñan tenues).
    pub stopped: BTreeSet<Uuid>,
    /// Nodos del usuario que estaban dentro y han salido.
    pub rescued: usize,
    /// Equipos de la fuente que no han entrado: sin una dirección válida,
    /// repetidos o de más (los parados que no se enseñan no cuentan).
    pub dropped: usize,
}

/// Pone en la carpeta de inventario `folder` lo que ha dado su fuente, en
/// lugar de lo que hubiera. `None` si la carpeta ya no está (o ya no es de
/// inventario).
pub fn apply(tree: &mut Tree, folder: Uuid, harvest: &Harvest) -> Option<Applied> {
    let (inventory, old) = match tree.find(folder) {
        Some(Node::Folder(f)) => ((**f.inventory.as_ref()?).clone(), f.clone()),
        _ => return None,
    };
    let mut applied = Applied::default();
    // Lo que había: equipos generados y favoritos (que son de cada uno).
    let mut before: Vec<(Uuid, String)> = vec![];
    fn sessions(nodes: &[Node], out: &mut Vec<(Uuid, String)>) {
        for node in nodes {
            match node {
                Node::Folder(f) => sessions(&f.children, out),
                Node::Session(s) => out.push((s.id, s.display_name())),
            }
        }
    }
    let old_generated = generated_children(&old);
    sessions(&old_generated, &mut before);
    let favorites = crate::tags::favorite_ids(&old_generated);
    let (children, stopped, dropped) = build(folder, &inventory, harvest, &favorites);
    applied.dropped = harvest.dropped + dropped;
    let mut after = vec![];
    sessions(&children, &mut after);
    applied.added = after
        .iter()
        .filter(|(id, _)| !before.iter().any(|(b, _)| b == id))
        .map(|(_, name)| name.clone())
        .collect();
    applied.removed = before
        .iter()
        .filter(|(id, _)| !after.iter().any(|(a, _)| a == id))
        .cloned()
        .collect();
    applied.hosts = after.len();
    applied.stopped = stopped;
    let own = strangers(&old).unwrap_or_default();
    applied.rescued = own.len();
    applied.changed = children != old_generated || !own.is_empty();
    if applied.changed {
        let parent = tree.parent_of(folder);
        if let Some(Node::Folder(f)) = tree.find_mut(folder) {
            f.children = children;
        }
        for node in own {
            tree.insert(parent, node);
        }
    }
    Some(applied)
}

/// Los nodos de una carpeta de inventario a partir de lo que ha dado su
/// fuente, y cuáles de sus equipos están parados.
fn build(
    folder: Uuid,
    inventory: &Inventory,
    harvest: &Harvest,
    favorites: &BTreeSet<Uuid>,
) -> (Vec<Node>, BTreeSet<Uuid>, usize) {
    let mut stopped = BTreeSet::new();
    // Primero, quién va: claves válidas y sin repetir, y como mucho
    // MAX_HOSTS.
    let mut keys = BTreeSet::new();
    let mut chosen: Vec<&Found> = vec![];
    let mut dropped = 0;
    for found in &harvest.hosts {
        let key = line(&found.key, MAX_KEY);
        if chosen.len() >= MAX_HOSTS
            || key.is_empty()
            || !valid_host(found.host.trim())
            || !keys.insert(key)
        {
            dropped += 1;
            continue;
        }
        if found.stopped && inventory.stopped == StoppedChoice::Hidden {
            continue;
        }
        chosen.push(found);
    }
    let mut root: Vec<Node> = vec![];
    for found in chosen {
        let key = line(&found.key, MAX_KEY);
        let id = session_id(folder, &key);
        let protocol = found.protocol;
        let key_path = line(&found.key_path, MAX_PATH);
        let mut tags = found.tags.clone();
        crate::tags::sanitize(&mut tags);
        let jump = found
            .jump
            .as_deref()
            .map(|jump| session_id(folder, &line(jump, MAX_KEY)))
            .filter(|jump| *jump != id);
        let mut notes: Vec<String> = found
            .facts
            .iter()
            .map(|fact| line(fact, MAX_FACT))
            .filter(|fact| !fact.is_empty())
            .take(8)
            .collect();
        notes.dedup();
        let name = match line(&found.name, MAX_NAME) {
            name if name.is_empty() => found.host.trim().to_string(),
            name => name,
        };
        let session = Session {
            id,
            name,
            protocol,
            host: found.host.trim().to_string(),
            port: if found.port == 0 {
                protocol.default_port()
            } else {
                found.port
            },
            username: line(&found.username, MAX_NAME),
            auth: if key_path.is_empty() {
                AuthMethod::Password
            } else {
                AuthMethod::Key
            },
            // La de la carpeta, salvo que el inventario diga su clave.
            inherit_auth: key_path.is_empty() && protocol.is_ssh(),
            key_path,
            inherit_jumps: jump.is_none(),
            jumps: jump.into_iter().collect(),
            tags,
            favorite: favorites.contains(&id),
            notes: notes.join(" · "),
            ..Default::default()
        };
        if found.stopped {
            stopped.insert(id);
        }
        // Su subcarpeta (creándola si hace falta).
        let mut place = &mut root;
        for group in found.groups.iter().take(MAX_DEPTH) {
            let group = line(group, MAX_NAME);
            if group.is_empty() {
                continue;
            }
            let gid = group_id(folder, &group);
            let current = place;
            let index = match current
                .iter()
                .position(|n| matches!(n, Node::Folder(f) if f.id == gid))
            {
                Some(index) => index,
                None => {
                    current.push(Node::Folder(Folder {
                        id: gid,
                        name: group,
                        defaults: Default::default(),
                        inventory: None,
                        children: vec![],
                    }));
                    current.len() - 1
                }
            };
            let Node::Folder(group_folder) = &mut current[index] else {
                unreachable!()
            };
            place = &mut group_folder.children;
        }
        place.push(Node::Session(session));
    }
    (root, stopped, dropped)
}

// ----------------------------------------------------------------------
// Preguntar a la fuente
// ----------------------------------------------------------------------

/// La orden que se lanza para una definición, tal como se enseña (vacía si
/// no se lanza ninguna, como al leer un fichero de Ansible).
pub fn describe_command(inventory: &Inventory) -> String {
    match inventory.kind {
        SourceKind::Ansible => {
            if ansible::needs_tool(inventory) {
                run::display("ansible-inventory", &ansible::args(inventory))
            } else {
                String::new()
            }
        }
        SourceKind::Aws | SourceKind::Azure | SourceKind::Gcloud => {
            match cloud::command(inventory) {
                Ok((program, args)) => run::display(program, &args),
                Err(e) => e,
            }
        }
        SourceKind::Proxmox => proxmox::RESOURCES.to_string(),
    }
}

/// Pregunta a una fuente de este equipo (Ansible o una nube). Tarda: se
/// llama en un hilo aparte. Proxmox va por SSH ([`proxmox::harvest`]).
pub fn harvest_local(inventory: &Inventory, tools: &Tools) -> Result<Harvest, Failure> {
    match inventory.kind {
        SourceKind::Ansible => ansible::harvest(inventory, tools),
        SourceKind::Aws | SourceKind::Azure | SourceKind::Gcloud => {
            cloud::harvest(inventory, tools)
        }
        SourceKind::Proxmox => Err(Failure::source(tr(
            "Las carpetas de Proxmox se actualizan por SSH desde la aplicación",
        ))),
    }
}

// ----------------------------------------------------------------------
// Lo que se recuerda en este equipo
// ----------------------------------------------------------------------

/// Cómo quedó la última actualización de una carpeta en este equipo.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderState {
    /// Última actualización buena (segundos Unix).
    #[serde(rename = "actualizada")]
    pub refreshed: Option<i64>,
    /// Último intento, bueno o malo.
    #[serde(rename = "intento")]
    pub attempted: Option<i64>,
    /// Por qué falló el último intento (`None`: salió bien).
    #[serde(rename = "fallo")]
    pub failure: Option<Failure>,
    /// Equipos que dio la última vez.
    #[serde(rename = "equipos")]
    pub hosts: usize,
    #[serde(rename = "descartados")]
    pub dropped: usize,
    #[serde(rename = "saltos_sin_usar")]
    pub unresolved_jumps: usize,
    /// Sus equipos parados (se enseñan tenues).
    #[serde(rename = "paradas")]
    pub stopped: BTreeSet<Uuid>,
    /// Huella de la definición con la que se actualizó bien por última vez.
    #[serde(rename = "fuente")]
    pub source: String,
}

/// Estado de las carpetas de inventario en este equipo (`inventarios.json`).
/// No se sincroniza ni entra en la copia: cada equipo pregunta a su fuente.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalState {
    #[serde(rename = "carpetas")]
    pub folders: BTreeMap<Uuid, FolderState>,
}

/// Nombre del fichero de la carpeta de datos.
pub const STATE_FILE: &str = "inventarios.json";

impl LocalState {
    pub fn file(dir: &Path) -> PathBuf {
        dir.join(STATE_FILE)
    }

    /// Lo guardado; nada si no hay fichero o no se entiende.
    pub fn load(dir: &Path) -> Self {
        Self::read(&Self::file(dir)).unwrap_or_default()
    }

    /// Lee el fichero. Si no existe no hay nada; si no se entiende es un error.
    pub fn read(file: &Path) -> anyhow::Result<Self> {
        match crate::sync::read_limited(file, 16 * 1024 * 1024) {
            Ok(data) => Ok(serde_json::from_slice(&data)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let data = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        crate::paths::write_private(&Self::file(dir), &data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(key: &str, host: &str) -> Found {
        Found {
            key: key.into(),
            name: key.into(),
            host: host.into(),
            ..Default::default()
        }
    }

    fn inventory_tree() -> (Tree, Uuid) {
        let mut tree = Tree::default();
        let parent = tree.add_folder(None, "Nube");
        let id = tree.add_folder(Some(parent), "AWS");
        if let Some(Node::Folder(f)) = tree.find_mut(id) {
            f.inventory = Some(Box::new(Inventory {
                kind: SourceKind::Aws,
                ..Default::default()
            }));
        }
        (tree, id)
    }

    #[test]
    fn identities_are_stable_and_sealed() {
        let folder = Uuid::new_v4();
        let other = Uuid::new_v4();
        let a = session_id(folder, "i-0abc");
        assert_eq!(a, session_id(folder, "i-0abc"));
        assert_ne!(a, session_id(folder, "i-0abd"));
        assert_ne!(a, session_id(other, "i-0abc"));
        assert_ne!(a, group_id(folder, "i-0abc"));
        assert!(is_generated(folder, a));
        assert!(is_generated(folder, group_id(folder, "web")));
        assert!(!is_generated(other, a));
        // Un identificador cualquiera no pasa por generado.
        for _ in 0..1000 {
            assert!(!is_generated(folder, Uuid::new_v4()));
        }
    }

    #[test]
    fn hosts_go_into_the_folder_with_stable_ids() {
        let (mut tree, folder) = inventory_tree();
        let mut web = found("i-1", "203.0.113.10");
        web.name = "web\n-1".into();
        web.tags = vec!["env=prod".into(), "a b".into()];
        web.facts = vec!["AWS EC2".into(), "i-1".into()];
        let mut db = found("i-2", "10.0.0.2");
        db.stopped = true;
        db.groups = vec!["datos".into(), "pg".into()];
        db.jump = Some("i-1".into());
        db.key_path = "~/.ssh/db".into();
        let harvest = Harvest {
            hosts: vec![
                web.clone(),
                db.clone(),
                found("i-1", "repetido"),
                found("i-3", "-oProxyCommand=evil"),
                found("", "sin-clave"),
            ],
            ..Default::default()
        };
        let applied = apply(&mut tree, folder, &harvest).unwrap();
        assert!(applied.changed);
        assert_eq!((applied.hosts, applied.dropped), (2, 3));
        assert_eq!(applied.added, ["web -1", "i-2"]);
        let web_id = session_id(folder, "i-1");
        let db_id = session_id(folder, "i-2");
        assert_eq!(applied.stopped, BTreeSet::from([db_id]));
        let s = tree.session(web_id).unwrap();
        assert_eq!(s.name, "web -1");
        assert_eq!((s.port, s.inherit_auth, s.inherit_jumps), (22, true, true));
        assert_eq!(s.tags, ["env=prod", "a-b"]);
        assert_eq!(s.notes, "AWS EC2 · i-1");
        let d = tree.session(db_id).unwrap();
        assert_eq!(d.jumps, [web_id]);
        assert!(!d.inherit_jumps && !d.inherit_auth && d.auth == AuthMethod::Key);
        // En sus subcarpetas, también generadas.
        let pg = tree.parent_of(db_id).unwrap();
        assert_eq!(pg, group_id(folder, "pg"));
        assert_eq!(tree.parent_of(pg), Some(group_id(folder, "datos")));
        assert!(origin(&tree, db_id).unwrap().generated);
        assert!(origin(&tree, pg).unwrap().generated);
        assert_eq!(
            origin(&tree, folder),
            Some(Origin {
                root: folder,
                generated: false
            })
        );
        assert!(is_closed(&tree, pg) && is_closed(&tree, folder));
        assert!(!is_closed(&tree, tree.parent_of(folder).unwrap()));

        // Lo mismo otra vez: nada cambia. Un favorito se conserva; el que
        // desaparece se dice.
        if let Some(Node::Session(s)) = tree.find_mut(web_id) {
            s.favorite = true;
        }
        let again = apply(&mut tree, folder, &harvest).unwrap();
        assert!(!again.changed && again.added.is_empty() && again.removed.is_empty());
        let only_web = Harvest {
            hosts: vec![web],
            ..Default::default()
        };
        let gone = apply(&mut tree, folder, &only_web).unwrap();
        assert_eq!(gone.removed, [(db_id, "i-2".to_string())]);
        assert!(tree.session(db_id).is_none() && tree.find(pg).is_none());
        assert!(tree.session(web_id).unwrap().favorite);

        // Las paradas, fuera si así se pide.
        if let Some(Node::Folder(f)) = tree.find_mut(folder) {
            f.inventory.as_mut().unwrap().stopped = StoppedChoice::Hidden;
        }
        let hidden = apply(&mut tree, folder, &harvest).unwrap();
        assert!(tree.session(db_id).is_none());
        // (Las que no se enseñan no cuentan como descartadas.)
        assert_eq!(hidden.dropped, 3);
        // Una carpeta que no es de inventario no se toca.
        let plain = tree.add_folder(None, "Normal");
        assert!(apply(&mut tree, plain, &harvest).is_none());
    }

    #[test]
    fn what_the_user_puts_inside_is_taken_out() {
        let (mut tree, folder) = inventory_tree();
        let harvest = Harvest {
            hosts: vec![found("i-1", "a.example.com")],
            ..Default::default()
        };
        apply(&mut tree, folder, &harvest).unwrap();
        let mine = Session {
            name: "mío".into(),
            host: "mio.example.com".into(),
            ..Default::default()
        };
        tree.upsert_session(Some(folder), mine.clone());
        assert!(!origin(&tree, mine.id).unwrap().generated);
        let Some(Node::Folder(f)) = tree.find(folder) else {
            panic!()
        };
        assert_eq!(strangers(f).unwrap().len(), 1);
        let parent = tree.parent_of(folder);
        assert_eq!(rescue(&mut tree), 1);
        assert_eq!(tree.parent_of(mine.id), parent);
        assert!(tree.session(session_id(folder, "i-1")).is_some());
        assert_eq!(rescue(&mut tree), 0);
        // También al actualizar.
        assert!(tree.move_node(mine.id, Some(folder)));
        let applied = apply(&mut tree, folder, &harvest).unwrap();
        assert_eq!(applied.rescued, 1);
        assert!(applied.changed);
        assert_eq!(tree.parent_of(mine.id), parent);
    }

    #[test]
    fn contents_survive_a_rebuilt_tree() {
        let (mut current, folder) = inventory_tree();
        apply(
            &mut current,
            folder,
            &Harvest {
                hosts: vec![found("i-1", "a.example.com")],
                ..Default::default()
            },
        )
        .unwrap();
        // Lo que reconstruye la sincronización: la carpeta sin lo generado.
        let mut rebuilt = current.clone();
        if let Some(Node::Folder(f)) = rebuilt.find_mut(folder) {
            f.children.clear();
            f.name = "AWS (renombrada en otro equipo)".into();
        }
        let mine = Session {
            name: "mío".into(),
            host: "mio".into(),
            ..Default::default()
        };
        rebuilt.upsert_session(Some(folder), mine.clone());
        keep_contents(&mut rebuilt, &current);
        assert!(rebuilt.session(session_id(folder, "i-1")).is_some());
        assert_eq!(rebuilt.parent_of(mine.id), Some(folder));
        let Some(Node::Folder(f)) = rebuilt.find(folder) else {
            panic!()
        };
        assert_eq!(f.name, "AWS (renombrada en otro equipo)");
        assert_eq!(f.children.len(), 2);
    }

    #[test]
    fn definitions_are_sanitized_and_fingerprinted() {
        let mut inventory = Inventory {
            kind: SourceKind::Aws,
            profile: "prod\n--debug".into(),
            every_minutes: 100_000,
            path: "/no/cuenta".into(),
            ..Default::default()
        };
        inventory.sanitize();
        assert_eq!(inventory.profile, "prod --debug");
        assert_eq!(inventory.every_minutes, MAX_MINUTES);
        let digest = inventory.source_digest();
        // Lo que no es de su fuente, o cada cuánto, no cuenta.
        let mut other = inventory.clone();
        other.path = "/otra".into();
        other.every_minutes = 5;
        assert_eq!(other.source_digest(), digest);
        other.region = "eu-west-1".into();
        assert_ne!(other.source_digest(), digest);
        // Se guarda en español y sin lo vacío.
        let json = serde_json::to_string(&Inventory::default()).unwrap();
        assert_eq!(
            json,
            r#"{"fuente":"ansible","agente_invitado":true,"direccion":"publica","paradas":"tenues","cada_minutos":0}"#
        );
        assert_eq!(
            serde_json::from_str::<Inventory>(r#"{"fuente":"proxmox"}"#)
                .unwrap()
                .kind,
            SourceKind::Proxmox
        );
    }

    #[test]
    fn hosts_and_login_errors() {
        for good in ["web-01.example.com", "10.0.0.1", "fe80::1%eth0", "a_b"] {
            assert!(valid_host(good), "{good}");
        }
        for bad in [
            "",
            "-oProxyCommand=x",
            "a b",
            "a\nb",
            "a;b",
            ".x",
            "{{ ip }}",
        ] {
            assert!(!valid_host(bad), "{bad}");
        }
        assert!(looks_like_login(
            "aws",
            "An error occurred (ExpiredToken) when calling the DescribeInstances operation"
        ));
        assert!(looks_like_login(
            "az",
            "ERROR: Please run 'az login' to setup account."
        ));
        assert!(looks_like_login(
            "gcloud",
            "ERROR: (gcloud.compute.instances.list) You do not currently have an active account selected."
        ));
        assert!(!looks_like_login("aws", "Invalid choice: 'ec3'"));
    }
}
