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
use ironrdp_pdu::mcs::{DisconnectReason, McsMessage, SendDataIndication, SendDataIndicationCtx};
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

/// Canales MCS de la sesión de pega.
const IO_CHANNEL: u16 = 1003;
const DRDYNVC_CHANNEL: u16 = 1005;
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

/// Lo que llega del cliente, ya clasificado.
#[derive(Debug)]
enum FromClient {
    /// Entrada de vía rápida (teclado, ratón…).
    Input,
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

    /// Lee y clasifica lo siguiente que envíe el cliente; lo que va por los
    /// canales dinámicos se atiende (y contesta) aquí mismo.
    async fn recv(&mut self) -> FromClient {
        let (action, payload) = tokio::time::timeout(PATIENCE, self.framed.read_pdu())
            .await
            .expect("el cliente no envió nada a tiempo")
            .expect("lectura");
        if action == Action::FastPath {
            return FromClient::Input;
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
                FromClient::Input | FromClient::Dynamic => {}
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

    /// El servidor ofrece el escritorio con este tamaño (Demand Active).
    async fn demand_active(&mut self, width: u16, height: u16) {
        let capability_sets = vec![
            CapabilitySet::General(General::default()),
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

/// Actualización gráfica de vía rápida: un rectángulo de un color (BGRX, sin
/// comprimir).
fn solid_update(left: u16, top: u16, width: u16, height: u16, bgrx: [u8; 4]) -> Vec<u8> {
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
    let body = encode_vec(&update).unwrap();
    let mut frame = encode_vec(&FastPathHeader::new(EncryptionFlags::empty(), body.len())).unwrap();
    frame.extend_from_slice(&body);
    frame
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
    /// Resultado del bucle de la sesión y si se había pedido el cierre.
    session: tokio::task::JoinHandle<(Result<()>, bool)>,
}

fn start_session(size: (u16, u16), display_control: bool, tab_size: Option<(u32, u32)>) -> Rig {
    let (client_io, server_io) = tokio::io::duplex(1 << 20);
    let mut static_channels = StaticChannelSet::new();
    if display_control {
        static_channels.insert(
            DrdynvcClient::new()
                .with_dynamic_channel(DisplayControlClient::new(|_| Ok(Vec::new()))),
        );
        static_channels.attach_channel_id(TypeId::of::<DrdynvcClient>(), DRDYNVC_CHANNEL);
    }
    let config = build_config(size, None, false).unwrap();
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
        pointer_software_rendering: true,
        refresh_rect_support: false,
        suppress_output_support: false,
        window_support_level: None,
        monitor_layout: None,
        activation_factory: ConnectionActivationFactory::new(config, IO_CHANNEL, USER_CHANNEL),
        compression_type: None,
    };
    let frame = Framebuffer::shared(u32::from(size.0), u32::from(size.1));
    let (input, mut input_rx) = mpsc::unbounded_channel();
    let (events, _) = std::sync::mpsc::channel();
    let (prompts, _) = std::sync::mpsc::channel();
    let emit = Emitter {
        tx: events,
        prompter: Prompter::new(prompts, Arc::new(|| {})),
    };
    let session_frame = frame.clone();
    let session = tokio::spawn(async move {
        let (_clip_tx, mut clip_rx) = mpsc::unbounded_channel();
        let mut clipboard = Clipboard::new(false);
        let mut close_requested = false;
        let outcome = active_session(
            TokioFramed::new(client_io),
            result,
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
    let server = Server {
        framed: TokioFramed::new(server_io),
        drdynvc: StaticVirtualChannel::new(DrdynvcServer::new().with_dynamic_channel(
            DisplayControlServer::new(Box::new(Layouts(layouts.clone()))),
        )),
        layouts,
    };
    Rig {
        server,
        input,
        frame,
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
    assert!(matches!(server.recv().await, FromClient::Input));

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
    server.demand_active(1280, 801).await;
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
    assert!(matches!(server.recv().await, FromClient::Input));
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
    assert!(matches!(rig.server.recv().await, FromClient::Input));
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
    assert!(matches!(rig.server.recv().await, FromClient::Input));
    assert_eq!(size_of(&rig.frame), (800, 600));

    // Aun así el servidor puede cambiar el tamaño por su cuenta (lo hace
    // `freerdp-shadow` al conectar): la reactivación se atiende igual.
    rig.server
        .send_share(ShareControlPdu::ServerDeactivateAll(ServerDeactivateAll))
        .await;
    rig.server.demand_active(1024, 768).await;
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
    close_cleanly(rig).await;
}

#[tokio::test]
async fn server_ending_the_session_while_reactivating_is_not_an_error() {
    // En lugar de reactivar, el servidor se despide (p. ej. porque el
    // usuario ha cerrado su sesión allí).
    let mut rig = start_session((800, 600), false, None);
    assert!(matches!(rig.server.recv().await, FromClient::Input));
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
