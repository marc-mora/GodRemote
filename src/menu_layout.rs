//! Disposición de la barra superior: qué botones y menús lleva, en qué
//! orden, cuáles van juntos en un grupo con nombre (un menú desplegable; un
//! grupo dentro de otro es un submenú) y cuáles están ocultos. Se elige en
//! ⚙ Ajustes → Menú (`ui::menu_editor`) y la pinta `ui::menu_bar`.
//!
//! Se guarda en los ajustes (clave «barra_superior») y viaja con la
//! sincronización. Sin elementos es la de fábrica, la barra de siempre: así
//! quien no la toca recibe lo que cambie en las versiones nuevas.
//!
//! Reglas:
//! - Los botones de fábrica no se borran, solo se ocultan. Si falta alguno
//!   (uno que traiga una versión nueva, o un fichero editado a mano), se pone
//!   detrás del que le precede en la barra de fábrica.
//! - ⚙ Ajustes no se puede ocultar. Si aun así queda fuera de la vista
//!   (dentro de un grupo oculto), sale al final de la barra.
//! - Lo que esta versión no entiende (elementos de una versión más nueva) se
//!   conserva tal cual y no se pinta.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::mark;

/// Los botones y menús de fábrica de la barra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    Session,
    /// «📁 Carpeta» con su flecha (carpeta de inventario).
    Folder,
    /// «💻 Terminal local» con su flecha (otras shells, contenedores).
    LocalTerminal,
    Keys,
    Snippets,
    Tools,
    Tunnels,
    Workspaces,
    Themes,
    Settings,
    Vault,
}

impl Builtin {
    /// En el orden de la barra de fábrica.
    pub const ALL: [Builtin; 11] = [
        Builtin::Session,
        Builtin::Folder,
        Builtin::LocalTerminal,
        Builtin::Keys,
        Builtin::Snippets,
        Builtin::Tools,
        Builtin::Tunnels,
        Builtin::Workspaces,
        Builtin::Themes,
        Builtin::Settings,
        Builtin::Vault,
    ];

    /// Nombre con el que se guarda (no se traduce).
    pub fn id(self) -> &'static str {
        match self {
            Builtin::Session => "sesion",
            Builtin::Folder => "carpeta",
            Builtin::LocalTerminal => "terminal_local",
            Builtin::Keys => "claves",
            Builtin::Snippets => "snippets",
            Builtin::Tools => "herramientas",
            Builtin::Tunnels => "tuneles",
            Builtin::Workspaces => "espacios",
            Builtin::Themes => "temas",
            Builtin::Settings => "ajustes",
            Builtin::Vault => "baul",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.id() == id)
    }

    /// Su texto en la barra (sin traducir: `tr` al pintarlo).
    pub fn label(self) -> &'static str {
        match self {
            Builtin::Session => mark!("➕ Sesión"),
            Builtin::Folder => mark!("📁 Carpeta"),
            Builtin::LocalTerminal => mark!("💻 Terminal local"),
            Builtin::Keys => mark!("🔑 Claves"),
            Builtin::Snippets => mark!("⚡ Snippets"),
            Builtin::Tools => mark!("🛠 Herramientas"),
            Builtin::Tunnels => mark!("🔀 Túneles"),
            Builtin::Workspaces => mark!("📑 Espacios"),
            Builtin::Themes => mark!("🎨 Temas"),
            Builtin::Settings => mark!("⚙ Ajustes"),
            Builtin::Vault => mark!("🔐 Baúl"),
        }
    }
}

/// Niveles de grupos: un grupo en la barra es el primero; uno dentro de él
/// (un submenú), el segundo…
pub const MAX_DEPTH: usize = 4;
/// Elementos como mucho, contando los de dentro de los grupos.
pub const MAX_ENTRIES: usize = 256;
/// Largo del nombre de un grupo, en caracteres.
pub const MAX_NAME: usize = 40;
/// Largo del icono de un grupo, en caracteres (un emoji puede llevar
/// varios).
const MAX_ICON: usize = 8;
/// Largo del nombre guardado de un botón o una acción.
const MAX_ID: usize = 64;
/// Lo que ocupa (en JSON) un elemento desconocido que se conserva.
const MAX_UNKNOWN: usize = 4096;
/// Claves desconocidas del objeto que se conservan.
const MAX_EXTRA: usize = 16;

/// Un elemento de la barra o de un grupo.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub item: Item,
    /// No se pinta (todo sigue a mano en la paleta de órdenes).
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// Un botón o menú de fábrica, por su nombre ([`Builtin::id`]). Uno que
    /// esta versión no conozca se conserva sin pintarlo.
    Builtin(String),
    /// Una acción de la paleta de órdenes, por su nombre (el catálogo está en
    /// `ui::menu_bar`). Una que esta versión no conozca se conserva sin
    /// pintarla.
    Action(String),
    Group(Group),
    Separator,
    /// Un elemento de otra versión: se guarda tal cual.
    Unknown(Value),
}

/// Un menú con nombre que agrupa otros elementos.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Group {
    /// Lo elige el usuario: no se traduce.
    pub name: String,
    /// Emoji o icono delante del nombre (vacío: ninguno).
    pub icon: String,
    pub items: Vec<Entry>,
}

impl Group {
    /// Su texto en la barra: el icono y el nombre.
    pub fn title(&self) -> String {
        match (self.icon.is_empty(), self.name.is_empty()) {
            (true, _) => self.name.clone(),
            (false, true) => self.icon.clone(),
            (false, false) => format!("{} {}", self.icon, self.name),
        }
    }
}

impl Entry {
    fn new(item: Item) -> Self {
        Self {
            item,
            hidden: false,
        }
    }

    pub fn builtin(builtin: Builtin) -> Self {
        Self::new(Item::Builtin(builtin.id().to_string()))
    }

    pub fn action(id: &str) -> Self {
        Self::new(Item::Action(id.to_string()))
    }

    pub fn separator() -> Self {
        Self::new(Item::Separator)
    }

    pub fn group(name: &str, icon: &str, items: Vec<Entry>) -> Self {
        Self::new(Item::Group(Group {
            name: clean_name(name),
            icon: clean_icon(icon),
            items,
        }))
    }

    /// El botón de fábrica que es, si lo es (y esta versión lo conoce).
    pub fn as_builtin(&self) -> Option<Builtin> {
        match &self.item {
            Item::Builtin(id) => Builtin::from_id(id),
            _ => None,
        }
    }

    pub fn as_group(&self) -> Option<&Group> {
        match &self.item {
            Item::Group(group) => Some(group),
            _ => None,
        }
    }

    /// Niveles de grupos que forma (él incluido): 0 si no es un grupo.
    fn group_levels(&self) -> usize {
        match &self.item {
            Item::Group(group) => {
                1 + group
                    .items
                    .iter()
                    .map(Entry::group_levels)
                    .max()
                    .unwrap_or(0)
            }
            _ => 0,
        }
    }

    /// Elementos que ocupa: él y lo que lleva dentro.
    fn count(&self) -> usize {
        match &self.item {
            Item::Group(group) => 1 + count(&group.items),
            _ => 1,
        }
    }
}

fn count(items: &[Entry]) -> usize {
    items.iter().map(Entry::count).sum()
}

/// La barra de fábrica: la de siempre.
pub fn factory() -> Vec<Entry> {
    Builtin::ALL.into_iter().map(Entry::builtin).collect()
}

/// Por qué no se puede hacer un cambio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// ⚙ Ajustes no se oculta.
    SettingsStayVisible,
    /// Los botones de fábrica no se borran: se ocultan.
    BuiltinStays,
    /// Un grupo no puede ir dentro de sí mismo.
    IntoItself,
    /// Pasaría de [`MAX_DEPTH`] niveles de grupos.
    TooDeep,
    /// Pasaría de [`MAX_ENTRIES`] elementos.
    TooMany,
    /// Ese sitio ya no existe (la disposición ha cambiado mientras tanto).
    Gone,
}

/// La disposición de la barra superior.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MenuLayout {
    /// Los elementos elegidos; sin ninguno, la barra de fábrica.
    items: Vec<Entry>,
    /// Claves de otra versión: se conservan.
    extra: Map<String, Value>,
}

impl MenuLayout {
    /// Es la de fábrica (nunca se ha cambiado, o se ha restablecido).
    pub fn is_factory(&self) -> bool {
        self.items.is_empty()
    }

    /// Todos sus elementos, también los ocultos, con los botones de fábrica
    /// que falten en su sitio: lo que se edita.
    pub fn entries(&self) -> Vec<Entry> {
        let mut items = if self.items.is_empty() {
            factory()
        } else {
            self.items.clone()
        };
        complete(&mut items);
        items
    }

    /// Cambia los elementos. Si quedan como los de fábrica, se deja de
    /// guardar la lista (y vale la de fábrica de cada versión).
    pub fn set_entries(&mut self, mut items: Vec<Entry>) {
        complete(&mut items);
        self.items = if items == factory() { vec![] } else { items };
    }

    /// Vuelve a la barra de fábrica.
    pub fn reset(&mut self) {
        self.items.clear();
    }

    /// Lo que se pinta: sin lo oculto, sin lo que esta versión no conoce
    /// (`known_action` dice qué acciones conoce), sin separadores de sobra
    /// y, si ⚙ Ajustes ha quedado fuera de la vista, con él al final.
    pub fn bar(&self, known_action: impl Fn(&str) -> bool) -> Vec<Entry> {
        let mut bar = visible(&self.entries(), &known_action);
        if !contains(&bar, Builtin::Settings) {
            bar.push(Entry::builtin(Builtin::Settings));
        }
        bar
    }

    /// ⚙ Ajustes no se ve en su sitio (está dentro de un grupo oculto): sale
    /// al final de la barra.
    pub fn settings_moved_to_end(&self) -> bool {
        !contains(&visible(&self.entries(), &|_| true), Builtin::Settings)
    }

    /// Lleva `from` a la posición `index` de `parent` (una posición de antes
    /// de quitarlo de donde está). `parent` vacío es la barra; si no, la
    /// ruta de un grupo.
    pub fn move_entry(
        &mut self,
        from: &[usize],
        parent: &[usize],
        index: usize,
    ) -> Result<(), Refusal> {
        let mut items = self.entries();
        let entry = get(&items, from).ok_or(Refusal::Gone)?.clone();
        if from.is_empty() {
            return Err(Refusal::Gone);
        }
        if parent.starts_with(from) {
            return Err(Refusal::IntoItself);
        }
        if parent.len() + entry.group_levels() > MAX_DEPTH {
            return Err(Refusal::TooDeep);
        }
        let list = list_mut(&mut items, parent).ok_or(Refusal::Gone)?;
        let index = index.min(list.len());
        list.insert(index, entry);
        // Primero se pone en su sitio nuevo y luego se quita del de antes,
        // que se ha corrido un puesto si estaba detrás en la misma lista.
        let mut from = from.to_vec();
        if from.len() > parent.len() && from.starts_with(parent) && from[parent.len()] >= index {
            from[parent.len()] += 1;
        }
        take(&mut items, &from).ok_or(Refusal::Gone)?;
        self.set_entries(items);
        Ok(())
    }

    /// Añade un elemento al final de `parent` (vacío: la barra) y devuelve
    /// su ruta.
    pub fn add(&mut self, parent: &[usize], entry: Entry) -> Result<Vec<usize>, Refusal> {
        let mut items = self.entries();
        if count(&items) + entry.count() > MAX_ENTRIES {
            return Err(Refusal::TooMany);
        }
        if parent.len() + entry.group_levels() > MAX_DEPTH {
            return Err(Refusal::TooDeep);
        }
        let list = list_mut(&mut items, parent).ok_or(Refusal::Gone)?;
        list.push(entry);
        let mut path = parent.to_vec();
        path.push(list.len() - 1);
        self.set_entries(items);
        Ok(path)
    }

    /// Borra un elemento. Lo que hubiera dentro de un grupo pasa al nivel
    /// de arriba, donde estaba el grupo. Los botones de fábrica no se
    /// borran.
    pub fn remove(&mut self, path: &[usize]) -> Result<(), Refusal> {
        let mut items = self.entries();
        let entry = get(&items, path).ok_or(Refusal::Gone)?;
        if entry.as_builtin().is_some() {
            return Err(Refusal::BuiltinStays);
        }
        let (index, parent) = path.split_last().ok_or(Refusal::Gone)?;
        let list = list_mut(&mut items, parent).ok_or(Refusal::Gone)?;
        let entry = list.remove(*index);
        if let Item::Group(group) = entry.item {
            list.splice(*index..*index, group.items);
        }
        self.set_entries(items);
        Ok(())
    }

    /// Oculta o vuelve a mostrar un elemento. ⚙ Ajustes no se oculta.
    pub fn set_hidden(&mut self, path: &[usize], hidden: bool) -> Result<(), Refusal> {
        let mut items = self.entries();
        let entry = get_mut(&mut items, path).ok_or(Refusal::Gone)?;
        if hidden && entry.as_builtin() == Some(Builtin::Settings) {
            return Err(Refusal::SettingsStayVisible);
        }
        entry.hidden = hidden;
        self.set_entries(items);
        Ok(())
    }

    /// Cambia el nombre y el icono de un grupo.
    pub fn rename_group(&mut self, path: &[usize], name: &str, icon: &str) -> Result<(), Refusal> {
        let mut items = self.entries();
        let Some(Entry {
            item: Item::Group(group),
            ..
        }) = get_mut(&mut items, path)
        else {
            return Err(Refusal::Gone);
        };
        group.name = clean_name(name);
        group.icon = clean_icon(icon);
        self.set_entries(items);
        Ok(())
    }

    /// Si `entry` cabría dentro de `parent` (sin pasar de los niveles de
    /// grupos ni meterse en sí mismo, si es `from`).
    pub fn fits(&self, from: Option<&[usize]>, parent: &[usize]) -> Result<(), Refusal> {
        let items = self.entries();
        let levels = match from {
            Some(from) => {
                if parent.starts_with(from) {
                    return Err(Refusal::IntoItself);
                }
                get(&items, from).ok_or(Refusal::Gone)?.group_levels()
            }
            None => 0,
        };
        if parent.len() + levels > MAX_DEPTH {
            return Err(Refusal::TooDeep);
        }
        Ok(())
    }

    fn from_json(value: &Value) -> Self {
        let Value::Object(object) = value else {
            return Self::default();
        };
        let mut budget = MAX_ENTRIES;
        let items = object
            .get("elementos")
            .and_then(Value::as_array)
            .map(|list| parse_list(list, 0, &mut budget))
            .unwrap_or_default();
        let extra = object
            .iter()
            .filter(|(key, value)| *key != "elementos" && json_size(value) <= MAX_UNKNOWN)
            .take(MAX_EXTRA)
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        Self { items, extra }
    }

    fn to_json(&self) -> Value {
        let mut object = self.extra.clone();
        object.insert(
            "elementos".into(),
            Value::Array(self.items.iter().map(entry_to_json).collect()),
        );
        Value::Object(object)
    }
}

impl Serialize for MenuLayout {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

/// Lo que no tenga la forma esperada se descarta (o se conserva, si es de
/// otra versión), en lugar de invalidar todos los ajustes.
impl<'de> Deserialize<'de> for MenuLayout {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(Self::from_json(&value))
    }
}

// ----------------------------------------------------------------------
// Rutas: cada elemento se señala por su posición en la barra y, dentro de
// cada grupo, en el grupo (`[3, 0]`: el primero del cuarto elemento).
// ----------------------------------------------------------------------

/// El elemento de una ruta.
pub fn get<'a>(items: &'a [Entry], path: &[usize]) -> Option<&'a Entry> {
    let (first, rest) = path.split_first()?;
    let entry = items.get(*first)?;
    if rest.is_empty() {
        return Some(entry);
    }
    get(&entry.as_group()?.items, rest)
}

fn get_mut<'a>(items: &'a mut [Entry], path: &[usize]) -> Option<&'a mut Entry> {
    let (first, rest) = path.split_first()?;
    let entry = items.get_mut(*first)?;
    if rest.is_empty() {
        return Some(entry);
    }
    match &mut entry.item {
        Item::Group(group) => get_mut(&mut group.items, rest),
        _ => None,
    }
}

/// La lista de la barra (ruta vacía) o de un grupo.
fn list_mut<'a>(items: &'a mut Vec<Entry>, parent: &[usize]) -> Option<&'a mut Vec<Entry>> {
    if parent.is_empty() {
        return Some(items);
    }
    match &mut get_mut(items, parent)?.item {
        Item::Group(group) => Some(&mut group.items),
        _ => None,
    }
}

/// Quita el elemento de una ruta.
fn take(items: &mut Vec<Entry>, path: &[usize]) -> Option<Entry> {
    let (index, parent) = path.split_last()?;
    let list = list_mut(items, parent)?;
    (*index < list.len()).then(|| list.remove(*index))
}

/// Dónde está un botón de fábrica.
fn find(items: &[Entry], builtin: Builtin) -> Option<Vec<usize>> {
    for (index, entry) in items.iter().enumerate() {
        if entry.as_builtin() == Some(builtin) {
            return Some(vec![index]);
        }
        if let Some(group) = entry.as_group()
            && let Some(mut path) = find(&group.items, builtin)
        {
            path.insert(0, index);
            return Some(path);
        }
    }
    None
}

fn contains(items: &[Entry], builtin: Builtin) -> bool {
    find(items, builtin).is_some()
}

/// Cada botón de fábrica, una vez: los repetidos se quitan (se queda el
/// primero) y los que falten se ponen detrás del que les precede en la
/// barra de fábrica (o delante del que les sigue).
fn complete(items: &mut Vec<Entry>) {
    let mut seen = vec![];
    dedup_builtins(items, &mut seen);
    for (n, builtin) in Builtin::ALL.into_iter().enumerate() {
        if contains(items, builtin) {
            continue;
        }
        let before = Builtin::ALL[..n]
            .iter()
            .rev()
            .find_map(|b| find(items, *b).map(|path| (path, 1)));
        let after = || {
            Builtin::ALL[n + 1..]
                .iter()
                .find_map(|b| find(items, *b).map(|path| (path, 0)))
        };
        let entry = Entry::builtin(builtin);
        match before.or_else(after) {
            Some((path, offset)) => {
                let (index, parent) = path.split_last().expect("ruta no vacía");
                if let Some(list) = list_mut(items, parent) {
                    list.insert(index + offset, entry);
                }
            }
            None => items.push(entry),
        }
    }
}

fn dedup_builtins(items: &mut Vec<Entry>, seen: &mut Vec<Builtin>) {
    items.retain_mut(|entry| {
        if let Some(builtin) = entry.as_builtin() {
            if seen.contains(&builtin) {
                return false;
            }
            seen.push(builtin);
        }
        if let Item::Group(group) = &mut entry.item {
            dedup_builtins(&mut group.items, seen);
        }
        true
    });
}

/// Lo que se ve de una lista: sin lo oculto ni lo desconocido, y sin
/// separadores al principio, al final ni seguidos.
fn visible(items: &[Entry], known_action: &dyn Fn(&str) -> bool) -> Vec<Entry> {
    let mut out: Vec<Entry> = vec![];
    for entry in items.iter().filter(|e| !e.hidden) {
        let shown = match &entry.item {
            Item::Builtin(id) => Builtin::from_id(id).is_some(),
            Item::Action(id) => known_action(id),
            Item::Separator => out.last().is_some_and(|e| e.item != Item::Separator),
            Item::Group(_) => true,
            Item::Unknown(_) => false,
        };
        if !shown {
            continue;
        }
        let mut entry = entry.clone();
        if let Item::Group(group) = &mut entry.item {
            group.items = visible(&group.items, known_action);
        }
        out.push(entry);
    }
    if out.last().is_some_and(|e| e.item == Item::Separator) {
        out.pop();
    }
    out
}

// ----------------------------------------------------------------------
// JSON
// ----------------------------------------------------------------------

fn json_size(value: &Value) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |v| v.len())
}

/// El nombre de un grupo: sin caracteres de control ni espacios de más, y
/// como mucho [`MAX_NAME`] caracteres.
pub fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    name.trim().chars().take(MAX_NAME).collect()
}

/// El icono de un grupo: sin espacios ni caracteres de control, y corto.
pub fn clean_icon(icon: &str) -> String {
    icon.chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .take(MAX_ICON)
        .collect()
}

/// Un nombre guardado de botón o acción: letras minúsculas sin tilde,
/// números y guiones bajos.
fn clean_id(value: Option<&Value>) -> Option<String> {
    let id = value?.as_str()?;
    let valid = !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    valid.then(|| id.to_string())
}

fn parse_list(list: &[Value], depth: usize, budget: &mut usize) -> Vec<Entry> {
    let mut out = vec![];
    for value in list {
        if *budget == 0 {
            break;
        }
        out.extend(parse_entry(value, depth, budget));
    }
    out
}

/// Un elemento (o, si es un grupo demasiado hondo, lo que lleva dentro).
fn parse_entry(value: &Value, depth: usize, budget: &mut usize) -> Vec<Entry> {
    let Value::Object(object) = value else {
        return vec![];
    };
    let hidden = object
        .get("oculto")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let item = match object.get("tipo").and_then(Value::as_str) {
        Some("boton") => match clean_id(object.get("id")) {
            Some(id) => Item::Builtin(id),
            None => return vec![],
        },
        Some("accion") => match clean_id(object.get("id")) {
            Some(id) => Item::Action(id),
            None => return vec![],
        },
        Some("separador") => Item::Separator,
        Some("grupo") => {
            let children = object
                .get("elementos")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default();
            if depth >= MAX_DEPTH {
                // Demasiado hondo: lo de dentro sube a este nivel.
                return parse_list(children, depth, budget);
            }
            *budget -= 1;
            let text = |key: &str| object.get(key).and_then(Value::as_str).unwrap_or_default();
            let group = Group {
                name: clean_name(text("nombre")),
                icon: clean_icon(text("icono")),
                items: parse_list(children, depth + 1, budget),
            };
            return vec![Entry {
                item: Item::Group(group),
                hidden,
            }];
        }
        // De otra versión: se conserva si no es desmesurado.
        _ if json_size(value) <= MAX_UNKNOWN => Item::Unknown(value.clone()),
        _ => return vec![],
    };
    *budget -= 1;
    vec![Entry { item, hidden }]
}

fn entry_to_json(entry: &Entry) -> Value {
    let mut object = Map::new();
    let mut set = |key: &str, value: Value| {
        object.insert(key.to_string(), value);
    };
    match &entry.item {
        Item::Builtin(id) => {
            set("tipo", "boton".into());
            set("id", id.as_str().into());
        }
        Item::Action(id) => {
            set("tipo", "accion".into());
            set("id", id.as_str().into());
        }
        Item::Group(group) => {
            set("tipo", "grupo".into());
            set("nombre", group.name.as_str().into());
            if !group.icon.is_empty() {
                set("icono", group.icon.as_str().into());
            }
            set(
                "elementos",
                Value::Array(group.items.iter().map(entry_to_json).collect()),
            );
        }
        Item::Separator => set("tipo", "separador".into()),
        Item::Unknown(value) => return value.clone(),
    }
    if entry.hidden {
        set("oculto", true.into());
    }
    Value::Object(object)
}

#[cfg(test)]
mod tests;
