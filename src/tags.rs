//! Etiquetas de los equipos, favoritos y búsqueda por texto y por etiqueta.
//!
//! Una etiqueta es un texto corto y libre («producción», «bbdd»,
//! «cliente-acme») sin espacios: en el buscador se escribe `#etiqueta`. Un
//! equipo tiene las suyas más las que le dan las carpetas que lo contienen
//! (como el usuario o la autenticación, véase [`crate::model::FolderDefaults`]).
//!
//! La búsqueda es la misma en el buscador del árbol y en las vistas
//! guardadas ([`crate::views`]): las palabras sueltas se buscan en el nombre,
//! la dirección, el usuario y las etiquetas; `#etiqueta` exige esa etiqueta,
//! y todas las condiciones deben cumplirse. No importan las mayúsculas ni
//! los acentos.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use uuid::Uuid;

use crate::model::{Node, Session, Tree};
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
    fn go(nodes: &[Node], out: &mut BTreeMap<String, String>) {
        for node in nodes {
            let tags = match node {
                Node::Folder(folder) => &folder.defaults.tags,
                Node::Session(session) => &session.tags,
            };
            for tag in tags {
                out.entry(key(tag)).or_insert_with(|| tag.clone());
            }
            if let Node::Folder(folder) = node {
                go(&folder.children, out);
            }
        }
    }
    let mut out = BTreeMap::new();
    go(&tree.nodes, &mut out);
    out.remove("");
    out.into_values().collect()
}

// ----------------------------------------------------------------------
// Búsqueda
// ----------------------------------------------------------------------

/// Una búsqueda ya analizada.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    /// Palabras que deben aparecer en el nombre, la dirección, el usuario o
    /// alguna etiqueta (sin mayúsculas ni acentos).
    pub words: Vec<String>,
    /// Etiquetas que el equipo debe tener (ya como [`key`]).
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

    pub fn matches(&self, entry: &Entry<'_>) -> bool {
        self.tags.iter().all(|tag| entry.keys.contains(tag))
            && self.words.iter().all(|word| entry.text.contains(word))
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
    /// Nombre, dirección, usuario y etiquetas, uno por línea, sin
    /// mayúsculas ni acentos.
    text: String,
    /// Sus etiquetas (propias y heredadas), para compararlas.
    keys: Vec<String>,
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

/// Recorre los equipos del árbol, en su orden, con las etiquetas que cada
/// uno recibe de sus carpetas (las que no tiene ya, de la carpeta más
/// cercana a la raíz) y todas las suyas en forma de comparar.
fn visit<'a>(
    nodes: &'a [Node],
    above: &mut Vec<&'a [String]>,
    found: &mut impl FnMut(&'a Session, Vec<&'a str>, Vec<String>),
) {
    for node in nodes {
        match node {
            Node::Folder(folder) => {
                above.push(&folder.defaults.tags);
                visit(&folder.children, above, found);
                above.pop();
            }
            Node::Session(session) => {
                let mut keys: Vec<String> = vec![];
                for tag in &session.tags {
                    let tag = key(tag);
                    if !tag.is_empty() && !keys.contains(&tag) {
                        keys.push(tag);
                    }
                }
                let mut inherited = vec![];
                for tag in above.iter().rev().flat_map(|tags| tags.iter()) {
                    let wanted = key(tag);
                    if !wanted.is_empty() && !keys.contains(&wanted) {
                        keys.push(wanted);
                        inherited.push(tag.as_str());
                    }
                }
                found(session, inherited, keys);
            }
        }
    }
}

/// Las etiquetas de cada equipo que tiene alguna, como se enseñan
/// («#web #producción»: primero las propias y luego las de sus carpetas).
pub fn labels(tree: &Tree) -> HashMap<Uuid, String> {
    let mut out = HashMap::new();
    visit(&tree.nodes, &mut vec![], &mut |session, inherited, _| {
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
        visit(&tree.nodes, &mut vec![], &mut |session, inherited, keys| {
            let mut text = normalize(&session.display_name());
            for field in [&session.host, &session.username] {
                text.push('\n');
                text.push_str(&normalize(field));
            }
            for tag in &keys {
                text.push('\n');
                text.push_str(tag);
            }
            entries.push(Entry {
                session,
                inherited,
                text,
                keys,
            });
        });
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
