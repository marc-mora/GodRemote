//! El modo presentación en la aplicación entera, sin ventana: con todos los
//! datos llenos de nombres imposibles de confundir («zzSECRETO…»), se abre cada
//! ventana, se pasa el ratón por encima de todo y ninguno puede salir pintado,
//! ni en español ni en inglés.
//!
//! El terminal es contenido y no se tapa: las pruebas que abren uno no escriben
//! en él ningún nombre.
#![cfg(unix)]

#[path = "common/app.rs"]
mod app;
mod common;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Mutex, MutexGuard};

use app::{Screen, fill_profile, save_tabs};
use godremote::checks::Check;
use godremote::cmd_history::HistoryStore;
use godremote::credentials;
use godremote::highlight::Rule;
use godremote::i18n::{Lang, tr};
use godremote::inventory::Inventory;
use godremote::macros::MacroStore;
use godremote::model::{AuthMethod, Folder, Node, Protocol, Session, Tree, Tunnel, TunnelKind};
use godremote::net_profile::NetProfile;
use godremote::proxy::{ProxyKind, ProxySettings};
use godremote::recents::{QuickHost, Recent, Recents};
use godremote::sftp::bookmarks::Bookmark;
use godremote::sftp::schedule::{CopyTask, Outcome};
use godremote::sftp::watch::{Watched, Watchlist};
use godremote::share::{Publication, ShareStore, Subscription};
use godremote::theme::Settings;
use godremote::triggers::{Scope, Trigger};
use godremote::tunnel_manager::{SavedTunnel, TunnelStore};
use godremote::vault::Vault;
use godremote::views::{View, ViewStore};
use godremote::workspaces::{Workspace, WorkspaceStore};
use uuid::Uuid;

/// Cada prueba fija variables de entorno: van de una en una.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const MASTER: &str = "maestra";
/// La carpeta personal, que lleva el nombre del usuario de este equipo.
const PERSON: &str = "zzsecretolocal";

/// Lo que no puede salir en ninguna parte.
fn is_secret(text: &str) -> bool {
    let text = text.to_lowercase();
    text.contains("zzsecreto") || text.contains("10.77.66.55")
}

struct Profile {
    dir: tempfile::TempDir,
    lang: Lang,
    _serial: MutexGuard<'static, ()>,
}

fn host(name: &str, address: &str) -> Session {
    Session {
        name: name.into(),
        host: address.into(),
        username: "zzsecretouser".into(),
        ..Default::default()
    }
}

fn folder(name: &str) -> Folder {
    Folder {
        id: Uuid::new_v4(),
        name: name.into(),
        defaults: Default::default(),
        inventory: None,
        children: vec![],
    }
}

fn tunnel(target: &str) -> Tunnel {
    Tunnel {
        kind: TunnelKind::Local,
        listen_host: "zzsecretoescucha.example.net".into(),
        listen_port: 8443,
        target_host: target.into(),
        target_port: 443,
    }
}

impl Profile {
    fn new(lang: Lang) -> Self {
        let serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let profile = Self {
            dir,
            lang,
            _serial: serial,
        };
        profile.fill();
        profile
    }

    fn file(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join("perfil").join(name)
    }

    fn fill(&self) {
        let home = format!("/home/{PERSON}");
        let mut web = host("zzSECRETOweb", "zzsecretoweb.example.net");
        web.auth = AuthMethod::Key;
        web.key_path = format!("{home}/.ssh/id_ed25519");
        web.cert_path = format!("{home}/.ssh/id_ed25519-cert.pub");
        web.notes = "nota de zzSECRETOweb\nllamar a zzSECRETO Cliente".into();
        web.tags = vec!["zzsecretoetiqueta".into()];
        web.favorite = true;
        web.tunnels = vec![tunnel("zzsecretodb.example.net")];
        web.bookmarks = vec![Bookmark {
            path: "/srv/zzSECRETOweb".into(),
            name: "Carpeta de zzSECRETOweb".into(),
        }];
        web.browser_url = "https://zzsecretopanel.example.net:8006/x".into();
        web.on_connect = "ssh zzsecretouser@zzsecretodb.example.net".into();
        web.wol = serde_json::from_value(serde_json::json!({ "mac": "02:00:00:aa:bb:cc" })).ok();
        web.backdrop = serde_json::from_value(serde_json::json!({
            "tipo": "texto", "texto": "zzSECRETOweb"
        }))
        .ok();
        let unnamed = host("", "10.77.66.55");
        let mut rdp = host("zzSECRETOrdp", "zzsecretordp.example.net");
        rdp.protocol = Protocol::Rdp;
        rdp.port = 3389;
        rdp.rdp.domain = "zzSECRETODOMINIO".into();
        let mut ftp = host("zzSECRETOftp", "zzsecretoftp.example.net");
        ftp.protocol = Protocol::Ftp;
        ftp.port = 21;
        let mut behind = host("zzSECRETOdetras", "zzsecretodetras.example.net");
        behind.jumps = vec![web.id];
        let mut vnc = host("zzSECRETOvnc", "zzsecretovnc.example.net");
        vnc.protocol = Protocol::Vnc;
        vnc.port = 5900;

        // El baúl, con una credencial y la contraseña de un equipo.
        let mut vault = Vault::create(&self.file("vault.json"), MASTER).unwrap();
        let credential = credentials::create(
            &mut vault,
            "zzSECRETOcredencial",
            "zzsecretocreduser",
            "da igual",
        )
        .unwrap();
        vnc.credential = Some(credential);

        let web_id = web.id;
        let mut inner = folder("zzSECRETO Interno");
        inner.children = vec![Node::Session(behind), Node::Session(vnc)];
        let mut client = folder("zzSECRETO Cliente");
        client.defaults.username = "zzsecretoheredado".into();
        client.defaults.auth = Some(AuthMethod::Key);
        client.defaults.key_path = format!("{home}/.ssh/id_rsa");
        client.defaults.tags = vec!["zzsecretodecarpeta".into()];
        client.children = vec![
            Node::Session(web),
            Node::Session(unnamed),
            Node::Session(rdp),
            Node::Session(ftp),
            Node::Folder(inner),
        ];
        let client_id = client.id;
        let mut inventory = folder("zzSECRETO Inventario");
        inventory.inventory = Some(Box::new(Inventory {
            path: format!("{home}/inventario/hosts"),
            ..Default::default()
        }));
        let tree = Tree {
            nodes: vec![Node::Folder(client), Node::Folder(inventory)],
        };
        fill_profile(self.dir.path(), &tree);
        std::fs::create_dir_all(self.file(PERSON)).unwrap();

        self.fill_settings(web_id, client_id, &home);
        self.fill_stores(web_id, client_id, &home);
    }

    fn fill_settings(&self, web: Uuid, client: Uuid, home: &str) {
        let path = self.file("settings.json");
        let mut settings = Settings::load(&path);
        settings.language = match self.lang {
            Lang::Es => godremote::i18n::Language::Spanish,
            Lang::En => godremote::i18n::Language::English,
        };
        settings.presentation = true;
        settings.log.folder = format!("{home}/registros");
        settings.ssh_agent_path = format!("/run/user/{PERSON}/agent.sock");
        settings.proxy = ProxySettings {
            kind: ProxyKind::Http,
            host: "zzsecretoproxy.example.net".into(),
            port: 3128,
            username: "zzsecretoproxyuser".into(),
            exceptions: "zzsecretoexcepcion.example.net, 10.77.66.55".into(),
        };
        let mut network = NetProfile {
            name: "Oficina de zzSECRETOweb".into(),
            proxy: ProxySettings {
                host: "zzsecretoproxy2.example.net".into(),
                ..settings.proxy.clone()
            },
            jumps: vec![web],
            ..Default::default()
        };
        network.detect.domains = "zzsecretodominio.example".into();
        network.detect.wifi = "zzSECRETOwifi".into();
        network.detect.resolves = "zzsecretoresuelve.example".into();
        settings.net_profiles = vec![network];
        settings.copy_tasks = vec![CopyTask {
            name: "Copia de zzSECRETOweb".into(),
            host: Some(web),
            remote: "/srv/zzSECRETOweb".into(),
            local: format!("{home}/copias"),
            last: Some(1),
            last_result: Some(Outcome {
                ok: false,
                detail: "no se pudo conectar con zzsecretoweb.example.net".into(),
            }),
            enabled: false,
            ..Default::default()
        }];
        settings.local_bookmarks = vec![Bookmark {
            path: format!("{home}/documentos"),
            name: "Documentos de zzSECRETOweb".into(),
        }];
        settings.highlight.rules.push(Rule {
            words: "zzSECRETOweb".into(),
            ..settings.highlight.rules[0].clone()
        });
        settings.triggers.rules = vec![Trigger {
            name: "zzSECRETOweb caído".into(),
            pattern: "zzSECRETOweb".into(),
            scope: Scope::Session(web),
            send: Some("ssh zzsecretouser@zzsecretodb.example.net".into()),
            ..Default::default()
        }];
        settings.dashboard.checks = vec![Check {
            name: "web de zzSECRETOweb".into(),
            command: "curl https://zzsecretoweb.example.net".into(),
            folder: Some(client),
            ..Default::default()
        }];
        settings.save(&path).unwrap();
    }

    fn fill_stores(&self, web: Uuid, client: Uuid, home: &str) {
        ViewStore {
            views: vec![View::new("zzSECRETO vista", "zzsecretoweb")],
        }
        .save(&self.file("vistas.json"))
        .unwrap();
        Recents {
            entries: vec![
                Recent::Host(web),
                Recent::Quick(QuickHost {
                    protocol: Protocol::Ssh,
                    host: "zzsecretorapida.example.net".into(),
                    port: 22,
                    username: "zzsecretorapido".into(),
                }),
            ],
            ..Default::default()
        }
        .save(&self.file("recientes.json"))
        .unwrap();
        TunnelStore {
            tunnels: vec![SavedTunnel {
                id: Uuid::new_v4(),
                name: "base de datos de zzSECRETOweb".into(),
                session: Some(web),
                tunnel: tunnel("zzsecretodb2.example.net"),
                autostart: false,
                favorite: true,
            }],
        }
        .save(&self.file("tunnels.json"))
        .unwrap();
        let tab = serde_json::json!({
            "sesion": web, "tipo": "terminal", "titulo": "pestaña de zzSECRETOweb",
        });
        let workspace = Workspace {
            id: Uuid::new_v4(),
            name: "zzSECRETO espacio".into(),
            tabs: vec![serde_json::from_value(tab).unwrap()],
            active: 0,
            mosaic: None,
            tunnels: vec![],
            panels: vec![],
        };
        WorkspaceStore {
            workspaces: vec![workspace],
        }
        .save(&self.file("espacios.json"))
        .unwrap();
        let mut macros = MacroStore::default();
        macros.add(
            "Entrar en zzSECRETOweb",
            "ssh zzsecretouser@zzsecretoweb.example.net\n".into(),
        );
        macros.save(&self.file("macros.json")).unwrap();
        let mut history = HistoryStore::default();
        for (key, name) in [(web, "zzSECRETOweb"), (Uuid::new_v4(), "zzSECRETOborrado")] {
            history.record(
                &key.to_string(),
                name,
                "ssh zzsecretouser@zzsecretodb.example.net",
                1,
                100,
            );
        }
        history.save(&self.file("command_history.json")).unwrap();
        Watchlist {
            files: vec![Watched {
                host: Some(web),
                path: "/etc/zzSECRETOweb.conf".into(),
                enabled: false,
                trouble: Some("zzsecretoweb.example.net no contesta".into()),
                ..Default::default()
            }],
        }
        .save(&self.file("vigilados.json"))
        .unwrap();
        ShareStore {
            publications: vec![Publication {
                folder: client,
                path: format!("{home}/nube/zzSECRETO Cliente.godremote-carpeta.json"),
                auto: false,
                ..Default::default()
            }],
            subscriptions: vec![Subscription {
                path: format!("{home}/nube/zzSECRETO Interno.godremote-carpeta.json"),
                publisher: "zzSECRETOcolega".into(),
                my_username: "zzsecretomio".into(),
                ..Default::default()
            }],
        }
        .save(&self.file(""))
        .unwrap();
        let config = godremote::sync::SyncConfig {
            enabled: false,
            folder: format!("{home}/nube"),
            name: "zzSECRETOportatil".into(),
            ..Default::default()
        };
        config.save(&self.file("")).unwrap();
    }

    /// Abierta y con el baúl abierto (o sin abrirlo).
    fn open(&self, unlock: bool) -> Screen {
        let mut screen = Screen::start_as(self.dir.path(), PERSON, self.lang);
        // (Muy alta, para que quepa entera la ventana más larga.)
        screen.size.y = 3000.0;
        let later = self.say("Continuar sin baúl", "Continue without the vault");
        screen.wait("el diálogo del baúl", |s| s.sees(later));
        if unlock {
            screen.write(MASTER);
            screen.key(egui::Key::Enter, egui::Modifiers::NONE);
            screen.wait("el baúl abierto", |s| !s.sees(later));
        } else {
            screen.click(later);
        }
        screen
    }

    fn say(&self, es: &'static str, en: &'static str) -> &'static str {
        match self.lang {
            Lang::Es => es,
            Lang::En => en,
        }
    }
}

/// Lo que se ha visto y no debía, y dónde.
#[derive(Default)]
struct Leaks {
    found: BTreeMap<String, BTreeSet<String>>,
    /// Lo que ya se ha mirado con el ratón, para no repetirlo en cada ventana.
    swept: HashSet<(String, [i32; 2])>,
}

impl Leaks {
    fn look(&mut self, place: &str, s: &mut Screen) {
        for text in s.sweep(&mut self.swept) {
            if is_secret(&text) {
                self.found
                    .entry(place.to_string())
                    .or_default()
                    .insert(text);
            }
        }
    }

    fn check(self) {
        assert!(self.found.is_empty(), "se han visto: {:#?}", self.found);
    }
}

const CONTROL: egui::Modifiers = egui::Modifiers {
    ctrl: true,
    command: true,
    ..egui::Modifiers::NONE
};

/// Busca una orden en la paleta por su nombre y la elige.
fn palette(s: &mut Screen, command: &str) {
    s.key(egui::Key::P, CONTROL | egui::Modifiers::SHIFT);
    s.write(command);
    s.key(egui::Key::Enter, egui::Modifiers::NONE);
}

/// Las ventanas que se abren desde la paleta, y algo que solo sale en cada una.
const WINDOWS: [(&str, &str); 23] = [
    ("Nuevo equipo…", "Guardar y conectar"),
    ("Conexión temporal (no se guarda)…", "⏳ No se guarda"),
    ("Nueva carpeta…", "Valores para los equipos de esta carpeta"),
    (
        "Ejecutar una orden en los equipos de una carpeta…",
        "Aquí aparecerá lo que conteste cada equipo.",
    ),
    (
        "Panel de estado de los equipos de una carpeta",
        "Solo con problemas",
    ),
    ("Túneles", "➕ Nuevo túnel"),
    ("Snippets y atajos", "➕ Nuevo snippet"),
    ("Disparadores", "➕ Nueva regla"),
    ("Historial de órdenes", "Borrar todo…"),
    ("Claves SSH", "Generar un par de claves nuevo"),
    ("Temas", "Temas disponibles"),
    ("Ajustes", "Protecciones"),
    (
        "Importar equipos o hacer una copia de seguridad",
        "⬇ Guardar copia…",
    ),
    ("Sincronización entre mis equipos", "🔄 Sincronizar ahora"),
    (
        "Carpetas compartidas con compañeros",
        "Carpetas mías que publico",
    ),
    (
        "Copias programadas de carpetas",
        "➕ Nueva copia programada…",
    ),
    ("Ficheros vigilados", "➕ Vigilar otro fichero…"),
    ("Panel de actividad", "🗑 Limpiar lo terminado"),
    ("Nueva carpeta de inventario", "Inventario de Ansible"),
    ("Ver lo guardado en el baúl", "➕ Nueva credencial…"),
    ("Espacios de trabajo", "Abrir este espacio al arrancar"),
    (
        "Guardar lo abierto como espacio de trabajo…",
        "Como espacio nuevo:",
    ),
    ("Contenedores de este equipo…", "Ver también los parados"),
];

const SETTINGS: [&str; 12] = [
    "General",
    "Apariencia",
    "Terminal",
    "Resaltado y enlaces",
    "Teclado y ratón",
    "Conexiones",
    "Escritorio remoto y X11",
    "Ficheros y registros",
    "Baúl y seguridad",
    "Barra del servidor",
    "Menú",
    "Sincronización y copias",
];

/// La ventana principal, la paleta, y cada ventana recién abierta.
fn look_at_every_window(lang: Lang) {
    let profile = Profile::new(lang);
    let mut leaks = Leaks::default();
    for (command, mark) in WINDOWS {
        let mut s = profile.open(true);
        leaks.look("la ventana principal", &mut s);
        palette(&mut s, tr(command));
        s.wait(command, |s| s.sees(tr(mark)));
        leaks.look(command, &mut s);
        // (Lo que llega después de abrirla: comprobaciones, errores…)
        s.settle();
        leaks.look(command, &mut s);
    }
    let mut s = profile.open(true);
    s.key(egui::Key::P, CONTROL | egui::Modifiers::SHIFT);
    leaks.look("la paleta", &mut s);
    s.write("zzsecreto");
    // (Lo que se teclea se ve: es quien mira la pantalla quien lo escribe.)
    let typed = |text: &String| text != "zzsecreto";
    let found: BTreeSet<String> = s.sweep(&mut HashSet::new()).into_iter().collect();
    let found: Vec<_> = found.iter().filter(|t| is_secret(t) && typed(t)).collect();
    assert!(found.is_empty(), "al buscar en la paleta: {found:?}");
    s.key(egui::Key::Escape, egui::Modifiers::NONE);
    palette(&mut s, tr("Ajustes"));
    for category in SETTINGS {
        s.click(tr(category));
        leaks.look(category, &mut s);
    }
    look_at_the_tree(&profile, &mut leaks);
    leaks.check();
}

/// Los menús del árbol y lo que se abre desde ellos.
fn look_at_the_tree(profile: &Profile, leaks: &mut Leaks) {
    let host = profile.say("equipo-1 ⭐", "host-1 ⭐");
    let folder = profile.say("📁 carpeta-1", "📁 folder-1");
    let view = profile.say("🔎 vista-1", "🔎 view-1");
    let quick = profile.say("usuario-6@", "user-6@");
    let connect_all = profile.say("🔌 Conectar con todos", "🔌 Connect to all");
    for (row, entry, mark) in [
        (host, "✏ Editar…", "Guardar y conectar"),
        (host, "📃 Ver notas", "Notas"),
        (host, "🗑 Eliminar…", "Esta acción no se puede deshacer."),
        (folder, "✏ Editar carpeta…", "Guardar"),
        (folder, "➕ Crear varios de una lista…", "Cancelar"),
        (folder, "🗑 Eliminar…", "Esta acción no se puede deshacer."),
        (folder, connect_all, "Cancelar"),
        (view, "✏ Editar vista…", "Cancelar"),
        (view, "🗑 Eliminar vista…", "Cancelar"),
        (quick, "➕ Guardar como equipo…", "Guardar y conectar"),
    ] {
        let mut s = profile.open(true);
        s.right_click(row);
        leaks.look(&format!("el menú de {row}"), &mut s);
        s.click(tr(entry));
        let place = format!("«{entry}» de {row}");
        s.wait(&place, |s| s.sees(tr(mark)));
        leaks.look(&place, &mut s);
    }
}

#[test]
fn no_name_is_seen_in_spanish() {
    look_at_every_window(Lang::Es);
}

#[test]
fn no_name_is_seen_in_english() {
    look_at_every_window(Lang::En);
}

/// Las fichas enseñan cada campo tapado hasta que se pulsa, y guardarlas no
/// cambia nada: lo tapado no llega nunca a los datos.
#[test]
fn saving_a_form_keeps_the_real_names() {
    let profile = Profile::new(Lang::Es);
    let saved = |name: &str| std::fs::read_to_string(profile.file(name)).unwrap_or_default();
    let before = Tree::load(&profile.file("sessions.json")).unwrap();
    let mut s = profile.open(true);
    s.right_click("equipo-1 ⭐");
    s.click("✏ Editar…");
    s.wait("la ficha", |s| s.sees("Guardar y conectar"));
    assert!(!s.all_texts().iter().any(|t| is_secret(t)));
    s.click("Guardar");
    s.wait("cerrada", |s| !s.sees("Guardar y conectar"));
    s.right_click("📁 carpeta-1");
    s.click("✏ Editar carpeta…");
    s.wait("la ficha de la carpeta", |s| s.sees("Cancelar"));
    s.click("Guardar");
    s.wait("cerrada", |s| !s.sees("Cancelar"));
    let after = Tree::load(&profile.file("sessions.json")).unwrap();
    assert_eq!(before, after);
    for name in [
        "tunnels.json",
        "macros.json",
        "vistas.json",
        "settings.json",
    ] {
        assert!(
            !saved(name).contains("equipo-1") && saved(name).contains("zzSECRETO"),
            "{name}: {}",
            saved(name)
        );
    }
}

/// Las pestañas: su título, lo que cuentan al pasar el ratón, su menú, la
/// paleta con cada una delante y los errores de una conexión que falla, también
/// los que GodRemote escribe dentro del terminal.
#[test]
fn no_name_is_seen_in_the_tabs() {
    let profile = Profile::new(Lang::Es);
    let tree = Tree::load(&profile.file("sessions.json")).unwrap();
    let Node::Folder(client) = &tree.nodes[0] else {
        panic!("la primera es la carpeta del cliente");
    };
    let id = |name: &str| {
        let named = |node: &Node| match node {
            Node::Session(session) if session.name == name => Some(session.id),
            _ => None,
        };
        client.children.iter().find_map(named).unwrap()
    };
    save_tabs(
        profile.dir.path(),
        serde_json::json!([
            { "sesion": id("zzSECRETOweb"), "tipo": "terminal", "titulo": "zzSECRETO pestaña" },
            { "sesion": id("zzSECRETOweb"), "tipo": "sftp", "ruta": "/srv/zzSECRETOweb" },
            { "sesion": id("zzSECRETOftp"), "tipo": "ftp", "ruta": "/" },
            { "sesion": id("zzSECRETOweb"), "tipo": "seguir", "ruta": "/var/log/zzSECRETOweb.log" },
        ]),
    );
    let mut leaks = Leaks::default();
    let mut s = profile.open(true);
    let mut titles = vec!["💻 pestaña-", "📂 equipo-1", "📜 equipo-1.log"];
    // (La edición reforzada no tiene FTP, y no la reabre.)
    if cfg!(feature = "ftp") {
        titles.push("🗄 equipo-3");
    }
    s.wait("las pestañas", |s| titles.iter().all(|t| s.sees(t)));
    for title in &titles {
        s.click(title);
        // (Conectar falla: no existe ni el proxy.)
        s.wait("el error", |s| s.sees("No se pudo conectar"));
        leaks.look(title, &mut s);
        s.right_click(title);
        leaks.look(&format!("el menú de {title}"), &mut s);
        s.key(egui::Key::Escape, egui::Modifiers::NONE);
        s.key(egui::Key::P, CONTROL | egui::Modifiers::SHIFT);
        leaks.look(&format!("la paleta en {title}"), &mut s);
        s.key(egui::Key::Escape, egui::Modifiers::NONE);
    }
    // Renombrarla empieza con el campo vacío, y dejarlo así no la cambia.
    s.right_click(titles[0]);
    s.click("Renombrar");
    leaks.look("renombrar una pestaña", &mut s);
    leaks.check();
}
