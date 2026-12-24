//! Lo que se guarda en disco: las versiones bajadas y cómo le va a cada
//! copia de GodRemote con las suyas.
//!
//! La carpeta de datos la comparten todas las ventanas, y también la copia
//! instalada y la portátil si hay de las dos. Lo bajado sirve a todas, pero
//! lo demás es de cada ejecutable: que la instalada tenga algo listo no
//! quiere decir que lo tenga la portátil (necesitan paquetes distintos).
//!
//! En `actualizaciones/`:
//! - `0.17.0/`: el fichero firmado de esa versión, su firma y el paquete.
//! - `descarga.lock`: lo tiene cogido la ventana que esté bajando algo.
//! - `copia-….json`: lo de un ejecutable ([`Record`]). A su lado, el `.lock`
//!   para cambiarlo de una en una, el `.cambio` que tiene cogido quien está
//!   cambiando el programa y el `.log` del instalador de Windows.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::fetch::sha256;
use super::trouble::{Failure, Trouble};
use crate::update_check::{is_newer, parse_version};

/// Intentos automáticos de instalar una versión. Después, solo si se pide.
pub const MAX_ATTEMPTS: u32 = 2;
/// Las pestañas que se guardan para volver a abrirlas valen durante esto: el
/// instalador puede quedarse un rato esperando a que alguien le conteste.
const BACK_FOR: u64 = 24 * 3600;

/// Una versión bajada y comprobada, a la espera de instalarse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    pub version: String,
    /// El nombre del paquete, dentro de la carpeta de esa versión.
    #[serde(rename = "fichero")]
    pub file: String,
    /// La ha pedido el usuario: se instala aunque el ajuste esté apagado.
    #[serde(rename = "pedida", default)]
    pub requested: bool,
}

/// El último intento de instalar una versión.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attempt {
    pub version: String,
    /// La versión que había.
    #[serde(rename = "desde")]
    pub from: String,
    /// Intentos hechos sin que nadie los pidiera.
    #[serde(rename = "automaticos")]
    pub automatic: u32,
    /// Este lo pidió el usuario.
    #[serde(rename = "pedido")]
    pub requested: bool,
    /// Cuándo (segundos desde 1970).
    #[serde(rename = "cuando")]
    pub at: u64,
    /// Lo ha seguido por su cuenta el instalador de Windows: cómo acabó lo
    /// dice su registro.
    #[serde(rename = "instalador")]
    pub installer: bool,
    /// Qué falló, si se sabe ([`Trouble::code`]).
    #[serde(rename = "fallo")]
    pub trouble: String,
    /// El detalle técnico.
    #[serde(rename = "detalle")]
    pub detail: String,
}

impl Attempt {
    pub fn failure(&self) -> Option<Failure> {
        (!self.trouble.is_empty())
            .then(|| Failure::new(Trouble::from_code(&self.trouble), &self.detail))
    }

    pub fn fail(&mut self, failure: &Failure) {
        self.trouble = failure.trouble.code().to_string();
        self.detail = failure.detail.clone();
    }
}

/// Desde cuándo se sabe que una versión existe pero aún no tiene sus
/// paquetes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publishing {
    pub version: String,
    #[serde(rename = "desde")]
    pub since: u64,
}

/// Lo que una ventana deja encargado al cerrarse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exit {
    /// El proceso de esa ventana: el encargo es para cuando acabe.
    pub pid: u32,
    /// Instalar lo que haya listo.
    #[serde(rename = "instalar")]
    pub install: bool,
    /// Volver a abrir GodRemote.
    #[serde(rename = "reabrir")]
    pub reopen: bool,
}

/// Las pestañas que había al pulsar «Actualizar y volver a abrir».
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Back {
    #[serde(rename = "cuando")]
    pub at: u64,
    #[serde(rename = "pestanas")]
    pub tabs: serde_json::Value,
}

/// Cómo le va a una copia de GodRemote con sus versiones.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// La ruta de su ejecutable.
    #[serde(rename = "ejecutable")]
    pub program: String,
    #[serde(rename = "lista", skip_serializing_if = "Option::is_none")]
    pub ready: Option<Ready>,
    /// La que se pulsó «Saltar esta versión».
    #[serde(rename = "saltada", skip_serializing_if = "String::is_empty")]
    pub skipped: String,
    /// La que se pulsó «Parar» mientras se bajaba: hasta que se vuelva a
    /// abrir GodRemote, solo se baja si se pide.
    #[serde(rename = "parada", skip_serializing_if = "String::is_empty")]
    pub stopped: String,
    /// Se ha apagado «Descargarla e instalarla sola» en una ventana. (Cada una
    /// guarda todos sus ajustes: otra puede volver a escribirlo encendido.)
    #[serde(rename = "apagada", skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    #[serde(rename = "publicandose", skip_serializing_if = "Option::is_none")]
    pub publishing: Option<Publishing>,
    #[serde(rename = "intento", skip_serializing_if = "Option::is_none")]
    pub attempt: Option<Attempt>,
    /// La última que se puso en su sitio: es la que hay en el disco, aunque
    /// quede abierta alguna ventana de la anterior.
    #[serde(rename = "instalada", skip_serializing_if = "String::is_empty")]
    pub installed: String,
    #[serde(rename = "al_salir", skip_serializing_if = "Option::is_none")]
    pub exit: Option<Exit>,
    #[serde(rename = "volver", skip_serializing_if = "Option::is_none")]
    pub back: Option<Back>,
}

impl Record {
    /// ¿Se han agotado los intentos automáticos con esa versión?
    pub fn exhausted(&self, version: &str) -> bool {
        self.attempt
            .as_ref()
            .is_some_and(|attempt| attempt.version == version && attempt.automatic >= MAX_ATTEMPTS)
    }

    /// ¿Se ha dicho que no a esa versión, saltándola o parando la descarga?
    pub fn refused(&self, version: &str) -> bool {
        self.skipped == version || self.stopped == version
    }

    /// Las pestañas que hay que volver a abrir, si las hay y no son viejas.
    /// Solo una vez: se quitan de aquí.
    pub fn take_back(&mut self, now: u64) -> Option<serde_json::Value> {
        let back = self.back.take()?;
        (now.abs_diff(back.at) <= BACK_FOR).then_some(back.tabs)
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Lo que se guarda de una copia de GodRemote.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
    program: PathBuf,
    /// Con qué nombre se guarda lo de esta copia.
    name: String,
}

impl Store {
    pub fn new(dir: PathBuf, program: PathBuf) -> Self {
        let path = program.to_string_lossy();
        // (En Windows, la misma ruta se escribe de muchas maneras.)
        let path = if cfg!(windows) {
            path.to_lowercase()
        } else {
            path.into_owned()
        };
        let name = format!("copia-{}", &sha256(path.as_bytes())[..16]);
        Self { dir, program, name }
    }

    /// ¿Hay algo guardado, de la copia que sea?
    pub fn exists(&self) -> bool {
        self.dir.is_dir()
    }

    /// El ejecutable de esta copia.
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// El registro del instalador de Windows.
    pub fn log(&self) -> PathBuf {
        self.dir.join(format!("{}.log", self.name))
    }

    /// La carpeta con lo bajado de una versión.
    pub fn folder(&self, version: &str) -> PathBuf {
        // (Lo que llega aquí ya es una versión; por si acaso, que no pueda
        // ser otra cosa.)
        debug_assert!(parse_version(version).is_some(), "{version}");
        self.dir.join(if parse_version(version).is_some() {
            version
        } else {
            "otra"
        })
    }

    fn file(&self) -> PathBuf {
        self.dir.join(format!("{}.json", self.name))
    }

    /// Lo de esta copia, tal como está ahora en el disco.
    pub fn record(&self) -> Record {
        read(&self.file()).unwrap_or_default()
    }

    /// Cambia lo de esta copia. Se lee, se cambia y se escribe sin que otra
    /// ventana pueda meterse por el medio. Si no se puede escribir, da un
    /// error y en el disco no cambia nada.
    pub fn update<T>(&self, change: impl FnOnce(&mut Record) -> T) -> std::io::Result<T> {
        std::fs::create_dir_all(&self.dir)?;
        let lock = open_lock(&self.dir.join(format!("{}.lock", self.name)))?;
        // (En algún sistema de ficheros de red no hay cerrojos: allí se
        // sigue sin él, que es lo que había.)
        let _ = lock.lock();
        let before = self.record();
        let mut record = before.clone();
        let result = change(&mut record);
        if record != before {
            record.program = self.program.to_string_lossy().into_owned();
            let data = serde_json::to_vec_pretty(&record)?;
            crate::paths::write_private(&self.file(), &data)?;
        }
        Ok(result)
    }

    /// El cerrojo de las descargas: solo una ventana baja algo a la vez. Se
    /// suelta al soltar el fichero, o si el proceso se muere. `None` si lo
    /// tiene otra.
    pub fn lock_downloads(&self) -> std::io::Result<Option<File>> {
        self.try_lock("descarga.lock")
    }

    /// El de cambiar el programa de esta copia, o recoger lo que queda a su
    /// lado.
    pub fn lock_program(&self) -> std::io::Result<Option<File>> {
        self.try_lock(&format!("{}.cambio", self.name))
    }

    fn try_lock(&self, name: &str) -> std::io::Result<Option<File>> {
        std::fs::create_dir_all(&self.dir)?;
        let lock = open_lock(&self.dir.join(name))?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(lock)),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            // Sin cerrojos (véase `update`): se sigue.
            Err(std::fs::TryLockError::Error(_)) => Ok(Some(lock)),
        }
    }

    /// Borra las versiones bajadas que ya no quiere ninguna copia (menos
    /// `keep`) y lo que quede de las copias que ya no están. Se llama con el
    /// cerrojo de las descargas cogido.
    pub fn clean(&self, keep: Option<&str>) {
        let mut wanted: Vec<String> = keep.map(str::to_string).into_iter().collect();
        let mut versions: Vec<PathBuf> = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if parse_version(&name).is_some() {
                versions.push(path);
            } else if name.starts_with("copia-") && name.ends_with(".json") {
                let Some(record) = read(&path) else { continue };
                if !record.program.is_empty() && !Path::new(&record.program).exists() {
                    // Esa copia ya no está (o está en un disco que no está
                    // puesto: si vuelve, lo baja otra vez).
                    for extension in ["json", "lock", "cambio", "log"] {
                        let _ = std::fs::remove_file(path.with_extension(extension));
                    }
                    continue;
                }
                wanted.extend(record.ready.map(|ready| ready.version));
            }
        }
        for folder in versions {
            let name = folder.file_name().unwrap_or_default().to_string_lossy();
            if !wanted.iter().any(|version| *version == name) {
                let _ = std::fs::remove_dir_all(&folder);
            }
        }
    }
}

/// Coge uno de los cerrojos de [`Store`], esperando hasta `limit` si lo tiene
/// otra ventana.
pub fn wait_for(
    limit: Duration,
    lock: impl Fn() -> std::io::Result<Option<File>>,
) -> std::io::Result<Option<File>> {
    let end = Instant::now() + limit;
    loop {
        match lock() {
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            result => return result,
        }
    }
}

fn read(path: &Path) -> Option<Record> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn open_lock(path: &Path) -> std::io::Result<File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

/// Cómo acabó el último intento, visto al arrancar la versión `running`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// No hubo ninguno (o ya se contó).
    None,
    /// Lo que está en marcha es lo que se quería instalar, o algo que se ha
    /// puesto a mano entretanto.
    Done,
    /// Sigue siendo la de antes.
    Failed,
}

/// Compara el intento con lo que se está ejecutando.
pub fn outcome(record: &Record, running: &str) -> Outcome {
    match &record.attempt {
        None => Outcome::None,
        Some(attempt) if attempt.version == running => Outcome::Done,
        // Otra distinta de la que había: la ha cambiado alguien a mano.
        Some(attempt) if attempt.from != running => Outcome::Done,
        Some(_) => Outcome::Failed,
    }
}

impl Record {
    /// Pone al día lo guardado al arrancar la versión `running`.
    pub fn settle(&mut self, running: &str) {
        if outcome(self, running) == Outcome::Done {
            self.attempt = None;
        }
        // Lo que ya no viene a cuento: una versión que no es posterior a la
        // que se está usando.
        let stale = |version: &str| !version.is_empty() && !is_newer(version, running);
        if self.ready.as_ref().is_some_and(|r| stale(&r.version)) {
            self.ready = None;
        }
        if stale(&self.skipped) {
            self.skipped.clear();
        }
        self.stopped.clear();
        self.off = false;
        if self.publishing.as_ref().is_some_and(|p| stale(&p.version)) {
            self.publishing = None;
        }
        // Lo que se está abriendo es lo que hay en el disco: si se apuntó
        // otra, es que se ha vuelto atrás o se ha puesto a mano una vieja.
        if self.installed != running {
            self.installed.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(dir: &Path, program: &str) -> Store {
        Store::new(dir.join("actualizaciones"), PathBuf::from(program))
    }

    fn ready(version: &str) -> Option<Ready> {
        Some(Ready {
            version: version.into(),
            file: "GodRemote.zip".into(),
            requested: false,
        })
    }

    #[test]
    fn each_copy_keeps_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let installed = store(dir.path(), "/usr/bin/godremote");
        let portable = store(dir.path(), "/home/ana/GodRemote");
        assert_eq!(installed.record(), Record::default());
        installed.update(|r| r.ready = ready("0.17.0")).unwrap();
        portable.update(|r| r.skipped = "0.17.0".into()).unwrap();
        assert_eq!(installed.record().ready, ready("0.17.0"));
        assert_eq!(installed.record().program, "/usr/bin/godremote");
        assert_eq!(installed.record().skipped, "");
        assert_eq!(portable.record().ready, None);
        assert_ne!(installed.log(), portable.log());
        // Y si no cambia nada, no se escribe.
        let third = store(dir.path(), "/otra/GodRemote");
        third.update(|_| ()).unwrap();
        assert!(!third.file().exists());
    }

    #[test]
    fn changes_from_several_windows_do_not_get_lost() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path(), "/home/ana/GodRemote");
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..25 {
                        store
                            .update(|record| {
                                record.attempt.get_or_insert_default().automatic += 1;
                            })
                            .unwrap();
                    }
                });
            }
        });
        assert_eq!(store.record().attempt.unwrap().automatic, 100);
    }

    #[test]
    fn only_one_window_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let one = store(dir.path(), "/usr/bin/godremote");
        let other = store(dir.path(), "/home/ana/GodRemote");
        let held = one.lock_downloads().unwrap();
        assert!(held.is_some());
        assert!(other.lock_downloads().unwrap().is_none());
        drop(held);
        assert!(other.lock_downloads().unwrap().is_some());
    }

    #[test]
    fn old_downloads_go_and_what_others_want_stays() {
        let dir = tempfile::tempdir().unwrap();
        // Dos ejecutables que existen y uno que ya no.
        let program = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, b"x").unwrap();
            path.to_str().unwrap().to_string()
        };
        let mine = store(dir.path(), &program("GodRemote"));
        let other = store(dir.path(), &program("otra"));
        let gone = store(dir.path(), "/no/existe/GodRemote");
        for version in ["0.15.0", "0.16.1", "0.17.0", "0.18.0"] {
            std::fs::create_dir_all(mine.folder(version)).unwrap();
            std::fs::write(mine.folder(version).join("paquete"), b"x").unwrap();
        }
        mine.update(|r| r.ready = ready("0.17.0")).unwrap();
        other.update(|r| r.ready = ready("0.16.1")).unwrap();
        gone.update(|r| r.ready = ready("0.18.0")).unwrap();
        // (Lo que no es una versión no se toca.)
        let notes = dir.path().join("actualizaciones/notas");
        std::fs::create_dir(&notes).unwrap();
        mine.clean(Some("0.18.0"));
        assert!(mine.folder("0.17.0").exists());
        assert!(mine.folder("0.16.1").exists());
        assert!(!mine.folder("0.15.0").exists());
        assert!(mine.folder("0.18.0").exists());
        assert!(!gone.file().exists());
        mine.clean(None);
        assert!(mine.folder("0.17.0").exists());
        assert!(mine.folder("0.16.1").exists());
        assert!(!mine.folder("0.18.0").exists());
        assert!(notes.exists());
        // Sin carpeta no pasa nada.
        store(&dir.path().join("vacia"), "/x").clean(None);
    }

    #[test]
    fn how_the_last_attempt_went() {
        let attempt = |record: &mut Record| {
            record.attempt = Some(Attempt {
                version: "0.17.0".into(),
                from: "0.16.0".into(),
                automatic: 1,
                ..Attempt::default()
            });
        };
        let mut record = Record::default();
        assert_eq!(outcome(&record, "0.16.0"), Outcome::None);
        attempt(&mut record);
        assert_eq!(outcome(&record, "0.17.0"), Outcome::Done);
        assert_eq!(outcome(&record, "0.16.0"), Outcome::Failed);
        assert_eq!(outcome(&record, "0.16.5"), Outcome::Done);

        // Salió bien: solo queda que es la que hay en el disco, para las
        // ventanas de la anterior que sigan abiertas.
        record.ready = ready("0.17.0");
        record.skipped = "0.16.9".into();
        record.installed = "0.17.0".into();
        record.settle("0.17.0");
        let expected = Record {
            installed: "0.17.0".into(),
            ..Record::default()
        };
        assert_eq!(record, expected);

        // No salió: se recuerda, para no probar sin fin.
        attempt(&mut record);
        record.ready = ready("0.17.0");
        record.installed = "0.17.0".into();
        record.settle("0.16.0");
        assert!(record.attempt.is_some() && record.ready.is_some());
        assert_eq!(record.installed, "");
        assert!(!record.exhausted("0.17.0"));
        record.attempt.as_mut().unwrap().automatic = MAX_ATTEMPTS;
        assert!(record.exhausted("0.17.0"));
        assert!(!record.exhausted("0.17.1"), "la siguiente empieza de cero");
    }

    #[test]
    fn the_tabs_come_back_once_and_not_too_late() {
        let tabs = serde_json::json!(["una", "otra"]);
        let mut record = Record {
            back: Some(Back {
                at: 1_000_000,
                tabs: tabs.clone(),
            }),
            ..Record::default()
        };
        let mut late = record.clone();
        assert_eq!(record.take_back(1_000_060), Some(tabs));
        assert_eq!(record.take_back(1_000_060), None);
        assert_eq!(late.take_back(1_000_000 + BACK_FOR + 1), None);
        assert_eq!(late.back, None);
    }

    #[test]
    fn a_broken_or_newer_file_does_not_get_in_the_way() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path(), "/home/ana/GodRemote");
        std::fs::create_dir_all(dir.path().join("actualizaciones")).unwrap();
        std::fs::write(store.file(), b"{ esto no es").unwrap();
        assert_eq!(store.record(), Record::default());
        std::fs::write(
            store.file(),
            r#"{"saltada": "0.17.0", "algo de la 0.20": [1, 2]}"#,
        )
        .unwrap();
        assert_eq!(store.record().skipped, "0.17.0");
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        // La «carpeta» de datos es un fichero.
        let file = dir.path().join("datos");
        std::fs::write(&file, b"x").unwrap();
        let store = Store::new(file.join("actualizaciones"), "/x".into());
        assert!(store.update(|r| r.skipped = "0.17.0".into()).is_err());
        assert!(store.lock_downloads().is_err());
        assert_eq!(store.record(), Record::default());
    }
}
