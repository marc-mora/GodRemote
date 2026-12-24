//! De qué paquete salió esta copia de GodRemote, y si puede cambiarse sola.
//!
//! El mismo ejecutable va en varios paquetes (en Windows, en el instalador y
//! en el `.zip`; en Linux, en el `.deb` y en el `.tar.gz`), así que no lo
//! lleva escrito: se sabe por dónde está y por lo que apunta el instalador.
//! Ante la duda, no: vale más avisar y enseñar la página de descargas que
//! tocar un ejecutable que no se sabe de dónde salió.

use std::path::{Path, PathBuf};

use super::manifest::{EDITION, Kind, Wanted};
use crate::i18n::tr;

/// Cómo se llama GodRemote dentro de sus paquetes, y con qué identificador
/// se instala, según la edición (`empaquetado/empaquetar.sh`).
pub const PROGRAM: &str = if crate::HAS_EMBEDDED_RDP {
    "GodRemote"
} else {
    "GodRemote-ssh-reforzado"
};

/// Los sistemas para los que se publican paquetes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Windows,
    Linux,
    Mac,
}

impl System {
    /// El de esta compilación, si se publican paquetes para él.
    const CURRENT: Option<System> = if cfg!(all(windows, target_arch = "x86_64")) {
        Some(System::Windows)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(System::Linux)
    } else if cfg!(target_os = "macos") {
        // (El paquete lleva las dos arquitecturas.)
        Some(System::Mac)
    } else {
        None
    };

    /// Como se llama en el fichero de la versión.
    fn code(self) -> &'static str {
        match self {
            System::Windows => "windows-x64",
            System::Linux => "linux-x64",
            System::Mac => "macos-universal",
        }
    }
}

/// De qué paquete salió esta copia.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// El instalador de Windows.
    Installer,
    /// El ejecutable suelto: del `.zip` de Windows o del `.tar.gz` de Linux
    /// o de macOS.
    Portable(System),
    /// El `.deb` de Linux.
    Deb,
    /// La aplicación de macOS: la carpeta `.app`.
    Bundle(PathBuf),
}

impl Origin {
    /// El paquete con el que se actualiza.
    pub fn wanted(&self) -> Wanted {
        let (system, kind) = match self {
            Origin::Installer => (System::Windows, Kind::Installer),
            Origin::Portable(System::Windows) => (System::Windows, Kind::Zip),
            Origin::Portable(system) => (*system, Kind::TarGz),
            Origin::Deb => (System::Linux, Kind::Deb),
            Origin::Bundle(_) => (System::Mac, Kind::Dmg),
        };
        Wanted {
            edition: EDITION,
            system: system.code(),
            kind,
        }
    }
}

/// Por qué el último paso lo tiene que dar el usuario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByHand {
    /// El `.deb` lo instala el administrador.
    Administrator,
    /// macOS está ejecutando una copia temporal de la aplicación, no la que
    /// se abrió.
    Translocated,
    /// La aplicación está dentro de la imagen de disco (o en otro volumen).
    Volume,
    /// No se puede escribir donde está la aplicación.
    ReadOnly,
}

/// Por qué esta copia no se puede actualizar sola de ninguna manera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Obstacle {
    /// No se publican paquetes para este sistema.
    System,
    /// El ejecutable no lleva la clave con la que se comprueban.
    NoKey,
    /// Una compilación propia, en la carpeta de cargo.
    OwnBuild,
    /// El ejecutable no se llama como en los paquetes.
    Renamed,
    /// No se puede escribir en su carpeta.
    ReadOnly,
    /// No se sabe ni dónde está el ejecutable.
    Unknown,
}

impl Obstacle {
    /// El motivo, para decirlo después de que «esta copia no se puede
    /// actualizar sola».
    pub fn describe(self) -> &'static str {
        match self {
            Obstacle::System => tr("No se publican paquetes para este sistema."),
            Obstacle::NoKey => {
                tr("No lleva dentro la clave con la que se comprueban las versiones nuevas.")
            }
            Obstacle::OwnBuild => tr("La has compilado tú."),
            Obstacle::Renamed => {
                tr("El ejecutable tiene otro nombre y no se sabe de qué paquete salió.")
            }
            Obstacle::ReadOnly => tr("No se puede escribir en la carpeta donde está."),
            Obstacle::Unknown => tr("No se sabe dónde está el ejecutable."),
        }
    }
}

/// Qué puede hacer esta copia con una versión nueva.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Support {
    /// Bajarla e instalarla sola.
    Full(Origin),
    /// Bajarla y comprobarla; instalarla es cosa del usuario.
    ByHand(Origin, ByHand),
    /// Solo avisar.
    None(Obstacle),
}

impl Support {
    pub fn origin(&self) -> Option<&Origin> {
        match self {
            Support::Full(origin) | Support::ByHand(origin, _) => Some(origin),
            Support::None(_) => None,
        }
    }
}

/// Lo que se sabe de esta copia, para decidir (aparte, para probarlo sin
/// estar en cada sistema).
#[derive(Debug, Clone)]
struct Facts<'a> {
    system: Option<System>,
    /// La ruta del ejecutable.
    program: &'a str,
    /// La carpeta que apuntó el instalador de Windows, si lo hay.
    installed: Option<&'a str>,
    /// Lleva dentro alguna clave.
    keys: bool,
    /// Está en una carpeta de compilación de cargo.
    cargo: bool,
    /// Se puede escribir en su carpeta (en la que contiene la `.app`).
    writable: bool,
}

/// El nombre y la carpeta de una ruta, sea del sistema que sea.
fn split(path: &str) -> (&str, &str) {
    match path.rfind(['/', '\\']) {
        Some(at) => (&path[..at], &path[at + 1..]),
        None => ("", path),
    }
}

/// ¿Son la misma carpeta de Windows? (Sin distinguir mayúsculas, ni la barra
/// del final.)
fn same_folder(a: &str, b: &str) -> bool {
    let tidy = |path: &str| {
        path.trim()
            .trim_start_matches(r"\\?\")
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    !tidy(a).is_empty() && tidy(a) == tidy(b)
}

/// La carpeta `.app` de un ejecutable de macOS que va dentro de una.
fn bundle_in(program: &str) -> Option<&str> {
    let at = program.rfind(".app/Contents/MacOS/")?;
    Some(&program[..at + ".app".len()])
}

/// Lo mismo, con rutas.
pub(super) fn bundle_of(program: &Path) -> Option<PathBuf> {
    program.to_str().and_then(bundle_in).map(PathBuf::from)
}

fn classify(facts: &Facts) -> Support {
    let Some(system) = facts.system else {
        return Support::None(Obstacle::System);
    };
    if facts.program.is_empty() {
        return Support::None(Obstacle::Unknown);
    }
    if facts.cargo {
        return Support::None(Obstacle::OwnBuild);
    }
    if !facts.keys {
        return Support::None(Obstacle::NoKey);
    }
    let (folder, name) = split(facts.program);
    let portable = |system: System, expected: bool| {
        if !expected {
            Support::None(Obstacle::Renamed)
        } else if !facts.writable {
            Support::None(Obstacle::ReadOnly)
        } else {
            Support::Full(Origin::Portable(system))
        }
    };
    match system {
        System::Windows => {
            if facts.installed.is_some_and(|dir| same_folder(dir, folder)) {
                return Support::Full(Origin::Installer);
            }
            portable(system, name.eq_ignore_ascii_case(&format!("{PROGRAM}.exe")))
        }
        System::Linux => {
            // El del `.deb` se llama como su identificador.
            if facts.program == format!("/usr/bin/{}", crate::running::IDENTIFIER) {
                return Support::ByHand(Origin::Deb, ByHand::Administrator);
            }
            portable(system, name == PROGRAM)
        }
        System::Mac => {
            let Some(bundle) = bundle_in(facts.program) else {
                return portable(system, name == PROGRAM);
            };
            let origin = Origin::Bundle(PathBuf::from(bundle));
            if facts.program.contains("/AppTranslocation/") {
                Support::ByHand(origin, ByHand::Translocated)
            } else if facts.program.starts_with("/Volumes/") {
                Support::ByHand(origin, ByHand::Volume)
            } else if !facts.writable {
                Support::ByHand(origin, ByHand::ReadOnly)
            } else {
                Support::Full(origin)
            }
        }
    }
}

/// ¿Es una carpeta de compilación de cargo (`target/debug`…), o donde
/// `cargo install` ha dejado GodRemote?
fn is_cargo_folder(folder: &Path) -> bool {
    [".fingerprint", ".cargo-lock", ".cargo-build-lock", "incremental"]
        .iter()
        .any(|mark| folder.join(mark).exists())
        // Y la raíz (`target`), que cargo marca.
        || folder
            .ancestors()
            .take(4)
            .any(|dir| dir.join(".rustc_info.json").exists())
        // `cargo install` pone los programas en `bin`, y al lado de esa
        // carpeta apunta cuáles.
        || folder
            .parent()
            .and_then(|root| std::fs::read_to_string(root.join(".crates.toml")).ok())
            .is_some_and(|list| list.contains(PROGRAM))
}

/// ¿Se puede escribir ahí? La única forma de saberlo en todos los sistemas
/// es probar: los permisos de Windows y las protecciones de macOS o de un
/// antivirus no se ven de otra manera.
pub(super) fn is_writable(folder: &Path) -> bool {
    let probe = folder.join(format!(".godremote-prueba-{}", std::process::id()));
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .is_ok();
    // (Si se ha podido crear pero no borrar, tampoco vale.)
    made && std::fs::remove_file(&probe).is_ok()
}

/// La carpeta donde el instalador de Windows dice que instaló esta edición.
#[cfg(windows)]
fn installed_folder() -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() };
    let key = wide(&format!(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{}_is1",
        crate::running::name()
    ));
    let value = wide("InstallLocation");
    let mut data = vec![0u16; 1024];
    let mut size = (data.len() * 2) as u32;
    // SAFETY: las dos cadenas acaban en nulo y viven durante la llamada;
    // `data` y `size` son un búfer válido y su tamaño en bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let end = data.iter().position(|c| *c == 0).unwrap_or(data.len());
    Some(String::from_utf16_lossy(&data[..end])).filter(|dir| !dir.trim().is_empty())
}

#[cfg(not(windows))]
fn installed_folder() -> Option<String> {
    None
}

/// Mira de dónde salió esta copia. Toca el disco: se llama una vez, en
/// segundo plano.
pub fn detect(program: Option<&Path>, keys: bool) -> Support {
    // (Una ruta que no es UTF-8 no se puede comparar con nada: ante la
    // duda, no.)
    let path = program.and_then(Path::to_str).unwrap_or_default();
    let folder = match bundle_in(path) {
        // La `.app` se cambia entera: cuenta la carpeta en la que está.
        Some(bundle) => Path::new(bundle).parent(),
        None => Path::new(path).parent(),
    };
    let installed = installed_folder();
    let mut facts = Facts {
        system: System::CURRENT,
        program: path,
        installed: installed.as_deref(),
        keys,
        cargo: folder.is_some_and(is_cargo_folder),
        writable: false,
    };
    match classify(&facts) {
        // Solo si todo depende de eso se prueba a escribir en su carpeta.
        Support::None(Obstacle::ReadOnly) | Support::ByHand(_, ByHand::ReadOnly) => {}
        decided => return decided,
    }
    facts.writable = folder.is_some_and(is_writable);
    classify(&facts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(system: System, program: &str) -> Facts<'_> {
        Facts {
            system: Some(system),
            program,
            installed: None,
            keys: true,
            cargo: false,
            writable: true,
        }
    }

    /// El identificador con el que se instala esta edición.
    const ID: &str = crate::running::IDENTIFIER;

    #[test]
    fn each_package_is_recognised() {
        // Windows, con el instalador: su carpeta es la que apuntó.
        let program = format!(r"C:\Users\Ana\AppData\Local\Programs\GodRemote\{PROGRAM}.exe");
        let installed = Facts {
            installed: Some(r"c:\users\ana\appdata\local\programs\godremote\"),
            // (Aquí da igual que se pueda escribir: lo hace el instalador.)
            writable: false,
            ..facts(System::Windows, &program)
        };
        assert_eq!(classify(&installed), Support::Full(Origin::Installer));
        // Otra copia, del `.zip`, en un equipo que también tiene la instalada.
        let program = format!(r"D:\Portátiles\{PROGRAM}.exe");
        let portable = Facts {
            installed: installed.installed,
            ..facts(System::Windows, &program)
        };
        let expected = Support::Full(Origin::Portable(System::Windows));
        assert_eq!(classify(&portable), expected);
        assert_eq!(classify(&facts(System::Windows, &program)), expected);
        let program = program.to_lowercase();
        assert_eq!(classify(&facts(System::Windows, &program)), expected);

        // Linux.
        assert_eq!(
            classify(&Facts {
                writable: false,
                ..facts(System::Linux, &format!("/usr/bin/{ID}"))
            }),
            Support::ByHand(Origin::Deb, ByHand::Administrator)
        );
        assert_eq!(
            classify(&facts(System::Linux, &format!("/home/ana/bin/{PROGRAM}"))),
            Support::Full(Origin::Portable(System::Linux))
        );

        // macOS: la aplicación y el ejecutable suelto.
        let app = "/Applications/GodRemote.app";
        assert_eq!(
            classify(&facts(
                System::Mac,
                &format!("{app}/Contents/MacOS/{PROGRAM}")
            )),
            Support::Full(Origin::Bundle(app.into()))
        );
        assert_eq!(
            classify(&facts(System::Mac, &format!("/Users/ana/{PROGRAM}"))),
            Support::Full(Origin::Portable(System::Mac))
        );
    }

    #[test]
    fn when_in_doubt_it_only_warns() {
        let none = |facts: &Facts, why: Obstacle| {
            assert_eq!(classify(facts), Support::None(why), "{facts:?}");
        };
        let home = format!("/home/ana/bin/{PROGRAM}");
        let good = facts(System::Linux, &home);
        none(
            &Facts {
                system: None,
                ..good.clone()
            },
            Obstacle::System,
        );
        none(
            &Facts {
                keys: false,
                ..good.clone()
            },
            Obstacle::NoKey,
        );
        none(
            &Facts {
                cargo: true,
                ..good.clone()
            },
            Obstacle::OwnBuild,
        );
        none(
            &Facts {
                writable: false,
                ..good.clone()
            },
            Obstacle::ReadOnly,
        );
        none(&facts(System::Linux, ""), Obstacle::Unknown);
        // Con otro nombre, o en una carpeta del sistema que no es la del
        // paquete.
        none(
            &facts(System::Linux, "/home/ana/bin/godremote-0.16"),
            Obstacle::Renamed,
        );
        none(
            &facts(System::Linux, &format!("/usr/local/bin/{ID}")),
            Obstacle::Renamed,
        );
        none(
            &facts(System::Linux, "/opt/godremote (deleted)"),
            Obstacle::Renamed,
        );
        none(
            &facts(System::Windows, r"C:\GodRemote-0.16.exe"),
            Obstacle::Renamed,
        );
        none(
            &facts(System::Mac, "/Users/ana/godremote-viejo"),
            Obstacle::Renamed,
        );
    }

    #[test]
    fn where_macos_will_not_let_it_the_user_does_it() {
        let app = |folder: &str| format!("{folder}/GodRemote.app/Contents/MacOS/{PROGRAM}");
        let by_hand = |facts: &Facts, why: ByHand| {
            assert!(
                matches!(classify(facts), Support::ByHand(Origin::Bundle(_), found) if found == why),
                "{facts:?}"
            );
        };
        by_hand(
            &facts(
                System::Mac,
                &app("/private/var/folders/xx/T/AppTranslocation/1234-ABCD/d"),
            ),
            ByHand::Translocated,
        );
        by_hand(
            &facts(System::Mac, &app("/Volumes/GodRemote")),
            ByHand::Volume,
        );
        by_hand(
            &Facts {
                writable: false,
                ..facts(System::Mac, &app("/Applications"))
            },
            ByHand::ReadOnly,
        );
    }

    #[test]
    fn each_origin_asks_for_its_package() {
        let wanted = |origin: Origin| {
            let wanted = origin.wanted();
            assert_eq!(wanted.edition, EDITION);
            (wanted.system, wanted.kind)
        };
        assert_eq!(wanted(Origin::Installer), ("windows-x64", Kind::Installer));
        assert_eq!(
            wanted(Origin::Portable(System::Windows)),
            ("windows-x64", Kind::Zip)
        );
        assert_eq!(
            wanted(Origin::Portable(System::Linux)),
            ("linux-x64", Kind::TarGz)
        );
        assert_eq!(
            wanted(Origin::Portable(System::Mac)),
            ("macos-universal", Kind::TarGz)
        );
        assert_eq!(wanted(Origin::Deb), ("linux-x64", Kind::Deb));
        assert_eq!(
            wanted(Origin::Bundle("/x.app".into())),
            ("macos-universal", Kind::Dmg)
        );
    }

    /// Los nombres de aquí son los que ponen el empaquetado y el instalador:
    /// si allí cambian, que se note.
    #[test]
    fn the_names_are_those_of_the_packages() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let read = |name: &str| {
            std::fs::read_to_string(root.join("empaquetado").join(name))
                .or_else(|_| std::fs::read_to_string(root.join("../empaquetado").join(name)))
                .unwrap_or_else(|e| panic!("empaquetado/{name}: {e}"))
        };
        let script = read("empaquetar.sh");
        assert!(
            script.contains(&format!("|{PROGRAM}|{ID}|")),
            "{PROGRAM} {ID}"
        );
        for file in [
            "$visible-linux-x64.tar.gz",
            "$visible-macos-universal.tar.gz",
            "$visible-macos-universal.dmg",
            "$visible-windows-x64.zip",
            "$visible-windows-x64-instalador",
            "$deb/usr/bin/$id",
            "$app/Contents/MacOS/$visible",
        ] {
            assert!(script.contains(file), "falta {file} en empaquetar.sh");
        }
        let installer = read("windows/instalador.iss");
        assert!(installer.contains("AppId=GodRemote.{#Identificador}"));
        assert_eq!(crate::running::name(), format!("GodRemote.{ID}"));
    }

    #[test]
    fn a_build_folder_is_recognised_and_writing_is_tried() {
        // Esta prueba corre desde la carpeta de cargo.
        let me = std::env::current_exe().unwrap();
        assert!(is_cargo_folder(me.parent().unwrap()), "{}", me.display());
        assert_eq!(
            detect(Some(&me), true),
            if System::CURRENT.is_some() {
                Support::None(Obstacle::OwnBuild)
            } else {
                Support::None(Obstacle::System)
            }
        );
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_cargo_folder(dir.path()));
        assert!(is_writable(dir.path()));
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "no deja nada detrás"
        );
        assert!(!is_writable(&dir.path().join("no-existe")));
        // Una carpeta normal con el ejecutable dentro.
        if System::CURRENT.is_some() {
            let program = dir.path().join(if cfg!(windows) {
                format!("{PROGRAM}.exe")
            } else {
                PROGRAM.to_string()
            });
            std::fs::write(&program, b"x").unwrap();
            assert!(matches!(
                detect(Some(&program), true),
                Support::Full(Origin::Portable(_))
            ));
            assert_eq!(
                detect(Some(&program), false),
                Support::None(Obstacle::NoKey)
            );
        }
    }

    #[test]
    fn what_cargo_installs_is_an_own_build() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let list = root.path().join(".crates.toml");
        // Un paquete de los publicados, en la misma carpeta que otras cosas
        // que sí ha instalado cargo.
        std::fs::write(&list, "[v1]\n\"ripgrep 14.1.1 (registry)\" = [\"rg\"]\n").unwrap();
        assert!(!is_cargo_folder(&bin));
        let own = format!("[v1]\n\"godremote 0.16.0 (path)\" = [\"{PROGRAM}\"]\n");
        std::fs::write(&list, own).unwrap();
        assert!(is_cargo_folder(&bin));
    }
}
