//! Registrar GodRemote como el programa que abre los enlaces `ssh://`,
//! `sftp://`, `rdp://`, `vnc://` y `telnet://`, solo para el usuario y sin
//! permisos de administrador, y deshacerlo.
//!
//! - Linux (y demás sistemas con freedesktop): `xdg-mime default`, con el
//!   `.desktop` del paquete si GodRemote está instalado con él o, si no
//!   (el `.tar.gz`, una compilación propia), con uno de usuario que se
//!   escribe antes en `~/.local/share/applications`.
//! - Windows: `HKCU\Software\Classes\<esquema>`.
//! - macOS: no está disponible (la librería de ventanas no entrega el
//!   evento con el que el sistema pasa los enlaces a una aplicación).
//!
//! En los tres, el sistema llama a `godremote --enlace <URL>` (véase
//! [`super::LINK_FLAG`]).

use crate::i18n::tr;
use crate::trf;

/// Esquemas que se registran.
pub const SCHEMES: [&str; 5] = ["ssh", "sftp", "rdp", "vnc", "telnet"];

/// ¿Se pueden registrar los enlaces en este sistema?
pub const AVAILABLE: bool = cfg!(any(windows, all(unix, not(target_os = "macos"))));

/// Quién abre ahora cada esquema.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// Los que abre esta copia de GodRemote.
    pub ours: Vec<&'static str>,
    /// Los que abre otro programa, o ninguno.
    pub others: Vec<&'static str>,
    /// Algo más que decir (por ejemplo, que el sistema tiene elegido otro).
    pub note: Option<String>,
}

impl Status {
    /// Resumen para el usuario.
    pub fn summary(&self) -> String {
        let list = |schemes: &[&str]| {
            schemes
                .iter()
                .map(|s| format!("{s}://"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut text = if self.others.is_empty() {
            tr("GodRemote abre ahora los enlaces ssh://, sftp://, rdp://, vnc:// y telnet://.")
                .to_string()
        } else if self.ours.is_empty() {
            tr("Ahora no los abre GodRemote.").to_string()
        } else {
            trf!(
                "GodRemote abre ahora los enlaces {suyos}; los demás ({otros}) los abre otro \
                 programa, o ninguno.",
                suyos = list(&self.ours),
                otros = list(&self.others)
            )
        };
        if let Some(note) = &self.note {
            text.push(' ');
            text.push_str(note);
        }
        text
    }
}

/// Registra GodRemote para los cinco esquemas. Devuelve el mensaje para el
/// usuario.
pub fn register() -> Result<String, String> {
    platform::register()?;
    let status = platform::status();
    if status.others.is_empty() {
        Ok(
            tr("Listo: GodRemote abrirá los enlaces ssh://, sftp://, rdp://, vnc:// y telnet://.")
                .into(),
        )
    } else {
        Err(status.summary())
    }
}

/// Deja de usar GodRemote para esos enlaces (solo lo que apunte a esta
/// copia; lo de otros programas no se toca).
pub fn unregister() -> Result<String, String> {
    platform::unregister()?;
    let status = platform::status();
    if status.ours.is_empty() {
        Ok(
            tr("GodRemote ya no abre los enlaces ssh://, sftp://, rdp://, vnc:// ni telnet://.")
                .into(),
        )
    } else {
        Err(status.summary())
    }
}

/// Quién abre ahora cada esquema.
pub fn status() -> Status {
    platform::status()
}

/// Nombre con el que se presenta esta edición en las listas del sistema.
#[cfg(all(unix, not(target_os = "macos")))]
fn display_name() -> &'static str {
    if crate::HAS_EMBEDDED_RDP {
        "GodRemote"
    } else {
        "GodRemote SSH reforzado"
    }
}

// --- Linux y demás sistemas freedesktop ---------------------------------------

/// Un argumento de `Exec=` de un `.desktop`. Sin caracteres especiales va tal
/// cual (el `xdg-open` genérico no entiende las comillas); si no, entre
/// comillas dobles con `\` delante de `"`, `` ` ``, `$` y `\`, y luego, como
/// todo texto de un `.desktop`, cada `\` escrita `\\`. `%` se escribe `%%`.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn exec_argument(text: &str) -> Option<String> {
    if text.is_empty() || text.chars().any(char::is_control) {
        return None;
    }
    let plain = text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+' | ','));
    if plain {
        return Some(text.to_string());
    }
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(c);
            }
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out.push('"');
    Some(out)
}

/// Marca de los `.desktop` que escribe GodRemote (solo esos se borran).
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
const DESKTOP_MARK: &str = "X-GodRemote-Enlaces=true";

/// El `.desktop` de usuario que abre los enlaces con `program`.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn desktop_entry(program: &std::path::Path, name: &str) -> Option<String> {
    let exec = exec_argument(program.to_str()?)?;
    let mimes: String = SCHEMES
        .iter()
        .map(|s| format!("x-scheme-handler/{s};"))
        .collect();
    Some(format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec={exec} {flag} %u\nTerminal=false\n\
         NoDisplay=true\nMimeType={mimes}\nStartupWMClass=godremote\n{DESKTOP_MARK}\n",
        flag = super::LINK_FLAG
    ))
}

/// `mimeapps.list` sin los `.desktop` de `ids` como programa de los
/// esquemas; `None` si no había nada que quitar.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn without_handlers(text: &str, ids: &[String]) -> Option<String> {
    let keys: Vec<String> = SCHEMES
        .iter()
        .map(|s| format!("x-scheme-handler/{s}"))
        .collect();
    let mut changed = false;
    let mut in_lists = false;
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_lists = matches!(trimmed, "[Default Applications]" | "[Added Associations]");
        } else if in_lists
            && let Some((key, value)) = line.split_once('=')
            && keys.iter().any(|k| k == key.trim())
        {
            let all: Vec<&str> = value
                .split(';')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .collect();
            let kept: Vec<&str> = all
                .iter()
                .copied()
                .filter(|v| !ids.iter().any(|id| id == v))
                .collect();
            if kept.len() != all.len() {
                changed = true;
                if !kept.is_empty() {
                    out.push_str(&format!("{}={};\n", key.trim(), kept.join(";")));
                }
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    changed.then_some(out)
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use super::{DESKTOP_MARK, SCHEMES, Status};
    use crate::i18n::tr;
    use crate::trf;

    /// Carpeta de una variable XDG (si es una ruta absoluta) o la de fábrica.
    fn xdg_dir(variable: &str, default: &str) -> PathBuf {
        std::env::var_os(variable)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| crate::paths::home_dir().join(default))
    }

    fn applications_dir() -> PathBuf {
        xdg_dir("XDG_DATA_HOME", ".local/share").join("applications")
    }

    fn system_dirs() -> Vec<PathBuf> {
        let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
        let dirs = if dirs.trim().is_empty() {
            "/usr/local/share:/usr/share".to_string()
        } else {
            dirs
        };
        dirs.split(':')
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join("applications"))
            .collect()
    }

    /// Este programa y los `.desktop` que lo representan: el de usuario
    /// (que se escribe al registrar) y el del paquete, si es el instalado.
    struct Identity {
        program: PathBuf,
        own: String,
        packaged: Option<String>,
    }

    impl Identity {
        fn find() -> Result<Self, String> {
            let program = std::env::current_exe()
                .map_err(|e| trf!("No se sabe dónde está GodRemote: {error}", error = e))?;
            let stem: String = program
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("godremote")
                .to_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect();
            let file_name = program.file_name().and_then(|s| s.to_str()).unwrap_or("");
            // El del paquete (.deb): mismo nombre que el programa, declara
            // los esquemas y lo lanza por su nombre desde /usr.
            let packaged = format!("{stem}.desktop");
            let installed = program.starts_with("/usr/")
                && system_dirs().iter().any(|dir| {
                    std::fs::read_to_string(dir.join(&packaged)).is_ok_and(|text| {
                        text.contains("x-scheme-handler/ssh")
                            && text.lines().any(|line| {
                                line.strip_prefix("Exec=").is_some_and(|exec| {
                                    exec.split_whitespace().next() == Some(file_name)
                                })
                            })
                    })
                });
            Ok(Self {
                own: format!("{stem}-enlaces.desktop"),
                packaged: installed.then_some(packaged),
                program,
            })
        }

        fn ids(&self) -> Vec<String> {
            let mut ids = vec![self.own.clone()];
            ids.extend(self.packaged.clone());
            ids
        }
    }

    fn run(program: &str, args: &[&str]) -> Result<String, String> {
        let output = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    trf!(
                        "No se encuentra {programa} (paquete xdg-utils): sin él no se pueden \
                         registrar los enlaces",
                        programa = program
                    )
                } else {
                    trf!(
                        "No se pudo ejecutar {programa}: {error}",
                        programa = program,
                        error = e
                    )
                }
            })?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
        } else {
            Err(trf!(
                "{programa} ha fallado: {error}",
                programa = program,
                error = String::from_utf8_lossy(&output.stderr).trim().to_string()
            ))
        }
    }

    fn refresh_cache() {
        let _ = Command::new("update-desktop-database")
            .arg("-q")
            .arg(applications_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    pub fn register() -> Result<(), String> {
        let identity = Identity::find()?;
        let id = match &identity.packaged {
            Some(id) => id.clone(),
            None => {
                let entry = super::desktop_entry(&identity.program, super::display_name())
                    .ok_or_else(|| {
                        tr("La ruta de GodRemote tiene caracteres que no caben en un .desktop")
                            .to_string()
                    })?;
                let dir = applications_dir();
                let write = std::fs::create_dir_all(&dir)
                    .and_then(|()| std::fs::write(dir.join(&identity.own), entry));
                write.map_err(|e| {
                    trf!(
                        "No se pudo escribir {ruta}: {error}",
                        ruta = dir.join(&identity.own).display(),
                        error = e
                    )
                })?;
                refresh_cache();
                identity.own.clone()
            }
        };
        let mimes: Vec<String> = SCHEMES
            .iter()
            .map(|s| format!("x-scheme-handler/{s}"))
            .collect();
        let mut args = vec!["default", id.as_str()];
        args.extend(mimes.iter().map(String::as_str));
        run("xdg-mime", &args).map(|_| ())
    }

    /// Reescribe un fichero de texto sin cambiarle los permisos.
    fn rewrite(path: &Path, text: &str) -> std::io::Result<()> {
        let permissions = std::fs::metadata(path)?.permissions();
        let temporary = path.with_extension("godremote-tmp");
        std::fs::write(&temporary, text)?;
        std::fs::set_permissions(&temporary, permissions)?;
        std::fs::rename(&temporary, path)
    }

    pub fn unregister() -> Result<(), String> {
        let identity = Identity::find()?;
        let ids = identity.ids();
        for list in [
            xdg_dir("XDG_CONFIG_HOME", ".config").join("mimeapps.list"),
            applications_dir().join("mimeapps.list"),
        ] {
            let Ok(text) = std::fs::read_to_string(&list) else {
                continue;
            };
            if let Some(clean) = super::without_handlers(&text, &ids) {
                rewrite(&list, &clean).map_err(|e| {
                    trf!(
                        "No se pudo escribir {ruta}: {error}",
                        ruta = list.display(),
                        error = e
                    )
                })?;
            }
        }
        // El .desktop de usuario, solo si es uno de los que escribe GodRemote.
        let own = applications_dir().join(&identity.own);
        if std::fs::read_to_string(&own).is_ok_and(|text| text.contains(DESKTOP_MARK)) {
            let _ = std::fs::remove_file(&own);
            refresh_cache();
        }
        Ok(())
    }

    pub fn status() -> Status {
        let ids = Identity::find().map(|i| i.ids()).unwrap_or_default();
        let mut status = Status::default();
        for scheme in SCHEMES {
            let handler = run(
                "xdg-mime",
                &["query", "default", &format!("x-scheme-handler/{scheme}")],
            )
            .unwrap_or_default();
            if ids.contains(&handler) {
                status.ours.push(scheme);
            } else {
                status.others.push(scheme);
            }
        }
        status
    }
}

// --- Windows ------------------------------------------------------------------

/// Lo que se escribe en el registro para un esquema: (clave bajo
/// `HKEY_CURRENT_USER`, nombre del valor —`None` el predeterminado—, dato).
#[cfg(any(test, windows))]
fn registry_values(program: &str, scheme: &str) -> Vec<(String, Option<&'static str>, String)> {
    let key = format!(r"Software\Classes\{scheme}");
    vec![
        (
            key.clone(),
            None,
            format!("URL:{} (GodRemote)", scheme.to_ascii_uppercase()),
        ),
        (key.clone(), Some("URL Protocol"), String::new()),
        (
            format!(r"{key}\DefaultIcon"),
            None,
            format!("\"{program}\",0"),
        ),
        (
            format!(r"{key}\shell\open\command"),
            None,
            windows_command(program),
        ),
    ]
}

/// La orden con la que Windows abrirá un enlace: el programa y el enlace,
/// cada uno entre comillas, detrás de la marca de enlace.
#[cfg(any(test, windows))]
fn windows_command(program: &str) -> String {
    format!("\"{program}\" {} \"%1\"", super::LINK_FLAG)
}

/// ¿Es de esta copia de GodRemote la orden registrada?
#[cfg(any(test, windows))]
fn is_our_command(command: &str, program: &str) -> bool {
    command.trim().to_lowercase() == windows_command(program).to_lowercase()
}

#[cfg(windows)]
mod platform {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyW, RegDeleteTreeW,
        RegGetValueW, RegSetValueExW,
    };

    use super::{SCHEMES, Status};
    use crate::i18n::tr;
    use crate::trf;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    fn program() -> Result<String, String> {
        let program = std::env::current_exe()
            .map_err(|e| trf!("No se sabe dónde está GodRemote: {error}", error = e))?;
        program
            .to_str()
            .filter(|p| !p.contains('"'))
            .map(str::to_string)
            .ok_or_else(|| tr("La ruta de GodRemote no se puede escribir en el registro").into())
    }

    fn set(key: &str, name: Option<&str>, value: &str) -> Result<(), String> {
        let key_w = wide(key);
        let mut handle: HKEY = std::ptr::null_mut();
        // SAFETY: la clave acaba en nulo y vive durante la llamada; `handle`
        // es donde la función deja la clave abierta.
        let status = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, key_w.as_ptr(), &raw mut handle) };
        if status != ERROR_SUCCESS {
            return Err(trf!(
                "No se pudo escribir en el registro ({clave}): error {codigo}",
                clave = key,
                codigo = status
            ));
        }
        let name_w = name.map(wide);
        let data = wide(value);
        // SAFETY: `handle` está abierta; el nombre (o nulo, el valor
        // predeterminado) acaba en nulo, y `data` es un búfer válido de
        // `data.len() * 2` bytes con su nulo final, como pide REG_SZ.
        let status = unsafe {
            RegSetValueExW(
                handle,
                name_w.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            )
        };
        // SAFETY: `handle` la abrió RegCreateKeyW y no se vuelve a usar.
        unsafe { RegCloseKey(handle) };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(trf!(
                "No se pudo escribir en el registro ({clave}): error {codigo}",
                clave = key,
                codigo = status
            ))
        }
    }

    fn get(key: &str, name: Option<&str>) -> Option<String> {
        let key_w = wide(key);
        let name_w = name.map(wide);
        let mut buffer = vec![0u16; 2048];
        let mut size = (buffer.len() * 2) as u32;
        // SAFETY: las cadenas acaban en nulo; `buffer` y `size` describen un
        // búfer válido, y la función no escribe más de `size` bytes.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key_w.as_ptr(),
                name_w.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &raw mut size,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let len = (size as usize / 2).min(buffer.len());
        let text = String::from_utf16_lossy(&buffer[..len]);
        Some(text.trim_end_matches('\0').to_string())
    }

    fn command_key(scheme: &str) -> String {
        format!(r"Software\Classes\{scheme}\shell\open\command")
    }

    pub fn register() -> Result<(), String> {
        let program = program()?;
        for scheme in SCHEMES {
            for (key, name, value) in super::registry_values(&program, scheme) {
                set(&key, name, &value)?;
            }
        }
        Ok(())
    }

    pub fn unregister() -> Result<(), String> {
        let program = program()?;
        for scheme in SCHEMES {
            // Solo si es nuestro: el de otro programa se deja como está.
            let ours = get(&command_key(scheme), None)
                .is_some_and(|command| super::is_our_command(&command, &program));
            if ours {
                let key = wide(&format!(r"Software\Classes\{scheme}"));
                // SAFETY: la clave acaba en nulo y vive durante la llamada.
                let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
                if status != ERROR_SUCCESS {
                    return Err(trf!(
                        "No se pudo borrar del registro ({clave}): error {codigo}",
                        clave = format!(r"Software\Classes\{scheme}"),
                        codigo = status
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn status() -> Status {
        let program = program().unwrap_or_default();
        let mut status = Status::default();
        let mut chosen = vec![];
        for scheme in SCHEMES {
            let ours = get(&command_key(scheme), None)
                .is_some_and(|command| super::is_our_command(&command, &program));
            // Lo elegido en Configuración → Aplicaciones predeterminadas
            // manda sobre lo registrado.
            let choice = get(
                &format!(
                    r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\{scheme}\UserChoice"
                ),
                Some("ProgId"),
            );
            if choice
                .as_deref()
                .is_some_and(|id| !id.eq_ignore_ascii_case(scheme))
            {
                chosen.push(scheme);
                status.others.push(scheme);
            } else if ours {
                status.ours.push(scheme);
            } else {
                status.others.push(scheme);
            }
        }
        if !chosen.is_empty() {
            status.note = Some(trf!(
                "Windows tiene elegido otro programa para {esquemas}: cámbialo en Configuración \
                 (Aplicaciones, Aplicaciones predeterminadas).",
                esquemas = chosen
                    .iter()
                    .map(|s| format!("{s}://"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        status
    }
}

// --- Sin registro (macOS) -----------------------------------------------------

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
mod platform {
    use super::{SCHEMES, Status};
    use crate::i18n::tr;

    fn unavailable() -> String {
        tr("En este sistema GodRemote no puede recibir los enlaces: usa la línea de órdenes.")
            .into()
    }

    pub fn register() -> Result<(), String> {
        Err(unavailable())
    }

    pub fn unregister() -> Result<(), String> {
        Err(unavailable())
    }

    pub fn status() -> Status {
        Status {
            ours: vec![],
            others: SCHEMES.to_vec(),
            note: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entries_quote_the_program_path() {
        assert_eq!(
            exec_argument("/opt/GodRemote/GodRemote").as_deref(),
            Some("/opt/GodRemote/GodRemote")
        );
        assert_eq!(
            exec_argument("/home/ana/mis programas/godremote").as_deref(),
            Some("\"/home/ana/mis programas/godremote\"")
        );
        assert_eq!(
            exec_argument(r#"/x/a"b`c$d\e%f"#).as_deref(),
            Some(r#""/x/a\\"b\\`c\\$d\\\\e%%f""#)
        );
        assert_eq!(exec_argument("/x/a\nExec=calc"), None);
        assert_eq!(exec_argument(""), None);

        let entry = desktop_entry(std::path::Path::new("/opt/gr/godremote"), "GodRemote").unwrap();
        assert!(entry.starts_with("[Desktop Entry]\n"), "{entry}");
        assert!(
            entry.contains("\nExec=/opt/gr/godremote --enlace %u\n"),
            "{entry}"
        );
        assert!(entry.contains(
            "\nMimeType=x-scheme-handler/ssh;x-scheme-handler/sftp;x-scheme-handler/rdp;\
             x-scheme-handler/vnc;x-scheme-handler/telnet;\n"
        ));
        assert!(entry.contains("\nNoDisplay=true\n") && entry.contains(DESKTOP_MARK));
        assert!(desktop_entry(std::path::Path::new("/x/a\nb"), "GodRemote").is_none());
    }

    #[test]
    fn unregistering_removes_only_our_handlers() {
        let ids = vec![
            "godremote-enlaces.desktop".to_string(),
            "godremote.desktop".to_string(),
        ];
        let list = "[Default Applications]\n\
                    x-scheme-handler/ssh=godremote-enlaces.desktop\n\
                    x-scheme-handler/sftp=filezilla.desktop;godremote.desktop;\n\
                    x-scheme-handler/http=godremote.desktop\n\
                    text/plain=gedit.desktop\n\
                    \n\
                    [Added Associations]\n\
                    x-scheme-handler/vnc=remmina.desktop;godremote-enlaces.desktop;\n\
                    \n\
                    [Removed Associations]\n\
                    x-scheme-handler/rdp=godremote.desktop;\n";
        let clean = without_handlers(list, &ids).unwrap();
        assert_eq!(
            clean,
            "[Default Applications]\n\
             x-scheme-handler/sftp=filezilla.desktop;\n\
             x-scheme-handler/http=godremote.desktop\n\
             text/plain=gedit.desktop\n\
             \n\
             [Added Associations]\n\
             x-scheme-handler/vnc=remmina.desktop;\n\
             \n\
             [Removed Associations]\n\
             x-scheme-handler/rdp=godremote.desktop;\n"
        );
        // Sin nada nuestro, no se reescribe.
        assert_eq!(without_handlers(&clean, &ids), None);
        assert_eq!(without_handlers("", &ids), None);
    }

    #[test]
    fn windows_registry_entries() {
        let program = r"C:\Users\Ana\AppData\Local\Programs\GodRemote\GodRemote.exe";
        let values = registry_values(program, "ssh");
        assert_eq!(
            values,
            vec![
                (
                    r"Software\Classes\ssh".to_string(),
                    None,
                    "URL:SSH (GodRemote)".to_string()
                ),
                (
                    r"Software\Classes\ssh".to_string(),
                    Some("URL Protocol"),
                    String::new()
                ),
                (
                    r"Software\Classes\ssh\DefaultIcon".to_string(),
                    None,
                    format!("\"{program}\",0")
                ),
                (
                    r"Software\Classes\ssh\shell\open\command".to_string(),
                    None,
                    format!("\"{program}\" --enlace \"%1\"")
                ),
            ]
        );
        // Todo por usuario, nada fuera de HKCU\Software\Classes.
        for scheme in SCHEMES {
            for (key, _, _) in registry_values(program, scheme) {
                assert!(
                    key.starts_with(&format!(r"Software\Classes\{scheme}")),
                    "{key}"
                );
            }
        }
        let command = windows_command(program);
        assert!(is_our_command(&command, program));
        assert!(is_our_command(&command.to_uppercase(), program));
        assert!(!is_our_command(r#""C:\Putty\putty.exe" "%1""#, program));
        assert!(!is_our_command(&format!("\"{program}\" \"%1\""), program));
    }

    #[test]
    fn the_summary_says_who_opens_what() {
        let all = Status {
            ours: SCHEMES.to_vec(),
            ..Default::default()
        };
        assert!(all.summary().starts_with("GodRemote abre ahora"));
        let none = Status {
            others: SCHEMES.to_vec(),
            ..Default::default()
        };
        assert_eq!(none.summary(), "Ahora no los abre GodRemote.");
        let some = Status {
            ours: vec!["ssh", "sftp"],
            others: vec!["rdp", "vnc", "telnet"],
            note: Some("Nota.".into()),
        };
        let text = some.summary();
        assert!(text.contains("ssh://, sftp://") && text.contains("rdp://, vnc://, telnet://"));
        assert!(text.ends_with(" Nota."), "{text}");
    }
}
