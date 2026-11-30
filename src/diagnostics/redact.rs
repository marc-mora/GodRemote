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

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use super::{CLOSE, OPEN};
use crate::trf;

/// Qué es un valor que hay que ocultar (decide su marcador).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Host,
    Ip,
    User,
    Folder,
    Path,
    /// El nombre de una entrada de KeePass o de Bitwarden.
    Entry,
}

impl Kind {
    fn placeholder(self, n: usize) -> String {
        match self {
            Kind::Host => trf!("equipo-{n}", n),
            Kind::Ip => trf!("ip-{n}", n),
            Kind::User => trf!("usuario-{n}", n),
            Kind::Folder => trf!("carpeta-{n}", n),
            Kind::Path => trf!("ruta-{n}", n),
            Kind::Entry => trf!("entrada-{n}", n),
        }
    }
}

/// Valores más cortos que esto solo se ocultan donde se ve que son un
/// nombre (`a@`, `@b`, `b:22`): si no, se comerían palabras del texto.
const SHORT: usize = 3;

pub struct Redactor {
    /// Valores conocidos, del más largo al más corto: así
    /// «web.ejemplo.com» se reconoce entero antes que «web».
    known: Vec<(String, Kind)>,
    /// Comienzos de rutas personales: lo que empiece por ellos es una ruta
    /// entera que se oculta.
    roots: Vec<String>,
    assigned: HashMap<(Kind, String), String>,
    counts: HashMap<Kind, usize>,
}

impl Redactor {
    pub fn new(private: &[(Kind, String)]) -> Self {
        let mut known: Vec<(String, Kind)> = vec![];
        let mut roots = vec!["~".to_string()];
        for (kind, value) in private {
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            let kind = match kind {
                Kind::Host if parse_ip(value).is_some() => Kind::Ip,
                other => *other,
            };
            if kind == Kind::Path {
                // «/» o «C:» solos no son rutas personales.
                if value.chars().count() > 3 {
                    roots.push(value.to_string());
                }
                continue;
            }
            if !known.iter().any(|(k, _)| k == value) {
                known.push((value.to_string(), kind));
            }
        }
        known.sort_by_key(|(value, _)| std::cmp::Reverse(value.len()));
        roots.sort_by_key(|root| std::cmp::Reverse(root.len()));
        roots.dedup();
        Self {
            known,
            roots,
            assigned: HashMap::new(),
            counts: HashMap::new(),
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
                let marker = self.marker(Kind::Path, &rest[..len]);
                out.push_str(&marker);
                at += len;
            } else if let Some((len, kind)) = self.known_at(&text[..at], rest, depth > 0) {
                let key = match kind {
                    // Los nombres no distinguen mayúsculas.
                    Kind::Host => rest[..len].to_lowercase(),
                    _ => rest[..len].to_string(),
                };
                let marker = self.marker(kind, &key);
                out.push_str(&marker);
                at += len;
            } else if let Some((len, ip)) = ip_at(rest, before) {
                let marker = self.marker(Kind::Ip, &ip.to_string());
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

    fn marker(&mut self, kind: Kind, value: &str) -> String {
        let key = (kind, value.to_string());
        if let Some(marker) = self.assigned.get(&key) {
            return marker.clone();
        }
        let count = self.counts.entry(kind).or_default();
        *count += 1;
        let marker = kind.placeholder(*count);
        self.assigned.insert(key, marker.clone());
        marker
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

    /// Un valor conocido que empieza aquí (tras `prefix`), entero: no
    /// dentro de una palabra. Fuera de un dato marcado (`marked`), solo los
    /// que no pueden ser una palabra del texto.
    fn known_at(&self, prefix: &str, rest: &str, marked: bool) -> Option<(usize, Kind)> {
        let prefix = prefix.trim_end_matches([OPEN, CLOSE]);
        let before = prefix.chars().next_back();
        if before.is_some_and(is_word_char) {
            return None;
        }
        for (value, kind) in &self.known {
            if !marked && !looks_like_an_address(value) {
                continue;
            }
            let len = value.len();
            let Some(candidate) = rest.get(..len) else {
                continue;
            };
            let same = match kind {
                Kind::Host => candidate.eq_ignore_ascii_case(value),
                _ => candidate == value,
            };
            if !same {
                continue;
            }
            let after = rest[len..].trim_start_matches([OPEN, CLOSE]).chars().next();
            if after.is_some_and(is_word_char) {
                continue;
            }
            // Uno corto, solo donde se ve que es un nombre: «a@», «@b»,
            // «b:22», ««b»», «Usuario: b» o al final del texto.
            let named = prefix.ends_with(['@', '«'])
                || prefix.ends_with(": ")
                || matches!(after, None | Some(':' | '@' | '»'));
            if value.chars().count() < SHORT && !named {
                continue;
            }
            return Some((len, *kind));
        }
        None
    }
}

/// Un nombre que no se confunde con una palabra: lleva puntos, cifras,
/// arrobas o barras («web-01», «srv.lan», «10.0.0.5»).
fn looks_like_an_address(value: &str) -> bool {
    value
        .chars()
        .any(|c| c.is_ascii_digit() || matches!(c, '.' | ':' | '@' | '/' | '\\' | '_'))
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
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

fn parse_ip(text: &str) -> Option<IpAddr> {
    text.trim_start_matches('[')
        .trim_end_matches(']')
        .parse()
        .ok()
}

/// Una dirección IP que empieza aquí: su longitud en bytes y la dirección.
fn ip_at(rest: &str, before: Option<char>) -> Option<(usize, IpAddr)> {
    if before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | ':' | '_' | '-')) {
        return None;
    }
    let first = rest.chars().next()?;
    if !first.is_ascii_hexdigit() && first != ':' {
        return None;
    }
    // Lo más largo que puede ser una dirección.
    let run = rest
        .find(|c: char| !(c.is_ascii_hexdigit() || c == ':' || c == '.'))
        .unwrap_or(rest.len());
    let run = &rest[..run.min(45)];
    if run.matches(':').count() >= 2 && run.chars().any(|c| c.is_ascii_hexdigit()) {
        // Se prueba del más largo al más corto: «::1]:22» o «fe80::1.» acaban
        // en algo que no es de la dirección.
        let mut len = run.len();
        while len >= 2 {
            let candidate = &run[..len];
            if let Ok(ip) = candidate.parse::<Ipv6Addr>() {
                return Some((len, IpAddr::V6(ip)));
            }
            len -= 1;
        }
    }
    if first.is_ascii_digit() {
        let digits = run
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(run.len());
        let mut candidate = &run[..digits];
        // El punto final es de la frase («…en 10.0.0.5.»).
        while candidate.ends_with('.') {
            candidate = &candidate[..candidate.len() - 1];
        }
        if let Ok(ip) = candidate.parse::<Ipv4Addr>() {
            let after = &rest[candidate.len()..];
            let mut next = after.chars();
            let continues = match next.next() {
                Some('.') => next.next().is_some_and(|c| c.is_ascii_digit()),
                Some(c) => c.is_alphanumeric() || c == '_',
                None => false,
            };
            if !continues {
                return Some((candidate.len(), IpAddr::V4(ip)));
            }
        }
    }
    None
}
