use super::*;

fn package(data: &[u8], file: &str) -> Package {
    Package {
        file: file.into(),
        size: data.len() as u64,
        sha256: super::super::fetch::sha256(data),
    }
}

#[test]
fn the_installer_is_called_as_agreed() {
    let package = package(b"x", "GodRemote-windows-x64-instalador.exe");
    let mut job = Job {
        origin: &Origin::Installer,
        program: Path::new("GodRemote.exe"),
        version: "0.17.0",
        package: &package,
        file: Path::new("GodRemote-windows-x64-instalador.exe"),
        reopen: false,
        log: Path::new("copia.log"),
    };
    // Al cerrar sin más: en silencio y sin volver a abrir.
    assert_eq!(
        installer_arguments(&job, Lang::Es),
        [
            "/SILENT",
            "/NORESTART",
            "/NOCLOSEAPPLICATIONS",
            "/LANG=es",
            "/LOG=copia.log"
        ]
    );
    job.reopen = true;
    let arguments = installer_arguments(&job, Lang::En);
    assert_eq!(
        arguments,
        [
            "/SILENT",
            "/NORESTART",
            "/NOCLOSEAPPLICATIONS",
            "/LANG=en",
            "/REABRIR=1",
            "/LOG=copia.log"
        ]
    );
}

#[test]
fn the_installer_log_tells_how_it_went() {
    let good = "\
2026-12-24 10:00:00.000   Log opened. (Time zone: UTC+01:00)
2026-12-24 10:00:00.010   Setup version: Inno Setup version 6.3.3
2026-12-24 10:00:05.000   Installation process succeeded.
2026-12-24 10:00:05.100   Log closed.
";
    let log = installer_log(good);
    assert!(log.finished);
    assert_eq!(log.message, "");

    // Con GodRemote abierto en otra ventana, y sin querer cerrarlo.
    let cancelled = "\
2026-12-24 10:00:00.000   Log opened. (Time zone: UTC+01:00)
2026-12-24 10:00:00.200   Message box (OK/Cancel):
                          El programa de instalación ha detectado que GodRemote está abierto.

                          Ciérralo y pulsa Aceptar.
2026-12-24 10:00:09.000   User chose Cancel.
2026-12-24 10:00:09.100   Got EAbort exception.
2026-12-24 10:00:09.200   Deinitializing Setup.
2026-12-24 10:00:09.300   Log closed.
";
    let log = installer_log(cancelled);
    assert!(log.finished);
    assert_eq!(
        log.message,
        "El programa de instalación ha detectado que GodRemote está abierto. \
         Ciérralo y pulsa Aceptar."
    );

    // Lo último es lo que cuenta, y a medias se nota.
    let running = format!(
        "{}2026-12-24 10:01:00.000   Exception message:\n   \
         Acceso denegado.\n2026-12-24 10:01:01.000   Otra cosa.\n   \
         que sigue en otra línea\n",
        cancelled.trim_end_matches("2026-12-24 10:00:09.300   Log closed.\n")
    );
    let log = installer_log(&running);
    assert!(!log.finished);
    assert_eq!(log.message, "Acceso denegado.");
    assert!(!installer_log("").finished);

    // De un fichero, con su marca de UTF-8 al principio.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copia.log");
    assert_eq!(read_installer_log(&path), None);
    std::fs::write(&path, format!("\u{feff}{good}")).unwrap();
    assert_eq!(read_installer_log(&path), Some(installer_log(good)));
}

#[test]
fn the_new_program_must_say_who_it_is() {
    // Lo que contesta esta misma edición, en los dos idiomas.
    let mine = crate::launch::version().replace(env!("CARGO_PKG_VERSION"), "0.17.0");
    assert!(answers(&mine, "0.17.0"), "{mine}");
    let (full, hardened) = (
        [
            "GodRemote 0.17.0 · Edición completa · librería SSH russh 0.62.4\n",
            "GodRemote 0.17.0 · Full edition · SSH library russh 0.62.4\r\n",
        ],
        [
            "GodRemote 0.17.0 · Edición SSH reforzada · librería SSH russh 0.62.4\n",
            "GodRemote 0.17.0 · Hardened SSH edition · SSH library russh 0.62.4\n",
        ],
    );
    let (mine, other) = if crate::HAS_EMBEDDED_RDP {
        (full, hardened)
    } else {
        (hardened, full)
    };
    for answer in mine {
        assert!(answers(answer, "0.17.0"), "{answer}");
        // Otra versión, aunque empiece igual.
        assert!(!answers(answer, "0.17.1"), "{answer}");
        assert!(!answers(answer, "0.17"), "{answer}");
        assert!(!answers(answer, "0.1"), "{answer}");
    }
    for answer in other {
        assert!(!answers(answer, "0.17.0"), "{answer}");
    }
    for answer in [
        "",
        "GodRemote",
        "GodRemote 0.17.0",
        "0.17.0",
        "Segmentation fault",
    ] {
        assert!(!answers(answer, "0.17.0"), "{answer}");
    }
}

#[test]
fn what_is_left_beside_keeps_its_place_and_kind() {
    let beside = |path: &str, tag: &str| beside(Path::new(path), tag);
    assert_eq!(
        beside("/bin/GodRemote", FRESH),
        Path::new("/bin/GodRemote.nuevo")
    );
    assert_eq!(
        beside("C:/x/GodRemote.exe", ASIDE),
        Path::new("C:/x/GodRemote.anterior.exe")
    );
    assert_eq!(
        hidden_beside(Path::new("/Applications/GodRemote.app"), FRESH),
        Path::new("/Applications/.GodRemote.nuevo.app")
    );
}

#[test]
fn a_package_that_changed_is_noticed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("paquete");
    let good = package(b"bueno", "paquete");
    assert!(!is_downloaded(&path, &good));
    std::fs::write(&path, b"bueno").unwrap();
    assert!(is_downloaded(&path, &good));
    let mut text = String::new();
    open_verified(&path, &good)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text, "bueno", "se lee desde el principio");
    for other in ["malos", "bueno, y algo más", "buen", ""] {
        std::fs::write(&path, other).unwrap();
        assert!(!is_downloaded(&path, &good), "{other:?}");
        assert_eq!(
            open_verified(&path, &good).unwrap_err().trouble,
            Trouble::Damaged
        );
    }
}

/// El nuevo se lo ha llevado un antivirus: no por eso se queda uno sin
/// ninguno.
#[test]
fn the_old_program_comes_back_even_if_the_new_one_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("GodRemote.exe");
    let aside = beside(&program, ASIDE);
    std::fs::write(&aside, b"viejo").unwrap();
    go_back(&program, &aside).unwrap();
    assert_eq!(std::fs::read(&program).unwrap(), b"viejo");
    assert!(!aside.exists());
    // Si no hay ninguno, se dice.
    std::fs::remove_file(&program).unwrap();
    assert!(go_back(&program, &aside).is_err());
}

/// Lo que sigue usa programas de mentira hechos con la shell; en
/// `tests/updater.rs` se hace en los tres sistemas con programas de verdad.
#[cfg(unix)]
mod with_scripts {
    use std::os::unix::fs::PermissionsExt as _;

    use super::super::super::archive::tests::{entry, tar};
    use super::super::super::origin::System;
    use super::*;

    const EDITION: &str = if crate::HAS_EMBEDDED_RDP {
        "Edición completa"
    } else {
        "Edición SSH reforzada"
    };

    fn script(path: &Path, body: &str) {
        std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn answering(version: &str) -> String {
        format!("#!/bin/sh\n[ \"$1\" = --version ] && echo 'GodRemote {version} · {EDITION} · x'\n")
    }

    /// Una carpeta con el programa de ahora y un paquete con el nuevo.
    struct Bench {
        dir: tempfile::TempDir,
        program: PathBuf,
        file: PathBuf,
        package: Package,
    }

    impl Bench {
        fn new(new_program: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let program = dir.path().join(PROGRAM);
            script(&program, "echo viejo");
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o750)).unwrap();
            let data = tar(&[
                entry("./LEEME.md", b'0', b"manual"),
                entry(&format!("./{PROGRAM}"), b'0', new_program.as_bytes()),
            ]);
            let file = dir.path().join("paquete.tar.gz");
            std::fs::write(&file, &data).unwrap();
            Self {
                package: package(&data, "paquete.tar.gz"),
                dir,
                program,
                file,
            }
        }

        fn install(&self) -> Result<Done, Failure> {
            install(&Job {
                origin: &Origin::Portable(System::Linux),
                program: &self.program,
                version: "0.17.0",
                package: &self.package,
                file: &self.file,
                reopen: false,
                log: &self.dir.path().join("log"),
            })
        }

        /// Lo que hay en la carpeta, por orden.
        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.dir.path())
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        fn is_untouched(&self) {
            assert_eq!(
                std::fs::read_to_string(&self.program).unwrap(),
                "#!/bin/sh\necho viejo\n"
            );
            assert_eq!(self.names(), [PROGRAM, "paquete.tar.gz"]);
        }
    }

    #[test]
    fn the_new_program_takes_the_place_of_the_old_one() {
        let new = answering("0.17.0");
        let bench = Bench::new(&new);
        // Lo que dejó un intento a medias no estorba.
        std::fs::write(beside(&bench.program, FRESH), b"a medias").unwrap();
        std::fs::write(beside(&bench.program, ASIDE), b"muy viejo").unwrap();
        let aside = beside(&bench.program, ASIDE);
        assert_eq!(bench.install(), Ok(Done::Replaced(aside.clone())));
        assert_eq!(std::fs::read_to_string(&bench.program).unwrap(), new);
        // Con los mismos permisos.
        let mode = std::fs::metadata(&bench.program)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o750);
        assert_eq!(
            std::fs::read_to_string(&aside).unwrap(),
            "#!/bin/sh\necho viejo\n"
        );
        assert_eq!(bench.names().len(), 3, "{:?}", bench.names());

        // Y se puede volver atrás.
        go_back(&bench.program, &aside).unwrap();
        bench.is_untouched();

        // O recoger, cuando ha arrancado bien.
        bench.install().unwrap();
        tidy(&bench.program);
        assert_eq!(bench.names(), [PROGRAM, "paquete.tar.gz"]);
        assert_eq!(std::fs::read_to_string(&bench.program).unwrap(), new);
    }

    #[test]
    fn anything_wrong_leaves_everything_as_it_was() {
        let hardened = if crate::HAS_EMBEDDED_RDP {
            "Edición SSH reforzada"
        } else {
            "Edición completa"
        };
        for (program, trouble) in [
            // Otra versión, otra edición, o algo que no es GodRemote.
            (answering("0.16.0"), Trouble::Program),
            (
                format!("#!/bin/sh\necho 'GodRemote 0.17.0 · {hardened} · x'\n"),
                Trouble::Program,
            ),
            ("#!/bin/sh\nexit 0\n".into(), Trouble::Program),
            // No funciona en este equipo.
            (
                "#!/bin/sh\necho 'GLIBC_2.99 not found' >&2\nexit 1\n".into(),
                Trouble::Program,
            ),
            ("esto no se puede ejecutar".into(), Trouble::Program),
        ] {
            let bench = Bench::new(&program);
            let failure = bench.install().unwrap_err();
            assert_eq!(failure.trouble, trouble, "{program}: {failure:?}");
            bench.is_untouched();
        }
        // El motivo se cuenta.
        let failure = Bench::new("#!/bin/sh\necho 'GLIBC_2.99 not found' >&2\nexit 1\n")
            .install()
            .unwrap_err();
        assert!(failure.detail.contains("GLIBC_2.99"), "{failure:?}");

        // Un paquete que no trae el programa, o que cambió desde que se bajó.
        let mut bench = Bench::new("x");
        let data = tar(&[entry("./otro", b'0', b"x")]);
        std::fs::write(&bench.file, &data).unwrap();
        assert_eq!(bench.install().unwrap_err().trouble, Trouble::Damaged);
        bench.is_untouched();
        bench.package = package(&data, "paquete.tar.gz");
        assert_eq!(bench.install().unwrap_err().trouble, Trouble::Package);
        bench.is_untouched();
        std::fs::remove_file(&bench.file).unwrap();
        assert_eq!(bench.install().unwrap_err().trouble, Trouble::Damaged);
    }

    #[test]
    fn a_program_that_cannot_be_changed_stays() {
        // El programa no está donde se dice (y con él, su carpeta).
        let mut bench = Bench::new(&answering("0.17.0"));
        bench.program = bench.dir.path().join("no-existe").join(PROGRAM);
        assert_eq!(bench.install().unwrap_err().trouble, Trouble::Folder);
        // El sitio de apartar el de ahora está ocupado por algo que no se
        // quita con un `remove_file`.
        let bench = Bench::new(&answering("0.17.0"));
        let busy = beside(&bench.program, ASIDE);
        std::fs::create_dir(&busy).unwrap();
        assert_eq!(bench.install().unwrap_err().trouble, Trouble::Folder);
        std::fs::remove_dir(&busy).unwrap();
        bench.is_untouched();
    }

    #[test]
    fn a_program_that_never_answers_is_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let slow = dir.path().join("lento");
        script(&slow, "echo algo; exec sleep 60");
        let start = Instant::now();
        let error = output(Command::new(&slow), Duration::from_millis(300)).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(20), "{error}");
        // Uno que escribe sin parar no lo atasca, y no se guarda todo.
        let noisy = dir.path().join("ruidoso");
        script(
            &noisy,
            "i=0; while [ $i -lt 20000 ]; do echo 0123456789; i=$((i+1)); done",
        );
        let text = output(Command::new(&noisy), Duration::from_secs(60)).unwrap();
        assert_eq!(text.len(), 16 * 1024);
    }

    #[test]
    fn only_a_program_that_fails_at_once_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(PROGRAM);
        for (body, stays) in [("exit 3", false), ("exit 0", true)] {
            script(&path, body);
            let mut child = open_again(None, &path).unwrap();
            let watched = stays_open(&mut child);
            assert_eq!(watched.is_ok(), stays, "{body}: {watched:?}");
            assert!(stays || watched.unwrap_err().contains('3'));
        }
        assert!(open_again(None, &dir.path().join("no-existe")).is_err());
    }

    /// La aplicación de macOS, con herramientas de mentira: aquí se
    /// comprueba el orden y la vuelta atrás.
    mod bundle {
        use super::*;

        struct Bundle {
            dir: tempfile::TempDir,
            app: PathBuf,
            image: PathBuf,
            package: Package,
            tools: Tools,
        }

        impl Bundle {
            /// `image`: lo que hay dentro de la imagen de disco.
            fn new(version: &str) -> Self {
                let dir = tempfile::tempdir().unwrap();
                let inside = dir.path().join("dentro/GodRemote.app/Contents/MacOS");
                std::fs::create_dir_all(&inside).unwrap();
                std::fs::write(inside.join(PROGRAM), answering(version)).unwrap();
                std::fs::set_permissions(
                    inside.join(PROGRAM),
                    std::fs::Permissions::from_mode(0o755),
                )
                .unwrap();
                // El enlace que lleva la imagen a la carpeta de aplicaciones.
                std::os::unix::fs::symlink("/", dir.path().join("dentro/Aplicaciones")).unwrap();
                let app = dir.path().join("Applications/GodRemote.app");
                std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
                script(&app.join("Contents/MacOS").join(PROGRAM), "echo viejo");
                let image = dir.path().join("GodRemote.dmg");
                std::fs::write(&image, b"una imagen de disco").unwrap();

                let tools = dir.path().join("herramientas");
                std::fs::create_dir(&tools).unwrap();
                let (log, inside) = (dir.path().join("orden"), dir.path().join("dentro"));
                // attach … -mountpoint SITIO IMAGEN; detach SITIO
                script(
                    &tools.join("hdiutil"),
                    &format!(
                        "echo \"hdiutil $1\" >> '{log}'\ncase $1 in\n\
                         attach) cp -a '{inside}'/. \"$6\" ;;\n\
                         detach) rm -rf \"$2\"/* ;;\nesac",
                        log = log.display(),
                        inside = inside.display()
                    ),
                );
                script(
                    &tools.join("ditto"),
                    &format!("echo ditto >> '{}'\ncp -a \"$1\" \"$2\"", log.display()),
                );
                script(
                    &tools.join("codesign"),
                    &format!("echo codesign >> '{}'\n[ -d \"$4\" ]", log.display()),
                );
                Self {
                    app,
                    package: package(b"una imagen de disco", "GodRemote.dmg"),
                    image,
                    tools: Tools {
                        hdiutil: tools.join("hdiutil"),
                        ditto: tools.join("ditto"),
                        codesign: tools.join("codesign"),
                    },
                    dir,
                }
            }

            fn install(&self) -> Result<PathBuf, Failure> {
                let origin = Origin::Bundle(self.app.clone());
                let job = Job {
                    origin: &origin,
                    program: &self.app.join("Contents/MacOS").join(PROGRAM),
                    version: "0.17.0",
                    package: &self.package,
                    file: &self.image,
                    reopen: false,
                    log: &self.dir.path().join("log"),
                };
                replace_bundle(&job, &self.app, &self.tools)
            }

            fn steps(&self) -> String {
                std::fs::read_to_string(self.dir.path().join("orden"))
                    .unwrap_or_default()
                    .replace('\n', ", ")
            }

            fn apps(&self) -> Vec<String> {
                let mut names: Vec<String> = std::fs::read_dir(self.app.parent().unwrap())
                    .unwrap()
                    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                    .collect();
                names.sort();
                names
            }

            fn program(&self) -> String {
                std::fs::read_to_string(self.app.join("Contents/MacOS").join(PROGRAM)).unwrap()
            }
        }

        #[test]
        fn the_whole_application_is_changed() {
            let bundle = Bundle::new("0.17.0");
            let aside = bundle.install().unwrap();
            assert_eq!(
                bundle.steps(),
                "hdiutil attach, ditto, hdiutil detach, codesign, "
            );
            assert_eq!(bundle.program(), answering("0.17.0"));
            assert_eq!(bundle.apps(), [".GodRemote.anterior.app", "GodRemote.app"]);
            assert!(aside.join("Contents/MacOS").join(PROGRAM).exists());
            assert!(!bundle.image.with_extension("montada").exists());
            tidy(&bundle.app.join("Contents/MacOS").join(PROGRAM));
            assert_eq!(bundle.apps(), ["GodRemote.app"]);
        }

        #[test]
        fn the_whole_application_goes_back() {
            let bundle = Bundle::new("0.17.0");
            let program = bundle.app.join("Contents/MacOS").join(PROGRAM);
            let aside = bundle.install().unwrap();
            go_back(&program, &aside).unwrap();
            assert_eq!(bundle.program(), "#!/bin/sh\necho viejo\n");
            assert_eq!(bundle.apps(), ["GodRemote.app"]);
            // Si ya no está la de antes, se queda la que hay.
            bundle.install().unwrap();
            std::fs::remove_dir_all(&aside).unwrap();
            assert!(go_back(&program, &aside).is_err());
            assert_eq!(bundle.program(), answering("0.17.0"));
            assert_eq!(bundle.apps(), ["GodRemote.app"]);
        }

        #[test]
        fn the_whole_application_goes_back_even_if_the_new_one_is_gone() {
            let bundle = Bundle::new("0.17.0");
            let program = bundle.app.join("Contents/MacOS").join(PROGRAM);
            let aside = bundle.install().unwrap();
            std::fs::remove_dir_all(&bundle.app).unwrap();
            go_back(&program, &aside).unwrap();
            assert_eq!(bundle.program(), "#!/bin/sh\necho viejo\n");
            assert_eq!(bundle.apps(), ["GodRemote.app"]);
        }

        #[test]
        fn if_the_system_says_no_nothing_changes() {
            let broken = |change: &dyn Fn(&mut Bundle), trouble: Trouble, steps: &str| {
                let mut bundle = Bundle::new("0.17.0");
                change(&mut bundle);
                let failure = bundle.install().unwrap_err();
                assert_eq!(failure.trouble, trouble, "{failure:?}");
                assert_eq!(bundle.steps(), steps, "{failure:?}");
                assert_eq!(bundle.program(), "#!/bin/sh\necho viejo\n");
                assert_eq!(bundle.apps(), ["GodRemote.app"]);
                assert!(!bundle.image.with_extension("montada").exists());
                failure
            };
            // No se puede montar.
            broken(
                &|b| script(&b.tools.hdiutil, "exit 1"),
                Trouble::Package,
                "",
            );
            // No deja escribir en la carpeta de aplicaciones.
            let failure = broken(
                &|b| script(&b.tools.ditto, "echo 'Operation not permitted' >&2; exit 1"),
                Trouble::Folder,
                "hdiutil attach, hdiutil detach, ",
            );
            assert!(failure.detail.contains("not permitted"), "{failure:?}");
            // La firma de la aplicación no es buena.
            broken(
                &|b| script(&b.tools.codesign, "exit 1"),
                Trouble::Package,
                "hdiutil attach, ditto, hdiutil detach, ",
            );
            // No trae ninguna aplicación.
            broken(
                &|b| std::fs::remove_dir_all(b.dir.path().join("dentro/GodRemote.app")).unwrap(),
                Trouble::Package,
                "hdiutil attach, hdiutil detach, ",
            );
            // La imagen no es la que se bajó.
            broken(
                &|b| std::fs::write(&b.image, b"otra cosa").unwrap(),
                Trouble::Damaged,
                "",
            );
            // La que trae es otra versión.
            let bundle = Bundle::new("0.16.0");
            assert_eq!(bundle.install().unwrap_err().trouble, Trouble::Program);
            assert_eq!(bundle.apps(), ["GodRemote.app"]);
        }
    }
}
