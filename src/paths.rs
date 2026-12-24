//! Rutas de configuración de la aplicación.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Directorio de datos. Se puede forzar con la variable `GODREMOTE_HOME`.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("GODREMOTE_HOME") {
        return PathBuf::from(dir);
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("godremote")
}

pub fn sessions_file() -> PathBuf {
    data_dir().join("sessions.json")
}

pub fn vault_file() -> PathBuf {
    data_dir().join("vault.json")
}

/// Carpeta donde GodRemote guarda las claves que genera.
pub fn keys_dir() -> PathBuf {
    data_dir().join("keys")
}

/// Huellas de certificados TLS aceptados (RDP).
pub fn tls_known_hosts_file() -> PathBuf {
    data_dir().join("tls_known_hosts.json")
}

/// Carpeta con los temas del usuario.
pub fn themes_dir() -> PathBuf {
    data_dir().join("themes")
}

/// Pestañas abiertas al cerrar la aplicación (para reabrirlas).
pub fn state_file() -> PathBuf {
    data_dir().join("state.json")
}

/// Última consulta de versiones publicadas (para el aviso de versión nueva).
pub fn update_file() -> PathBuf {
    data_dir().join("version.json")
}

/// Versiones nuevas descargadas, y cómo va la actualización de cada copia de
/// GodRemote (véase `crate::updater`).
pub fn updates_dir() -> PathBuf {
    data_dir().join("actualizaciones")
}

/// El ejecutable de GodRemote que está en marcha. Se mira una sola vez
/// (`main` lo hace nada más empezar) y se recuerda: cuando GodRemote se
/// actualiza, el fichero cambia con el programa abierto, y desde entonces
/// `std::env::current_exe` da otra cosa (en Linux, la ruta acabada en
/// « (deleted)»; en Windows, el nombre con el que se ha apartado).
pub fn program() -> std::io::Result<PathBuf> {
    static PROGRAM: OnceLock<Option<PathBuf>> = OnceLock::new();
    PROGRAM
        .get_or_init(|| {
            let program = std::env::current_exe().ok()?;
            // (En macOS puede llegar por un enlace. En Windows no se
            // resuelve: `canonicalize` da rutas que pocos entienden.)
            #[cfg(target_os = "macos")]
            let program = program.canonicalize().unwrap_or(program);
            Some(program)
        })
        .clone()
        // (Sin guardar, el error de ahora: es lo que hay que contar.)
        .map_or_else(std::env::current_exe, Ok)
}

/// Copias locales de los ficheros remotos que se están editando.
pub fn edit_dir() -> PathBuf {
    data_dir().join("edit")
}

/// Crea la carpeta de una de esas copias, cerrada a los demás usuarios de este
/// equipo: el fichero del servidor puede no ser para todos, y su copia nace
/// con los permisos de cualquier fichero.
pub fn create_edit_dir(dir: &Path) -> std::io::Result<()> {
    // (La de todas pudo dejarla abierta una versión anterior.)
    let all = edit_dir();
    if dir.starts_with(&all) {
        create_private_dir(&all)?;
    }
    create_private_dir(dir)
}

/// Crea una carpeta, y las que falten por encima, en la que en Unix solo entra
/// el usuario; si ya estaba, la cierra. (En Windows ya lo están las de su
/// carpeta personal.)
fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        builder.mode(0o700).create(dir)?;
        // (En un disco sin permisos, como el de una memoria USB, no se puede,
        // y no es motivo para no editar.)
        let _ = std::fs::set_permissions(dir, PermissionsExt::from_mode(0o700));
    }
    #[cfg(not(unix))]
    builder.create(dir)?;
    Ok(())
}

/// Registros de las sesiones de terminal.
pub fn logs_dir() -> PathBuf {
    data_dir().join("logs")
}

/// Preferencias (tema elegido…).
pub fn settings_file() -> PathBuf {
    data_dir().join("settings.json")
}

/// Macros de terminal.
pub fn macros_file() -> PathBuf {
    data_dir().join("macros.json")
}

/// Túneles del gestor de túneles.
pub fn tunnels_file() -> PathBuf {
    data_dir().join("tunnels.json")
}

/// Ficheros del servidor que se vigilan (véase `crate::sftp::watch`).
pub fn watched_file() -> PathBuf {
    data_dir().join("vigilados.json")
}

/// El último día que salió la felicitación de estas fiestas (véase
/// `crate::greeting`).
pub fn greeting_file() -> PathBuf {
    data_dir().join("felicitacion.json")
}

/// Copias de los ficheros vigilados, para enseñar qué ha cambiado.
pub fn watched_dir() -> PathBuf {
    data_dir().join("vigilados")
}

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// Fichero `known_hosts` (el de OpenSSH; `GODREMOTE_KNOWN_HOSTS` lo cambia).
pub fn known_hosts_file() -> PathBuf {
    if let Some(p) = std::env::var_os("GODREMOTE_KNOWN_HOSTS") {
        return PathBuf::from(p);
    }
    home_dir().join(".ssh").join("known_hosts")
}

/// Escribe un fichero de forma atómica y, en Unix, solo legible por el usuario.
///
/// Uno que no se haya podido leer no se pisa: antes se aparta (véase
/// [`crate::damaged`]).
pub fn write_private(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp)?;
    let written = file.write_all(data).and_then(|()| file.sync_all());
    drop(file);
    let written = written
        .and_then(|()| crate::damaged::make_way(path))
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        // Lleva dentro lo que se iba a guardar, y nadie más lo recogería.
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Expande un `~/` inicial al directorio personal.
pub fn expand_tilde(path: &str) -> PathBuf {
    let path = path.trim();
    if path == "~" {
        return home_dir();
    }
    if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        return home_dir().join(rest);
    }
    PathBuf::from(path)
}

/// Abre un fichero o una carpeta con la aplicación que el sistema tenga
/// asociada (el explorador de archivos, el editor de texto…).
pub fn open_with_system(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    return open_associated(path);
    #[cfg(not(windows))]
    launch(
        if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        },
        &[],
        path,
    )
}

/// Como un doble clic. Sin `cmd /C start`: para él, «&», «^» o «%» en el
/// nombre de un fichero (que puede venir de un servidor) serían parte de una
/// orden.
#[cfg(windows)]
fn open_associated(path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    // (Si no está, Windows lo diría con una ventana suya.)
    std::fs::metadata(path)?;
    // Una carpeta, con la barra detrás: sin ella podría abrir un programa que
    // se llame igual.
    let path = if path.is_dir() {
        path.join("")
    } else {
        path.to_path_buf()
    };
    let file: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let nothing = std::ptr::null();
    // SAFETY: la ruta acaba en nulo y vive durante la llamada; lo demás puede
    // ser nulo.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            nothing,
            file.as_ptr(),
            nothing,
            nothing,
            SW_SHOWNORMAL,
        )
    };
    // (Hasta 32 es un error.)
    if result as usize > 32 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Lanza un programa con un fichero, sin esperar a que acabe.
fn launch(program: &str, arguments: &[&str], path: &Path) -> std::io::Result<()> {
    std::process::Command::new(program)
        .args(arguments)
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
}

/// Abre una dirección web con el navegador del sistema. La dirección sale
/// de lo que el servidor escribe en el terminal, así que solo se admiten
/// http, https y ftp, y nunca pasa por un intérprete de órdenes.
pub fn open_url(url: &str) -> std::io::Result<()> {
    if !crate::highlight::is_safe_url(url) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            crate::i18n::tr("solo se abren direcciones http, https o ftp"),
        ));
    }
    let mut command = if cfg!(windows) {
        // Sin `cmd /C start`: para él, «&» o «^» en la dirección serían
        // parte de una orden.
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler").arg(url);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    // Se espera a que acabe, aparte: si no, en Unix cada enlace abierto
    // dejaría un proceso terminado sin recoger hasta cerrar la aplicación.
    let _ = std::thread::Builder::new().spawn(move || child.wait());
    Ok(())
}

/// Abre un fichero con el editor indicado en los ajustes (una orden como
/// `code -w` o la ruta de un programa) o, si no hay, con el del sistema.
pub fn open_in_editor(editor: &str, path: &Path) -> std::io::Result<()> {
    let editor = editor.trim();
    if editor.is_empty() {
        return match text_editor(std::env::consts::OS, path, associated_program) {
            Some((program, arguments)) => launch(program, arguments, path),
            None => open_with_system(path),
        };
    }
    // Una ruta con espacios (C:\Program Files\…) es el programa entero;
    // si no existe como fichero, se separan programa y argumentos.
    if Path::new(editor).is_file() {
        return launch(editor, &[], path);
    }
    let parts: Vec<&str> = editor.split_whitespace().collect();
    launch(parts[0], &parts[1..], path)
}

/// Lo que Windows ejecuta, instala o aplica con un doble clic. Los guiones
/// (`sh`, `py`…) dependen de lo que haya instalado: Git o Python para Windows
/// los asocian a su intérprete.
const RUNS_ON_WINDOWS: &[&str] = &[
    // Programas, instaladores y accesos directos.
    "exe",
    "com",
    "scr",
    "pif",
    "cpl",
    "msi",
    "msp",
    "mst",
    "msu",
    "msix",
    "msixbundle",
    "appx",
    "appxbundle",
    "appinstaller",
    "application",
    "appref-ms",
    "gadget",
    "xbap",
    "xll",
    "jar",
    "jnlp",
    "lnk",
    "url",
    "website",
    "scf",
    "library-ms",
    "search-ms",
    "searchconnector-ms",
    // Guiones.
    "bat",
    "cmd",
    "ps1",
    "ps1xml",
    "ps2",
    "psc1",
    "psm1",
    "psd1",
    "js",
    "jse",
    "mjs",
    "cjs",
    "vb",
    "vbs",
    "vbe",
    "ws",
    "wsc",
    "wsf",
    "wsh",
    "sct",
    "hta",
    "py",
    "pyc",
    "pyo",
    "pyw",
    "pyz",
    "pyzw",
    "pl",
    "rb",
    "rbw",
    "php",
    "lua",
    "tcl",
    "sh",
    "bash",
    "zsh",
    "ksh",
    "csh",
    "fish",
    "ahk",
    "au3",
    // Ajustes del sistema y ayudas que llevan órdenes dentro.
    "reg",
    "inf",
    "msc",
    "job",
    "chm",
    "hlp",
    "theme",
    "themepack",
    "deskthemepack",
    "diagcab",
    "diagcfg",
    "diagpkg",
    "settingcontent-ms",
    "rdp",
    "wsb",
];

/// Lo mismo en macOS. (Un guion suelto no: la copia no se puede ejecutar.)
const RUNS_ON_MACOS: &[&str] = &[
    "command", "tool", "terminal", "jar", "jnlp", "webloc", "inetloc", "fileloc", "url",
];

/// Editores conocidos: con uno de estos asociado, abrir un guion es editarlo.
const EDITORS: &[&str] = &[
    "akelpad",
    "atom",
    "brackets",
    "clion64",
    "code",
    "code - insiders",
    "cursor",
    "devenv",
    "editplus",
    "emacs",
    "emacsclientw",
    "emeditor",
    "geany",
    "goland64",
    "gvim",
    "idea64",
    "kate",
    "lite-xl",
    "notepad",
    "notepad++",
    "notepad2",
    "notepad3",
    "notepad4",
    "nvim-qt",
    "phpstorm64",
    "powershell_ise",
    "pspad",
    "pycharm64",
    "rider64",
    "rubymine64",
    "runemacs",
    "rustrover64",
    "scite",
    "sublime_text",
    "textpad",
    "uedit32",
    "uedit64",
    "vscodium",
    "webstorm64",
    "windsurf",
    "wordpad",
    "zed",
];

/// Con qué se edita un fichero cuando en los ajustes no hay ningún editor;
/// `None`, con lo que el sistema le tenga asociado.
///
/// Abrirlo así es un doble clic, y un guion no se editaría: se ejecutaría en
/// este equipo, y estos ficheros vienen de un servidor. `associated` dice qué
/// programa abre un tipo de fichero en Windows.
fn text_editor(
    os: &str,
    path: &Path,
    associated: impl FnOnce(&str) -> Option<PathBuf>,
) -> Option<(&'static str, &'static [&'static str])> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    // (Windows no cuenta los puntos ni los espacios del final.)
    let (_, kind) = name.trim_end_matches(['.', ' ']).rsplit_once('.')?;
    match os {
        "windows" => {
            // (En PATHEXT se apuntan los intérpretes que se van instalando.)
            let runs = RUNS_ON_WINDOWS.contains(&kind)
                || std::env::var("PATHEXT").is_ok_and(|all| {
                    all.split(';')
                        .any(|e| e.trim().trim_start_matches('.').eq_ignore_ascii_case(kind))
                });
            let edits = |program: PathBuf| {
                let stem = program
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_lowercase());
                stem.is_some_and(|s| EDITORS.contains(&s.as_str()))
            };
            (runs && !associated(kind).is_some_and(edits)).then_some(("notepad", &[][..]))
        }
        // (`-t` es el editor de texto que tenga puesto el usuario.)
        "macos" => RUNS_ON_MACOS
            .contains(&kind)
            .then_some(("open", &["-t"][..])),
        _ => None,
    }
}

/// El programa con el que Windows abre un tipo de fichero.
#[cfg(windows)]
fn associated_program(kind: &str) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;
    use windows_sys::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW};
    let kind: Vec<u16> = format!(".{kind}\0").encode_utf16().collect();
    let mut program = [0u16; 1024];
    let mut length = program.len() as u32;
    // SAFETY: el tipo acaba en nulo, `length` es lo que cabe en `program` y
    // todo vive durante la llamada.
    let result = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_EXECUTABLE,
            kind.as_ptr(),
            std::ptr::null(),
            program.as_mut_ptr(),
            &mut length,
        )
    };
    let end = program.iter().position(|c| *c == 0)?;
    (result == 0).then(|| std::ffi::OsString::from_wide(&program[..end]).into())
}

#[cfg(not(windows))]
fn associated_program(_kind: &str) -> Option<PathBuf> {
    None
}

/// El nombre que se le da en este equipo a la copia de un fichero del
/// servidor, que es quien lo pone: no puede salirse de su carpeta ni, en
/// Windows, llevar lo que ahí no puede llevar un nombre.
pub fn local_name(remote: &str) -> String {
    clean_name(remote, cfg!(windows))
}

fn clean_name(remote: &str, windows: bool) -> String {
    let clean = |c: char| match c {
        '/' | '\\' | ':' => '_',
        '<' | '>' | '"' | '|' | '?' | '*' | '\0'..='\x1f' if windows => '_',
        c => c,
    };
    let mut name: String = remote.chars().map(clean).collect();
    if windows {
        // (Los quitaría él al crearlo, y se llamaría de otra manera.)
        name.truncate(name.trim_end_matches(['.', ' ']).len());
    }
    if name.trim_matches('.').is_empty() {
        name = "fichero".into();
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_script_is_edited_and_never_run() {
        let notepad = Some(("notepad", &[][..]));
        let with = |os: &str, name: &str, program: Option<&str>| {
            text_editor(os, &Path::new("carpeta").join(name), |_| {
                program.map(PathBuf::from)
            })
        };
        // Sin nada asociado, con su intérprete o cuando se abre él mismo.
        for name in [
            "x.sh",
            "X.BAT",
            "a.js",
            "copia.tar.py",
            "tarea.ps1",
            "x.bat. .",
        ] {
            for program in [None, Some("C:/Python/python.exe"), Some("%1")] {
                assert_eq!(
                    with("windows", name, program),
                    notepad,
                    "{name} {program:?}"
                );
            }
        }
        // Con un editor asociado, con ese.
        for program in ["C:/VS Code/Code.exe", "notepad++.exe"] {
            assert_eq!(with("windows", "tarea.py", Some(program)), None);
        }
        // Lo que no se ejecuta, con lo que tenga el sistema.
        for name in [
            "notas.txt",
            "foto.png",
            "nginx.conf",
            "Dockerfile",
            ".bashrc",
        ] {
            assert_eq!(with("windows", name, None), None, "{name}");
            assert_eq!(with("macos", name, None), None, "{name}");
        }
        assert_eq!(
            with("macos", "abre.command", None),
            Some(("open", &["-t"][..]))
        );
        assert_eq!(with("linux", "x.sh", None), None);
    }

    #[test]
    fn the_name_of_a_copy_is_one_this_system_admits() {
        for (remote, unix, windows) in [
            ("notas.txt", "notas.txt", "notas.txt"),
            ("Q&A 100%.md", "Q&A 100%.md", "Q&A 100%.md"),
            ("../../a:b\\c", ".._.._a_b_c", ".._.._a_b_c"),
            ("¿qué?*\n.log", "¿qué?*\n.log", "¿qué___.log"),
            ("x.bat. .", "x.bat. .", "x.bat"),
            ("..", "fichero", "fichero"),
            ("", "fichero", "fichero"),
            (" ", " ", "fichero"),
        ] {
            assert_eq!(clean_name(remote, false), unix, "{remote:?}");
            assert_eq!(clean_name(remote, true), windows, "{remote:?}");
        }
    }

    /// En un Windows de verdad: un «&» en el nombre es parte del nombre, y no
    /// una orden detrás de otra.
    #[cfg(windows)]
    #[test]
    fn the_name_of_a_file_is_not_a_command() {
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("a&b^c.cmd");
        std::fs::write(&script, "@echo hecho> \"%~dp0marca.txt\"\r\n").unwrap();
        // (Editarlo no lo ejecutaría.)
        let editor = text_editor("windows", &script, associated_program);
        assert_eq!(editor, Some(("notepad", &[][..])));
        open_with_system(&script).unwrap();
        let until = Instant::now() + Duration::from_secs(30);
        while !dir.path().join("marca.txt").exists() {
            assert!(Instant::now() < until, "no se ha abierto");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(open_with_system(&dir.path().join("no está")).is_err());
    }

    /// El temporal lleva dentro lo que se iba a guardar (los equipos, el baúl
    /// cifrado): si al final no se puede, no se queda por ahí.
    #[test]
    fn a_failed_write_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        // El sitio lo ocupa una carpeta: no se le puede cambiar el nombre a un
        // fichero para que caiga ahí.
        let place = dir.path().join("equipos.json");
        std::fs::create_dir(&place).unwrap();
        assert!(write_private(&place, b"datos").is_err());
        assert!(!dir.path().join("equipos.tmp").exists());
        assert!(place.is_dir());
        // Y cuando se puede, tampoco queda.
        let file = dir.path().join("otro.json");
        write_private(&file, b"datos").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"datos");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
