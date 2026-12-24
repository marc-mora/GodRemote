//! Espacios de trabajo de punta a punta.
//!
//! - Viajan con la sincronización entre dos «equipos» (dos carpetas de
//!   configuración y una carpeta de sincronización temporal) y entran en la
//!   copia de seguridad.
//! - Con la aplicación de verdad, bajo un Xvfb y con el sshd de pruebas: se
//!   abren dos terminales, se ponen en mosaico, se guardan como espacio, se
//!   cierra todo y se abre el espacio desde la línea de órdenes (en la
//!   ventana ya abierta). Vuelven las dos sesiones conectadas y el mosaico.
//!   Esta parte se omite sola si faltan sshd, Xvfb o xdotool, o si no se
//!   ejecuta como root.

mod common;

use std::path::{Path, PathBuf};

use godremote::sync::{self, Keyring, SyncConfig, SyncState};
use godremote::workspaces::{Mosaic, Workspace, WorkspaceStore, WorkspaceTab};
use uuid::Uuid;

// --- Sincronización y copia de seguridad -------------------------------------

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
            keys: Keyring::new("contraseña de sincronización"),
        }
    }

    fn file(&self) -> PathBuf {
        WorkspaceStore::file(self.home.path())
    }

    fn sync(&mut self) {
        let mut state = SyncState::load(self.home.path());
        let outcome = sync::sync_once(self.home.path(), &self.config, &mut state, &mut self.keys)
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(outcome.conflicts.is_empty(), "{:?}", outcome.conflicts);
    }

    fn store(&self) -> WorkspaceStore {
        WorkspaceStore::load(&self.file()).unwrap()
    }

    fn names(&self) -> Vec<String> {
        self.store()
            .workspaces
            .into_iter()
            .map(|w| w.name)
            .collect()
    }
}

fn terminal(session: Uuid, label: &str) -> WorkspaceTab {
    serde_json::from_value(serde_json::json!({
        "sesion": session,
        "tipo": "terminal",
        "etiqueta": label,
    }))
    .unwrap()
}

#[test]
fn workspaces_travel_between_devices_and_into_backups() {
    let folder = tempfile::tempdir().unwrap();
    let mut a = Device::new("portátil", folder.path());
    let mut b = Device::new("sobremesa", folder.path());

    let mut guardia = Workspace::new("Guardia");
    guardia.tabs = vec![
        terminal(Uuid::new_v4(), "web-01"),
        terminal(Uuid::new_v4(), "db-01"),
    ];
    guardia.active = 1;
    guardia.mosaic = Some(Mosaic {
        all: false,
        tabs: vec![0, 1],
        columns: 2,
    });
    guardia.tunnels = vec![Uuid::new_v4()];
    let noche = Workspace::new("Noche");
    WorkspaceStore {
        workspaces: vec![guardia.clone(), noche.clone()],
    }
    .save(&a.file())
    .unwrap();
    // Y se abre al arrancar en el portátil: es un ajuste que también viaja.
    let settings = godremote::theme::Settings {
        startup_workspace: Some(guardia.id),
        ..Default::default()
    };
    settings.save(&a.home.path().join("settings.json")).unwrap();

    a.sync();
    b.sync();
    assert_eq!(b.store(), a.store());
    let b_settings = godremote::theme::Settings::load(&b.home.path().join("settings.json"));
    assert_eq!(b_settings.startup_workspace, Some(guardia.id));

    // En el otro equipo se reordenan y se renombra uno; en este se le
    // cambia el mosaico al mismo: se quedan las dos cosas.
    let mut store = b.store();
    assert!(store.move_by(noche.id, -1));
    assert!(store.rename(guardia.id, "Guardia 24 h"));
    store.save(&b.file()).unwrap();
    let mut store = a.store();
    store.workspaces[0].mosaic.as_mut().unwrap().columns = 1;
    store.save(&a.file()).unwrap();
    b.sync();
    a.sync();
    b.sync();
    assert_eq!(a.names(), ["Noche", "Guardia 24 h"]);
    assert_eq!(a.store(), b.store());
    let merged = a.store().get(guardia.id).unwrap().clone();
    assert_eq!(merged.mosaic.unwrap().columns, 1);
    assert_eq!(merged.tabs, guardia.tabs);

    // Borrado en uno, se borra en el otro.
    let mut store = b.store();
    store.remove(noche.id);
    store.save(&b.file()).unwrap();
    b.sync();
    a.sync();
    assert_eq!(a.names(), ["Guardia 24 h"]);

    // La copia de seguridad los lleva y los devuelve.
    let backup = godremote::backup::Backup::create(a.home.path(), false).unwrap();
    assert!(
        backup.files.iter().any(|e| e.path == "espacios.json"),
        "{:?}",
        backup.files.iter().map(|e| &e.path).collect::<Vec<_>>()
    );
    assert!(backup.summary().contains("los espacios de trabajo"));
    let restored = tempfile::tempdir().unwrap();
    backup.restore(restored.path()).unwrap();
    assert_eq!(
        WorkspaceStore::load(&WorkspaceStore::file(restored.path())).unwrap(),
        a.store()
    );
}

// --- Con la aplicación de verdad ---------------------------------------------

#[cfg(target_os = "linux")]
mod window {
    use std::process::{Command, Output, Stdio};
    use std::time::{Duration, Instant};

    use super::*;
    use common::{Killed, find_program, is_root, start_sshd};

    const PASSWORD: &str = "clave-de-prueba";

    fn wait_for(what: &str, within: Duration, mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + within;
        while !ready() {
            assert!(Instant::now() < deadline, "no llegó: {what}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// El ejecutable de la edición que se está probando.
    fn program() -> PathBuf {
        PathBuf::from(
            option_env!("CARGO_BIN_EXE_godremote")
                .or(option_env!("CARGO_BIN_EXE_godremote-reforzado"))
                .expect("ejecutable de GodRemote"),
        )
    }

    struct Fixture {
        display: common::XDisplay,
        /// Copia propia del ejecutable: el de la carpeta de compilación lo
        /// puede sustituir otra compilación a mitad de la prueba.
        program: PathBuf,
        home: tempfile::TempDir,
        known_hosts: PathBuf,
        /// Cada sesión que conecta apunta aquí su nombre (es su orden al
        /// conectar).
        marks: PathBuf,
    }

    impl Fixture {
        fn command(&self, args: &[&str]) -> Command {
            let mut command = Command::new(&self.program);
            command
                .args(args)
                .env("DISPLAY", self.display.name())
                .env("GODREMOTE_HOME", self.home.path())
                .env("GODREMOTE_KNOWN_HOSTS", &self.known_hosts)
                .env("HOME", self.home.path())
                .env_remove("WAYLAND_DISPLAY")
                .env_remove("XDG_RUNTIME_DIR")
                .env_remove("GODREMOTE_CAPTURA")
                .stdin(Stdio::null());
            command
        }

        /// Otra invocación, que debe pasar lo pedido a la ventana abierta y
        /// terminar enseguida.
        fn hand_over(&self, args: &[&str]) {
            let started = Instant::now();
            let output = self.command(args).output().unwrap();
            assert!(
                output.status.success(),
                "{args:?} terminó con {:?}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "{args:?} tardó {:?}: ¿ha abierto otra ventana?",
                started.elapsed()
            );
        }

        fn xdotool(&self, args: &[&str]) -> Output {
            Command::new("xdotool")
                .env("DISPLAY", self.display.name())
                .args(args)
                .output()
                .unwrap()
        }

        fn window(&self) -> Option<String> {
            let output = self.xdotool(&["search", "--class", "godremote"]);
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .map(str::to_string)
        }

        fn keys(&self, keys: &[&str]) {
            let window = self.window().expect("ventana de GodRemote");
            self.xdotool(&["windowfocus", "--sync", &window]);
            for key in keys {
                self.xdotool(&["key", "--delay", "80", key]);
            }
        }

        fn type_text(&self, text: &str) {
            let window = self.window().expect("ventana de GodRemote");
            self.xdotool(&["windowfocus", "--sync", &window]);
            self.xdotool(&["type", "--delay", "40", text]);
        }

        /// Elige algo en la paleta de órdenes.
        fn palette(&self, search: &str) {
            self.keys(&["ctrl+shift+p"]);
            std::thread::sleep(Duration::from_millis(500));
            self.type_text(search);
            std::thread::sleep(Duration::from_millis(500));
            self.keys(&["Return"]);
            std::thread::sleep(Duration::from_millis(500));
        }

        fn marks(&self) -> Vec<String> {
            std::fs::read_to_string(&self.marks)
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect()
        }

        /// Las pestañas abiertas, según lo que la ventana guarda para
        /// reabrirlas (`state.json`).
        fn open_tabs(&self) -> Vec<Option<Uuid>> {
            let text =
                std::fs::read_to_string(self.home.path().join("state.json")).unwrap_or_default();
            let value: serde_json::Value =
                serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
            value["pestanas"]
                .as_array()
                .map(|tabs| {
                    tabs.iter()
                        .map(|tab| tab["sesion"].as_str().and_then(|s| s.parse().ok()))
                        .collect()
                })
                .unwrap_or_default()
        }

        /// Las pestañas abiertas con su tipo (`terminal`, `sftp`, `ftp`…),
        /// según `state.json`.
        #[cfg(feature = "ftp")]
        fn open_kinds(&self) -> Vec<(Option<Uuid>, String)> {
            let text =
                std::fs::read_to_string(self.home.path().join("state.json")).unwrap_or_default();
            let value: serde_json::Value =
                serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
            value["pestanas"]
                .as_array()
                .map(|tabs| {
                    tabs.iter()
                        .map(|tab| {
                            (
                                tab["sesion"].as_str().and_then(|s| s.parse().ok()),
                                tab["tipo"].as_str().unwrap_or_default().to_string(),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default()
        }

        fn workspaces(&self) -> WorkspaceStore {
            WorkspaceStore::load(&WorkspaceStore::file(self.home.path())).unwrap_or_default()
        }

        /// Guarda lo abierto como espacio nuevo desde la paleta.
        fn save_as(&self, name: &str) {
            self.palette("Guardar lo abierto como espacio");
            self.type_text(name);
            self.keys(&["Return"]);
            wait_for(
                &format!("el espacio «{name}» en espacios.json"),
                Duration::from_secs(20),
                || self.workspaces().workspaces.iter().any(|w| w.name == name),
            );
        }
    }

    #[test]
    fn a_saved_workspace_comes_back_connected_and_tiled() {
        if let Some(missing) = ["sshd", "Xvfb", "xdotool"]
            .into_iter()
            .find(|p| find_program(p).is_none())
        {
            eprintln!("OMITIDA: falta {missing}");
            return;
        }
        if !is_root() {
            eprintln!("OMITIDA: el sshd de pruebas necesita root");
            return;
        }
        // El ejecutable de la carpeta de compilación puede compartirse entre
        // varias copias del código: debe ser uno que entienda --espacio.
        let copy = tempfile::tempdir().unwrap();
        let program = copy.path().join("godremote");
        std::fs::copy(self::program(), &program).unwrap();
        let help = Command::new(&program).arg("--help").output().unwrap();
        assert!(
            String::from_utf8_lossy(&help.stdout).contains("--espacio")
                || String::from_utf8_lossy(&help.stdout).contains("--workspace"),
            "{} no es de esta compilación (otra lo ha sustituido en la carpeta de compilación \
             compartida): vuelve a compilar y a lanzar la prueba",
            self::program().display()
        );

        // El sshd de pruebas, con una clave para entrar y su huella ya
        // conocida.
        let sshd_dir = tempfile::tempdir().unwrap();
        let key = godremote::keys::generate(
            sshd_dir.path(),
            "id",
            godremote::keys::KeyAlgorithm::Ed25519,
            "",
            None,
        )
        .unwrap();
        let authorized = sshd_dir.path().join("authorized_keys");
        std::fs::write(&authorized, format!("{}\n", key.public_openssh)).unwrap();
        let (_sshd, port, _log) = start_sshd(sshd_dir.path(), &authorized, "");
        let host_key = std::fs::read_to_string(sshd_dir.path().join("host_key.pub")).unwrap();
        let host_key: Vec<&str> = host_key.split_whitespace().take(2).collect();
        let known_hosts = sshd_dir.path().join("known_hosts");
        std::fs::write(
            &known_hosts,
            format!("[127.0.0.1]:{port} {}\n", host_key.join(" ")),
        )
        .unwrap();
        let user = String::from_utf8_lossy(&Command::new("id").arg("-un").output().unwrap().stdout)
            .trim()
            .to_string();

        let fixture = Fixture {
            display: common::start_xvfb(common::free_display(), "1280x800x24", &[]),
            program,
            home: tempfile::tempdir().unwrap(),
            known_hosts,
            marks: sshd_dir.path().join("marcas"),
        };
        let home = fixture.home.path();
        std::fs::write(
            home.join("settings.json"),
            r#"{"idioma": "es", "avisar_versiones": false, "restaurar_pestanas": false,
                "confirmar_cierre": false}"#,
        )
        .unwrap();
        godremote::vault::Vault::create(&home.join("vault.json"), PASSWORD).unwrap();
        // (Que no salgan las novedades de la versión.)
        godremote::whats_new::mark_seen(home).unwrap();
        // Dos equipos del árbol: al conectar, cada uno apunta su nombre.
        let (uno, dos) = (Uuid::new_v4(), Uuid::new_v4());
        let session = |id: Uuid, name: &str| {
            serde_json::json!({
                "type": "session", "id": id, "name": name, "protocol": "Ssh",
                "host": "127.0.0.1", "port": port, "username": user, "auth": "Key",
                "key_path": key.path.display().to_string(),
                "on_connect": format!("echo conectado-{name} >> {}", fixture.marks.display()),
            })
        };
        std::fs::write(
            home.join("sessions.json"),
            serde_json::json!({ "nodes": [session(uno, "uno"), session(dos, "dos")] }).to_string(),
        )
        .unwrap();

        // La ventana, con los dos terminales pedidos desde la línea de
        // órdenes (esperan al baúl).
        let _window = Killed(
            fixture
                .command(&["--abrir", "uno", "--abrir", "dos"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        wait_for("la ventana", Duration::from_secs(60), || {
            fixture.window().is_some() && home.join("instancia.sock").exists()
        });
        let mut connected = false;
        for _ in 0..4 {
            fixture.type_text(PASSWORD);
            fixture.keys(&["Return"]);
            let deadline = Instant::now() + Duration::from_secs(20);
            while Instant::now() < deadline && fixture.marks().len() < 2 {
                std::thread::sleep(Duration::from_millis(200));
            }
            if fixture.marks().len() >= 2 {
                connected = true;
                break;
            }
        }
        assert!(
            connected,
            "no conectaron los dos terminales: {:?}",
            fixture.marks()
        );
        wait_for("las dos pestañas", Duration::from_secs(10), || {
            fixture.open_tabs() == [Some(uno), Some(dos)]
        });

        // Mosaico y a guardar.
        fixture.palette("varios terminales");
        fixture.save_as("Guardia");
        let guardia = fixture.workspaces().workspaces[0].clone();
        let sessions: Vec<Option<Uuid>> = guardia.tabs.iter().map(|t| t.tab.session).collect();
        assert_eq!(sessions, [Some(uno), Some(dos)]);
        assert_eq!(
            guardia.mosaic,
            Some(Mosaic {
                all: true,
                tabs: vec![],
                columns: 0
            })
        );
        assert_eq!(guardia.active, 1);

        // Se cierra todo.
        fixture.keys(&["ctrl+shift+w"]);
        std::thread::sleep(Duration::from_millis(500));
        fixture.keys(&["ctrl+shift+w"]);
        wait_for("que se cierre todo", Duration::from_secs(10), || {
            fixture.open_tabs().is_empty()
        });

        // Se abre desde la línea de órdenes, en la ventana abierta: vuelven
        // las dos sesiones, conectadas (cada una vuelve a apuntar su nombre).
        let before = fixture.marks().len();
        fixture.hand_over(&["--espacio", "guardia"]);
        wait_for(
            "las dos sesiones conectadas",
            Duration::from_secs(30),
            || {
                let marks = fixture.marks();
                marks.len() >= before + 2
                    && marks[before..].contains(&"conectado-uno".to_string())
                    && marks[before..].contains(&"conectado-dos".to_string())
            },
        );
        wait_for(
            "las dos pestañas otra vez",
            Duration::from_secs(10),
            || fixture.open_tabs() == [Some(uno), Some(dos)],
        );

        // Y el mosaico: lo abierto, guardado otra vez, es lo mismo.
        fixture.save_as("Comprobacion");
        let check = fixture
            .workspaces()
            .workspaces
            .into_iter()
            .find(|w| w.name == "Comprobacion")
            .unwrap();
        assert_eq!(
            (&check.tabs, check.active, &check.mosaic),
            (&guardia.tabs, guardia.active, &guardia.mosaic)
        );

        // Con pestañas abiertas se pregunta: Escape no abre nada…
        let before = fixture.marks().len();
        fixture.hand_over(&["--espacio", "Guardia"]);
        std::thread::sleep(Duration::from_secs(2));
        fixture.keys(&["Escape"]);
        std::thread::sleep(Duration::from_secs(3));
        assert_eq!(fixture.marks().len(), before);
        assert_eq!(fixture.open_tabs().len(), 2);
        // …e Intro, «Añadir a lo abierto», lo abre al lado.
        fixture.hand_over(&["--espacio", "Guardia"]);
        std::thread::sleep(Duration::from_secs(2));
        fixture.keys(&["Return"]);
        wait_for("las cuatro pestañas", Duration::from_secs(30), || {
            fixture.open_tabs() == [Some(uno), Some(dos), Some(uno), Some(dos)]
                && fixture.marks().len() >= before + 2
        });

        // Un espacio que no existe no llega a la ventana: error y código 2.
        let output = fixture
            .command(&["--espacio", "No existe"])
            .env_remove("DISPLAY")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("No existe"));
    }

    /// Una pestaña FTP, al arrancar («reabrir las pestañas») y en un
    /// espacio: se guarda como FTP y vuelve como FTP (lo dice el propio
    /// vsftpd, que ve entrar otra vez a GodRemote), no como SFTP.
    #[cfg(feature = "ftp")]
    #[test]
    fn an_ftp_tab_is_saved_and_reopened_as_ftp() {
        use common::vsftpd::{Ftpd, Mode};
        if let Some(missing) = ["Xvfb", "xdotool"]
            .into_iter()
            .find(|p| find_program(p).is_none())
        {
            eprintln!("OMITIDA: falta {missing}");
            return;
        }
        // Un vsftpd sin cifrar con la entrada anónima: sin contraseñas ni
        // certificados que contestar.
        let Some(ftpd) = Ftpd::start(Mode::Plain) else {
            return;
        };
        let logins = || ftpd.server_log().matches("OK LOGIN").count();
        let copy = tempfile::tempdir().unwrap();
        let program = copy.path().join("godremote");
        std::fs::copy(self::program(), &program).unwrap();
        let help = Command::new(&program).arg("--help").output().unwrap();
        assert!(
            String::from_utf8_lossy(&help.stdout).contains("--espacio"),
            "{} no es de esta compilación: vuelve a compilar y a lanzar la prueba",
            self::program().display()
        );
        let fixture = Fixture {
            display: common::start_xvfb(common::free_display(), "1280x800x24", &[]),
            program,
            home: tempfile::tempdir().unwrap(),
            known_hosts: copy.path().join("known_hosts"),
            marks: copy.path().join("marcas"),
        };
        let home = fixture.home.path();
        // Se reabren las pestañas de la última vez: una FTP.
        std::fs::write(
            home.join("settings.json"),
            r#"{"idioma": "es", "avisar_versiones": false, "restaurar_pestanas": true,
                "confirmar_cierre": false}"#,
        )
        .unwrap();
        // (Que no salga la felicitación de Navidad encima de lo que se teclea.)
        std::fs::write(home.join("felicitacion.json"), r#"{"no_volver": true}"#).unwrap();
        // (Las pestañas se reabren con el baúl ya abierto.)
        godremote::vault::Vault::create(&home.join("vault.json"), PASSWORD).unwrap();
        // (Que no salgan las novedades de la versión.)
        godremote::whats_new::mark_seen(home).unwrap();
        let id = Uuid::new_v4();
        std::fs::write(
            home.join("sessions.json"),
            serde_json::json!({ "nodes": [{
                "type": "session", "id": id, "name": "descargas", "protocol": "Ftp",
                "host": "127.0.0.1", "port": ftpd.port(),
                "ftp": {"cifrado": "sin_cifrar", "anonimo": true},
            }]})
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            home.join("state.json"),
            serde_json::json!({"pestanas": [{"sesion": id, "tipo": "ftp"}], "activa": 0})
                .to_string(),
        )
        .unwrap();

        let _window = Killed(
            fixture
                .command(&[])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        wait_for("la ventana", Duration::from_secs(60), || {
            fixture.window().is_some() && home.join("instancia.sock").exists()
        });
        let mut unlocked = false;
        for _ in 0..4 {
            fixture.type_text(PASSWORD);
            fixture.keys(&["Return"]);
            let deadline = Instant::now() + Duration::from_secs(20);
            while logins() < 1 && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(100));
            }
            if logins() >= 1 {
                unlocked = true;
                break;
            }
        }
        assert!(
            unlocked,
            "la pestaña FTP de la última vez no ha entrado en vsftpd: {:?}\n{}",
            fixture.open_kinds(),
            ftpd.server_log()
        );
        assert_eq!(fixture.open_kinds(), [(Some(id), "ftp".to_string())]);

        // Guardada en un espacio, es FTP.
        fixture.save_as("Ficheros");
        let saved = fixture.workspaces().workspaces[0].clone();
        let tabs: Vec<(Option<Uuid>, &str)> = saved
            .tabs
            .iter()
            .map(|t| (t.tab.session, t.tab.kind.as_str()))
            .collect();
        assert_eq!(tabs, [(Some(id), "ftp")]);

        // Se cierra y se abre el espacio: vuelve a entrar por FTP.
        fixture.keys(&["ctrl+shift+w"]);
        wait_for("que se cierre", Duration::from_secs(10), || {
            fixture.open_kinds().is_empty()
        });
        let before = logins();
        fixture.hand_over(&["--espacio", "Ficheros"]);
        wait_for(
            "que el espacio vuelva a entrar en vsftpd",
            Duration::from_secs(30),
            || logins() > before,
        );
        wait_for("la pestaña FTP otra vez", Duration::from_secs(10), || {
            fixture.open_kinds() == [(Some(id), "ftp".to_string())]
        });
    }
}
