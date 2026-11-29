//! Lector de YAML recortado, lo justo para los inventarios de Ansible.
//!
//! Un inventario YAML es un árbol de mapas («grupo → hosts / vars /
//! children») con valores sencillos. Este lector entiende lo que se usa en
//! ellos: mapas y listas por sangría, valores entre comillas o sin ellas,
//! colecciones en una línea (`{a: 1, b: [x, y]}`), textos de varias líneas
//! (`|` y `>`), comentarios, anclas y alias (`&base`, `*base`, `<<: *base`)
//! y etiquetas como `!vault`, que se ignoran. Conserva el orden del fichero,
//! que es el orden en que se enseñan los grupos y los equipos.
//!
//! El fichero es de otro: todo está acotado (profundidad, número de nodos,
//! lo que crecen los alias) y lo que no se entiende es un error, no un
//! valor inventado.

use std::fmt;

use crate::mark;

/// Profundidad máxima de anidamiento.
const MAX_DEPTH: usize = 64;
/// Nodos (valores) como mucho, contando los que copian los alias.
const MAX_NODES: usize = 500_000;

/// Un valor YAML, con los mapas en el orden del fichero.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Seq(Vec<Value>),
    Map(Vec<(String, Value)>),
}

impl Value {
    /// El valor de una clave de un mapa (la última, si se repite).
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Map(entries) => entries.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Las entradas de un mapa, sin repetidas (gana la última, como en
    /// Ansible) y en el orden en que aparecieron por primera vez.
    pub fn entries(&self) -> Vec<(&str, &Value)> {
        let Value::Map(entries) = self else {
            return vec![];
        };
        let mut out: Vec<(&str, &Value)> = vec![];
        for (key, value) in entries {
            match out.iter_mut().find(|(k, _)| *k == key.as_str()) {
                Some(slot) => slot.1 = value,
                None => out.push((key.as_str(), value)),
            }
        }
        out
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// Texto de un valor sencillo (número, sí o no, texto).
    pub fn scalar_text(&self) -> Option<String> {
        match self {
            Value::Str(s) => Some(s.clone()),
            Value::Int(n) => Some(n.to_string()),
            Value::Float(f) => Some(f.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            _ => None,
        }
    }

    /// El mismo valor como JSON.
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Value::Null => serde_json::Value::Null,
            Value::Bool(b) => serde_json::Value::Bool(*b),
            Value::Int(n) => serde_json::Value::from(*n),
            Value::Float(f) => serde_json::Number::from_f64(*f)
                .map(serde_json::Value::Number)
                .unwrap_or(serde_json::Value::Null),
            Value::Str(s) => serde_json::Value::String(s.clone()),
            Value::Seq(items) => {
                serde_json::Value::Array(items.iter().map(Value::to_json).collect())
            }
            Value::Map(_) => serde_json::Value::Object(
                self.entries()
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v.to_json()))
                    .collect(),
            ),
        }
    }
}

/// El JSON (la salida de `ansible-inventory --list`) también se lee a este
/// tipo, para no perder el orden de sus mapas.
impl<'de> serde::Deserialize<'de> for Value {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Value;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("un valor JSON")
            }
            fn visit_unit<E>(self) -> Result<Value, E> {
                Ok(Value::Null)
            }
            fn visit_none<E>(self) -> Result<Value, E> {
                Ok(Value::Null)
            }
            fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
                Ok(Value::Bool(v))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
                Ok(Value::Int(v))
            }
            fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
                Ok(i64::try_from(v).map_or(Value::Float(v as f64), Value::Int))
            }
            fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
                Ok(Value::Float(v))
            }
            fn visit_str<E>(self, v: &str) -> Result<Value, E> {
                Ok(Value::Str(v.to_string()))
            }
            fn visit_string<E>(self, v: String) -> Result<Value, E> {
                Ok(Value::Str(v))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Value, A::Error> {
                let mut items = vec![];
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(Value::Seq(items))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Value, A::Error> {
                let mut entries = vec![];
                while let Some((key, value)) = map.next_entry::<String, Value>()? {
                    entries.push((key, value));
                }
                Ok(Value::Map(entries))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

/// Por qué no se ha podido leer un YAML (con la línea, contando desde 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub line: usize,
    pub message: &'static str,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.message, self.line)
    }
}

/// Una línea con contenido: su sangría y su texto, sin el comentario.
#[derive(Debug, Clone)]
struct Line {
    number: usize,
    indent: usize,
    text: String,
}

struct Parser<'a> {
    raw: Vec<&'a str>,
    lines: Vec<Line>,
    at: usize,
    nodes: usize,
    anchors: Vec<(String, Value)>,
}

type Res<T> = Result<T, Error>;

/// Quita un comentario (`#` al principio o tras un espacio, fuera de
/// comillas) y los espacios del final.
fn strip_comment(text: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut previous = ' ';
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match quote {
            Some('\'') if c == '\'' => {
                // '' es una comilla dentro del texto.
                if chars.peek().is_some_and(|(_, n)| *n == '\'') {
                    chars.next();
                } else {
                    quote = None;
                }
            }
            Some('"') if c == '\\' => {
                chars.next();
            }
            Some('"') if c == '"' => quote = None,
            Some(_) => {}
            None if c == '#' && previous.is_whitespace() => return text[..i].trim_end(),
            // Una comilla abre un texto solo al principio de un valor.
            None if (c == '\'' || c == '"')
                && (previous.is_whitespace()
                    || matches!(previous, ':' | ',' | '[' | '{' | '-')) =>
            {
                quote = Some(c)
            }
            None => {}
        }
        previous = c;
    }
    text.trim_end()
}

/// Lee un documento YAML (el primero, si hay varios).
pub fn parse(text: &str) -> Result<Value, Error> {
    let raw: Vec<&str> = text.lines().collect();
    let mut lines = vec![];
    for (index, line) in raw.iter().enumerate() {
        let body = line.trim_start_matches(' ');
        let indent = line.len() - body.len();
        if body.starts_with('\t') {
            return Err(Error {
                line: index + 1,
                message: mark!("sangría con tabuladores"),
            });
        }
        if index == 0 && body.starts_with("%YAML") {
            continue;
        }
        let content = strip_comment(body);
        if content.is_empty() {
            continue;
        }
        if indent == 0 && (content == "---" || content.starts_with("--- ")) {
            if lines.is_empty() {
                let rest = content[3..].trim();
                if !rest.is_empty() {
                    lines.push(Line {
                        number: index + 1,
                        indent: 4,
                        text: rest.to_string(),
                    });
                }
                continue;
            }
            // Un segundo documento: solo se lee el primero.
            break;
        }
        if indent == 0 && content == "..." {
            break;
        }
        lines.push(Line {
            number: index + 1,
            indent,
            text: content.to_string(),
        });
    }
    let mut parser = Parser {
        raw,
        lines,
        at: 0,
        nodes: 0,
        anchors: vec![],
    };
    if parser.lines.is_empty() {
        return Ok(Value::Null);
    }
    let indent = parser.lines[0].indent;
    let value = parser.block(indent, 0)?;
    if let Some(line) = parser.lines.get(parser.at) {
        return Err(Error {
            line: line.number,
            message: mark!("sangría inesperada"),
        });
    }
    Ok(value)
}

/// Posición del «:» que separa la clave del valor en `text`, si lo hay
/// (fuera de comillas y de corchetes, seguido de espacio o al final).
fn key_colon(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    // Clave entre comillas: el «:» va justo detrás.
    if let Some(q @ (b'"' | b'\'')) = bytes.first().copied() {
        let mut j = 1;
        while j < bytes.len() {
            if q == b'"' && bytes[j] == b'\\' {
                j += 2;
                continue;
            }
            if bytes[j] == q {
                if q == b'\'' && bytes.get(j + 1) == Some(&b'\'') {
                    j += 2;
                    continue;
                }
                break;
            }
            j += 1;
        }
        let after = j + 1;
        let rest = text.get(after..)?.trim_start();
        let offset = text.len() - rest.len();
        return (rest.starts_with(':') && (rest.len() == 1 || rest[1..].starts_with(' ')))
            .then_some(offset);
    }
    if matches!(bytes.first(), Some(b'[' | b'{')) {
        return None;
    }
    while i < bytes.len() {
        match bytes[i] {
            b'[' | b'{' => depth += 1,
            b']' | b'}' => depth -= 1,
            b':' if depth <= 0 && (i + 1 == bytes.len() || bytes[i + 1] == b' ') => {
                return Some(i);
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Un elemento de lista («- algo» o «-» solo).
fn is_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

impl Parser<'_> {
    fn error<T>(&self, message: &'static str) -> Res<T> {
        let line = self
            .lines
            .get(self.at)
            .or(self.lines.last())
            .map_or(0, |l| l.number);
        Err(Error { line, message })
    }

    fn count(&mut self, n: usize) -> Res<()> {
        self.nodes += n;
        if self.nodes > MAX_NODES {
            return self.error(mark!("demasiados valores"));
        }
        Ok(())
    }

    fn peek(&self) -> Option<&Line> {
        self.lines.get(self.at)
    }

    /// Un bloque (mapa o lista) que empieza en la línea actual, con esa
    /// sangría.
    fn block(&mut self, indent: usize, depth: usize) -> Res<Value> {
        if depth > MAX_DEPTH {
            return self.error(mark!("demasiados niveles"));
        }
        let Some(line) = self.peek() else {
            return Ok(Value::Null);
        };
        if is_item(&line.text) {
            self.sequence(indent, depth)
        } else if key_colon(&line.text).is_some() {
            self.mapping(indent, depth)
        } else {
            // Un valor suelto (un documento que es solo un texto).
            let text = line.text.clone();
            self.at += 1;
            self.inline(&text, indent, depth)
        }
    }

    fn mapping(&mut self, indent: usize, depth: usize) -> Res<Value> {
        let mut entries: Vec<(String, Value)> = vec![];
        while let Some(line) = self.peek() {
            if line.indent < indent {
                break;
            }
            if line.indent > indent {
                return self.error(mark!("sangría inesperada"));
            }
            if is_item(&line.text) {
                break;
            }
            let text = line.text.clone();
            let Some(colon) = key_colon(&text) else {
                return self.error(mark!("se esperaba «clave: valor»"));
            };
            let key = scalar_key(text[..colon].trim()).ok_or(Error {
                line: line.number,
                message: mark!("clave no válida"),
            })?;
            let rest = text[colon + 1..].trim().to_string();
            self.at += 1;
            let value = if rest.is_empty() || rest.starts_with('&') && !rest.contains(' ') {
                // El valor va en las líneas siguientes (o no hay).
                let anchor = rest.strip_prefix('&').map(str::to_string);
                let value = match self.peek() {
                    Some(next) if next.indent > indent => {
                        let inner = next.indent;
                        self.block(inner, depth + 1)?
                    }
                    // Una lista puede ir a la misma altura que su clave.
                    Some(next) if next.indent == indent && is_item(&next.text) => {
                        self.sequence(indent, depth + 1)?
                    }
                    _ => Value::Null,
                };
                if let Some(anchor) = anchor {
                    self.anchors.push((anchor, value.clone()));
                }
                value
            } else {
                self.inline(&rest, indent, depth + 1)?
            };
            self.count(1)?;
            if key == "<<" {
                // Fusión: las claves del ancla que no estén ya.
                let merged = match value {
                    Value::Map(more) => more,
                    Value::Seq(maps) => maps
                        .into_iter()
                        .flat_map(|m| match m {
                            Value::Map(more) => more,
                            _ => vec![],
                        })
                        .collect(),
                    _ => vec![],
                };
                for (k, v) in merged {
                    if !entries.iter().any(|(known, _)| *known == k) {
                        entries.push((k, v));
                    }
                }
                continue;
            }
            entries.push((key, value));
        }
        Ok(Value::Map(entries))
    }

    fn sequence(&mut self, indent: usize, depth: usize) -> Res<Value> {
        let mut items = vec![];
        while let Some(line) = self.peek() {
            if line.indent != indent || !is_item(&line.text) {
                if line.indent > indent {
                    return self.error(mark!("sangría inesperada"));
                }
                break;
            }
            let rest = line.text[1..].trim_start().to_string();
            let column = indent + (line.text.len() - rest.len());
            if rest.is_empty() {
                self.at += 1;
                let value = match self.peek() {
                    Some(next) if next.indent > indent => {
                        let inner = next.indent;
                        self.block(inner, depth + 1)?
                    }
                    _ => Value::Null,
                };
                items.push(value);
            } else if is_item(&rest) || key_colon(&rest).is_some() && !rest.starts_with(['[', '{'])
            {
                // «- clave: valor» o «- - x»: un bloque que empieza en la
                // columna del texto.
                self.lines[self.at].indent = column;
                self.lines[self.at].text = rest;
                items.push(self.block(column, depth + 1)?);
            } else {
                self.at += 1;
                items.push(self.inline(&rest, indent, depth + 1)?);
            }
            self.count(1)?;
        }
        Ok(Value::Seq(items))
    }

    /// El valor que va en la misma línea que su clave (o su guion).
    fn inline(&mut self, text: &str, indent: usize, depth: usize) -> Res<Value> {
        let mut text = text.trim();
        let mut anchor = None;
        // Etiquetas (`!vault`, `!!str`) y anclas, en cualquier orden.
        loop {
            if let Some(rest) = text.strip_prefix('!') {
                let end = rest.find(' ').unwrap_or(rest.len());
                text = rest[end..].trim_start();
            } else if let Some(rest) = text.strip_prefix('&') {
                let end = rest.find(' ').unwrap_or(rest.len());
                anchor = Some(rest[..end].to_string());
                text = rest[end..].trim_start();
            } else {
                break;
            }
        }
        let value = if text.is_empty() {
            match self.peek() {
                Some(next) if next.indent > indent => {
                    let inner = next.indent;
                    self.block(inner, depth + 1)?
                }
                _ => Value::Null,
            }
        } else if let Some(name) = text.strip_prefix('*') {
            let name = name.trim();
            let Some((_, value)) = self.anchors.iter().rev().find(|(a, _)| a == name) else {
                return self.error(mark!("alias sin su ancla"));
            };
            let value = value.clone();
            self.count(size(&value))?;
            value
        } else if text.starts_with('|') || text.starts_with('>') {
            self.block_scalar(text, indent)?
        } else if text.starts_with('[') || text.starts_with('{') {
            // Puede seguir en las líneas siguientes hasta cerrarse.
            let mut flow = text.to_string();
            while !balanced(&flow) {
                let Some(next) = self.peek() else {
                    return self.error(mark!("colección sin cerrar"));
                };
                flow.push(' ');
                flow.push_str(&next.text);
                self.at += 1;
            }
            let mut chars = Flow {
                text: flow.chars().collect(),
                at: 0,
            };
            let value = chars.value(depth, self)?;
            chars.skip_spaces();
            if chars.at < chars.text.len() {
                return self.error(mark!("texto de más tras la colección"));
            }
            value
        } else if text.starts_with('"') || text.starts_with('\'') {
            match quoted(text) {
                Some((value, rest)) if rest.trim().is_empty() => Value::Str(value),
                _ => return self.error(mark!("comillas sin cerrar")),
            }
        } else {
            // Un texto sin comillas puede seguir en las líneas siguientes,
            // más sangradas.
            let mut plain = text.to_string();
            while let Some(next) = self.peek() {
                if next.indent <= indent || key_colon(&next.text).is_some() || is_item(&next.text) {
                    break;
                }
                plain.push(' ');
                plain.push_str(&next.text);
                self.at += 1;
            }
            typed(&plain)
        };
        if let Some(anchor) = anchor {
            self.anchors.push((anchor, value.clone()));
        }
        Ok(value)
    }

    /// Texto de varias líneas (`|` las conserva; `>` las une con espacios).
    fn block_scalar(&mut self, header: &str, indent: usize) -> Res<Value> {
        let literal = header.starts_with('|');
        let keep = header.contains('+');
        let strip = header.contains('-');
        // Las líneas en bruto (con las vacías) a partir de la siguiente.
        let first = self.peek().map(|l| l.number).unwrap_or(usize::MAX);
        let start_raw = self
            .lines
            .get(self.at.wrapping_sub(1))
            .map_or(first.saturating_sub(1), |l| l.number);
        let mut body: Vec<&str> = vec![];
        let mut inner = None;
        let mut raw_index = start_raw;
        while raw_index < self.raw.len() {
            let line = self.raw[raw_index];
            let trimmed = line.trim_start_matches(' ');
            let line_indent = line.len() - trimmed.len();
            if trimmed.is_empty() {
                body.push("");
                raw_index += 1;
                continue;
            }
            if line_indent <= indent {
                break;
            }
            let block_indent = *inner.get_or_insert(line_indent);
            if line_indent < block_indent {
                break;
            }
            body.push(&line[block_indent.min(line.len())..]);
            raw_index += 1;
        }
        // Las líneas con contenido que se han comido se saltan.
        while self.peek().is_some_and(|l| l.number <= raw_index) {
            self.at += 1;
        }
        while body.last() == Some(&"") && !keep {
            body.pop();
        }
        let mut out = if literal {
            body.join("\n")
        } else {
            let mut folded = String::new();
            for line in &body {
                if line.is_empty() {
                    folded.push('\n');
                } else {
                    if !folded.is_empty() && !folded.ends_with('\n') {
                        folded.push(' ');
                    }
                    folded.push_str(line);
                }
            }
            folded
        };
        if !strip && !out.is_empty() {
            out.push('\n');
        }
        Ok(Value::Str(out))
    }
}

fn size(value: &Value) -> usize {
    match value {
        Value::Seq(items) => 1 + items.iter().map(size).sum::<usize>(),
        Value::Map(entries) => 1 + entries.iter().map(|(_, v)| size(v)).sum::<usize>(),
        _ => 1,
    }
}

/// `true` si los corchetes y llaves de una colección en línea ya cierran.
fn balanced(text: &str) -> bool {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some('"') if c == '\\' => {
                chars.next();
            }
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None => match c {
                '"' | '\'' => quote = Some(c),
                '[' | '{' => depth += 1,
                ']' | '}' => depth -= 1,
                _ => {}
            },
        }
    }
    depth <= 0
}

/// Lee un texto entre comillas al principio de `text`. Devuelve el texto y
/// lo que queda detrás.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut chars = text.char_indices();
    let (_, q) = chars.next()?;
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        if c == q {
            if q == '\'' && text[i + 1..].starts_with('\'') {
                chars.next();
                out.push('\'');
                continue;
            }
            return Some((out, &text[i + 1..]));
        }
        if q == '"' && c == '\\' {
            let (_, e) = chars.next()?;
            match e {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                '0' => out.push('\0'),
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                '/' => out.push('/'),
                ' ' => out.push(' '),
                'x' | 'u' | 'U' => {
                    let len = match e {
                        'x' => 2,
                        'u' => 4,
                        _ => 8,
                    };
                    let hex: String = (0..len)
                        .filter_map(|_| chars.next().map(|(_, h)| h))
                        .collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                other => {
                    out.push('\\');
                    out.push(other);
                }
            }
            continue;
        }
        out.push(c);
    }
    None
}

/// Una clave: texto, entre comillas o no.
fn scalar_key(text: &str) -> Option<String> {
    if text.starts_with('"') || text.starts_with('\'') {
        let (value, rest) = quoted(text)?;
        rest.trim().is_empty().then_some(value)
    } else if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

/// Un valor sin comillas con su tipo, como lo lee YAML 1.1 (el de Ansible):
/// nulo, sí o no, número o texto.
pub fn typed(text: &str) -> Value {
    let text = text.trim();
    match text {
        "" | "~" | "null" | "Null" | "NULL" => return Value::Null,
        "true" | "True" | "TRUE" | "yes" | "Yes" | "YES" | "on" | "On" | "ON" => {
            return Value::Bool(true);
        }
        "false" | "False" | "FALSE" | "no" | "No" | "NO" | "off" | "Off" | "OFF" => {
            return Value::Bool(false);
        }
        _ => {}
    }
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == '_') {
        // (Los que empiezan por 0 son octales en YAML 1.1; en un inventario
        // eso solo pasa con puertos, que no los llevan.)
        if let Ok(n) = text.replace('_', "").parse::<i64>() {
            return Value::Int(n);
        }
    }
    if let Some(hex) = text.strip_prefix("0x")
        && let Ok(n) = i64::from_str_radix(hex, 16)
    {
        return Value::Int(n);
    }
    if digits.contains('.')
        && digits
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == 'e' || c == 'E')
        && digits.matches('.').count() == 1
        && let Ok(f) = text.parse::<f64>()
    {
        return Value::Float(f);
    }
    Value::Str(text.to_string())
}

/// Colecciones en una línea: `{a: 1, b: [x, "y"]}`.
struct Flow {
    text: Vec<char>,
    at: usize,
}

impl Flow {
    fn skip_spaces(&mut self) {
        while self.text.get(self.at).is_some_and(|c| c.is_whitespace()) {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn value(&mut self, depth: usize, parser: &mut Parser) -> Res<Value> {
        if depth > MAX_DEPTH {
            return parser.error(mark!("demasiados niveles"));
        }
        parser.count(1)?;
        self.skip_spaces();
        match self.peek() {
            Some('[') => {
                self.at += 1;
                let mut items = vec![];
                loop {
                    self.skip_spaces();
                    match self.peek() {
                        Some(']') => {
                            self.at += 1;
                            return Ok(Value::Seq(items));
                        }
                        None => return parser.error(mark!("lista sin cerrar")),
                        _ => {}
                    }
                    items.push(self.value(depth + 1, parser)?);
                    self.skip_spaces();
                    match self.peek() {
                        Some(',') => self.at += 1,
                        Some(']') => {}
                        _ => return parser.error(mark!("se esperaba «,» o «]»")),
                    }
                }
            }
            Some('{') => {
                self.at += 1;
                let mut entries = vec![];
                loop {
                    self.skip_spaces();
                    match self.peek() {
                        Some('}') => {
                            self.at += 1;
                            return Ok(Value::Map(entries));
                        }
                        None => return parser.error(mark!("mapa sin cerrar")),
                        _ => {}
                    }
                    let key = match self.scalar(true) {
                        Some(Value::Str(s)) => s,
                        Some(other) => other.scalar_text().unwrap_or_default(),
                        None => return parser.error(mark!("clave no válida")),
                    };
                    self.skip_spaces();
                    let value = if self.peek() == Some(':') {
                        self.at += 1;
                        self.skip_spaces();
                        if matches!(self.peek(), Some(',') | Some('}')) {
                            Value::Null
                        } else {
                            self.value(depth + 1, parser)?
                        }
                    } else {
                        Value::Null
                    };
                    entries.push((key, value));
                    self.skip_spaces();
                    match self.peek() {
                        Some(',') => self.at += 1,
                        Some('}') => {}
                        _ => return parser.error(mark!("se esperaba «,» o «}»")),
                    }
                }
            }
            Some(mark @ ('*' | '&')) => {
                self.at += 1;
                let start = self.at;
                while let Some(c) = self.peek() {
                    if matches!(c, ',' | ']' | '}') || c.is_whitespace() {
                        break;
                    }
                    self.at += 1;
                }
                let name: String = self.text[start..self.at].iter().collect();
                if mark == '&' {
                    let value = self.value(depth + 1, parser)?;
                    parser.anchors.push((name, value.clone()));
                    return Ok(value);
                }
                let Some((_, value)) = parser.anchors.iter().rev().find(|(a, _)| *a == name) else {
                    return parser.error(mark!("alias sin su ancla"));
                };
                let value = value.clone();
                parser.count(size(&value))?;
                Ok(value)
            }
            _ => match self.scalar(false) {
                Some(value) => Ok(value),
                None => parser.error(mark!("valor no válido")),
            },
        }
    }

    /// Un valor sencillo dentro de una colección. En una clave, el «:»
    /// seguido de espacio (o de «,» o «}») la termina.
    fn scalar(&mut self, key: bool) -> Option<Value> {
        self.skip_spaces();
        let c = self.peek()?;
        if c == '"' || c == '\'' {
            let rest: String = self.text[self.at..].iter().collect();
            let (value, after) = quoted(&rest)?;
            self.at = self.text.len() - after.chars().count();
            return Some(Value::Str(value));
        }
        let start = self.at;
        while let Some(c) = self.peek() {
            if matches!(c, ',' | ']' | '}') {
                break;
            }
            if c == ':' {
                let next = self.text.get(self.at + 1).copied();
                if next.is_none_or(|n| n.is_whitespace() || matches!(n, ',' | '}' | ']'))
                    && (key || next.is_none_or(char::is_whitespace))
                {
                    break;
                }
            }
            self.at += 1;
        }
        let text: String = self.text[start..self.at].iter().collect();
        Some(typed(&text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(text: &str) -> Value {
        Value::Str(text.into())
    }

    #[test]
    fn maps_lists_and_scalars() {
        let doc = parse(
            "---\n# comentario\nall:\n  hosts:\n    web1.example.com:\n    web2: {ansible_port: 2222, x: [1, 'dos', \"tres\"]}\n  vars:\n    usuario: deploy  # al final\n    puerto: 22\n    activo: yes\n    nada: ~\n    lista:\n    - uno\n    - dos: 2\n      tres: 3\n    texto: |\n      línea 1\n\n      línea 2\n    plegado: >-\n      una\n      frase\n",
        )
        .unwrap();
        let all = doc.get("all").unwrap();
        let hosts = all.get("hosts").unwrap();
        assert_eq!(
            hosts.entries().iter().map(|(k, _)| *k).collect::<Vec<_>>(),
            ["web1.example.com", "web2"]
        );
        assert!(hosts.get("web1.example.com").unwrap().is_null());
        let web2 = hosts.get("web2").unwrap();
        assert_eq!(web2.get("ansible_port"), Some(&Value::Int(2222)));
        assert_eq!(
            web2.get("x"),
            Some(&Value::Seq(vec![Value::Int(1), s("dos"), s("tres")]))
        );
        let vars = all.get("vars").unwrap();
        assert_eq!(vars.get("usuario"), Some(&s("deploy")));
        assert_eq!(vars.get("puerto"), Some(&Value::Int(22)));
        assert_eq!(vars.get("activo"), Some(&Value::Bool(true)));
        assert_eq!(vars.get("nada"), Some(&Value::Null));
        assert_eq!(
            vars.get("lista"),
            Some(&Value::Seq(vec![
                s("uno"),
                Value::Map(vec![
                    ("dos".into(), Value::Int(2)),
                    ("tres".into(), Value::Int(3))
                ])
            ]))
        );
        assert_eq!(vars.get("texto"), Some(&s("línea 1\n\nlínea 2\n")));
        assert_eq!(vars.get("plegado"), Some(&s("una frase")));
    }

    #[test]
    fn quotes_comments_and_odd_keys() {
        let doc = parse(
            "\"web[01:03].example.com\": 'it''s # no comment'\nplain key: valor # comentario\nurl: http://x.example.com:8080/a#b\nip: \"::1\"\nvacío:\n",
        )
        .unwrap();
        assert_eq!(
            doc.get("web[01:03].example.com"),
            Some(&s("it's # no comment"))
        );
        assert_eq!(doc.get("plain key"), Some(&s("valor")));
        assert_eq!(doc.get("url"), Some(&s("http://x.example.com:8080/a#b")));
        assert_eq!(doc.get("ip"), Some(&s("::1")));
        assert_eq!(doc.get("vacío"), Some(&Value::Null));
        // Sin comillas, la clave puede llevar «:» que no van seguidos de espacio.
        let doc = parse("hosts:\n  db[1:3].example.com:\n  '[::1]':\n").unwrap();
        let hosts = doc.get("hosts").unwrap();
        assert!(hosts.get("db[1:3].example.com").unwrap().is_null());
        assert!(hosts.get("[::1]").unwrap().is_null());
    }

    #[test]
    fn anchors_aliases_and_tags() {
        let doc = parse(
            "base: &base\n  ansible_user: admin\n  ansible_port: 22\nweb:\n  <<: *base\n  ansible_port: 2222\nsecreto: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  6162\notro: *base\n",
        )
        .unwrap();
        let web = doc.get("web").unwrap();
        assert_eq!(web.get("ansible_user"), Some(&s("admin")));
        assert_eq!(web.get("ansible_port"), Some(&Value::Int(2222)));
        assert_eq!(
            doc.get("secreto"),
            Some(&s("$ANSIBLE_VAULT;1.1;AES256\n6162\n"))
        );
        assert_eq!(
            doc.get("otro").unwrap().get("ansible_port"),
            Some(&Value::Int(22))
        );
        assert!(parse("a: *nada\n").is_err());
    }

    #[test]
    fn hostile_documents_are_bounded() {
        // «Mil millones de risas»: cada alias multiplica el anterior.
        let mut text = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
        for i in 1..12 {
            let prev = i - 1;
            text.push_str(&format!(
                "a{i}: &a{i} [*a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}, *a{prev}]\n"
            ));
        }
        let e = parse(&text).unwrap_err();
        assert_eq!(e.message, "demasiados valores");
        // Anidamiento sin fin.
        let deep = "[".repeat(10_000);
        assert!(parse(&format!("a: {deep}")).is_err());
        let mut nested = String::new();
        for i in 0..200 {
            nested.push_str(&" ".repeat(i * 2));
            nested.push_str("k:\n");
        }
        assert_eq!(parse(&nested).unwrap_err().message, "demasiados niveles");
        // Tabuladores, sangrías rotas, comillas sin cerrar.
        assert!(parse("a:\n\tb: 1\n").is_err());
        assert!(parse("a: 1\n   b: 2\n").is_err());
        assert!(parse("a: 'sin cerrar\n").is_err());
        assert!(parse("a: {b: 1\n").is_err());
    }

    #[test]
    fn json_keeps_its_order() {
        let value: Value =
            serde_json::from_str(r#"{"z": 1, "a": {"y": null, "b": [true]}}"#).unwrap();
        assert_eq!(
            value.entries().iter().map(|(k, _)| *k).collect::<Vec<_>>(),
            ["z", "a"]
        );
        assert_eq!(
            value.to_json(),
            serde_json::json!({"z": 1, "a": {"y": null, "b": [true]}})
        );
        // El mismo texto vale como YAML.
        assert_eq!(
            parse(r#"{"z": 1, "a": {"y": null, "b": [true]}}"#).unwrap(),
            value
        );
    }

    #[test]
    fn only_the_first_document() {
        let doc = parse("---\na: 1\n---\nb: 2\n").unwrap();
        assert_eq!(doc.get("a"), Some(&Value::Int(1)));
        assert!(doc.get("b").is_none());
        assert_eq!(parse("").unwrap(), Value::Null);
        assert_eq!(parse("# solo comentarios\n").unwrap(), Value::Null);
    }
}
