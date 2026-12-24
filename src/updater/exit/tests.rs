//! (Con programas de mentira hechos con la shell; en `tests/updater.rs` se
//! hace en los tres sistemas con programas de verdad.)

use super::*;

/// Un encargo de este proceso.
fn order(store: &Store) -> Option<Exit> {
    store.record().exit
}

#[test]
fn the_window_leaves_an_order_only_if_there_is_something_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path().join("actualizaciones"), "/x/GodRemote".into());
    // Nada que hacer: ni se crea la carpeta.
    leave(&store, Order::default());
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);

    leave(
        &store,
        Order {
            install: true,
            reopen: None,
        },
    );
    let pid = std::process::id();
    assert_eq!(
        order(&store),
        Some(Exit {
            pid,
            install: true,
            reopen: false
        })
    );
    // Volver a abrir, con sus pestañas.
    let tabs = serde_json::json!({"pestañas": [1, 2]});
    leave(
        &store,
        Order {
            install: false,
            reopen: Some(tabs.clone()),
        },
    );
    assert_eq!(
        order(&store),
        Some(Exit {
            pid,
            install: false,
            reopen: true
        })
    );
    assert_eq!(store.update(|r| r.take_back(now())).unwrap(), Some(tabs));
    // Un encargo de antes con este mismo número de proceso no se cumple.
    leave(&store, Order::default());
    assert_eq!(order(&store), None);
}

#[cfg(unix)]
mod with_scripts {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use super::super::super::archive::tests::{entry, tar};
    use super::super::super::fetch::sha256;
    use super::super::super::manifest::tests::{keys, sign};
    use super::super::super::origin::{PROGRAM, System};
    use super::super::super::store::{Outcome, outcome};
    use super::*;

    const EDITION: &str = if crate::HAS_EMBEDDED_RDP {
        "Edición completa"
    } else {
        "Edición SSH reforzada"
    };
    const PID: u32 = 4242;

    /// Un programa que contesta a `--version` y, al abrirlo, lo apunta en
    /// `abiertos` y acaba con `code`.
    fn program(version: &str, code: i32) -> String {
        format!(
            "#!/bin/sh\nif [ \"$1\" = --version ]; then\n\
             echo 'GodRemote {version} · {EDITION} · x'\nexit 0\nfi\n\
             echo '{version}' >> \"$(dirname \"$0\")/abiertos\"\nexit {code}\n"
        )
    }

    /// Una copia de la 0.16.0 con la 0.17.0 ya bajada.
    struct Bench {
        dir: tempfile::TempDir,
        store: Store,
        keys: Keys,
        support: Support,
        auto: bool,
        blocked: bool,
    }

    impl Bench {
        fn new(new_program: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(PROGRAM);
            std::fs::write(&path, program("0.16.0", 0)).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            let store = Store::new(dir.path().join("actualizaciones"), path);
            let bench = Self {
                dir,
                store,
                keys: keys(&[1]),
                support: Support::Full(Origin::Portable(System::Linux)),
                auto: true,
                blocked: false,
            };
            let data = tar(&[entry(&format!("./{PROGRAM}"), b'0', new_program.as_bytes())]);
            let manifest = serde_json::to_vec(&serde_json::json!({
                "formato": 1, "version": "0.17.0", "paquetes": [{
                    "edicion": manifest::EDITION, "sistema": "linux-x64", "tipo": "tar.gz",
                    "fichero": "GodRemote.tar.gz", "tamano": data.len(), "sha256": sha256(&data),
                }],
            }))
            .unwrap();
            let folder = bench.store.folder("0.17.0");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("GodRemote.tar.gz"), data).unwrap();
            std::fs::write(folder.join(SIGNATURE), sign(1, &manifest)).unwrap();
            std::fs::write(folder.join(MANIFEST), manifest).unwrap();
            bench.is_ready(false);
            bench
        }

        /// Está bajada y lista.
        fn is_ready(&self, requested: bool) {
            self.store
                .update(|record| {
                    record.ready = Some(Ready {
                        version: "0.17.0".into(),
                        file: "GodRemote.tar.gz".into(),
                        requested,
                    });
                })
                .unwrap();
        }

        fn close(&self, install: bool, reopen: bool) -> End {
            self.store
                .update(|record| {
                    record.exit = Some(Exit {
                        pid: PID,
                        install,
                        reopen,
                    });
                })
                .unwrap();
            self.finish(PID)
        }

        fn finish(&self, pid: u32) -> End {
            Place {
                store: &self.store,
                support: &self.support,
                keys: &self.keys,
                running: "0.16.0",
                auto: self.auto,
                blocked: &|_| self.blocked,
            }
            .finish(pid)
        }

        /// La versión que hay en el sitio del programa.
        fn version(&self) -> String {
            let text = std::fs::read_to_string(self.store.program()).unwrap();
            text.split("GodRemote ").nth(1).unwrap()[..6].to_string()
        }

        /// Las versiones que se han abierto, por orden.
        fn opened(&self, expected: &str) {
            let path = self.dir.path().join("abiertos");
            let start = Instant::now();
            loop {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let found = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if found == expected || start.elapsed() > Duration::from_secs(10) {
                    assert_eq!(found, expected);
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn aside(&self) -> bool {
            Path::new(&format!("{}.anterior", self.store.program().display())).exists()
        }
    }

    #[test]
    fn closing_installs_what_is_ready() {
        let bench = Bench::new(&program("0.17.0", 0));
        // El encargo de otra ventana no es para esta.
        assert_eq!(bench.finish(PID), End::Nothing);
        assert_eq!(bench.close(false, false), End::Nothing);
        assert_eq!(bench.version(), "0.16.0");

        assert_eq!(bench.close(true, false), End::Installed);
        assert_eq!(bench.version(), "0.17.0");
        assert!(bench.aside(), "la de antes sigue ahí hasta que arranque");
        let record = bench.store.record();
        assert_eq!(record.installed, "0.17.0");
        assert_eq!((record.ready.as_ref(), record.exit), (None, None));
        assert_eq!(record.attempt.as_ref().unwrap().automatic, 1);
        assert_eq!(outcome(&record, "0.17.0"), Outcome::Done);
        // Sin pedirlo, no se abre nada.
        bench.opened("");
        // Y una segunda ventana que se cierre después no hace nada.
        assert_eq!(bench.close(true, false), End::Nothing);
    }

    #[test]
    fn what_was_skipped_is_never_installed() {
        let bench = Bench::new(&program("0.17.0", 0));
        let skip = |record: &mut super::super::super::store::Record| {
            record.skipped = "0.17.0".into();
        };
        bench.store.update(skip).unwrap();
        assert_eq!(bench.close(true, false), End::Nothing);
        assert_eq!(bench.version(), "0.16.0");
        assert_eq!(bench.store.record().attempt, None);
    }

    #[test]
    fn with_the_setting_off_only_what_was_asked_for_is_installed() {
        // La ventana que se cierra aún lo tenía encendido. (Y puede haberlo
        // vuelto a guardar así, con sus demás ajustes.)
        let mut bench = Bench::new(&program("0.17.0", 0));
        for (auto, off) in [(false, false), (true, true)] {
            bench.auto = auto;
            bench.store.update(|record| record.off = off).unwrap();
            assert_eq!(bench.close(true, false), End::Nothing);
            assert_eq!(bench.version(), "0.16.0");
            let record = bench.store.record();
            assert_eq!(record.attempt, None);
            assert!(record.ready.is_some(), "por si se vuelve a encender");
        }
        // Lo que se ha pedido, sí: ahora, o al descargarla.
        assert_eq!(bench.close(true, true), End::Installed);
        let mut bench = Bench::new(&program("0.17.0", 0));
        bench.auto = false;
        bench.is_ready(true);
        assert_eq!(bench.close(true, false), End::Installed);
        assert_eq!(bench.version(), "0.17.0");
    }

    #[test]
    fn updating_and_opening_again() {
        let bench = Bench::new(&program("0.17.0", 0));
        assert_eq!(bench.close(true, true), End::Installed);
        bench.opened("0.17.0");
        assert!(bench.aside());
        // Lo que se pide a mano no gasta los intentos automáticos.
        let attempt = bench.store.record().attempt.unwrap();
        assert_eq!((attempt.automatic, attempt.requested), (0, true));

        // Si ya la había instalado otra ventana, solo se vuelve a abrir.
        assert_eq!(bench.close(true, true), End::Nothing);
        bench.opened("0.17.0 0.17.0");
    }

    #[test]
    fn after_two_failures_it_stops_trying() {
        let bench = Bench::new("esto no funciona");
        for times in 1..=MAX_ATTEMPTS {
            assert!(!bench.store.record().exhausted("0.17.0"));
            bench.is_ready(false);
            assert_eq!(bench.close(true, false), End::Failed);
            assert_eq!(bench.version(), "0.16.0");
            assert!(!bench.aside());
            let record = bench.store.record();
            assert_eq!(outcome(&record, "0.16.0"), Outcome::Failed);
            let attempt = record.attempt.unwrap();
            assert_eq!(attempt.automatic, times);
            assert_eq!(attempt.failure().unwrap().trouble, Trouble::Program);
        }
        assert!(bench.store.record().exhausted("0.17.0"));
        // A mano se puede seguir probando, y si no sale vuelve la de antes.
        bench.is_ready(false);
        assert_eq!(bench.close(true, true), End::Failed);
        bench.opened("0.16.0");
        let attempt = bench.store.record().attempt.unwrap();
        assert_eq!((attempt.automatic, attempt.requested), (2, true));
    }

    #[test]
    fn everything_is_checked_again_before_installing() {
        // La firma, con las claves de esta copia.
        let mut bench = Bench::new(&program("0.17.0", 0));
        bench.keys = keys(&[2]);
        assert_eq!(bench.close(true, false), End::Failed);
        let failure = bench.store.record().attempt.unwrap().failure().unwrap();
        assert_eq!(
            failure.trouble,
            Trouble::Refused(manifest::Refused::Signature)
        );
        assert_eq!(bench.version(), "0.16.0");

        // El paquete.
        let bench = Bench::new(&program("0.17.0", 0));
        let path = bench.store.folder("0.17.0").join("GodRemote.tar.gz");
        std::fs::write(path, b"otra cosa").unwrap();
        assert_eq!(bench.close(true, false), End::Failed);
        let failure = bench.store.record().attempt.unwrap().failure().unwrap();
        assert_eq!(failure.trouble, Trouble::Damaged);
        assert_eq!(bench.version(), "0.16.0");

        // Alguien ha borrado las descargas.
        let bench = Bench::new(&program("0.17.0", 0));
        std::fs::remove_dir_all(bench.store.folder("0.17.0")).unwrap();
        assert_eq!(bench.close(true, false), End::Failed);
        assert_eq!(bench.version(), "0.16.0");
    }

    #[test]
    fn a_new_version_that_crashes_goes_back_to_the_old_one() {
        let bench = Bench::new(&program("0.17.0", 3));
        let tabs = serde_json::json!(["las", "pestañas"]);
        bench
            .store
            .update(|record| {
                record.back = Some(Back {
                    at: now(),
                    tabs: tabs.clone(),
                });
            })
            .unwrap();
        assert_eq!(bench.close(true, true), End::Installed);
        // Se abrió la nueva, se cerró con un error y volvió la de antes.
        bench.opened("0.17.0 0.16.0");
        assert_eq!(bench.version(), "0.16.0");
        assert!(!bench.aside());
        let mut record = bench.store.record();
        assert_eq!(record.installed, "");
        assert_eq!(outcome(&record, "0.16.0"), Outcome::Failed);
        assert_eq!(record.take_back(now()), Some(tabs));
        let attempt = record.attempt.as_ref().unwrap();
        assert_eq!(attempt.failure().unwrap().trouble, Trouble::Crashed);
        // Y con esa no se vuelve a probar sin pedirlo.
        assert!(record.exhausted("0.17.0"));
    }

    /// Hay otra ventana abierta, que a su hora recoge lo que sobra. Mientras
    /// se mira si la nueva arranca, la de antes no sobra.
    #[test]
    fn another_window_does_not_throw_away_the_way_back() {
        let slow = program("0.17.0", 3).replace("exit 3", "sleep 1\nexit 3");
        let bench = Bench::new(&slow);
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            for running in ["0.16.0", "0.17.0"] {
                let (store, done) = (&bench.store, &done);
                scope.spawn(move || {
                    while !done.load(std::sync::atomic::Ordering::Relaxed) {
                        super::super::super::clean(store, running, Some("0.17.0"));
                        std::thread::sleep(Duration::from_millis(5));
                    }
                });
            }
            // (Puede haber que esperar a que acaben de mirar si sobra algo.)
            let end = bench.close(true, true);
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            assert_eq!(end, End::Installed);
        });
        bench.opened("0.17.0 0.16.0");
        assert_eq!(bench.version(), "0.16.0");
    }

    #[test]
    fn only_the_new_version_throws_away_the_old_one() {
        let bench = Bench::new(&program("0.17.0", 0));
        assert_eq!(bench.close(true, false), End::Installed);
        // Una ventana que sigue con la vieja: la nueva no se ha abierto aún.
        super::super::super::clean(&bench.store, "0.16.0", None);
        assert!(bench.aside());
        super::super::super::clean(&bench.store, "0.17.0", None);
        assert!(!bench.aside());
        assert_eq!(bench.version(), "0.17.0");
    }

    #[test]
    fn a_new_version_that_cannot_even_be_opened_goes_back_too() {
        // Contesta al comprobarla, y deja de poder ejecutarse.
        let once = program("0.17.0", 0).replace("exit 0\nfi", "chmod 644 \"$0\"\nexit 0\nfi");
        let bench = Bench::new(&once);
        assert_eq!(bench.close(true, true), End::Installed);
        bench.opened("0.16.0");
        assert_eq!(bench.version(), "0.16.0");
        let record = bench.store.record();
        assert_eq!(record.installed, "");
        let failure = record.attempt.unwrap().failure().unwrap();
        assert_eq!(failure.trouble, Trouble::Program);
    }

    #[test]
    fn two_windows_never_change_the_program_at_once() {
        let bench = Bench::new(&program("0.17.0", 0));
        let held = bench.store.lock_program().unwrap();
        assert!(held.is_some());
        let short = Duration::from_millis(200);
        let turn = wait_for(short, || bench.store.lock_program());
        assert!(turn.unwrap().is_none());
        std::thread::scope(|scope| {
            let closing = scope.spawn(|| bench.close(true, false));
            std::thread::sleep(short);
            assert_eq!(bench.version(), "0.16.0", "espera a la otra");
            drop(held);
            assert_eq!(closing.join().unwrap(), End::Installed);
        });
    }

    #[test]
    fn it_waits_when_it_is_not_the_moment() {
        let mut bench = Bench::new(&program("0.17.0", 0));
        bench.blocked = true;
        assert_eq!(bench.close(true, false), End::Postponed);
        assert_eq!(bench.version(), "0.16.0");
        let record = bench.store.record();
        assert!(record.ready.is_some(), "lo hará la última que se cierre");
        assert_eq!((record.attempt, record.exit), (None, None));
        bench.opened("");
        // Si además se pidió volver a abrir, no se queda sin ventana.
        assert_eq!(bench.close(true, true), End::Postponed);
        bench.opened("0.16.0");

        // Una copia que ya no se puede cambiar (o que no es suya).
        bench.blocked = false;
        for support in [
            Support::None(super::super::super::origin::Obstacle::ReadOnly),
            Support::ByHand(
                Origin::Deb,
                super::super::super::origin::ByHand::Administrator,
            ),
        ] {
            bench.support = support;
            assert_eq!(bench.close(true, false), End::Nothing);
            assert_eq!(bench.version(), "0.16.0");
            assert!(bench.store.record().ready.is_some());
        }
    }
}
