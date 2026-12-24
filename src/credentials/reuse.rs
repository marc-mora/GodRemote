//! Reutilizar las contraseñas que ya están guardadas en el baúl para otros
//! equipos o carpetas (`<id>/password`, `<id>/passphrase`, las que escribe
//! la ficha), no solo las credenciales con nombre:
//!
//! - [`candidates`]: cuáles se ofrecen, cada una con un nombre reconocible
//!   (el del equipo o la carpeta, `usuario@host`, la ruta en el árbol si hay
//!   nombres repetidos). Solo las contraseñas y passphrases propias de un
//!   equipo o de una carpeta que existen y las usan: nada de contraseñas
//!   maestras de KeePass, secretos TOTP, la del proxy de salida, la de la
//!   sincronización, las de las carpetas compartidas ni las credenciales
//!   (esas ya salen con su nombre). Un equipo que ya usa una credencial sale
//!   como tal, no aquí.
//! - [`convert`]: la de otro equipo pasa a ser una credencial con nombre que
//!   usan los dos; la copia propia del de origen se borra para que no haya
//!   dos que se desincronicen.
//! - [`copy`]: o el equipo nuevo se queda con su propia copia, independiente.
//!
//! ## El orden de [`convert`]
//!
//! El baúl (`vault.json`) y el árbol (`sessions.json`) son dos ficheros: no
//! se pueden escribir a la vez. Para que un fallo a mitad no deje al equipo
//! de origen sin contraseña:
//!
//! 1. Se crea la credencial: una sola escritura del baúl. La copia propia
//!    del de origen sigue ahí.
//! 2. El de origen pasa a usarla y se guarda el árbol. Si no se puede
//!    guardar, se deshace el cambio en memoria y se borra la credencial
//!    recién creada: todo queda como estaba.
//! 3. Solo entonces se borra la copia propia del de origen (otra escritura).
//!    Si esto falla, quedan dos copias iguales, pero el equipo ya usa la
//!    credencial: no se pierde nada (la sobrante se ve, y se borra, en el
//!    visor del baúl).
//!
//! Si la aplicación se cierra entre 1 y 2 queda una credencial sin usar y el
//! equipo sigue con su contraseña; entre 2 y 3, dos copias iguales.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::i18n::tr;
use crate::model::{AuthMethod, Node, Protocol, Session, Tree};
use crate::tags::{self, Query, Searchable};
use crate::vault::Vault;

/// Una contraseña (o passphrase) propia de otro equipo o carpeta, guardada
/// en el baúl, que se puede reutilizar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Nombre del secreto en el baúl (`<dueño>/password`).
    pub key: String,
    /// El equipo o la carpeta de la que es.
    pub owner: Uuid,
    pub folder: bool,
    /// Es la passphrase de una clave privada (si no, una contraseña).
    pub passphrase: bool,
    /// Cómo se nombra: el del equipo o la carpeta o, si hay otra con el
    /// mismo nombre, su ruta en el árbol.
    pub name: String,
    /// Ruta en el árbol («Producción / web-01»).
    pub path: String,
    /// `usuario@host` del equipo (vacío en las carpetas).
    pub target: String,
    /// Nombres de los equipos que heredan la autenticación de la carpeta.
    pub heirs: Vec<String>,
    /// Sus etiquetas, con las que le dan sus carpetas; en una carpeta,
    /// también las de los equipos que heredan de ella.
    pub tags: Vec<String>,
    /// Usuario con el que conecta (el de la credencial que se cree).
    pub username: String,
    /// Nombre propuesto para la credencial: el del equipo o la carpeta, sin
    /// repetir el de otra credencial.
    pub proposed: String,
    /// Es de una carpeta compartida o lo ha generado una de inventario: no
    /// se puede cambiar, así que solo se puede copiar.
    pub read_only: bool,
}

impl Candidate {
    /// `true` si encaja con lo buscado, con la regla de todos los buscadores
    /// ([`Query`]): por su nombre, su ruta, `usuario@host`, los equipos que
    /// heredan de ella o las etiquetas.
    pub fn matches(&self, query: &Query) -> bool {
        let named = [&self.name, &self.path, &self.target];
        let fields = named.into_iter().chain(&self.heirs);
        query.is_empty()
            || query.finds(&Searchable::new(
                fields.map(String::as_str),
                self.tags.iter().map(String::as_str),
            ))
    }
}

/// El dueño y el tipo de un secreto propio del baúl (`<id>/password` o
/// `<id>/passphrase`), si lo es. El identificador debe estar escrito como lo
/// escribe la ficha.
pub fn parse_own_key(key: &str) -> Option<(Uuid, bool)> {
    let (owner, what) = key.split_once('/')?;
    let passphrase = match what {
        "password" => false,
        "passphrase" => true,
        _ => return None,
    };
    let id = Uuid::parse_str(owner).ok()?;
    (id.to_string() == owner).then_some((id, passphrase))
}

/// El equipo se autentica con algo que puede salir del baúl o de una
/// credencial (con el agente, en Telnet o por el puerto serie, no).
fn takes_secret(session: &Session) -> bool {
    match session.protocol {
        Protocol::Rdp | Protocol::Vnc => true,
        Protocol::Ssh | Protocol::Sftp => session.auth != AuthMethod::Agent,
        Protocol::Ftp => !session.ftp.anonymous,
        Protocol::Telnet | Protocol::Serial => false,
    }
}

/// Lo que hace falta saber de un nodo del árbol, en un solo recorrido.
struct Info<'a> {
    folder: bool,
    path: String,
    display: String,
    target: String,
    username: String,
    /// Usa sus propios secretos del baúl (y no los de su carpeta, ni
    /// KeePass, ni Bitwarden, ni una credencial).
    own_secret: bool,
    /// La credencial con nombre que usa, si usa una.
    credential: Option<Uuid>,
    generated: bool,
    heirs: Vec<String>,
    /// Véase [`Candidate::tags`].
    tags: BTreeSet<&'a str>,
}

/// Recorre el árbol una vez: ruta, usuario heredado, carpeta de la que
/// heredaría la autenticación, carpeta de inventario y etiquetas de cada
/// nodo.
fn survey(tree: &Tree) -> BTreeMap<Uuid, Info<'_>> {
    struct Up<'a, 't> {
        path: &'a str,
        username: &'a str,
        /// Las etiquetas que dan las carpetas de encima.
        tags: &'a BTreeSet<&'t str>,
        /// Carpeta más cercana que define la autenticación.
        auth: Option<Uuid>,
        /// Carpeta de inventario más cercana.
        inventory: Option<Uuid>,
    }
    fn with<'t>(own: &'t [String], given: &BTreeSet<&'t str>) -> BTreeSet<&'t str> {
        let own = own.iter().map(String::as_str);
        own.chain(given.iter().copied()).collect()
    }
    fn walk<'t>(nodes: &'t [Node], up: &Up<'_, 't>, out: &mut BTreeMap<Uuid, Info<'t>>) {
        let join = |name: &str| {
            if up.path.is_empty() {
                name.to_string()
            } else {
                format!("{} / {name}", up.path)
            }
        };
        let generated = |id: Uuid| {
            up.inventory
                .is_some_and(|root| crate::inventory::is_generated(root, id))
        };
        for node in nodes {
            match node {
                Node::Session(s) => {
                    let tags = with(&s.tags, up.tags);
                    let inherits = s.inherit_auth && s.protocol.is_ssh() && up.auth.is_some();
                    if inherits && let Some(folder) = up.auth.and_then(|id| out.get_mut(&id)) {
                        folder.heirs.push(s.display_name());
                        folder.tags.extend(&tags);
                    }
                    let username = if s.username.trim().is_empty() {
                        up.username.to_string()
                    } else {
                        s.username.trim().to_string()
                    };
                    let target = if username.is_empty() {
                        s.host.trim().to_string()
                    } else {
                        format!("{username}@{}", s.host.trim())
                    };
                    out.insert(
                        s.id,
                        Info {
                            folder: false,
                            path: join(&s.display_name()),
                            display: s.display_name(),
                            target,
                            username,
                            own_secret: !inherits
                                && takes_secret(s)
                                && s.credential.is_none()
                                && s.keepass.is_none()
                                && s.bitwarden.is_none(),
                            credential: s.credential.filter(|_| !inherits),
                            generated: generated(s.id),
                            heirs: vec![],
                            tags,
                        },
                    );
                }
                Node::Folder(f) => {
                    let d = &f.defaults;
                    let path = join(&f.name);
                    let tags = with(&d.tags, up.tags);
                    let username = if d.username.trim().is_empty() {
                        up.username
                    } else {
                        d.username.trim()
                    };
                    out.insert(
                        f.id,
                        Info {
                            folder: true,
                            path: path.clone(),
                            display: f.name.clone(),
                            target: String::new(),
                            username: username.to_string(),
                            own_secret: matches!(
                                d.auth,
                                Some(AuthMethod::Password | AuthMethod::Key)
                            ) && d.credential.is_none()
                                && d.keepass.is_none()
                                && d.bitwarden.is_none(),
                            credential: d.credential,
                            generated: generated(f.id),
                            heirs: vec![],
                            tags: tags.clone(),
                        },
                    );
                    let below = Up {
                        path: &path,
                        username,
                        tags: &tags,
                        auth: if d.auth.is_some() {
                            Some(f.id)
                        } else {
                            up.auth
                        },
                        inventory: if f.inventory.is_some() {
                            Some(f.id)
                        } else {
                            up.inventory
                        },
                    };
                    walk(&f.children, &below, out);
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    let top = Up {
        path: "",
        username: "",
        tags: &BTreeSet::new(),
        auth: None,
        inventory: None,
    };
    walk(&tree.nodes, &top, &mut out);
    out
}

/// Un nombre de credencial libre a partir de `base`: él mismo o «base (2)»…
fn free_name(base: &str, taken: &BTreeSet<String>) -> String {
    let base: String = base
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(super::MAX_NAME - 5)
        .collect::<String>()
        .trim()
        .to_string();
    let base = if base.is_empty() {
        tr("Contraseña").to_string()
    } else {
        base
    };
    if !taken.contains(&base.to_lowercase()) {
        return base;
    }
    (2..)
        .map(|n| format!("{base} ({n})"))
        .find(|name| !taken.contains(&name.to_lowercase()))
        .unwrap_or(base)
}

/// Las contraseñas y passphrases propias de otros equipos y carpetas que se
/// pueden reutilizar, por orden de nombre. `exclude`: el equipo o la carpeta
/// de la ficha (lo suyo no es «de otro»). `shared`: el nodo es de una carpeta
/// compartida (véase [`crate::share::is_shared`]).
pub fn candidates(
    tree: &Tree,
    vault: &Vault,
    exclude: Option<Uuid>,
    shared: impl Fn(Uuid) -> bool,
) -> Vec<Candidate> {
    let survey = survey(tree);
    let taken: BTreeSet<String> = super::list(vault)
        .into_iter()
        .map(|c| c.name.to_lowercase())
        .collect();
    let mut out: Vec<Candidate> = vec![];
    for key in vault.keys() {
        let Some((owner, passphrase)) = parse_own_key(key) else {
            continue;
        };
        let Some(info) = survey.get(&owner) else {
            // (De un equipo o carpeta que ya no existe.)
            continue;
        };
        if Some(owner) == exclude || !info.own_secret {
            continue;
        }
        out.push(Candidate {
            key: key.to_string(),
            owner,
            folder: info.folder,
            passphrase,
            name: info.display.clone(),
            path: info.path.clone(),
            target: info.target.clone(),
            heirs: info.heirs.clone(),
            tags: tags::distinct(info.tags.iter().copied()),
            username: info.username.clone(),
            proposed: free_name(&info.display, &taken),
            read_only: info.generated || shared(owner),
        });
    }
    // Nombres repetidos: se distinguen por su ruta.
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for c in &out {
        *seen.entry(c.name.to_lowercase()).or_default() += 1;
    }
    for c in &mut out {
        if seen.get(&c.name.to_lowercase()).is_some_and(|n| *n > 1) {
            c.name = c.path.clone();
        }
    }
    out.sort_by(|a, b| {
        (a.name.to_lowercase(), a.passphrase, &a.key).cmp(&(
            b.name.to_lowercase(),
            b.passphrase,
            &b.key,
        ))
    });
    out
}

/// Las etiquetas por las que se encuentra cada credencial con nombre: las de
/// los equipos y carpetas que la usan (véase [`Candidate::tags`]).
pub fn credential_tags(tree: &Tree) -> BTreeMap<Uuid, Vec<String>> {
    let mut found: BTreeMap<Uuid, BTreeSet<&str>> = BTreeMap::new();
    let survey = survey(tree);
    for info in survey.values() {
        if let Some(credential) = info.credential {
            found.entry(credential).or_default().extend(&info.tags);
        }
    }
    found
        .into_iter()
        .map(|(credential, tags)| (credential, tags::distinct(tags)))
        .collect()
}

/// Copia del secreto de otro equipo, para que el nuevo guarde la suya
/// (independiente: cambiar una no cambia la otra).
pub fn copy(vault: &Vault, key: &str) -> Option<Zeroizing<String>> {
    parse_own_key(key)?;
    vault.get(key).map(|s| Zeroizing::new(s.to_string()))
}

/// Lo que ha quedado al convertir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Converted {
    /// La credencial: la nueva o la que el de origen ya usaba.
    pub credential: Uuid,
    /// El equipo o la carpeta de origen.
    pub owner: Uuid,
    pub folder: bool,
    /// Se ha creado ahora (si no, el de origen ya usaba esa credencial).
    pub created: bool,
    /// No se ha podido borrar la copia propia del de origen: quedan dos
    /// iguales (el de origen ya usa la credencial).
    pub leftover: bool,
}

/// La credencial que el dueño de `key` ya usa, si existe.
fn already(tree: &Tree, vault: &Vault, owner: Uuid) -> Option<(Uuid, bool)> {
    let (credential, folder) = match tree.find(owner)? {
        Node::Session(s) => (s.credential?, false),
        Node::Folder(f) => (f.defaults.credential?, true),
    };
    super::get(vault, credential).map(|_| (credential, folder))
}

/// Pone (o quita) la credencial al equipo o a la carpeta.
fn point(tree: &mut Tree, owner: Uuid, credential: Option<Uuid>) {
    match tree.find_mut(owner) {
        Some(Node::Session(s)) => s.credential = credential,
        Some(Node::Folder(f)) => f.defaults.credential = credential,
        None => {}
    }
}

/// Convierte la contraseña (o passphrase) propia de otro equipo o carpeta
/// (`key`) en una credencial con nombre que pasa a usar, con `name` y
/// `username`. `save` guarda el árbol. Véase el orden en la documentación
/// del módulo. Si el de origen ya usa una credencial (se ha elegido dos
/// veces la misma), se devuelve esa y no se crea otra.
pub fn convert(
    vault: &mut Vault,
    tree: &mut Tree,
    key: &str,
    name: &str,
    username: &str,
    shared: impl Fn(Uuid) -> bool,
    save: impl FnOnce(&Tree) -> Result<()>,
) -> Result<Converted> {
    let Some((owner, _)) = parse_own_key(key) else {
        bail!(
            "{}",
            tr("Eso no es la contraseña de un equipo o de una carpeta")
        );
    };
    if let Some((credential, folder)) = already(tree, vault, owner) {
        return Ok(Converted {
            credential,
            owner,
            folder,
            created: false,
            leftover: false,
        });
    }
    let Some(candidate) = candidates(tree, vault, None, shared)
        .into_iter()
        .find(|c| c.key == key)
    else {
        bail!(
            "{}",
            tr("Esa contraseña ya no está en el baúl o su equipo ya no la usa")
        );
    };
    if candidate.read_only {
        bail!(
            "{}",
            tr(
                "Es de una carpeta compartida o de inventario, que no se puede cambiar: solo se \
                 puede copiar su contraseña"
            )
        );
    }
    let Some(secret) = copy(vault, key) else {
        bail!("{}", tr("Esa contraseña ya no está en el baúl"));
    };
    // 1. La credencial, en una escritura (la copia propia sigue ahí).
    let credential = super::create(vault, name, username, &secret)?;
    // 2. El de origen la usa, y queda en el árbol guardado.
    point(tree, owner, Some(credential));
    if let Err(e) = save(tree) {
        point(tree, owner, None);
        let _ = super::delete(vault, credential);
        return Err(e.context(tr("No se pudo guardar el árbol de equipos")));
    }
    // 3. Ya no hace falta su copia propia.
    let leftover = vault.remove(key).is_err();
    Ok(Converted {
        credential,
        owner,
        folder: candidate.folder,
        created: true,
        leftover,
    })
}

#[cfg(test)]
mod tests;
