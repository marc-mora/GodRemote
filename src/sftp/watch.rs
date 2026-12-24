//! Ficheros vigilados: «avísame si alguien toca `/etc/nginx/nginx.conf`».
//!
//! Aquí está qué es un fichero vigilado, cómo se guarda, cuándo toca
//! mirarlo, cómo se mira y qué cuenta como cambio. La ventana y quien lanza
//! las miradas son cosa de `ui::watch_view`.
//!
//! **Cómo se mira.** Por SFTP, como [`super::follow`]: se pide la fecha y el
//! tamaño del fichero y, si no es enorme, se lee entero para calcular su
//! suma SHA-256. No se ejecuta ninguna orden en el servidor (nada de
//! `sha256sum` ni de `stat`): la ruta viaja como argumento del protocolo y
//! nunca dentro de una línea de shell. Con la suma se pillan los cambios que
//! dejan el mismo tamaño y la misma fecha; por encima de [`MAX_CONTENT`] no
//! se calcula (leer cien megas cada cinco minutos no tiene sentido) y se
//! dice al avisar que solo se miran la fecha y el tamaño.
//!
//! **El reloj y el guardado** son los de las comprobaciones programadas
//! ([`crate::checks`]): segundos entre pasadas con los mismos límites,
//! `sanitize` para dejar cada valor en su sitio, lectura tolerante de la
//! lista y [`due_now`] para saber a qué le toca. No hay otro planificador:
//! quien da la hora es el bucle de la interfaz, igual que con las copias
//! programadas ([`super::schedule`]).
//!
//! **Dónde se guarda.** En su propio fichero de la carpeta de datos
//! (`vigilados.json`, con [`crate::paths::write_private`]), no con los
//! equipos ni con los ajustes que se sincronizan. Son tres cosas de esta
//! máquina: la ruta que yo vigilo, lo último que yo vi y la copia que yo
//! guardé. Así, además, una carpeta compartida por un compañero no puede
//! traer rutas vigiladas: lo que publica otro no entra en este fichero por
//! ningún camino, que es justo lo que no se quiere (que lo que mire
//! GodRemote lo decida alguien de fuera).

use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::StatusCode;
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use uuid::Uuid;

use crate::i18n::tr;
use crate::sftp::fs::{Kind, Meta, RemoteFs, SftpFs};
use crate::ssh::{Endpoint, Prompter};
use crate::{mark, trf};

/// Segundos entre miradas: los mismos límites que las comprobaciones
/// programadas.
pub const MIN_EVERY: u32 = crate::checks::MIN_EVERY;
pub const DEFAULT_EVERY: u32 = crate::checks::DEFAULT_EVERY;
pub const MAX_EVERY: u32 = crate::checks::MAX_EVERY;
/// Ficheros vigilados que se guardan, como mucho.
pub const MAX_WATCHED: usize = 50;
/// Caracteres de una ruta. Una más larga no se recorta (sería otro
/// fichero): no se guarda.
pub const MAX_PATH: usize = 1024;
/// Lo que se guarda del motivo de un problema.
pub const MAX_DETAIL: usize = 300;
/// Tamaño hasta el que se lee el fichero para calcular su suma y guardar
/// una copia con la que enseñar las diferencias. Es el mismo tope que el
/// del editor y el de la comparación de ficheros
/// ([`crate::remote_edit::MAX_FILE_SIZE`]): de nada serviría guardar una
/// copia que luego no se puede comparar.
pub const MAX_CONTENT: u64 = crate::remote_edit::MAX_FILE_SIZE as u64;

// ----------------------------------------------------------------------
// Definición
// ----------------------------------------------------------------------

/// Por dónde avisa un fichero vigilado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Alert {
    /// Solo en la barra de estado de la ventana.
    #[serde(rename = "barra")]
    Bar,
    /// Solo con un aviso del escritorio.
    #[serde(rename = "sistema")]
    System,
    /// Las dos cosas.
    #[default]
    #[serde(rename = "las_dos")]
    Both,
}

impl Alert {
    pub const ALL: [Alert; 3] = [Alert::Bar, Alert::System, Alert::Both];

    /// Cómo se le nombra al usuario (se traduce al pintar).
    pub fn label(self) -> &'static str {
        match self {
            Alert::Bar => mark!("en la barra de estado"),
            Alert::System => mark!("con un aviso del sistema"),
            Alert::Both => mark!("en la barra y con un aviso del sistema"),
        }
    }

    pub fn in_bar(self) -> bool {
        matches!(self, Alert::Bar | Alert::Both)
    }

    pub fn in_system(self) -> bool {
        matches!(self, Alert::System | Alert::Both)
    }
}

/// Lo que se vio del fichero la última vez: con esto se decide si ha
/// cambiado.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snapshot {
    #[serde(rename = "tamano")]
    pub size: u64,
    /// Fecha de modificación (segundos Unix), si el servidor la da.
    #[serde(rename = "fecha")]
    pub mtime: Option<i64>,
    /// Suma SHA-256 del contenido; `None` si el fichero pasaba de
    /// [`MAX_CONTENT`] y no se calculó.
    #[serde(rename = "suma")]
    pub hash: Option<String>,
}

impl Snapshot {
    /// Se ha comprobado el contenido, no solo la fecha y el tamaño.
    pub fn hashed(&self) -> bool {
        self.hash.is_some()
    }
}

/// Un fichero vigilado, como lo define el usuario y como se guarda (con lo
/// último que se vio de él, para notar el cambio incluso entre dos
/// arranques de GodRemote).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Watched {
    pub id: Uuid,
    /// Equipo del árbol al que pertenece el fichero.
    #[serde(rename = "equipo")]
    pub host: Option<Uuid>,
    /// Ruta del fichero en el servidor.
    #[serde(rename = "ruta")]
    pub path: String,
    /// Segundos entre miradas.
    #[serde(rename = "cada")]
    pub every: u32,
    #[serde(rename = "aviso")]
    pub alert: Alert,
    #[serde(rename = "activo")]
    pub enabled: bool,
    /// Cuándo se miró la última vez (segundos Unix).
    #[serde(rename = "ultima")]
    pub last: Option<i64>,
    /// Cuándo se vio el último cambio (segundos Unix).
    #[serde(rename = "ultimo_cambio")]
    pub changed_at: Option<i64>,
    /// Lo último que se vio del fichero.
    #[serde(rename = "visto")]
    pub seen: Option<Snapshot>,
    /// La última mirada no encontró el fichero.
    #[serde(rename = "desaparecido")]
    pub gone: bool,
    /// La última mirada no se pudo hacer, con el motivo.
    #[serde(rename = "problema")]
    pub trouble: Option<String>,
}

impl Default for Watched {
    fn default() -> Self {
        Self {
            id: Uuid::nil(),
            host: None,
            path: String::new(),
            every: DEFAULT_EVERY,
            alert: Alert::default(),
            enabled: true,
            last: None,
            changed_at: None,
            seen: None,
            gone: false,
            trouble: None,
        }
    }
}

/// Deja un texto en una sola línea, sin caracteres de control y con un
/// largo máximo.
fn single_line(text: &str, max: usize) -> String {
    text.trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

impl Watched {
    /// Uno nuevo, para un fichero de un equipo.
    pub fn new(host: Option<Uuid>, path: String) -> Self {
        Self {
            id: Uuid::new_v4(),
            host,
            path,
            ..Default::default()
        }
    }

    /// Deja cada valor dentro de sus límites.
    pub fn sanitize(&mut self) {
        if self.id.is_nil() {
            self.id = Uuid::new_v4();
        }
        self.path = single_line(&self.path, MAX_PATH + 1);
        self.every = self.every.clamp(MIN_EVERY, MAX_EVERY);
        if let Some(trouble) = &mut self.trouble {
            *trouble = single_line(trouble, MAX_DETAIL);
        }
        if let Some(seen) = &mut self.seen {
            // La suma la calcula GodRemote: una que no lo parezca (un
            // fichero editado a mano) no vale para comparar nada.
            if !seen.hash.as_deref().is_none_or(is_sha256) {
                seen.hash = None;
            }
        }
    }

    /// Se puede guardar: tiene equipo y una ruta de un fichero.
    pub fn problem(&self) -> Option<&'static str> {
        let path = self.path.trim();
        if self.host.is_none() {
            Some(mark!("Falta el equipo"))
        } else if path.is_empty() {
            Some(mark!("Falta la ruta del fichero"))
        } else if path.chars().count() > MAX_PATH {
            Some(mark!("La ruta es demasiado larga"))
        } else if path.ends_with('/') {
            Some(mark!("Eso es una carpeta: se vigila un fichero"))
        } else {
            None
        }
    }

    /// Nombre del fichero, sin su carpeta (para la lista y los avisos).
    pub fn name(&self) -> &str {
        let path = self.path.trim_end_matches('/');
        path.rsplit('/')
            .find(|part| !part.is_empty())
            .unwrap_or(path)
    }

    /// Cuándo le toca la siguiente mirada (segundos Unix); `None` si está
    /// desactivado o no se puede mirar.
    pub fn next_run(&self) -> Option<i64> {
        if !self.enabled || self.problem().is_some() {
            return None;
        }
        Some(match self.last {
            // Nunca se ha mirado: le toca ya.
            None => 0,
            Some(last) => last.saturating_add(i64::from(self.every)),
        })
    }

    /// Le toca ahora.
    pub fn due(&self, now: i64) -> bool {
        self.next_run().is_some_and(|next| now >= next)
    }

    /// «cada 5 min», «cada 45 s».
    pub fn every_label(&self) -> String {
        trf!(
            "cada {tiempo}",
            tiempo = crate::checks::every_label(u64::from(self.every))
        )
    }

    /// Anota lo que se ha visto en esta mirada y devuelve qué ha pasado
    /// desde la anterior.
    pub fn record(&mut self, look: Look, now: i64) -> News {
        let news = self.judge(&look);
        self.last = Some(now);
        match look {
            Look::Seen(snapshot) => {
                self.seen = Some(snapshot);
                self.gone = false;
                self.trouble = None;
            }
            Look::Gone => {
                self.gone = true;
                self.trouble = None;
            }
            // Un problema no borra lo último que se sabía del fichero: en
            // cuanto se pueda volver a mirar, se compara con aquello.
            Look::Failed(detail) => self.trouble = Some(single_line(&detail, MAX_DETAIL)),
        }
        if news.is_change() {
            self.changed_at = Some(now);
        }
        news
    }

    /// Qué contaría esta mirada, sin anotarla.
    pub fn judge(&self, look: &Look) -> News {
        match look {
            Look::Failed(detail) => {
                if self.trouble.as_deref() == Some(detail.as_str()) {
                    News::SameTrouble
                } else {
                    News::Trouble(detail.clone())
                }
            }
            Look::Gone if self.gone => News::StillGone,
            Look::Gone => News::Gone,
            Look::Seen(now) => match &self.seen {
                // La primera mirada no avisa de nada: es el punto de
                // partida con el que se comparan las siguientes.
                None => News::First,
                Some(before) if self.gone => News::Back(changes(before, now)),
                Some(before) => {
                    let changes = changes(before, now);
                    if changes.is_empty() {
                        News::Same
                    } else {
                        News::Changed(changes)
                    }
                }
            },
        }
    }
}

/// Un texto que podría ser una suma SHA-256 nuestra.
fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.chars().all(|c| c.is_ascii_hexdigit())
}

/// Sanea la lista: cada fichero dentro de sus límites, sin los que no se
/// pueden mirar, sin identificadores repetidos, sin vigilar dos veces lo
/// mismo y sin pasar del tope.
pub fn sanitize(files: &mut Vec<Watched>) {
    let mut ids = BTreeSet::new();
    let mut seen = BTreeSet::new();
    files.retain_mut(|file| {
        file.sanitize();
        file.problem().is_none()
            && ids.insert(file.id)
            && seen.insert((file.host, file.path.clone()))
    });
    files.truncate(MAX_WATCHED);
}

/// Lee la lista guardada sin que un fichero ilegible (de otra versión, o
/// estropeado a mano) deje sin leer los demás: el que no se entiende se
/// descarta.
pub fn lenient<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Watched>, D::Error> {
    let serde_json::Value::Array(items) = serde_json::Value::deserialize(d)? else {
        return Ok(vec![]);
    };
    Ok(items
        .into_iter()
        .filter_map(|item| serde_json::from_value(item).ok())
        .collect())
}

/// Los ficheros a los que les toca y no se están mirando ya: nunca dos
/// miradas del mismo a la vez.
pub fn due_now(files: &[Watched], running: &BTreeSet<Uuid>, now: i64) -> Vec<Uuid> {
    files
        .iter()
        .filter(|file| file.due(now) && !running.contains(&file.id))
        .map(|file| file.id)
        .collect()
}

/// La lista de ficheros vigilados tal como se guarda.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Watchlist {
    #[serde(rename = "ficheros", deserialize_with = "lenient")]
    pub files: Vec<Watched>,
}

impl Watchlist {
    /// Lee la lista; una lista que no se entiende se queda vacía (nunca
    /// impide arrancar).
    pub fn load(path: &Path) -> Self {
        Self::read(path).map(|(list, _)| list).unwrap_or_default()
    }

    /// Lee la lista y dice cuántos ficheros no se entienden (se dejan fuera).
    /// Sin fichero está vacía; si no se entiende entero, es un error.
    pub fn read(path: &Path) -> Result<(Self, usize)> {
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Self::default(), 0));
            }
            Err(e) => return Err(e.into()),
        };
        let fields: serde_json::Map<_, _> = serde_json::from_slice(&data)?;
        let written = crate::damaged::written(fields.get("ficheros"));
        let mut list: Self = serde_json::from_value(fields.into())?;
        let left = written.saturating_sub(list.files.len());
        sanitize(&mut list.files);
        Ok((list, left))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::paths::write_private(path, &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    pub fn get(&self, id: Uuid) -> Option<&Watched> {
        self.files.iter().find(|file| file.id == id)
    }

    pub fn get_mut(&mut self, id: Uuid) -> Option<&mut Watched> {
        self.files.iter_mut().find(|file| file.id == id)
    }

    /// El que vigila ese mismo fichero de ese mismo equipo, si lo hay.
    pub fn find(&self, host: Option<Uuid>, path: &str) -> Option<&Watched> {
        self.files
            .iter()
            .find(|file| file.host == host && file.path == path)
    }
}

// ----------------------------------------------------------------------
// Qué cuenta como cambio
// ----------------------------------------------------------------------

/// En qué se diferencia lo que hay ahora de lo que había.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Otra fecha de modificación.
    Date { from: Option<i64>, to: Option<i64> },
    /// Otro tamaño.
    Size { from: u64, to: u64 },
    /// El contenido es otro (lo dice la suma): un cambio que puede dejar
    /// el mismo tamaño, o incluso la misma fecha.
    Content,
}

/// En qué se diferencian dos miradas. Vacío: el fichero está como estaba.
fn changes(before: &Snapshot, now: &Snapshot) -> Vec<Change> {
    let mut out = vec![];
    if before.mtime != now.mtime {
        out.push(Change::Date {
            from: before.mtime,
            to: now.mtime,
        });
    }
    if before.size != now.size {
        out.push(Change::Size {
            from: before.size,
            to: now.size,
        });
    }
    // Si de una de las dos veces no hay suma (el fichero pasaba del tope),
    // del contenido no se puede decir nada: solo cuentan fecha y tamaño.
    if let (Some(before), Some(now)) = (&before.hash, &now.hash)
        && before != now
    {
        out.push(Change::Content);
    }
    out
}

/// Qué ha pasado desde la mirada anterior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// Primera mirada: solo se anota cómo está el fichero.
    First,
    /// Sigue igual.
    Same,
    /// Ha cambiado.
    Changed(Vec<Change>),
    /// Ya no está (o ya no se puede leer).
    Gone,
    /// Seguía sin estar: ya se avisó.
    StillGone,
    /// Ha vuelto, con lo que haya cambiado mientras no estaba.
    Back(Vec<Change>),
    /// No se pudo mirar, con el motivo.
    Trouble(String),
    /// El mismo problema de la vez anterior: ya se avisó.
    SameTrouble,
}

impl News {
    /// Hay algo que contarle al usuario.
    pub fn worth_telling(&self) -> bool {
        !matches!(
            self,
            News::First | News::Same | News::StillGone | News::SameTrouble
        )
    }

    /// El fichero ha cambiado (o ha desaparecido): cuenta como novedad en
    /// la lista.
    pub fn is_change(&self) -> bool {
        matches!(self, News::Changed(_) | News::Gone | News::Back(_))
    }

    /// Es una mala noticia (se pinta en rojo).
    pub fn is_trouble(&self) -> bool {
        matches!(self, News::Gone | News::Trouble(_))
    }
}

/// Una fecha como se enseña; «se desconoce» si el servidor no la da.
fn when(secs: Option<i64>) -> String {
    match secs {
        Some(secs) => crate::ui::util::format_time(secs),
        None => tr("fecha desconocida").to_string(),
    }
}

/// Qué cambió, en una frase: «fecha, de … a …; tamaño, de … a …».
pub fn changes_text(changes: &[Change]) -> String {
    let parts: Vec<String> = changes
        .iter()
        .map(|change| match change {
            Change::Date { from, to } => trf!(
                "fecha, de {antes} a {ahora}",
                antes = when(*from),
                ahora = when(*to)
            ),
            Change::Size { from, to } => trf!(
                "tamaño, de {antes} a {ahora}",
                antes = crate::ui::util::format_size(*from),
                ahora = crate::ui::util::format_size(*to)
            ),
            Change::Content => tr("el contenido (la suma SHA-256 es otra)").to_string(),
        })
        .collect();
    parts.join("; ")
}

/// El aviso de una novedad: qué fichero, de qué equipo y qué ha cambiado.
/// `None` si no hay nada que contar.
pub fn news_text(news: &News, name: &str, host: &str, hashed: bool) -> Option<String> {
    let text = match news {
        News::First | News::Same | News::StillGone | News::SameTrouble => return None,
        News::Changed(changes) => trf!(
            "«{fichero}» de {equipo} ha cambiado: {cambios}",
            fichero = name,
            equipo = host,
            cambios = changes_text(changes)
        ),
        News::Gone => trf!(
            "«{fichero}» de {equipo} ya no está o no se puede leer",
            fichero = name,
            equipo = host
        ),
        News::Back(changes) if changes.is_empty() => trf!(
            "«{fichero}» de {equipo} ha vuelto, igual que estaba",
            fichero = name,
            equipo = host
        ),
        News::Back(changes) => trf!(
            "«{fichero}» de {equipo} ha vuelto, y ha cambiado: {cambios}",
            fichero = name,
            equipo = host,
            cambios = changes_text(changes)
        ),
        News::Trouble(detail) => {
            return Some(trf!(
                "«{fichero}» de {equipo} no se pudo mirar: {motivo}",
                fichero = name,
                equipo = host,
                motivo = detail.clone()
            ));
        }
    };
    // Sin suma, un cambio que deje la fecha y el tamaño como estaban no se
    // vería: conviene decirlo.
    if hashed {
        Some(text)
    } else {
        Some(format!(
            "{text} {}",
            tr(
                "(demasiado grande para comprobar el contenido: solo se miran la fecha y el tamaño)"
            )
        ))
    }
}

// ----------------------------------------------------------------------
// Las copias con las que se enseñan las diferencias
// ----------------------------------------------------------------------

/// Las dos copias de un fichero vigilado: la de ahora y la de antes del
/// último cambio, que es con la que se comparan las diferencias.
pub fn copy_paths(dir: &Path, id: Uuid) -> (PathBuf, PathBuf) {
    (
        dir.join(format!("{id}-actual.txt")),
        dir.join(format!("{id}-anterior.txt")),
    )
}

/// Guarda el contenido recién leído. Si ha cambiado, lo que había pasa a
/// ser «la copia anterior»: con ella se enseña qué ha cambiado.
pub fn keep_copy(dir: &Path, id: Uuid, bytes: &[u8], changed: bool) -> std::io::Result<()> {
    let (current, previous) = copy_paths(dir, id);
    if changed && current.exists() {
        std::fs::rename(&current, &previous)?;
    }
    // Un fichero de configuración puede llevar contraseñas: la copia se
    // guarda como todo lo demás, solo legible por el usuario.
    crate::paths::write_private(&current, bytes)
}

/// Olvida las copias de un fichero que se deja de vigilar.
pub fn forget_copies(dir: &Path, id: Uuid) {
    let (current, previous) = copy_paths(dir, id);
    let _ = std::fs::remove_file(current);
    let _ = std::fs::remove_file(previous);
}

// ----------------------------------------------------------------------
// Mirar el fichero
// ----------------------------------------------------------------------

/// Lo que se ha visto al mirar el fichero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Look {
    /// Está, y esto es lo que se ve de él.
    Seen(Snapshot),
    /// No está.
    Gone,
    /// No se pudo mirar, con el motivo.
    Failed(String),
}

/// Un fichero del que se puede saber la fecha y el tamaño y leer el
/// contenido, aquí o en un servidor.
pub trait Peek: Send + 'static {
    /// Lo que se sabe del fichero; `Ok(None)` si no está.
    fn stat(&mut self) -> impl Future<Output = Result<Option<Meta>>> + Send;
    /// Lee como mucho `max` bytes desde el principio.
    fn slurp(&mut self, max: u64) -> impl Future<Output = Result<Vec<u8>>> + Send;
}

/// Mira el fichero una vez: lo que se ve y, si se ha podido leer entero, su
/// contenido (para guardar la copia).
pub async fn inspect<P: Peek>(peek: &mut P, limit: u64) -> (Look, Option<Vec<u8>>) {
    let meta = match peek.stat().await {
        Ok(Some(meta)) => meta,
        Ok(None) => return (Look::Gone, None),
        Err(e) => return (Look::Failed(crate::sftp::shown_error(&e)), None),
    };
    match meta.kind {
        Kind::File | Kind::Symlink => {}
        Kind::Dir => {
            return (
                Look::Failed(tr("es una carpeta, no un fichero").to_string()),
                None,
            );
        }
        // Un dispositivo o una tubería no tienen un contenido que comparar.
        Kind::Other => {
            return (
                Look::Failed(tr("no es un fichero normal").to_string()),
                None,
            );
        }
    }
    let mtime = meta.mtime.map(i64::from);
    // El tamaño que anuncia el servidor no es de fiar: si dice que cabe, se
    // lee uno más del tope y así se sabe si de verdad cabía.
    if meta.size.unwrap_or(0) > limit {
        return (
            Look::Seen(Snapshot {
                size: meta.size.unwrap_or(0),
                mtime,
                hash: None,
            }),
            None,
        );
    }
    match peek.slurp(limit + 1).await {
        Ok(bytes) if bytes.len() as u64 > limit => (
            Look::Seen(Snapshot {
                size: meta.size.unwrap_or(bytes.len() as u64),
                mtime,
                hash: None,
            }),
            None,
        ),
        Ok(bytes) => {
            let snapshot = Snapshot {
                size: bytes.len() as u64,
                mtime,
                hash: Some(sha256(&bytes)),
            };
            (Look::Seen(snapshot), Some(bytes))
        }
        Err(e) => (Look::Failed(crate::sftp::shown_error(&e)), None),
    }
}

/// La suma SHA-256 de unos bytes, en hexadecimal.
pub fn sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Un fichero de este equipo (para vigilar algo de aquí y para las
/// pruebas).
pub struct LocalPeek {
    pub path: PathBuf,
}

impl Peek for LocalPeek {
    async fn stat(&mut self) -> Result<Option<Meta>> {
        let meta = match tokio::fs::symlink_metadata(&self.path).await {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let kind = if meta.is_dir() {
            Kind::Dir
        } else if meta.is_symlink() {
            Kind::Symlink
        } else if meta.is_file() {
            Kind::File
        } else {
            Kind::Other
        };
        let mtime = meta
            .modified()
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|since| since.as_secs().min(u64::from(u32::MAX)) as u32);
        Ok(Some(Meta {
            kind,
            size: Some(meta.len()),
            mtime,
            permissions: None,
            exact_mtime: true,
        }))
    }

    async fn slurp(&mut self, max: u64) -> Result<Vec<u8>> {
        let file = tokio::fs::File::open(&self.path).await?;
        let mut bytes = vec![];
        file.take(max).read_to_end(&mut bytes).await?;
        Ok(bytes)
    }
}

/// Un fichero de un servidor, con su propia conexión SFTP. Cada mirada abre
/// la suya y la cierra al terminar: vigilar un fichero no deja conexiones
/// abiertas (igual que una copia programada).
pub struct RemotePeek {
    path: String,
    endpoint: Box<Endpoint>,
    prompter: Prompter,
    fs: Option<Arc<SftpFs>>,
    entered: bool,
}

impl RemotePeek {
    pub fn new(path: String, endpoint: Box<Endpoint>, prompter: Prompter) -> Self {
        Self {
            path,
            endpoint,
            prompter,
            fs: None,
            entered: false,
        }
    }

    /// Si se ha podido entrar en el servidor, aunque luego haya fallado algo.
    pub fn entered(&self) -> bool {
        self.entered
    }

    /// `true` si el servidor dice que el fichero no existe.
    fn is_missing(error: &anyhow::Error) -> bool {
        error.chain().any(|cause| {
            matches!(
                cause.downcast_ref::<SftpError>(),
                Some(SftpError::Status(status))
                    if status.status_code == StatusCode::NoSuchFile
            )
        })
    }

    async fn connect(&mut self) -> Result<Arc<SftpFs>> {
        if self.fs.is_none() {
            let status = |_: String| {};
            let connected =
                crate::ssh::connect_endpoint(&self.endpoint, &self.prompter, &status).await?;
            self.entered = true;
            let channel = connected.handle.channel_open_session().await?;
            channel
                .request_subsystem(true, "sftp")
                .await
                .context(tr("El servidor no ofrece el subsistema SFTP"))?;
            let session = SftpSession::new(channel.into_stream())
                .await
                .map_err(|e| anyhow::anyhow!("{}", trf!("No se pudo iniciar SFTP: {e}", e)))?;
            self.fs = Some(Arc::new(SftpFs::new(
                Arc::new(session),
                Some(connected.handle),
            )));
        }
        Ok(self.fs.as_ref().expect("conectada").clone())
    }

    /// Cierra la conexión de forma ordenada.
    pub async fn hang_up(&mut self) {
        let Some(fs) = self.fs.take() else {
            return;
        };
        if let Some(handle) = &fs.handle {
            let goodbye = handle.disconnect(russh::Disconnect::ByApplication, "", "es");
            let _ = tokio::time::timeout(std::time::Duration::from_secs(3), goodbye).await;
        }
    }
}

impl Peek for RemotePeek {
    async fn stat(&mut self) -> Result<Option<Meta>> {
        let path = self.path.clone();
        let fs = self.connect().await?;
        // Sin seguir enlaces no se sabría el tamaño del fichero al que
        // apuntan; se mira el fichero de verdad.
        match fs.metadata(&path).await {
            Ok(meta) => Ok(Some(meta)),
            Err(e) if Self::is_missing(&e) => Ok(None),
            Err(e) => {
                self.fs = None;
                Err(e)
            }
        }
    }

    async fn slurp(&mut self, max: u64) -> Result<Vec<u8>> {
        let path = self.path.clone();
        let fs = self.connect().await?;
        let read = async {
            let reader = fs.open_read(&path, 0).await?;
            let mut bytes = vec![];
            reader.take(max).read_to_end(&mut bytes).await?;
            anyhow::Ok(bytes)
        }
        .await;
        if read.is_err() {
            self.fs = None;
        }
        read
    }
}

#[cfg(test)]
mod tests;
