//! Etiquetas, favoritos y vistas guardadas entre dos «equipos» del mismo
//! usuario: dos carpetas de configuración y una carpeta de sincronización
//! temporal. También lo que NO viaja (los recientes) y la copia de
//! seguridad.

use std::path::{Path, PathBuf};

use godremote::backup::Backup;
use godremote::model::{Node, Session, Tree};
use godremote::recents::{Recent, Recents};
use godremote::sync::{self, Keyring, Outcome, Side, SyncConfig, SyncError, SyncState};
use godremote::views::{View, ViewStore};
use uuid::Uuid;

const PASSWORD: &str = "contraseña de sincronización";

struct Device {
    home: tempfile::TempDir,
    config: SyncConfig,
    keys: Keyring,
}

impl Device {
    fn new(name: &str, folder: &Path) -> Self {
        Self {
            home: tempfile::tempdir().unwrap(),
            config: SyncConfig {
                enabled: true,
                folder: folder.display().to_string(),
                name: name.to_string(),
                ..Default::default()
            },
            keys: Keyring::new(PASSWORD),
        }
    }

    fn dir(&self) -> &Path {
        self.home.path()
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir().join(name)
    }

    /// Una sincronización completa, con el estado leído del disco como al
    /// arrancar la aplicación.
    fn sync(&mut self) -> Result<Outcome, SyncError> {
        let mut state = SyncState::load(self.dir());
        sync::sync_once(self.home.path(), &self.config, &mut state, &mut self.keys)
    }

    fn tree(&self) -> Tree {
        Tree::load(&self.file("sessions.json")).unwrap()
    }

    fn edit(&self, change: impl FnOnce(&mut Tree)) {
        let mut tree = self.tree();
        change(&mut tree);
        tree.save(&self.file("sessions.json")).unwrap();
    }

    fn views(&self) -> ViewStore {
        ViewStore::load(&ViewStore::file(self.dir())).unwrap()
    }

    fn edit_views(&self, change: impl FnOnce(&mut ViewStore)) {
        let mut views = self.views();
        change(&mut views);
        views.save(&ViewStore::file(self.dir())).unwrap();
    }

    /// Nombres de los equipos que enseña ahora una vista.
    fn shown(&self, view: Uuid) -> Vec<String> {
        let tree = self.tree();
        let ids = self.views().get(view).expect("la vista").host_ids(&tree);
        tree.session_paths()
            .into_iter()
            .filter(|(id, _)| ids.contains(id))
            .map(|(_, path)| path)
            .collect()
    }
}

fn host(name: &str) -> Session {
    Session {
        name: name.into(),
        host: format!("{name}.interno.example"),
        username: "administrador".into(),
        ..Default::default()
    }
}

fn session_mut(tree: &mut Tree, id: Uuid) -> &mut Session {
    match tree.find_mut(id) {
        Some(Node::Session(s)) => s,
        _ => panic!("no está el equipo"),
    }
}

fn tags(tree: &Tree, id: Uuid) -> Vec<String> {
    tree.session(id).expect("el equipo").tags.clone()
}

#[test]
fn tags_favorites_and_views_travel_and_recents_stay() {
    let folder = tempfile::tempdir().unwrap();
    let mut a = Device::new("sobremesa", folder.path());
    let mut b = Device::new("portátil", folder.path());

    // El sobremesa: una carpeta que da una etiqueta, equipos con las suyas,
    // un favorito, una vista y sus recientes.
    let (web, db, loose) = (host("web-01"), host("db-01"), host("suelto"));
    let mut tree = Tree::default();
    let prod = tree.add_folder(None, "Producción");
    tree.upsert_session(Some(prod), web.clone());
    tree.upsert_session(Some(prod), db.clone());
    tree.upsert_session(None, loose.clone());
    if let Some(Node::Folder(f)) = tree.find_mut(prod) {
        f.defaults.tags = vec!["producción".into()];
    }
    session_mut(&mut tree, web.id).tags = vec!["web".into()];
    session_mut(&mut tree, web.id).favorite = true;
    tree.save(&a.file("sessions.json")).unwrap();
    let all = View::new("Todo producción", "#producción");
    a.edit_views(|views| assert!(views.upsert(all.clone())));
    let mut recents = Recents::default();
    recents.note(Recent::Host(db.id));
    recents.save(&Recents::file(a.dir())).unwrap();

    a.sync().unwrap();
    let out = b.sync().unwrap();
    assert!(out.applied.tree && out.applied.views, "{:?}", out.applied);
    assert!(out.conflicts.is_empty());

    // Al portátil llega todo lo que es del usuario…
    assert_eq!(b.tree(), a.tree());
    assert_eq!(tags(&b.tree(), web.id), ["web"]);
    assert!(b.tree().session(web.id).unwrap().favorite);
    assert_eq!(
        b.tree().resolved_session(web.id).unwrap().tags,
        ["web", "producción"]
    );
    assert_eq!(b.views(), a.views());
    assert_eq!(
        b.shown(all.id),
        ["Producción / web-01", "Producción / db-01"]
    );
    // …y no lo que es de cada máquina: los recientes.
    assert!(!Recents::file(b.dir()).exists());
    assert_eq!(
        Recents::load(&Recents::file(a.dir())).entries,
        [Recent::Host(db.id)]
    );
    // Sin cambios no se vuelve a escribir nada.
    let idle = b.sync().unwrap();
    assert!(!idle.applied.any() && idle.write.is_none());

    // Cada uno cambia cosas DISTINTAS, a la vez: etiquetas de equipos
    // distintos, el favorito, y de la vista uno el nombre y otro la búsqueda.
    a.edit(|tree| {
        session_mut(tree, db.id).tags = vec!["bbdd".into()];
        session_mut(tree, loose.id).favorite = true;
    });
    a.edit_views(|views| {
        assert!(views.upsert(View {
            query: "#producción #web".into(),
            ..all.clone()
        }));
    });
    let dbs = View::new("Bases de datos", "#bbdd");
    b.edit(|tree| {
        session_mut(tree, web.id).tags.push("nginx".into());
        session_mut(tree, web.id).favorite = false;
    });
    b.edit_views(|views| {
        assert!(views.upsert(View {
            name: "Web de producción".into(),
            ..all.clone()
        }));
        assert!(views.upsert(dbs.clone()));
    });
    a.sync().unwrap();
    let out = b.sync().unwrap();
    assert!(out.conflicts.is_empty(), "{:?}", out.conflicts);
    let out = a.sync().unwrap();
    assert!(out.conflicts.is_empty(), "{:?}", out.conflicts);
    assert!(out.applied.views && out.applied.tree);
    for device in [&a, &b] {
        let tree = device.tree();
        assert_eq!(tags(&tree, web.id), ["web", "nginx"]);
        assert_eq!(tags(&tree, db.id), ["bbdd"]);
        assert!(!tree.session(web.id).unwrap().favorite);
        assert!(tree.session(loose.id).unwrap().favorite);
        let merged = device.views();
        let view = merged.get(all.id).unwrap();
        assert_eq!(
            (view.name.as_str(), view.query.as_str()),
            ("Web de producción", "#producción #web")
        );
        assert_eq!(merged.views.len(), 2);
        // Las vistas se rellenan solas con lo que haya llegado.
        assert_eq!(device.shown(all.id), ["Producción / web-01"]);
        assert_eq!(device.shown(dbs.id), ["Producción / db-01"]);
    }
    assert_eq!(a.tree(), b.tree());
    assert_eq!(a.views(), b.views());

    // Borrar una vista en un equipo la borra en el otro; borrar un equipo
    // lo saca de las vistas y de los favoritos sin dejar nada colgando.
    a.edit_views(|views| {
        views.remove(dbs.id);
    });
    a.edit(|tree| {
        tree.remove(loose.id);
    });
    a.sync().unwrap();
    b.sync().unwrap();
    assert!(b.views().get(dbs.id).is_none());
    assert_eq!(b.views().views.len(), 1);
    assert!(godremote::tags::favorites(&b.tree()).is_empty());
    assert!(
        !std::fs::read_to_string(b.file("sessions.json"))
            .unwrap()
            .contains(&loose.id.to_string())
    );
    // Quitar todas las etiquetas y la última vista también llega.
    b.edit(|tree| session_mut(tree, web.id).tags.clear());
    b.edit_views(|views| {
        views.remove(all.id);
    });
    b.sync().unwrap();
    a.sync().unwrap();
    assert!(tags(&a.tree(), web.id).is_empty());
    assert!(a.views().views.is_empty());
}

#[test]
fn different_tags_for_the_same_host_ask_instead_of_overwriting() {
    let folder = tempfile::tempdir().unwrap();
    let mut a = Device::new("a", folder.path());
    let mut b = Device::new("b", folder.path());
    let web = host("web-01");
    a.edit(|tree| {
        tree.upsert_session(None, web.clone());
        session_mut(tree, web.id).tags = vec!["web".into()];
    });
    a.sync().unwrap();
    b.sync().unwrap();

    // Los dos le añaden una etiqueta distinta al mismo equipo.
    a.edit(|tree| session_mut(tree, web.id).tags.push("nginx".into()));
    b.edit(|tree| session_mut(tree, web.id).tags.push("cliente-acme".into()));
    a.sync().unwrap();
    let out = b.sync().unwrap();
    // Las etiquetas son un solo campo: no se mezclan solas ni gana nadie
    // sin avisar. Es un conflicto, que enseña las dos listas…
    assert_eq!(out.conflicts.len(), 1, "{:?}", out.conflicts);
    assert_eq!(out.conflicts[0].title, "Equipo «web-01»");
    assert_eq!(
        out.conflicts[0].detail,
        "etiquetas: aquí «web, cliente-acme», en la carpeta «web, nginx»"
    );
    assert!(!out.applied.any(), "en conflicto no se toca lo local");
    // …y, mientras no se decida, cada equipo conserva las suyas.
    a.sync().unwrap();
    assert_eq!(tags(&a.tree(), web.id), ["web", "nginx"]);
    assert_eq!(tags(&b.tree(), web.id), ["web", "cliente-acme"]);

    // «Lo de la carpeta»: gana esa lista entera.
    let mut state = SyncState::load(b.dir());
    let pending = state.conflicts.clone();
    assert_eq!(pending.len(), 1);
    state.decide(&pending[0], Side::Theirs);
    state.save(b.dir()).unwrap();
    let out = b.sync().unwrap();
    assert!(out.conflicts.is_empty(), "{:?}", out.conflicts);
    assert!(out.safety_copy.is_some());
    a.sync().unwrap();
    assert_eq!(tags(&b.tree(), web.id), ["web", "nginx"]);
    assert_eq!(a.tree(), b.tree());
}

#[test]
fn old_configurations_sync_and_back_up_as_before() {
    let folder = tempfile::tempdir().unwrap();
    let mut a = Device::new("antiguo", folder.path());
    let mut b = Device::new("nuevo", folder.path());
    // Un sessions.json de antes de las etiquetas, y ningún vistas.json.
    std::fs::write(
        a.file("sessions.json"),
        r#"{"nodes":[
          {"type":"folder","id":"11111111-1111-4111-8111-111111111111","name":"Producción",
           "defaults":{"username":"deploy"},
           "children":[{"type":"session","id":"22222222-2222-4222-8222-222222222222",
             "name":"web-01","protocol":"Ssh","host":"h","port":22,"username":"u",
             "auth":"Agent","key_path":"","notes":""}]}]}"#,
    )
    .unwrap();
    let id = Uuid::parse_str("22222222-2222-4222-8222-222222222222").unwrap();
    let tree = a.tree();
    assert!(tags(&tree, id).is_empty() && !tree.session(id).unwrap().favorite);
    a.sync().unwrap();
    let out = b.sync().unwrap();
    assert!(out.applied.tree && !out.applied.views);
    assert_eq!(b.tree(), tree);
    // Sin vistas no aparece el fichero en ninguno de los dos.
    assert!(!ViewStore::file(a.dir()).exists() && !ViewStore::file(b.dir()).exists());

    // La copia de seguridad lleva las vistas (y no los recientes).
    let view = View::new("Web", "web");
    b.edit_views(|views| assert!(views.upsert(view.clone())));
    b.edit(|tree| session_mut(tree, id).tags = vec!["web".into()]);
    let mut recents = Recents::default();
    recents.note(Recent::Host(id));
    recents.save(&Recents::file(b.dir())).unwrap();
    let backup = Backup::create(b.dir(), false).unwrap();
    let paths: Vec<&str> = backup.files.iter().map(|f| f.path.as_str()).collect();
    assert!(paths.contains(&"vistas.json"), "{paths:?}");
    assert!(!paths.contains(&"recientes.json"), "{paths:?}");
    let file = b.file("copia.json");
    backup.write(&file).unwrap();
    let restored = tempfile::tempdir().unwrap();
    Backup::read(&file)
        .unwrap()
        .restore(restored.path())
        .unwrap();
    let views = ViewStore::load(&ViewStore::file(restored.path())).unwrap();
    assert_eq!(views.views, std::slice::from_ref(&view));
    let tree = Tree::load(&restored.path().join("sessions.json")).unwrap();
    assert_eq!(views.views[0].host_ids(&tree).len(), 1);

    // Un vistas.json dañado no se toma por «las he borrado todas»: no se
    // sincroniza hasta arreglarlo, y la carpeta conserva las vistas.
    b.sync().unwrap();
    a.sync().unwrap();
    assert_eq!(a.views().views, std::slice::from_ref(&view));
    std::fs::write(ViewStore::file(a.dir()), "{ roto").unwrap();
    let error = a.sync().unwrap_err();
    assert!(error.to_string().contains("vistas.json"), "{error}");
    b.sync().unwrap();
    assert_eq!(b.views().views, [view]);
}
