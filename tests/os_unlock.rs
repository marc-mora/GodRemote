//! Desbloquear el baúl con el llavero del escritorio, de verdad: un bus de
//! D-Bus propio con su `gnome-keyring-daemon` (en carpetas temporales, sin
//! tocar el llavero del usuario) y `secret-tool`. Se omite si falta alguno
//! de los tres programas.

mod common;

#[cfg(all(unix, not(target_os = "macos")))]
mod linux {
    use std::io::{BufRead, Write};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use godremote::os_unlock::secret_service::SecretTool;
    use godremote::os_unlock::{self, Attempt, Keystore, LoadError, Outcome, Status, Unlocker};
    use godremote::vault::Vault;

    use super::common::{self, Killed};

    /// El bus y el llavero de la prueba.
    struct Desktop {
        dir: PathBuf,
        bus: String,
        _dbus: Killed,
        keyring: Option<Killed>,
    }

    impl Desktop {
        /// Variables de entorno de un escritorio con este bus.
        fn env(&self) -> Vec<(&'static str, String)> {
            let dir = |name: &str| self.dir.join(name).display().to_string();
            vec![
                ("DBUS_SESSION_BUS_ADDRESS", self.bus.clone()),
                ("HOME", dir("home")),
                ("XDG_DATA_HOME", dir("data")),
                ("XDG_CONFIG_HOME", dir("config")),
                ("XDG_RUNTIME_DIR", dir("run")),
            ]
        }

        /// `secret-tool` contra este escritorio, para el baúl `vault`.
        fn store(&self, vault: &Path) -> SecretTool {
            self.env()
                .into_iter()
                .fold(SecretTool::new(vault), |tool, (key, value)| {
                    tool.with_env(key, value)
                })
        }

        fn start(dir: &Path) -> Desktop {
            for sub in ["home", "data", "config", "run"] {
                std::fs::create_dir_all(dir.join(sub)).unwrap();
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let private = std::fs::Permissions::from_mode(0o700);
                std::fs::set_permissions(dir.join("run"), private).unwrap();
            }
            // Un bus sin servicios que se arranquen solos: así nada usa el
            // llavero del usuario ni otro que no sea el de la prueba.
            let config = dir.join("bus.conf");
            std::fs::write(
                &config,
                format!(
                    r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path={}</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#,
                    dir.join("bus").display()
                ),
            )
            .unwrap();
            let mut dbus = Command::new("dbus-daemon")
                .arg(format!("--config-file={}", config.display()))
                .args(["--nofork", "--print-address=1"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut address = String::new();
            std::io::BufReader::new(dbus.stdout.take().unwrap())
                .read_line(&mut address)
                .unwrap();
            let mut desktop = Desktop {
                dir: dir.to_path_buf(),
                bus: address.trim().to_string(),
                _dbus: Killed(dbus),
                keyring: None,
            };
            assert!(!desktop.bus.is_empty(), "dbus-daemon no dio su dirección");
            desktop.start_keyring(true);
            desktop
        }

        /// (Re)arranca el llavero «login»: abierto con su contraseña (y
        /// creado, la primera vez) o, sin `unlock`, bloqueado, como queda
        /// cuando nadie lo abre al entrar en la sesión. (Aquí no hay quien
        /// pregunte su contraseña: es como cancelar la pregunta.)
        fn start_keyring(&mut self, unlock: bool) {
            self.keyring = None;
            let mut command = Command::new("gnome-keyring-daemon");
            command.args(["--foreground", "--components=secrets"]);
            if unlock {
                command.arg("--unlock");
            }
            let mut keyring = command
                .envs(self.env())
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut stdin = keyring.stdin.take().unwrap();
            if unlock {
                stdin.write_all(b"contrasena del llavero").unwrap();
            }
            drop(stdin);
            self.keyring = Some(Killed(keyring));

            // Listo cuando contesta.
            let probe = self.store(&self.dir.join("cualquiera.json"));
            let deadline = Instant::now() + Duration::from_secs(30);
            while let Err(e) = probe.probe() {
                assert!(Instant::now() < deadline, "el llavero no arranca: {e}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    /// Espera a que el [`Unlocker`] termine lo que tiene en marcha.
    fn settle(unlocker: &mut Unlocker) -> Vec<Outcome> {
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut all = vec![];
        while unlocker.busy() {
            assert!(Instant::now() < deadline, "no termina");
            all.extend(unlocker.poll());
            std::thread::sleep(Duration::from_millis(10));
        }
        all
    }

    pub fn run() {
        if ["dbus-daemon", "gnome-keyring-daemon", "secret-tool"]
            .iter()
            .any(|program| common::find_program(program).is_none())
        {
            eprintln!("OMITIDO: faltan dbus-daemon, gnome-keyring-daemon o secret-tool");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut desktop = Desktop::start(dir.path());
        let path = dir.path().join("vault.json");
        let master = "maestra del baúl ñ";
        let mut vault = Vault::create(&path, master).unwrap();
        vault.set("equipo/password", "s3cr3t").unwrap();
        drop(vault);
        let store = desktop.store(&path);

        // Activar: una contraseña mala no se guarda; la buena, sí.
        assert!(os_unlock::enable(&store, &path, "mala").is_err());
        assert_eq!(store.load("").unwrap(), None);
        os_unlock::enable(&store, &path, master).unwrap();
        assert_eq!(
            store.load("").unwrap().as_deref().map(String::as_str),
            Some(master)
        );
        // El llavero la guarda cifrada en su fichero, no en claro.
        let keyrings = dir.path().join("data/keyrings");
        for entry in std::fs::read_dir(&keyrings).unwrap() {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            assert!(
                !bytes.windows(master.len()).any(|w| w == master.as_bytes()),
                "la contraseña maestra está en claro en {}",
                keyrings.display()
            );
        }

        // Abrir el baúl con el llavero.
        match os_unlock::unlock(&store, &path) {
            Attempt::Opened(vault) => assert_eq!(vault.get("equipo/password"), Some("s3cr3t")),
            _ => panic!("se esperaba el baúl abierto"),
        }
        // Lo de otro baúl (otro perfil) es aparte.
        let other = desktop.store(&dir.path().join("otro/vault.json"));
        assert_eq!(other.load("").unwrap(), None);

        // Lo mismo sin bloquear: como lo hace la aplicación.
        let mut unlocker = Unlocker::new(
            std::sync::Arc::new(desktop.store(&path)),
            path.clone(),
            std::sync::Arc::new(|| {}),
        );
        unlocker.start_unlock();
        assert!(matches!(
            settle(&mut unlocker).as_slice(),
            [Outcome::Opened(_)]
        ));

        // Se cambia la contraseña maestra «en otro equipo»: lo guardado ya
        // no vale; al escribir la nueva se actualiza.
        let mut vault = Vault::unlock(&path, master).unwrap();
        vault.change_master("nueva").unwrap();
        drop(vault);
        unlocker.start_unlock();
        assert!(settle(&mut unlocker).is_empty());
        assert!(matches!(unlocker.status(), Status::Failed(text) if text.contains("ya no abre")));
        unlocker.typed(true, "nueva");
        settle(&mut unlocker);
        assert_eq!(
            store.load("").unwrap().as_deref().map(String::as_str),
            Some("nueva")
        );
        unlocker.start_unlock();
        assert!(matches!(
            settle(&mut unlocker).as_slice(),
            [Outcome::Opened(_)]
        ));

        // Cambiarla desde aquí también actualiza lo guardado.
        unlocker.master_changed(true, "tercera");
        settle(&mut unlocker);
        assert_eq!(
            store.load("").unwrap().as_deref().map(String::as_str),
            Some("tercera")
        );

        // Olvidar: se borra del llavero (y borrar otra vez no es un error).
        unlocker.forget();
        assert!(matches!(
            settle(&mut unlocker).as_slice(),
            [Outcome::Disabled(_, false)]
        ));
        assert_eq!(store.load("").unwrap(), None);
        store.delete().unwrap();
        assert!(matches!(
            os_unlock::unlock(&store, &path),
            Attempt::NothingStored
        ));

        // El llavero está bloqueado y no se abre (se cancela la pregunta del
        // escritorio): se pide la contraseña, sin perder lo guardado ni
        // desactivar la opción.
        os_unlock::enable(&store, &path, "nueva").unwrap();
        desktop.start_keyring(false);
        assert_eq!(store.load(""), Err(LoadError::Cancelled));
        unlocker.start_unlock();
        assert!(settle(&mut unlocker).is_empty());
        assert!(matches!(unlocker.status(), Status::Failed(text) if text.contains("Cancelado")));
        desktop.start_keyring(true);
        assert!(matches!(
            os_unlock::unlock(&store, &path),
            Attempt::Opened(_)
        ));

        // Sin llavero (se ha parado): se dice por qué y se pide la
        // contraseña como siempre.
        desktop.keyring = None;
        let deadline = Instant::now() + Duration::from_secs(30);
        while store.probe().is_ok() {
            assert!(Instant::now() < deadline, "el llavero sigue contestando");
            std::thread::sleep(Duration::from_millis(100));
        }
        let error = store.probe().unwrap_err();
        assert!(error.contains("no hay llavero"), "{error}");
        assert!(matches!(
            os_unlock::unlock(&store, &path),
            Attempt::Failed(_)
        ));
        unlocker.start_unlock();
        assert!(settle(&mut unlocker).is_empty());
        assert!(matches!(unlocker.status(), Status::Failed(_)));

        // Y sin secret-tool, tampoco se ofrece.
        let missing = SecretTool::new(&path).with_program(dir.path().join("no-esta/secret-tool"));
        let error = missing.probe().unwrap_err();
        assert!(error.contains("secret-tool"), "{error}");
    }
}

#[test]
fn the_desktop_keyring_unlocks_the_vault() {
    #[cfg(all(unix, not(target_os = "macos")))]
    linux::run();
}
