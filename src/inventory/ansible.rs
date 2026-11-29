//! Inventarios de Ansible.
//!
//! Un fichero INI o YAML se lee aquí, sin necesitar Ansible: grupos con sus
//! equipos (`web[01:10].example.com`), `:children`, `:vars` y las variables
//! de grupo heredadas, con la misma precedencia que Ansible (de menos a
//! más profundo, `ansible_group_priority` y el nombre al empatar, y las del
//! equipo encima de todas). Un directorio, un inventario dinámico (un
//! programa) o la configuración de un plugin se leen con `ansible-inventory
//! --list`, si está instalado.
//!
//! De las variables solo se usan `ansible_host`, `ansible_port`,
//! `ansible_user` y `ansible_ssh_private_key_file` (y sus nombres antiguos).
//! Las que harían ejecutar algo (`ansible_connection`,
//! `ansible_ssh_common_args`, `ansible_ssh_executable`…) no se obedecen;
//! de `ansible_ssh_common_args` como mucho se saca un salto si es solo
//! `-o ProxyJump=equipo` o `-J equipo` y ese equipo está en el inventario.
//!
//! Cada equipo aparece una vez: en su grupo más concreto (el más profundo;
//! si empatan, el primero del fichero), como subcarpeta; todos sus grupos
//! pasan a ser etiquetas suyas.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde_json::Value as Json;

use super::{Failure, FailureKind, Found, Harvest, Inventory, MAX_HOSTS, Tools, yaml};
use crate::i18n::tr;
use crate::trf;

type Map = serde_json::Map<String, Json>;

/// Grupos que caben en un inventario.
const MAX_GROUPS: usize = 2_000;

/// Un grupo, tal como se ha leído.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Group {
    pub name: String,
    pub hosts: Vec<String>,
    pub children: Vec<String>,
    pub vars: Map,
}

/// Un inventario leído, antes de resolver las variables.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    /// Por orden de aparición; los dos primeros son `all` y `ungrouped`.
    pub groups: Vec<Group>,
    /// Los equipos, por orden de aparición.
    pub hosts: Vec<String>,
    pub host_vars: HashMap<String, Map>,
}

impl Default for Parsed {
    fn default() -> Self {
        Self {
            groups: ["all", "ungrouped"]
                .map(|name| Group {
                    name: name.into(),
                    ..Default::default()
                })
                .into(),
            hosts: vec![],
            host_vars: HashMap::new(),
        }
    }
}

impl Parsed {
    fn group(&mut self, name: &str) -> Result<usize, String> {
        if let Some(index) = self.groups.iter().position(|g| g.name == name) {
            return Ok(index);
        }
        if self.groups.len() >= MAX_GROUPS {
            return Err(trf!("tiene más de {max} grupos", max = MAX_GROUPS));
        }
        self.groups.push(Group {
            name: name.to_string(),
            ..Default::default()
        });
        Ok(self.groups.len() - 1)
    }

    fn add_host(&mut self, group: &str, host: &str, vars: Map) -> Result<(), String> {
        let index = self.group(group)?;
        if !self.host_vars.contains_key(host) {
            if self.hosts.len() >= MAX_HOSTS {
                return Err(trf!("tiene más de {max} equipos", max = MAX_HOSTS));
            }
            self.hosts.push(host.to_string());
        }
        let own = self.host_vars.entry(host.to_string()).or_default();
        own.extend(vars);
        let group = &mut self.groups[index];
        if !group.hosts.iter().any(|h| h == host) {
            group.hosts.push(host.to_string());
        }
        Ok(())
    }

    fn add_child(&mut self, parent: &str, child: &str) -> Result<(), String> {
        let parent = self.group(parent)?;
        self.group(child)?;
        let children = &mut self.groups[parent].children;
        if !children.iter().any(|c| c == child) {
            children.push(child.to_string());
        }
        Ok(())
    }
}

// ----------------------------------------------------------------------
// Rangos y puertos en los nombres
// ----------------------------------------------------------------------

const LETTERS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// Expande los rangos de un nombre (`web[01:10].example.com`, `db-[a:c]`,
/// `[1:9:2]`), varios si los hay. Un corchete que no es un rango se deja.
pub fn expand(pattern: &str) -> Result<Vec<String>, String> {
    let too_many = || {
        trf!(
            "«{pattern}» da más de {max} equipos",
            pattern,
            max = MAX_HOSTS
        )
    };
    let Some(open) = pattern.find('[') else {
        return Ok(vec![pattern.to_string()]);
    };
    let Some(close) = pattern[open..].find(']').map(|i| open + i) else {
        return Ok(vec![pattern.to_string()]);
    };
    let (head, inner, tail) = (
        &pattern[..open],
        &pattern[open + 1..close],
        &pattern[close + 1..],
    );
    let parts: Vec<&str> = inner.split(':').collect();
    let is_number = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let is_letter = |s: &str| s.len() == 1 && LETTERS.contains(s);
    if !(parts.len() == 2 || parts.len() == 3)
        || !(is_number(parts[1]) || is_letter(parts[1]))
        || parts.get(2).is_some_and(|s| !is_number(s))
    {
        // No es un rango (una IPv6 entre corchetes, por ejemplo).
        let rest = expand(tail)?;
        return Ok(rest
            .into_iter()
            .map(|r| format!("{head}[{inner}]{r}"))
            .collect());
    }
    let step: usize = match parts.get(2) {
        Some(step) => step
            .parse()
            .map_err(|_| trf!("paso no válido en «{pattern}»", pattern))?,
        None => 1,
    };
    if step == 0 {
        return Err(trf!("paso no válido en «{pattern}»", pattern));
    }
    let (begin, end) = (if parts[0].is_empty() { "0" } else { parts[0] }, parts[1]);
    let items: Vec<String> = if is_number(begin) && is_number(end) {
        let width = if begin.len() > 1 && begin.starts_with('0') {
            if begin.len() != end.len() {
                return Err(trf!(
                    "el rango de «{pattern}» debe tener el principio y el final con las mismas cifras",
                    pattern
                ));
            }
            begin.len()
        } else {
            0
        };
        let (b, e): (u64, u64) = (
            begin.parse().map_err(|_| too_many())?,
            end.parse().map_err(|_| too_many())?,
        );
        if b > e {
            return Err(trf!("el rango de «{pattern}» va hacia atrás", pattern));
        }
        if (e - b) / step as u64 >= MAX_HOSTS as u64 {
            return Err(too_many());
        }
        (b..=e)
            .step_by(step)
            .map(|n| format!("{n:0width$}"))
            .collect()
    } else if is_letter(begin) && is_letter(end) {
        let (b, e) = (
            LETTERS.find(begin).unwrap_or(0),
            LETTERS.find(end).unwrap_or(0),
        );
        if b > e {
            return Err(trf!("el rango de «{pattern}» va hacia atrás", pattern));
        }
        LETTERS[b..=e]
            .chars()
            .step_by(step)
            .map(String::from)
            .collect()
    } else {
        return Err(trf!("rango no válido en «{pattern}»", pattern));
    };
    let rest = expand(tail)?;
    if items.len().saturating_mul(rest.len()) > MAX_HOSTS {
        return Err(too_many());
    }
    Ok(items
        .iter()
        .flat_map(|item| rest.iter().map(move |r| format!("{head}{item}{r}")))
        .collect())
}

/// Separa el puerto de un nombre (`web:2222`, `[::1]:2222`).
fn split_port(pattern: &str) -> (String, Option<u16>) {
    if let Some(rest) = pattern.strip_prefix('[')
        && let Some((inner, port)) = rest.rsplit_once("]:")
        && inner.contains(':')
        && let Ok(port) = port.parse()
    {
        return (inner.to_string(), Some(port));
    }
    // Los «:» de dentro de los corchetes son de un rango.
    let mut depth = 0;
    let mut colons = vec![];
    for (i, c) in pattern.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ':' if depth == 0 => colons.push(i),
            _ => {}
        }
    }
    if let [at] = colons[..]
        && let Ok(port) = pattern[at + 1..].parse::<u16>()
        && at > 0
    {
        return (pattern[..at].to_string(), Some(port));
    }
    (pattern.to_string(), None)
}

/// Equipos de un patrón, con su puerto como variable.
fn hosts_of(pattern: &str) -> Result<(Vec<String>, Map), String> {
    let (name, port) = split_port(pattern);
    let mut vars = Map::new();
    if let Some(port) = port {
        vars.insert("ansible_port".into(), Json::from(port));
    }
    Ok((expand(&name)?, vars))
}

// ----------------------------------------------------------------------
// INI
// ----------------------------------------------------------------------

/// Trocea una línea como `shlex.split(…, comments=True)`: espacios,
/// comillas, barras y comentarios que empiezan una palabra.
fn shell_words(text: &str) -> Result<Vec<String>, String> {
    let mut words = vec![];
    let mut word: Option<String> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {
                if let Some(w) = word.take() {
                    words.push(w);
                }
            }
            '#' if word.is_none() => break,
            '\'' => {
                let w = word.get_or_insert_with(String::new);
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => w.push(c),
                        None => return Err(tr("comillas sin cerrar").into()),
                    }
                }
            }
            '"' => {
                let w = word.get_or_insert_with(String::new);
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(e @ ('"' | '\\' | '$' | '`')) => w.push(e),
                            Some(e) => {
                                w.push('\\');
                                w.push(e);
                            }
                            None => return Err(tr("comillas sin cerrar").into()),
                        },
                        Some(c) => w.push(c),
                        None => return Err(tr("comillas sin cerrar").into()),
                    }
                }
            }
            '\\' => {
                if let Some(e) = chars.next() {
                    word.get_or_insert_with(String::new).push(e);
                }
            }
            c => word.get_or_insert_with(String::new).push(c),
        }
    }
    if let Some(w) = word {
        words.push(w);
    }
    Ok(words)
}

/// Un valor de un INI como lo entiende Ansible (`ast.literal_eval`):
/// números, `True`/`False`/`None`, textos entre comillas; si no, el texto.
fn literal(text: &str) -> Json {
    let t = text.trim();
    match t {
        "True" => return Json::Bool(true),
        "False" => return Json::Bool(false),
        "None" => return Json::Null,
        _ => {}
    }
    let digits = t.strip_prefix(['-', '+']).unwrap_or(t);
    let leading_zero = digits.len() > 1 && digits.starts_with('0');
    if !digits.is_empty()
        && !leading_zero
        && digits.chars().all(|c| c.is_ascii_digit() || c == '_')
        && !digits.starts_with('_')
        && let Ok(n) = t.replace('_', "").parse::<i64>()
    {
        return Json::from(n);
    }
    if digits.chars().any(|c| c.is_ascii_digit())
        && digits
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '-' | '+'))
        && (digits.contains('.') || digits.contains(['e', 'E']))
        && let Ok(f) = t.parse::<f64>()
        && let Some(n) = serde_json::Number::from_f64(f)
    {
        return Json::Number(n);
    }
    for q in ['\'', '"'] {
        if t.len() >= 2 && t.starts_with(q) && t.ends_with(q) {
            let inner = &t[1..t.len() - 1];
            if !inner.contains(q) || inner.contains('\\') {
                return Json::String(inner.replace(&format!("\\{q}"), &q.to_string()));
            }
        }
    }
    if (t.starts_with('[') || t.starts_with('{'))
        && let Ok(value) = serde_json::from_str::<Json>(t)
    {
        return value;
    }
    Json::String(t.to_string())
}

/// Lee un inventario INI.
pub fn parse_ini(text: &str) -> Result<Parsed, String> {
    enum Section {
        Hosts(String),
        Vars(String),
        Children(String),
    }
    let mut parsed = Parsed::default();
    let mut section = Section::Hosts("ungrouped".into());
    for (index, raw) in text.lines().enumerate() {
        let at = |e: String| trf!("línea {n}: {error}", n = index + 1, error = e);
        let line = raw.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            let Some(end) = rest.find(']') else {
                return Err(at(tr("sección sin cerrar").into()));
            };
            let after = rest[end + 1..].trim();
            if !after.is_empty() && !after.starts_with(['#', ';']) {
                return Err(at(tr("texto de más tras la sección").into()));
            }
            let header = &rest[..end];
            let (name, kind) = header.split_once(':').unwrap_or((header, "hosts"));
            if name.is_empty() || name.contains(char::is_whitespace) {
                return Err(at(trf!("nombre de grupo no válido: «{name}»", name)));
            }
            parsed.group(name).map_err(at)?;
            section = match kind {
                "hosts" => Section::Hosts(name.into()),
                "vars" => Section::Vars(name.into()),
                "children" => Section::Children(name.into()),
                other => {
                    return Err(at(trf!(
                        "la sección [{name}:{other}] no es de ningún tipo conocido",
                        name,
                        other
                    )));
                }
            };
            continue;
        }
        match &section {
            Section::Hosts(group) => {
                let words = shell_words(line).map_err(at)?;
                let Some((pattern, assignments)) = words.split_first() else {
                    continue;
                };
                let mut vars = Map::new();
                for assignment in assignments {
                    let Some((key, value)) = assignment.split_once('=') else {
                        return Err(at(trf!(
                            "se esperaba «variable=valor» y hay «{word}»",
                            word = assignment
                        )));
                    };
                    vars.insert(key.to_string(), literal(value));
                }
                let (hosts, port) = hosts_of(pattern).map_err(at)?;
                for host in hosts {
                    let mut own = port.clone();
                    own.extend(vars.clone());
                    parsed.add_host(group, &host, own).map_err(at)?;
                }
            }
            Section::Vars(group) => {
                let Some((key, value)) = line.split_once('=') else {
                    return Err(at(trf!(
                        "se esperaba «variable=valor» y hay «{word}»",
                        word = line
                    )));
                };
                let index = parsed.group(group).map_err(at)?;
                parsed.groups[index]
                    .vars
                    .insert(key.trim().to_string(), literal(value.trim()));
            }
            Section::Children(group) => {
                let words = shell_words(line).map_err(at)?;
                let [child] = &words[..] else {
                    return Err(at(trf!("nombre de grupo no válido: «{name}»", name = line)));
                };
                parsed.add_child(group, child).map_err(at)?;
            }
        }
    }
    Ok(parsed)
}

// ----------------------------------------------------------------------
// YAML y JSON
// ----------------------------------------------------------------------

fn vars_of(value: &yaml::Value) -> Map {
    match value.to_json() {
        Json::Object(map) => map,
        _ => Map::new(),
    }
}

fn yaml_group(
    parsed: &mut Parsed,
    name: &str,
    data: &yaml::Value,
    depth: usize,
) -> Result<(), String> {
    if depth > super::MAX_DEPTH * 4 {
        return Err(tr("tiene demasiados niveles de grupos").into());
    }
    parsed.group(name)?;
    match data {
        yaml::Value::Null => Ok(()),
        yaml::Value::Map(_) => {
            for (key, value) in data.entries() {
                match key {
                    "vars" => {
                        if !value.is_null() && !matches!(value, yaml::Value::Map(_)) {
                            return Err(trf!(
                                "las variables del grupo «{name}» no son un mapa",
                                name
                            ));
                        }
                        let index = parsed.group(name)?;
                        parsed.groups[index].vars.extend(vars_of(value));
                    }
                    "children" => {
                        if !value.is_null() && !matches!(value, yaml::Value::Map(_)) {
                            return Err(trf!(
                                "los subgrupos del grupo «{name}» no son un mapa",
                                name
                            ));
                        }
                        for (child, child_data) in value.entries() {
                            yaml_group(parsed, child, child_data, depth + 1)?;
                            parsed.add_child(name, child)?;
                        }
                    }
                    "hosts" => {
                        if !value.is_null() && !matches!(value, yaml::Value::Map(_)) {
                            return Err(trf!(
                                "los equipos del grupo «{name}» no son un mapa",
                                name
                            ));
                        }
                        for (pattern, host_vars) in value.entries() {
                            let (hosts, port) = hosts_of(pattern)?;
                            for host in hosts {
                                let mut own = port.clone();
                                own.extend(vars_of(host_vars));
                                parsed.add_host(name, &host, own)?;
                            }
                        }
                    }
                    // (Ansible avisa y lo ignora.)
                    _ => {}
                }
            }
            Ok(())
        }
        _ => Err(trf!("el grupo «{name}» no es un mapa", name)),
    }
}

/// Lee un inventario YAML ya leído como documento.
pub fn parse_yaml(doc: &yaml::Value) -> Result<Parsed, String> {
    let mut parsed = Parsed::default();
    match doc {
        yaml::Value::Null => {}
        yaml::Value::Map(_) => {
            for (name, data) in doc.entries() {
                yaml_group(&mut parsed, name, data, 0)?;
            }
        }
        _ => return Err(tr("no es un inventario: debería empezar por los grupos").into()),
    }
    Ok(parsed)
}

/// Lee la salida de `ansible-inventory --list`.
pub fn parse_list(doc: &yaml::Value) -> Result<Parsed, String> {
    let yaml::Value::Map(_) = doc else {
        return Err(tr("no es la salida de ansible-inventory").into());
    };
    let mut parsed = Parsed::default();
    let mut host_vars: Vec<(String, Map)> = vec![];
    for (key, value) in doc.entries() {
        if key == "_meta" {
            if let Some(vars) = value.get("hostvars") {
                for (host, own) in vars.entries() {
                    host_vars.push((host.to_string(), vars_of(own)));
                }
            }
            continue;
        }
        parsed.group(key)?;
        let (hosts, children) = match value {
            // Forma corta de los inventarios dinámicos: la lista de equipos.
            yaml::Value::Seq(_) => (Some(value), None),
            _ => (value.get("hosts"), value.get("children")),
        };
        for host in hosts.into_iter().flat_map(seq_texts) {
            parsed.add_host(key, &host, Map::new())?;
        }
        for child in children.into_iter().flat_map(seq_texts) {
            parsed.add_child(key, &child)?;
        }
        if let Some(vars) = value.get("vars") {
            let index = parsed.group(key)?;
            parsed.groups[index].vars.extend(vars_of(vars));
        }
    }
    for (host, vars) in host_vars {
        if let Some(own) = parsed.host_vars.get_mut(&host) {
            own.extend(vars);
        }
    }
    Ok(parsed)
}

fn seq_texts(value: &yaml::Value) -> Vec<String> {
    match value {
        yaml::Value::Seq(items) => items.iter().filter_map(yaml::Value::scalar_text).collect(),
        _ => vec![],
    }
}

/// Lo que hay en un fichero de inventario.
pub enum Format {
    Parsed(Parsed),
    /// Es la configuración de un plugin de inventario: lo lee
    /// `ansible-inventory`.
    Plugin,
}

/// Lee un fichero de inventario, sea INI o YAML (o JSON, que también es
/// YAML).
pub fn parse_text(text: &str) -> Result<Format, String> {
    let first = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with(';'))
        .unwrap_or_default();
    let looks_yaml = first.starts_with("---")
        || first.starts_with('{')
        || (!first.starts_with('[') && first.ends_with(':'))
        || (!first.starts_with('[') && first.contains(": "));
    let as_yaml = || -> Result<Format, String> {
        let doc = if first.starts_with('{') {
            serde_json::from_str::<yaml::Value>(text)
                .or_else(|_| yaml::parse(text).map_err(yaml_error))?
        } else {
            yaml::parse(text).map_err(yaml_error)?
        };
        if doc.get("plugin").is_some() {
            return Ok(Format::Plugin);
        }
        parse_yaml(&doc).map(Format::Parsed)
    };
    let as_ini = || parse_ini(text).map(Format::Parsed);
    // Como Ansible: si no es lo que parece, se prueba lo otro; el error que
    // se da es el de lo que parecía.
    if looks_yaml {
        as_yaml().or_else(|e| as_ini().map_err(|_| e))
    } else {
        as_ini().or_else(|e| as_yaml().map_err(|_| e))
    }
}

fn yaml_error(e: yaml::Error) -> String {
    trf!("línea {n}: {error}", n = e.line, error = tr(e.message))
}

// ----------------------------------------------------------------------
// Resolver: grupos, variables y dónde va cada equipo
// ----------------------------------------------------------------------

/// Un equipo con sus variables ya resueltas.
#[derive(Debug, Clone, PartialEq)]
pub struct Host {
    pub name: String,
    pub vars: Map,
    /// Todos sus grupos (también los de arriba), sin `all` ni
    /// `ungrouped`, por orden de aparición.
    pub groups: Vec<String>,
    /// Subcarpetas donde va, de fuera a dentro.
    pub path: Vec<String>,
}

/// Resuelve las variables de cada equipo como Ansible.
pub fn resolve(parsed: &Parsed) -> Result<Vec<Host>, String> {
    let groups = &parsed.groups;
    let n = groups.len();
    let index: HashMap<&str, usize> = groups
        .iter()
        .enumerate()
        .map(|(i, g)| (g.name.as_str(), i))
        .collect();
    let (all, ungrouped) = (index["all"], index["ungrouped"]);
    let mut parents: Vec<Vec<usize>> = vec![vec![]; n];
    for (gi, group) in groups.iter().enumerate() {
        for child in &group.children {
            let ci = index[child.as_str()];
            if ci == all {
                return Err(tr("el grupo «all» no puede ser subgrupo de otro").into());
            }
            if !parents[ci].contains(&gi) {
                parents[ci].push(gi);
            }
        }
    }
    for (gi, own) in parents.iter_mut().enumerate() {
        if gi != all && own.is_empty() {
            own.push(all);
        }
    }
    // Profundidad: el camino más largo desde `all` (los ciclos, fuera).
    let mut depth: Vec<Option<usize>> = vec![None; n];
    fn depth_of(
        g: usize,
        all: usize,
        parents: &[Vec<usize>],
        depth: &mut [Option<usize>],
        visiting: &mut Vec<usize>,
    ) -> Result<usize, ()> {
        if g == all {
            return Ok(0);
        }
        if let Some(d) = depth[g] {
            return Ok(d);
        }
        if visiting.contains(&g) {
            return Err(());
        }
        visiting.push(g);
        let mut best = 0;
        for p in &parents[g] {
            best = best.max(depth_of(*p, all, parents, depth, visiting)? + 1);
        }
        visiting.pop();
        depth[g] = Some(best);
        Ok(best)
    }
    for (g, group) in groups.iter().enumerate() {
        depth_of(g, all, &parents, &mut depth, &mut vec![]).map_err(|_| {
            trf!(
                "los subgrupos de «{name}» forman un bucle",
                name = group.name
            )
        })?;
    }
    let depth: Vec<usize> = depth.into_iter().map(|d| d.unwrap_or(0)).collect();
    let priority: Vec<i64> = groups
        .iter()
        .map(|g| match g.vars.get("ansible_group_priority") {
            Some(Json::Number(n)) => n.as_i64().unwrap_or(1),
            Some(Json::String(s)) => s.trim().parse().unwrap_or(1),
            _ => 1,
        })
        .collect();
    // Grupos directos de cada equipo.
    let mut direct: HashMap<&str, Vec<usize>> = HashMap::new();
    for (gi, group) in groups.iter().enumerate() {
        for host in &group.hosts {
            direct.entry(host.as_str()).or_default().push(gi);
        }
    }
    let ancestors = |start: &[usize]| -> Vec<usize> {
        let mut seen = vec![false; n];
        let mut stack: Vec<usize> = start.to_vec();
        while let Some(g) = stack.pop() {
            if std::mem::replace(&mut seen[g], true) {
                continue;
            }
            stack.extend(parents[g].iter().copied());
        }
        (0..n).filter(|g| seen[*g]).collect()
    };
    let chain = |start: usize| -> Vec<String> {
        let mut path = vec![];
        let mut current = start;
        let mut seen = vec![false; n];
        while current != all && current != ungrouped && !std::mem::replace(&mut seen[current], true)
        {
            path.push(groups[current].name.clone());
            match parents[current].iter().find(|p| **p != all) {
                Some(p) => current = *p,
                None => break,
            }
        }
        path.reverse();
        path.truncate(super::MAX_DEPTH);
        path
    };
    let mut out = vec![];
    for host in &parsed.hosts {
        let mut own: Vec<usize> = direct
            .get(host.as_str())
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|g| *g != all)
            .collect();
        if own.is_empty() {
            own.push(ungrouped);
        } else if own.len() > 1 {
            own.retain(|g| *g != ungrouped);
        }
        let mut member = ancestors(&own);
        member.sort_by(|a, b| {
            (depth[*a], priority[*a], &groups[*a].name).cmp(&(
                depth[*b],
                priority[*b],
                &groups[*b].name,
            ))
        });
        let mut vars = Map::new();
        for g in &member {
            for (key, value) in &groups[*g].vars {
                if key != "ansible_group_priority" {
                    vars.insert(key.clone(), value.clone());
                }
            }
        }
        if let Some(own_vars) = parsed.host_vars.get(host) {
            vars.extend(own_vars.clone());
        }
        let mut in_order = ancestors(&own);
        in_order.retain(|g| *g != all && *g != ungrouped);
        let place = own
            .iter()
            .copied()
            .filter(|g| *g != ungrouped)
            .max_by(|a, b| depth[*a].cmp(&depth[*b]).then(b.cmp(a)));
        out.push(Host {
            name: host.clone(),
            vars,
            groups: in_order.iter().map(|g| groups[*g].name.clone()).collect(),
            path: place.map(chain).unwrap_or_default(),
        });
    }
    Ok(out)
}

// ----------------------------------------------------------------------
// De Ansible a equipos
// ----------------------------------------------------------------------

fn text_var(vars: &Map, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| match vars.get(*name)? {
        Json::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Json::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

/// El salto de `ansible_ssh_common_args`, solo si es exactamente
/// `-o ProxyJump=equipo` o `-J equipo` (un único salto, sin nada más).
/// Devuelve el nombre del equipo, en minúsculas.
pub fn proxy_jump(args: &str) -> Option<String> {
    let words: Vec<&str> = args.split_whitespace().collect();
    let value = match words[..] {
        ["-J", value] => value,
        ["-o", option] => strip_option(option)?,
        [single] => single
            .strip_prefix("-o")
            .and_then(strip_option)
            .or_else(|| single.strip_prefix("-J").filter(|v| !v.is_empty()))?,
        _ => return None,
    };
    let host = value.rsplit_once('@').map_or(
        value,
        |(user, host)| {
            if user.is_empty() { "" } else { host }
        },
    );
    let host = match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => name,
        _ => host,
    };
    (super::valid_host(host) && !host.contains(':')).then(|| host.to_lowercase())
}

fn strip_option(option: &str) -> Option<&str> {
    let (name, value) = option.split_once('=')?;
    name.eq_ignore_ascii_case("proxyjump").then_some(value)
}

/// Los equipos de un inventario ya resuelto.
pub fn to_harvest(hosts: &[Host]) -> Harvest {
    let mut harvest = Harvest::default();
    let mut jumps: Vec<Option<String>> = vec![];
    for host in hosts {
        let vars = &host.vars;
        let address = text_var(vars, &["ansible_host", "ansible_ssh_host"])
            .unwrap_or_else(|| host.name.clone());
        let port = match vars.get("ansible_port").or(vars.get("ansible_ssh_port")) {
            Some(Json::Number(n)) => n.as_u64().and_then(|p| u16::try_from(p).ok()),
            Some(Json::String(s)) => s.trim().parse().ok(),
            _ => None,
        }
        .unwrap_or(0);
        let wanted = ["ansible_ssh_common_args", "ansible_ssh_extra_args"]
            .iter()
            .filter_map(|name| text_var(vars, &[name]))
            .collect::<Vec<_>>();
        let jump = wanted.iter().find_map(|args| proxy_jump(args));
        let mentions_jump = wanted.iter().any(|args| {
            let lower = args.to_lowercase();
            lower.contains("proxy") || lower.contains("-j")
        });
        if jump.is_none() && mentions_jump {
            harvest.unresolved_jumps += 1;
        }
        jumps.push(jump);
        harvest.hosts.push(Found {
            key: host.name.clone(),
            name: host.name.clone(),
            host: address,
            port,
            username: text_var(vars, &["ansible_user", "ansible_ssh_user"])
                .filter(|u| !u.contains("{{"))
                .unwrap_or_default(),
            key_path: text_var(
                vars,
                &["ansible_ssh_private_key_file", "ansible_private_key_file"],
            )
            .filter(|k| !k.contains("{{"))
            .unwrap_or_default(),
            tags: host.groups.clone(),
            groups: host.path.clone(),
            ..Default::default()
        });
    }
    // El salto, si es otro equipo del inventario (por nombre o dirección).
    let names: BTreeMap<String, String> = harvest
        .hosts
        .iter()
        .flat_map(|f| {
            [
                (f.name.to_lowercase(), f.key.clone()),
                (f.host.to_lowercase(), f.key.clone()),
            ]
        })
        .rev()
        .collect();
    for (found, jump) in harvest.hosts.iter_mut().zip(jumps) {
        let Some(jump) = jump else {
            continue;
        };
        match names.get(&jump) {
            Some(key) if *key != found.key => found.jump = Some(key.clone()),
            _ => harvest.unresolved_jumps += 1,
        }
    }
    harvest
}

// ----------------------------------------------------------------------
// Preguntar
// ----------------------------------------------------------------------

/// La ruta del inventario, completa.
fn source_path(inventory: &Inventory) -> Option<PathBuf> {
    let text = inventory.path.trim();
    if text.is_empty() {
        return None;
    }
    let path = crate::paths::expand_tilde(text);
    Some(std::path::absolute(&path).unwrap_or(path))
}

/// `true` si el inventario lo lee `ansible-inventory` (un directorio, un
/// programa o si se ha pedido); un fichero suelto lo leemos nosotros.
pub fn needs_tool(inventory: &Inventory) -> bool {
    if inventory.use_ansible {
        return true;
    }
    let Some(path) = source_path(inventory) else {
        return false;
    };
    path.is_dir() || is_script(&path)
}

/// Un inventario dinámico: un programa ejecutable.
fn is_script(path: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

/// Argumentos de `ansible-inventory`.
pub fn args(inventory: &Inventory) -> Vec<String> {
    let path = source_path(inventory)
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    vec!["-i".into(), path, "--list".into()]
}

/// Variables para que `ansible-inventory` no pinte colores y falle (en
/// lugar de devolver un inventario vacío) si no entiende la fuente.
const ANSIBLE_ENV: [(&str, &str); 4] = [
    ("ANSIBLE_NOCOLOR", "1"),
    ("ANSIBLE_FORCE_COLOR", "0"),
    ("ANSIBLE_INVENTORY_UNPARSED_FAILED", "True"),
    ("ANSIBLE_DEPRECATION_WARNINGS", "False"),
];

/// Pregunta a un inventario de Ansible.
pub fn harvest(inventory: &Inventory, tools: &Tools) -> Result<Harvest, Failure> {
    let Some(path) = source_path(inventory) else {
        return Err(Failure::source(tr(
            "Indica el fichero o el directorio del inventario",
        )));
    };
    if !path.exists() {
        return Err(Failure::source(trf!(
            "{path} no existe en este equipo",
            path = path.display()
        )));
    }
    let parsed = if needs_tool(inventory) {
        with_tool(inventory, tools)?
    } else {
        let data = crate::sync::read_limited(&path, super::MAX_FILE).map_err(|e| {
            Failure::source(trf!(
                "No se pudo leer {path}: {e}",
                path = path.display(),
                e
            ))
        })?;
        let text = String::from_utf8(data).map_err(|_| {
            Failure::source(trf!(
                "{path} no es un fichero de texto",
                path = path.display()
            ))
        })?;
        match parse_text(&text) {
            Ok(Format::Parsed(parsed)) => parsed,
            Ok(Format::Plugin) => with_tool(inventory, tools)?,
            Err(e) => return Err(Failure::source(e)),
        }
    };
    let hosts = resolve(&parsed).map_err(Failure::source)?;
    Ok(to_harvest(&hosts))
}

fn with_tool(inventory: &Inventory, tools: &Tools) -> Result<Parsed, Failure> {
    let args = args(inventory);
    let output = tools.run("ansible-inventory", &args, &ANSIBLE_ENV)?;
    let shown = super::run::display("ansible-inventory", &args);
    let doc: yaml::Value = serde_json::from_slice(&output)
        .map_err(|e| Failure::bad_output("ansible-inventory", &shown, e.to_string()))?;
    parse_list(&doc).map_err(|e| Failure {
        kind: FailureKind::BadOutput,
        tool: "ansible-inventory".into(),
        command: shown,
        code: None,
        detail: e,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host<'a>(hosts: &'a [Host], name: &str) -> &'a Host {
        hosts
            .iter()
            .find(|h| h.name == name)
            .unwrap_or_else(|| panic!("falta {name}"))
    }

    fn var(host: &Host, name: &str) -> Option<String> {
        host.vars.get(name).map(|v| match v {
            Json::String(s) => s.clone(),
            other => other.to_string(),
        })
    }

    /// El mismo inventario que se ha pasado por `ansible-inventory --list`
    /// (ansible-core 2.16): lo que se comprueba es lo que dio.
    const INI: &str = "# comentario
mail.example.com ansible_port=2200

[web]
web[01:03].example.com
db-[a:c].example.com ansible_user=dbadmin
foo ansible_host=10.0.0.5 ansible_ssh_common_args='-o ProxyJump=bastion'

[db]
db-a.example.com ansible_port=5432

[prod:children]
web
db

[prod:vars]
ansible_user=deploy
ansible_ssh_private_key_file=~/.ssh/prod

[web:vars]
ansible_user=www
http_port = 80

[eu]
web01.example.com

[eu:vars]
ansible_user=eu-user

[all:vars]
ansible_port=22
";

    #[test]
    fn ini_inventories_resolve_like_ansible() {
        let parsed = parse_ini(INI).unwrap();
        let hosts = resolve(&parsed).unwrap();
        let names: Vec<&str> = hosts.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "mail.example.com",
                "web01.example.com",
                "web02.example.com",
                "web03.example.com",
                "db-a.example.com",
                "db-b.example.com",
                "db-c.example.com",
                "foo"
            ]
        );
        let mail = host(&hosts, "mail.example.com");
        assert_eq!(var(mail, "ansible_port").as_deref(), Some("2200"));
        assert!(mail.groups.is_empty() && mail.path.is_empty());
        // web01: eu (profundidad 1), prod (1) y web (2): gana web.
        let web01 = host(&hosts, "web01.example.com");
        assert_eq!(var(web01, "ansible_user").as_deref(), Some("www"));
        assert_eq!(var(web01, "ansible_port").as_deref(), Some("22"));
        assert_eq!(var(web01, "http_port").as_deref(), Some("80"));
        assert_eq!(web01.groups, ["web", "prod", "eu"]);
        assert_eq!(web01.path, ["prod", "web"]);
        let dba = host(&hosts, "db-a.example.com");
        assert_eq!(var(dba, "ansible_port").as_deref(), Some("5432"));
        assert_eq!(var(dba, "ansible_user").as_deref(), Some("dbadmin"));
        assert_eq!(
            var(dba, "ansible_ssh_private_key_file").as_deref(),
            Some("~/.ssh/prod")
        );
        // En web y en db, igual de hondos: el primero.
        assert_eq!(dba.path, ["prod", "web"]);
        let foo = host(&hosts, "foo");
        assert_eq!(
            var(foo, "ansible_ssh_common_args").as_deref(),
            Some("-o ProxyJump=bastion")
        );
        let harvest = to_harvest(&hosts);
        let foo = harvest.hosts.iter().find(|f| f.key == "foo").unwrap();
        assert_eq!((foo.host.as_str(), foo.port), ("10.0.0.5", 22));
        assert_eq!(foo.username, "www");
        assert_eq!(foo.key_path, "~/.ssh/prod");
        // «bastion» no está en el inventario: no hay salto.
        assert_eq!(foo.jump, None);
        assert_eq!(harvest.unresolved_jumps, 1);
    }

    /// También pasado por `ansible-inventory --list`.
    const YAML: &str = "---
all:
  vars:
    ansible_user: todos
  hosts:
    mail.example.com:
      ansible_port: 2200
    \"suelto.example.com\": ~
  children:
    webservers:
      hosts:
        web[01:02].example.com:
        foo.example.com: { ansible_host: 192.0.2.10, ansible_port: \"2222\" }
      vars:
        ansible_user: www
        lista: [1, 2, 3]
        texto: |
          varias
          líneas
    dbservers:
      children:
        primary:
          hosts:
            db1.example.com:
              ansible_ssh_private_key_file: ~/.ssh/db
              ansible_ssh_common_args: \"-o ProxyJump=deploy@web01.example.com:2222\"
        replicas:
          hosts:
            db[2:3].example.com:
      vars:
        ansible_user: postgres
    prod:
      children:
        webservers:
        dbservers:
      vars:
        entorno: prod
        ansible_group_priority: 10
";

    #[test]
    fn yaml_inventories_resolve_like_ansible() {
        let Format::Parsed(parsed) = parse_text(YAML).unwrap() else {
            panic!("no es un plugin")
        };
        let hosts = resolve(&parsed).unwrap();
        assert_eq!(hosts.len(), 8);
        let mail = host(&hosts, "mail.example.com");
        assert_eq!(var(mail, "ansible_user").as_deref(), Some("todos"));
        assert_eq!(var(mail, "ansible_port").as_deref(), Some("2200"));
        let foo = host(&hosts, "foo.example.com");
        assert_eq!(var(foo, "ansible_port").as_deref(), Some("2222"));
        assert_eq!(var(foo, "ansible_user").as_deref(), Some("www"));
        assert_eq!(var(foo, "entorno").as_deref(), Some("prod"));
        assert_eq!(var(foo, "texto").as_deref(), Some("varias\nlíneas\n"));
        assert!(foo.vars.get("ansible_group_priority").is_none());
        assert_eq!(foo.path, ["prod", "webservers"]);
        let db1 = host(&hosts, "db1.example.com");
        assert_eq!(var(db1, "ansible_user").as_deref(), Some("postgres"));
        assert_eq!(db1.path, ["prod", "dbservers", "primary"]);
        assert_eq!(db1.groups, ["dbservers", "primary", "prod"]);
        let harvest = to_harvest(&hosts);
        let db1 = harvest
            .hosts
            .iter()
            .find(|f| f.key == "db1.example.com")
            .unwrap();
        assert_eq!(db1.jump.as_deref(), Some("web01.example.com"));
        assert_eq!(db1.key_path, "~/.ssh/db");
        assert_eq!(harvest.unresolved_jumps, 0);
        // La configuración de un plugin no es un inventario: va a
        // ansible-inventory.
        assert!(matches!(
            parse_text("plugin: amazon.aws.aws_ec2\nregions: [eu-west-1]\n").unwrap(),
            Format::Plugin
        ));
    }

    #[test]
    fn ranges_and_ports() {
        assert_eq!(
            expand("web[01:03].x").unwrap(),
            ["web01.x", "web02.x", "web03.x"]
        );
        assert_eq!(expand("db-[a:c]").unwrap(), ["db-a", "db-b", "db-c"]);
        assert_eq!(expand("n[1:9:4]").unwrap(), ["n1", "n5", "n9"]);
        assert_eq!(expand("[:2]").unwrap(), ["0", "1", "2"]);
        assert_eq!(
            expand("r[1:2]-[a:b]").unwrap(),
            ["r1-a", "r1-b", "r2-a", "r2-b"]
        );
        assert_eq!(expand("[fe80::1]").unwrap(), ["[fe80::1]"]);
        assert!(expand("w[01:100]").is_err());
        assert!(expand("w[9:1]").is_err());
        assert!(expand("w[1:999999999]").is_err());
        assert!(expand("w[1:10:0]").is_err());
        assert_eq!(split_port("web:2222"), ("web".into(), Some(2222)));
        assert_eq!(
            split_port("web[01:02]:2222"),
            ("web[01:02]".into(), Some(2222))
        );
        assert_eq!(split_port("[::1]:2222"), ("::1".into(), Some(2222)));
        assert_eq!(split_port("fe80::1"), ("fe80::1".into(), None));
        assert_eq!(split_port("web[01:02]"), ("web[01:02]".into(), None));
    }

    #[test]
    fn ini_values_and_errors() {
        assert_eq!(literal("80"), Json::from(80));
        assert_eq!(literal("'-o x'"), Json::from("-o x"));
        assert_eq!(literal("True"), Json::Bool(true));
        assert_eq!(literal("yes"), Json::from("yes"));
        assert_eq!(literal("0755"), Json::from("0755"));
        assert_eq!(literal("[1, 2]"), serde_json::json!([1, 2]));
        assert_eq!(
            shell_words("h a='b c' d=\"e \\\"f\\\"\" # comentario").unwrap(),
            ["h", "a=b c", "d=e \"f\""]
        );
        assert!(parse_ini("[web\nx\n").is_err());
        assert!(parse_ini("[web:raro]\n").is_err());
        let e = parse_ini("[web]\nh1 sin-igual\n").unwrap_err();
        assert!(e.starts_with("línea 2"), "{e}");
        // Bucles de subgrupos.
        let parsed = parse_ini("[a:children]\nb\n[b:children]\na\n").unwrap();
        assert!(resolve(&parsed).unwrap_err().contains("bucle"));
    }

    #[test]
    fn jumps_only_from_strict_patterns() {
        assert_eq!(
            proxy_jump("-o ProxyJump=bastion").as_deref(),
            Some("bastion")
        );
        assert_eq!(
            proxy_jump("-oProxyJump=ana@Bastion:2222").as_deref(),
            Some("bastion")
        );
        assert_eq!(
            proxy_jump("-J bastion.example.com").as_deref(),
            Some("bastion.example.com")
        );
        for doubtful in [
            "-o ProxyCommand=\"ssh -W %h:%p bastion\"",
            "-o ProxyJump=a,b",
            "-o ProxyJump=bastion -o StrictHostKeyChecking=no",
            "-o ProxyJump=-oProxyCommand=x",
            "-o ProxyJump=$(touch /tmp/x)",
            "",
        ] {
            assert_eq!(proxy_jump(doubtful), None, "{doubtful}");
        }
    }

    #[test]
    fn what_ansible_inventory_prints_is_understood() {
        let json = r#"{"_meta": {"hostvars": {"a": {"ansible_host": "10.0.0.1", "ansible_user": "x"}}},
            "all": {"children": ["ungrouped", "web"]},
            "web": {"hosts": ["a"]},
            "ungrouped": {"hosts": ["b"]},
            "corto": ["c"]}"#;
        let doc: yaml::Value = serde_json::from_str(json).unwrap();
        let hosts = resolve(&parse_list(&doc).unwrap()).unwrap();
        let harvest = to_harvest(&hosts);
        assert_eq!(
            harvest
                .hosts
                .iter()
                .map(|f| f.key.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        assert_eq!(harvest.hosts[0].host, "10.0.0.1");
        assert_eq!(harvest.hosts[0].groups, ["web"]);
        assert_eq!(harvest.hosts[2].groups, ["corto"]);
    }
}
