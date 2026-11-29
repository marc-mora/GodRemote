//! Marcadores del explorador SFTP: se guardan con su equipo, se leen de
//! ficheros antiguos que no los tienen y de ficheros ajenos (acotados),
//! viajan con la sincronización (los locales no) y se publican, saneados,
//! en las carpetas compartidas.

use std::path::Path;

use godremote::model::{Node, Session, Tree};
use godremote::sftp::bookmarks::{self, Bookmark, MAX_BOOKMARKS, MAX_NAME_LEN, MAX_PATH_LEN};
use godremote::share::{self, Publication};
use godremote::sync::{self, Keyring, SyncConfig, SyncState};
use godremote::theme::Settings;

const PASSWORD: &str = "contraseña de sincronización";

fn mark(path: &str, name: &str) -> Bookmark {
    Bookmark {
        path: path.into(),
        name: name.into(),
    }
}

fn host(name: &str) -> Session {
    Session {
        name: name.into(),
        host: format!("{name}.interno.example"),
        username: "deploy".into(),
        ..Default::default()
    }
}

fn session_mut(tree: &mut Tree, id: uuid::Uuid) -> &mut Session {
    match tree.find_mut(id) {
        Some(Node::Session(s)) => s,
        _ => panic!("no está el equipo"),
    }
}

/// Marcadores que no deberían llegar tal cual a ningún sitio.
fn hostile() -> Vec<Bookmark> {
    let mut list = vec![
        mark("/var/log\n/etc/shadow", "salto de línea"),
        mark("", "vacío"),
        mark(&format!("/{}", "x".repeat(MAX_PATH_LEN + 10)), "larguísima"),
        mark("/srv/\u{202e}txt.exe", "al revés"),
        mark("/srv/www", &format!("Web\u{7}{}", "n".repeat(500))),
    ];
    list.extend((0..500).map(|i| mark(&format!("/datos/{i}"), "")));
    list
}

fn assert_bounded(list: &[Bookmark]) {
    assert_eq!(list.len(), MAX_BOOKMARKS);
    assert_eq!(list[0].path, "/srv/www");
    assert!(list[0].name.starts_with("Web "), "{:?}", list[0].name);
    for b in list {
        assert!(b.name.chars().count() <= MAX_NAME_LEN);
        assert!(b.path.chars().count() <= MAX_PATH_LEN);
        assert!(!b.path.chars().any(char::is_control) && !b.path.contains('\u{202e}'));
        assert!(!b.name.chars().any(char::is_control));
    }
}

#[test]
fn bookmarks_are_saved_with_their_host_and_bounded_on_load() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sessions.json");
    let web = host("web-01");
    let mut tree = Tree::default();
    tree.upsert_session(None, web.clone());
    let s = session_mut(&mut tree, web.id);
    bookmarks::save(&mut s.bookmarks, "/var/www/html", "Web").unwrap();
    bookmarks::save(&mut s.bookmarks, "/var/log/nginx", "").unwrap();
    tree.save(&file).unwrap();
    let json = std::fs::read_to_string(&file).unwrap();
    assert!(json.contains("\"marcadores\""), "{json}");
    let loaded = Tree::load(&file).unwrap();
    assert_eq!(
        loaded.session(web.id).unwrap().bookmarks,
        [mark("/var/www/html", "Web"), mark("/var/log/nginx", "")]
    );
    // Un equipo sin marcadores no escribe el campo.
    let mut plain = Tree::default();
    plain.upsert_session(None, host("db-01"));
    plain.save(&file).unwrap();
    assert!(
        !std::fs::read_to_string(&file)
            .unwrap()
            .contains("marcadores")
    );

    // Un fichero de antes de los marcadores se lee igual.
    let old = r#"{"nodes":[{"type":"session","id":"6c0f7e2c-3b9a-4a7e-9a52-0d1e4f9c1a11",
        "name":"viejo","host":"viejo.example","port":22,"username":"root","notes":""}]}"#;
    std::fs::write(&file, old).unwrap();
    let tree = Tree::load(&file).unwrap();
    let viejo = tree.session_paths()[0].0;
    assert!(tree.session(viejo).unwrap().bookmarks.is_empty());

    // Y uno editado a mano (o llegado de otro sitio) se acota al leerlo.
    let mut tree = Tree::default();
    let mut odd = host("raro");
    odd.bookmarks = hostile();
    tree.upsert_session(None, odd.clone());
    // (Se escribe tal cual, sin pasar por el saneado.)
    std::fs::write(&file, serde_json::to_vec(&tree).unwrap()).unwrap();
    let loaded = Tree::load(&file).unwrap();
    assert_bounded(&loaded.session(odd.id).unwrap().bookmarks);
}

#[test]
fn local_bookmarks_live_in_this_computers_settings() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    // Sin el campo (unos ajustes de antes): ninguno.
    std::fs::write(&file, r#"{"tema":"Nord"}"#).unwrap();
    assert!(Settings::load(&file).local_bookmarks.is_empty());
    let mut settings = Settings::load(&file);
    bookmarks::save(
        &mut settings.local_bookmarks,
        "/home/ana/proyectos",
        "Proyectos",
    )
    .unwrap();
    settings.save(&file).unwrap();
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("marcadores_locales")
    );
    assert_eq!(
        Settings::load(&file).local_bookmarks,
        [mark("/home/ana/proyectos", "Proyectos")]
    );
    // Editados a mano, se acotan al leerlos.
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    value["marcadores_locales"] = serde_json::to_value(hostile()).unwrap();
    std::fs::write(&file, value.to_string()).unwrap();
    assert_bounded(&Settings::load(&file).local_bookmarks);
}

/// Un «equipo» del usuario con su carpeta de configuración.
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

    fn sync(&mut self) {
        let mut state = SyncState::load(self.dir());
        sync::sync_once(self.home.path(), &self.config, &mut state, &mut self.keys).unwrap();
    }

    fn tree(&self) -> Tree {
        Tree::load(&self.dir().join("sessions.json")).unwrap()
    }

    fn edit(&self, change: impl FnOnce(&mut Tree)) {
        let mut tree = self.tree();
        change(&mut tree);
        tree.save(&self.dir().join("sessions.json")).unwrap();
    }

    fn settings(&self) -> Settings {
        Settings::load(&self.dir().join("settings.json"))
    }
}

#[test]
fn host_bookmarks_travel_with_sync_and_local_ones_stay() {
    let folder = tempfile::tempdir().unwrap();
    let mut desk = Device::new("sobremesa", folder.path());
    let mut laptop = Device::new("portátil", folder.path());
    let web = host("web-01");
    desk.edit(|tree| {
        tree.upsert_session(None, web.clone());
        session_mut(tree, web.id).bookmarks = vec![mark("/var/www", "Web")];
    });
    let mut settings = desk.settings();
    settings.local_bookmarks = vec![mark("/home/ana/descargas", "Descargas")];
    settings.save(&desk.dir().join("settings.json")).unwrap();
    desk.sync();
    laptop.sync();

    // Los del equipo llegan; los de la máquina, no.
    assert_eq!(
        laptop.tree().session(web.id).unwrap().bookmarks,
        [mark("/var/www", "Web")]
    );
    assert!(laptop.settings().local_bookmarks.is_empty());

    // Lo que se cambia en el portátil vuelve al sobremesa, sin tocar sus
    // marcadores locales.
    laptop.edit(|tree| {
        let s = session_mut(tree, web.id);
        bookmarks::save(&mut s.bookmarks, "/var/log", "Registros").unwrap();
        bookmarks::remove(&mut s.bookmarks, "/var/www");
    });
    let mut other = laptop.settings();
    other.local_bookmarks = vec![mark("C:\\Users\\ana", "")];
    other.save(&laptop.dir().join("settings.json")).unwrap();
    laptop.sync();
    desk.sync();
    assert_eq!(
        desk.tree().session(web.id).unwrap().bookmarks,
        [mark("/var/log", "Registros")]
    );
    assert_eq!(
        desk.settings().local_bookmarks,
        [mark("/home/ana/descargas", "Descargas")]
    );
}

#[test]
fn shared_folders_publish_bookmarks_cleaned() {
    let shared = tempfile::tempdir().unwrap();
    let mut tree = Tree::default();
    let team = tree.add_folder(None, "Clientes");
    let mut web = host("web-01");
    web.bookmarks = vec![mark("/srv/app", "Aplicación"), mark("/var/log/app", "")];
    let mut odd = host("raro");
    odd.bookmarks = hostile();
    tree.upsert_session(Some(team), web.clone());
    tree.upsert_session(Some(team), odd.clone());

    // Lo que se publica: los marcadores, acotados.
    let mut publication = Publication {
        folder: team,
        path: shared.path().join("clientes.json").display().to_string(),
        ..Default::default()
    };
    let mut keys = Keyring::new(PASSWORD);
    let export = share::publish(&tree, &mut publication, "Ana", &mut keys).unwrap();
    let published = |folder: &godremote::model::Folder, id| {
        folder
            .children
            .iter()
            .find_map(|node| match node {
                Node::Session(s) if s.id == id => Some(s.bookmarks.clone()),
                _ => None,
            })
            .expect("el equipo")
    };
    assert_eq!(
        published(&export.folder, web.id),
        [mark("/srv/app", "Aplicación"), mark("/var/log/app", "")]
    );
    assert_bounded(&published(&export.folder, odd.id));

    // Lo que se recibe se vuelve a sanear, aunque el fichero lo haya
    // escrito otro programa sin acotar nada.
    let fetched = share::fetch(Path::new(&publication.path), &mut Keyring::new(PASSWORD)).unwrap();
    assert_eq!(
        published(&fetched.published.folder, web.id),
        [mark("/srv/app", "Aplicación"), mark("/var/log/app", "")]
    );
    let mut raw = fetched.published.folder.clone();
    for node in &mut raw.children {
        if let Node::Session(s) = node {
            s.bookmarks = hostile();
        }
    }
    share::clean(&mut raw).unwrap();
    assert_bounded(&published(&raw, web.id));
}
