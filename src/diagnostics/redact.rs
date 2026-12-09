//! Ocultar nombres y direcciones en el informe del diagnóstico: cada nombre
//! de equipo, dirección IP, usuario, carpeta o ruta personal pasa a ser un
//! marcador (`equipo-1`, `ip-1`, `usuario-1`…), siempre el mismo para el
//! mismo valor, de modo que el informe se sigue entendiendo.
//!
//! Se ocultan los valores que se conocen de antemano (los de la ficha del
//! equipo, sus saltos y el proxy, la carpeta del usuario…) y, además, toda
//! dirección IPv4 o IPv6 y toda ruta personal que aparezcan, vengan de donde
//! vengan (los mensajes de error del sistema o del servidor también las
//! llevan).
//!
//! Los datos variables van marcados en el texto (véase [`super::v`]): los
//! nombres sueltos («servidor», «destino»…) solo se buscan dentro de lo
//! marcado, para no confundirlos con las palabras del propio informe. Fuera
//! de las marcas se buscan las direcciones, las rutas y los nombres que no
//! pueden ser una palabra (con puntos, cifras, arrobas…).
//!
//! Lo común con el modo presentación de la interfaz (los marcadores, su
//! reparto y el reconocimiento de nombres y direcciones) vive en
//! [`crate::mask`].

use super::{CLOSE, OPEN};
use crate::mask::{self, Kind, Known, Names, Naming};

pub struct Redactor {
    known: Known,
    /// Comienzos de rutas personales: lo que empiece por ellos es una ruta
    /// entera que se oculta.
    roots: Vec<String>,
    names: Names,
}

impl Redactor {
    pub fn new(private: &[(Kind, String)]) -> Self {
        let mut known = Known::default();
        let mut roots = vec!["~".to_string()];
        for (kind, value) in private {
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            if *kind == Kind::Path {
                // «/» o «C:» solos no son rutas personales.
                if value.chars().count() > 3 {
                    roots.push(value.to_string());
                }
                continue;
            }
            known.add(*kind, value);
        }
        roots.sort_by_key(|root| std::cmp::Reverse(root.len()));
        roots.dedup();
        Self {
            known,
            roots,
            names: Names::new(Naming::Report),
        }
    }

    /// El texto con todo lo privado cambiado por sus marcadores (y sin las
    /// marcas de los datos variables).
    pub fn apply(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        // Dentro de cuántas marcas de dato variable se está.
        let mut depth = 0usize;
        while at < text.len() {
            let rest = &text[at..];
            if rest.starts_with(OPEN) {
                depth += 1;
                at += OPEN.len_utf8();
                continue;
            }
            if rest.starts_with(CLOSE) {
                depth = depth.saturating_sub(1);
                at += CLOSE.len_utf8();
                continue;
            }
            let before = text[..at]
                .trim_end_matches([OPEN, CLOSE])
                .chars()
                .next_back();
            if let Some(len) = self.path_at(rest, before) {
                let marker = self.names.marker(Kind::Path, &rest[..len]);
                out.push_str(&marker);
                at += len;
            } else if let Some((len, kind)) = self.known.at(&text[..at], rest, depth == 0) {
                let marker = self.names.marker(kind, &rest[..len]);
                out.push_str(&marker);
                at += len;
            } else if let Some((len, ip)) = mask::ip_at(rest, before) {
                let marker = self.names.marker(Kind::Ip, &ip.to_string());
                out.push_str(&marker);
                at += len;
            } else {
                let c = rest.chars().next().unwrap_or_default();
                out.push(c);
                at += c.len_utf8().max(1);
            }
        }
        out
    }

    /// Una ruta personal que empieza aquí: su longitud en bytes.
    fn path_at(&self, rest: &str, before: Option<char>) -> Option<usize> {
        if before.is_some_and(is_path_char) {
            return None;
        }
        let root = self.roots.iter().find(|root| {
            rest.starts_with(root.as_str())
                && rest[root.len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| c == '/' || c == '\\' || ends_path(c))
        })?;
        // «~» solo es una ruta si sigue una barra («~/…»).
        if root == "~" && !rest[1..].starts_with(['/', '\\']) {
            return None;
        }
        let mut len = rest.find(ends_path).unwrap_or(rest.len());
        // El punto o los dos puntos del final son de la frase.
        while len > root.len() && rest[..len].ends_with(['.', ':', ',']) {
            len -= 1;
        }
        Some(len)
    }
}

fn is_path_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '/' | '\\' | '.' | '_' | '-' | '~')
}

/// Lo que termina una ruta dentro de una frase.
fn ends_path(c: char) -> bool {
    c.is_whitespace()
        || c == OPEN
        || c == CLOSE
        || matches!(
            c,
            '"' | '\'' | '«' | '»' | '(' | ')' | '[' | ']' | ';' | '<' | '>' | '|'
        )
}
