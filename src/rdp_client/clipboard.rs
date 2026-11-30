//! Portapapeles compartido (texto y ficheros) sobre el canal CLIPRDR de
//! IronRDP.
//!
//! El canal vive dentro de la sesión de IronRDP y avisa de lo que ocurre con
//! [`ClipSignal`]; el bucle de la sesión se lo pasa a [`Clipboard`], que
//! decide qué contestar. El texto remoto se trae en cuanto se copia allí
//! (así la interfaz lo tiene ya en su portapapeles) y el local se sirve
//! cuando el remoto lo pide al pegar.
//!
//! Con ficheros (si el servidor los admite): de lo copiado en el remoto se
//! trae enseguida la lista, para que la interfaz ofrezca guardarlo, y los
//! datos solo cuando el usuario lo pide ([`super::files::Download`]); lo
//! que se ofrece desde este equipo se anuncia al remoto y se sirve cuando
//! allí se pega ([`super::files::Offer`]).

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use ironrdp_cliprdr::CliprdrClient;
use ironrdp_cliprdr::backend::CliprdrBackend;
use ironrdp_cliprdr::pdu::{
    ClipboardFormat, ClipboardFormatId, ClipboardFormatName, ClipboardGeneralCapabilityFlags,
    FileContentsFlags, FileContentsRequest, FileContentsResponse, FileDescriptor,
    FormatDataRequest, FormatDataResponse, LockDataId, OwnedFormatDataResponse,
};
use ironrdp_session::{ActiveStage, ActiveStageOutput};
use ironrdp_svc::SvcMessage;
use tokio::sync::mpsc;

use super::files::{self, Download, Offer, RemoteList, Served, Step};
use crate::desktop::files::{FileEvent, FileOrder};
use crate::i18n::tr;
use crate::trf;

/// Tope del texto de portapapeles aceptado del servidor (en bytes UTF-16).
const MAX_CLIPBOARD_BYTES: usize = 32 * 1024 * 1024;

/// Anota un paso del portapapeles en la traza del protocolo (con
/// `GODREMOTE_RDP_TRACE`). Nunca el contenido: solo tamaños y formatos.
fn trace(what: std::fmt::Arguments<'_>) {
    if super::tracing() {
        eprintln!("[rdp] portapapeles: {what}");
    }
}

/// Los formatos de una lista, para la traza: número y nombre (si lo tiene).
fn describe_formats(formats: &[ClipboardFormat]) -> String {
    formats
        .iter()
        .map(|format| match format.name() {
            Some(name) => format!("{} «{}»", format.id().value(), name.value()),
            None => format.id().value().to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Avisos del canal de portapapeles (que vive dentro de IronRDP) al bucle de
/// la sesión.
#[derive(Debug)]
pub(super) enum ClipSignal {
    /// El servidor espera nuestra lista de formatos (inicialización).
    Advertise,
    /// Capacidades negociadas: si el servidor admite ficheros.
    Negotiated {
        files: bool,
    },
    /// El remoto ha copiado algo: texto, ficheros (con el formato en que se
    /// pide su lista), ambas cosas o ninguna.
    RemoteCopy {
        text: bool,
        files: Option<ClipboardFormatId>,
    },
    /// El remoto pide nuestros datos en este formato.
    DataRequest(ClipboardFormatId),
    /// Respuesta del remoto a una petición de datos: su texto, si lo era y
    /// se pudo leer.
    Received(Option<String>),
    /// Lista de ficheros del remoto (vacía si eran demasiados: `count` dice
    /// cuántos), con el bloqueo de su portapapeles.
    RemoteFileList {
        files: Vec<FileDescriptor>,
        count: usize,
        clip_data_id: Option<u32>,
    },
    /// El remoto pide (parte de) un fichero de los ofrecidos.
    FileRequest(FileContentsRequest),
    /// Respuesta del remoto a una petición de contenido (`None`: error).
    FileContents {
        stream_id: u32,
        data: Option<Vec<u8>>,
    },
    /// El remoto ha aceptado (o no) la lista de formatos que le enviamos.
    FormatListAnswer(bool),
    /// El remoto bloquea (o desbloquea) lo que le ofrecimos.
    Lock(u32),
    Unlock(u32),
}

/// Extremo del canal CLIPRDR: solo reenvía lo que pasa al bucle de la sesión.
#[derive(Debug)]
pub(super) struct ClipChannel {
    tx: mpsc::UnboundedSender<ClipSignal>,
}

ironrdp_core::impl_as_any!(ClipChannel);

impl ClipChannel {
    pub(super) fn new(tx: mpsc::UnboundedSender<ClipSignal>) -> Self {
        Self { tx }
    }

    fn send(&self, signal: ClipSignal) {
        let _ = self.tx.send(signal);
    }
}

impl CliprdrBackend for ClipChannel {
    fn temporary_directory(&self) -> &str {
        // Solo lo usa la transferencia antigua de ficheros (por rutas), que
        // no se ofrece: los ficheros viajan por el propio canal.
        ".cliprdr"
    }

    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        // Ficheros por el canal, sin rutas absolutas, con bloqueo del
        // portapapeles (los datos siguen disponibles aunque se copie otra
        // cosa) y de más de 2 GB.
        ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
            | ClipboardGeneralCapabilityFlags::STREAM_FILECLIP_ENABLED
            | ClipboardGeneralCapabilityFlags::FILECLIP_NO_FILE_PATHS
            | ClipboardGeneralCapabilityFlags::CAN_LOCK_CLIPDATA
            | ClipboardGeneralCapabilityFlags::HUGE_FILE_SUPPORT_ENABLED
    }

    fn on_ready(&mut self) {}

    fn on_request_format_list(&mut self) {
        self.send(ClipSignal::Advertise);
    }

    fn on_format_list_response(&mut self, ok: bool) {
        self.send(ClipSignal::FormatListAnswer(ok));
    }

    fn on_process_negotiated_capabilities(&mut self, flags: ClipboardGeneralCapabilityFlags) {
        self.send(ClipSignal::Negotiated {
            files: flags.contains(ClipboardGeneralCapabilityFlags::STREAM_FILECLIP_ENABLED),
        });
    }

    fn on_remote_copy(&mut self, available_formats: &[ClipboardFormat]) {
        trace(format_args!(
            "el remoto anuncia una copia con {} formatos: {}",
            available_formats.len(),
            describe_formats(available_formats)
        ));
        let text = available_formats
            .iter()
            .any(|format| format.id() == ClipboardFormatId::CF_UNICODETEXT);
        let files = available_formats
            .iter()
            .find(|format| format.name() == Some(&ClipboardFormatName::FILE_LIST))
            .map(ClipboardFormat::id);
        self.send(ClipSignal::RemoteCopy { text, files });
    }

    fn on_format_data_request(&mut self, request: FormatDataRequest) {
        self.send(ClipSignal::DataRequest(request.format));
    }

    fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
        let text = (!response.is_error() && response.data().len() <= MAX_CLIPBOARD_BYTES)
            .then(|| response.to_unicode_string().ok())
            .flatten();
        self.send(ClipSignal::Received(text));
    }

    fn on_remote_file_list(&mut self, files: &[FileDescriptor], clip_data_id: Option<u32>) {
        // Con demasiadas entradas no se copia nada: se rechazará entera.
        let listed = if files.len() <= files::MAX_ENTRIES {
            files.to_vec()
        } else {
            Vec::new()
        };
        self.send(ClipSignal::RemoteFileList {
            files: listed,
            count: files.len(),
            clip_data_id,
        });
    }

    fn on_file_contents_request(&mut self, request: FileContentsRequest) {
        self.send(ClipSignal::FileRequest(request));
    }

    fn on_file_contents_response(&mut self, response: FileContentsResponse<'_>) {
        self.send(ClipSignal::FileContents {
            stream_id: response.stream_id(),
            data: (!response.is_error()).then(|| response.data().to_vec()),
        });
    }

    fn on_lock(&mut self, data_id: LockDataId) {
        self.send(ClipSignal::Lock(data_id.0));
    }

    fn on_unlock(&mut self, data_id: LockDataId) {
        self.send(ClipSignal::Unlock(data_id.0));
    }
}

/// Mensajes que hay que enviar por el canal de portapapeles.
pub(super) type ClipMessages = ironrdp_cliprdr::CliprdrSvcMessages<ironrdp_cliprdr::Client>;

/// Efecto de un aviso del canal o de una orden de la interfaz.
#[derive(Default)]
pub(super) struct ClipReply {
    /// Lo que hay que enviar al servidor.
    pub(super) messages: Option<ClipMessages>,
    /// Texto nuevo del portapapeles remoto, para la interfaz.
    pub(super) text: Option<String>,
    /// Avisos de ficheros, para la interfaz.
    pub(super) events: Vec<FileEvent>,
}

impl ClipReply {
    /// Los fallos del canal se ignoran: el portapapeles nunca debe tumbar la
    /// sesión.
    fn send(result: ironrdp_pdu::PduResult<ClipMessages>) -> Self {
        Self {
            messages: result.ok(),
            ..Self::default()
        }
    }

    fn event(event: FileEvent) -> Self {
        Self {
            events: vec![event],
            ..Self::default()
        }
    }

    fn notice(text: impl Into<String>, error: bool) -> Self {
        Self::event(FileEvent::Notice {
            text: text.into(),
            error,
        })
    }

    /// Añade mensajes que enviar (tras los que ya hubiera).
    fn and_send(mut self, result: ironrdp_pdu::PduResult<ClipMessages>) -> Self {
        let Ok(more) = result else {
            return self;
        };
        self.messages = Some(match self.messages.take() {
            None => more,
            Some(first) => {
                let mut all: Vec<SvcMessage> = first.into();
                all.extend(Vec::<SvcMessage>::from(more));
                all.into()
            }
        });
        self
    }
}

/// Qué se pidió al remoto en cada petición de datos aún sin respuesta (las
/// respuestas no dicen a qué petición contestan, pero llegan en orden).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Text,
    FileList,
}

/// Estado del portapapeles compartido.
pub(super) struct Clipboard {
    pub(super) enabled: bool,
    /// Texto del portapapeles local (lo que se sirve al remoto).
    local: Option<String>,
    /// Último texto recibido del remoto: si la interfaz nos lo devuelve como
    /// «texto local» es un eco y no se vuelve a anunciar.
    remote: Option<String>,
    /// Peticiones de datos enviadas al remoto y aún sin respuesta.
    asked: VecDeque<Asked>,
    /// Listas de formatos enviadas al remoto y aún sin respuesta: la oferta
    /// de ficheros de cada una, si lo era.
    advertised: VecDeque<Option<u64>>,
    /// El servidor admite ficheros.
    files_available: bool,
    /// Lo último copiado en el remoto, si eran ficheros.
    remote_files: Option<RemoteList>,
    next_list_id: u64,
    /// Descarga en curso.
    download: Option<Download>,
    /// Los últimos ficheros de este equipo ofrecidos al remoto: con ellos
    /// se atienden las peticiones sin bloqueo, mientras no se anuncie otra
    /// cosa desde aquí (aunque en el remoto se copie algo entretanto: puede
    /// estar pegándolos aún)…
    offer: Option<Arc<Offer>>,
    /// …si siguen en el portapapeles remoto…
    offer_live: bool,
    /// …el texto local que había al ofrecerlos (un «pegar» con ese mismo
    /// texto no debe sustituirlos: es el Ctrl+V con el que se pegan)…
    offer_text: Option<String>,
    /// …y las ofertas que el remoto ha bloqueado para seguir leyéndolas.
    locked: HashMap<u32, Arc<Offer>>,
    next_offer_id: u64,
    /// Listas de formatos enviadas al remoto y contestadas por él, desde el
    /// principio (para que la entrada espere a la respuesta: véase
    /// `pacing`).
    lists_sent: u64,
    lists_answered: u64,
}

impl Clipboard {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            local: None,
            remote: None,
            asked: VecDeque::new(),
            advertised: VecDeque::new(),
            files_available: false,
            remote_files: None,
            next_list_id: 1,
            download: None,
            offer: None,
            offer_live: false,
            offer_text: None,
            locked: HashMap::new(),
            next_offer_id: 1,
            lists_sent: 0,
            lists_answered: 0,
        }
    }

    /// Listas de formatos enviadas al remoto hasta ahora.
    pub(super) fn format_lists_sent(&self) -> u64 {
        self.lists_sent
    }

    /// Listas de formatos que el remoto ha contestado hasta ahora.
    pub(super) fn format_lists_answered(&self) -> u64 {
        self.lists_answered
    }

    /// Anota el texto local sin anunciarlo (aún no hay sesión): se ofrecerá
    /// al inicializarse el canal.
    pub(super) fn remember_local(&mut self, text: String) {
        if self.enabled {
            self.local = Some(text);
        }
    }

    fn formats(&self) -> Vec<ClipboardFormat> {
        if self.local.is_some() {
            vec![ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]
        } else {
            vec![]
        }
    }

    /// Anuncia al remoto el texto local (o nada).
    fn advertise_text(
        &mut self,
        cliprdr: &mut CliprdrClient,
    ) -> ironrdp_pdu::PduResult<ClipMessages> {
        let messages = cliprdr.initiate_copy(&self.formats())?;
        self.advertised.push_back(None);
        self.lists_sent += 1;
        trace(format_args!(
            "se anuncia al remoto {} (lista de formatos {})",
            match &self.local {
                Some(text) => format!("texto local de {} caracteres", text.chars().count()),
                None => "un portapapeles local vacío".to_string(),
            },
            self.lists_sent
        ));
        // Anunciar otra cosa retira los ficheros ofrecidos (IronRDP ya no
        // los atiende sin bloqueo; los bloqueados se siguen sirviendo).
        if let Some(offer) = self.offer.take() {
            trace(format_args!(
                "la oferta {} deja de estar en el portapapeles remoto (se anuncia otra cosa)",
                offer.id
            ));
        }
        self.offer_live = false;
        self.offer_text = None;
        Ok(messages)
    }

    /// Pide al remoto sus datos en un formato.
    fn ask(
        &mut self,
        what: Asked,
        format: ClipboardFormatId,
        cliprdr: &mut CliprdrClient,
    ) -> ironrdp_pdu::PduResult<ClipMessages> {
        // (Se anota antes: si no se puede enviar, IronRDP contesta al
        // momento con un fallo, que debe casar con esta petición.)
        self.asked.push_back(what);
        let result = cliprdr.initiate_paste(format);
        if result.is_err() {
            self.asked.pop_back();
        }
        result
    }

    /// El portapapeles local ha cambiado: se anuncia al remoto, que pedirá
    /// el texto cuando alguien pegue allí.
    pub(super) fn local_copy(
        &mut self,
        text: String,
        cliprdr: &mut CliprdrClient,
    ) -> Option<ClipMessages> {
        if !self.enabled {
            return None;
        }
        if self.remote.as_deref() == Some(text.as_str()) {
            trace(format_args!(
                "el texto local es el que llegó del remoto: no se vuelve a anunciar"
            ));
            return None;
        }
        // Es el texto que ya había al ofrecer ficheros: no ha cambiado nada
        // (es el Ctrl+V con el que se pegan en el remoto).
        if self.offer_live && self.offer_text.as_deref() == Some(text.as_str()) {
            trace(format_args!(
                "el texto local no ha cambiado desde que se ofrecieron ficheros: siguen ofrecidos"
            ));
            return None;
        }
        if self.offer_live {
            trace(format_args!(
                "el texto local ha cambiado desde que se ofrecieron ficheros: se anuncia el texto \
                 y los ficheros dejan de estar en el portapapeles remoto"
            ));
        }
        self.local = Some(text);
        self.remote = None;
        // Antes de estar listo, la lista se envía cuando la pide el servidor.
        if !cliprdr.is_ready() {
            trace(format_args!(
                "el canal aún no está listo: el texto local se anunciará al empezar"
            ));
            return None;
        }
        self.advertise_text(cliprdr).ok()
    }

    /// Atiende un aviso del canal.
    pub(super) fn on_signal(
        &mut self,
        signal: ClipSignal,
        cliprdr: &mut CliprdrClient,
    ) -> ClipReply {
        match signal {
            ClipSignal::Advertise => {
                trace(format_args!("el remoto está listo y pide nuestra lista"));
                ClipReply::send(self.advertise_text(cliprdr))
            }
            ClipSignal::Negotiated { files } => {
                trace(format_args!(
                    "capacidades negociadas; ficheros por el canal: {}",
                    if files { "sí" } else { "no" }
                ));
                self.files_available = files;
                ClipReply::event(FileEvent::Available(files))
            }
            ClipSignal::RemoteCopy { text, files } => {
                trace(format_args!(
                    "copia en el remoto: texto {}, lista de ficheros {}",
                    if text { "sí" } else { "no" },
                    match files {
                        Some(format) if self.files_available => {
                            format!("sí (formato {}, se pide)", format.value())
                        }
                        Some(_) => "sí (pero no se negoció)".to_string(),
                        None => "no".to_string(),
                    }
                ));
                let mut reply = ClipReply::default();
                // Lo ofrecido desde aquí ya no está en el portapapeles remoto,
                // pero se sigue sirviendo: el remoto puede estar pegándolo aún
                // (con bloqueo o sin él).
                if self.offer_live
                    && let Some(offer) = &self.offer
                {
                    trace(format_args!(
                        "la oferta {} deja de estar en el portapapeles remoto (allí se ha copiado \
                         otra cosa); se sigue sirviendo",
                        offer.id
                    ));
                }
                self.offer_live = false;
                self.offer_text = None;
                // Lo de antes ya no está en el portapapeles remoto (la
                // descarga en curso sigue: su bloqueo lo mantiene).
                if self.remote_files.take().is_some() {
                    reply.events.push(FileEvent::Remote(None));
                }
                // Si son ficheros, se trae ya la lista: así la interfaz puede
                // decir cuántos son.
                if let Some(format) = files.filter(|_| self.files_available) {
                    reply = reply.and_send(self.ask(Asked::FileList, format, cliprdr));
                }
                // Y el texto, también ya: así la interfaz lo tiene en su
                // portapapeles en cuanto se copia en el remoto.
                if text {
                    reply = reply.and_send(self.ask(
                        Asked::Text,
                        ClipboardFormatId::CF_UNICODETEXT,
                        cliprdr,
                    ));
                }
                reply
            }
            ClipSignal::DataRequest(format) => {
                let response = match (&self.local, format) {
                    (Some(text), ClipboardFormatId::CF_UNICODETEXT) => {
                        trace(format_args!(
                            "el remoto pega: pide el texto local (formato {}) y se le envían {} \
                             caracteres",
                            format.value(),
                            text.chars().count()
                        ));
                        OwnedFormatDataResponse::new_unicode_string(&to_remote_newlines(text))
                    }
                    _ => {
                        trace(format_args!(
                            "el remoto pide el formato {}, que no hay: se contesta con un error",
                            format.value()
                        ));
                        OwnedFormatDataResponse::new_error()
                    }
                };
                ClipReply::send(cliprdr.submit_format_data(response))
            }
            ClipSignal::Received(text) => {
                // Si contestaba a la lista de ficheros es que no se pudo
                // obtener: no hay nada que ofrecer.
                if self.asked.pop_front() == Some(Asked::FileList) {
                    trace(format_args!(
                        "el remoto no pudo dar la lista de ficheros copiados"
                    ));
                    return ClipReply::default();
                }
                let Some(text) = text else {
                    trace(format_args!(
                        "el remoto contestó sin texto (error) a la petición de texto"
                    ));
                    return ClipReply::default();
                };
                let text = to_local_newlines(text);
                // Si es lo que ya se tenía (de un lado o del otro) no hay
                // nada nuevo que contar.
                let known = [&self.local, &self.remote]
                    .iter()
                    .any(|held| held.as_deref() == Some(text.as_str()));
                trace(format_args!(
                    "llega del remoto el texto copiado: {} caracteres{}",
                    text.chars().count(),
                    if known {
                        " (ya se tenía: no se avisa a la interfaz)"
                    } else {
                        ""
                    }
                ));
                if known {
                    return ClipReply::default();
                }
                self.remote = Some(text.clone());
                ClipReply {
                    text: Some(text),
                    ..ClipReply::default()
                }
            }
            ClipSignal::RemoteFileList {
                files,
                count,
                clip_data_id,
            } => {
                trace(format_args!(
                    "llega del remoto la lista de ficheros copiados: {count} entradas{}",
                    match clip_data_id {
                        Some(id) => format!(", bloqueo {id}"),
                        None => String::new(),
                    }
                ));
                self.asked.pop_front();
                let id = self.next_list_id;
                self.next_list_id += 1;
                let list = if files.len() == count {
                    RemoteList::new(id, &files, clip_data_id)
                } else {
                    Err(trf!(
                        "El equipo remoto ha copiado demasiados ficheros ({count}; como mucho \
                         se admiten {max})",
                        count,
                        max = files::MAX_ENTRIES
                    ))
                };
                match list {
                    Ok(list) => {
                        let summary = list.summary();
                        self.remote_files = Some(list);
                        ClipReply::event(FileEvent::Remote(Some(summary)))
                    }
                    Err(text) => ClipReply::notice(text, true),
                }
            }
            ClipSignal::FileContents { stream_id, data } => {
                let Some(download) = &mut self.download else {
                    return ClipReply::default();
                };
                match download.on_response(stream_id, data.as_deref()) {
                    Some(step) => self.download_step(step, cliprdr),
                    None => ClipReply::default(),
                }
            }
            ClipSignal::FileRequest(request) => {
                // Con bloqueo, de lo que se ofrecía al bloquear; si no (o si
                // el bloqueo ya no se conoce), de lo último que se ofreció.
                let locked = request.data_id.and_then(|id| self.locked.get(&id));
                let offer = locked.or(self.offer.as_ref());
                let (response, served) = match offer {
                    Some(offer) => offer.serve(&request),
                    None => (
                        FileContentsResponse::new_error(request.stream_id),
                        Served::Error("no hay ficheros ofrecidos"),
                    ),
                };
                trace_request(&request, offer.map(|o| o.id), locked.is_some(), served);
                ClipReply::send(cliprdr.submit_file_contents(response))
            }
            ClipSignal::FormatListAnswer(ok) => {
                self.lists_answered += 1;
                let offered = self.advertised.pop_front().flatten();
                trace(format_args!(
                    "el remoto {} nuestra lista de formatos {}{}",
                    if ok { "acepta" } else { "RECHAZA" },
                    self.lists_answered,
                    match offered {
                        Some(id) => format!(" (la de la oferta {id})"),
                        None => String::new(),
                    }
                ));
                let current = self.offer.as_ref().map(|offer| offer.id);
                if offered.is_some() && !ok {
                    // (IronRDP ya ha retirado su lista: la de la oferta en
                    // curso, si era esa.)
                    if offered == current {
                        self.offer = None;
                        self.offer_live = false;
                        self.offer_text = None;
                    }
                    return ClipReply::notice(
                        tr("El equipo remoto no aceptó los ficheros ofrecidos"),
                        true,
                    );
                }
                ClipReply::default()
            }
            ClipSignal::Lock(id) => {
                match &self.offer {
                    Some(offer) if self.locked.len() < ironrdp_cliprdr::MAX_LOCKED_FILE_LISTS => {
                        trace(format_args!(
                            "el remoto bloquea lo ofrecido: bloqueo {id} → oferta {}",
                            offer.id
                        ));
                        self.locked.insert(id, offer.clone());
                    }
                    Some(_) => trace(format_args!(
                        "el remoto bloquea lo ofrecido (bloqueo {id}), pero ya hay {} bloqueos: \
                         se atenderá con la oferta en curso",
                        self.locked.len()
                    )),
                    None => trace(format_args!(
                        "el remoto bloquea (bloqueo {id}) sin que haya ficheros ofrecidos"
                    )),
                }
                ClipReply::default()
            }
            ClipSignal::Unlock(id) => {
                if let Some(offer) = self.locked.remove(&id) {
                    trace(format_args!(
                        "el remoto desbloquea lo ofrecido: bloqueo {id} (oferta {})",
                        offer.id
                    ));
                }
                ClipReply::default()
            }
        }
    }

    /// Atiende una orden de la interfaz sobre ficheros.
    pub(super) fn file_order(
        &mut self,
        order: FileOrder,
        cliprdr: &mut CliprdrClient,
    ) -> ClipReply {
        if !self.enabled || !self.files_available {
            return ClipReply::notice(
                tr("Este servidor no admite ficheros en el portapapeles"),
                true,
            );
        }
        if !cliprdr.is_ready() {
            return ClipReply::notice(
                tr(
                    "El portapapeles del equipo remoto aún no está listo: vuelve a intentarlo en \
                     unos segundos",
                ),
                true,
            );
        }
        match order {
            FileOrder::Save {
                list,
                folder,
                overwrite,
            } => {
                if self.download.is_some() {
                    return ClipReply::notice(tr("Ya hay una descarga en curso"), true);
                }
                let Some(remote) = self.remote_files.as_ref().filter(|r| r.id == list) else {
                    return ClipReply::notice(
                        tr("Lo copiado en el equipo remoto ha cambiado: vuelve a intentarlo"),
                        true,
                    );
                };
                match Download::new(remote, &folder, overwrite) {
                    Ok(mut download) => {
                        let step = download.advance();
                        self.download = Some(download);
                        self.download_step(step, cliprdr)
                    }
                    Err(text) => ClipReply::notice(text, true),
                }
            }
            FileOrder::Cancel => match self.download.take() {
                Some(download) => {
                    let mut reply = ClipReply::notice(download.cancel(), false);
                    reply.events.push(FileEvent::Progress(None));
                    reply
                }
                None => ClipReply::default(),
            },
            FileOrder::Offer { paths, local_text } => {
                let (mut offer, descriptors) = match Offer::new(&paths) {
                    Ok(pair) => pair,
                    Err(text) => {
                        trace(format_args!("no se pueden ofrecer los ficheros: {text}"));
                        return ClipReply::notice(text, true);
                    }
                };
                offer.id = self.next_offer_id;
                self.next_offer_id += 1;
                let messages = match cliprdr.initiate_file_copy(descriptors) {
                    Ok(messages) => messages,
                    Err(e) => {
                        return ClipReply::notice(
                            trf!(
                                "No se pudieron ofrecer los ficheros: {error}",
                                error = e.to_string()
                            ),
                            true,
                        );
                    }
                };
                self.advertised.push_back(Some(offer.id));
                self.lists_sent += 1;
                let count = offer.file_count();
                trace(format_args!(
                    "oferta {}: se ofrecen al remoto {count} ficheros y {} carpetas, {} bytes en \
                     total (lista de formatos {}); {} fuera, {} renombrados; texto local al \
                     ofrecerlos: {}; bloqueos del remoto aún vivos: {}",
                    offer.id,
                    offer.folder_count(),
                    offer.total_bytes,
                    self.lists_sent,
                    offer.skipped,
                    offer.renamed,
                    match &local_text {
                        Some(text) => format!("{} caracteres", text.chars().count()),
                        None => "ninguno".to_string(),
                    },
                    self.locked.len()
                ));
                let skipped = offer.skipped;
                self.offer = Some(Arc::new(offer));
                self.offer_live = true;
                // El texto local deja de estar en el portapapeles remoto; el
                // que había se recuerda para reconocer el Ctrl+V de pegar.
                self.offer_text = local_text;
                self.local = None;
                self.remote = None;
                let mut text = match count {
                    1 => tr(
                        "1 fichero copiado al portapapeles remoto: pégalo allí con Ctrl+V (por \
                         ejemplo, en el Explorador de Windows).",
                    )
                    .to_string(),
                    n => trf!(
                        "{n} ficheros copiados al portapapeles remoto: pégalos allí con Ctrl+V \
                         (por ejemplo, en el Explorador de Windows).",
                        n
                    ),
                };
                if skipped > 0 {
                    text.push(' ');
                    text.push_str(&trf!(
                        "Se han dejado fuera {skipped} (enlaces o nombres demasiado largos).",
                        skipped
                    ));
                }
                let mut reply = ClipReply::notice(text, false);
                reply.messages = Some(messages);
                reply
            }
        }
    }

    /// Lo que toca tras un paso de la descarga.
    fn download_step(&mut self, step: Step, cliprdr: &mut CliprdrClient) -> ClipReply {
        match step {
            Step::Request(request) => match cliprdr.request_file_contents(request) {
                Ok(messages) => {
                    let mut reply = ClipReply {
                        messages: Some(messages),
                        ..ClipReply::default()
                    };
                    if let Some(progress) = self.download.as_mut().and_then(|d| d.progress(false)) {
                        reply.events.push(FileEvent::Progress(Some(progress)));
                    }
                    reply
                }
                // IronRDP la rechaza (y avisará de un fallo con ese mismo
                // identificador, que ya no se esperará).
                Err(e) => {
                    let folder = self
                        .download
                        .take()
                        .map(|d| d.folder().display().to_string())
                        .unwrap_or_default();
                    let mut reply = ClipReply::notice(
                        trf!(
                            "No se pudo pedir un fichero al equipo remoto ({error}); la descarga \
                             en {folder} se ha detenido",
                            error = e.to_string(),
                            folder
                        ),
                        true,
                    );
                    reply.events.push(FileEvent::Progress(None));
                    reply
                }
            },
            Step::Done { text, error } => {
                self.download = None;
                let mut reply = ClipReply::notice(text, error);
                reply.events.push(FileEvent::Progress(None));
                reply
            }
        }
    }

    /// ¿Hay una descarga en curso? (Para las pruebas.)
    #[cfg(test)]
    fn downloading(&self) -> bool {
        self.download.is_some()
    }
}

/// Anota en la traza una petición de contenido del remoto y lo que se le
/// contestó. De cada fichero grande (se pide a trozos) solo la primera
/// petición, la última y las que no salgan bien.
fn trace_request(request: &FileContentsRequest, offer: Option<u64>, locked: bool, served: Served) {
    if !super::tracing() {
        return;
    }
    let source = match (offer, request.data_id) {
        (Some(offer), Some(id)) if locked => format!("oferta {offer}, bloqueo {id}"),
        (Some(offer), Some(id)) => format!("oferta {offer}; bloqueo {id} desconocido"),
        (Some(offer), None) => format!("oferta {offer}, sin bloqueo"),
        (None, _) => "sin oferta".to_string(),
    };
    let what = format!(
        "fichero {} ({source}; flujo {})",
        request.index, request.stream_id
    );
    match served {
        Served::Size(size) => trace(format_args!(
            "el remoto pide el tamaño del {what}: {size} bytes"
        )),
        Served::Data { len, size } => {
            let asked = request.requested_size as usize;
            let end = request.position.saturating_add(len as u64);
            if len < asked && end < size {
                trace(format_args!(
                    "el remoto pide {asked} bytes del {what} desde {}: se le dan solo {len} \
                     (¡menos de lo pedido sin llegar al final!)",
                    request.position
                ));
            } else if end >= size {
                trace(format_args!(
                    "el remoto lee hasta el final el {what}: {len} bytes desde {} ({size} en total)",
                    request.position
                ));
            } else if request.position == 0 {
                trace(format_args!(
                    "el remoto empieza a leer el {what}: {asked} bytes de {size}"
                ));
            }
        }
        Served::Error(why) => trace(format_args!(
            "el remoto pide {} del {what}: se contesta con un error ({why})",
            if request.flags.contains(FileContentsFlags::SIZE) {
                "el tamaño".to_string()
            } else {
                format!(
                    "{} bytes desde {}",
                    request.requested_size, request.position
                )
            }
        )),
    }
}

/// Aplica una operación al canal de portapapeles de la sesión y prepara el
/// envío de lo que produzca.
pub(super) fn with_cliprdr(
    stage: &mut ActiveStage,
    operation: impl FnOnce(&mut CliprdrClient) -> Option<ClipMessages>,
) -> Vec<ActiveStageOutput> {
    let Some(messages) = stage
        .get_svc_processor_mut::<CliprdrClient>()
        .and_then(operation)
    else {
        return Vec::new();
    };
    match stage.process_svc_processor_messages(messages) {
        Ok(data) if !data.is_empty() => vec![ActiveStageOutput::ResponseFrame(data)],
        _ => Vec::new(),
    }
}

/// Windows espera los saltos de línea como CR+LF.
fn to_remote_newlines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut previous = '\0';
    for c in text.chars() {
        if c == '\n' && previous != '\r' {
            out.push('\r');
        }
        out.push(c);
        previous = c;
    }
    out
}

/// Fuera de Windows, los CR+LF del remoto pasan a ser saltos sencillos.
fn to_local_newlines(text: String) -> String {
    if cfg!(windows) {
        text
    } else {
        text.replace("\r\n", "\n")
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use ironrdp_cliprdr::CliprdrServer;
    use ironrdp_cliprdr::pdu::{ClipboardFileAttributes, FileContentsFlags};
    use ironrdp_svc::{SvcMessage, SvcProcessor as _};

    use super::*;
    use crate::desktop::files::RemoteFiles;

    /// Lo que ve el extremo «servidor» del canal de portapapeles.
    #[derive(Debug, Default)]
    struct ServerLog {
        /// Formatos anunciados por el cliente en cada copia.
        copies: Vec<Vec<ClipboardFormat>>,
        /// Formatos que el cliente ha pedido.
        requests: Vec<ClipboardFormatId>,
        /// Datos recibidos del cliente (`None`: respondió con un error).
        data: Vec<Option<String>>,
        /// Listas de ficheros recibidas del cliente.
        file_lists: Vec<Vec<FileDescriptor>>,
        /// Peticiones de contenido del cliente, por atender.
        file_requests: VecDeque<FileContentsRequest>,
        /// Respuestas de contenido del cliente.
        file_responses: Vec<(u32, Option<Vec<u8>>)>,
        /// Bloqueos que ha pedido el cliente.
        locks: Vec<u32>,
    }

    #[derive(Debug)]
    struct ServerSide {
        log: Arc<Mutex<ServerLog>>,
        flags: ClipboardGeneralCapabilityFlags,
    }

    ironrdp_core::impl_as_any!(ServerSide);

    impl CliprdrBackend for ServerSide {
        fn temporary_directory(&self) -> &str {
            ""
        }

        fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
            self.flags
        }

        fn on_ready(&mut self) {}

        fn on_request_format_list(&mut self) {}

        fn on_process_negotiated_capabilities(&mut self, _: ClipboardGeneralCapabilityFlags) {}

        fn on_remote_copy(&mut self, available_formats: &[ClipboardFormat]) {
            self.log
                .lock()
                .unwrap()
                .copies
                .push(available_formats.to_vec());
        }

        fn on_format_data_request(&mut self, request: FormatDataRequest) {
            self.log.lock().unwrap().requests.push(request.format);
        }

        fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
            let text = (!response.is_error()).then(|| response.to_unicode_string().unwrap());
            self.log.lock().unwrap().data.push(text);
        }

        fn on_remote_file_list(&mut self, files: &[FileDescriptor], _: Option<u32>) {
            self.log.lock().unwrap().file_lists.push(files.to_vec());
        }

        fn on_file_contents_request(&mut self, request: FileContentsRequest) {
            self.log.lock().unwrap().file_requests.push_back(request);
        }

        fn on_file_contents_response(&mut self, response: FileContentsResponse<'_>) {
            let data = (!response.is_error()).then(|| response.data().to_vec());
            self.log
                .lock()
                .unwrap()
                .file_responses
                .push((response.stream_id(), data));
        }

        fn on_lock(&mut self, id: LockDataId) {
            self.log.lock().unwrap().locks.push(id.0);
        }

        fn on_unlock(&mut self, _: LockDataId) {}
    }

    /// Un canal de portapapeles completo en memoria: nuestro extremo cliente
    /// (con su estado) frente al extremo servidor de IronRDP.
    struct Wire {
        client: CliprdrClient,
        server: CliprdrServer,
        clip: Clipboard,
        signals: mpsc::UnboundedReceiver<ClipSignal>,
        log: Arc<Mutex<ServerLog>>,
        /// Textos que se habrían avisado a la interfaz.
        emitted: Vec<String>,
        /// Avisos de ficheros que se habrían dado a la interfaz.
        events: Vec<FileEvent>,
        /// Bloqueos que ha pedido el servidor (de lo que ofrece el cliente).
        server_locks: Vec<u32>,
    }

    impl Wire {
        fn new() -> Self {
            Self::with_server_flags(ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES)
        }

        /// Un servidor que admite ficheros, como Windows.
        fn with_files() -> Self {
            Self::with_server_flags(
                ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
                    | ClipboardGeneralCapabilityFlags::STREAM_FILECLIP_ENABLED
                    | ClipboardGeneralCapabilityFlags::FILECLIP_NO_FILE_PATHS
                    | ClipboardGeneralCapabilityFlags::CAN_LOCK_CLIPDATA
                    | ClipboardGeneralCapabilityFlags::HUGE_FILE_SUPPORT_ENABLED,
            )
        }

        fn with_server_flags(flags: ClipboardGeneralCapabilityFlags) -> Self {
            let (tx, signals) = mpsc::unbounded_channel();
            let log = Arc::new(Mutex::new(ServerLog::default()));
            Self {
                client: CliprdrClient::new(Box::new(ClipChannel { tx })),
                server: CliprdrServer::new(Box::new(ServerSide {
                    log: log.clone(),
                    flags,
                })),
                clip: Clipboard::new(true),
                signals,
                log,
                emitted: vec![],
                events: vec![],
                server_locks: vec![],
            }
        }

        /// Inicializa el canal.
        fn start(&mut self) {
            let hello = self.server.start().unwrap();
            self.deliver_to_client(hello);
            assert!(self.client.is_ready());
        }

        fn deliver_to_server(&mut self, messages: Vec<SvcMessage>) {
            for message in messages {
                let payload = message.encode_unframed_pdu().unwrap();
                let replies = self.server.process(&payload).unwrap();
                self.deliver_to_client(replies);
            }
        }

        fn deliver_to_client(&mut self, messages: Vec<SvcMessage>) {
            for message in messages {
                let payload = message.encode_unframed_pdu().unwrap();
                let replies = self.client.process(&payload).unwrap();
                self.deliver_to_server(replies);
            }
            self.drain_signals();
        }

        /// Lo que haría el bucle de la sesión con los avisos del canal.
        fn drain_signals(&mut self) {
            while let Ok(signal) = self.signals.try_recv() {
                if let ClipSignal::Lock(id) = signal {
                    self.server_locks.push(id);
                }
                let reply = self.clip.on_signal(signal, &mut self.client);
                self.apply(reply);
            }
        }

        fn apply(&mut self, reply: ClipReply) {
            self.emitted.extend(reply.text);
            self.events.extend(reply.events);
            if let Some(messages) = reply.messages {
                self.deliver_to_server(messages.into());
            }
        }

        /// Una orden de la interfaz sobre ficheros.
        fn order(&mut self, order: FileOrder) {
            let reply = self.clip.file_order(order, &mut self.client);
            self.apply(reply);
            self.drain_signals();
        }

        /// El remoto pega: pide el texto del portapapeles del cliente.
        fn remote_paste(&mut self, format: ClipboardFormatId) -> Option<String> {
            let request = self.server.initiate_paste(format).unwrap();
            self.deliver_to_client(request.into());
            self.log.lock().unwrap().data.pop().expect("sin respuesta")
        }

        /// El remoto copia algo en estos formatos.
        fn remote_copy(&mut self, formats: &[ClipboardFormatId]) {
            let formats: Vec<_> = formats.iter().copied().map(ClipboardFormat::new).collect();
            self.remote_copy_formats(&formats);
        }

        fn remote_copy_formats(&mut self, formats: &[ClipboardFormat]) {
            let list = self.server.initiate_copy(formats).unwrap();
            self.deliver_to_client(list.into());
        }

        /// El remoto copia ficheros (como el Explorador de Windows): el
        /// extremo servidor de IronRDP sirve él mismo la lista.
        fn remote_copies_files(&mut self, files: Vec<FileDescriptor>) {
            let list = self.server.initiate_file_copy(files).unwrap();
            self.deliver_to_client(list.into());
        }

        /// El remoto entrega el texto que el cliente le ha pedido.
        fn remote_delivers(&mut self, text: &str) {
            let data = self
                .server
                .submit_format_data(OwnedFormatDataResponse::new_unicode_string(text))
                .unwrap();
            self.deliver_to_client(data.into());
        }

        /// El remoto atiende las peticiones de contenido con estos ficheros
        /// (por posición en la lista), hasta que el cliente deja de pedir.
        fn remote_serves(&mut self, files: &[&[u8]]) -> Vec<FileContentsRequest> {
            let mut served = Vec::new();
            loop {
                let Some(request) = self.log.lock().unwrap().file_requests.pop_front() else {
                    return served;
                };
                let data = files[request.index as usize];
                let response = if request.flags.contains(FileContentsFlags::SIZE) {
                    FileContentsResponse::new_size_response(request.stream_id, data.len() as u64)
                } else {
                    let start = request.position as usize;
                    let end = (start + request.requested_size as usize).min(data.len());
                    FileContentsResponse::new_data_response(
                        request.stream_id,
                        data[start..end].to_vec(),
                    )
                };
                let messages = self.server.submit_file_contents(response).unwrap();
                served.push(request);
                self.deliver_to_client(messages.into());
            }
        }

        fn local_copy(&mut self, text: &str) -> bool {
            match self.clip.local_copy(text.into(), &mut self.client) {
                Some(messages) => {
                    self.deliver_to_server(messages.into());
                    true
                }
                None => false,
            }
        }

        fn last_remote_files(&self) -> Option<RemoteFiles> {
            self.events.iter().rev().find_map(|event| match event {
                FileEvent::Remote(files) => Some(files.clone()),
                _ => None,
            })?
        }

        fn notices(&self) -> Vec<(String, bool)> {
            self.events
                .iter()
                .filter_map(|event| match event {
                    FileEvent::Notice { text, error } => Some((text.clone(), *error)),
                    _ => None,
                })
                .collect()
        }
    }

    fn ids(formats: &[ClipboardFormat]) -> Vec<ClipboardFormatId> {
        formats.iter().map(ClipboardFormat::id).collect()
    }

    #[test]
    fn clipboard_text_travels_both_ways() {
        const TEXT: ClipboardFormatId = ClipboardFormatId::CF_UNICODETEXT;
        const IMAGE: ClipboardFormatId = ClipboardFormatId::CF_DIB;
        let mut wire = Wire::new();
        let copies = |wire: &Wire| -> Vec<Vec<ClipboardFormatId>> {
            wire.log
                .lock()
                .unwrap()
                .copies
                .iter()
                .map(|c| ids(c))
                .collect()
        };

        // Texto local conocido antes de conectar: se anuncia al inicializar
        // el canal (antes, una copia local no envía nada).
        assert!(!wire.local_copy("previo"));
        wire.start();
        assert_eq!(copies(&wire), [[TEXT]]);
        assert_eq!(wire.remote_paste(TEXT).as_deref(), Some("previo"));
        // Este servidor no admite ficheros.
        assert_eq!(wire.events, [FileEvent::Available(false)]);

        // Copia local: se anuncia y se sirve con los saltos de Windows.
        assert!(wire.local_copy("uno\ndos ñ€😀"));
        assert_eq!(copies(&wire), [[TEXT], [TEXT]]);
        assert_eq!(wire.remote_paste(TEXT).as_deref(), Some("uno\r\ndos ñ€😀"));
        // Un formato que no se ofrece se contesta con un error.
        assert_eq!(wire.remote_paste(IMAGE), None);

        // El remoto copia texto: se trae enseguida y se avisa a la interfaz.
        wire.remote_copy(&[IMAGE, TEXT]);
        assert_eq!(wire.log.lock().unwrap().requests, [TEXT]);
        wire.remote_delivers("remoto ñ\r\nfin");
        let expected = if cfg!(windows) {
            "remoto ñ\r\nfin"
        } else {
            "remoto ñ\nfin"
        };
        assert_eq!(wire.emitted, [expected]);
        // La interfaz lo pone en su portapapeles y nos lo devuelve como
        // «texto local»: es un eco y no se vuelve a anunciar.
        assert!(!wire.local_copy(expected));
        assert_eq!(copies(&wire).len(), 2);
        // El remoto vuelve a copiar lo mismo: no hay nada nuevo que avisar.
        wire.remote_copy(&[TEXT]);
        wire.remote_delivers("remoto ñ\r\nfin");
        assert_eq!(wire.emitted.len(), 1);

        // El remoto copia algo que no es texto: no se pide nada.
        wire.remote_copy(&[IMAGE]);
        assert_eq!(wire.log.lock().unwrap().requests, [TEXT, TEXT]);

        // Una copia local posterior (aunque repita un texto remoto antiguo
        // tras otra distinta) sí se anuncia.
        assert!(wire.local_copy("otra"));
        assert!(wire.local_copy(expected));
        assert_eq!(copies(&wire).len(), 4);
        assert_eq!(wire.remote_paste(TEXT).as_deref(), Some("remoto ñ\r\nfin"));
        // Y si el remoto ofrece de vuelta ese mismo texto, tampoco es nuevo.
        wire.remote_copy(&[TEXT]);
        wire.remote_delivers("remoto ñ\r\nfin");
        assert_eq!(wire.emitted.len(), 1);

        // Sin ficheros en el servidor, las órdenes de ficheros solo avisan.
        wire.order(FileOrder::Offer {
            paths: vec![".".into()],
            local_text: None,
        });
        assert_eq!(copies(&wire).len(), 4);
        assert!(wire.notices()[0].0.contains("no admite ficheros"));

        // Con el portapapeles desactivado no se anuncia nada.
        wire.clip.enabled = false;
        assert!(!wire.local_copy("secreto"));
    }

    fn remote_file(name: &str, path: Option<&str>, size: Option<u64>) -> FileDescriptor {
        let mut file = FileDescriptor::new(name);
        file.relative_path = path.map(str::to_string);
        file.file_size = size;
        file
    }

    fn remote_dir(name: &str) -> FileDescriptor {
        FileDescriptor::new(name).with_attributes(ClipboardFileAttributes::DIRECTORY)
    }

    #[test]
    fn files_copied_remotely_are_saved_in_a_local_folder() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let mut wire = Wire::with_files();
        wire.start();
        assert_eq!(wire.events, [FileEvent::Available(true)]);

        // En el remoto se copian ficheros: se pide enseguida la lista (y se
        // bloquea su portapapeles, para que sigan ahí al bajarlos).
        let big: Vec<u8> = (0..files::CHUNK as usize * 3 + 5)
            .map(|i| (i % 253) as u8)
            .collect();
        wire.remote_copies_files(vec![
            remote_dir("fotos"),
            remote_file("a.jpg", Some("fotos"), Some(big.len() as u64)),
            // Un nombre peligroso: se sanea.
            remote_file("..\\..\\escapa.txt", None, Some(3)),
            remote_file("CON.txt", None, None),
        ]);
        let lock = *wire.log.lock().unwrap().locks.last().expect("bloqueo");
        let list = wire.last_remote_files().expect("lista avisada");
        assert_eq!(list.file_count(), 3);
        let paths: Vec<_> = list.entries.iter().map(|e| e.path.clone()).collect();
        assert_eq!(
            paths,
            [
                Path::new("fotos").to_path_buf(),
                Path::new("fotos").join("a.jpg"),
                Path::new("escapa.txt").to_path_buf(),
                Path::new("_CON.txt").to_path_buf(),
            ]
        );

        // Una lista que ya no es la actual no se baja.
        wire.order(FileOrder::Save {
            list: list.id + 1,
            folder: folder.into(),
            overwrite: false,
        });
        assert!(wire.notices().last().unwrap().0.contains("ha cambiado"));
        assert!(wire.log.lock().unwrap().file_requests.is_empty());

        // Se guarda en la carpeta elegida.
        wire.order(FileOrder::Save {
            list: list.id,
            folder: folder.into(),
            overwrite: false,
        });
        assert!(wire.clip.downloading());
        // Mientras, el remoto copia otra cosa: la descarga sigue (bloqueo).
        wire.remote_copy(&[ClipboardFormatId::CF_DIB]);
        assert_eq!(wire.last_remote_files(), None);
        let served = wire.remote_serves(&[b"", &big, b"abc", b"dispositivo"]);
        assert!(served.iter().all(|r| r.data_id == Some(lock)), "{served:?}");
        // El tamaño que no venía en la lista se pregunta.
        assert!(
            served
                .iter()
                .any(|r| r.flags.contains(FileContentsFlags::SIZE) && r.index == 3)
        );
        assert!(!wire.clip.downloading());
        let (text, error) = wire.notices().last().cloned().unwrap();
        assert!(
            !error && text.contains("Se han guardado 3 ficheros"),
            "{text}"
        );
        assert_eq!(std::fs::read(folder.join("fotos/a.jpg")).unwrap(), big);
        assert_eq!(std::fs::read(folder.join("escapa.txt")).unwrap(), b"abc");
        assert_eq!(
            std::fs::read(folder.join("_CON.txt")).unwrap(),
            b"dispositivo"
        );
        assert!(!dir.path().parent().unwrap().join("escapa.txt").exists());
        // Hubo progreso y terminó.
        assert!(
            wire.events
                .iter()
                .any(|e| matches!(e, FileEvent::Progress(Some(p)) if p.files == 3))
        );
        assert_eq!(
            wire.events
                .iter()
                .rev()
                .find(|e| matches!(e, FileEvent::Progress(_))),
            Some(&FileEvent::Progress(None))
        );
    }

    #[test]
    fn a_download_can_be_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let mut wire = Wire::with_files();
        wire.start();
        let big = vec![1u8; files::CHUNK as usize * 4];
        wire.remote_copies_files(vec![remote_file("grande", None, Some(big.len() as u64))]);
        let list = wire.last_remote_files().unwrap();
        wire.order(FileOrder::Save {
            list: list.id,
            folder: dir.path().into(),
            overwrite: false,
        });
        // Llega la primera petición; antes de contestarla, se cancela.
        let pending = wire.log.lock().unwrap().file_requests.len();
        assert_eq!(pending, 1);
        wire.order(FileOrder::Cancel);
        assert!(!wire.clip.downloading());
        assert!(wire.notices().last().unwrap().0.contains("cancelada"));
        // La respuesta tardía no hace nada, y no queda nada a medias.
        wire.remote_serves(&[&big]);
        assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
    }

    #[test]
    fn local_files_are_offered_and_served_to_the_remote() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("uno.txt"), "contenido uno").unwrap();
        std::fs::create_dir(dir.path().join("carpeta")).unwrap();
        std::fs::write(dir.path().join("carpeta/dos.bin"), [2u8; 70]).unwrap();
        let mut wire = Wire::with_files();
        // El texto que había en el portapapeles local al ofrecer.
        assert!(!wire.local_copy("texto local"));
        wire.start();

        wire.order(FileOrder::Offer {
            paths: vec![dir.path().join("uno.txt"), dir.path().join("carpeta")],
            local_text: Some("texto local".into()),
        });
        let (text, error) = wire.notices().last().cloned().unwrap();
        assert!(!error && text.contains("2 ficheros copiados"), "{text}");
        // El remoto recibe la lista de formatos con los ficheros…
        let offered = wire.log.lock().unwrap().copies.last().cloned().unwrap();
        let format = offered
            .iter()
            .find(|f| f.name() == Some(&ClipboardFormatName::FILE_LIST))
            .expect("formato de lista de ficheros")
            .id();
        // …los bloquea y, al pegar, pide la lista y los datos.
        let lock = *wire.server_locks.last().expect("bloqueo");
        let request = wire.server.initiate_paste(format).unwrap();
        wire.deliver_to_client(request.into());
        let names: Vec<String> = wire.log.lock().unwrap().file_lists[0]
            .iter()
            .map(|f| match &f.relative_path {
                Some(path) => format!("{path}\\{}", f.name),
                None => f.name.clone(),
            })
            .collect();
        assert_eq!(names, ["uno.txt", "carpeta", "carpeta\\dos.bin"]);
        let ask = |wire: &mut Wire, stream_id, index, data_id| {
            // (Exactamente su tamaño: IronRDP no deja pedir más.)
            let requested_size = [13, 0, 70][index as usize];
            let request = FileContentsRequest {
                stream_id,
                index,
                flags: FileContentsFlags::RANGE,
                position: 0,
                requested_size,
                data_id,
            };
            let messages = wire.server.request_file_contents(request).unwrap();
            wire.deliver_to_client(messages.into());
            wire.log.lock().unwrap().file_responses.pop().unwrap()
        };
        assert_eq!(
            ask(&mut wire, 1, 0, Some(lock)),
            (1, Some(b"contenido uno".to_vec()))
        );
        assert_eq!(ask(&mut wire, 2, 2, Some(lock)), (2, Some(vec![2u8; 70])));

        // El Ctrl+V con que se pega en el remoto entrega también el texto
        // local, que no ha cambiado: no sustituye a los ficheros.
        let copies = wire.log.lock().unwrap().copies.len();
        assert!(!wire.local_copy("texto local"));
        assert_eq!(wire.log.lock().unwrap().copies.len(), copies);
        assert_eq!(
            ask(&mut wire, 3, 0, None),
            (3, Some(b"contenido uno".to_vec()))
        );
        // Un texto nuevo, sí: el remoto ya no tiene los ficheros…
        assert!(wire.local_copy("texto nuevo"));
        assert_eq!(ask(&mut wire, 4, 0, None), (4, None));
        // …salvo lo bloqueado, que se sigue sirviendo.
        assert_eq!(
            ask(&mut wire, 5, 0, Some(lock)),
            (5, Some(b"contenido uno".to_vec()))
        );

        // Se ofrecen otra vez; el remoto copia luego algo suyo: el texto
        // local de antes ya no se confunde con el Ctrl+V de pegar ficheros.
        wire.order(FileOrder::Offer {
            paths: vec![dir.path().join("uno.txt")],
            local_text: Some("texto nuevo".into()),
        });
        assert!(!wire.local_copy("texto nuevo"));
        wire.remote_copy(&[ClipboardFormatId::CF_DIB]);
        assert!(wire.local_copy("texto nuevo"));
    }

    #[test]
    fn newline_conversion() {
        assert_eq!(to_remote_newlines("a\nb\r\nc"), "a\r\nb\r\nc");
        if !cfg!(windows) {
            assert_eq!(to_local_newlines("a\r\nb".into()), "a\nb");
        }
    }

    /// La subida de ficheros (de este equipo al remoto), caso por caso.
    mod upload;
}
