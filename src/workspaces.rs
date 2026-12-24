//! Espacios de trabajo: conjuntos de pestañas con nombre que se abren de
//! golpe. «Guardia», por ejemplo: cuatro terminales a producción en
//! mosaico, el panel de estado de una carpeta y un túnel del gestor.
//!
//! Cada espacio guarda sus pestañas igual que se guardan para reabrirlas al
//! arrancar ([`crate::ui::SavedTab`]): en su orden, con el nombre que se les
//! puso a mano y la sesión de tmux en la que estaban; además, cuál estaba
//! activa, la vista dividida (qué pestañas y en cuántas columnas) y, si se
//! pide, los túneles del gestor que estaban en marcha y el panel de estado
//! abierto. No hay nada secreto: solo identificadores de equipos, túneles,
//! carpetas y vistas, que se buscan al abrirlo; lo que ya no existe se salta
//! y se avisa.
//!
//! Se guardan en `espacios.json`, entran en la copia de seguridad y viajan
//! con la sincronización como los snippets ([`crate::sync`]): cada espacio es
//! un elemento que se fusiona campo a campo, y su orden también viaja. No se
//! publican con las carpetas compartidas.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::i18n::tr;
use crate::trf;
use crate::ui::SavedTab;

/// Nombre del fichero de la carpeta de datos.
pub const FILE: &str = "espacios.json";
/// Espacios que se admiten (también de un fichero que llegue de fuera).
pub const MAX_WORKSPACES: usize = 200;
/// Pestañas de un espacio.
pub const MAX_TABS: usize = 64;
/// Longitud de un nombre, en caracteres.
pub const MAX_NAME: usize = 80;
const MAX_LABEL: usize = 200;
const MAX_KIND: usize = 32;
/// Una ruta guardada (de un fichero seguido, de la carpeta de un explorador).
const MAX_PATH: usize = 4096;
const MAX_TUNNELS: usize = 64;
const MAX_PANELS: usize = 8;
const MAX_COLUMNS: usize = 16;

/// Un espacio de trabajo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: Uuid,
    #[serde(default, rename = "nombre")]
    pub name: String,
    #[serde(default, rename = "pestanas")]
    pub tabs: Vec<WorkspaceTab>,
    /// Posición de la pestaña que estaba activa.
    #[serde(default, rename = "activa")]
    pub active: usize,
    /// La vista dividida, si estaba puesta.
    #[serde(default, rename = "mosaico", skip_serializing_if = "Option::is_none")]
    pub mosaic: Option<Mosaic>,
    /// Túneles del gestor que se inician al abrirlo.
    #[serde(default, rename = "tuneles", skip_serializing_if = "Vec::is_empty")]
    pub tunnels: Vec<Uuid>,
    /// Paneles de estado que se abren (hoy cabe uno a la vez: el primero).
    #[serde(default, rename = "paneles", skip_serializing_if = "Vec::is_empty")]
    pub panels: Vec<Panel>,
}

/// Una pestaña de un espacio: la misma que se reabre al arrancar, y cómo se
/// llamaba al guardarla (para nombrarla en los avisos si su equipo ya no
/// existe).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceTab {
    #[serde(flatten)]
    pub tab: SavedTab,
    #[serde(default, rename = "etiqueta", skip_serializing_if = "String::is_empty")]
    pub label: String,
}

/// La vista dividida de un espacio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mosaic {
    /// Todos sus terminales.
    #[serde(default, rename = "todos")]
    pub all: bool,
    /// Si no son todos, cuáles: su posición en la lista de pestañas.
    #[serde(default, rename = "pestanas", skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<usize>,
    /// Columnas; 0 = las que mejor cuadren.
    #[serde(default, rename = "columnas")]
    pub columns: usize,
}

/// Un panel de estado: el de una carpeta (ninguna: todos los equipos) o el
/// de una vista guardada.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Panel {
    #[serde(default, rename = "carpeta", skip_serializing_if = "Option::is_none")]
    pub folder: Option<Uuid>,
    #[serde(default, rename = "vista", skip_serializing_if = "Option::is_none")]
    pub view: Option<Uuid>,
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

impl Mosaic {
    /// La vista dividida tal como está: `saved` son las pestañas abiertas
    /// que se guardan (sus identificadores, en el orden del espacio).
    /// `None` si no está puesta.
    pub fn capture(
        enabled: bool,
        all: bool,
        chosen: &BTreeSet<u64>,
        columns: usize,
        saved: &[u64],
    ) -> Option<Self> {
        if !enabled {
            return None;
        }
        let tabs = if all {
            vec![]
        } else {
            saved
                .iter()
                .enumerate()
                .filter(|(_, id)| chosen.contains(id))
                .map(|(index, _)| index)
                .collect()
        };
        Some(Self { all, tabs, columns })
    }

    /// Las pestañas del mosaico una vez reabiertas: `opened[i]` es la
    /// pestaña nueva de la i-ésima del espacio, si se ha abierto.
    pub fn tiles(&self, opened: &[Option<u64>]) -> BTreeSet<u64> {
        if self.all {
            opened.iter().flatten().copied().collect()
        } else {
            self.tabs
                .iter()
                .filter_map(|index| opened.get(*index).copied().flatten())
                .collect()
        }
    }
}

impl Workspace {
    pub fn new(name: &str) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: single_line(name, MAX_NAME),
            tabs: vec![],
            active: 0,
            mosaic: None,
            tunnels: vec![],
            panels: vec![],
        }
    }

    /// Deja todo acotado y coherente: lo que llega de un fichero (o de otro
    /// equipo) no es de fiar.
    pub fn sanitize(&mut self) {
        let name = single_line(&self.name, MAX_NAME);
        if name != self.name {
            self.name = name;
        }
        self.tabs.retain(|tab| {
            let kind = tab.tab.kind.trim();
            !kind.is_empty() && kind.chars().count() <= MAX_KIND
        });
        self.tabs.truncate(MAX_TABS);
        for tab in &mut self.tabs {
            let label = single_line(&tab.label, MAX_LABEL);
            if label != tab.label {
                tab.label = label;
            }
            if let Some(title) = &tab.tab.title {
                let clean = single_line(title, MAX_LABEL);
                if clean.is_empty() {
                    tab.tab.title = None;
                } else if clean != *title {
                    tab.tab.title = Some(clean);
                }
            }
            // Una sesión de tmux con un nombre que no se puede escribir en
            // una orden no se recuerda.
            if let Some(crate::tmux::Mode::Always(name)) = &tab.tab.tmux
                && !crate::tmux::valid_name(name)
            {
                tab.tab.tmux = None;
            }
            let saved = &mut tab.tab;
            for path in [&mut saved.path, &mut saved.local_path, &mut saved.left_path] {
                if path.as_ref().is_some_and(|path| path.len() > MAX_PATH) {
                    *path = None;
                }
            }
        }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        if let Some(mosaic) = &mut self.mosaic {
            let mut seen = BTreeSet::new();
            let count = self.tabs.len();
            mosaic
                .tabs
                .retain(|index| *index < count && seen.insert(*index));
            mosaic.columns = mosaic.columns.min(MAX_COLUMNS);
            if mosaic.all {
                mosaic.tabs.clear();
            }
        }
        let mut seen = BTreeSet::new();
        self.tunnels.retain(|id| seen.insert(*id));
        self.tunnels.truncate(MAX_TUNNELS);
        self.panels.truncate(MAX_PANELS);
    }

    /// No abre nada.
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty() && self.tunnels.is_empty() && self.panels.is_empty()
    }
}

/// Los espacios del usuario, en el orden que él les da.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceStore {
    #[serde(default, rename = "espacios")]
    pub workspaces: Vec<Workspace>,
}

impl WorkspaceStore {
    pub fn file(dir: &Path) -> PathBuf {
        dir.join(FILE)
    }

    /// Lee el fichero tal cual. Si no existe no hay espacios; si algo no se
    /// entiende es un error (para que la sincronización no lo tome por «los
    /// he borrado»).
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

    /// Lee el fichero para la interfaz: se queda con los espacios que se
    /// entienden y dice cuántos ha tenido que dejar. Solo es un error que el
    /// fichero entero no se pueda leer.
    pub fn load_lenient(path: &Path) -> anyhow::Result<(Self, usize)> {
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Self::default(), 0));
            }
            Err(e) => return Err(e.into()),
        };
        let value: serde_json::Value = serde_json::from_slice(&data)?;
        let list = match value.get("espacios") {
            None | Some(serde_json::Value::Null) if value.is_object() => vec![],
            Some(serde_json::Value::Array(list)) => list.clone(),
            _ => anyhow::bail!("{}", tr("no es un fichero de espacios de trabajo")),
        };
        let total = list.len();
        let mut store = Self {
            workspaces: list
                .into_iter()
                .filter_map(|item| serde_json::from_value(item).ok())
                .collect(),
        };
        let parsed = store.workspaces.len();
        store.sanitize();
        Ok((store, total - parsed))
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        crate::paths::write_private(path, &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    /// Sin espacios repetidos, todos acotados y como mucho
    /// [`MAX_WORKSPACES`].
    pub fn sanitize(&mut self) {
        let mut seen = BTreeSet::new();
        self.workspaces.retain_mut(|workspace| {
            workspace.sanitize();
            seen.insert(workspace.id)
        });
        self.workspaces.truncate(MAX_WORKSPACES);
    }

    pub fn get(&self, id: Uuid) -> Option<&Workspace> {
        self.workspaces.iter().find(|w| w.id == id)
    }

    /// ¿Hay otro espacio (que no sea `except`) con este nombre, sin
    /// distinguir mayúsculas ni acentos?
    pub fn name_taken(&self, name: &str, except: Option<Uuid>) -> bool {
        let wanted = crate::palette::normalize(name.trim());
        self.workspaces
            .iter()
            .any(|w| Some(w.id) != except && crate::palette::normalize(w.name.trim()) == wanted)
    }

    /// Crea o sustituye un espacio (por su identificador; uno nuevo va al
    /// final). Devuelve `false` si no cabe.
    pub fn upsert(&mut self, mut workspace: Workspace) -> bool {
        workspace.sanitize();
        match self.workspaces.iter().position(|w| w.id == workspace.id) {
            Some(position) => self.workspaces[position] = workspace,
            None if self.workspaces.len() < MAX_WORKSPACES => self.workspaces.push(workspace),
            None => return false,
        }
        true
    }

    pub fn rename(&mut self, id: Uuid, name: &str) -> bool {
        match self.workspaces.iter_mut().find(|w| w.id == id) {
            Some(workspace) => {
                workspace.name = single_line(name, MAX_NAME);
                true
            }
            None => false,
        }
    }

    pub fn remove(&mut self, id: Uuid) -> Option<Workspace> {
        let position = self.workspaces.iter().position(|w| w.id == id)?;
        Some(self.workspaces.remove(position))
    }

    /// Sube (`delta < 0`) o baja un espacio en la lista. Devuelve `false`
    /// si ya estaba en el extremo.
    pub fn move_by(&mut self, id: Uuid, delta: isize) -> bool {
        let Some(from) = self.workspaces.iter().position(|w| w.id == id) else {
            return false;
        };
        let to = from as isize + delta;
        if to < 0 || to as usize >= self.workspaces.len() {
            return false;
        }
        let workspace = self.workspaces.remove(from);
        self.workspaces.insert(to as usize, workspace);
        true
    }

    /// El espacio que se pide por su nombre (primero tal cual y luego sin
    /// distinguir mayúsculas) o por su identificador. Si hay varios con ese
    /// nombre, es un error.
    pub fn find(&self, query: &str) -> Result<Uuid, String> {
        let query = query.trim();
        if let Ok(id) = Uuid::parse_str(query)
            && self.get(id).is_some()
        {
            return Ok(id);
        }
        let candidates = |same: &dyn Fn(&str) -> bool| -> Vec<Uuid> {
            self.workspaces
                .iter()
                .filter(|w| same(w.name.trim()))
                .map(|w| w.id)
                .collect()
        };
        let mut found = candidates(&|name| name == query);
        if found.is_empty() {
            let lower = query.to_lowercase();
            found = candidates(&|name| name.to_lowercase() == lower);
        }
        match found.as_slice() {
            [id] => Ok(*id),
            [] => Err(trf!(
                "No hay ningún espacio de trabajo que se llame «{nombre}»",
                nombre = crate::launch::shown(query)
            )),
            several => Err(trf!(
                "Hay {n} espacios de trabajo que se llaman «{nombre}»: cambia el nombre de \
                 alguno en «Gestionar los espacios de trabajo»",
                n = several.len(),
                nombre = crate::launch::shown(query)
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tmux::Mode;

    fn tab(session: Option<Uuid>, kind: &str, label: &str) -> WorkspaceTab {
        WorkspaceTab {
            tab: SavedTab {
                session,
                kind: kind.into(),
                path: None,
                local_path: None,
                title: None,
                tmux: None,
                left: None,
                left_path: None,
                detached: false,
                as_root: false,
            },
            label: label.into(),
        }
    }

    fn guardia() -> Workspace {
        let mut workspace = Workspace::new("Guardia");
        let web = Uuid::new_v4();
        workspace.tabs = vec![
            tab(Some(web), "terminal", "web-01"),
            tab(Some(Uuid::new_v4()), "terminal", "db-01"),
            tab(None, "terminal", "Terminal local"),
            tab(Some(web), "sftp", "web-01"),
        ];
        workspace.tabs[1].tab.title = Some("Base de datos".into());
        workspace.tabs[0].tab.tmux = Some(Mode::Always("guardia".into()));
        workspace.active = 1;
        workspace.mosaic = Some(Mosaic {
            all: false,
            tabs: vec![0, 1],
            columns: 2,
        });
        workspace.tunnels = vec![Uuid::new_v4()];
        workspace.panels = vec![Panel {
            folder: Some(Uuid::new_v4()),
            view: None,
        }];
        workspace
    }

    #[test]
    fn folders_are_kept_unless_they_cannot_be_real() {
        let mut workspace = Workspace::new("Guardia");
        workspace.tabs = vec![tab(Some(Uuid::new_v4()), "sftp", "web-01")];
        let saved = &mut workspace.tabs[0].tab;
        saved.path = Some("/srv/datos".into());
        saved.local_path = Some("~/proyecto".into());
        saved.left_path = Some("x".repeat(MAX_PATH + 1));
        workspace.sanitize();
        let saved = &workspace.tabs[0].tab;
        assert_eq!(saved.path.as_deref(), Some("/srv/datos"));
        assert_eq!(saved.local_path.as_deref(), Some("~/proyecto"));
        assert_eq!(saved.left_path, None);
    }

    #[test]
    fn workspaces_are_saved_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = WorkspaceStore::file(dir.path());
        // Sin fichero, no hay espacios (y no es un error).
        assert_eq!(
            WorkspaceStore::load(&path).unwrap(),
            WorkspaceStore::default()
        );
        assert_eq!(WorkspaceStore::load_lenient(&path).unwrap().1, 0);

        let mut store = WorkspaceStore::default();
        assert!(store.upsert(guardia()));
        assert!(store.upsert(Workspace::new("Desarrollo")));
        store.save(&path).unwrap();
        assert_eq!(WorkspaceStore::load(&path).unwrap(), store);
        assert_eq!(
            WorkspaceStore::load_lenient(&path).unwrap(),
            (store.clone(), 0)
        );

        // El fichero va en español, con las pestañas como las de
        // `state.json` (y lo que no hay no se escribe).
        let text = std::fs::read_to_string(&path).unwrap();
        for key in [
            "\"espacios\"",
            "\"nombre\": \"Guardia\"",
            "\"pestanas\"",
            "\"sesion\"",
            "\"tipo\": \"terminal\"",
            "\"titulo\": \"Base de datos\"",
            "\"etiqueta\": \"web-01\"",
            "\"activa\": 1",
            "\"mosaico\"",
            "\"columnas\": 2",
            "\"tuneles\"",
            "\"paneles\"",
            "\"carpeta\"",
        ] {
            assert!(text.contains(key), "falta {key} en {text}");
        }
        let desarrollo = text.split("Desarrollo").nth(1).unwrap();
        assert!(!desarrollo.contains("mosaico") && !desarrollo.contains("tuneles"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        // Una pestaña guardada se lee como las de `state.json`: es el mismo
        // formato.
        let saved: crate::ui::SavedTabs = serde_json::from_str(
            r#"{"pestanas":[{"sesion":null,"tipo":"terminal","etiqueta":"x"}],"activa":0}"#,
        )
        .unwrap();
        assert_eq!(saved.tabs[0].kind, "terminal");
    }

    #[test]
    fn old_and_damaged_files_do_not_break_anything() {
        let dir = tempfile::tempdir().unwrap();
        let path = WorkspaceStore::file(dir.path());
        let write = |text: &str| std::fs::write(&path, text).unwrap();

        // Uno mínimo (sin mosaico, túneles ni paneles) o con campos de una
        // versión más nueva: se lee.
        let id = Uuid::new_v4();
        write(&format!(
            r#"{{"espacios":[{{"id":"{id}","nombre":"Viejo","pestanas":[
                {{"sesion":null,"tipo":"terminal"}},
                {{"sesion":null,"tipo":"pizarra","futuro":true}}],
                "otra_cosa":[1,2,3]}}],"version":7}}"#
        ));
        let store = WorkspaceStore::load(&path).unwrap();
        let old = store.get(id).unwrap();
        assert_eq!(old.name, "Viejo");
        assert_eq!(old.tabs.len(), 2);
        assert_eq!((old.active, old.mosaic.clone()), (0, None));
        // (Un tipo de pestaña desconocido se conserva: al abrir se salta.)
        assert_eq!(old.tabs[1].tab.kind, "pizarra");

        // Un espacio dañado entre otros buenos: la interfaz se queda con los
        // buenos y lo dice; la sincronización no se fía del fichero.
        write(&format!(
            r#"{{"espacios":[{{"id":"{id}","nombre":"Bueno"}},{{"nombre":"sin id"}},
                {{"id":"{}","activa":-3}},42]}}"#,
            Uuid::new_v4()
        ));
        assert!(WorkspaceStore::load(&path).is_err());
        let (store, discarded) = WorkspaceStore::load_lenient(&path).unwrap();
        assert_eq!(discarded, 3);
        assert_eq!(store.workspaces.len(), 1);
        assert_eq!(store.workspaces[0].name, "Bueno");

        // Lo que no es un fichero de espacios es un error (no «no hay
        // ninguno»).
        for bad in [
            "",
            "no es json",
            "[1,2]",
            r#"{"espacios":"x"}"#,
            "{\"espacios\":[",
        ] {
            write(bad);
            assert!(WorkspaceStore::load_lenient(&path).is_err(), "{bad:?}");
            assert!(WorkspaceStore::load(&path).is_err(), "{bad:?}");
        }
        // Un objeto sin la lista: ninguno.
        write("{}");
        assert_eq!(
            WorkspaceStore::load_lenient(&path)
                .unwrap()
                .0
                .workspaces
                .len(),
            0
        );
    }

    #[test]
    fn hostile_contents_are_bounded() {
        let mut workspace = guardia();
        workspace.name = format!("Guar\ndia\u{7}{}", "x".repeat(500));
        workspace.tabs[0].label = "a\u{1b}[31mb".into();
        workspace.tabs[1].tab.title = Some("  \n ".into());
        workspace.tabs[0].tab.tmux = Some(Mode::Always("$(reboot)".into()));
        workspace.tabs.push(tab(None, &"t".repeat(100), "raro"));
        workspace.tabs.push(tab(None, " ", "vacío"));
        for _ in 0..100 {
            workspace.tabs.push(tab(None, "terminal", "otra"));
        }
        workspace.active = 9999;
        workspace.mosaic = Some(Mosaic {
            all: false,
            tabs: vec![1, 1, 0, 5000],
            columns: 1000,
        });
        workspace.tunnels = vec![workspace.tunnels[0]; 3];
        workspace.panels = vec![Panel::default(); 50];
        workspace.sanitize();
        assert_eq!(workspace.name.chars().count(), MAX_NAME);
        assert!(workspace.name.starts_with("Guar dia"));
        assert!(workspace.name.chars().all(|c| !c.is_control()));
        assert_eq!(workspace.tabs[0].label, "a[31mb");
        assert_eq!(workspace.tabs[1].tab.title, None);
        assert_eq!(workspace.tabs[0].tab.tmux, None);
        assert_eq!(workspace.tabs.len(), MAX_TABS);
        assert!(
            workspace
                .tabs
                .iter()
                .all(|t| t.tab.kind != " " && t.tab.kind.len() < 50)
        );
        assert_eq!(workspace.active, MAX_TABS - 1);
        let mosaic = workspace.mosaic.unwrap();
        assert_eq!((mosaic.tabs, mosaic.columns), (vec![1, 0], MAX_COLUMNS));
        assert_eq!(workspace.tunnels.len(), 1);
        assert_eq!(workspace.panels.len(), MAX_PANELS);

        // Ni repetidos ni más de la cuenta.
        let mut store = WorkspaceStore::default();
        let one = Workspace::new("Uno");
        store.workspaces = vec![one.clone(), one.clone()];
        for n in 0..MAX_WORKSPACES + 10 {
            store.workspaces.push(Workspace::new(&format!("e{n}")));
        }
        store.sanitize();
        assert_eq!(store.workspaces.len(), MAX_WORKSPACES);
        assert_eq!(
            store.workspaces.iter().filter(|w| w.id == one.id).count(),
            1
        );
        assert!(!store.upsert(Workspace::new("No cabe")));
        // Sustituir uno que ya está sí se puede.
        assert!(store.upsert(Workspace {
            name: "Uno bis".into(),
            ..one.clone()
        }));
        assert_eq!(store.get(one.id).unwrap().name, "Uno bis");
    }

    #[test]
    fn the_split_layout_goes_and_comes_back() {
        // Pestañas abiertas 10, 11, 12 y 13 (la 12 no se guarda: es un
        // contenedor, por ejemplo). Mosaico de la 11 y la 13, en 2 columnas.
        let saved = [10, 11, 13];
        let chosen = BTreeSet::from([11, 12, 13]);
        let mosaic = Mosaic::capture(true, false, &chosen, 2, &saved).unwrap();
        assert_eq!(
            mosaic,
            Mosaic {
                all: false,
                tabs: vec![1, 2],
                columns: 2
            }
        );
        // De ida y vuelta por el fichero.
        let text = serde_json::to_string(&mosaic).unwrap();
        assert_eq!(serde_json::from_str::<Mosaic>(&text).unwrap(), mosaic);
        // Al reabrir, las pestañas nuevas son otras: 20, 21 y 22.
        assert_eq!(
            mosaic.tiles(&[Some(20), Some(21), Some(22)]),
            BTreeSet::from([21, 22])
        );
        // Si una no se pudo abrir (su equipo ya no existe), el resto sigue.
        assert_eq!(
            mosaic.tiles(&[Some(20), None, Some(22)]),
            BTreeSet::from([22])
        );
        assert_eq!(mosaic.tiles(&[]), BTreeSet::new());

        // «Todos los terminales»: son todos los del espacio.
        let all = Mosaic::capture(true, true, &BTreeSet::new(), 0, &saved).unwrap();
        assert!(all.all && all.tabs.is_empty());
        assert_eq!(all.tiles(&[Some(5), None, Some(7)]), BTreeSet::from([5, 7]));
        // Sin vista dividida, no hay mosaico.
        assert_eq!(Mosaic::capture(false, false, &chosen, 2, &saved), None);

        // Dentro de un espacio, las posiciones siguen a sus pestañas.
        let mut workspace = guardia();
        workspace.mosaic = Some(mosaic.clone());
        let text = serde_json::to_string(&workspace).unwrap();
        let back: Workspace = serde_json::from_str(&text).unwrap();
        assert_eq!(back.mosaic, Some(mosaic));
    }

    #[test]
    fn workspaces_are_found_by_name_and_reordered() {
        let mut store = WorkspaceStore::default();
        let guardia = Workspace::new("Guardia");
        let otra = Workspace::new("guardia nocturna");
        let tercera = Workspace::new("Despliegue");
        for w in [&guardia, &otra, &tercera] {
            store.upsert(w.clone());
        }
        assert_eq!(store.find("Guardia"), Ok(guardia.id));
        assert_eq!(store.find("  GUARDIA "), Ok(guardia.id));
        assert_eq!(store.find(&otra.id.to_string()), Ok(otra.id));
        assert!(store.find("Nada").unwrap_err().contains("«Nada»"));
        // Los nombres no se repiten (sin distinguir mayúsculas ni acentos).
        assert!(store.name_taken("guárdia", None));
        assert!(!store.name_taken("Guardia", Some(guardia.id)));
        // Si aun así hay dos (vienen de dos equipos), no se elige a ciegas.
        store.upsert(Workspace::new("Despliegue"));
        assert!(store.find("despliegue").unwrap_err().contains("Hay 2"));

        // Reordenar.
        assert!(store.move_by(tercera.id, -1));
        let names: Vec<&str> = store.workspaces.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(
            names,
            ["Guardia", "Despliegue", "guardia nocturna", "Despliegue"]
        );
        assert!(!store.move_by(guardia.id, -1));
        assert!(store.move_by(guardia.id, 3));
        assert_eq!(store.workspaces.last().unwrap().id, guardia.id);
        assert!(!store.move_by(guardia.id, 1));
        assert!(store.rename(otra.id, "Noche\n"));
        assert_eq!(store.get(otra.id).unwrap().name, "Noche");
        assert!(store.remove(otra.id).is_some() && store.get(otra.id).is_none());
    }
}
