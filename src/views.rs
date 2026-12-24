//! Vistas guardadas («carpetas dinámicas»): una búsqueda con nombre que se
//! enseña arriba del árbol como una carpeta que se rellena sola con los
//! equipos que la cumplen, estén donde estén. Los equipos no se mueven: la
//! vista solo los enseña.
//!
//! Se guardan en `vistas.json`, aparte del árbol, y viajan con la
//! sincronización como los snippets: cada vista es un elemento que se
//! fusiona campo a campo ([`crate::sync`]). No se publican con las carpetas
//! compartidas.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::{Protocol, Tree};
use crate::tags::{Found, Scope};

/// Nombre del fichero de la carpeta de datos.
pub const FILE: &str = "vistas.json";
/// Vistas que se admiten (también de un fichero que llegue de fuera).
pub const MAX_VIEWS: usize = 200;
const MAX_NAME: usize = 80;
const MAX_QUERY: usize = 300;

/// Una búsqueda guardada con nombre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub id: Uuid,
    #[serde(default, rename = "nombre")]
    pub name: String,
    /// La búsqueda, como se escribe en el buscador del árbol
    /// ([`crate::tags::Query`]).
    #[serde(default, rename = "busqueda")]
    pub query: String,
    /// Sus palabras se buscan también en las carpetas y en las notas, como en
    /// el buscador del árbol. Las guardadas con la 0.15, que no lo hacía, no
    /// lo llevan y siguen como estaban: en los equipos de una vista se
    /// ejecutan órdenes (y el panel de estado lo hace solo), así que
    /// actualizar no puede añadirle ninguno.
    #[serde(
        default,
        rename = "carpetas_y_notas",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub wide: bool,
}

/// Texto de una línea, sin caracteres de control y recortado.
fn single_line(text: &str, max: usize) -> String {
    text.chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

impl View {
    pub fn new(name: &str, query: &str) -> Self {
        let mut view = Self {
            id: Uuid::new_v4(),
            name: name.to_string(),
            query: query.to_string(),
            wide: true,
        };
        view.sanitize();
        view
    }

    /// Deja el nombre y la búsqueda en una línea y con un tamaño razonable.
    pub fn sanitize(&mut self) {
        let name = single_line(&self.name, MAX_NAME);
        if name != self.name {
            self.name = name;
        }
        let query = single_line(&self.query, MAX_QUERY);
        if query != self.query {
            self.query = query;
        }
    }

    /// Como se le nombra al usuario: su nombre o, si no tiene, su búsqueda.
    pub fn title(&self) -> &str {
        if self.name.is_empty() {
            &self.query
        } else {
            &self.name
        }
    }

    /// Dónde busca sus palabras.
    pub fn scope(&self) -> Scope {
        if self.wide {
            Scope::Everything
        } else {
            Scope::Own
        }
    }

    /// Los equipos del árbol que la cumplen ahora. Todo lo que enseñe los de
    /// una vista, o haga algo en ellos, pasa por aquí (o por
    /// `tree_look_view::of_view`, que lo recuerda): son los mismos en todas
    /// partes.
    pub fn found(&self, tree: &Tree) -> Found {
        Found::new(tree, &self.query, self.scope())
    }

    /// Los identificadores de [`View::found`].
    pub fn host_ids(&self, tree: &Tree) -> BTreeSet<Uuid> {
        self.found(tree).ids().collect()
    }
}

/// Los equipos SSH sobre los que actúan «Ejecutar una orden en sus equipos»
/// y el panel de estado, en el orden del árbol y con su ruta legible: los de
/// una carpeta con sus subcarpetas (`None`: todos) y, si se indica una
/// vista, de ellos solo los que la cumplen, estén en la carpeta que estén.
pub fn ssh_hosts(tree: &Tree, folder: Option<Uuid>, view: Option<&View>) -> Vec<(Uuid, String)> {
    let in_view = view.map(|view| view.found(tree));
    ssh_hosts_among(tree, folder, in_view.as_ref())
}

/// Lo mismo, con los que cumplen la vista ya buscados: es lo que le hace
/// falta a quien los pinta en cada fotograma.
pub fn ssh_hosts_among(
    tree: &Tree,
    folder: Option<Uuid>,
    in_view: Option<&Found>,
) -> Vec<(Uuid, String)> {
    tree.session_paths()
        .into_iter()
        .filter(|(id, _)| {
            tree.session(*id)
                .is_some_and(|s| s.protocol == Protocol::Ssh)
                && folder.is_none_or(|folder| tree.is_inside(folder, *id))
                && in_view.is_none_or(|found| found.contains(*id))
        })
        .collect()
}

/// Las vistas del usuario, en el orden en que se enseñan: el alfabético (así
/// es el mismo en todos sus equipos sin tener que sincronizarlo).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewStore {
    #[serde(default, rename = "vistas")]
    pub views: Vec<View>,
}

impl ViewStore {
    pub fn file(dir: &Path) -> PathBuf {
        dir.join(FILE)
    }

    /// Lee el fichero. Si no existe no hay vistas; si está dañado es un
    /// error (para que la sincronización no lo tome por «las he borrado»).
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        match std::fs::read(path) {
            Ok(data) => {
                let mut store: Self = serde_json::from_slice(&data)?;
                store.sanitize();
                Ok(store)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        crate::paths::write_private(path, &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    /// Sin vistas repetidas ni vacías, con los textos acotados, como mucho
    /// [`MAX_VIEWS`] y por orden alfabético.
    pub fn sanitize(&mut self) {
        let mut seen = BTreeSet::new();
        self.views.retain_mut(|view| {
            view.sanitize();
            !view.query.is_empty() && seen.insert(view.id)
        });
        self.views.truncate(MAX_VIEWS);
        self.sort();
    }

    fn sort(&mut self) {
        self.views
            .sort_by_cached_key(|view| (crate::palette::normalize(view.title()), view.id));
    }

    pub fn get(&self, id: Uuid) -> Option<&View> {
        self.views.iter().find(|view| view.id == id)
    }

    /// Crea o actualiza una vista (por su identificador). Devuelve `false`
    /// si no se guarda: no busca nada, o ya hay demasiadas.
    pub fn upsert(&mut self, mut view: View) -> bool {
        view.sanitize();
        if view.query.is_empty() {
            return false;
        }
        if view.name.is_empty() {
            view.name = view.query.clone();
        }
        match self.views.iter().position(|known| known.id == view.id) {
            Some(position) => self.views[position] = view,
            None if self.views.len() < MAX_VIEWS => self.views.push(view),
            None => return false,
        }
        self.sort();
        true
    }

    pub fn remove(&mut self, id: Uuid) -> Option<View> {
        let position = self.views.iter().position(|view| view.id == id)?;
        Some(self.views.remove(position))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Node, Session};

    fn host(name: &str, tags: &[&str]) -> Session {
        Session {
            name: name.into(),
            host: format!("{name}.example.org"),
            username: "root".into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            ..Default::default()
        }
    }

    fn names(tree: &Tree, view: &View) -> Vec<String> {
        let ids = view.host_ids(tree);
        tree.session_paths()
            .into_iter()
            .filter(|(id, _)| ids.contains(id))
            .map(|(_, path)| path)
            .collect()
    }

    #[test]
    fn views_fill_themselves_wherever_the_hosts_are() {
        let mut tree = Tree::default();
        let madrid = tree.add_folder(None, "Madrid");
        let lisboa = tree.add_folder(None, "Lisboa");
        if let Some(Node::Folder(f)) = tree.find_mut(lisboa) {
            f.defaults.tags = vec!["producción".into()];
        }
        let web = host("web-01", &["producción", "web"]);
        tree.upsert_session(Some(madrid), web.clone());
        tree.upsert_session(Some(madrid), host("pruebas", &["web"]));
        tree.upsert_session(Some(lisboa), host("db-01", &["bbdd"]));
        let before = tree.clone();

        let all = View::new("Todo producción", "#producción");
        assert_eq!(names(&tree, &all), ["Madrid / web-01", "Lisboa / db-01"]);
        let webs = View::new("Web de producción", "#producción #web");
        assert_eq!(names(&tree, &webs), ["Madrid / web-01"]);
        // Enseñar no mueve nada.
        assert_eq!(tree, before);

        // Se rellena sola: un equipo nuevo con la etiqueta entra…
        let late = host("cache-01", &["Producción"]);
        tree.upsert_session(None, late.clone());
        assert_eq!(
            names(&tree, &all),
            ["Madrid / web-01", "Lisboa / db-01", "cache-01"]
        );
        // …uno que la pierde sale, y uno que cambia de carpeta la hereda.
        if let Some(Node::Session(s)) = tree.find_mut(web.id) {
            s.tags.retain(|t| t != "producción");
        }
        assert_eq!(names(&tree, &all), ["Lisboa / db-01", "cache-01"]);
        assert!(tree.move_node(web.id, Some(lisboa)));
        assert_eq!(
            names(&tree, &all),
            ["Lisboa / db-01", "Lisboa / web-01", "cache-01"]
        );
        // Al borrar un equipo desaparece de la vista: no guarda referencias.
        tree.remove(late.id);
        assert_eq!(names(&tree, &all), ["Lisboa / db-01", "Lisboa / web-01"]);
    }

    #[test]
    fn folder_actions_work_on_the_ssh_hosts_of_a_view() {
        let mut tree = Tree::default();
        let madrid = tree.add_folder(None, "Madrid");
        let lisboa = tree.add_folder(None, "Lisboa");
        if let Some(Node::Folder(f)) = tree.find_mut(lisboa) {
            f.defaults.tags = vec!["producción".into()];
        }
        tree.upsert_session(Some(madrid), host("web-01", &["producción"]));
        tree.upsert_session(Some(madrid), host("pruebas", &[]));
        tree.upsert_session(Some(lisboa), host("db-01", &[]));
        // Un escritorio remoto con la etiqueta: no es de los que se ejecutan.
        let mut desktop = host("win-01", &["producción"]);
        desktop.protocol = Protocol::Rdp;
        tree.upsert_session(Some(lisboa), desktop);
        let names = |folder, view: Option<&View>| -> Vec<String> {
            ssh_hosts(&tree, folder, view)
                .into_iter()
                .map(|(_, path)| path)
                .collect()
        };
        // Como siempre: una carpeta, o todas.
        assert_eq!(
            names(Some(madrid), None),
            ["Madrid / web-01", "Madrid / pruebas"]
        );
        assert_eq!(names(None, None).len(), 3);
        // Una vista: sus equipos SSH, de las carpetas que sean.
        let prod = View::new("Todo producción", "#producción");
        assert_eq!(
            names(None, Some(&prod)),
            ["Madrid / web-01", "Lisboa / db-01"]
        );
        assert_eq!(prod.host_ids(&tree).len(), 3);
        let none = View::new("Nada", "#no-existe");
        assert!(names(None, Some(&none)).is_empty());
    }

    /// Actualizar no puede hacer que una orden, o una comprobación del panel
    /// de estado, llegue a un equipo al que antes no llegaba.
    #[test]
    fn a_view_from_0_15_gathers_the_same_hosts_as_there() {
        let mut tree = Tree::default();
        let production = tree.add_folder(None, "Producción");
        let staging = tree.add_folder(None, "Preproducción");
        let clients = tree.add_folder(None, "Clientes");
        if let Some(Node::Folder(folder)) = tree.find_mut(clients) {
            folder.defaults.username = "prodadmin".into();
        }
        tree.upsert_session(Some(production), host("web-01", &["prod"]));
        tree.upsert_session(Some(staging), host("web-pre-01", &["pre"]));
        let mut client = host("cliente-uno", &[]);
        client.username.clear();
        tree.upsert_session(Some(clients), client);
        let mut lab = host("lab-01", &[]);
        lab.notes = "NO es producción: se puede romper".into();
        tree.upsert_session(None, lab);

        // El fichero, tal como lo deja la 0.15.
        let dir = tempfile::tempdir().unwrap();
        let path = ViewStore::file(dir.path());
        let id = Uuid::new_v4();
        std::fs::write(
            &path,
            format!(r#"{{"vistas":[{{"id":"{id}","nombre":"De prod","busqueda":"prod"}}]}}"#),
        )
        .unwrap();
        let mut store = ViewStore::load(&path).unwrap();
        let old = store.get(id).unwrap().clone();
        let everywhere = |view: &View| -> [Vec<String>; 3] {
            let ssh = ssh_hosts(&tree, None, Some(view)).into_iter();
            let source = crate::connect_all::Source::View(view.clone());
            let all = crate::connect_all::list(&tree, &source, true).into_iter();
            [
                names(&tree, view),
                ssh.map(|(_, path)| path).collect(),
                all.map(|host| match host.folder.as_str() {
                    "" => host.name,
                    folder => format!("{folder} / {}", host.name),
                })
                .collect(),
            ]
        };
        assert_eq!(everywhere(&old), [["Producción / web-01"]; 3]);
        // Una guardada ahora con lo mismo: también por la carpeta, por el
        // usuario que da y por las notas.
        let new = View::new("Todo prod", "prod");
        for found in everywhere(&new) {
            assert_eq!(found.len(), 4, "{found:?}");
        }

        // Cambiarle el nombre no cambia nada más, y al guardarla sigue como
        // la escribió la 0.15; la nueva lleva su marca, que la 0.15 no
        // entiende pero no le estorba.
        assert!(store.upsert(View {
            name: "Producción".into(),
            ..old.clone()
        }));
        assert!(store.upsert(new.clone()));
        store.save(&path).unwrap();
        let store = ViewStore::load(&path).unwrap();
        assert_eq!(everywhere(store.get(id).unwrap()), everywhere(&old));
        assert_eq!(store.get(new.id), Some(&new));
        let written = std::fs::read_to_string(&path).unwrap();
        assert_eq!(written.matches("\"carpetas_y_notas\": true").count(), 1);
        assert_eq!(written.matches("carpetas_y_notas").count(), 1);
    }

    #[test]
    fn the_store_keeps_views_tidy_and_survives_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = ViewStore::file(dir.path());
        assert!(path.ends_with("vistas.json"));
        // Sin fichero no hay vistas.
        assert_eq!(ViewStore::load(&path).unwrap(), ViewStore::default());

        let mut store = ViewStore::default();
        let prod = View::new("  Todo\nproducción ", " #producción ");
        assert_eq!(
            (prod.name.as_str(), prod.query.as_str()),
            ("Todo producción", "#producción")
        );
        assert!(store.upsert(prod.clone()));
        // Sin nombre, se llama como su búsqueda; sin búsqueda, no se guarda.
        assert!(store.upsert(View::new("", "#bbdd web")));
        assert!(!store.upsert(View::new("vacía", "   ")));
        assert!(store.upsert(View::new("ácido", "acido")));
        // Por orden alfabético, sin fijarse en mayúsculas ni acentos.
        let titles = |store: &ViewStore| -> Vec<String> {
            store.views.iter().map(|v| v.title().to_string()).collect()
        };
        assert_eq!(titles(&store), ["#bbdd web", "ácido", "Todo producción"]);
        // Renombrar y cambiar la búsqueda: la misma vista, donde le toque.
        assert!(store.upsert(View {
            id: prod.id,
            name: "Producción".into(),
            query: "#producción #web".into(),
            wide: true,
        }));
        assert_eq!(titles(&store), ["#bbdd web", "ácido", "Producción"]);
        assert_eq!(store.get(prod.id).unwrap().query, "#producción #web");

        store.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("\"vistas\"") && text.contains("\"busqueda\""),
            "{text}"
        );
        assert_eq!(ViewStore::load(&path).unwrap(), store);

        assert_eq!(store.remove(prod.id).unwrap().name, "Producción");
        assert!(store.remove(prod.id).is_none());
        assert_eq!(store.views.len(), 2);

        // Un fichero dañado es un error, no «sin vistas».
        std::fs::write(&path, "{ esto no es json").unwrap();
        assert!(ViewStore::load(&path).is_err());
    }

    #[test]
    fn files_from_elsewhere_are_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let path = ViewStore::file(dir.path());
        let id = Uuid::new_v4();
        let mut views: Vec<View> = (0..MAX_VIEWS + 50)
            .map(|i| View {
                id: Uuid::new_v4(),
                name: format!("vista {i}"),
                query: "#a".into(),
                wide: false,
            })
            .collect();
        // Repetida, sin búsqueda y con textos enormes o de varias líneas.
        views.insert(
            0,
            View {
                id,
                name: "x".repeat(5000),
                query: format!("#uno\n#dos\u{7} {}", "y".repeat(5000)),
                wide: true,
            },
        );
        views.insert(
            1,
            View {
                id,
                name: "repetida".into(),
                query: "#a".into(),
                wide: false,
            },
        );
        views.insert(
            2,
            View {
                id: Uuid::new_v4(),
                name: "sin búsqueda".into(),
                query: " \n ".into(),
                wide: false,
            },
        );
        std::fs::write(&path, serde_json::to_vec(&ViewStore { views }).unwrap()).unwrap();
        let store = ViewStore::load(&path).unwrap();
        assert_eq!(store.views.len(), MAX_VIEWS);
        let first = store.get(id).unwrap();
        assert_eq!(first.name.chars().count(), MAX_NAME);
        assert_eq!(first.query.chars().count(), MAX_QUERY);
        assert!(first.query.starts_with("#uno #dos y"), "{}", first.query);
        assert!(store.views.iter().all(|v| !v.query.is_empty()));
        assert_eq!(store.views.iter().filter(|v| v.id == id).count(), 1);
        // Campos que falten o de más (otra versión) no impiden leerlo.
        std::fs::write(
            &path,
            format!(r#"{{"vistas":[{{"id":"{id}","busqueda":"web","color":"rojo"}}],"otro":1}}"#),
        )
        .unwrap();
        let store = ViewStore::load(&path).unwrap();
        assert_eq!(store.views[0].query, "web");
        assert_eq!(store.views[0].name, "");
        assert_eq!(store.views[0].title(), "web");
    }
}
