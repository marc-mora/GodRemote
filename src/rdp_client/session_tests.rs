//! Pruebas del bucle de la sesión contra un «servidor» sintético en memoria:
//! PDUs construidos a mano (y los extremos servidor de IronRDP para los
//! canales dinámicos), sin red, TLS ni conexión previa.
//!
//! Sirven para lo que no se puede probar contra `freerdp-shadow`, que no
//! cambia de tamaño: la petición por «Display Control» y la secuencia de
//! desactivación-reactivación con la que el servidor la atiende.

use std::any::TypeId;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ironrdp_cliprdr::backend::CliprdrBackend;
use ironrdp_cliprdr::pdu::{
    ClipboardFormat, ClipboardFormatId, ClipboardFormatName, ClipboardGeneralCapabilityFlags,
    FileContentsFlags, FileContentsRequest, FileContentsResponse, FileDescriptor,
    FormatDataRequest, FormatDataResponse, LockDataId, OwnedFormatDataResponse,
};
use ironrdp_cliprdr::{CliprdrClient, CliprdrServer};
use ironrdp_connector::connection_activation::ConnectionActivationFactory;
use ironrdp_core::{decode, encode_vec};
use ironrdp_displaycontrol::pdu::{
    DisplayControlCapabilities, DisplayControlMonitorLayout, DisplayControlPdu,
};
use ironrdp_displaycontrol::server::{DisplayControlHandler, DisplayControlServer};
use ironrdp_dvc::{DrdynvcServer, DvcMessage, encode_dvc_messages};
use ironrdp_pdu::Action;
use ironrdp_pdu::bitmap::{BitmapData, BitmapUpdateData, Compression};
use ironrdp_pdu::fast_path::{
    EncryptionFlags, FastPathHeader, FastPathUpdatePdu, Fragmentation, UpdateCode,
};
use ironrdp_pdu::input::MousePdu;
use ironrdp_pdu::input::fast_path::{
    FastPathInput, FastPathInputEvent, KeyboardFlags, SynchronizeFlags,
};
use ironrdp_pdu::input::mouse::PointerFlags;
use ironrdp_pdu::mcs::{DisconnectReason, McsMessage, SendDataIndication, SendDataIndicationCtx};
use ironrdp_pdu::pointer::{ColorPointerAttribute, Point16};
use ironrdp_pdu::rdp::capability_sets::{
    Bitmap, BitmapDrawingFlags, CapabilitySet, DemandActive, General, Input, InputFlags,
    ServerDemandActive,
};
use ironrdp_pdu::rdp::client_info::CompressionType;
use ironrdp_pdu::rdp::finalization_messages::{ControlAction, ControlPdu, FontPdu, SynchronizePdu};
use ironrdp_pdu::rdp::headers::{
    CompressionFlags, ServerDeactivateAll, ShareControlHeader, ShareControlPdu, ShareDataHeader,
    ShareDataPdu, StreamPriority, decode_share_control,
};
use ironrdp_pdu::x224::X224;
use ironrdp_svc::{
    ChannelFlags, StaticChannelSet, StaticVirtualChannel, SvcMessage, server_encode_svc_messages,
};
use tokio::io::DuplexStream;

use super::*;
use crate::desktop::typing::{KEY_PAUSE, TypedText, TypingEvent};
use crate::desktop::{DesktopCursor, KeyCode};

/// Canales MCS de la sesión de pega.
const IO_CHANNEL: u16 = 1003;
const DRDYNVC_CHANNEL: u16 = 1005;
const CLIPRDR_CHANNEL: u16 = 1006;
const USER_CHANNEL: u16 = 1007;
/// Identificador del servidor en MCS.
const SERVER_CHANNEL: u16 = 1002;
const SHARE_ID: u32 = 0x0001_03EA;
/// Margen para lo que depende de otras tareas (la máquina puede ir cargada).
const PATIENCE: Duration = Duration::from_secs(20);

/// Recoge los tamaños que el cliente pide por «Display Control».
struct Layouts(Arc<Mutex<Vec<(u32, u32)>>>);

impl DisplayControlHandler for Layouts {
    fn monitor_layout(&self, layout: DisplayControlMonitorLayout) {
        let monitors = layout.monitors();
        assert_eq!(monitors.len(), 1, "se pide un solo monitor");
        assert!(monitors[0].is_primary());
        self.0.lock().unwrap().push(monitors[0].dimensions());
    }
}

/// Lo que ve el extremo «servidor» del canal de portapapeles.
#[derive(Debug, Default)]
struct ClipLog {
    /// Listas de formatos recibidas del cliente.
    copies: Vec<Vec<ClipboardFormat>>,
    /// Peticiones de datos del cliente.
    requests: usize,
    /// Datos recibidos del cliente (`None`: respondió con un error).
    data: Vec<Option<String>>,
    /// Listas de ficheros recibidas del cliente.
    file_lists: Vec<Vec<FileDescriptor>>,
    /// Respuestas de contenido del cliente (`None`: con un error).
    file_responses: Vec<(u32, Option<Vec<u8>>)>,
}

#[derive(Debug)]
struct ClipServer(Arc<Mutex<ClipLog>>, ClipboardGeneralCapabilityFlags);

ironrdp_core::impl_as_any!(ClipServer);

impl CliprdrBackend for ClipServer {
    fn temporary_directory(&self) -> &str {
        ""
    }

    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        self.1
    }

    fn on_ready(&mut self) {}

    fn on_request_format_list(&mut self) {}

    fn on_remote_file_list(&mut self, files: &[FileDescriptor], _: Option<u32>) {
        self.0.lock().unwrap().file_lists.push(files.to_vec());
    }

    fn on_process_negotiated_capabilities(&mut self, _: ClipboardGeneralCapabilityFlags) {}

    fn on_remote_copy(&mut self, formats: &[ClipboardFormat]) {
        self.0.lock().unwrap().copies.push(formats.to_vec());
    }

    fn on_format_data_request(&mut self, _: FormatDataRequest) {
        self.0.lock().unwrap().requests += 1;
    }

    fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
        let text = (!response.is_error()).then(|| response.to_unicode_string().unwrap());
        self.0.lock().unwrap().data.push(text);
    }

    fn on_file_contents_request(&mut self, _: FileContentsRequest) {}

    fn on_file_contents_response(&mut self, response: FileContentsResponse<'_>) {
        let data = (!response.is_error()).then(|| response.data().to_vec());
        self.0
            .lock()
            .unwrap()
            .file_responses
            .push((response.stream_id(), data));
    }

    fn on_lock(&mut self, _: LockDataId) {}

    fn on_unlock(&mut self, _: LockDataId) {}
}

/// Lo que llega del cliente, ya clasificado.
#[derive(Debug)]
enum FromClient {
    /// Entrada de vía rápida (teclado, ratón…).
    Input(Vec<FastPathInputEvent>),
    /// Datos del canal de portapapeles (las respuestas del servidor quedan
    /// guardadas hasta [`Server::flush_clipboard`]).
    Clipboard,
    /// PDU del canal de E/S.
    Share(Box<ShareControlPdu>),
    /// Datos del canal de los canales dinámicos (ya atendidos).
    Dynamic,
    /// El cliente se despide (MCS Disconnect Provider Ultimatum).
    Disconnect(DisconnectReason),
}

/// El extremo «servidor» de la sesión.
struct Server {
    framed: TokioFramed<DuplexStream>,
    drdynvc: StaticVirtualChannel,
    layouts: Arc<Mutex<Vec<(u32, u32)>>>,
    /// El extremo servidor del portapapeles, si la sesión lo tiene.
    cliprdr: Option<StaticVirtualChannel>,
    clip_log: Arc<Mutex<ClipLog>>,
    /// Respuestas del portapapeles aún sin enviar.
    clip_replies: Vec<SvcMessage>,
}

impl Server {
    async fn write(&mut self, frame: Vec<u8>) {
        self.framed.write_all(&frame).await.expect("escritura");
    }

    /// Envía un PDU por el canal de E/S.
    async fn send_share(&mut self, pdu: ShareControlPdu) {
        let header = ShareControlHeader {
            share_control_pdu: pdu,
            pdu_source: SERVER_CHANNEL,
            share_id: SHARE_ID,
        };
        let indication = SendDataIndication {
            initiator_id: SERVER_CHANNEL,
            channel_id: IO_CHANNEL,
            user_data: encode_vec(&header).unwrap().into(),
        };
        self.write(encode_vec(&X224(McsMessage::SendDataIndication(indication))).unwrap())
            .await;
    }

    async fn send_data(&mut self, pdu: ShareDataPdu) {
        self.send_share(ShareControlPdu::Data(ShareDataHeader {
            share_data_pdu: pdu,
            stream_priority: StreamPriority::Medium,
            compression_flags: CompressionFlags::empty(),
            compression_type: CompressionType::K8,
        }))
        .await;
    }

    /// Envía mensajes por el canal estático de los canales dinámicos.
    async fn send_dynamic(&mut self, messages: Vec<SvcMessage>) {
        if messages.is_empty() {
            return;
        }
        let frame = server_encode_svc_messages(messages, DRDYNVC_CHANNEL, SERVER_CHANNEL).unwrap();
        self.write(frame).await;
    }

    /// Envía mensajes por el canal de portapapeles.
    async fn send_clipboard(&mut self, messages: Vec<SvcMessage>) {
        if messages.is_empty() {
            return;
        }
        let frame = server_encode_svc_messages(messages, CLIPRDR_CHANNEL, SERVER_CHANNEL).unwrap();
        self.write(frame).await;
    }

    /// Envía las respuestas del portapapeles que estaban guardadas.
    async fn flush_clipboard(&mut self) {
        let replies = std::mem::take(&mut self.clip_replies);
        self.send_clipboard(replies).await;
    }

    fn clip_server(&mut self) -> &mut CliprdrServer {
        self.cliprdr
            .as_mut()
            .expect("sesión con portapapeles")
            .channel_processor_downcast_mut::<CliprdrServer>()
            .unwrap()
    }

    /// Como [`Self::recv`], pero sin esperar más de `time`.
    async fn recv_within(&mut self, time: Duration) -> Option<FromClient> {
        tokio::time::timeout(time, self.recv()).await.ok()
    }

    /// Lee y clasifica lo siguiente que envíe el cliente; lo que va por los
    /// canales dinámicos se atiende (y contesta) aquí mismo.
    async fn recv(&mut self) -> FromClient {
        let (action, payload) = tokio::time::timeout(PATIENCE, self.framed.read_pdu())
            .await
            .expect("el cliente no envió nada a tiempo")
            .expect("lectura");
        if action == Action::FastPath {
            let input = decode::<FastPathInput>(&payload).expect("entrada de vía rápida");
            return FromClient::Input(input.input_events().to_vec());
        }
        match decode::<X224<McsMessage<'_>>>(&payload)
            .expect("PDU del cliente")
            .0
        {
            McsMessage::SendDataRequest(request) if request.channel_id == IO_CHANNEL => {
                let ctx = SendDataIndicationCtx {
                    initiator_id: request.initiator_id,
                    channel_id: request.channel_id,
                    user_data: &request.user_data,
                };
                FromClient::Share(Box::new(decode_share_control(ctx).expect("PDU de E/S").pdu))
            }
            McsMessage::SendDataRequest(request) if request.channel_id == CLIPRDR_CHANNEL => {
                let channel = self.cliprdr.as_mut().expect("sesión con portapapeles");
                let replies = channel.process(&request.user_data).unwrap();
                self.clip_replies.extend(replies);
                FromClient::Clipboard
            }
            McsMessage::SendDataRequest(request) => {
                assert_eq!(request.channel_id, DRDYNVC_CHANNEL);
                let replies = self.drdynvc.process(&request.user_data).unwrap();
                self.send_dynamic(replies).await;
                FromClient::Dynamic
            }
            McsMessage::DisconnectProviderUltimatum(ultimatum) => {
                FromClient::Disconnect(ultimatum.reason)
            }
            other => panic!("mensaje inesperado del cliente: {other:?}"),
        }
    }

    /// Atiende al cliente hasta que se cumpla la condición.
    async fn serve_until(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while !done(self) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "no ocurrió a tiempo: {what}"
            );
            self.recv().await;
        }
    }

    /// Lee lo siguiente del canal de E/S (atendiendo lo demás por el camino).
    async fn recv_share(&mut self) -> ShareControlPdu {
        loop {
            match self.recv().await {
                FromClient::Share(pdu) => return *pdu,
                FromClient::Input(_) | FromClient::Dynamic | FromClient::Clipboard => {}
                FromClient::Disconnect(reason) => panic!("el cliente se despidió: {reason:?}"),
            }
        }
    }

    /// Lee la siguiente entrada que envíe el cliente (atendiendo lo demás).
    async fn recv_input(&mut self) -> Vec<FastPathInputEvent> {
        loop {
            match self.recv().await {
                FromClient::Input(events) => return events,
                FromClient::Share(_) | FromClient::Dynamic | FromClient::Clipboard => {}
                FromClient::Disconnect(reason) => panic!("el cliente se despidió: {reason:?}"),
            }
        }
    }

    async fn recv_data(&mut self) -> ShareDataPdu {
        match self.recv_share().await {
            ShareControlPdu::Data(header) => header.share_data_pdu,
            other => panic!("se esperaba un PDU de datos, no {other:?}"),
        }
    }

    /// Identificador del canal dinámico de «Display Control», si está abierto.
    fn display_channel(&self) -> Option<u32> {
        self.drdynvc
            .channel_processor_downcast_ref::<DrdynvcServer>()
            .unwrap()
            .get_channel_id_by_type::<DisplayControlServer>()
    }

    /// El servidor ofrece el escritorio con este tamaño (Demand Active), y
    /// admite (o no) que se le pida repintar.
    async fn demand_active(&mut self, width: u16, height: u16, redraw: bool) {
        let capability_sets = vec![
            CapabilitySet::General(General {
                refresh_rect_support: redraw,
                suppress_output_support: redraw,
                ..General::default()
            }),
            CapabilitySet::Bitmap(Bitmap {
                pref_bits_per_pix: 32,
                desktop_width: width,
                desktop_height: height,
                desktop_resize_flag: true,
                drawing_flags: BitmapDrawingFlags::empty(),
            }),
            CapabilitySet::Input(Input {
                input_flags: InputFlags::SCANCODES
                    | InputFlags::FASTPATH_INPUT
                    | InputFlags::UNICODE
                    | InputFlags::FASTPATH_INPUT_2,
                keyboard_layout: 0,
                keyboard_type: None,
                keyboard_subtype: 0,
                keyboard_function_key: 0,
                keyboard_ime_filename: String::new(),
            }),
        ];
        self.send_share(ShareControlPdu::ServerDemandActive(ServerDemandActive {
            pdu: DemandActive {
                source_descriptor: "RDP".into(),
                capability_sets,
            },
        }))
        .await;
    }

    /// Remate de la activación, visto desde el servidor: lee lo que envía el
    /// cliente y contesta lo que toca.
    async fn finalize(&mut self) {
        assert!(matches!(
            self.recv_data().await,
            ShareDataPdu::Synchronize(_)
        ));
        for expected in [ControlAction::Cooperate, ControlAction::RequestControl] {
            match self.recv_data().await {
                ShareDataPdu::Control(control) => assert_eq!(control.action, expected),
                other => panic!("se esperaba Control, no {other:?}"),
            }
        }
        assert!(matches!(self.recv_data().await, ShareDataPdu::FontList(_)));
        self.send_data(ShareDataPdu::Synchronize(SynchronizePdu {
            target_user_id: USER_CHANNEL,
        }))
        .await;
        for (action, grant_id, control_id) in [
            (ControlAction::Cooperate, 0, 0),
            (
                ControlAction::GrantedControl,
                USER_CHANNEL,
                u32::from(SERVER_CHANNEL),
            ),
        ] {
            self.send_data(ShareDataPdu::Control(ControlPdu {
                action,
                grant_id,
                control_id,
            }))
            .await;
        }
    }
}

/// Lo que debe pedir el cliente para que se le repinte un escritorio de
/// `width`×`height`: suprimir la salida, volver a permitirla y el Refresh
/// Rect del escritorio entero.
async fn expect_full_redraw(server: &mut Server, width: u16, height: u16) {
    let whole = InclusiveRectangle {
        left: 0,
        top: 0,
        right: width - 1,
        bottom: height - 1,
    };
    match server.recv_data().await {
        ShareDataPdu::SuppressOutput(pdu) => assert_eq!(pdu.desktop_rect, None, "suprimir"),
        other => panic!("se esperaba Suppress Output, no {other:?}"),
    }
    match server.recv_data().await {
        ShareDataPdu::SuppressOutput(pdu) => {
            assert_eq!(pdu.desktop_rect, Some(whole.clone()), "permitir")
        }
        other => panic!("se esperaba Suppress Output, no {other:?}"),
    }
    match server.recv_data().await {
        ShareDataPdu::RefreshRectangle(pdu) => assert_eq!(pdu.areas_to_refresh, [whole]),
        other => panic!("se esperaba Refresh Rect, no {other:?}"),
    }
}

/// Actualización gráfica de vía rápida: un rectángulo de un color (BGRX, sin
/// comprimir).
fn solid_update(left: u16, top: u16, width: u16, height: u16, bgrx: [u8; 4]) -> Vec<u8> {
    fast_path_frame(&solid_update_body(left, top, width, height, bgrx))
}

/// Un PDU de vía rápida con este contenido.
fn fast_path_frame(body: &[u8]) -> Vec<u8> {
    let mut frame = encode_vec(&FastPathHeader::new(EncryptionFlags::empty(), body.len())).unwrap();
    frame.extend_from_slice(body);
    frame
}

/// El contenido de [`solid_update`], sin la cabecera de vía rápida.
fn solid_update_body(left: u16, top: u16, width: u16, height: u16, bgrx: [u8; 4]) -> Vec<u8> {
    let pixels: Vec<u8> = std::iter::repeat_n(bgrx, usize::from(width) * usize::from(height))
        .flatten()
        .collect();
    let bitmap = BitmapUpdateData {
        rectangles: vec![BitmapData {
            rectangle: InclusiveRectangle {
                left,
                top,
                right: left + width - 1,
                bottom: top + height - 1,
            },
            width,
            height,
            bits_per_pixel: 32,
            compression_flags: Compression::empty(),
            compressed_data_header: None,
            bitmap_data: &pixels,
        }],
    };
    let data = encode_vec(&bitmap).unwrap();
    let update = FastPathUpdatePdu {
        fragmentation: Fragmentation::Single,
        update_code: UpdateCode::Bitmap,
        compression_flags: None,
        compression_type: None,
        data: &data,
    };
    encode_vec(&update).unwrap()
}

/// Una actualización de imagen cortada: dice traer más de lo que trae.
/// IronRDP la descarta (sin tumbar la sesión) y avisa de que hay que pedir
/// que se repinte.
fn truncated_update() -> Vec<u8> {
    let body = solid_update_body(0, 0, 4, 4, [1, 2, 3, 0]);
    fast_path_frame(&body[..body.len() - 16])
}

/// Tamaño de la imagen compartida. (Con un solo cerrojo: dos en la misma
/// expresión se bloquearían entre sí.)
fn size_of(frame: &SharedFrame) -> (u32, u32) {
    let fb = lock(frame);
    (fb.width(), fb.height())
}

/// Color (RGB) de un píxel de la imagen compartida.
fn pixel(frame: &SharedFrame, x: u32, y: u32) -> [u8; 3] {
    let fb = lock(frame);
    let at = ((y * fb.width() + x) * 4) as usize;
    [fb.pixels[at], fb.pixels[at + 1], fb.pixels[at + 2]]
}

async fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while !check() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "no ocurrió a tiempo: {what}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Una sesión ya establecida (como la dejaría la conexión) sobre una tubería
/// en memoria, con el canal de «Display Control» si `display_control` y con
/// el espacio que ofreció la pestaña mientras se conectaba (`tab_size`).
struct Rig {
    server: Server,
    input: mpsc::UnboundedSender<DesktopInput>,
    frame: SharedFrame,
    /// Lo que la sesión le cuenta a la interfaz.
    events: std::sync::mpsc::Receiver<DesktopEvent>,
    /// Resultado del bucle de la sesión y si se había pedido el cierre.
    session: tokio::task::JoinHandle<(Result<()>, bool)>,
}

fn start_session(size: (u16, u16), display_control: bool, tab_size: Option<(u32, u32)>) -> Rig {
    start(
        size,
        Options {
            display_control,
            tab_size,
            ..Options::default()
        },
    )
}

/// Cómo es la sesión de pega.
#[derive(Debug, Default)]
struct Options {
    /// Con el canal de «Display Control».
    display_control: bool,
    /// El espacio que ofreció la pestaña mientras se conectaba.
    tab_size: Option<(u32, u32)>,
    /// El servidor admite desde el principio que se le pida repintar.
    redraw: bool,
    /// Con el canal de portapapeles.
    clipboard: bool,
    /// El portapapeles admite ficheros (como Windows).
    files: bool,
}

fn start(size: (u16, u16), options: Options) -> Rig {
    let Options {
        display_control,
        tab_size,
        redraw,
        clipboard,
        files,
    } = options;
    let (client_io, server_io) = tokio::io::duplex(1 << 20);
    let mut static_channels = StaticChannelSet::new();
    if display_control {
        static_channels.insert(
            DrdynvcClient::new()
                .with_dynamic_channel(DisplayControlClient::new(|_| Ok(Vec::new()))),
        );
        static_channels.attach_channel_id(TypeId::of::<DrdynvcClient>(), DRDYNVC_CHANNEL);
    }
    let (clip_tx, mut clip_rx) = mpsc::unbounded_channel();
    if clipboard {
        static_channels.insert(CliprdrClient::new(Box::new(ClipChannel::new(
            clip_tx.clone(),
        ))));
        static_channels.attach_channel_id(TypeId::of::<CliprdrClient>(), CLIPRDR_CHANNEL);
    }
    let config = build_config(size, None, false, keyboard::US.klid).unwrap();
    let desktop_size = DesktopSize {
        width: size.0,
        height: size.1,
    };
    let result = ConnectionResult {
        io_channel_id: IO_CHANNEL,
        user_channel_id: USER_CHANNEL,
        message_channel_id: None,
        share_id: SHARE_ID,
        static_channels,
        desktop_size,
        input_flags: InputFlags::SCANCODES | InputFlags::FASTPATH_INPUT | InputFlags::UNICODE,
        enable_server_pointer: true,
        // Como en la de verdad (véase `build_config`): el puntero remoto no
        // se dibuja en la imagen, se le pide a la interfaz.
        pointer_software_rendering: false,
        refresh_rect_support: redraw,
        suppress_output_support: redraw,
        window_support_level: None,
        monitor_layout: None,
        activation_factory: ConnectionActivationFactory::new(config, IO_CHANNEL, USER_CHANNEL),
        compression_type: None,
    };
    let frame = Framebuffer::shared(u32::from(size.0), u32::from(size.1));
    let (input, mut input_rx) = mpsc::unbounded_channel();
    let (events, events_rx) = std::sync::mpsc::channel();
    let (prompts, _) = std::sync::mpsc::channel();
    let emit = Emitter {
        tx: events,
        prompter: Prompter::new(prompts, Arc::new(|| {})),
    };
    let session_frame = frame.clone();
    let session = tokio::spawn(async move {
        // (El remitente vive lo que la sesión, como en la de verdad.)
        let _clip_tx = clip_tx;
        let mut clipboard = Clipboard::new(clipboard);
        let mut close_requested = false;
        let outcome = active_session(
            TokioFramed::new(client_io),
            result,
            Some(&keyboard::US),
            tab_size,
            &mut input_rx,
            &mut clip_rx,
            &mut clipboard,
            &session_frame,
            &emit,
            &mut close_requested,
        )
        .await;
        (outcome, close_requested)
    });
    let layouts = Arc::new(Mutex::new(Vec::new()));
    let clip_log = Arc::new(Mutex::new(ClipLog::default()));
    let server = Server {
        framed: TokioFramed::new(server_io),
        drdynvc: StaticVirtualChannel::new(DrdynvcServer::new().with_dynamic_channel(
            DisplayControlServer::new(Box::new(Layouts(layouts.clone()))),
        )),
        layouts,
        cliprdr: clipboard.then(|| {
            let mut flags = ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES;
            if files {
                flags |= ClipboardGeneralCapabilityFlags::STREAM_FILECLIP_ENABLED
                    | ClipboardGeneralCapabilityFlags::FILECLIP_NO_FILE_PATHS
                    | ClipboardGeneralCapabilityFlags::CAN_LOCK_CLIPDATA
                    | ClipboardGeneralCapabilityFlags::HUGE_FILE_SUPPORT_ENABLED;
            }
            StaticVirtualChannel::new(CliprdrServer::new(Box::new(ClipServer(
                clip_log.clone(),
                flags,
            ))))
        }),
        clip_log,
        clip_replies: Vec::new(),
    };
    Rig {
        server,
        input,
        frame,
        events: events_rx,
        session,
    }
}

/// El cierre ordenado, visto desde el servidor: el cliente lo pide, el
/// servidor contesta que no hay inconveniente y el cliente se despide.
async fn close_cleanly(mut rig: Rig) {
    rig.input.send(DesktopInput::Close).unwrap();
    loop {
        if let ShareDataPdu::ShutdownRequest = rig.server.recv_data().await {
            break;
        }
    }
    rig.server.send_data(ShareDataPdu::ShutdownDenied).await;
    match rig.server.recv().await {
        FromClient::Disconnect(reason) => assert_eq!(reason, DisconnectReason::UserRequested),
        other => panic!("se esperaba la despedida, no {other:?}"),
    }
    let (outcome, close_requested) = tokio::time::timeout(PATIENCE, rig.session)
        .await
        .expect("la sesión no terminó")
        .unwrap();
    assert!(close_requested);
    outcome.expect("cierre limpio");
}

#[tokio::test]
async fn tab_resize_is_requested_and_the_session_reactivates() {
    let mut rig = start_session((1024, 768), true, None);
    let server = &mut rig.server;
    // Lo primero que envía el cliente: el estado de los bloqueos del teclado.
    assert!(matches!(server.recv().await, FromClient::Input(_)));

    // La pestaña cambia de tamaño ANTES de que exista el canal: la petición
    // queda pendiente, y varios avisos seguidos acaban en una sola.
    for width in [1100, 1200, 1283] {
        rig.input
            .send(DesktopInput::Resize { width, height: 801 })
            .unwrap();
    }

    // El servidor abre los canales dinámicos y, en ellos, «Display Control»
    // (con sus capacidades): solo entonces sale la petición, con el tamaño
    // ajustado a lo que admite el protocolo (ancho par, aquí múltiplo de 4).
    let hello = server.drdynvc.start().unwrap();
    server.send_dynamic(hello).await;
    server
        .serve_until("petición de cambio de tamaño", |s| {
            !s.layouts.lock().unwrap().is_empty()
        })
        .await;
    assert_eq!(*server.layouts.lock().unwrap(), [(1280, 801)]);
    let display_channel = server.display_channel().expect("canal abierto");
    // Aún no ha cambiado nada: el tamaño lo decide el servidor.
    assert_eq!(size_of(&rig.frame), (1024, 768));

    // El servidor atiende la petición con la secuencia de desactivación y
    // reactivación. Por el camino llegan cosas que no son de la secuencia:
    //  - una actualización gráfica a destiempo, aún del escritorio viejo
    //    (basura a propósito: si se intentara pintar, la sesión fallaría);
    //  - datos de otro canal (las capacidades de «Display Control» otra vez).
    server
        .send_share(ShareControlPdu::ServerDeactivateAll(ServerDeactivateAll))
        .await;
    server.write(vec![0x00, 0x04, 0xAA, 0xBB]).await;
    let caps: DvcMessage = Box::new(DisplayControlPdu::from(
        DisplayControlCapabilities::single_monitor(),
    ));
    let again = encode_dvc_messages(display_channel, vec![caps], ChannelFlags::empty()).unwrap();
    server.send_dynamic(again).await;
    server.demand_active(1280, 801, true).await;
    match server.recv_share().await {
        ShareControlPdu::ClientConfirmActive(confirm) => {
            let bitmap = confirm
                .pdu
                .capability_sets
                .iter()
                .find_map(|set| match set {
                    CapabilitySet::Bitmap(bitmap) => Some(bitmap),
                    _ => None,
                })
                .expect("capacidades de imagen");
            assert_eq!(
                (bitmap.desktop_width, bitmap.desktop_height),
                (1280, 801),
                "el cliente confirma el tamaño nuevo"
            );
        }
        other => panic!("se esperaba Confirm Active, no {other:?}"),
    }
    //  - y, sabido ya el escritorio nuevo, el servidor empieza a pintarlo
    //    antes de terminar la secuencia: eso no se pierde. El rectángulo cae
    //    en la esquina que solo existe con el tamaño nuevo.
    server
        .write(solid_update(1276, 799, 4, 2, [0x10, 0x20, 0xF0, 0x00]))
        .await;
    server.finalize().await;
    server
        .send_data(ShareDataPdu::FontMap(FontPdu::default()))
        .await;
    // Reactivada la sesión, el cliente pide que se le repinte el escritorio
    // nuevo entero (el servidor solo mandaría lo que cambie).
    expect_full_redraw(server, 1280, 801).await;

    // La imagen compartida tiene el tamaño nuevo y lo pintado por adelantado.
    let frame = rig.frame.clone();
    eventually("imagen con el tamaño nuevo y lo pintado", || {
        let size = size_of(&frame);
        size == (1280, 801) && pixel(&frame, 1279, 800) == [0xF0, 0x20, 0x10]
    })
    .await;
    assert_eq!(pixel(&rig.frame, 0, 0), [0, 0, 0]);
    // Y lo que llegue después se pinta ya con normalidad.
    server
        .write(solid_update(0, 0, 8, 4, [0xC0, 0x60, 0x20, 0x00]))
        .await;
    eventually("actualización posterior a la reactivación", || {
        pixel(&frame, 7, 3) == [0x20, 0x60, 0xC0]
    })
    .await;

    // El mismo tamaño otra vez no se vuelve a pedir; uno distinto, sí.
    rig.input
        .send(DesktopInput::Resize {
            width: 1282,
            height: 801,
        })
        .unwrap();
    rig.input
        .send(DesktopInput::Resize {
            width: 640,
            height: 100,
        })
        .unwrap();
    server
        .serve_until("segunda petición", |s| s.layouts.lock().unwrap().len() > 1)
        .await;
    // (El alto mínimo del protocolo son 200 píxeles.)
    assert_eq!(*server.layouts.lock().unwrap(), [(1280, 801), (640, 200)]);

    // El servidor no la atiende (ni tiene por qué): la sesión sigue igual y
    // se cierra limpiamente.
    close_cleanly(rig).await;
}

#[tokio::test]
async fn tab_size_announced_while_connecting_is_requested() {
    // La pestaña dijo su tamaño mientras se conectaba (y ya no lo repite,
    // porque no cambia): en cuanto el canal está listo, se pide.
    let mut rig = start_session((1024, 768), true, Some((1600, 902)));
    let server = &mut rig.server;
    assert!(matches!(server.recv().await, FromClient::Input(_)));
    let hello = server.drdynvc.start().unwrap();
    server.send_dynamic(hello).await;
    server
        .serve_until("petición de cambio de tamaño", |s| {
            !s.layouts.lock().unwrap().is_empty()
        })
        .await;
    assert_eq!(*server.layouts.lock().unwrap(), [(1600, 902)]);
    close_cleanly(rig).await;
}

#[tokio::test]
async fn without_display_control_nothing_is_requested() {
    // Sin el canal (la opción está desactivada o el servidor no lo abre) los
    // avisos de tamaño no producen nada: la imagen se escala, como siempre.
    let mut rig = start_session((800, 600), false, None);
    assert!(matches!(rig.server.recv().await, FromClient::Input(_)));
    rig.input
        .send(DesktopInput::Resize {
            width: 1280,
            height: 720,
        })
        .unwrap();
    // Pasado de sobra el retardo, lo siguiente que ve el servidor es el
    // ratón: no ha habido ninguna petición por el medio.
    tokio::time::sleep(resize::SETTLE * 2).await;
    rig.input
        .send(DesktopInput::PointerMove { x: 5, y: 6 })
        .unwrap();
    assert!(matches!(rig.server.recv().await, FromClient::Input(_)));
    assert_eq!(size_of(&rig.frame), (800, 600));

    // Aun así el servidor puede cambiar el tamaño por su cuenta (lo hace
    // `freerdp-shadow` al conectar): la reactivación se atiende igual.
    rig.server
        .send_share(ShareControlPdu::ServerDeactivateAll(ServerDeactivateAll))
        .await;
    // (Este servidor no admite que se le pida repintar: no se le pide.)
    rig.server.demand_active(1024, 768, false).await;
    assert!(matches!(
        rig.server.recv_share().await,
        ShareControlPdu::ClientConfirmActive(_)
    ));
    rig.server.finalize().await;
    rig.server
        .send_data(ShareDataPdu::FontMap(FontPdu::default()))
        .await;
    let frame = rig.frame.clone();
    eventually("tamaño impuesto por el servidor", || {
        size_of(&frame) == (1024, 768)
    })
    .await;
    // Lo siguiente que ve el servidor es el ratón, no una petición.
    rig.input
        .send(DesktopInput::PointerMove { x: 7, y: 8 })
        .unwrap();
    match rig.server.recv().await {
        FromClient::Input(_) => {}
        other => panic!("se esperaba el ratón, no {other:?}"),
    }
    close_cleanly(rig).await;
}

#[tokio::test]
async fn a_discarded_update_asks_for_a_full_redraw() {
    // Una actualización de imagen mal formada no tumba la sesión: se
    // descarta y se pide al servidor que repinte el escritorio entero.
    let mut rig = start(
        (800, 600),
        Options {
            redraw: true,
            ..Options::default()
        },
    );
    assert!(matches!(rig.server.recv().await, FromClient::Input(_)));
    rig.server.write(truncated_update()).await;
    expect_full_redraw(&mut rig.server, 800, 600).await;
    // Y la sesión sigue: lo siguiente se pinta con normalidad.
    rig.server
        .write(solid_update(10, 10, 2, 2, [0x00, 0xFF, 0x00, 0x00]))
        .await;
    let frame = rig.frame.clone();
    eventually("actualización tras la descartada", || {
        pixel(&frame, 11, 11) == [0x00, 0xFF, 0x00]
    })
    .await;
    close_cleanly(rig).await;
}

/// Un «Pointer Update» de vía rápida con este contenido.
fn pointer_update(code: UpdateCode, data: &[u8]) -> Vec<u8> {
    let update = FastPathUpdatePdu {
        fragmentation: Fragmentation::Single,
        update_code: code,
        compression_flags: None,
        compression_type: None,
        data,
    };
    fast_path_frame(&encode_vec(&update).unwrap())
}

/// Un puntero de color de 2×2 con su punto caliente en la esquina de abajo
/// a la derecha (XOR de 24 bits y AND de 1 bit, con las filas alineadas a
/// 16 bits, como manda [MS-RDPBCGR] 2.2.9.1.1.4.4).
fn color_pointer() -> Vec<u8> {
    let pointer = ColorPointerAttribute {
        cache_index: 0,
        hot_spot: Point16 { x: 1, y: 1 },
        width: 2,
        height: 2,
        xor_mask: &[0, 0, 255, 0, 255, 0, 255, 0, 0, 0, 255, 255],
        and_mask: &[0, 0, 0, 0],
    };
    pointer_update(UpdateCode::ColorPointer, &encode_vec(&pointer).unwrap())
}

/// El siguiente puntero que la sesión le pide a la interfaz.
async fn next_cursor(events: &std::sync::mpsc::Receiver<DesktopEvent>) -> DesktopCursor {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    loop {
        match events.try_recv() {
            Ok(DesktopEvent::Cursor(cursor)) => return cursor,
            Ok(_) => continue,
            Err(_) => {
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "la sesión no pidió ningún puntero"
                );
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    }
}

/// El puntero que pide el servidor llega a la interfaz, que lo pone como
/// puntero del sistema, y no se dibuja dentro de la imagen remota: si se
/// dibujara allí se verían dos punteros a la vez, el remoto y el del
/// ordenador.
#[tokio::test]
async fn the_server_pointer_is_announced_and_not_drawn_into_the_image() {
    let mut rig = start_session((64, 48), false, None);
    assert!(matches!(rig.server.recv().await, FromClient::Input(_)));
    // Un fondo conocido, para poder ver si algo lo tapa.
    rig.server
        .write(solid_update(0, 0, 64, 48, [0x20, 0x40, 0x80, 0x00]))
        .await;
    let frame = rig.frame.clone();
    eventually("el fondo se pinta", || {
        pixel(&frame, 20, 20) == [0x80, 0x40, 0x20]
    })
    .await;
    // Donde el servidor dice que está el puntero (no se usa, pero es donde
    // lo dibujaría quien lo pintara dentro de la imagen).
    rig.server
        .write(pointer_update(
            UpdateCode::PositionPointer,
            &encode_vec(&Point16 { x: 20, y: 20 }).unwrap(),
        ))
        .await;
    rig.server.write(color_pointer()).await;
    let cursor = next_cursor(&rig.events).await;
    let DesktopCursor::Image(frames) = cursor else {
        panic!("se esperaba la imagen del puntero del servidor, no {cursor:?}");
    };
    assert_eq!(frames.len(), 1);
    let image = &frames[0].image;
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!((image.hot_x, image.hot_y), (1, 1));
    // El fondo sigue intacto: el puntero no se ha pintado en la imagen.
    assert_eq!(pixel(&frame, 20, 20), [0x80, 0x40, 0x20]);
    assert_eq!(pixel(&frame, 21, 21), [0x80, 0x40, 0x20]);
    // Y las dos formas que el servidor pide sin imagen.
    rig.server
        .write(pointer_update(UpdateCode::HiddenPointer, &[]))
        .await;
    assert_eq!(
        next_cursor(&rig.events).await,
        DesktopCursor::Shape(CursorShape::Hidden)
    );
    rig.server
        .write(pointer_update(UpdateCode::DefaultPointer, &[]))
        .await;
    assert_eq!(
        next_cursor(&rig.events).await,
        DesktopCursor::Shape(CursorShape::Default)
    );
    close_cleanly(rig).await;
}

#[tokio::test]
async fn server_ending_the_session_while_reactivating_is_not_an_error() {
    // En lugar de reactivar, el servidor se despide (p. ej. porque el
    // usuario ha cerrado su sesión allí).
    let mut rig = start_session((800, 600), false, None);
    assert!(matches!(rig.server.recv().await, FromClient::Input(_)));
    rig.server
        .send_share(ShareControlPdu::ServerDeactivateAll(ServerDeactivateAll))
        .await;
    let goodbye = McsMessage::DisconnectProviderUltimatum(
        ironrdp_pdu::mcs::DisconnectProviderUltimatum::from_reason(
            DisconnectReason::ProviderInitiated,
        ),
    );
    rig.server.write(encode_vec(&X224(goodbye)).unwrap()).await;
    let (outcome, close_requested) = tokio::time::timeout(PATIENCE, rig.session)
        .await
        .expect("la sesión no terminó")
        .unwrap();
    assert!(!close_requested);
    outcome.expect("una despedida ordenada no es un error");
}

#[tokio::test]
async fn the_input_state_is_resent_when_the_session_reactivates() {
    // El servidor descarta la entrada que le llegue mientras renegocia las
    // capacidades, y el cliente no se entera de que ha dejado de estar
    // activo hasta que lee su Deactivate All: lo enviado por el camino se
    // pierde. Al reactivarse hay que ponerlo al día (los bloqueos del
    // teclado y dónde está el puntero, que también olvida).
    let sync = FastPathInputEvent::SyncEvent(SynchronizeFlags::NUM_LOCK);
    let move_to = |x_position, y_position| {
        FastPathInputEvent::MouseEvent(MousePdu {
            flags: PointerFlags::MOVE,
            number_of_wheel_rotation_units: 0,
            x_position,
            y_position,
        })
    };
    let mut rig = start_session((800, 600), false, None);
    let server = &mut rig.server;
    assert_eq!(server.recv_input().await, [sync]);
    rig.input
        .send(DesktopInput::PointerMove { x: 300, y: 200 })
        .unwrap();
    assert_eq!(server.recv_input().await, [move_to(300, 200)]);

    // El servidor desactiva la sesión y ofrece un escritorio más pequeño.
    server
        .send_share(ShareControlPdu::ServerDeactivateAll(ServerDeactivateAll))
        .await;
    server.demand_active(256, 192, false).await;
    match server.recv_share().await {
        ShareControlPdu::ClientConfirmActive(_) => {}
        other => panic!("se esperaba Confirm Active, no {other:?}"),
    }
    // Lo que se teclee mientras dura la secuencia no se pierde: espera.
    rig.input
        .send(DesktopInput::Key {
            key: KeyCode::Letter(b'a'),
            pressed: true,
        })
        .unwrap();
    server.finalize().await;
    server
        .send_data(ShareDataPdu::FontMap(FontPdu::default()))
        .await;

    // Reactivada la sesión: primero el estado de la entrada (con el puntero
    // recortado al escritorio nuevo) y detrás lo que estaba esperando.
    assert_eq!(
        server.recv_input().await,
        [
            sync,
            move_to(255, 191),
            FastPathInputEvent::KeyboardEvent(KeyboardFlags::empty(), 0x1E),
        ]
    );
    close_cleanly(rig).await;
}

#[tokio::test]
async fn long_text_is_sent_in_small_pieces_and_in_order() {
    // Windows pierde pulsaciones si llegan demasiadas de golpe: un texto
    // largo (más de 200 eventos de teclado) sale en PDUs pequeños, en orden.
    let mut rig = start_session((800, 600), false, None);
    assert!(matches!(rig.server.recv().await, FromClient::Input(_)));
    let text = "cmd /c echo Prueba-Larga|clip & ".repeat(4);
    let mut expected = Vec::new();
    InputEncoder::new(
        DesktopSize {
            width: 800,
            height: 600,
        },
        InputFlags::SCANCODES | InputFlags::FASTPATH_INPUT | InputFlags::UNICODE,
        Some(&keyboard::US),
    )
    .push(DesktopInput::Text(text.clone()), &mut expected);
    assert!(expected.len() > 200, "{}", expected.len());
    rig.input.send(DesktopInput::Text(text)).unwrap();
    let mut received = Vec::new();
    let mut pieces = 0;
    while received.len() < expected.len() {
        match rig.server.recv().await {
            FromClient::Input(events) => {
                assert!(
                    events.len() <= pacing::CHUNK,
                    "{} eventos en un PDU",
                    events.len()
                );
                received.extend(events);
                pieces += 1;
            }
            other => panic!("se esperaba entrada, no {other:?}"),
        }
    }
    assert_eq!(received, expected);
    assert!(pieces >= expected.len() / pacing::CHUNK, "{pieces} trozos");
    close_cleanly(rig).await;
}

/// Ctrl+V tal como lo reenvía la interfaz.
fn ctrl_v() -> Vec<DesktopInput> {
    [
        (KeyCode::Control, true),
        (KeyCode::Letter(b'v'), true),
        (KeyCode::Letter(b'v'), false),
        (KeyCode::Control, false),
    ]
    .into_iter()
    .map(|(key, pressed)| DesktopInput::Key { key, pressed })
    .collect()
}

/// Los eventos de vía rápida de [`ctrl_v`].
fn ctrl_v_events() -> Vec<FastPathInputEvent> {
    let release = KeyboardFlags::RELEASE;
    vec![
        FastPathInputEvent::KeyboardEvent(KeyboardFlags::empty(), 0x1D),
        FastPathInputEvent::KeyboardEvent(KeyboardFlags::empty(), 0x2F),
        FastPathInputEvent::KeyboardEvent(release, 0x2F),
        FastPathInputEvent::KeyboardEvent(release, 0x1D),
    ]
}

/// Arranca el canal de portapapeles: el servidor se presenta, el cliente le
/// manda su lista (vacía) y el servidor la acepta. Para saber que el
/// cliente ya está listo, el remoto copia un texto y el cliente lo pide.
async fn start_clipboard(server: &mut Server) {
    let hello = server.cliprdr.as_mut().unwrap().start().unwrap();
    server.send_clipboard(hello).await;
    server
        .serve_until("la lista inicial del cliente", |s| {
            s.clip_log.lock().unwrap().copies.len() == 1
        })
        .await;
    server.flush_clipboard().await;
    let copy = server
        .clip_server()
        .initiate_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)])
        .unwrap();
    server.send_clipboard(copy.into()).await;
    server
        .serve_until("el cliente pide el texto copiado en el remoto", |s| {
            s.clip_log.lock().unwrap().requests == 1
        })
        .await;
    let answer = server
        .clip_server()
        .submit_format_data(OwnedFormatDataResponse::new_unicode_string("remoto"))
        .unwrap();
    server.send_clipboard(answer.into()).await;
    server.flush_clipboard().await;
}

#[tokio::test]
async fn ctrl_v_waits_until_the_remote_has_the_local_clipboard() {
    let mut rig = start(
        (800, 600),
        Options {
            clipboard: true,
            ..Options::default()
        },
    );
    let server = &mut rig.server;
    assert!(matches!(server.recv().await, FromClient::Input(_)));
    start_clipboard(server).await;

    // La interfaz pega: anuncia el texto local y reenvía Ctrl+V seguido.
    rig.input
        .send(DesktopInput::ClipboardText("pegado ñ".into()))
        .unwrap();
    for key in ctrl_v() {
        rig.input.send(key).unwrap();
    }
    // Lo primero que llega es el anuncio del portapapeles…
    assert!(matches!(server.recv().await, FromClient::Clipboard));
    let copies = server.clip_log.lock().unwrap().copies.clone();
    assert_eq!(copies.len(), 2);
    assert_eq!(copies[1][0].id(), ClipboardFormatId::CF_UNICODETEXT);
    // …y el Ctrl+V no sale mientras el remoto no lo acepte.
    if let Some(early) = server.recv_within(Duration::from_millis(300)).await {
        panic!("llegó antes de que el remoto aceptara el portapapeles: {early:?}");
    }
    server.flush_clipboard().await;
    match server.recv().await {
        FromClient::Input(events) => assert_eq!(events, ctrl_v_events()),
        other => panic!("se esperaba el Ctrl+V, no {other:?}"),
    }
    // Al pegar, el remoto pide el texto y lo recibe.
    let paste = server
        .clip_server()
        .initiate_paste(ClipboardFormatId::CF_UNICODETEXT)
        .unwrap();
    server.send_clipboard(paste.into()).await;
    server
        .serve_until("el cliente entrega el texto local", |s| {
            !s.clip_log.lock().unwrap().data.is_empty()
        })
        .await;
    assert_eq!(
        server.clip_log.lock().unwrap().data,
        [Some("pegado ñ".to_string())]
    );

    // Si el remoto no contesta, la entrada no se queda esperando para
    // siempre.
    rig.input
        .send(DesktopInput::ClipboardText("sin respuesta".into()))
        .unwrap();
    for key in ctrl_v() {
        rig.input.send(key).unwrap();
    }
    assert!(matches!(server.recv().await, FromClient::Clipboard));
    let started = std::time::Instant::now();
    match server.recv().await {
        FromClient::Input(events) => assert_eq!(events, ctrl_v_events()),
        other => panic!("se esperaba el Ctrl+V, no {other:?}"),
    }
    assert!(
        started.elapsed() >= pacing::CLIPBOARD_HOLD - Duration::from_millis(200),
        "{:?}",
        started.elapsed()
    );
    server.flush_clipboard().await;
    close_cleanly(rig).await;
}

impl Server {
    /// Pide al cliente (parte de) un fichero ofrecido y espera la respuesta.
    async fn ask_contents(&mut self, request: FileContentsRequest) -> Option<Vec<u8>> {
        let before = self.clip_log.lock().unwrap().file_responses.len();
        let stream_id = request.stream_id;
        let messages = self.clip_server().request_file_contents(request).unwrap();
        self.send_clipboard(messages.into()).await;
        self.serve_until("respuesta a una petición de contenido", |s| {
            s.clip_log.lock().unwrap().file_responses.len() > before
        })
        .await;
        let (answered, data) = self.clip_log.lock().unwrap().file_responses.pop().unwrap();
        assert_eq!(answered, stream_id);
        data
    }
}

#[tokio::test]
async fn files_offered_from_here_are_pasted_through_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<(String, Vec<u8>)> = [
        ("vacío.txt", 0),
        ("informe ñ.txt", 13),
        ("con espacios.bin", 70_000),
        // Más de lo que se pide de una vez: llega a trozos, en orden.
        ("grande.bin", 9 * 1024 * 1024 + 5),
    ]
    .into_iter()
    .map(|(name, size)| {
        (
            name.to_string(),
            (0..size).map(|i| (i % 251) as u8).collect(),
        )
    })
    .collect();
    for (name, data) in &files {
        std::fs::write(dir.path().join(name), data).unwrap();
    }
    let mut rig = start(
        (800, 600),
        Options {
            clipboard: true,
            files: true,
            ..Options::default()
        },
    );
    let server = &mut rig.server;
    assert!(matches!(server.recv().await, FromClient::Input(_)));
    start_clipboard(server).await;

    // La interfaz ofrece los ficheros y el usuario pega enseguida con Ctrl+V
    // (con el mismo texto local que había al ofrecerlos).
    rig.input
        .send(DesktopInput::Files(
            crate::desktop::files::FileOrder::Offer {
                paths: files
                    .iter()
                    .map(|(name, _)| dir.path().join(name))
                    .collect(),
                local_text: Some("local".into()),
            },
        ))
        .unwrap();
    rig.input
        .send(DesktopInput::ClipboardText("local".into()))
        .unwrap();
    for key in ctrl_v() {
        rig.input.send(key).unwrap();
    }
    // Primero la lista con los ficheros…
    assert!(matches!(server.recv().await, FromClient::Clipboard));
    let offered = server
        .clip_log
        .lock()
        .unwrap()
        .copies
        .last()
        .cloned()
        .unwrap();
    let format = offered
        .iter()
        .find(|f| f.name() == Some(&ClipboardFormatName::FILE_LIST))
        .expect("lista con ficheros")
        .id();
    // …y el Ctrl+V no sale hasta que el remoto la acepta: si llegara antes,
    // pegaría lo que tuviera antes.
    if let Some(early) = server.recv_within(Duration::from_millis(300)).await {
        panic!("llegó antes de que el remoto aceptara los ficheros: {early:?}");
    }
    server.flush_clipboard().await;
    match server.recv().await {
        FromClient::Input(events) => assert_eq!(events, ctrl_v_events()),
        other => panic!("se esperaba el Ctrl+V, no {other:?}"),
    }

    // El remoto pega: pide la lista y cada fichero (el tamaño y luego los
    // datos a trozos de 4 MiB, cada petición con su flujo).
    let paste = server.clip_server().initiate_paste(format).unwrap();
    server.send_clipboard(paste.into()).await;
    server
        .serve_until("la lista de ficheros", |s| {
            !s.clip_log.lock().unwrap().file_lists.is_empty()
        })
        .await;
    let list = server.clip_log.lock().unwrap().file_lists[0].clone();
    let names: Vec<&str> = list.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        files.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>()
    );
    let mut stream = 1;
    for (index, (name, want)) in files.iter().enumerate() {
        let index = i32::try_from(index).unwrap();
        stream += 1;
        let size = server
            .ask_contents(FileContentsRequest {
                stream_id: stream,
                index,
                flags: FileContentsFlags::SIZE,
                position: 0,
                requested_size: 8,
                data_id: None,
            })
            .await
            .expect("tamaño");
        let size = u64::from_le_bytes(size.try_into().unwrap());
        assert_eq!(size, want.len() as u64, "{name}");
        let mut got = Vec::new();
        while (got.len() as u64) < size {
            stream += 1;
            let requested = (size - got.len() as u64).min(4 * 1024 * 1024) as u32;
            let chunk = server
                .ask_contents(FileContentsRequest {
                    stream_id: stream,
                    index,
                    flags: FileContentsFlags::RANGE,
                    position: got.len() as u64,
                    requested_size: requested,
                    data_id: None,
                })
                .await
                .expect("datos");
            assert_eq!(chunk.len(), requested as usize, "{name}");
            got.extend(chunk);
        }
        assert!(&got == want, "{name}");
    }
    close_cleanly(rig).await;
}

/// Las teclas de cada carácter de `text`, con la distribución de la sesión de
/// pega: lo que debe llegar en cada envío al teclearlo.
fn typed(text: &str) -> Vec<Vec<FastPathInputEvent>> {
    let encoder = InputEncoder::new(
        DesktopSize {
            width: 800,
            height: 600,
        },
        InputFlags::SCANCODES | InputFlags::FASTPATH_INPUT | InputFlags::UNICODE,
        Some(&keyboard::US),
    );
    text.chars().map(|c| encoder.type_char(c)).collect()
}

/// El siguiente aviso de cómo va lo que se teclea.
async fn next_typing(events: &std::sync::mpsc::Receiver<DesktopEvent>) -> TypingEvent {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    loop {
        match events.try_recv() {
            Ok(DesktopEvent::Typing(event)) => return event,
            Ok(_) => continue,
            Err(_) => {
                assert!(
                    tokio::time::Instant::now() < deadline,
                    "la sesión no dice cómo va lo que teclea"
                );
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    }
}

#[tokio::test]
async fn a_text_is_typed_key_by_key_and_without_haste() {
    let sync = FastPathInputEvent::SyncEvent(SynchronizeFlags::NUM_LOCK);
    let mut rig = start_session((800, 600), false, None);
    assert_eq!(rig.server.recv_input().await, [sync]);
    // Con letras, Mayús, un signo, un salto de línea y dos caracteres que no
    // tienen tecla en la distribución (van como Unicode).
    let text = "aB!\nñ€ 9";
    let sent = std::time::Instant::now();
    rig.input
        .send(DesktopInput::Type(TypedText::from_clipboard(text)))
        .unwrap();
    // Primero, el teclado del servidor limpio: sin nada pulsado ni Bloq Mayús.
    assert_eq!(rig.server.recv_input().await, [sync]);
    // Y cada carácter en su envío, entero.
    let expected = typed(text);
    for (c, keys) in text.chars().zip(&expected) {
        assert_eq!(&rig.server.recv_input().await, keys, "{c}");
    }
    let before: usize = expected[..expected.len() - 1].iter().map(Vec::len).sum();
    let took = sent.elapsed();
    assert!(took >= KEY_PAUSE * before as u32, "{took:?}");
    let total = expected.len();
    assert_eq!(
        next_typing(&rig.events).await,
        TypingEvent::Progress { done: 1, total }
    );
    loop {
        if let TypingEvent::Finished { missing } = next_typing(&rig.events).await {
            assert!(!missing);
            break;
        }
    }
    // Al acabar no se pulsa nada más: ni Intro.
    if let Some(more) = rig.server.recv_within(KEY_PAUSE * 20).await {
        panic!("ha llegado algo más: {more:?}");
    }
    close_cleanly(rig).await;
}

#[tokio::test]
async fn typing_stops_between_two_characters() {
    let mut rig = start_session((800, 600), false, None);
    let server = &mut rig.server;
    assert!(matches!(server.recv().await, FromClient::Input(_)));
    let text = "ABCDEFGH".repeat(50);
    let expected = typed(&text);
    rig.input
        .send(DesktopInput::Type(TypedText::password(&text)))
        .unwrap();
    server.recv_input().await;
    let mut received = 0;
    while received < 5 {
        assert_eq!(server.recv_input().await, expected[received]);
        received += 1;
    }
    rig.input.send(DesktopInput::StopTyping).unwrap();
    rig.input.send(DesktopInput::Text("z".into())).unwrap();
    // Lo que ya estuviera enviado son caracteres enteros, y detrás va lo que
    // se teclee a mano.
    let z = typed("z").remove(0);
    loop {
        let keys = server.recv_input().await;
        if keys == z {
            break;
        }
        assert_eq!(keys, expected[received]);
        received += 1;
    }
    assert!(received < expected.len() / 2, "no se ha parado");
    loop {
        if let TypingEvent::Finished { .. } = next_typing(&rig.events).await {
            break;
        }
    }
    if let Some(more) = server.recv_within(KEY_PAUSE * 20).await {
        panic!("sigue tecleando: {more:?}");
    }

    // Cerrar a media escritura también la deja donde esté.
    rig.input
        .send(DesktopInput::Type(TypedText::password(&text)))
        .unwrap();
    server.recv_input().await;
    server.recv_input().await;
    close_cleanly(rig).await;
}

#[tokio::test]
async fn the_desktop_is_not_resized_while_typing() {
    // Con la secuencia de cambio de tamaño, el servidor tira la entrada que
    // le llega: faltarían letras. Se pide al acabar.
    let mut rig = start_session((1024, 768), true, None);
    let server = &mut rig.server;
    assert!(matches!(server.recv().await, FromClient::Input(_)));
    let hello = server.drdynvc.start().unwrap();
    server.send_dynamic(hello).await;
    server
        .serve_until("el canal de «Display Control»", |s| {
            s.display_channel().is_some()
        })
        .await;

    // Bastante más largo que lo que tarda en asentarse un tamaño.
    let text = "abcdefghij".repeat(6);
    let expected = typed(&text);
    assert!(KEY_PAUSE * 2 * 60 > resize::SETTLE * 3);
    rig.input
        .send(DesktopInput::Type(TypedText::from_clipboard(&text)))
        .unwrap();
    rig.input
        .send(DesktopInput::Resize {
            width: 1280,
            height: 800,
        })
        .unwrap();
    server.recv_input().await;
    for keys in &expected {
        assert_eq!(&server.recv_input().await, keys);
        assert!(server.layouts.lock().unwrap().is_empty());
    }
    server
        .serve_until("la petición, ya al acabar", |s| {
            !s.layouts.lock().unwrap().is_empty()
        })
        .await;
    assert_eq!(*server.layouts.lock().unwrap(), [(1280, 800)]);
    close_cleanly(rig).await;
}

#[tokio::test]
async fn typing_waits_for_the_session_to_reactivate() {
    // Si el servidor renegocia por su cuenta a mitad, se espera a que esté
    // listo y se sigue por donde iba.
    let mut rig = start_session((800, 600), false, None);
    let server = &mut rig.server;
    assert!(matches!(server.recv().await, FromClient::Input(_)));
    let text = "abcdefghij".repeat(4);
    let expected = typed(&text);
    rig.input
        .send(DesktopInput::Type(TypedText::from_clipboard(&text)))
        .unwrap();
    server.recv_input().await;
    let mut received = vec![];
    for _ in 0..5 {
        received.push(server.recv_input().await);
    }
    server
        .send_share(ShareControlPdu::ServerDeactivateAll(ServerDeactivateAll))
        .await;
    server.demand_active(800, 600, false).await;
    // (Lo que ya venía de camino.)
    loop {
        match server.recv().await {
            FromClient::Input(keys) => received.push(keys),
            FromClient::Share(pdu) => {
                assert!(matches!(*pdu, ShareControlPdu::ClientConfirmActive(_)));
                break;
            }
            other => panic!("se esperaba Confirm Active, no {other:?}"),
        }
    }
    server.finalize().await;
    if let Some(early) = server.recv_within(KEY_PAUSE * 10).await {
        panic!("ha tecleado sin la sesión lista: {early:?}");
    }
    server
        .send_data(ShareDataPdu::FontMap(FontPdu::default()))
        .await;
    // Primero, el estado del teclado; después, el resto.
    assert!(matches!(
        server.recv_input().await[0],
        FastPathInputEvent::SyncEvent(_)
    ));
    while received.len() < expected.len() {
        received.push(server.recv_input().await);
    }
    assert_eq!(received, expected);
    close_cleanly(rig).await;
}
