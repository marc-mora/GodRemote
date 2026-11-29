//! Marcadores del explorador SFTP: carpetas a las que se vuelve a menudo.
//!
//! Los del panel remoto son de cada equipo y se guardan con él
//! ([`crate::model::Session::bookmarks`]): viajan con la sincronización y con
//! las carpetas compartidas. Los del panel local son de esta máquina y van en
//! sus ajustes ([`crate::theme::Settings::local_bookmarks`]), que no se
//! sincronizan. Como pueden llegar de otro equipo o de un compañero, se
//! acotan siempre con [`sanitize`] al leerlos: pocos, rutas de una línea y de
//! longitud razonable, nombres cortos.

use serde::{Deserialize, Serialize};

/// Marcadores que puede tener un equipo (o el panel local).
pub const MAX_BOOKMARKS: usize = 40;
/// Caracteres de la ruta de un marcador. Una ruta más larga no se recorta
/// (sería otra carpeta): se descarta.
pub const MAX_PATH_LEN: usize = 1024;
/// Caracteres del nombre de un marcador.
pub const MAX_NAME_LEN: usize = 60;

/// Una carpeta marcada.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bookmark {
    /// Ruta de la carpeta (remota, POSIX, o de este equipo).
    #[serde(rename = "ruta")]
    pub path: String,
    /// Nombre que le ha puesto el usuario; vacío, se enseña la ruta.
    #[serde(rename = "nombre", skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl Bookmark {
    /// Lo que se enseña en el menú: el nombre o, si no tiene, la ruta.
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.path
        } else {
            &self.name
        }
    }
}

/// Caracteres que no se guardan: los de control (saltos de línea incluidos)
/// y los que cambian el sentido de la escritura, que harían que una ruta se
/// viese distinta de lo que es.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Ruta tal como se guarda; `None` si no vale como marcador.
pub fn clean_path(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty() || path.chars().any(hidden) || path.chars().count() > MAX_PATH_LEN {
        return None;
    }
    Some(path.to_string())
}

/// Nombre tal como se guarda: de una línea, sin espacios de sobra y corto.
pub fn clean_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if hidden(c) { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    clean
        .chars()
        .take(MAX_NAME_LEN)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Deja una lista como se guarda: rutas válidas y sin repetir, nombres
/// limpios y como mucho [`MAX_BOOKMARKS`]. Vale también para lo que llega
/// de fuera (la sincronización, una carpeta compartida, un fichero editado a
/// mano).
pub fn sanitize(list: &mut Vec<Bookmark>) {
    let mut seen = std::collections::BTreeSet::new();
    let clean: Vec<Bookmark> = list
        .iter()
        .filter_map(|b| {
            let path = clean_path(&b.path)?;
            seen.insert(path.clone()).then(|| Bookmark {
                path,
                name: clean_name(&b.name),
            })
        })
        .take(MAX_BOOKMARKS)
        .collect();
    if clean != *list {
        *list = clean;
    }
}

/// Posición del marcador de una carpeta.
pub fn position(list: &[Bookmark], path: &str) -> Option<usize> {
    let path = path.trim();
    list.iter().position(|b| b.path == path)
}

/// Marca una carpeta (o le cambia el nombre si ya lo estaba). Falla si la
/// ruta no vale o ya no caben más.
pub fn save(list: &mut Vec<Bookmark>, path: &str, name: &str) -> Result<(), &'static str> {
    let Some(path) = clean_path(path) else {
        return Err(crate::i18n::tr(
            "Esa ruta no se puede guardar como marcador (vacía, demasiado larga o con caracteres de control)",
        ));
    };
    let name = clean_name(name);
    match position(list, &path) {
        Some(index) => list[index].name = name,
        None if list.len() >= MAX_BOOKMARKS => {
            return Err(crate::i18n::tr(
                "No caben más marcadores: quita alguno antes de añadir otro",
            ));
        }
        None => list.push(Bookmark { path, name }),
    }
    Ok(())
}

/// Quita el marcador de una carpeta. Devuelve si estaba.
pub fn remove(list: &mut Vec<Bookmark>, path: &str) -> bool {
    match position(list, path) {
        Some(index) => {
            list.remove(index);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(path: &str, name: &str) -> Bookmark {
        Bookmark {
            path: path.into(),
            name: name.into(),
        }
    }

    #[test]
    fn saving_renaming_and_removing() {
        let mut list = vec![];
        save(&mut list, "/var/log", "").unwrap();
        save(&mut list, "  /srv/www  ", "Web").unwrap();
        assert_eq!(list, [mark("/var/log", ""), mark("/srv/www", "Web")]);
        assert_eq!(list[0].label(), "/var/log");
        assert_eq!(list[1].label(), "Web");
        // La misma carpeta otra vez: solo cambia el nombre.
        save(&mut list, "/var/log", "  Registros\n del  sistema ").unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Registros del sistema");
        assert_eq!(position(&list, "/srv/www"), Some(1));
        assert!(remove(&mut list, "/var/log"));
        assert!(!remove(&mut list, "/var/log"));
        assert_eq!(list, [mark("/srv/www", "Web")]);
        // Rutas que no valen.
        assert!(save(&mut list, "   ", "").is_err());
        assert!(save(&mut list, "/a\nb", "").is_err());
        assert!(save(&mut list, &format!("/{}", "x".repeat(MAX_PATH_LEN)), "").is_err());
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn list_is_bounded() {
        let mut list = vec![];
        for i in 0..MAX_BOOKMARKS {
            save(&mut list, &format!("/d/{i}"), "").unwrap();
        }
        assert!(save(&mut list, "/una/mas", "").is_err());
        // Renombrar uno que ya está sí se puede.
        save(&mut list, "/d/3", "tres").unwrap();
        assert_eq!(list.len(), MAX_BOOKMARKS);
    }

    #[test]
    fn foreign_lists_are_sanitized() {
        let long_name = "n".repeat(500);
        let mut list: Vec<Bookmark> = (0..300)
            .map(|i| mark(&format!("/datos/{i}"), &long_name))
            .collect();
        list.insert(0, mark("/etc\n/passwd", "salto"));
        list.insert(1, mark("", "vacía"));
        list.insert(2, mark("/datos/0", "repetida"));
        list.insert(3, mark("/al\u{202e}reves", "bidi"));
        list.insert(4, mark(&format!("/{}", "x".repeat(5000)), "larga"));
        list.insert(5, mark("/bien", "Nombre\u{0}con\tcosas"));
        sanitize(&mut list);
        assert_eq!(list.len(), MAX_BOOKMARKS);
        // Se queda el primero de los repetidos, y en su sitio.
        assert_eq!(list[0], mark("/datos/0", "repetida"));
        assert_eq!(list[1], mark("/bien", "Nombre con cosas"));
        assert_eq!(list[2].path, "/datos/1");
        assert!(list.iter().all(|b| b.name.chars().count() <= MAX_NAME_LEN));
        assert!(
            list.iter()
                .all(|b| clean_path(&b.path).as_deref() == Some(&*b.path))
        );
        // Lo que ya está limpio no cambia.
        let before = list.clone();
        sanitize(&mut list);
        assert_eq!(list, before);
    }

    #[test]
    fn json_names_and_old_files() {
        let list = vec![mark("/srv", ""), mark("/var/log", "Registros")];
        let json = serde_json::to_string(&list).unwrap();
        assert_eq!(
            json,
            r#"[{"ruta":"/srv"},{"ruta":"/var/log","nombre":"Registros"}]"#
        );
        let back: Vec<Bookmark> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, list);
        // Campos que falten o sobren no impiden leerlo.
        let odd: Vec<Bookmark> =
            serde_json::from_str(r#"[{"nombre":"x"},{"ruta":"/a","otro":1}]"#).unwrap();
        assert_eq!(odd, [mark("", "x"), mark("/a", "")]);
    }
}
