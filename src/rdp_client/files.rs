//! Ficheros por el portapapeles (CLIPRDR): descarga de lo que se copia en
//! el equipo remoto y entrega de lo que se ofrece desde este.
//!
//! Lo que llega del servidor es entrada no fiable. Por eso:
//!
//! - los nombres se sanean ([`safe_component`]): sin rutas absolutas ni
//!   `..`, sin caracteres que no valgan en Windows, sin nombres reservados
//!   (`CON`, `NUL`, `COM1`…) y con una longitud razonable;
//! - el número de entradas, la profundidad y el tamaño total se acotan, y de
//!   cada fichero nunca se escribe más de lo que anunció el servidor;
//! - todo se escribe dentro de la carpeta elegida: las carpetas intermedias
//!   se crean una a una y un enlace simbólico por el camino es un error;
//! - nada se sobrescribe si el usuario no lo ha pedido, y lo que se baja va
//!   a un fichero temporal que solo ocupa su sitio al completarse.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ironrdp_cliprdr::pdu::{
    ClipboardFileAttributes, FileContentsFlags, FileContentsRequest, FileContentsResponse,
    FileDescriptor,
};

use crate::desktop::files::{Progress, RemoteEntry, RemoteFiles};
use crate::i18n::tr;
use crate::trf;
use crate::ui::util::format_size;

/// Bytes que se piden de una vez al descargar.
pub(super) const CHUNK: u32 = 512 * 1024;
/// Lo más que se lee de un fichero local para una sola petición del remoto.
/// Entregar menos de lo pedido sin haber llegado al final se puede tomar
/// por el final del fichero (así lo entiende `IStream::Read`, con el que
/// Windows lee lo pegado): el tope solo está para que un servidor no haga
/// reservar memoria sin medida, y queda muy por encima de lo que se pide.
const MAX_SERVED_CHUNK: u32 = 64 * 1024 * 1024;
/// Entradas (ficheros y carpetas) admitidas en una lista, en cada sentido.
pub(super) const MAX_ENTRIES: usize = 10_000;
/// Tamaño total admitido en una descarga (1 TiB).
pub(super) const MAX_TOTAL: u64 = 1 << 40;
/// Profundidad de carpetas admitida.
const MAX_DEPTH: usize = 32;
/// Bytes como mucho de cada nombre (lo que admiten casi todos los sistemas
/// de ficheros).
const MAX_NAME_BYTES: usize = 255;
/// Unidades UTF-16 como mucho de la ruta que viaja en la lista (el campo
/// del protocolo tiene 260 con el terminador). Un nombre más largo no se
/// podría codificar al pegar, y la sesión entera fallaría.
const MAX_WIRE_NAME: usize = 259;
/// Cada cuánto, como mucho, se avisa del progreso.
const PROGRESS_EVERY: Duration = Duration::from_millis(200);
/// Diferencia entre el origen de los tiempos de Windows (1601) y el de Unix
/// (1970), en intervalos de 100 ns.
const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;

/// Identificadores de las peticiones de contenido: uno nuevo por petición,
/// para que una respuesta tardía nunca se confunda con la de otra.
fn next_stream_id() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

// ---------------------------------------------------------------------------
// Nombres
// ---------------------------------------------------------------------------

/// ¿Es un nombre que Windows reserva para dispositivos (también con
/// extensión, como `CON.txt`)?
fn reserved_on_windows(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end();
    if ironrdp_cliprdr::is_windows_device_name(stem)
        || stem.eq_ignore_ascii_case("CONIN$")
        || stem.eq_ignore_ascii_case("CONOUT$")
    {
        return true;
    }
    // COM¹, LPT²… también están reservados.
    let mut chars = stem.chars();
    let prefix: String = chars.by_ref().take(3).collect();
    let rest: Vec<char> = chars.collect();
    (prefix.eq_ignore_ascii_case("COM") || prefix.eq_ignore_ascii_case("LPT"))
        && matches!(rest.as_slice(), ['¹' | '²' | '³'])
}

/// Un componente de ruta (nombre de fichero o de carpeta) que se puede usar
/// tal cual en cualquier sistema, y si hubo que cambiarlo. `None` si no
/// queda nada utilizable.
pub(super) fn safe_component(raw: &str) -> Option<(String, bool)> {
    let mut name: String = raw
        .chars()
        .map(|c| match c {
            '\0'..='\u{1f}' | '\u{7f}' | '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => {
                '_'
            }
            c => c,
        })
        .collect();
    // Demasiado largo: se corta (sin partir un carácter).
    if name.len() > MAX_NAME_BYTES {
        let mut cut = MAX_NAME_BYTES;
        while !name.is_char_boundary(cut) {
            cut -= 1;
        }
        name.truncate(cut);
    }
    // Windows quita los puntos y espacios finales: dos nombres distintos
    // acabarían siendo el mismo fichero. (Esto se lleva también «.» y «..».)
    let kept = name.trim_end_matches(['.', ' ']).len();
    name.truncate(kept);
    if name.is_empty() {
        return None;
    }
    if reserved_on_windows(&name) {
        name.insert(0, '_');
    }
    let changed = name != raw;
    Some((name, changed))
}

/// Windows FILETIME (100 ns desde 1601) de un instante.
fn filetime(time: SystemTime) -> Option<u64> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    let ticks = u64::try_from(since.as_nanos() / 100).ok()?;
    ticks.checked_add(FILETIME_UNIX_EPOCH)
}

/// Instante de un FILETIME (solo los posteriores a 1970).
fn from_filetime(ticks: u64) -> Option<SystemTime> {
    let since = ticks.checked_sub(FILETIME_UNIX_EPOCH)?;
    UNIX_EPOCH.checked_add(Duration::from_nanos(since.checked_mul(100)?))
}

// ---------------------------------------------------------------------------
// Lo copiado en el remoto
// ---------------------------------------------------------------------------

/// Una entrada de la lista del remoto, ya saneada.
#[derive(Debug, Clone)]
pub(super) struct RemoteItem {
    /// Posición en la lista del servidor (con ella se piden los datos).
    index: i32,
    /// Ruta relativa saneada.
    path: PathBuf,
    size: Option<u64>,
    modified: Option<SystemTime>,
    is_dir: bool,
}

/// Lista de ficheros copiados en el remoto.
#[derive(Debug)]
pub(super) struct RemoteList {
    pub(super) id: u64,
    items: Vec<RemoteItem>,
    /// Bloqueo del portapapeles remoto con el que se piden los datos (así
    /// siguen disponibles aunque allí se copie otra cosa).
    clip_data_id: Option<u32>,
    renamed: usize,
}

impl RemoteList {
    /// Sanea la lista que anunció el servidor. Un error es un aviso para el
    /// usuario (ya traducido).
    pub(super) fn new(
        id: u64,
        files: &[FileDescriptor],
        clip_data_id: Option<u32>,
    ) -> Result<Self, String> {
        if files.len() > MAX_ENTRIES {
            return Err(trf!(
                "El equipo remoto ha copiado demasiados ficheros ({count}; como mucho se \
                 admiten {max})",
                count = files.len(),
                max = MAX_ENTRIES
            ));
        }
        let mut items = Vec::with_capacity(files.len());
        let mut renamed = 0;
        // Rutas ya usadas (sin distinguir mayúsculas: en Windows y macOS
        // serían el mismo fichero).
        let mut used_files = HashSet::new();
        let mut used_dirs = HashSet::new();
        for (index, file) in files.iter().enumerate() {
            let Ok(index) = i32::try_from(index) else {
                break;
            };
            let mut changed = false;
            let mut path = PathBuf::new();
            let dirs = file.relative_path.as_deref().unwrap_or("");
            for part in dirs.split(['\\', '/']).filter(|part| !part.is_empty()) {
                match safe_component(part) {
                    Some((part, was_changed)) => {
                        changed |= was_changed;
                        path.push(part);
                    }
                    None => changed = true,
                }
            }
            let (name, was_changed) = safe_component(&file.name).unwrap_or(("_".into(), true));
            changed |= was_changed;
            path.push(name);
            if path.components().count() > MAX_DEPTH {
                // No se baja; el resto de la lista, sí.
                renamed += 1;
                continue;
            }
            let is_dir = file
                .attributes
                .is_some_and(|attributes| attributes.contains(ClipboardFileAttributes::DIRECTORY));
            let key = |path: &Path| path.to_string_lossy().to_lowercase();
            if is_dir {
                used_dirs.insert(key(&path));
            } else {
                // Dos ficheros que acabarían en el mismo sitio: el segundo se
                // renombra («nombre (2).ext»).
                let mut candidate = path.clone();
                let mut n = 2;
                while used_files.contains(&key(&candidate)) || used_dirs.contains(&key(&candidate))
                {
                    candidate = numbered(&path, n);
                    n += 1;
                }
                if candidate != path {
                    changed = true;
                    path = candidate;
                }
                used_files.insert(key(&path));
            }
            if changed {
                renamed += 1;
            }
            items.push(RemoteItem {
                index,
                path,
                size: if is_dir { None } else { file.file_size },
                modified: file.last_write_time.and_then(from_filetime),
                is_dir,
            });
        }
        Ok(Self {
            id,
            items,
            clip_data_id,
            renamed,
        })
    }

    /// Lo que se cuenta a la interfaz.
    pub(super) fn summary(&self) -> RemoteFiles {
        RemoteFiles {
            id: self.id,
            entries: self
                .items
                .iter()
                .map(|item| RemoteEntry {
                    path: item.path.clone(),
                    size: item.size,
                    is_dir: item.is_dir,
                })
                .collect(),
            renamed: self.renamed,
        }
    }
}

/// `carpeta/nombre (n).ext`
fn numbered(path: &Path, n: usize) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = match path.extension() {
        Some(ext) => format!("{stem} ({n}).{}", ext.to_string_lossy()),
        None => format!("{stem} ({n})"),
    };
    path.with_file_name(name)
}

// ---------------------------------------------------------------------------
// Descarga
// ---------------------------------------------------------------------------

/// Lo que hay que hacer tras un paso de la descarga.
#[derive(Debug)]
pub(super) enum Step {
    /// Enviar esta petición al servidor.
    Request(FileContentsRequest),
    /// La descarga ha terminado (bien o mal), con el aviso para el usuario.
    Done { text: String, error: bool },
}

/// El fichero que se está bajando.
struct Current {
    /// Entrada de la lista.
    item: usize,
    /// Dónde quedará.
    target: PathBuf,
    /// Dónde se va escribiendo.
    temp: PathBuf,
    file: Option<File>,
    /// Tamaño que anunció el servidor (si aún no se sabe, se ha pedido).
    size: Option<u64>,
    offset: u64,
    stream_id: u32,
    /// Bytes pedidos en la petición pendiente (`None`: se pidió el tamaño).
    requested: Option<u32>,
    /// Se creó el fichero de destino (vacío) para reservar el nombre.
    reserved: bool,
    committed: bool,
}

impl Drop for Current {
    fn drop(&mut self) {
        // Un fichero a medias no se deja: ni el temporal ni el nombre
        // reservado.
        if !self.committed {
            self.file.take();
            let _ = fs::remove_file(&self.temp);
            if self.reserved {
                let _ = fs::remove_file(&self.target);
            }
        }
    }
}

/// Descarga de una lista de ficheros del remoto a una carpeta.
pub(super) struct Download {
    /// Carpeta elegida, tal como la eligió el usuario (con ella se forman
    /// las rutas que se le enseñan)…
    folder: PathBuf,
    /// …y canónica, para comprobar que nada queda fuera.
    real_folder: PathBuf,
    overwrite: bool,
    items: Vec<RemoteItem>,
    clip_data_id: Option<u32>,
    next: usize,
    current: Option<Current>,
    files: usize,
    files_done: usize,
    saved: usize,
    skipped: usize,
    done_bytes: u64,
    total_bytes: u64,
    last_progress: Option<Instant>,
}

impl Download {
    /// Prepara la descarga de `list` en `folder` (que debe existir).
    pub(super) fn new(list: &RemoteList, folder: &Path, overwrite: bool) -> Result<Self, String> {
        let real = fs::canonicalize(folder)
            .ok()
            .filter(|path| path.is_dir())
            .ok_or_else(|| {
                trf!(
                    "La carpeta {folder} no existe o no es una carpeta",
                    folder = folder.display()
                )
            })?;
        let total_bytes = list
            .items
            .iter()
            .filter_map(|item| item.size)
            .fold(0u64, u64::saturating_add);
        if total_bytes > MAX_TOTAL {
            return Err(trf!(
                "Lo copiado en el equipo remoto ocupa demasiado ({size}; como mucho {max})",
                size = format_size(total_bytes),
                max = format_size(MAX_TOTAL)
            ));
        }
        Ok(Self {
            folder: folder.to_path_buf(),
            real_folder: real,
            overwrite,
            items: list.items.clone(),
            clip_data_id: list.clip_data_id,
            next: 0,
            current: None,
            files: list.items.iter().filter(|item| !item.is_dir).count(),
            files_done: 0,
            saved: 0,
            skipped: 0,
            done_bytes: 0,
            total_bytes,
            last_progress: None,
        })
    }

    /// Carpeta de destino, tal como la ve el usuario.
    pub(super) fn folder(&self) -> &Path {
        &self.folder
    }

    /// Empieza el siguiente fichero (creando por el camino las carpetas) o
    /// termina.
    pub(super) fn advance(&mut self) -> Step {
        debug_assert!(self.current.is_none());
        while let Some(item) = self.items.get(self.next).cloned() {
            let at = self.next;
            self.next += 1;
            if item.is_dir {
                if let Err(text) = self.ensure_dir(&item.path) {
                    return self.fail(text);
                }
                continue;
            }
            match self.open(at, &item) {
                Ok(Some(step)) => return step,
                // Ya existía y no se debe tocar: se pasa al siguiente.
                Ok(None) => {
                    self.skipped += 1;
                    self.files_done += 1;
                    self.done_bytes = self.done_bytes.saturating_add(item.size.unwrap_or(0));
                }
                Err(text) => return self.fail(text),
            }
        }
        self.finished()
    }

    /// Prepara el fichero `at` de la lista. `None`: ya existe y se omite.
    fn open(&mut self, at: usize, item: &RemoteItem) -> Result<Option<Step>, String> {
        let shown = item.path.display().to_string();
        let parent = item.path.parent().unwrap_or(Path::new(""));
        let dir = self.ensure_dir(parent)?;
        let Some(name) = item.path.file_name() else {
            return Err(trf!("Nombre de fichero no válido: {name}", name = shown));
        };
        let target = dir.join(name);
        let write_error = |e: std::io::Error| {
            trf!(
                "No se pudo escribir {path}: {error}",
                path = target.display(),
                error = e
            )
        };
        let mut reserved = false;
        if self.overwrite {
            if target.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
                return Err(trf!(
                    "{path} ya existe y es una carpeta",
                    path = target.display()
                ));
            }
        } else {
            // Se reserva el nombre: si ya existe (aunque sea un enlace roto),
            // se deja como está.
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
            {
                Ok(_) => reserved = true,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(None),
                Err(e) => return Err(write_error(e)),
            }
        }
        let (temp, file) = match temporary_file(&dir) {
            Ok(pair) => pair,
            Err(e) => {
                if reserved {
                    let _ = fs::remove_file(&target);
                }
                return Err(write_error(e));
            }
        };
        let mut current = Current {
            item: at,
            target,
            temp,
            file: Some(file),
            size: item.size,
            offset: 0,
            stream_id: next_stream_id(),
            requested: None,
            reserved,
            committed: false,
        };
        let request = match item.size {
            // Sin tamaño anunciado, se pregunta antes de pedir nada.
            None => FileContentsRequest {
                stream_id: current.stream_id,
                index: item.index,
                flags: FileContentsFlags::SIZE,
                position: 0,
                requested_size: 8,
                data_id: self.clip_data_id,
            },
            Some(0) => {
                self.current = Some(current);
                return self.complete().map(Some);
            }
            Some(size) => self.range(&mut current, size),
        };
        self.current = Some(current);
        Ok(Some(Step::Request(request)))
    }

    /// Petición del siguiente trozo del fichero en curso.
    fn range(&self, current: &mut Current, size: u64) -> FileContentsRequest {
        let left = size - current.offset;
        let requested = u32::try_from(left.min(u64::from(CHUNK))).unwrap_or(CHUNK);
        current.stream_id = next_stream_id();
        current.requested = Some(requested);
        FileContentsRequest {
            stream_id: current.stream_id,
            index: self.items[current.item].index,
            flags: FileContentsFlags::RANGE,
            position: current.offset,
            requested_size: requested,
            data_id: self.clip_data_id,
        }
    }

    /// Atiende la respuesta del servidor a la petición `stream_id` (`None`:
    /// respondió con un error). Devuelve `None` si no era nuestra.
    pub(super) fn on_response(&mut self, stream_id: u32, data: Option<&[u8]>) -> Option<Step> {
        let current = self.current.as_mut()?;
        if current.stream_id != stream_id {
            return None;
        }
        let shown = self.items[current.item].path.display().to_string();
        let Some(data) = data else {
            return Some(self.fail(trf!(
                "El equipo remoto no entregó {name} (¿se ha borrado o ha cambiado lo copiado?)",
                name = shown
            )));
        };
        let Some(requested) = current.requested else {
            // Respuesta al tamaño.
            let Ok(bytes) = <[u8; 8]>::try_from(data) else {
                return Some(self.fail(trf!(
                    "El equipo remoto dio un tamaño no válido para {name}",
                    name = shown
                )));
            };
            let size = u64::from_le_bytes(bytes);
            if self.total_bytes.saturating_add(size) > MAX_TOTAL {
                return Some(self.fail(trf!(
                    "Lo copiado en el equipo remoto ocupa demasiado ({size}; como mucho {max})",
                    size = format_size(self.total_bytes.saturating_add(size)),
                    max = format_size(MAX_TOTAL)
                )));
            }
            self.total_bytes += size;
            current.size = Some(size);
            if size == 0 {
                return Some(self.complete().unwrap_or_else(|text| self.fail(text)));
            }
            let mut current = self.current.take()?;
            let request = self.range(&mut current, size);
            self.current = Some(current);
            return Some(Step::Request(request));
        };
        // Un trozo del fichero: nunca más de lo pedido ni de lo anunciado.
        if data.len() > requested as usize {
            return Some(self.fail(trf!(
                "El equipo remoto envió más datos de los pedidos para {name}",
                name = shown
            )));
        }
        if data.is_empty() {
            return Some(self.fail(trf!(
                "El equipo remoto dejó de enviar {name} antes de completarlo",
                name = shown
            )));
        }
        let written = current
            .file
            .as_mut()
            .map(|file| file.write_all(data))
            .unwrap_or(Ok(()));
        if let Err(e) = written {
            let text = trf!(
                "No se pudo escribir {path}: {error}",
                path = current.target.display(),
                error = e
            );
            return Some(self.fail(text));
        }
        current.offset += data.len() as u64;
        self.done_bytes = self.done_bytes.saturating_add(data.len() as u64);
        let size = current.size.unwrap_or(0);
        if current.offset >= size {
            return Some(match self.complete() {
                Ok(step) => step,
                Err(text) => self.fail(text),
            });
        }
        let mut current = self.current.take()?;
        let request = self.range(&mut current, size);
        self.current = Some(current);
        Some(Step::Request(request))
    }

    /// El fichero en curso está completo: ocupa su sitio y se sigue.
    fn complete(&mut self) -> Result<Step, String> {
        let mut current = self.current.take().expect("fichero en curso");
        let item = &self.items[current.item];
        if let Some(file) = current.file.take() {
            if let Some(modified) = item.modified {
                let _ = file.set_modified(modified);
            }
            file.sync_all().map_err(|e| {
                trf!(
                    "No se pudo escribir {path}: {error}",
                    path = current.target.display(),
                    error = e
                )
            })?;
        }
        fs::rename(&current.temp, &current.target).map_err(|e| {
            trf!(
                "No se pudo escribir {path}: {error}",
                path = current.target.display(),
                error = e
            )
        })?;
        current.committed = true;
        self.files_done += 1;
        self.saved += 1;
        Ok(self.advance())
    }

    /// La carpeta `relative` dentro de la elegida, creándola si hace falta.
    fn ensure_dir(&self, relative: &Path) -> Result<PathBuf, String> {
        let mut dir = self.folder.clone();
        for component in relative.components() {
            let Component::Normal(name) = component else {
                return Err(trf!("Ruta no válida: {path}", path = relative.display()));
            };
            dir.push(name);
            match fs::symlink_metadata(&dir) {
                // (Un enlace simbólico no es una carpeta para esto: podría
                // llevar fuera de la elegida.)
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => {
                    return Err(trf!(
                        "{path} ya existe y no es una carpeta",
                        path = dir.display()
                    ));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    fs::create_dir(&dir).map_err(|e| {
                        trf!(
                            "No se pudo crear la carpeta {path}: {error}",
                            path = dir.display(),
                            error = e
                        )
                    })?;
                }
                Err(e) => {
                    return Err(trf!(
                        "No se pudo crear la carpeta {path}: {error}",
                        path = dir.display(),
                        error = e
                    ));
                }
            }
        }
        // Y por si acaso: lo que queda sigue dentro de la carpeta elegida.
        let inside = fs::canonicalize(&dir).is_ok_and(|real| real.starts_with(&self.real_folder));
        if !inside {
            return Err(trf!(
                "{path} queda fuera de la carpeta elegida",
                path = dir.display()
            ));
        }
        Ok(dir)
    }

    /// Progreso, si toca avisar (o si `force`).
    pub(super) fn progress(&mut self, force: bool) -> Option<Progress> {
        let now = Instant::now();
        if !force
            && self
                .last_progress
                .is_some_and(|at| now - at < PROGRESS_EVERY)
        {
            return None;
        }
        self.last_progress = Some(now);
        let current = self
            .current
            .as_ref()
            .map(|current| self.items[current.item].path.display().to_string())
            .unwrap_or_default();
        Some(Progress {
            done_bytes: self.done_bytes,
            total_bytes: self.total_bytes.max(self.done_bytes),
            files_done: self.files_done,
            files: self.files,
            current,
        })
    }

    /// Se abandona con este error (lo a medias se borra).
    fn fail(&mut self, text: String) -> Step {
        self.current = None;
        self.next = self.items.len();
        let done = self.saved_text();
        Step::Done {
            text: match done {
                Some(done) => format!("{text}. {done}"),
                None => text,
            },
            error: true,
        }
    }

    /// Cancelada por el usuario (lo a medias se borra).
    pub(super) fn cancel(mut self) -> String {
        self.current = None;
        let text = tr("Descarga cancelada").to_string();
        match self.saved_text() {
            Some(done) => format!("{text}. {done}"),
            None => text,
        }
    }

    fn finished(&mut self) -> Step {
        let mut text = self.saved_text().unwrap_or_else(|| {
            trf!(
                "No se ha guardado ningún fichero en {folder}",
                folder = self.folder.display()
            )
        });
        match self.skipped {
            0 => {}
            1 => {
                text.push(' ');
                text.push_str(tr("1 ya existía y se ha dejado como estaba."));
            }
            n => {
                text.push(' ');
                text.push_str(&trf!("{n} ya existían y se han dejado como estaban.", n));
            }
        }
        Step::Done { text, error: false }
    }

    /// «Se han guardado N ficheros en …», si se ha guardado alguno.
    fn saved_text(&self) -> Option<String> {
        let folder = self.folder.display();
        match self.saved {
            0 => None,
            1 => Some(trf!("Se ha guardado 1 fichero en {folder}.", folder)),
            n => Some(trf!("Se han guardado {n} ficheros en {folder}.", n, folder)),
        }
    }
}

/// Fichero temporal nuevo en `dir`.
fn temporary_file(dir: &Path) -> std::io::Result<(PathBuf, File)> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let mut last = None;
    for _ in 0..100 {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!(".godremote-{}-{n}.parcial", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("sin nombre temporal libre")))
}

// ---------------------------------------------------------------------------
// Ficheros ofrecidos desde este equipo
// ---------------------------------------------------------------------------

/// Una entrada ofrecida al remoto.
#[derive(Debug)]
struct LocalEntry {
    path: PathBuf,
    is_dir: bool,
}

/// Ficheros de este equipo ofrecidos al portapapeles remoto.
#[derive(Debug)]
pub(super) struct Offer {
    entries: Vec<LocalEntry>,
    /// Entradas que no se pudieron ofrecer (enlaces, nombres demasiado
    /// largos…).
    pub(super) skipped: usize,
    /// Nombres que hubo que cambiar (dos iguales en el mismo sitio).
    pub(super) renamed: usize,
    /// Tamaño total de los ficheros al ofrecerlos.
    pub(super) total_bytes: u64,
    /// Número de la oferta en la sesión (para la traza).
    pub(super) id: u64,
    /// Rutas que viajan en la lista, en minúsculas: Windows no distingue
    /// mayúsculas, y dos iguales serían el mismo fichero.
    used: HashSet<String>,
}

/// Lo que se ha hecho con una petición del remoto (para la traza: nunca el
/// nombre ni el contenido).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Served {
    /// Se le dio el tamaño.
    Size(u64),
    /// Se le dieron `len` bytes de un fichero de `size` (los que quedaban
    /// hasta el final, si `len` es menor que lo pedido).
    Data { len: usize, size: u64 },
    /// Se le contestó con un error, por esto.
    Error(&'static str),
}

impl Offer {
    /// Prepara la oferta de `paths` (ficheros o carpetas, con su contenido)
    /// y la lista que se anuncia al remoto, en el mismo orden.
    pub(super) fn new(paths: &[PathBuf]) -> Result<(Self, Vec<FileDescriptor>), String> {
        let mut offer = Self {
            entries: Vec::new(),
            skipped: 0,
            renamed: 0,
            total_bytes: 0,
            id: 0,
            used: HashSet::new(),
        };
        let mut descriptors = Vec::new();
        for path in paths {
            // (Lo que ha elegido el usuario se sigue aunque sea un enlace;
            // dentro de una carpeta, los enlaces se saltan.)
            let meta = fs::metadata(path).map_err(|e| {
                trf!(
                    "No se pudo leer {path}: {error}",
                    path = path.display(),
                    error = e
                )
            })?;
            let Some(name) = path.file_name() else {
                offer.skipped += 1;
                continue;
            };
            offer.add(path, name, &meta, "", 0, &mut descriptors)?;
        }
        if offer.entries.is_empty() {
            return Err(tr("No hay ficheros que se puedan ofrecer").into());
        }
        Ok((offer, descriptors))
    }

    /// Añade `path` (que se llamará `name` en el remoto) bajo la carpeta
    /// relativa `parent` y, si es una carpeta, su contenido.
    fn add(
        &mut self,
        path: &Path,
        name: &std::ffi::OsStr,
        meta: &fs::Metadata,
        parent: &str,
        depth: usize,
        descriptors: &mut Vec<FileDescriptor>,
    ) -> Result<(), String> {
        if self.entries.len() >= MAX_ENTRIES {
            return Err(trf!(
                "Demasiados ficheros (como mucho se admiten {max})",
                max = MAX_ENTRIES
            ));
        }
        if depth > MAX_DEPTH {
            return Err(trf!(
                "Demasiados niveles de carpetas en {path}",
                path = path.display()
            ));
        }
        let wanted = safe_component(&name.to_string_lossy())
            .map(|(name, _)| name)
            .unwrap_or_else(|| "_".into());
        let join = |name: &str| {
            if parent.is_empty() {
                name.to_string()
            } else {
                format!("{parent}\\{name}")
            }
        };
        // Dos con el mismo nombre en el mismo sitio (de carpetas distintas,
        // o distintos solo en mayúsculas): el segundo, «nombre (2).ext».
        let mut name = wanted.clone();
        let mut n = 2;
        while self.used.contains(&join(&name).to_lowercase()) {
            name = numbered_name(&wanted, n, meta.is_dir());
            n += 1;
        }
        let wire = join(&name);
        if wire.encode_utf16().count() > MAX_WIRE_NAME {
            // No cabe en la lista del protocolo (ni lo que tenga dentro).
            self.skipped += 1;
            return Ok(());
        }
        if name != wanted {
            self.renamed += 1;
        }
        self.used.insert(wire.to_lowercase());
        let mut descriptor = FileDescriptor::new(name);
        if !parent.is_empty() {
            descriptor = descriptor.with_relative_path(parent);
        }
        if let Some(time) = meta.modified().ok().and_then(filetime) {
            descriptor = descriptor.with_last_write_time(time);
        }
        if meta.is_dir() {
            descriptors.push(descriptor.with_attributes(ClipboardFileAttributes::DIRECTORY));
            self.entries.push(LocalEntry {
                path: path.to_path_buf(),
                is_dir: true,
            });
            let mut children: Vec<_> = fs::read_dir(path)
                .map_err(|e| {
                    trf!(
                        "No se pudo leer {path}: {error}",
                        path = path.display(),
                        error = e
                    )
                })?
                .filter_map(Result::ok)
                .collect();
            children.sort_by_key(|child| child.file_name());
            for child in children {
                let child_path = child.path();
                match fs::symlink_metadata(&child_path) {
                    Ok(child_meta) if !child_meta.file_type().is_symlink() => {
                        if child_meta.is_dir() || child_meta.is_file() {
                            self.add(
                                &child_path,
                                &child.file_name(),
                                &child_meta,
                                &wire,
                                depth + 1,
                                descriptors,
                            )?;
                        } else {
                            self.skipped += 1;
                        }
                    }
                    _ => self.skipped += 1,
                }
            }
        } else if meta.is_file() {
            self.total_bytes = self.total_bytes.saturating_add(meta.len());
            descriptors.push(
                descriptor
                    .with_attributes(ClipboardFileAttributes::ARCHIVE)
                    .with_file_size(meta.len()),
            );
            self.entries.push(LocalEntry {
                path: path.to_path_buf(),
                is_dir: false,
            });
        } else {
            self.skipped += 1;
        }
        Ok(())
    }

    /// Ficheros (no carpetas) ofrecidos.
    pub(super) fn file_count(&self) -> usize {
        self.entries.iter().filter(|e| !e.is_dir).count()
    }

    /// Carpetas (no ficheros) ofrecidas.
    pub(super) fn folder_count(&self) -> usize {
        self.entries.iter().filter(|e| e.is_dir).count()
    }

    /// Contesta a una petición del remoto con los datos de un fichero
    /// ofrecido (o con un error), y dice qué ha hecho.
    pub(super) fn serve(
        &self,
        request: &FileContentsRequest,
    ) -> (FileContentsResponse<'static>, Served) {
        let error = |why| {
            (
                FileContentsResponse::new_error(request.stream_id),
                Served::Error(why),
            )
        };
        let Some(entry) = usize::try_from(request.index)
            .ok()
            .and_then(|index| self.entries.get(index))
        else {
            return error("índice fuera de la lista");
        };
        if entry.is_dir {
            return error("es una carpeta");
        }
        if request.flags.contains(FileContentsFlags::SIZE) {
            return match fs::metadata(&entry.path) {
                Ok(meta) => (
                    FileContentsResponse::new_size_response(request.stream_id, meta.len()),
                    Served::Size(meta.len()),
                ),
                Err(e) => error(io_reason(&e)),
            };
        }
        let wanted = request.requested_size.min(MAX_SERVED_CHUNK) as usize;
        let read = || -> std::io::Result<(Vec<u8>, u64)> {
            let mut file = File::open(&entry.path)?;
            let size = file.metadata()?.len();
            file.seek(SeekFrom::Start(request.position))?;
            let mut data = Vec::with_capacity(wanted.min(size as usize));
            file.take(wanted as u64).read_to_end(&mut data)?;
            Ok((data, size))
        };
        match read() {
            Ok((data, size)) => {
                let len = data.len();
                (
                    FileContentsResponse::new_data_response(request.stream_id, data),
                    Served::Data { len, size },
                )
            }
            Err(e) => error(io_reason(&e)),
        }
    }
}

/// Por qué no se pudo leer un fichero ofrecido, sin su nombre.
fn io_reason(error: &std::io::Error) -> &'static str {
    match error.kind() {
        std::io::ErrorKind::NotFound => "ya no existe",
        std::io::ErrorKind::PermissionDenied => "sin permiso para leerlo",
        _ => "no se pudo leer",
    }
}

/// `nombre (n).ext` (o `nombre (n)` para una carpeta o sin extensión).
fn numbered_name(name: &str, n: usize, is_dir: bool) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !is_dir && !stem.is_empty() => format!("{stem} ({n}).{ext}"),
        _ => format!("{name} ({n})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(name: &str, path: Option<&str>, size: Option<u64>, dir: bool) -> FileDescriptor {
        let mut file = FileDescriptor::new(name);
        file.relative_path = path.map(str::to_string);
        file.file_size = size;
        if dir {
            file.attributes = Some(ClipboardFileAttributes::DIRECTORY);
        }
        file
    }

    #[test]
    fn names_from_the_server_are_made_safe() {
        let ok = |raw: &str| safe_component(raw).map(|(name, _)| name);
        assert_eq!(ok("informe.pdf").as_deref(), Some("informe.pdf"));
        assert!(!safe_component("informe.pdf").unwrap().1);
        for bad in ["", ".", "..", "...", " . ", "\0"] {
            assert_eq!(ok(bad).filter(|n| n != "_"), None, "{bad:?}");
        }
        assert_eq!(
            ok("a/b\\c:d*e?f\"g<h>i|j").as_deref(),
            Some("a_b_c_d_e_f_g_h_i_j")
        );
        assert_eq!(ok("línea\nnueva\u{7f}").as_deref(), Some("línea_nueva_"));
        assert_eq!(ok("acaba en punto. ").as_deref(), Some("acaba en punto"));
        // Nombres reservados de Windows, con o sin extensión y sin
        // distinguir mayúsculas.
        for reserved in [
            "CON",
            "con.txt",
            "NUL",
            "aux.tar.gz",
            "COM1",
            "lpt9.doc",
            "COM¹",
            "CONIN$",
        ] {
            let name = ok(reserved).unwrap();
            assert!(name.starts_with('_'), "{reserved} → {name}");
            assert!(!reserved_on_windows(&name), "{name}");
        }
        assert_eq!(ok("console.log").as_deref(), Some("console.log"));
        // Demasiado largo: se corta sin partir caracteres.
        let long = "ñ".repeat(300);
        let cut = ok(&long).unwrap();
        assert!(cut.len() <= MAX_NAME_BYTES && cut.chars().all(|c| c == 'ñ'));
    }

    #[test]
    fn remote_lists_are_sanitized() {
        let files = vec![
            descriptor("docs", None, None, true),
            descriptor("a.txt", Some("docs"), Some(3), false),
            // (IronRDP ya quita «..» y raíces; aquí se vuelve a sanear.)
            descriptor("..", Some("docs"), Some(1), false),
            descriptor("NUL", Some("C:\\docs"), Some(1), false),
            descriptor("A.TXT", Some("DOCS"), Some(1), false),
            descriptor("hondo", Some(&["x"; 40].join("\\")), Some(1), false),
        ];
        let list = RemoteList::new(7, &files, Some(3)).unwrap();
        let summary = list.summary();
        assert_eq!(summary.id, 7);
        let paths: Vec<_> = summary.entries.iter().map(|e| e.path.clone()).collect();
        assert_eq!(
            paths,
            [
                PathBuf::from("docs"),
                ["docs", "a.txt"].iter().collect(),
                ["docs", "_"].iter().collect(),
                ["C_", "docs", "_NUL"].iter().collect(),
                // Sería el mismo fichero que «docs/a.txt» en Windows.
                ["DOCS", "A (2).TXT"].iter().collect(),
            ]
        );
        assert_eq!(summary.renamed, 4, "{summary:?}");
        assert_eq!(summary.file_count(), 4);
        assert_eq!(summary.total_size(), 6);
        // Demasiadas entradas: se rechaza entera.
        let many = vec![descriptor("f", None, Some(1), false); MAX_ENTRIES + 1];
        let error = RemoteList::new(8, &many, None).unwrap_err();
        assert!(error.contains("demasiados"), "{error}");
    }

    /// Lo que haría el servidor: contesta a cada petición con los datos.
    fn serve_all(download: &mut Download, files: &[&[u8]], mut step: Step) -> (String, bool) {
        loop {
            match step {
                Step::Done { text, error } => return (text, error),
                Step::Request(request) => {
                    let data = files[request.index as usize];
                    let reply = if request.flags.contains(FileContentsFlags::SIZE) {
                        (data.len() as u64).to_le_bytes().to_vec()
                    } else {
                        let start = request.position as usize;
                        let end = (start + request.requested_size as usize).min(data.len());
                        data[start..end].to_vec()
                    };
                    step = download
                        .on_response(request.stream_id, Some(&reply))
                        .expect("respuesta a nuestra petición");
                }
            }
        }
    }

    #[test]
    fn downloads_write_inside_the_folder_and_never_overwrite_unasked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let big: Vec<u8> = (0..(CHUNK as usize * 2 + 77))
            .map(|i| (i % 251) as u8)
            .collect();
        let files: Vec<&[u8]> = vec![b"", b"hola", &big, b"nuevo", b""];
        let descriptors = vec![
            descriptor("sub", None, None, true),
            descriptor("hola.txt", Some("sub"), Some(4), false),
            // Sin tamaño anunciado: se pregunta.
            descriptor("grande.bin", Some("sub\\honda"), None, false),
            descriptor("existe.txt", None, Some(5), false),
            descriptor("vacio", None, Some(0), false),
        ];
        std::fs::write(root.join("existe.txt"), "viejo").unwrap();
        let list = RemoteList::new(1, &descriptors, Some(9)).unwrap();

        let mut download = Download::new(&list, root, false).unwrap();
        let first = download.advance();
        let Step::Request(request) = &first else {
            panic!("se esperaba una petición: {first:?}");
        };
        // Las peticiones van ligadas al bloqueo del portapapeles remoto.
        assert_eq!(request.data_id, Some(9));
        let (text, error) = serve_all(&mut download, &files, first);
        assert!(!error, "{text}");
        assert!(text.contains("Se han guardado 3 ficheros"), "{text}");
        assert!(text.contains("1 ya existía y"), "{text}");
        assert_eq!(std::fs::read(root.join("sub/hola.txt")).unwrap(), b"hola");
        assert_eq!(
            std::fs::read(root.join("sub/honda/grande.bin")).unwrap(),
            big
        );
        assert_eq!(std::fs::read(root.join("existe.txt")).unwrap(), b"viejo");
        assert_eq!(std::fs::read(root.join("vacio")).unwrap(), b"");
        let progress = download.progress(true).unwrap();
        assert_eq!((progress.files_done, progress.files), (4, 4));
        assert_eq!(progress.done_bytes, progress.total_bytes);
        // No quedan temporales.
        let leftovers: Vec<_> = walk(root)
            .into_iter()
            .filter(|p| p.to_string_lossy().contains(".parcial"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");

        // Pidiendo sobrescribir, sí se sustituye.
        let mut download = Download::new(&list, root, true).unwrap();
        let first = download.advance();
        let (text, error) = serve_all(&mut download, &files, first);
        assert!(
            !error && text.contains("Se han guardado 4 ficheros"),
            "{text}"
        );
        assert_eq!(std::fs::read(root.join("existe.txt")).unwrap(), b"nuevo");
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk(&path));
            }
            out.push(path);
        }
        out
    }

    #[test]
    fn misbehaving_servers_do_not_leave_partial_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let descriptors = vec![descriptor("f.bin", None, Some(10), false)];
        let list = RemoteList::new(1, &descriptors, None).unwrap();
        let request_of = |step: Step| match step {
            Step::Request(request) => request,
            other => panic!("se esperaba una petición: {other:?}"),
        };

        // Más datos de los pedidos.
        let mut download = Download::new(&list, root, false).unwrap();
        let request = request_of(download.advance());
        assert_eq!(request.requested_size, 10);
        // Una respuesta que no es a nuestra petición se ignora.
        assert!(
            download
                .on_response(request.stream_id + 1000, Some(b"x"))
                .is_none()
        );
        let step = download
            .on_response(request.stream_id, Some(&[0; 11]))
            .unwrap();
        assert!(matches!(&step, Step::Done { error: true, text } if text.contains("más datos")));
        assert!(walk(root).is_empty(), "{:?}", walk(root));

        // Deja de enviar a medias.
        let mut download = Download::new(&list, root, false).unwrap();
        let request = request_of(download.advance());
        let request = request_of(
            download
                .on_response(request.stream_id, Some(&[1; 4]))
                .unwrap(),
        );
        assert_eq!((request.position, request.requested_size), (4, 6));
        let step = download.on_response(request.stream_id, Some(&[])).unwrap();
        assert!(matches!(step, Step::Done { error: true, .. }));
        assert!(walk(root).is_empty(), "{:?}", walk(root));

        // Responde con un error.
        let mut download = Download::new(&list, root, false).unwrap();
        let request = request_of(download.advance());
        let step = download.on_response(request.stream_id, None).unwrap();
        assert!(matches!(&step, Step::Done { error: true, text } if text.contains("no entregó")));
        assert!(walk(root).is_empty());

        // Cancelada a medias.
        let mut download = Download::new(&list, root, false).unwrap();
        let request = request_of(download.advance());
        download
            .on_response(request.stream_id, Some(&[1; 4]))
            .unwrap();
        assert!(download.cancel().contains("cancelada"));
        assert!(walk(root).is_empty(), "{:?}", walk(root));

        // Un tamaño desmesurado se rechaza antes de pedir nada.
        let huge = vec![descriptor("enorme", None, Some(MAX_TOTAL + 1), false)];
        let list = RemoteList::new(2, &huge, None).unwrap();
        assert!(Download::new(&list, root, false).is_err());
        // Y uno desmesurado que llega al preguntar, también.
        let unknown = vec![descriptor("enorme", None, None, false)];
        let list = RemoteList::new(3, &unknown, None).unwrap();
        let mut download = Download::new(&list, root, false).unwrap();
        let request = request_of(download.advance());
        let step = download
            .on_response(request.stream_id, Some(&(MAX_TOTAL + 1).to_le_bytes()))
            .unwrap();
        assert!(matches!(step, Step::Done { error: true, .. }));
        assert!(walk(root).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_never_lead_outside_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let root = dir.path();
        // Una carpeta del destino que en realidad apunta fuera.
        std::os::unix::fs::symlink(outside.path(), root.join("docs")).unwrap();
        let descriptors = vec![descriptor("x.txt", Some("docs"), Some(1), false)];
        let list = RemoteList::new(1, &descriptors, None).unwrap();
        let mut download = Download::new(&list, root, true).unwrap();
        let step = download.advance();
        assert!(
            matches!(&step, Step::Done { error: true, text } if text.contains("no es una carpeta")),
            "{step:?}"
        );
        assert!(std::fs::read_dir(outside.path()).unwrap().next().is_none());
        // Un fichero de destino que es un enlace: sin permiso para
        // sobrescribir no se toca, y con él se sustituye el enlace (no lo
        // que señala).
        let target = outside.path().join("victima");
        std::fs::write(&target, "intacto").unwrap();
        std::os::unix::fs::symlink(&target, root.join("y.txt")).unwrap();
        let descriptors = vec![descriptor("y.txt", None, Some(1), false)];
        let list = RemoteList::new(2, &descriptors, None).unwrap();
        for overwrite in [false, true] {
            let mut download = Download::new(&list, root, overwrite).unwrap();
            let first = download.advance();
            let (text, error) = serve_all(&mut download, &[b"z"], first);
            assert!(!error, "{text}");
        }
        assert_eq!(std::fs::read(&target).unwrap(), b"intacto");
        assert!(
            !root
                .join("y.txt")
                .symlink_metadata()
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn offered_files_are_listed_and_served() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("carpeta/dentro")).unwrap();
        std::fs::write(root.join("carpeta/dentro/b.txt"), "bbbb").unwrap();
        std::fs::write(root.join("carpeta/a.txt"), "aa").unwrap();
        std::fs::write(root.join("suelto.bin"), vec![7u8; 100]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/passwd", root.join("carpeta/enlace")).unwrap();

        let (offer, descriptors) =
            Offer::new(&[root.join("carpeta"), root.join("suelto.bin")]).unwrap();
        let wire: Vec<String> = descriptors
            .iter()
            .map(|d| match &d.relative_path {
                Some(path) => format!("{path}\\{}", d.name),
                None => d.name.clone(),
            })
            .collect();
        assert_eq!(
            wire,
            [
                "carpeta",
                "carpeta\\a.txt",
                "carpeta\\dentro",
                "carpeta\\dentro\\b.txt",
                "suelto.bin"
            ]
        );
        assert!(
            descriptors[0]
                .attributes
                .unwrap()
                .contains(ClipboardFileAttributes::DIRECTORY)
        );
        assert_eq!(descriptors[1].file_size, Some(2));
        assert!(descriptors[1].last_write_time.is_some());
        assert_eq!(offer.file_count(), 3);
        assert_eq!(offer.skipped, usize::from(cfg!(unix)), "el enlace se salta");

        let request = |index, flags, position, requested_size| FileContentsRequest {
            stream_id: 5,
            index,
            flags,
            position,
            requested_size,
            data_id: None,
        };
        let (size, served) = offer.serve(&request(4, FileContentsFlags::SIZE, 0, 8));
        assert_eq!(size.data_as_size().unwrap(), 100);
        assert_eq!(served, Served::Size(100));
        let (range, served) = offer.serve(&request(3, FileContentsFlags::RANGE, 1, 100));
        assert_eq!(range.data(), b"bbb");
        assert_eq!(served, Served::Data { len: 3, size: 4 });
        // Una carpeta o un índice fuera de la lista: error.
        for (index, why) in [(0, "es una carpeta"), (99, "índice fuera de la lista")] {
            let (response, served) = offer.serve(&request(index, FileContentsFlags::RANGE, 0, 8));
            assert!(response.is_error());
            assert_eq!(served, Served::Error(why));
        }
        assert!(
            offer
                .serve(&request(-1, FileContentsFlags::SIZE, 0, 8))
                .0
                .is_error()
        );
        assert_eq!((offer.total_bytes, offer.folder_count()), (106, 2));
        // Un fichero que ha desaparecido desde que se ofreció.
        std::fs::remove_file(root.join("suelto.bin")).unwrap();
        assert_eq!(
            offer.serve(&request(4, FileContentsFlags::SIZE, 0, 8)).1,
            Served::Error("ya no existe")
        );
    }

    #[test]
    fn filetimes_roundtrip() {
        let now = SystemTime::now();
        let back = from_filetime(filetime(now).unwrap()).unwrap();
        let diff = now.duration_since(back).unwrap_or_default();
        assert!(diff < Duration::from_micros(1));
        assert_eq!(from_filetime(0), None);
        assert_eq!(from_filetime(u64::MAX), None);
    }
}
