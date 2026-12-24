//! Seguir un fichero que crece (un registro del servidor), como hace
//! `tail -F`, sin escribir nada en él.
//!
//! **Cómo se lee.** Por SFTP, desde el desplazamiento al que se había
//! llegado: cada vuelta se mira el tamaño del fichero y, si ha crecido, se
//! leen los bytes nuevos ([`fs::RemoteFs::open_read`] con un desplazamiento).
//! No se ejecuta ninguna orden en el servidor, así que la ruta viaja como un
//! argumento del protocolo y nunca dentro de una línea de shell; vale igual
//! para FTP (que también sabe leer desde un desplazamiento) y para los
//! ficheros de este equipo; y, sobre todo, se puede reconectar y seguir
//! justo donde iba, que es lo que se pierde al teclear `tail -F` en un
//! terminal. El precio es preguntar cada [`POLL`] en vez de que el servidor
//! avise.
//!
//! **Cortes y rotación.** Si falla la lectura se avisa en la propia ventana,
//! se vuelve a conectar y se sigue desde el mismo desplazamiento (salvo que
//! el servidor haya cambiado de clave: entonces se deja de seguir). Si el
//! fichero se queda más corto que lo ya leído (lo han truncado) o desaparece
//! y vuelve (lo han rotado), se dice y se empieza de nuevo por el principio.
//!
//! Lo que llega es texto ajeno: se le quitan los caracteres de control, se
//! acotan las líneas y solo se guardan las últimas (véase [`Buffer`]).

use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::StatusCode;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::root::RootAccess;
use super::sudo::RootSession;
use crate::i18n::tr;
use crate::ssh::{Endpoint, Prompter};
use crate::trf;

/// Líneas que se guardan: lo mínimo, lo de fábrica y lo máximo.
pub const MIN_LINES: u32 = 200;
pub const DEFAULT_LINES: u32 = 5_000;
pub const MAX_LINES: u32 = 200_000;
/// Caracteres que se guardan de cada línea; lo que pase se corta.
pub const MAX_LINE_CHARS: usize = 2_000;
/// Bytes que se leen de una vez.
pub const CHUNK: usize = 128 * 1024;
/// Bytes del final del fichero con los que se empieza (como `tail`).
pub const TAIL_BYTES: u64 = 64 * 1024;
/// Cada cuánto se mira si el fichero ha crecido.
pub const POLL: Duration = Duration::from_millis(1000);

/// Los tiempos del bucle; los de fábrica son los de la aplicación y las
/// pruebas los acortan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timing {
    /// Cada cuánto se mira si el fichero ha crecido.
    pub poll: Duration,
    /// Esperas entre intentos de reconexión; la última vale para las
    /// siguientes.
    pub retries: Vec<Duration>,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            poll: POLL,
            retries: [2, 5, 10, 20, 30]
                .into_iter()
                .map(Duration::from_secs)
                .collect(),
        }
    }
}

impl Timing {
    fn retry(&self, failures: u32) -> Duration {
        let last = self.retries.len().saturating_sub(1);
        self.retries
            .get((failures as usize).min(last))
            .copied()
            .unwrap_or(Duration::from_secs(30))
    }
}

// ----------------------------------------------------------------------
// Lo que se guarda de un fichero seguido
// ----------------------------------------------------------------------

/// De dónde sale una línea de la ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    /// Del fichero.
    Data,
    /// De GodRemote: un corte, una reconexión, una rotación.
    Notice,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub kind: LineKind,
    /// Aún no ha llegado su salto de línea: puede crecer.
    pub partial: bool,
}

/// Deja la línea en [`MAX_LINE_CHARS`] caracteres más los puntos
/// suspensivos. Una línea ya cortada tiene uno más que el tope: así se
/// reconoce y no se le añade nada más.
fn clamp_line(text: &mut String) {
    let mut count = 0;
    for (at, _) in text.char_indices() {
        count += 1;
        if count > MAX_LINE_CHARS {
            text.truncate(at);
            text.push('…');
            return;
        }
    }
}

/// Añade a una línea un trozo de texto del servidor, sin los caracteres de
/// control (un terminal los interpretaría; aquí solo se ven).
fn add_to_line(line: &mut String, part: &str) {
    if line.chars().count() > MAX_LINE_CHARS {
        // Ya está cortada: lo que venga detrás no se guarda.
        return;
    }
    for c in part.chars() {
        match c {
            '\r' => continue,
            '\t' => line.push('\t'),
            c if c.is_control() => line.push('·'),
            c => line.push(c),
        }
    }
    clamp_line(line);
}

/// Un texto del servidor en una sola línea, acotado y sin controles.
fn shown_line(text: &str) -> String {
    let mut out = String::new();
    add_to_line(&mut out, text);
    out
}

/// Las últimas líneas de un fichero seguido, con un tope: al pasarlo se van
/// las más viejas (como el historial del terminal).
#[derive(Debug)]
pub struct Buffer {
    lines: VecDeque<Line>,
    max: usize,
    /// Líneas que han llegado desde el principio (incluidas las que ya no
    /// se guardan).
    received: u64,
    /// Líneas que se han ido por el tope.
    dropped: u64,
    /// Líneas añadidas en toda la vida del montón, avisos incluidos: con
    /// esto se sabe, en pausa, hasta dónde se había visto.
    pushed: u64,
}

impl Buffer {
    pub fn new(max: u32) -> Self {
        Self {
            lines: VecDeque::new(),
            max: max.clamp(MIN_LINES, MAX_LINES) as usize,
            received: 0,
            dropped: 0,
            pushed: 0,
        }
    }

    pub fn lines(&self) -> &VecDeque<Line> {
        &self.lines
    }

    /// Líneas del fichero que han llegado (no las que se guardan).
    pub fn received(&self) -> u64 {
        self.received
    }

    /// Líneas que se han perdido por el tope.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Líneas añadidas en toda la vida del montón (avisos incluidos).
    pub fn pushed(&self) -> u64 {
        self.pushed
    }

    /// Número absoluto de la primera línea que se guarda.
    pub fn front(&self) -> u64 {
        self.pushed - self.lines.len() as u64
    }

    pub fn max(&self) -> usize {
        self.max
    }

    /// Cambia el tope (y recorta si hace falta).
    pub fn set_max(&mut self, max: u32) {
        self.max = max.clamp(MIN_LINES, MAX_LINES) as usize;
        self.trim();
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.received = 0;
        self.dropped = 0;
    }

    /// Añade una línea nueva (y quita las que sobren por el tope).
    fn push(&mut self, line: Line) {
        self.pushed += 1;
        self.lines.push_back(line);
        self.trim();
    }

    fn trim(&mut self) {
        while self.lines.len() > self.max {
            self.lines.pop_front();
            self.dropped += 1;
        }
    }

    /// Añade texto del fichero. Lo que no acabe en salto de línea queda como
    /// línea a medias y crecerá con lo siguiente que llegue.
    pub fn push_text(&mut self, text: &str) {
        let mut rest = text;
        loop {
            match rest.find('\n') {
                Some(end) => {
                    self.add(&rest[..end], true);
                    rest = &rest[end + 1..];
                }
                None => {
                    if !rest.is_empty() {
                        self.add(rest, false);
                    }
                    return;
                }
            }
        }
    }

    /// Un trozo de línea: alarga la que estaba a medias o empieza otra.
    fn add(&mut self, part: &str, complete: bool) {
        let growing = self
            .lines
            .back()
            .is_some_and(|line| line.partial && line.kind == LineKind::Data);
        if growing {
            let line = self.lines.back_mut().expect("hay una línea a medias");
            add_to_line(&mut line.text, part);
            line.partial = !complete;
        } else {
            self.received += 1;
            self.push(Line {
                text: shown_line(part),
                kind: LineKind::Data,
                partial: !complete,
            });
        }
    }

    /// Añade un aviso de GodRemote (no cuenta como línea del fichero).
    pub fn note(&mut self, text: impl Into<String>) {
        if let Some(line) = self.lines.back_mut() {
            line.partial = false;
        }
        self.push(Line {
            text: shown_line(&text.into()),
            kind: LineKind::Notice,
            partial: false,
        });
    }

    /// Texto de las líneas que pasan el filtro, para copiarlo o guardarlo.
    pub fn text(&self, filter: &str) -> String {
        let mut out = String::new();
        for line in self.visible(filter) {
            out.push_str(&line.text);
            out.push('\n');
        }
        out
    }

    /// Las líneas que se ven con este filtro. Los avisos se ven siempre.
    pub fn visible<'a>(&'a self, filter: &str) -> impl Iterator<Item = &'a Line> + 'a {
        let needle = crate::palette::normalize(filter.trim());
        self.lines.iter().filter(move |line| {
            needle.is_empty()
                || line.kind == LineKind::Notice
                || crate::palette::normalize(&line.text).contains(&needle)
        })
    }
}

// ----------------------------------------------------------------------
// De dónde se lee
// ----------------------------------------------------------------------

/// Un fichero del que se puede saber el tamaño y leer desde un
/// desplazamiento, aquí o en un servidor.
pub trait Source: Send + 'static {
    /// Tamaño del fichero; `Ok(None)` si no está (lo han rotado o borrado).
    fn size(&mut self) -> impl Future<Output = Result<Option<u64>>> + Send;
    /// Lee como mucho `max` bytes desde `offset`.
    fn read_at(&mut self, offset: u64, max: usize) -> impl Future<Output = Result<Vec<u8>>> + Send;
    /// Vuelve a abrir la conexión tras un corte (nada que hacer en local).
    fn revive(&mut self) -> impl Future<Output = Result<()>> + Send {
        async { Ok(()) }
    }
    /// Tras un fallo: no hay que volver a intentarlo, se deja de seguir.
    fn is_over(&self) -> bool {
        false
    }
}

/// Un fichero de este equipo.
pub struct LocalSource {
    pub path: PathBuf,
}

impl Source for LocalSource {
    async fn size(&mut self) -> Result<Option<u64>> {
        match tokio::fs::metadata(&self.path).await {
            Ok(meta) => Ok(Some(meta.len())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    async fn read_at(&mut self, offset: u64, max: usize) -> Result<Vec<u8>> {
        let mut file = tokio::fs::File::open(&self.path).await?;
        file.seek(std::io::SeekFrom::Start(offset)).await?;
        let mut buf = vec![0u8; max];
        let mut read = 0;
        while read < max {
            let n = file.read(&mut buf[read..]).await?;
            if n == 0 {
                break;
            }
            read += n;
        }
        buf.truncate(read);
        Ok(buf)
    }
}

/// Un fichero de un servidor, con su propia conexión SFTP: así se puede
/// volver a conectar sola cuando se cae, sin depender de la pestaña desde la
/// que se abrió.
pub struct RemoteSource {
    path: String,
    endpoint: Box<Endpoint>,
    prompter: Prompter,
    session: Option<SftpSession>,
}

impl RemoteSource {
    pub fn new(path: String, endpoint: Box<Endpoint>, prompter: Prompter) -> Self {
        Self {
            path,
            endpoint,
            prompter,
            session: None,
        }
    }

    /// `true` si el servidor dice que el fichero no existe.
    fn is_missing(error: &anyhow::Error) -> bool {
        error.chain().any(|cause| {
            matches!(
                cause.downcast_ref::<SftpError>(),
                Some(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile
            )
        })
    }

    async fn connect(&mut self) -> Result<&SftpSession> {
        if self.session.is_none() {
            let status = |_: String| {};
            // La primera conexión la acaba de pedir el usuario; las demás, tras
            // un corte, se hacen solas y ya no las espera nadie.
            let after = self.prompter.unattended();
            let prompter = std::mem::replace(&mut self.prompter, after);
            let connected =
                crate::ssh::connect_endpoint(&self.endpoint, &prompter, &status).await?;
            let channel = connected.handle.channel_open_session().await?;
            channel
                .request_subsystem(true, "sftp")
                .await
                .context(tr("El servidor no ofrece el subsistema SFTP"))?;
            let session = SftpSession::new(channel.into_stream())
                .await
                .map_err(|e| anyhow::anyhow!("{}", trf!("No se pudo iniciar SFTP: {e}", e)))?;
            self.session = Some(session);
        }
        Ok(self.session.as_ref().expect("conectada"))
    }
}

/// Tamaño de un fichero de un servidor; `None` si no está.
async fn remote_size(session: &SftpSession, path: &str) -> Result<Option<u64>> {
    match session.metadata(path).await {
        Ok(attrs) => Ok(Some(attrs.size.unwrap_or(0))),
        Err(e) => {
            let error = anyhow::Error::new(e);
            if RemoteSource::is_missing(&error) {
                Ok(None)
            } else {
                Err(error)
            }
        }
    }
}

/// Lee como mucho `max` bytes de un fichero de un servidor desde `offset`.
async fn remote_read(
    session: &SftpSession,
    path: &str,
    offset: u64,
    max: usize,
) -> Result<Vec<u8>> {
    let mut file = session.open(path).await?;
    if offset > 0 {
        file.seek(std::io::SeekFrom::Start(offset)).await?;
    }
    let mut buf = vec![0u8; max];
    let mut read = 0;
    while read < max {
        let n = file.read(&mut buf[read..]).await?;
        if n == 0 {
            break;
        }
        read += n;
    }
    buf.truncate(read);
    Ok(buf)
}

impl Source for RemoteSource {
    async fn size(&mut self) -> Result<Option<u64>> {
        let path = self.path.clone();
        let size = remote_size(self.connect().await?, &path).await;
        if size.is_err() {
            self.session = None;
        }
        size
    }

    async fn read_at(&mut self, offset: u64, max: usize) -> Result<Vec<u8>> {
        let path = self.path.clone();
        let read = remote_read(self.connect().await?, &path, offset, max).await;
        if read.is_err() {
            self.session = None;
        }
        read
    }

    async fn revive(&mut self) -> Result<()> {
        self.session = None;
        self.connect().await.map(|_| ())
    }
}

/// Un fichero de un servidor leído como root (véase [`super::root`]).
///
/// Si la sesión de root se acaba no se abre otra: sería elevarse sin que nadie
/// lo pida, y quizá con la pregunta de la contraseña en mitad de otra cosa. Se
/// deja de seguir y se dice.
pub struct RootSource {
    path: String,
    access: RootAccess,
    prompter: Prompter,
    root: Option<Arc<RootSession>>,
    over: bool,
}

impl RootSource {
    pub fn new(path: String, access: RootAccess, prompter: Prompter) -> Self {
        Self {
            path,
            access,
            prompter,
            root: None,
            over: false,
        }
    }

    /// La sesión de root: se consigue una vez, al empezar.
    async fn session(&mut self) -> Result<Arc<RootSession>> {
        if let Some(root) = &self.root {
            if root.is_open() {
                return Ok(root.clone());
            }
            self.over = true;
            let why = root.why_lost().await;
            let why = why.unwrap_or_else(|| tr("Se ha perdido la conexión").into());
            return Err(anyhow!("{why}"));
        }
        let opened = self.access.open(&self.prompter, &|_| {}, &|_| {}).await;
        self.over = opened.is_err();
        self.root = opened.as_ref().ok().cloned();
        opened
    }
}

impl Source for RootSource {
    async fn size(&mut self) -> Result<Option<u64>> {
        let root = self.session().await?;
        remote_size(&root.sftp, &self.path).await
    }

    async fn read_at(&mut self, offset: u64, max: usize) -> Result<Vec<u8>> {
        let root = self.session().await?;
        remote_read(&root.sftp, &self.path, offset, max).await
    }

    async fn revive(&mut self) -> Result<()> {
        self.session().await.map(|_| ())
    }

    fn is_over(&self) -> bool {
        self.over
    }
}

// ----------------------------------------------------------------------
// El bucle
// ----------------------------------------------------------------------

pub enum FollowEvent {
    /// Texto nuevo del fichero.
    Text(String),
    /// Un aviso de la propia ventana (corte, reconexión…).
    Note(String),
    /// El fichero se ha truncado o sustituido: lo de antes ya no vale.
    Restart(String),
    /// La tarea ha terminado (con el motivo, si fue un fallo).
    Closed(Option<String>),
}

/// Lo que la ventana guarda de la tarea que sigue un fichero. Al soltarlo,
/// la tarea se para.
pub struct FollowClient {
    pub events: std::sync::mpsc::Receiver<FollowEvent>,
    stop: Arc<AtomicBool>,
}

impl Drop for FollowClient {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Arranca la tarea que sigue un fichero y avisa de lo que va llegando.
pub fn spawn<S: Source>(
    rt: &tokio::runtime::Handle,
    source: S,
    max_bytes_at_start: u64,
    waker: crate::ssh::Waker,
) -> FollowClient {
    let (tx, rx) = std::sync::mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    rt.spawn(async move {
        let emit = move |ev| {
            let sent = tx.send(ev).is_ok();
            waker();
            sent
        };
        follow(source, max_bytes_at_start, &Timing::default(), &flag, &emit).await;
    });
    FollowClient { events: rx, stop }
}

/// Bytes que aún no forman caracteres completos: se guardan para el
/// siguiente trozo (un carácter puede partirse entre dos lecturas).
fn decode(buffer: &mut Vec<u8>, bytes: &[u8]) -> String {
    buffer.extend_from_slice(bytes);
    match std::str::from_utf8(buffer) {
        Ok(text) => {
            let text = text.to_string();
            buffer.clear();
            text
        }
        Err(e) => {
            let valid = e.valid_up_to();
            // Un carácter a medias al final espera; un byte que no es UTF-8
            // se cambia por el carácter de sustitución y se sigue.
            let keep = match e.error_len() {
                None => valid,
                Some(len) => valid + len,
            };
            let text = String::from_utf8_lossy(&buffer[..keep]).into_owned();
            buffer.drain(..keep);
            text
        }
    }
}

/// Si el fallo es que el servidor ha cambiado de clave o que no hay algoritmos
/// en común con él, lo cuenta y termina: no es un corte y reintentarlo no lo
/// arregla.
fn given_up(error: &anyhow::Error, emit: &impl Fn(FollowEvent) -> bool) -> bool {
    if !crate::changed_key::is_changed_key(error) && crate::old_algorithms::refused(error).is_none()
    {
        return false;
    }
    let text = crate::sftp::shown_error(error);
    let _ = emit(FollowEvent::Note(text.clone())) && emit(FollowEvent::Closed(Some(text)));
    true
}

/// Sigue el fichero hasta que se pide parar o no se puede avisar más.
/// `start_tail` son los bytes del final con los que se empieza.
pub async fn follow<S: Source>(
    mut source: S,
    start_tail: u64,
    timing: &Timing,
    stop: &AtomicBool,
    emit: &impl Fn(FollowEvent) -> bool,
) {
    let poll = timing.poll;
    let mut offset: Option<u64> = None;
    let mut pending: Vec<u8> = vec![];
    let mut failures = 0u32;
    let mut missing = false;
    let mut told: Option<String> = None;
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let size = match source.size().await {
            Ok(Some(size)) => size,
            Ok(None) => {
                if !missing {
                    missing = true;
                    told = None;
                    if !emit(FollowEvent::Note(
                        tr("El fichero ya no está: se espera a que vuelva.").into(),
                    )) {
                        return;
                    }
                }
                tokio::time::sleep(poll).await;
                continue;
            }
            Err(e) if source.is_over() => {
                emit(FollowEvent::Closed(Some(crate::sftp::shown_error(&e))));
                return;
            }
            Err(e) if given_up(&e, emit) => return,
            Err(e) => {
                let text = trf!(
                    "Se ha perdido la conexión: {error}",
                    error = crate::sftp::shown_error(&e)
                );
                if told.as_deref() != Some(text.as_str()) {
                    told = Some(text.clone());
                    if !emit(FollowEvent::Note(text)) {
                        return;
                    }
                }
                let wait = timing.retry(failures);
                failures += 1;
                tokio::time::sleep(wait).await;
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                match source.revive().await {
                    Ok(()) => {
                        failures = 0;
                        told = None;
                        let at = offset.unwrap_or(0);
                        if !emit(FollowEvent::Note(trf!(
                            "Conexión recuperada: se sigue desde el byte {at}.",
                            at
                        ))) {
                            return;
                        }
                    }
                    Err(e) if given_up(&e, emit) => return,
                    Err(_) => {}
                }
                continue;
            }
        };
        failures = 0;
        if missing {
            missing = false;
            told = None;
            pending.clear();
            offset = Some(0);
            if !emit(FollowEvent::Restart(
                tr("El fichero ha vuelto: se empieza de nuevo por el principio.").into(),
            )) {
                return;
            }
        }
        let mut at = match offset {
            // La primera vuelta empieza por el final, como `tail`.
            None => {
                let start = size.saturating_sub(start_tail);
                if start > 0
                    && !emit(FollowEvent::Note(
                        tr("Se empieza por el final del fichero; lo anterior no se ve.").into(),
                    ))
                {
                    return;
                }
                start
            }
            Some(at) if size < at => {
                pending.clear();
                if !emit(FollowEvent::Restart(
                    tr("El fichero se ha truncado o sustituido: se empieza de nuevo.").into(),
                )) {
                    return;
                }
                0
            }
            Some(at) => at,
        };
        // La primera lectura puede empezar en mitad de una línea: se tira.
        let mut drop_first = offset.is_none() && at > 0;
        offset = Some(at);
        while at < size {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let want = CHUNK.min((size - at) as usize);
            let bytes = match source.read_at(at, want).await {
                Ok(bytes) if bytes.is_empty() => break,
                Ok(bytes) => bytes,
                // (Se dice al volver a mirar el tamaño.)
                Err(_) if source.is_over() => break,
                Err(e) => {
                    let text = trf!(
                        "No se pudo leer: {error}",
                        error = crate::sftp::shown_error(&e)
                    );
                    if told.as_deref() != Some(text.as_str()) {
                        told = Some(text.clone());
                        if !emit(FollowEvent::Note(text)) {
                            return;
                        }
                    }
                    break;
                }
            };
            at += bytes.len() as u64;
            offset = Some(at);
            let mut text = decode(&mut pending, &bytes);
            if drop_first {
                match text.find('\n') {
                    Some(end) => {
                        text = text.split_off(end + 1);
                        drop_first = false;
                    }
                    // Todavía no hay una línea entera: se sigue tirando.
                    None => continue,
                }
            }
            if !text.is_empty() && !emit(FollowEvent::Text(text)) {
                return;
            }
        }
        tokio::time::sleep(poll).await;
    }
}

#[cfg(test)]
mod tests;
