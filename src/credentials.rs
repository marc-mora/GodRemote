//! Credenciales guardadas del baúl: una contraseña (o passphrase) con
//! nombre («Administrador del dominio», «root producción») y, si se quiere,
//! su usuario, que varios equipos y carpetas usan a la vez.
//!
//! Todo va cifrado en el baúl, como cuatro secretos más:
//!
//! - `credencial/<id>/nombre`
//! - `credencial/<id>/usuario` (si lo tiene)
//! - `credencial/<id>/secreto`
//! - `credencial/<id>/clave`
//!
//! Hay dos clases de credencial, según lo que guarde:
//!
//! - una **contraseña** (o passphrase): solo `secreto`, como siempre;
//! - una **clave privada pegada**: el texto de la clave en `clave` y, si la
//!   lleva, su passphrase en `secreto`. El equipo la elige en
//!   [`crate::model::Session::key_credential`] y al conectar la clave sale
//!   del baúl en memoria, sin pasar nunca por el disco.
//!
//! Un baúl de antes solo tiene credenciales de la primera clase y se lee sin
//! tocarlo: lo que distingue a una de otra es tener o no `clave`.
//!
//! El equipo (o la carpeta que define la autenticación) guarda solo el
//! identificador ([`crate::model::Session::credential`]); al conectar, su
//! contraseña es la de la credencial ([`crate::model::Session::password_key`]),
//! de modo que cambiarla la cambia en todos los que la usan. La
//! sincronización lleva el baúl entero, con las credenciales; las carpetas
//! compartidas no llevan la referencia (véase [`crate::share`]).
//!
//! Las contraseñas propias que ya hay guardadas en otros equipos se pueden
//! elegir también, y convertir en credencial con nombre (véase [`reuse`]).

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::i18n::tr;
use crate::model::{Node, Tree};
use crate::vault::Vault;

pub mod reuse;

/// Comienzo de los secretos de las credenciales en el baúl.
pub const PREFIX: &str = "credencial/";
const NAME: &str = "nombre";
const USER: &str = "usuario";
const SECRET: &str = "secreto";
const KEY: &str = "clave";

/// Largo máximo del nombre y del usuario.
pub const MAX_NAME: usize = 100;

/// Una credencial guardada (sin sus secretos, que se piden aparte).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credential {
    pub id: Uuid,
    pub name: String,
    /// Vacío si no tiene.
    pub username: String,
    /// Guarda el texto de una clave privada pegada (y en `secreto`, si la
    /// lleva, su passphrase).
    pub private_key: bool,
}

fn key(id: Uuid, field: &str) -> String {
    format!("{PREFIX}{id}/{field}")
}

/// Nombre en el baúl del secreto de una credencial (la contraseña o, en una
/// de clave pegada, su passphrase).
pub fn secret_key(id: Uuid) -> String {
    key(id, SECRET)
}

/// Nombre en el baúl del texto de la clave privada de una credencial.
pub fn private_key_key(id: Uuid) -> String {
    key(id, KEY)
}

/// La credencial y el dato de un nombre de secreto del baúl, si es de una.
pub fn parse_key(key: &str) -> Option<(Uuid, &str)> {
    let (id, field) = key.strip_prefix(PREFIX)?.split_once('/')?;
    Some((Uuid::parse_str(id).ok()?, field))
}

/// Las credenciales del baúl, por orden de nombre.
pub fn list(vault: &Vault) -> Vec<Credential> {
    let mut ids: Vec<Uuid> = vault
        .keys()
        .filter_map(parse_key)
        .map(|(id, _)| id)
        .collect();
    ids.dedup();
    let mut out: Vec<Credential> = ids.into_iter().filter_map(|id| get(vault, id)).collect();
    out.sort_by_key(|c| (c.name.to_lowercase(), c.id));
    out
}

/// Las credenciales que guardan una clave privada pegada.
pub fn keys(vault: &Vault) -> Vec<Credential> {
    let mut out = list(vault);
    out.retain(|c| c.private_key);
    out
}

/// Una credencial, si existe: tiene secreto (una contraseña) o clave (una
/// clave privada pegada, que puede no llevar passphrase).
pub fn get(vault: &Vault, id: Uuid) -> Option<Credential> {
    let private_key = vault.contains(&private_key_key(id));
    if !private_key && vault.get(&secret_key(id)).is_none() {
        return None;
    }
    Some(Credential {
        id,
        name: vault
            .get(&key(id, NAME))
            .filter(|name| !name.trim().is_empty())
            .map(str::to_string)
            // (Sin nombre, que no debería pasar: algo que se pueda elegir.)
            .unwrap_or_else(|| id.to_string()),
        username: vault.get(&key(id, USER)).unwrap_or_default().to_string(),
        private_key,
    })
}

/// El secreto de una credencial.
pub fn secret(vault: &Vault, id: Uuid) -> Option<&str> {
    vault.get(&secret_key(id))
}

/// El texto de la clave privada de una credencial, si guarda una.
pub fn private_key(vault: &Vault, id: Uuid) -> Option<&str> {
    vault.get(&private_key_key(id))
}

/// `true` si la credencial tiene contraseña (o passphrase) guardada: una
/// clave pegada puede no llevarla.
pub fn has_secret(vault: &Vault, id: Uuid) -> bool {
    vault.contains(&secret_key(id))
}

/// Nombre limpio (una línea, acotado) o error si no vale.
fn clean_name(vault: &Vault, name: &str, except: Option<Uuid>) -> Result<String> {
    let name: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_NAME)
        .collect::<String>()
        .trim()
        .to_string();
    if name.is_empty() {
        bail!("{}", tr("La credencial necesita un nombre"));
    }
    let taken = list(vault)
        .iter()
        .any(|c| Some(c.id) != except && c.name.to_lowercase() == name.to_lowercase());
    if taken {
        bail!("{}", tr("Ya hay una credencial con ese nombre"));
    }
    Ok(name)
}

fn clean_user(username: &str) -> String {
    username
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Crea una credencial. El secreto no puede estar vacío.
pub fn create(vault: &mut Vault, name: &str, username: &str, secret: &str) -> Result<Uuid> {
    let name = clean_name(vault, name, None)?;
    if secret.is_empty() {
        bail!(
            "{}",
            tr("La contraseña de la credencial no puede estar vacía")
        );
    }
    let id = Uuid::new_v4();
    let mut set = BTreeMap::new();
    set.insert(key(id, NAME), name);
    let username = clean_user(username);
    if !username.is_empty() {
        set.insert(key(id, USER), username);
    }
    set.insert(key(id, SECRET), secret.to_string());
    let result = vault.apply(&set, &[]);
    for value in set.values_mut() {
        zeroize::Zeroize::zeroize(value);
    }
    result?;
    Ok(id)
}

/// Crea una credencial con una clave privada pegada. Comprueba que el texto
/// es de verdad una clave privada y, si está cifrada, que la passphrase la
/// abre; la passphrase se guarda con ella (vacía: no lleva).
pub fn create_key(
    vault: &mut Vault,
    name: &str,
    key_text: &str,
    passphrase: &str,
) -> Result<(Uuid, crate::keys::PastedKey)> {
    let name = clean_name(vault, name, None)?;
    let info = crate::keys::inspect_text(key_text)?;
    crate::keys::check_passphrase(key_text, passphrase)?;
    let id = Uuid::new_v4();
    let mut set = BTreeMap::new();
    set.insert(key(id, NAME), name);
    set.insert(key(id, KEY), key_text.to_string());
    if !passphrase.is_empty() {
        set.insert(key(id, SECRET), passphrase.to_string());
    }
    let result = vault.apply(&set, &[]);
    for value in set.values_mut() {
        zeroize::Zeroize::zeroize(value);
    }
    result?;
    Ok((id, info))
}

/// Cambios de una credencial: lo que sea `Some` se cambia.
#[derive(Default)]
pub struct Change<'a> {
    pub name: Option<&'a str>,
    pub username: Option<&'a str>,
    pub secret: Option<&'a str>,
    /// Texto de la clave privada pegada (solo en las credenciales que ya
    /// guardan una).
    pub private_key: Option<&'a str>,
    /// Quitar la passphrase guardada (una clave pegada puede no tenerla).
    pub forget_secret: bool,
}

/// Cambia el nombre, el usuario, el secreto o la clave de una credencial.
pub fn update(vault: &mut Vault, id: Uuid, change: Change<'_>) -> Result<()> {
    let Some(current) = get(vault, id) else {
        bail!("{}", tr("La credencial ya no está en el baúl"));
    };
    let mut set = BTreeMap::new();
    let mut remove = vec![];
    if let Some(name) = change.name {
        set.insert(key(id, NAME), clean_name(vault, name, Some(id))?);
    }
    if let Some(username) = change.username {
        let username = clean_user(username);
        if username.is_empty() {
            remove.push(key(id, USER));
        } else {
            set.insert(key(id, USER), username);
        }
    }
    if let Some(text) = change.private_key {
        if !current.private_key {
            bail!("{}", tr("Esta credencial no guarda una clave privada"));
        }
        crate::keys::inspect_text(text)?;
        set.insert(key(id, KEY), text.to_string());
    }
    // La passphrase ha de abrir la clave que queda (la nueva o la que había).
    if let Some(secret) = change.secret {
        if secret.is_empty() {
            bail!(
                "{}",
                tr("La contraseña de la credencial no puede estar vacía")
            );
        }
        if current.private_key {
            let text = change
                .private_key
                .map(str::to_string)
                .or_else(|| private_key(vault, id).map(str::to_string))
                .unwrap_or_default();
            crate::keys::check_passphrase(&text, secret)?;
        }
        set.insert(key(id, SECRET), secret.to_string());
    } else if let Some(text) = change.private_key {
        // Clave nueva sin tocar la passphrase: la que hay tiene que abrirla.
        let stored = secret(vault, id).unwrap_or_default().to_string();
        crate::keys::check_passphrase(text, &stored)?;
    }
    if change.forget_secret {
        if !current.private_key {
            bail!(
                "{}",
                tr("La contraseña de la credencial no puede estar vacía")
            );
        }
        let text = change
            .private_key
            .map(str::to_string)
            .or_else(|| private_key(vault, id).map(str::to_string))
            .unwrap_or_default();
        crate::keys::check_passphrase(&text, "")?;
        set.remove(&key(id, SECRET));
        remove.push(key(id, SECRET));
    }
    let result = vault.apply(&set, &remove);
    for value in set.values_mut() {
        zeroize::Zeroize::zeroize(value);
    }
    result
}

/// Borra una credencial del baúl. Los equipos que la usaban se quedan sin
/// ella: véase [`forget_references`].
pub fn delete(vault: &mut Vault, id: Uuid) -> Result<()> {
    vault.remove_prefix(&format!("{PREFIX}{id}/"))
}

/// Quién usa una credencial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: Uuid,
    /// Ruta en el árbol («Producción / web-01»).
    pub path: String,
    /// Es una carpeta (la da a los equipos que heredan su autenticación).
    pub folder: bool,
}

/// Los equipos y las carpetas que usan una credencial (como contraseña o
/// como clave privada pegada).
pub fn users(tree: &Tree, id: Uuid) -> Vec<User> {
    let sessions = tree.session_paths();
    let folders = tree.folder_paths();
    let mut out = vec![];
    fn walk(nodes: &[Node], id: Uuid, found: &mut Vec<(Uuid, bool)>) {
        for node in nodes {
            match node {
                Node::Session(s) if s.credential == Some(id) || s.key_credential == Some(id) => {
                    found.push((s.id, false))
                }
                Node::Session(_) => {}
                Node::Folder(f) => {
                    if f.defaults.credential == Some(id) {
                        found.push((f.id, true));
                    }
                    walk(&f.children, id, found);
                }
            }
        }
    }
    let mut found = vec![];
    walk(&tree.nodes, id, &mut found);
    for (node, folder) in found {
        let paths = if folder { &folders } else { &sessions };
        let path = paths
            .iter()
            .find(|(pid, _)| *pid == node)
            .map(|(_, path)| path.clone())
            .unwrap_or_else(|| node.to_string());
        out.push(User {
            id: node,
            path,
            folder,
        });
    }
    out.sort_by(|a, b| (a.folder, &a.path).cmp(&(b.folder, &b.path)));
    out
}

/// Quita una credencial (borrada) de los equipos y carpetas que la usaban:
/// vuelven a «Baúl o preguntar». Devuelve cuántos había.
pub fn forget_references(tree: &mut Tree, id: Uuid) -> usize {
    fn walk(nodes: &mut [Node], id: Uuid) -> usize {
        let mut n = 0;
        for node in nodes {
            match node {
                Node::Session(s) if s.credential == Some(id) || s.key_credential == Some(id) => {
                    if s.credential == Some(id) {
                        s.credential = None;
                    }
                    if s.key_credential == Some(id) {
                        s.key_credential = None;
                    }
                    n += 1;
                }
                Node::Session(_) => {}
                Node::Folder(f) => {
                    if f.defaults.credential == Some(id) {
                        f.defaults.credential = None;
                        n += 1;
                    }
                    n += walk(&mut f.children, id);
                }
            }
        }
        n
    }
    walk(&mut tree.nodes, id)
}

/// El usuario de la credencial, si el equipo no tiene el suyo y la
/// credencial sí. Con el baúl abierto; si no, no se toca.
pub fn fill_username(session: &mut crate::model::Session, vault: Option<&Vault>) {
    let (Some(id), Some(vault)) = (session.credential, vault) else {
        return;
    };
    if !session.username.trim().is_empty() {
        return;
    }
    if let Some(credential) = get(vault, id).filter(|c| !c.username.is_empty()) {
        session.username = credential.username;
    }
}

/// El equipo usa una credencial guardada, no tiene usuario y el de la
/// credencial no se ha podido leer (el baúl está bloqueado): se pregunta.
/// Devuelve el equipo con el usuario contestado, o `None` si no hacía falta
/// preguntar (o no se ha contestado).
pub async fn ask_username(
    session: &crate::model::Session,
    prompter: &crate::ssh::Prompter,
) -> Option<crate::model::Session> {
    if session.credential.is_none() || !session.username.trim().is_empty() {
        return None;
    }
    let message = crate::trf!(
        "Usuario para {host} (lo pone la credencial guardada del baúl, que no se puede leer)",
        host = session.host.trim()
    );
    let answer = prompter
        .secret(tr("Usuario"), &message, true, false)
        .await?;
    let mut session = session.clone();
    session.username = answer.value.trim().to_string();
    Some(session)
}

/// Copia del secreto que se borra de la memoria al soltarla.
pub fn secret_copy(vault: &Vault, id: Uuid) -> Option<Zeroizing<String>> {
    secret(vault, id).map(|s| Zeroizing::new(s.to_string()))
}

/// Copia del texto de la clave privada, que se borra de la memoria al
/// soltarla. Así sale del baúl al conectar: nunca a un fichero.
pub fn private_key_copy(vault: &Vault, id: Uuid) -> Option<Zeroizing<String>> {
    private_key(vault, id).map(|s| Zeroizing::new(s.to_string()))
}

#[cfg(test)]
mod tests;
