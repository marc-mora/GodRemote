//! Equipos a los que se ha conectado últimamente desde este equipo.
//!
//! Es estado de esta máquina (`recientes.json`): no forma parte del árbol,
//! no se sincroniza y no entra en la copia de seguridad. Guarda los diez
//! últimos, el más reciente primero y sin repetir: los equipos del árbol por
//! su identificador y las conexiones rápidas por su destino (nunca llevan
//! contraseña). También recuerda qué secciones de arriba del árbol están
//! plegadas.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::{AuthMethod, Protocol, Session};

/// Nombre del fichero de la carpeta de datos.
pub const FILE: &str = "recientes.json";
/// Cuántos se recuerdan.
pub const MAX_RECENTS: usize = 10;
const MAX_HOST: usize = 255;
const MAX_USER: usize = 120;
/// Secciones plegadas que se recuerdan (las vistas borradas en otro equipo
/// no deben acumularse sin fin).
const MAX_FOLDED: usize = 256;

/// El destino de una conexión rápida («usuario@host:puerto»), que no es un
/// equipo del árbol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickHost {
    #[serde(rename = "protocolo")]
    pub protocol: Protocol,
    pub host: String,
    #[serde(rename = "puerto")]
    pub port: u16,
    #[serde(default, rename = "usuario")]
    pub username: String,
}

/// Texto de una línea, sin espacios ni caracteres de control, recortado.
fn token(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .take(max)
        .collect()
}

impl QuickHost {
    /// El destino de una sesión que no está en el árbol; `None` si no es de
    /// las que se pueden volver a abrir con solo eso (puerto serie, sin
    /// dirección) o si es una conexión temporal, que no deja rastro (véase
    /// [`crate::temporary`]).
    pub fn of(session: &Session) -> Option<Self> {
        if session.temporary {
            return None;
        }
        let quick = Self {
            protocol: session.protocol,
            host: token(&session.host, MAX_HOST),
            port: session.port,
            username: token(&session.username, MAX_USER),
        };
        quick.is_valid().then_some(quick)
    }

    fn is_valid(&self) -> bool {
        self.protocol.uses_network()
            && !self.host.is_empty()
            && self.port != 0
            && self.host == token(&self.host, MAX_HOST)
            && self.username == token(&self.username, MAX_USER)
    }

    /// La sesión con la que volver a conectar: como la de la conexión
    /// rápida, con identificador nuevo (no es del árbol ni tiene secretos).
    pub fn session(&self) -> Session {
        Session {
            protocol: self.protocol,
            host: self.host.clone(),
            port: self.port,
            username: self.username.clone(),
            auth: AuthMethod::Password,
            ..Default::default()
        }
    }

    /// Como se enseña: «usuario@host:puerto» (una IPv6, entre corchetes,
    /// como se escribe en la conexión rápida).
    pub fn target(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.username.is_empty() {
            format!("{host}:{}", self.port)
        } else {
            format!("{}@{host}:{}", self.username, self.port)
        }
    }

    /// El mismo destino, aunque cambien las mayúsculas del nombre.
    fn same(&self, other: &QuickHost) -> bool {
        self.protocol == other.protocol
            && self.port == other.port
            && self.username == other.username
            && self.host.eq_ignore_ascii_case(&other.host)
    }
}

/// Una conexión reciente.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Recent {
    /// Un equipo del árbol.
    #[serde(rename = "equipo")]
    Host(Uuid),
    /// Una conexión rápida.
    #[serde(rename = "rapida")]
    Quick(QuickHost),
}

impl Recent {
    fn same(&self, other: &Recent) -> bool {
        match (self, other) {
            (Recent::Host(a), Recent::Host(b)) => a == b,
            (Recent::Quick(a), Recent::Quick(b)) => a.same(b),
            _ => false,
        }
    }
}

/// Lo que este equipo recuerda de la parte de arriba del árbol.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recents {
    /// Las últimas conexiones, la más reciente primero.
    #[serde(rename = "recientes")]
    pub entries: Vec<Recent>,
    /// Secciones que el usuario ha dejado en un estado distinto del de
    /// fábrica: «favoritos», «recientes» o el identificador de una vista.
    #[serde(rename = "secciones_cambiadas")]
    pub toggled: BTreeSet<String>,
}

impl Recents {
    pub fn file(dir: &Path) -> PathBuf {
        dir.join(FILE)
    }

    /// Lo guardado; nada si el fichero no existe o no se entiende (no es
    /// más que una comodidad).
    pub fn load(path: &Path) -> Self {
        let mut recents: Self = std::fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        recents.sanitize();
        recents
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let data = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        crate::paths::write_private(path, &data)
    }

    /// Sin repetidos, sin destinos imposibles y con el tope de siempre.
    fn sanitize(&mut self) {
        let mut kept: Vec<Recent> = vec![];
        for entry in std::mem::take(&mut self.entries) {
            let valid = match &entry {
                Recent::Host(_) => true,
                Recent::Quick(quick) => quick.is_valid(),
            };
            if valid && !kept.iter().any(|known| known.same(&entry)) {
                kept.push(entry);
            }
        }
        kept.truncate(MAX_RECENTS);
        self.entries = kept;
        if self.toggled.len() > MAX_FOLDED || self.toggled.iter().any(|key| key.len() > 64) {
            self.toggled.clear();
        }
    }

    /// Anota una conexión: pasa a ser la primera, sin repetirse, y se
    /// olvidan las que no caben. Devuelve si algo ha cambiado.
    pub fn note(&mut self, entry: Recent) -> bool {
        if self.entries.first().is_some_and(|first| *first == entry) {
            return false;
        }
        self.entries.retain(|known| !known.same(&entry));
        self.entries.insert(0, entry);
        self.entries.truncate(MAX_RECENTS);
        true
    }

    /// Olvida los equipos del árbol que ya no existen. Devuelve si había
    /// alguno.
    pub fn prune(&mut self, exists: impl Fn(Uuid) -> bool) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| match entry {
            Recent::Host(id) => exists(*id),
            Recent::Quick(_) => true,
        });
        self.entries.len() != before
    }

    /// Olvida estos equipos (se han borrado del árbol).
    pub fn forget(&mut self, ids: &[Uuid]) -> bool {
        self.prune(|id| !ids.contains(&id))
    }

    /// Quita una entrada de la lista.
    pub fn remove(&mut self, entry: &Recent) -> bool {
        let before = self.entries.len();
        self.entries.retain(|known| !known.same(entry));
        self.entries.len() != before
    }

    pub fn clear(&mut self) -> bool {
        let had = !self.entries.is_empty();
        self.entries.clear();
        had
    }

    /// Si una sección está abierta, sabiendo cómo viene de fábrica.
    pub fn is_open(&self, section: &str, default_open: bool) -> bool {
        default_open != self.toggled.contains(section)
    }

    /// Anota cómo ha quedado una sección. Devuelve si ha cambiado.
    pub fn set_open(&mut self, section: &str, open: bool, default_open: bool) -> bool {
        if open == default_open {
            self.toggled.remove(section)
        } else if self.toggled.len() < MAX_FOLDED {
            self.toggled.insert(section.to_string())
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quick(host: &str, user: &str) -> Recent {
        Recent::Quick(QuickHost {
            protocol: Protocol::Ssh,
            host: host.into(),
            port: 22,
            username: user.into(),
        })
    }

    #[test]
    fn most_recent_first_without_repeats_and_capped() {
        let mut recents = Recents::default();
        let ids: Vec<Uuid> = (0..15).map(|_| Uuid::new_v4()).collect();
        for id in &ids[..3] {
            assert!(recents.note(Recent::Host(*id)));
        }
        assert_eq!(
            recents.entries,
            [
                Recent::Host(ids[2]),
                Recent::Host(ids[1]),
                Recent::Host(ids[0])
            ]
        );
        // Volver a conectar a uno lo sube, sin repetirlo.
        assert!(recents.note(Recent::Host(ids[0])));
        assert_eq!(
            recents.entries,
            [
                Recent::Host(ids[0]),
                Recent::Host(ids[2]),
                Recent::Host(ids[1])
            ]
        );
        // Al que ya es el primero no le pasa nada (ni se reescribe el fichero).
        assert!(!recents.note(Recent::Host(ids[0])));
        // Solo caben diez: salen los más antiguos.
        for id in &ids[3..] {
            recents.note(Recent::Host(*id));
        }
        assert_eq!(recents.entries.len(), MAX_RECENTS);
        assert_eq!(recents.entries[0], Recent::Host(ids[14]));
        assert_eq!(recents.entries[9], Recent::Host(ids[5]));
        assert!(!recents.entries.contains(&Recent::Host(ids[0])));
    }

    #[test]
    fn quick_connections_are_remembered_by_their_target() {
        let mut recents = Recents::default();
        let id = Uuid::new_v4();
        recents.note(quick("srv.example.org", "ana"));
        recents.note(Recent::Host(id));
        // El mismo destino (aunque cambien las mayúsculas del nombre) no se
        // repite; otro usuario u otro puerto son otro destino.
        assert!(recents.note(quick("SRV.example.org", "ana")));
        assert_eq!(recents.entries.len(), 2);
        assert_eq!(recents.entries[0], quick("SRV.example.org", "ana"));
        recents.note(quick("srv.example.org", "root"));
        assert_eq!(recents.entries.len(), 3);

        // De una sesión de conexión rápida solo se guarda el destino.
        let session = Session {
            protocol: Protocol::Vnc,
            host: " pc-oficina\n".into(),
            port: 5901,
            notes: "no se guarda".into(),
            ..Default::default()
        };
        let target = QuickHost::of(&session).unwrap();
        assert_eq!((target.host.as_str(), target.port), ("pc-oficina", 5901));
        assert_eq!(target.target(), "pc-oficina:5901");
        let Recent::Quick(ana) = quick("srv", "ana") else {
            unreachable!()
        };
        assert_eq!(ana.target(), "ana@srv:22");
        let Recent::Quick(v6) = quick("fe80::1", "ana") else {
            unreachable!()
        };
        assert_eq!(v6.target(), "ana@[fe80::1]:22");
        let again = target.session();
        assert_eq!(
            (again.protocol, again.host.as_str(), again.port),
            (Protocol::Vnc, "pc-oficina", 5901)
        );
        assert!(again.notes.is_empty() && again.id != session.id);
        // Un puerto serie o una sesión sin dirección no se pueden reabrir así.
        let serial = Session {
            protocol: Protocol::Serial,
            host: "x".into(),
            ..Default::default()
        };
        assert!(QuickHost::of(&serial).is_none());
        assert!(QuickHost::of(&Session::default()).is_none());
    }

    #[test]
    fn deleted_hosts_leave_no_dangling_entries() {
        let mut recents = Recents::default();
        let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        for id in [a, b, c] {
            recents.note(Recent::Host(id));
        }
        recents.note(quick("suelto", "u"));
        // Se borra una carpeta con dos de ellos.
        assert!(recents.forget(&[a, c]));
        assert_eq!(recents.entries, [quick("suelto", "u"), Recent::Host(b)]);
        assert!(!recents.forget(&[a, c]));
        // Los que desaparecen del árbol por otro camino (sincronización…).
        assert!(recents.prune(|_| false));
        assert_eq!(recents.entries, [quick("suelto", "u")]);
        assert!(!recents.prune(|_| false));
        assert!(recents.remove(&quick("SUELTO", "u")));
        assert!(!recents.clear());
        recents.note(Recent::Host(a));
        assert!(recents.clear() && recents.entries.is_empty());
    }

    #[test]
    fn the_file_is_local_small_and_forgiving() {
        let dir = tempfile::tempdir().unwrap();
        let path = Recents::file(dir.path());
        assert!(path.ends_with("recientes.json"));
        assert_eq!(Recents::load(&path), Recents::default());

        let mut recents = Recents::default();
        let id = Uuid::new_v4();
        recents.note(Recent::Host(id));
        recents.note(quick("srv", "ana"));
        assert!(recents.set_open("recientes", false, true));
        recents.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("\"rapida\"") && text.contains("\"equipo\""),
            "{text}"
        );
        assert_eq!(Recents::load(&path), recents);

        // Un fichero tocado a mano: repetidos, de más y destinos imposibles.
        let mut entries: Vec<serde_json::Value> = (0..40)
            .map(|_| serde_json::json!({ "equipo": Uuid::new_v4() }))
            .collect();
        entries.insert(0, serde_json::json!({ "equipo": id }));
        entries.insert(1, serde_json::json!({ "equipo": id }));
        entries.insert(
            2,
            serde_json::json!({"rapida": {"protocolo": "Ssh", "host": "a b\nc", "puerto": 22}}),
        );
        entries.insert(
            3,
            serde_json::json!({"rapida": {"protocolo": "Serial", "host": "x", "puerto": 1}}),
        );
        entries.insert(
            4,
            serde_json::json!({"rapida": {"protocolo": "Rdp", "host": "win", "puerto": 3389}}),
        );
        std::fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({ "recientes": entries, "otra_cosa": 1 }))
                .unwrap(),
        )
        .unwrap();
        let loaded = Recents::load(&path);
        assert_eq!(loaded.entries.len(), MAX_RECENTS);
        assert_eq!(loaded.entries[0], Recent::Host(id));
        assert!(matches!(&loaded.entries[1], Recent::Quick(q) if q.host == "win"));
        assert!(matches!(loaded.entries[2], Recent::Host(other) if other != id));

        // Si no se entiende, se empieza de cero sin protestar.
        std::fs::write(&path, "no es json").unwrap();
        assert_eq!(Recents::load(&path), Recents::default());
    }

    #[test]
    fn folded_sections_are_remembered() {
        let mut recents = Recents::default();
        // De fábrica: favoritos y recientes abiertas, las vistas plegadas.
        assert!(recents.is_open("favoritos", true));
        assert!(!recents.is_open("una-vista", false));
        assert!(recents.set_open("favoritos", false, true));
        assert!(!recents.set_open("favoritos", false, true));
        assert!(recents.set_open("una-vista", true, false));
        assert!(!recents.is_open("favoritos", true));
        assert!(recents.is_open("una-vista", false));
        // Al volver a como venía no queda nada que guardar.
        assert!(recents.set_open("favoritos", true, true));
        assert!(recents.set_open("una-vista", false, false));
        assert!(recents.toggled.is_empty());
    }
}
