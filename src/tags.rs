//! Etiquetas de los equipos, favoritos y búsqueda por texto y por etiqueta.
//!
//! Una etiqueta es un texto corto y libre («producción», «bbdd»,
//! «cliente-acme») sin espacios: en el buscador se escribe `#etiqueta`. Un
//! equipo tiene las suyas más las que le dan las carpetas que lo contienen
//! (como el usuario o la autenticación, véase [`crate::model::FolderDefaults`]).
//!
//! La búsqueda es la misma en el buscador del árbol, en las vistas guardadas
//! ([`crate::views`]) y en todo lo que elige o filtra equipos (los
//! desplegables, el explorador SFTP, el panel de estado…): las palabras
//! sueltas se buscan en el nombre, la dirección, el usuario, la carpeta, las
//! etiquetas y las notas; `#etiqueta` exige esa etiqueta, y todas las
//! condiciones deben cumplirse. No importan las mayúsculas ni los acentos. La
//! regla es [`Query::finds`]; en qué se busca lo dice cada [`Searchable`].
//! (Una vista guardada puede buscar en menos sitios: véase [`Scope`].)
//!
//! Las notas no están a la vista en ninguna lista: un equipo que sale solo
//! gracias a ellas se señala ([`Query::only_in_notes`]), para que no parezca
//! un resultado equivocado. Y pueden ser largas: lo que se busca una y otra
//! vez mientras se pinta pasa por un [`Finder`], que recuerda lo encontrado.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use uuid::Uuid;

use crate::model::{Folder, Node, Session, Tree};
use crate::palette::normalize;

/// Etiquetas que puede llevar un equipo o dar una carpeta.
pub const MAX_TAGS: usize = 16;
/// Caracteres de una etiqueta.
pub const MAX_TAG_LEN: usize = 40;

/// Lo que separa dos etiquetas al escribirlas seguidas.
fn is_separator(c: char) -> bool {
    c.is_whitespace() || c == ',' || c == ';'
}

/// Una etiqueta tal como se guarda: sin el «#» de delante, sin caracteres de
/// control, sin espacios ni comas (pasan a guiones) y recortada. `None` si
/// no queda nada.
pub fn clean(tag: &str) -> Option<String> {
    let joined = tag
        .split(is_separator)
        .map(|part| part.chars().filter(|c| !c.is_control()).collect::<String>())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let clean: String = joined
        .trim_start_matches(['#', '-'])
        .chars()
        .take(MAX_TAG_LEN)
        .collect();
    let clean = clean.trim_end_matches('-');
    (!clean.is_empty()).then(|| clean.to_string())
}

/// Forma de comparar dos etiquetas: sin mayúsculas ni acentos.
pub fn key(tag: &str) -> String {
    normalize(tag)
}

/// Deja una lista de etiquetas como se guarda: cada una limpia, sin
/// repetidas (aunque cambien las mayúsculas o los acentos) y como mucho
/// [`MAX_TAGS`]. También vale para las que llegan de fuera (una carpeta
/// compartida): acota su número y su longitud y les quita los saltos de
/// línea.
pub fn sanitize(tags: &mut Vec<String>) {
    let mut seen = BTreeSet::new();
    let clean: Vec<String> = tags
        .iter()
        .filter_map(|tag| clean(tag))
        .filter(|tag| seen.insert(key(tag)))
        .take(MAX_TAGS)
        .collect();
    if clean != *tags {
        *tags = clean;
    }
}

/// Las etiquetas escritas en un campo de texto, separadas por comas o
/// espacios.
pub fn parse(text: &str) -> Vec<String> {
    let mut tags: Vec<String> = text
        .split(is_separator)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect();
    sanitize(&mut tags);
    tags
}

/// Una lista de etiquetas como texto que se puede editar.
pub fn join(tags: &[String]) -> String {
    tags.join(", ")
}

/// El texto de un campo de etiquetas tal como quedan guardadas (`tags`),
/// conservando la coma final de quien iba a escribir otra.
pub fn rewrite(text: &str, tags: &[String]) -> String {
    let mut out = join(tags);
    if text.ends_with(is_separator) && !out.is_empty() {
        out.push_str(", ");
    }
    out
}

/// La etiqueta que se está escribiendo al final de un campo de etiquetas
/// (tras la última coma o espacio), en forma de comparar.
fn typed(text: &str) -> String {
    text.rsplit(is_separator)
        .next()
        .and_then(clean)
        .map(|tag| key(&tag))
        .unwrap_or_default()
}

/// Etiquetas ya en uso (`known`) que ofrecer bajo un campo donde se escriben
/// las de un equipo, que ya tiene `current`. Si al final de `text` hay una a
/// medio escribir que es el principio de alguna, se ofrecen esas, y la que
/// se elija la sustituye (segundo valor); si no, todas las que aún no tiene.
pub fn suggestions<'a>(
    text: &str,
    current: &[String],
    known: &'a [String],
) -> (Vec<&'a str>, bool) {
    let unused: Vec<&str> = known
        .iter()
        .filter(|tag| {
            let wanted = key(tag);
            !current.iter().any(|own| key(own) == wanted)
        })
        .map(String::as_str)
        .collect();
    let typed = typed(text);
    // A medias: todavía no es ninguna de las conocidas.
    let partial = !typed.is_empty() && !known.iter().any(|tag| key(tag) == typed);
    let narrowed: Vec<&str> = unused
        .iter()
        .copied()
        .filter(|tag| partial && key(tag).starts_with(&typed))
        .collect();
    if narrowed.is_empty() {
        (unused, false)
    } else {
        (narrowed, true)
    }
}

/// Pone en `current` la etiqueta elegida entre las sugeridas; si `replaces`,
/// en lugar de la que se estaba escribiendo al final de `text`.
pub fn accept(text: &str, current: &mut Vec<String>, tag: &str, replaces: bool) {
    if replaces {
        let typed = typed(text);
        current.retain(|own| key(own) != typed);
    }
    merge(current, &[tag.to_string()]);
    sanitize(current);
}

/// Como se enseñan: «#web #producción».
pub fn label<S: AsRef<str>>(tags: impl IntoIterator<Item = S>) -> String {
    tags.into_iter()
        .map(|tag| format!("#{}", tag.as_ref()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Añade a `tags` las de `more` que todavía no tenga.
pub fn merge(tags: &mut Vec<String>, more: &[String]) {
    for tag in more {
        let wanted = key(tag);
        if !wanted.is_empty() && !tags.iter().any(|own| key(own) == wanted) {
            tags.push(tag.clone());
        }
    }
}

/// Etiquetas que recibe un equipo situado en la carpeta `parent`, con la
/// carpeta que da cada una (de la más cercana a la raíz).
pub fn inherited(tree: &Tree, parent: Option<Uuid>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for folder in tree.ancestors(parent) {
        for tag in &folder.defaults.tags {
            let wanted = key(tag);
            if !wanted.is_empty() && !out.iter().any(|(_, known)| key(known) == wanted) {
                out.push((folder.name.clone(), tag.clone()));
            }
        }
    }
    out
}

/// Todas las etiquetas en uso en el árbol (en equipos y en carpetas), por
/// orden alfabético y sin repetir: las sugerencias al escribir una.
pub fn known(tree: &Tree) -> Vec<String> {
    fn go<'a>(nodes: &'a [Node], out: &mut Vec<&'a str>) {
        for node in nodes {
            let tags = match node {
                Node::Folder(folder) => &folder.defaults.tags,
                Node::Session(session) => &session.tags,
            };
            out.extend(tags.iter().map(String::as_str));
            if let Node::Folder(folder) = node {
                go(&folder.children, out);
            }
        }
    }
    let mut out = vec![];
    go(&tree.nodes, &mut out);
    distinct(out)
}

/// Unas etiquetas por orden alfabético y sin repetir (de las que solo cambian
/// en mayúsculas o acentos, la primera): las que se ofrecen en un buscador
/// que no es de todo el árbol.
pub fn distinct<'a>(tags: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: BTreeMap<String, &str> = BTreeMap::new();
    for tag in tags {
        out.entry(key(tag)).or_insert(tag);
    }
    out.remove("");
    out.into_values().map(str::to_string).collect()
}

// ----------------------------------------------------------------------
// Búsqueda
// ----------------------------------------------------------------------

/// Dónde se buscan las palabras sueltas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Scope {
    /// En todo: lo del equipo, su carpeta (con el usuario que le da) y sus
    /// notas.
    #[default]
    Everything,
    /// Solo en lo del equipo: nombre, dirección, usuario y etiquetas. Es
    /// donde se buscaba hasta la 0.15, y donde siguen buscando las vistas
    /// guardadas con ella ([`crate::views::View::wide`]).
    Own,
}

/// Aquello en lo que se busca, preparado para comparar.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Searchable {
    /// Los datos y las etiquetas, sin mayúsculas ni acentos y uno por línea:
    /// una palabra no casa a caballo entre dos.
    text: String,
    /// Lo que le viene de su carpeta (su nombre y el usuario que da), escrito
    /// igual y aparte: [`Scope::Own`] no lo mira.
    around: String,
    /// Las etiquetas (como [`key`]), que `#etiqueta` pide enteras.
    keys: Vec<String>,
    /// Las notas, también sin mayúsculas ni acentos, y aparte de los datos:
    /// así se sabe qué sale solo por ellas. (Pueden ser largas: las comparten
    /// las listas que buscan en lo mismo.)
    notes: Arc<str>,
}

/// Sin las notas: hay quien apunta contraseñas en ellas.
impl std::fmt::Debug for Searchable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Searchable")
            .field("text", &self.text)
            .field("around", &self.around)
            .field("keys", &self.keys)
            .finish_non_exhaustive()
    }
}

impl Searchable {
    pub fn new<'a>(
        fields: impl IntoIterator<Item = &'a str>,
        tags: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        let mut out = Self::default();
        for field in fields {
            out.add_field(field);
        }
        for tag in tags {
            out.add_tag(tag);
        }
        out
    }

    /// Otro dato en el que buscar.
    pub fn add_field(&mut self, field: &str) {
        self.text.push_str(&normalize(field));
        self.text.push('\n');
    }

    /// Un dato que no es del equipo, sino de la carpeta en la que está.
    fn add_around(&mut self, field: &str) {
        self.around.push_str(&normalize(field));
        self.around.push('\n');
    }

    /// Una etiqueta: se encuentra por `#etiqueta` y por un trozo suyo.
    pub fn add_tag(&mut self, tag: &str) {
        self.add_key(key(tag));
    }

    /// Las notas de un equipo: se busca en ellas como en un dato más, y se
    /// sabe si ha salido solo por ellas ([`Query::only_in_notes`]).
    pub fn set_notes(&mut self, notes: &str) {
        self.notes = normalize(notes).into();
    }

    fn add_key(&mut self, tag: String) {
        if !tag.is_empty() && !self.keys.contains(&tag) {
            self.text.push_str(&tag);
            self.text.push('\n');
            self.keys.push(tag);
        }
    }

    /// La palabra está en algo que se ve de él.
    fn shows(&self, word: &str) -> bool {
        self.text.contains(word) || self.around.contains(word)
    }

    fn has(&self, word: &str, scope: Scope) -> bool {
        match scope {
            Scope::Everything => self.shows(word) || self.notes.contains(word),
            Scope::Own => self.text.contains(word),
        }
    }
}

/// Una búsqueda ya analizada.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    /// Palabras que deben aparecer en alguno de los datos, de las etiquetas o
    /// en las notas (sin mayúsculas ni acentos).
    pub words: Vec<String>,
    /// Etiquetas que debe tener (ya como [`key`]).
    pub tags: Vec<String>,
}

impl Query {
    /// Analiza lo escrito: cada palabra es una condición; las que empiezan
    /// por «#» piden una etiqueta.
    pub fn parse(text: &str) -> Self {
        let mut query = Query::default();
        for token in text.split_whitespace() {
            if token.starts_with('#') {
                // Un «#» a solas (se está escribiendo) no pide nada.
                if let Some(tag) = clean(token).map(|tag| key(&tag))
                    && !query.tags.contains(&tag)
                {
                    query.tags.push(tag);
                }
            } else {
                let word = normalize(token);
                if !query.words.contains(&word) {
                    query.words.push(word);
                }
            }
        }
        query
    }

    /// No pide nada: lo cumplen todos los equipos.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.tags.is_empty()
    }

    /// La regla de todos los buscadores: están todas las etiquetas, enteras,
    /// y todas las palabras, cada una donde sea.
    pub fn finds(&self, what: &Searchable) -> bool {
        self.finds_in(what, Scope::Everything)
    }

    /// Lo mismo, con las palabras solo donde diga `scope`.
    pub fn finds_in(&self, what: &Searchable, scope: Scope) -> bool {
        self.tags.iter().all(|tag| what.keys.contains(tag))
            && self.words.iter().all(|word| what.has(word, scope))
    }

    /// La cumple, pero solo gracias a sus notas: alguna palabra no está en
    /// nada de lo que se ve de él, y hay que decir de dónde sale.
    pub fn only_in_notes(&self, what: &Searchable) -> bool {
        self.finds(what) && !self.words.iter().all(|word| what.shows(word))
    }

    pub fn matches(&self, entry: &Entry<'_>) -> bool {
        self.finds(&entry.search)
    }
}

/// La etiqueta a medio escribir al final de una búsqueda («web #pro» →
/// «pro»), para ofrecer las que empiezan así.
pub fn fragment(text: &str) -> Option<&str> {
    if text.ends_with(char::is_whitespace) {
        return None;
    }
    text.split_whitespace()
        .next_back()
        .and_then(|token| token.strip_prefix('#'))
}

/// Etiquetas de `known` que completan la que se está escribiendo en `text`.
/// Ninguna si ya está completa y no hay otra más larga.
pub fn completions<'a>(text: &str, known: &'a [String]) -> Vec<&'a str> {
    let Some(typed) = fragment(text).map(key) else {
        return vec![];
    };
    known
        .iter()
        .filter(|tag| {
            let tag = key(tag);
            tag.starts_with(&typed) && tag != typed
        })
        .map(String::as_str)
        .collect()
}

/// `text` con su última palabra (la etiqueta a medio escribir) cambiada por
/// `#tag`, listo para seguir escribiendo.
pub fn complete(text: &str, tag: &str) -> String {
    // Hasta el último espacio (incluido), si lo que sigue es la etiqueta.
    let last_gap = text
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map(|(at, c)| at + c.len_utf8());
    let kept = match (fragment(text), last_gap) {
        (Some(_), Some(end)) => &text[..end],
        (Some(_), None) => "",
        (None, _) => text,
    };
    let gap = if kept.is_empty() || kept.ends_with(char::is_whitespace) {
        ""
    } else {
        " "
    };
    format!("{kept}{gap}#{tag} ")
}

/// Un equipo del árbol con todo aquello en lo que se busca.
#[derive(Debug, Clone)]
pub struct Entry<'a> {
    pub session: &'a Session,
    /// Etiquetas que le dan sus carpetas y él no tiene ya, de la carpeta
    /// más cercana a la raíz.
    pub inherited: Vec<&'a str>,
    /// La carpeta en la que está, con las de encima («Clientes / Acme»);
    /// vacía en la raíz.
    pub folder: String,
    /// El usuario con el que se entra: el suyo o el que hereda de su carpeta.
    pub username: &'a str,
    /// Nombre, dirección, usuario, carpeta, etiquetas (propias y heredadas) y
    /// notas.
    pub search: Searchable,
}

impl<'a> Entry<'a> {
    /// Todas sus etiquetas: primero las propias y luego las heredadas.
    pub fn tags(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.session
            .tags
            .iter()
            .map(String::as_str)
            .chain(self.inherited.iter().copied())
    }
}

/// Los equipos del árbol, en su orden, preparados para buscar entre ellos.
#[derive(Debug, Clone, Default)]
pub struct Index<'a> {
    pub entries: Vec<Entry<'a>>,
}

/// Lo que les llega a los equipos de una carpeta, de ella y de las que la
/// contienen. Se prepara una vez por carpeta, y no por equipo.
#[derive(Default)]
struct Above<'a> {
    /// Las carpetas («Clientes / Acme»); vacía en la raíz.
    folder: String,
    /// El usuario de la más cercana que dé uno, como al conectar
    /// ([`Tree::resolve`]).
    username: &'a str,
    /// Las etiquetas, de la carpeta más cercana a la raíz, cada una con su
    /// forma de comparar.
    tags: Vec<(String, &'a str)>,
    /// La carpeta y sus etiquetas, para buscar en ellas. (Las etiquetas que
    /// da son del equipo como las suyas: también las veía la 0.15.)
    search: Searchable,
}

impl<'a> Above<'a> {
    fn enter(&self, folder: &'a Folder) -> Self {
        let mut tags: Vec<(String, &str)> = vec![];
        let own = folder.defaults.tags.iter();
        for (key, tag) in own
            .map(|tag| (key(tag), tag.as_str()))
            .chain(self.tags.iter().cloned())
        {
            if !key.is_empty() && !tags.iter().any(|(known, _)| *known == key) {
                tags.push((key, tag));
            }
        }
        let path = if self.folder.is_empty() {
            folder.name.clone()
        } else {
            format!("{} / {}", self.folder, folder.name)
        };
        let mut search = Searchable::default();
        search.add_around(&path);
        for (key, _) in &tags {
            search.add_key(key.clone());
        }
        let username = folder.defaults.username.trim();
        Self {
            folder: path,
            username: if username.is_empty() {
                self.username
            } else {
                username
            },
            tags,
            search,
        }
    }
}

/// Recorre los equipos del árbol, en su orden, con lo que les llega de sus
/// carpetas, las etiquetas que reciben de ellas y no tienen ya, y las suyas
/// en forma de comparar.
fn visit<'a>(
    nodes: &'a [Node],
    above: &Above<'a>,
    found: &mut impl FnMut(&'a Session, &Above<'a>, Vec<&'a str>, Vec<String>),
) {
    for node in nodes {
        match node {
            Node::Folder(folder) => visit(&folder.children, &above.enter(folder), found),
            Node::Session(session) => {
                let keys: Vec<String> = session.tags.iter().map(|tag| key(tag)).collect();
                let inherited = above
                    .tags
                    .iter()
                    .filter(|(key, _)| !keys.contains(key))
                    .map(|(_, tag)| *tag)
                    .collect();
                found(session, above, inherited, keys);
            }
        }
    }
}

/// Las etiquetas de cada equipo que tiene alguna, como se enseñan
/// («#web #producción»: primero las propias y luego las de sus carpetas).
pub fn labels(tree: &Tree) -> HashMap<Uuid, String> {
    let mut out = HashMap::new();
    let above = Above::default();
    visit(&tree.nodes, &above, &mut |session, _, inherited, _| {
        if !session.tags.is_empty() || !inherited.is_empty() {
            let own = session.tags.iter().map(String::as_str);
            out.insert(session.id, label(own.chain(inherited)));
        }
    });
    out
}

impl<'a> Index<'a> {
    pub fn build(tree: &'a Tree) -> Self {
        let mut entries = vec![];
        let above = Above::default();
        visit(
            &tree.nodes,
            &above,
            &mut |session, above, inherited, keys| {
                let mut search = above.search.clone();
                search.add_field(&session.display_name());
                search.add_field(&session.host);
                let username = match session.username.trim() {
                    "" => {
                        search.add_around(above.username);
                        above.username
                    }
                    own => {
                        search.add_field(own);
                        own
                    }
                };
                for tag in keys {
                    search.add_key(tag);
                }
                search.set_notes(&session.notes);
                entries.push(Entry {
                    session,
                    inherited,
                    folder: above.folder.clone(),
                    username,
                    search,
                });
            },
        );
        Self { entries }
    }

    /// Los equipos que cumplen la búsqueda, en el orden del árbol.
    pub fn matching<'i>(&'i self, query: &'i Query) -> impl Iterator<Item = &'i Entry<'a>> + 'i {
        self.entries.iter().filter(|entry| query.matches(entry))
    }

    pub fn get(&self, id: Uuid) -> Option<&Entry<'a>> {
        self.entries.iter().find(|entry| entry.session.id == id)
    }
}

/// Los equipos del árbol que cumplen lo escrito en el buscador.
pub fn search<'a>(tree: &'a Tree, text: &str) -> Vec<&'a Session> {
    let query = Query::parse(text);
    Index::build(tree)
        .matching(&query)
        .map(|entry| entry.session)
        .collect()
}

/// Identificadores de los equipos que cumplen una búsqueda.
pub fn matching_ids(tree: &Tree, text: &str) -> BTreeSet<Uuid> {
    search(tree, text).into_iter().map(|s| s.id).collect()
}

/// Los equipos que cumplen una búsqueda y, de cada uno, si es solo gracias a
/// sus notas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found(HashMap<Uuid, bool>);

impl Found {
    fn among<'a>(
        query: &Query,
        scope: Scope,
        hosts: impl IntoIterator<Item = (Uuid, &'a Searchable)>,
    ) -> Self {
        Self(
            hosts
                .into_iter()
                .filter(|(_, what)| query.finds_in(what, scope))
                .map(|(id, what)| (id, scope != Scope::Own && query.only_in_notes(what)))
                .collect(),
        )
    }

    /// Los del árbol. (Para lo que se busca una vez: véase [`Finder`]. Los de
    /// una vista guardada, con [`crate::views::View::found`], que sabe dónde
    /// busca.)
    pub fn new(tree: &Tree, text: &str, scope: Scope) -> Self {
        let index = Index::build(tree);
        let hosts = index.entries.iter();
        Self::among(
            &Query::parse(text),
            scope,
            hosts.map(|entry| (entry.session.id, &entry.search)),
        )
    }

    pub fn ids(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.0.keys().copied()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn contains(&self, id: Uuid) -> bool {
        self.0.contains_key(&id)
    }

    /// Ha salido, pero solo gracias a sus notas ([`Query::only_in_notes`]).
    pub fn only_in_notes(&self, id: Uuid) -> bool {
        self.0.get(&id).is_some_and(|only| *only)
    }

    /// Los equipos, en el orden del árbol.
    pub fn sessions<'a>(&self, tree: &'a Tree) -> Vec<&'a Session> {
        fn go<'a>(nodes: &'a [Node], found: &Found, out: &mut Vec<&'a Session>) {
            for node in nodes {
                match node {
                    Node::Folder(folder) => go(&folder.children, found, out),
                    Node::Session(session) if found.contains(session.id) => out.push(session),
                    Node::Session(_) => {}
                }
            }
        }
        let mut out = vec![];
        if !self.is_empty() {
            go(&tree.nodes, self, &mut out);
        }
        out
    }
}

/// Búsquedas que recuerda un [`Finder`]: más que vistas puede haber, que se
/// buscan todas cada vez que se pinta el árbol.
const REMEMBERED: usize = 256;
const _: () = assert!(REMEMBERED > crate::views::MAX_VIEWS);

/// Busca en un árbol y recuerda lo encontrado: para lo que se pinta a cada
/// momento con la misma búsqueda (el árbol filtrado, las vistas guardadas…).
/// Ni los equipos ni sus notas se recorren otra vez hasta que cambia lo que
/// se busca. Vale para un árbol tal como está: si cambia, hay que hacer otro.
#[derive(Default)]
pub struct Finder {
    /// En qué se busca de cada equipo. Se prepara con la primera búsqueda.
    hosts: OnceLock<Vec<(Uuid, Searchable)>>,
    asked: Mutex<Asked>,
}

/// Lo que se le ha preguntado a un [`Finder`].
#[derive(Default)]
struct Asked {
    /// Lo encontrado con cada búsqueda, según dónde se buscó, y cuándo se
    /// pidió la última vez.
    found: HashMap<Scope, HashMap<String, (Arc<Found>, u64)>>,
    /// Cuántas veces se ha preguntado algo.
    turn: u64,
}

impl Finder {
    /// `tree` es siempre el mismo.
    pub fn find(&self, tree: &Tree, text: &str, scope: Scope) -> Arc<Found> {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        asked.turn += 1;
        let turn = asked.turn;
        let known = asked.found.entry(scope).or_default();
        if let Some((found, last)) = known.get_mut(text) {
            *last = turn;
            return found.clone();
        }
        let hosts = self.hosts.get_or_init(|| {
            let entries = Index::build(tree).entries.into_iter();
            entries
                .map(|entry| (entry.session.id, entry.search))
                .collect()
        });
        let found = Arc::new(Found::among(
            &Query::parse(text),
            scope,
            hosts.iter().map(|(id, what)| (*id, what)),
        ));
        // Lo que ya no se pide (lo que se fue escribiendo) se olvida.
        if known.len() >= REMEMBERED {
            known.retain(|_, (_, last)| turn - *last < REMEMBERED as u64);
        }
        known.insert(text.to_string(), (found.clone(), turn));
        found
    }
}

// ----------------------------------------------------------------------
// Favoritos
// ----------------------------------------------------------------------

/// Los equipos marcados como favoritos, en el orden del árbol.
pub fn favorites(tree: &Tree) -> Vec<&Session> {
    fn go<'a>(nodes: &'a [Node], out: &mut Vec<&'a Session>) {
        for node in nodes {
            match node {
                Node::Folder(folder) => go(&folder.children, out),
                Node::Session(session) if session.favorite => out.push(session),
                Node::Session(_) => {}
            }
        }
    }
    let mut out = vec![];
    go(&tree.nodes, &mut out);
    out
}

/// Identificadores de los favoritos que hay entre `nodes` (con sus
/// subcarpetas).
pub fn favorite_ids(nodes: &[Node]) -> BTreeSet<Uuid> {
    let mut out = BTreeSet::new();
    for node in nodes {
        match node {
            Node::Folder(folder) => out.extend(favorite_ids(&folder.children)),
            Node::Session(session) => {
                if session.favorite {
                    out.insert(session.id);
                }
            }
        }
    }
    out
}

/// Marca como favoritos, entre `nodes`, exactamente los equipos de `ids`.
/// Sirve para conservar los favoritos de quien sigue una carpeta compartida
/// cuando llega una versión nueva: «favorito» es de cada uno y nunca se
/// acepta de fuera.
pub fn set_favorites(nodes: &mut [Node], ids: &BTreeSet<Uuid>) {
    for node in nodes {
        match node {
            Node::Folder(folder) => set_favorites(&mut folder.children, ids),
            Node::Session(session) => session.favorite = ids.contains(&session.id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Folder, FolderDefaults};

    fn host(name: &str, tags: &[&str]) -> Session {
        Session {
            name: name.into(),
            host: format!("{name}.example.org"),
            username: "root".into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            ..Default::default()
        }
    }

    fn folder_tags(tree: &mut Tree, folder: Uuid, tags: &[&str]) {
        match tree.find_mut(folder) {
            Some(Node::Folder(f)) => f.defaults.tags = tags.iter().map(|t| t.to_string()).collect(),
            _ => panic!("no es una carpeta"),
        }
    }

    fn names(tree: &Tree, text: &str) -> Vec<String> {
        search(tree, text)
            .into_iter()
            .map(|s| s.name.clone())
            .collect()
    }

    /// Producción (#producción) con Web (#web) dentro, y un equipo suelto.
    fn sample() -> (Tree, Uuid, Uuid) {
        let mut tree = Tree::default();
        let prod = tree.add_folder(None, "Producción");
        let web = tree.add_folder(Some(prod), "Web");
        folder_tags(&mut tree, prod, &["producción"]);
        folder_tags(&mut tree, web, &["web", "Producción"]);
        tree.upsert_session(Some(web), host("web-01", &["nginx", "cliente-acme"]));
        tree.upsert_session(Some(web), host("web-02", &["WEB"]));
        tree.upsert_session(Some(prod), host("db-01", &["bbdd"]));
        let mut loose = host("pruebas", &["bbdd", "Preproducción"]);
        loose.username = "postgres".into();
        loose.host = "10.1.0.4".into();
        tree.upsert_session(None, loose);
        (tree, prod, web)
    }

    #[test]
    fn tags_are_cleaned_when_stored() {
        assert_eq!(clean("  producción "), Some("producción".into()));
        assert_eq!(clean("#bbdd"), Some("bbdd".into()));
        assert_eq!(clean("##bbdd"), Some("bbdd".into()));
        // Sin espacios, comas ni saltos de línea: se escribe `#etiqueta`.
        assert_eq!(clean("cliente  acme"), Some("cliente-acme".into()));
        assert_eq!(clean("a,\nb;c\td"), Some("a-b-c-d".into()));
        assert_eq!(clean("con\u{7}campana\u{0}"), Some("concampana".into()));
        assert_eq!(clean("c#"), Some("c#".into()));
        assert_eq!(clean(""), None);
        assert_eq!(clean(" # "), None);
        assert_eq!(clean("\n\t"), None);
        assert_eq!(clean("-,-"), None);
        // Recortada, sin partir un carácter.
        let long = "ñ".repeat(MAX_TAG_LEN + 30);
        assert_eq!(clean(&long).unwrap().chars().count(), MAX_TAG_LEN);
    }

    #[test]
    fn lists_have_no_duplicates_and_are_bounded() {
        let mut tags = vec![
            "Producción".to_string(),
            "produccion".into(),
            " ".into(),
            "#BBDD".into(),
            "bbdd".into(),
            "web\nmalo".into(),
        ];
        sanitize(&mut tags);
        assert_eq!(tags, ["Producción", "BBDD", "web-malo"]);
        // Muchas: se quedan las primeras.
        let mut many: Vec<String> = (0..200).map(|i| format!("e{i}")).collect();
        sanitize(&mut many);
        assert_eq!(many.len(), MAX_TAGS);
        assert_eq!(many[0], "e0");

        // Lo que se escribe en la ficha, separado por comas o espacios.
        assert_eq!(
            parse("producción, bbdd  #cliente-acme;web,,"),
            ["producción", "bbdd", "cliente-acme", "web"]
        );
        assert!(parse("  , ").is_empty());
        assert_eq!(join(&parse("a b")), "a, b");
        assert_eq!(
            parse(&join(&parse("uno, dos tres"))),
            ["uno", "dos", "tres"]
        );
        assert_eq!(label(["web", "bbdd"]), "#web #bbdd");
    }

    #[test]
    fn folders_give_their_tags_to_their_hosts() {
        let (tree, prod, web) = sample();
        let index = Index::build(&tree);
        let tags_of = |name: &str| -> Vec<&str> {
            index
                .entries
                .iter()
                .find(|e| e.session.name == name)
                .unwrap()
                .tags()
                .collect()
        };
        // Las propias primero; luego las de la carpeta más cercana y las de
        // arriba, sin repetir aunque cambien mayúsculas o acentos.
        assert_eq!(
            tags_of("web-01"),
            ["nginx", "cliente-acme", "web", "Producción"]
        );
        assert_eq!(tags_of("web-02"), ["WEB", "Producción"]);
        assert_eq!(tags_of("db-01"), ["bbdd", "producción"]);
        assert_eq!(tags_of("pruebas"), ["bbdd", "Preproducción"]);

        // Lo mismo que resulta al resolver el equipo para conectar.
        for entry in &index.entries {
            let resolved = tree.resolved_session(entry.session.id).unwrap();
            assert_eq!(
                resolved.tags,
                entry.tags().collect::<Vec<_>>(),
                "{}",
                entry.session.name
            );
        }
        // Y el equipo guardado sigue teniendo solo las suyas.
        let stored = index.entries[1].session;
        assert_eq!(stored.tags, ["WEB"]);

        // Lo que explica la ficha: qué carpeta da cada etiqueta.
        assert_eq!(
            inherited(&tree, Some(web)),
            [
                ("Web".to_string(), "web".to_string()),
                ("Web".to_string(), "Producción".to_string()),
            ]
        );
        assert_eq!(
            inherited(&tree, Some(prod)),
            [("Producción".to_string(), "producción".to_string())]
        );
        assert!(inherited(&tree, None).is_empty());

        // Las sugerencias: todas las que hay, de equipos y de carpetas.
        assert_eq!(
            known(&tree),
            [
                "bbdd",
                "cliente-acme",
                "nginx",
                "Preproducción",
                "producción",
                "web"
            ]
        );
        // Lo que se enseña al pasar el ratón por un equipo.
        let shown = labels(&tree);
        assert_eq!(shown.len(), 4);
        let id = index.entries[2].session.id;
        assert_eq!(shown[&id], "#bbdd #producción");
        assert_eq!(
            shown[&index.entries[0].session.id],
            "#nginx #cliente-acme #web #Producción"
        );
        assert_eq!(index.get(id).unwrap().session.name, "db-01");
    }

    #[test]
    fn queries_are_parsed_into_words_and_tags() {
        let q = Query::parse("  Web  #Producción #BBDD 10.0 ");
        assert_eq!(q.words, ["web", "10.0"]);
        assert_eq!(q.tags, ["produccion", "bbdd"]);
        assert!(!q.is_empty());
        // Repetidas, una vez; un «#» a solas no pide nada.
        let q = Query::parse("#a #A # ## web WEB");
        assert_eq!((q.tags.len(), q.words.len()), (1, 1));
        assert!(Query::parse("").is_empty());
        assert!(Query::parse(" # ").is_empty());
        // El «#» solo cuenta al principio de la palabra.
        let q = Query::parse("c# #c#");
        assert_eq!(
            (q.words, q.tags),
            (vec!["c#".to_string()], vec!["c#".into()])
        );
    }

    #[test]
    fn words_search_name_address_user_and_tags() {
        let (tree, ..) = sample();
        // Nombre, dirección y usuario, como el buscador de siempre.
        assert_eq!(names(&tree, "web"), ["web-01", "web-02"]);
        assert_eq!(names(&tree, "10.1"), ["pruebas"]);
        assert_eq!(names(&tree, "postgres"), ["pruebas"]);
        assert_eq!(names(&tree, "example.org").len(), 3);
        // También las etiquetas, propias o heredadas, por un trozo.
        assert_eq!(names(&tree, "nginx"), ["web-01"]);
        assert_eq!(names(&tree, "acme"), ["web-01"]);
        assert_eq!(
            names(&tree, "producc"),
            ["web-01", "web-02", "db-01", "pruebas"]
        );
        // Sin fijarse en mayúsculas ni acentos, en lo escrito ni en lo guardado.
        assert_eq!(names(&tree, "PRODUCCIÓN").len(), 4);
        assert_eq!(names(&tree, "Bbdd"), ["db-01", "pruebas"]);
        // Varias palabras: todas, cada una donde sea.
        assert_eq!(names(&tree, "web 02"), ["web-02"]);
        assert_eq!(names(&tree, "bbdd postgres"), ["pruebas"]);
        assert!(names(&tree, "web postgres").is_empty());
        // Una palabra no casa a caballo entre dos campos.
        assert!(names(&tree, "orgroot").is_empty());
        // Sin nada que pedir, todos y en el orden del árbol.
        assert_eq!(names(&tree, " "), ["web-01", "web-02", "db-01", "pruebas"]);
    }

    #[test]
    fn the_folder_and_the_user_it_gives_count_too() {
        let mut tree = Tree::default();
        let clients = tree.add_folder(None, "Clientes");
        let acme = tree.add_folder(Some(clients), "Acmé Norte");
        if let Some(Node::Folder(f)) = tree.find_mut(clients) {
            f.defaults.username = "deploy".into();
        }
        let mut inherits = host("web-01", &[]);
        inherits.username.clear();
        tree.upsert_session(Some(acme), inherits);
        tree.upsert_session(Some(clients), host("web-02", &[]));
        tree.upsert_session(None, host("acme-backup", &[]));

        // La carpeta en la que está, o una de encima; sin acentos.
        assert_eq!(names(&tree, "acme"), ["web-01", "acme-backup"]);
        assert_eq!(names(&tree, "CLIENTES"), ["web-01", "web-02"]);
        // Dos palabras que no van seguidas, cada una en un dato.
        assert_eq!(names(&tree, "norte web"), ["web-01"]);
        assert_eq!(names(&tree, "clientes 02"), ["web-02"]);
        // El usuario con el que se entra: el suyo o el de la carpeta.
        assert_eq!(names(&tree, "deploy"), ["web-01"]);
        assert_eq!(names(&tree, "root"), ["web-02", "acme-backup"]);
        // Una carpeta no es una etiqueta.
        assert!(names(&tree, "#clientes").is_empty());

        let index = Index::build(&tree);
        let resolved = tree.resolved_session(index.entries[0].session.id).unwrap();
        assert_eq!(index.entries[0].username, resolved.username);
        assert_eq!(index.entries[0].folder, "Clientes / Acmé Norte");
        assert_eq!(index.entries[2].folder, "");
    }

    fn note(tree: &mut Tree, name: &str, notes: &str) {
        let id = search(tree, "")
            .into_iter()
            .find(|s| s.name == name)
            .map(|s| s.id);
        match id.and_then(|id| tree.find_mut(id)) {
            Some(Node::Session(session)) => session.notes = notes.into(),
            _ => panic!("no hay ningún equipo {name}"),
        }
    }

    /// Los que cumplen la búsqueda solo gracias a sus notas.
    fn only_in_notes(tree: &Tree, text: &str) -> Vec<String> {
        let found = Found::new(tree, text, Scope::Everything);
        let sessions = found.sessions(tree).into_iter();
        sessions
            .filter(|s| found.only_in_notes(s.id))
            .map(|s| s.name.clone())
            .collect()
    }

    #[test]
    fn notes_are_searched_too_and_it_is_known_when_it_is_only_by_them() {
        let (mut tree, ..) = sample();
        note(
            &mut tree,
            "db-01",
            "Rack 14, fila B\n\nAvisar a Operación antes de reiniciar web-01",
        );
        note(&mut tree, "web-02", "nginx por delante");
        // En cualquiera de sus líneas, sin mayúsculas ni acentos y con
        // palabras que no van seguidas.
        assert_eq!(names(&tree, "OPERACION"), ["db-01"]);
        assert_eq!(names(&tree, "reiniciar rack"), ["db-01"]);
        assert_eq!(only_in_notes(&tree, "reiniciar rack"), ["db-01"]);
        // Una palabra en las notas y otra en lo que se ve: hace falta la
        // nota, así que se dice.
        assert_eq!(names(&tree, "producción rack"), ["db-01"]);
        assert_eq!(only_in_notes(&tree, "producción rack"), ["db-01"]);
        // Lo que ya se ve por otro lado no es cosa de las notas, esté o no
        // también en ellas.
        assert_eq!(names(&tree, "nginx"), ["web-01", "web-02"]);
        assert_eq!(only_in_notes(&tree, "nginx"), ["web-02"]);
        assert_eq!(names(&tree, "web-01"), ["web-01", "db-01"]);
        assert_eq!(only_in_notes(&tree, "web-01"), ["db-01"]);
        assert!(only_in_notes(&tree, "db-01").is_empty());
        assert!(only_in_notes(&tree, "").is_empty());
        // Una etiqueta se pide entera y no se busca en las notas, pero vale
        // junto con ellas.
        assert!(names(&tree, "#rack").is_empty());
        assert_eq!(only_in_notes(&tree, "#bbdd rack"), ["db-01"]);
        assert!(only_in_notes(&tree, "#bbdd").is_empty());
        // Ni a caballo entre un dato y la nota, ni entre dos líneas.
        assert!(names(&tree, "bbddrack").is_empty());
        assert!(names(&tree, "bavisar").is_empty());

        // Los equipos, en el orden del árbol.
        let found = Found::new(&tree, "web", Scope::Everything);
        let order: Vec<&str> = found.sessions(&tree).iter().map(|s| &*s.name).collect();
        assert_eq!(order, ["web-01", "web-02", "db-01"]);
        assert_eq!((found.len(), found.is_empty()), (3, false));
        assert!(!found.contains(Uuid::nil()) && !found.only_in_notes(Uuid::nil()));
    }

    /// Hay quien apunta contraseñas en las notas: que no salgan en una traza.
    #[test]
    fn notes_are_not_in_the_debug_text() {
        let mut what = Searchable::new(["web-01"], ["nginx"]);
        what.set_notes("la clave es Hunter2");
        assert!(Query::parse("hunter2").finds(&what));
        let shown = format!("{what:?}");
        assert!(
            shown.contains("web-01") && !shown.contains("hunter2"),
            "{shown}"
        );
    }

    /// Lo que se pinta a cada momento no vuelve a recorrer los equipos ni sus
    /// notas, y lo que se fue escribiendo no se guarda para siempre.
    #[test]
    fn a_finder_remembers_what_is_still_being_asked() {
        let (mut tree, ..) = sample();
        note(&mut tree, "db-01", "Rack 14");
        let finder = Finder::default();
        let find = |text: &str| finder.find(&tree, text, Scope::Everything);
        let first = find("rack");
        assert_eq!(*first, Found::new(&tree, "rack", Scope::Everything));
        assert!(Arc::ptr_eq(&first, &find("rack")));
        assert!(!Arc::ptr_eq(&first, &find("rac")));
        // Lo mismo buscado en menos sitios es otra búsqueda.
        assert!(finder.find(&tree, "rack", Scope::Own).is_empty());
        assert!(Arc::ptr_eq(&first, &find("rack")));

        // Todas las vistas que caben y el buscador, unos cuantos fotogramas.
        let views: Vec<String> = (0..crate::views::MAX_VIEWS)
            .map(|n| format!("#etiqueta-{n}"))
            .collect();
        let frame = || -> Vec<Arc<Found>> {
            let all = views.iter().map(String::as_str).chain(["rack"]);
            all.map(&find).collect()
        };
        let painted = frame();
        for _ in 0..3 {
            let again = frame();
            assert!(painted.iter().zip(&again).all(|(a, b)| Arc::ptr_eq(a, b)));
        }

        // Al escribir y borrar mucho, lo viejo se va.
        for n in 0..REMEMBERED * 10 {
            find(&format!("texto {n}"));
        }
        let kept = |text: &str| {
            let asked = finder.asked.lock().unwrap();
            asked.found[&Scope::Everything].contains_key(text)
        };
        assert!(!kept("rack") && !kept("#etiqueta-0") && !kept("texto 0"));
        assert!(kept(&format!("texto {}", REMEMBERED * 10 - 1)));
        let asked = finder.asked.lock().unwrap();
        assert!(asked.found[&Scope::Everything].len() <= REMEMBERED);
        drop(asked);
        assert_eq!(*find("rack"), *first);
    }

    /// La regla de la 0.15, tal como estaba escrita en ella: es la que siguen
    /// las vistas que se guardaron con ella.
    fn rule_of_0_15(tree: &Tree, text: &str) -> Vec<Uuid> {
        fn go(nodes: &[Node], above: &[String], query: &Query, out: &mut Vec<Uuid>) {
            for node in nodes {
                match node {
                    Node::Folder(folder) => {
                        let tags = folder.defaults.tags.iter().map(|tag| key(tag));
                        let above: Vec<String> = above.iter().cloned().chain(tags).collect();
                        go(&folder.children, &above, query, out);
                    }
                    Node::Session(s) => {
                        let tags = s.tags.iter().map(|tag| key(tag));
                        let keys: Vec<String> = tags.chain(above.iter().cloned()).collect();
                        let fields = [&s.display_name(), &s.host, &s.username];
                        let mut lines: Vec<String> = fields.map(|f| normalize(f)).to_vec();
                        lines.extend(keys.iter().cloned());
                        let text = lines.join("\n");
                        if query.tags.iter().all(|tag| keys.contains(tag))
                            && query.words.iter().all(|word| text.contains(word))
                        {
                            out.push(s.id);
                        }
                    }
                }
            }
        }
        let mut out = vec![];
        go(&tree.nodes, &[], &Query::parse(text), &mut out);
        out
    }

    #[test]
    fn what_is_only_of_the_host_is_what_0_15_searched() {
        let mut tree = Tree::default();
        let production = tree.add_folder(None, "Producción");
        let clients = tree.add_folder(None, "Clientes");
        if let Some(Node::Folder(folder)) = tree.find_mut(clients) {
            folder.defaults.username = "prodadmin".into();
            folder.defaults.tags = vec!["Externo".into()];
        }
        tree.upsert_session(Some(production), host("web-01", &["prod"]));
        tree.upsert_session(Some(production), host("wiki", &[]));
        let mut client = host("cliente-uno", &[]);
        client.username.clear();
        tree.upsert_session(Some(clients), client);
        let mut lab = host("lab-01", &[]);
        lab.notes = "NO es producción: se puede romper".into();
        tree.upsert_session(None, lab);
        let mut named = host("nas", &[]);
        named.username = "prodigio".into();
        tree.upsert_session(None, named);

        let found = |text: &str, scope| -> Vec<Uuid> {
            let found = Found::new(&tree, text, scope);
            found.sessions(&tree).iter().map(|s| s.id).collect()
        };
        for text in [
            "",
            "prod",
            "#prod",
            "PRODUCCION",
            "prodadmin",
            "externo",
            "#externo",
            "#externo uno",
            "root",
            "clientes",
            "romper",
            "web prod",
            "example.org",
            "nada",
        ] {
            assert_eq!(
                found(text, Scope::Own),
                rule_of_0_15(&tree, text),
                "«{text}»"
            );
        }
        // La carpeta, el usuario que da y las notas solo cuentan buscando en
        // todo; y lo que solo sale por las notas no puede pasar en lo suyo.
        assert_eq!(found("prod", Scope::Own).len(), 2);
        assert_eq!(found("prod", Scope::Everything).len(), 5);
        let own = Found::new(&tree, "prod", Scope::Own);
        assert!(own.ids().all(|id| !own.only_in_notes(id)));
    }

    #[test]
    fn anything_with_tags_is_searched_with_the_same_rule() {
        let what = Searchable::new(
            ["Correo del cliente", "ana@correo.lan:993"],
            ["Producción", "correo", "PRODUCCION", ""],
        );
        let finds = |text: &str| Query::parse(text).finds(&what);
        assert!(finds("") && finds("cliente correo") && finds("993 ana"));
        // La etiqueta, entera con «#» y por un trozo sin él.
        assert!(finds("#produccion") && finds("produ") && finds("#correo cliente"));
        assert!(!finds("#produ") && !finds("#cliente"));
        // Ni a caballo entre dos datos, ni una sola de las dos palabras.
        assert!(!finds("clienteana") && !finds("correo otro"));
        assert_eq!(
            distinct(["web", "Producción", "WEB", "", "bbdd", "produccion"]),
            ["bbdd", "Producción", "web"]
        );
    }

    #[test]
    fn hash_requires_that_exact_tag() {
        let (tree, ..) = sample();
        // La etiqueta entera: «producción» no es «preproducción».
        assert_eq!(names(&tree, "#producción"), ["web-01", "web-02", "db-01"]);
        assert_eq!(names(&tree, "#PRODUCCION").len(), 3);
        assert_eq!(names(&tree, "#preproduccion"), ["pruebas"]);
        assert!(names(&tree, "#prod").is_empty());
        assert!(names(&tree, "#acme").is_empty());
        assert_eq!(names(&tree, "#cliente-acme"), ["web-01"]);
        // Heredada de la carpeta o propia, da igual.
        assert_eq!(names(&tree, "#web"), ["web-01", "web-02"]);
        // Las condiciones se suman.
        assert_eq!(names(&tree, "#producción #bbdd"), ["db-01"]);
        assert_eq!(names(&tree, "#bbdd"), ["db-01", "pruebas"]);
        assert_eq!(names(&tree, "#producción 02"), ["web-02"]);
        assert!(names(&tree, "#producción #preproducción").is_empty());
        assert!(names(&tree, "#producción postgres").is_empty());
        // Un nombre con «#» no es una etiqueta.
        assert!(names(&tree, "#web-01").is_empty());
        assert_eq!(matching_ids(&tree, "#bbdd").len(), 2);
    }

    #[test]
    fn tags_being_typed_are_completed() {
        let known: Vec<String> = ["bbdd", "Preproducción", "producción", "web"]
            .iter()
            .map(|t| t.to_string())
            .collect();
        assert_eq!(fragment("web #pro"), Some("pro"));
        assert_eq!(fragment("#"), Some(""));
        assert_eq!(fragment("web #pro "), None);
        assert_eq!(fragment("web"), None);
        assert_eq!(fragment(""), None);
        assert_eq!(
            completions("web #PR", &known),
            ["Preproducción", "producción"]
        );
        assert_eq!(completions("#", &known).len(), 4);
        // Ya completa (y sin otra más larga): nada que ofrecer.
        assert!(completions("#web", &known).is_empty());
        assert!(completions("#zzz", &known).is_empty());
        assert!(completions("web", &known).is_empty());
        assert_eq!(complete("web #pro", "producción"), "web #producción ");
        assert_eq!(complete("#", "bbdd"), "#bbdd ");
        assert_eq!(complete("  #b", "bbdd"), "  #bbdd ");
        // Sin etiqueta a medias, se añade al final.
        assert_eq!(complete("web", "bbdd"), "web #bbdd ");
        assert_eq!(complete("web ", "bbdd"), "web #bbdd ");
        assert_eq!(complete("", "bbdd"), "#bbdd ");
    }

    #[test]
    fn the_tag_field_suggests_tags_already_in_use() {
        let known: Vec<String> = ["bbdd", "nginx", "Preproducción", "producción", "web"]
            .iter()
            .map(|t| t.to_string())
            .collect();
        let mut current = parse("nginx, web");
        // En reposo: todas las que aún no tiene, para añadir.
        assert_eq!(
            suggestions("nginx, web", &current, &known),
            (vec!["bbdd", "Preproducción", "producción"], false)
        );
        assert_eq!(suggestions("", &[], &known).0.len(), 5);
        // Escribiendo el principio de alguna: esas, y la elegida sustituye a
        // lo escrito.
        current = parse("nginx, web, PR");
        let (offered, replaces) = suggestions("nginx, web, PR", &current, &known);
        assert_eq!(
            (offered.clone(), replaces),
            (vec!["Preproducción", "producción"], true)
        );
        accept("nginx, web, PR", &mut current, offered[1], replaces);
        assert_eq!(current, ["nginx", "web", "producción"]);
        // Una nueva que no se parece a ninguna: se ofrecen las demás, y
        // elegir una la añade sin tocar la nueva.
        current = parse("nginx, cache");
        let (offered, replaces) = suggestions("nginx, cache", &current, &known);
        assert_eq!((offered.len(), replaces), (4, false));
        accept("nginx, cache", &mut current, "bbdd", replaces);
        assert_eq!(current, ["nginx", "cache", "bbdd"]);
        // Una ya completa que es el principio de otra no se sustituye.
        let longer = vec!["web".to_string(), "webmail".to_string()];
        let mut current = parse("web");
        let (offered, replaces) = suggestions("web", &current, &longer);
        assert_eq!((offered.clone(), replaces), (vec!["webmail"], false));
        accept("web", &mut current, "webmail", replaces);
        assert_eq!(current, ["web", "webmail"]);
        // Con todas puestas no queda nada que ofrecer.
        assert!(suggestions("web, webmail", &current, &longer).0.is_empty());

        // El campo queda escrito como se guarda; la coma final se conserva.
        assert_eq!(
            rewrite("#Nginx   web;;", &parse("#Nginx   web;;")),
            "Nginx, web, "
        );
        assert_eq!(rewrite("nginx,web", &parse("nginx,web")), "nginx, web");
        assert_eq!(rewrite(" , ", &[]), "");
    }

    #[test]
    fn favorites_are_found_and_kept() {
        let (mut tree, prod, _) = sample();
        assert!(favorites(&tree).is_empty());
        let ids: Vec<Uuid> = Index::build(&tree)
            .entries
            .iter()
            .map(|e| e.session.id)
            .collect();
        for id in [ids[3], ids[1]] {
            if let Some(Node::Session(s)) = tree.find_mut(id) {
                s.favorite = true;
            }
        }
        // En el orden del árbol, no en el que se marcaron.
        let found: Vec<&str> = favorites(&tree).iter().map(|s| s.name.as_str()).collect();
        assert_eq!(found, ["web-02", "pruebas"]);
        assert_eq!(favorite_ids(&tree.nodes), BTreeSet::from([ids[1], ids[3]]));

        // Una carpeta que se sustituye por otra versión (la compartida que
        // se sigue) conserva los favoritos de aquí y no acepta los de fuera.
        let Some(Node::Folder(old)) = tree.find(prod).cloned() else {
            panic!("no es una carpeta")
        };
        let mine = favorite_ids(&old.children);
        let mut incoming: Folder = old.clone();
        set_favorites(&mut incoming.children, &BTreeSet::from([ids[0], ids[2]]));
        assert_eq!(favorite_ids(&incoming.children).len(), 2);
        set_favorites(&mut incoming.children, &mine);
        assert_eq!(favorite_ids(&incoming.children), BTreeSet::from([ids[1]]));
    }

    #[test]
    fn old_files_load_without_tags_or_favorites() {
        // Un sessions.json de antes de las etiquetas.
        let json = r#"{"nodes":[
          {"type":"folder","id":"11111111-1111-4111-8111-111111111111","name":"Producción",
           "defaults":{"username":"deploy"},
           "children":[{"type":"session","id":"22222222-2222-4222-8222-222222222222",
             "name":"web-01","protocol":"Ssh","host":"h","port":22,"username":"u",
             "auth":"Agent","key_path":"","notes":""}]}]}"#;
        let tree: Tree = serde_json::from_str(json).unwrap();
        let index = Index::build(&tree);
        let entry = &index.entries[0];
        assert!(entry.session.tags.is_empty() && !entry.session.favorite);
        assert!(entry.tags().next().is_none());
        assert!(known(&tree).is_empty() && favorites(&tree).is_empty());
        assert!(labels(&tree).is_empty());
        // Sin etiquetas ni favorito no se escribe nada nuevo.
        let text = serde_json::to_string(&tree).unwrap();
        assert!(
            !text.contains("etiquetas") && !text.contains("favorito"),
            "{text}"
        );

        // Con ellos, van con nombre en español y se recuperan.
        let mut tree = tree;
        let id = entry_id(&tree);
        if let Some(Node::Session(s)) = tree.find_mut(id) {
            s.tags = vec!["bbdd".into()];
            s.favorite = true;
        }
        let Some(Node::Folder(f)) = tree.nodes.first_mut() else {
            panic!("no es una carpeta")
        };
        f.defaults = FolderDefaults {
            tags: vec!["producción".into()],
            ..f.defaults.clone()
        };
        let text = serde_json::to_string(&tree).unwrap();
        assert!(text.contains(r#""etiquetas":["bbdd"]"#), "{text}");
        assert!(text.contains(r#""favorito":true"#), "{text}");
        assert!(text.contains(r#""etiquetas":["producción"]"#), "{text}");
        assert_eq!(serde_json::from_str::<Tree>(&text).unwrap(), tree);
        assert_eq!(names(&tree, "#producción #bbdd"), ["web-01"]);
    }

    fn entry_id(tree: &Tree) -> Uuid {
        Index::build(tree).entries[0].session.id
    }
}
