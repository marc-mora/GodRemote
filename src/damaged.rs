//! Los ficheros de datos que no se entienden: ninguno se pisa.
//!
//! Si `sessions.json`, `settings.json` o cualquier otro no se puede leer (está
//! dañado, a medias, o lo ha escrito una versión más nueva), GodRemote abre sin
//! lo que tiene dentro. El peligro viene después: lo primero que se guardara se
//! escribiría encima. Por eso, quien carga un fichero para trabajar con él lo
//! hace con [`read`] u [`open`], que apuntan los que no se han entendido; y
//! [`crate::paths::write_private`], por donde pasa todo lo que se guarda, los
//! aparta con otro nombre antes de escribir ([`make_way`]).
//!
//! Hasta entonces el fichero se queda como está. Así vuelve a valer si solo era
//! un fallo pasajero, o si se vuelve a la versión que lo escribió, y la
//! sincronización sigue viendo que no se puede leer. Cuando se aparta, tampoco
//! toma por borrado lo que falta: lo sabe por las copias que hay ([`copies`]).
//!
//! El baúl no entra aquí: no se crea ninguno mientras haya un `vault.json`, se
//! entienda o no (véase [`crate::vault::Vault::create`]).

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use anyhow::Result;

use crate::trf;

/// Lo que llevan en el nombre los ficheros apartados, antes de la fecha.
const MARK: &str = ".danado-";

/// Lo que hay que contarle al usuario, una vez.
#[derive(Debug, Clone, PartialEq, Eq)]
enum News {
    /// No se ha podido leer: se ha empezado sin él.
    Unread { error: String },
    /// Se ha leído, menos estos elementos.
    Partly { left: usize },
    /// Se ha apartado con este nombre, para poder escribir.
    SetAside { copy: String },
}

struct Registry {
    /// Los que no se han entendido (enteros o en parte) y siguen en su sitio.
    unread: BTreeSet<PathBuf>,
    news: Vec<(PathBuf, News)>,
}

fn registry() -> MutexGuard<'static, Registry> {
    static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
        unread: BTreeSet::new(),
        news: Vec::new(),
    });
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Lee un fichero de datos para trabajar con él. Si no se entiende, lo que haya
/// en memoria no sale de él: antes de escribir encima se apartará.
///
/// Solo para lo que luego se guarda. Quien lo lee para otra cosa (la
/// sincronización, la línea de órdenes) no pasa por aquí: que él lo entienda no
/// quiere decir que la aplicación lo tenga cargado.
pub fn read<T>(path: &Path, load: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    read_partly(path, |path| Ok((load(path)?, 0)))
}

/// Como [`read`], para los ficheros que se leen aunque algún elemento no se
/// entienda: `load` dice cuántos se ha dejado fuera.
pub fn read_partly<T>(path: &Path, load: impl FnOnce(&Path) -> Result<(T, usize)>) -> Result<T> {
    let (loaded, news) = match load(path) {
        Ok((value, 0)) => (Ok(value), None),
        Ok((value, left)) => (Ok(value), Some(News::Partly { left })),
        Err(e) => {
            let error = format!("{e:#}");
            (Err(e), Some(News::Unread { error }))
        }
    };
    let mut registry = registry();
    // Lo que se hubiera dicho antes de él, y nadie ha visto aún, ya no vale.
    registry
        .news
        .retain(|(of, news)| of != path || matches!(news, News::SetAside { .. }));
    match news {
        None => {
            registry.unread.remove(path);
        }
        Some(news) => {
            registry.unread.insert(path.to_path_buf());
            registry.news.push((path.to_path_buf(), news));
        }
    }
    loaded
}

/// Cuántos elementos tiene escritos una lista de un fichero, para saber si se
/// ha dejado alguno fuera al leerla. (Si hay algo que no es una lista, uno.)
pub fn written(list: Option<&serde_json::Value>) -> usize {
    match list {
        None | Some(serde_json::Value::Null) => 0,
        Some(serde_json::Value::Array(items)) => items.len(),
        Some(_) => 1,
    }
}

/// [`read`], empezando de cero si no se entiende.
pub fn open<T: Default>(path: &Path, load: impl FnOnce(&Path) -> Result<T>) -> T {
    read(path, load).unwrap_or_default()
}

/// `true` si no se ha podido leer (entero o en parte) y sigue en su sitio.
pub fn is_unread(path: &Path) -> bool {
    registry().unread.contains(path)
}

/// Deja el sitio libre para escribir `path`: si es de los que no se han
/// entendido, lo aparta. Con un error, no hay que escribir.
pub fn make_way(path: &Path) -> std::io::Result<()> {
    if !is_unread(path) {
        return Ok(());
    }
    set_aside(path)
}

/// Aparta `path` con un nombre que no tenga ningún otro fichero.
pub fn set_aside(path: &Path) -> std::io::Result<()> {
    let copy = match free_name(path).and_then(|copy| {
        std::fs::rename(path, &copy).inspect_err(|_| {
            let _ = std::fs::remove_file(&copy);
        })?;
        Ok(copy)
    }) {
        Ok(copy) => Some(copy),
        // Ya no está: no hay nada que apartar.
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => {
            return Err(std::io::Error::new(
                e.kind(),
                trf!(
                    "{fichero} no se pudo leer y no se ha podido apartar ({error}): no se ha \
                     escrito encima",
                    fichero = name_of(path),
                    error = e.to_string()
                ),
            ));
        }
    };
    let mut registry = registry();
    registry.unread.remove(path);
    if let Some(copy) = copy {
        // (Ya no hace falta decir además que no se pudo leer.)
        registry
            .news
            .retain(|(of, news)| of != path || matches!(news, News::SetAside { .. }));
        let copy = name_of(&copy);
        registry
            .news
            .push((path.to_path_buf(), News::SetAside { copy }));
    }
    Ok(())
}

/// Un nombre libre para apartar `path`, junto a él y con la hora:
/// `sessions.danado-20261224-130501.json`. Queda reservado con un fichero vacío:
/// así nadie más lo coge y nunca se pisa una copia anterior.
fn free_name(path: &Path) -> std::io::Result<PathBuf> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let now = chrono::Local::now().format("%Y%m%d-%H%M%S");
    for n in 1..1000 {
        let again = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let copy = path.with_file_name(format!("{stem}{MARK}{now}{again}{extension}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&copy)
        {
            Ok(_) => return Ok(copy),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// `true` si `path` es uno de los ficheros apartados.
pub fn is_copy(path: &Path) -> bool {
    original_of(&name_of(path)).is_some()
}

/// El nombre que tenía un fichero apartado: `sessions.json`.
pub fn original_of(copy: &str) -> Option<String> {
    let (stem, rest) = copy.split_once(MARK)?;
    let extension = rest.split_once('.').map(|(_, e)| format!(".{e}"));
    Some(format!("{stem}{}", extension.unwrap_or_default()))
}

/// Los nombres de los ficheros apartados que hay en una carpeta.
pub fn copies(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| original_of(name).is_some())
        .collect()
}

/// `true` si lo que falta de `path` puede volver: no se ha podido leer, o hay
/// una copia suya apartada que el usuario aún puede recuperar. Lo que se guarda
/// en otros ficheros de lo que falta no se da por sobrante.
pub fn may_come_back(path: &Path) -> bool {
    let name = Some(name_of(path));
    let copies = path.parent().map(copies).unwrap_or_default();
    is_unread(path) || copies.iter().any(|copy| original_of(copy) == name)
}

/// Lo que hay que decirle al usuario de los ficheros de la carpeta `dir`. Cada
/// cosa se dice una vez.
pub fn take_news(dir: &Path) -> Vec<String> {
    let mine: Vec<(PathBuf, News)> = registry()
        .news
        .extract_if(.., |(path, _)| path.starts_with(dir))
        .collect();
    mine.iter()
        .map(|(path, news)| describe(&name_of(path), news))
        .collect()
}

fn describe(file: &str, news: &News) -> String {
    match news {
        News::Unread { error } => trf!(
            "No se pudo leer {fichero} y se ha empezado sin él; antes de escribir encima se \
             apartará una copia ({error})",
            fichero = file,
            error
        ),
        News::Partly { left } => trf!(
            "{fichero}: {n} elemento(s) no se entienden y se han dejado fuera; antes de escribir \
             encima se apartará una copia",
            fichero = file,
            n = left
        ),
        News::SetAside { copy } => trf!(
            "{fichero} no se entendía: se ha apartado como {copia} antes de escribir encima",
            fichero = file,
            copia = copy
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::write_private;

    fn load(path: &Path) -> Result<Vec<u32>> {
        match std::fs::read(path) {
            Ok(data) => Ok(serde_json::from_slice(&data)?),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(e.into()),
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_nobody_understood_is_set_aside_before_writing_over_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("equipos.json");
        std::fs::write(&file, "[1, 2").unwrap();
        assert!(open(&file, load).is_empty());
        // Solo por no entenderlo no se toca.
        assert!(is_unread(&file));
        assert_eq!(names(dir.path()), ["equipos.json"]);
        let news = take_news(dir.path());
        assert_eq!(news.len(), 1, "{news:?}");
        assert!(news[0].contains("equipos.json"), "{news:?}");
        assert!(take_news(dir.path()).is_empty(), "se dice una vez");

        write_private(&file, b"[3]").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"[3]");
        let copies = copies(dir.path());
        let [copy] = copies.as_slice() else {
            panic!("{copies:?}");
        };
        assert_eq!(original_of(copy).as_deref(), Some("equipos.json"));
        assert!(copy.starts_with("equipos.danado-") && copy.ends_with(".json"));
        assert!(is_copy(&dir.path().join(copy)) && !is_copy(&file));
        assert_eq!(std::fs::read(dir.path().join(copy)).unwrap(), b"[1, 2");
        let news = take_news(dir.path());
        assert_eq!(news.len(), 1, "{news:?}");
        assert!(news[0].contains(copy.as_str()), "{news:?}");

        // Lo siguiente que se guarda ya es de GodRemote.
        write_private(&file, b"[4]").unwrap();
        assert_eq!(names(dir.path()).len(), 2);
        assert!(take_news(dir.path()).is_empty());
    }

    #[test]
    fn a_copy_never_replaces_an_earlier_one() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("equipos.json");
        // (Todos en el mismo segundo, o casi.)
        for n in 0..4 {
            std::fs::write(&file, format!("dañado {n}")).unwrap();
            set_aside(&file).unwrap();
        }
        let mut contents: Vec<String> = copies(dir.path())
            .into_iter()
            .map(|copy| {
                assert_eq!(original_of(&copy).as_deref(), Some("equipos.json"));
                std::fs::read_to_string(dir.path().join(copy)).unwrap()
            })
            .collect();
        contents.sort();
        assert_eq!(contents, ["dañado 0", "dañado 1", "dañado 2", "dañado 3"]);
        // Sin nada que apartar no se deja un fichero vacío.
        set_aside(&file).unwrap();
        assert_eq!(names(dir.path()).len(), 4);
    }

    #[test]
    fn what_was_read_well_is_written_over_as_always() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("equipos.json");
        assert!(open(&file, load).is_empty(), "todavía no existe");
        write_private(&file, b"[1]").unwrap();
        assert_eq!(open(&file, load), [1]);
        // Dañado y arreglado (o restaurado) antes de guardar nada.
        std::fs::write(&file, "").unwrap();
        assert!(open(&file, load).is_empty());
        std::fs::write(&file, "[5, 6]").unwrap();
        assert_eq!(open(&file, load), [5, 6]);
        write_private(&file, b"[7]").unwrap();
        assert_eq!(names(dir.path()), ["equipos.json"]);
        assert!(take_news(dir.path()).is_empty());
    }

    #[test]
    fn some_elements_left_out_count_too() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("equipos.json");
        std::fs::write(&file, "[1, \"dos\", 3]").unwrap();
        let read = read_partly(&file, |_| Ok((vec![1u32, 3], 1)));
        assert_eq!(read.unwrap(), [1, 3]);
        let news = take_news(dir.path());
        assert!(news[0].starts_with("equipos.json: 1 "), "{news:?}");
        write_private(&file, b"[1, 3]").unwrap();
        assert_eq!(copies(dir.path()).len(), 1);
    }

    /// Pone en `file` algo que no se puede apartar mientras siga abierto lo que
    /// devuelve. En Linux y macOS, una carpeta: no se puede llevar encima de un
    /// fichero, y el nombre de la copia está reservado con uno.
    #[cfg(not(windows))]
    fn cannot_be_moved(file: &Path) -> std::fs::File {
        std::fs::create_dir(file).unwrap();
        std::fs::File::create(file.join("dentro")).unwrap()
    }

    /// En Windows eso sí se puede; lo que no, mover un fichero que otro programa
    /// tiene abierto y solo deja leer (`FILE_SHARE_READ`).
    #[cfg(windows)]
    fn cannot_be_moved(file: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::write(file, "[1, 2").unwrap();
        let mut only_read = std::fs::OpenOptions::new();
        only_read.read(true).share_mode(1).open(file).unwrap()
    }

    /// Si no se puede apartar, no se escribe: se pierde lo nuevo y no lo viejo.
    #[test]
    fn without_a_copy_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("equipos.json");
        let held = cannot_be_moved(&file);
        assert!(open(&file, load).is_empty());
        let error = write_private(&file, b"[1]").unwrap_err().to_string();
        assert!(error.contains("equipos.json"), "{error}");
        assert_eq!(names(dir.path()), ["equipos.json"], "ni copia ni temporal");
        assert!(load(&file).is_err(), "sigue estando lo de antes");
        assert!(is_unread(&file), "la próxima vez, tampoco");
        drop(held);
    }

    /// Todos los ficheros de datos que se leen al abrir y luego se guardan.
    #[test]
    fn every_data_file_is_set_aside() {
        use crate::cmd_history::HistoryStore;
        use crate::sftp::watch::Watchlist;
        use crate::theme::Settings;
        use crate::workspaces::WorkspaceStore;

        fn check<T: Default>(
            dir: &Path,
            name: &str,
            load: impl Fn(&Path) -> Result<(T, usize)>,
            save: impl Fn(&T, &Path) -> Result<()>,
        ) {
            let file = dir.join(name);
            // A medias, vacío, de otra cosa y con una forma que no se conoce.
            for (n, bad) in ["{\"a", "", "[1]", "\"nueva\""].iter().enumerate() {
                std::fs::write(&file, bad).unwrap();
                let value = read_partly(&file, &load).unwrap_or_default();
                assert!(is_unread(&file), "{name}: {bad}");
                save(&value, &file).unwrap();
                assert!(load(&file).is_ok(), "{name}");
                assert_eq!(copies(dir).len(), n + 1, "{name}: {bad}");
            }
            for copy in copies(dir) {
                assert_eq!(original_of(&copy).as_deref(), Some(name));
                std::fs::remove_file(dir.join(copy)).unwrap();
            }
        }
        /// Los que se leen enteros o no se leen.
        fn whole<T>(load: impl Fn(&Path) -> Result<T>) -> impl Fn(&Path) -> Result<(T, usize)> {
            move |path| Ok((load(path)?, 0))
        }

        let home = tempfile::tempdir().unwrap();
        let dir = home.path();
        let tree = whole(crate::model::Tree::load);
        check(dir, "sessions.json", tree, |t, f| t.save(f));
        let macros = whole(crate::macros::MacroStore::load);
        check(dir, "macros.json", macros, |m, f| m.save(f));
        let tunnels = whole(crate::tunnel_manager::TunnelStore::read);
        check(dir, "tunnels.json", tunnels, |t, f| t.save(f));
        check(dir, "settings.json", Settings::read, |s, f| s.save(f));
        let views = whole(crate::views::ViewStore::load);
        check(dir, crate::views::FILE, views, |v, f| v.save(f));
        let load = WorkspaceStore::load_lenient;
        check(dir, crate::workspaces::FILE, load, |w, f| w.save(f));
        check(dir, "vigilados.json", Watchlist::read, |w, f| w.save(f));
        let history = whole(HistoryStore::read);
        check(dir, "command_history.json", history, |h, f| {
            h.clone().save(f)
        });
        let shares = whole(crate::share::ShareStore::read);
        check(dir, "shares.json", shares, |s, _| Ok(s.save(dir)?));
        let sync = whole(crate::sync::SyncConfig::read);
        check(dir, "sync.json", sync, |s, _| Ok(s.save(dir)?));
        let inventories = whole(crate::inventory::LocalState::read);
        let name = crate::inventory::STATE_FILE;
        check(dir, name, inventories, |i, _| Ok(i.save(dir)?));
    }
}
