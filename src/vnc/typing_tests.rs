//! Teclear por VNC ([`DesktopInput::Type`]) contra un servidor de pega en
//! memoria: qué teclas salen, a qué ritmo y qué queda al parar. (Que a un
//! servidor de verdad le llegue lo que se escribe se prueba en
//! `tests/vnc_integration.rs`.)

use std::time::Instant;

use tokio::io::DuplexStream;

use super::*;
use crate::desktop::typing::{KEY_PAUSE, TypedText, TypingEvent};

const SHIFT: u32 = 0xFFE1;
const ENTER: u32 = 0xFF0D;
/// Margen para lo que depende de otras tareas (la máquina puede ir cargada).
const PATIENCE: Duration = Duration::from_secs(20);

/// Una sesión establecida, con el extremo del servidor a mano.
struct Rig {
    server: DuplexStream,
    input: mpsc::UnboundedSender<DesktopInput>,
    events: std::sync::mpsc::Receiver<DesktopEvent>,
    session: tokio::task::JoinHandle<Result<()>>,
}

async fn start() -> Rig {
    let (client, mut server) = tokio::io::duplex(1 << 16);
    let (input, input_rx) = mpsc::unbounded_channel();
    let (tx, events) = std::sync::mpsc::channel();
    let (prompts, _) = std::sync::mpsc::channel();
    let session = tokio::spawn(async move {
        let (rd, wr) = tokio::io::split(client);
        let emit: Emit = Arc::new(move |event| {
            let _ = tx.send(event);
        });
        run(
            rd,
            wr,
            &Session::default(),
            None,
            &Prompter::new(prompts, Arc::new(|| {})),
            &[ENC_RAW],
            input_rx,
            Framebuffer::shared(1, 1),
            emit,
        )
        .await
    });
    // El saludo del servidor, todo seguido: versión, un tipo de seguridad
    // (ninguna), que sí, y una pantalla de 4×4 sin nombre.
    let hello = [
        &b"RFB 003.008\n"[..],
        &[1, 1],
        &[0; 4],
        &[0, 4, 0, 4],
        &[0; 16],
        &[0; 4],
    ]
    .concat();
    server.write_all(&hello).await.unwrap();
    // El del cliente: versión, seguridad, sesión compartida, formato de
    // píxel, dos codificaciones y la primera petición de imagen.
    let mut answer = [0u8; 12 + 1 + 1 + 20 + (4 + 2 * 4) + 10];
    server.read_exact(&mut answer).await.unwrap();
    Rig {
        server,
        input,
        events,
        session,
    }
}

impl Rig {
    /// La siguiente tecla que recibe el servidor: si es pulsarla o soltarla,
    /// su *keysym* y cuándo ha llegado.
    async fn key(&mut self) -> (bool, u32, Instant) {
        let mut msg = [0u8; 8];
        tokio::time::timeout(PATIENCE, self.server.read_exact(&mut msg))
            .await
            .expect("no llega ninguna tecla")
            .unwrap();
        assert_eq!(msg[0], 4, "no es una tecla: {msg:?}");
        let keysym = u32::from_be_bytes([msg[4], msg[5], msg[6], msg[7]]);
        (msg[1] == 1, keysym, Instant::now())
    }

    /// El siguiente aviso de cómo va lo que se teclea.
    async fn typing(&mut self) -> TypingEvent {
        let deadline = Instant::now() + PATIENCE;
        loop {
            match self.events.try_recv() {
                Ok(DesktopEvent::Typing(event)) => return event,
                Ok(_) => {}
                Err(_) => {
                    assert!(Instant::now() < deadline, "la sesión no dice cómo va");
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }
        }
    }

    /// Hasta que dice que ya no teclea nada.
    async fn finished(&mut self) -> TypingEvent {
        loop {
            if let event @ TypingEvent::Finished { .. } = self.typing().await {
                return event;
            }
        }
    }

    /// Al servidor no le llega nada durante un rato.
    async fn silence(&mut self) {
        let mut byte = [0u8; 1];
        let more = tokio::time::timeout(KEY_PAUSE * 20, self.server.read(&mut byte)).await;
        assert!(more.is_err(), "ha llegado algo más: {more:?}");
    }
}

#[test]
fn what_needs_shift_is_typed_with_it() {
    let tap = |keysym| vec![(true, keysym), (false, keysym)];
    let shifted = |keysym| {
        vec![
            (true, SHIFT),
            (true, keysym),
            (false, keysym),
            (false, SHIFT),
        ]
    };
    for c in ['a', '1', ' ', '-', '/', '\'', 'ñ', 'á', 'º', '¡', 'ß'] {
        assert_eq!(typed_keys(c), tap(char_keysym(c)), "{c}");
    }
    for c in ['A', 'Ñ', 'É', '!', '@', '"', '_', '?', '~', '|'] {
        assert_eq!(typed_keys(c), shifted(char_keysym(c)), "{c}");
    }
    // El euro no está en ese teclado: va solo, con su carácter Unicode.
    assert_eq!(typed_keys('€'), tap(0x0100_20AC));
    assert_eq!(typed_keys('\n'), tap(ENTER));
    assert_eq!(typed_keys('\t'), tap(0xFF09));
}

#[tokio::test]
async fn a_text_is_typed_whole_in_order_and_without_haste() {
    let mut rig = start().await;
    let text = "Contraseña: Ñ€!\n¿a1?";
    let sent = Instant::now();
    rig.input
        .send(DesktopInput::Type(TypedText::from_clipboard(text)))
        .unwrap();
    // Cuándo llega el último carácter y las teclas de los de antes.
    let (mut last, mut before) = (sent, 0);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let expected = typed_keys(c);
        for want in &expected {
            let (down, keysym, at) = rig.key().await;
            assert_eq!((down, keysym), *want, "{c}");
            last = at;
        }
        if chars.peek().is_some() {
            before += expected.len() as u32;
        }
    }
    assert!(
        last - sent >= KEY_PAUSE * before,
        "{:?} para {before} pulsaciones",
        last - sent
    );
    // Se cuenta que se ha empezado y que se ha acabado.
    let total = text.chars().count();
    assert_eq!(rig.typing().await, TypingEvent::Progress { done: 1, total });
    assert_eq!(
        rig.finished().await,
        TypingEvent::Finished { missing: false }
    );
    // Y no se pulsa nada más: ni Intro.
    rig.silence().await;
    rig.input.send(DesktopInput::Close).unwrap();
    rig.session.await.unwrap().unwrap();
}

#[tokio::test]
async fn typing_stops_halfway_with_nothing_held() {
    let mut rig = start().await;
    let text = "ABCDEFGH".repeat(50);
    rig.input
        .send(DesktopInput::Type(TypedText::password(&text)))
        .unwrap();
    // Con unas cuantas ya recibidas, se para.
    let mut received = vec![];
    for _ in 0..10 {
        let (down, keysym, _) = rig.key().await;
        received.push((down, keysym));
    }
    rig.input.send(DesktopInput::StopTyping).unwrap();
    rig.finished().await;
    // Lo que se teclee después a mano llega detrás de caracteres enteros.
    rig.input.send(DesktopInput::Text("z".into())).unwrap();
    loop {
        let (down, keysym, _) = rig.key().await;
        if keysym == char_keysym('z') {
            assert!(down);
            break;
        }
        received.push((down, keysym));
    }
    assert_eq!(rig.key().await.1, char_keysym('z'));
    let mut held = std::collections::BTreeSet::new();
    for &(down, keysym) in &received {
        let changed = if down {
            held.insert(keysym)
        } else {
            held.remove(&keysym)
        };
        assert!(changed, "{received:?}");
    }
    assert!(held.is_empty(), "han quedado pulsadas: {held:?}");
    let expected: Vec<_> = text.chars().flat_map(typed_keys).collect();
    assert!(expected.starts_with(&received), "{received:?}");
    assert!(received.len() < expected.len() / 2, "no se ha parado");
    rig.silence().await;

    // Parar cuando no se teclea nada no es nada: ni teclas ni avisos.
    rig.input.send(DesktopInput::StopTyping).unwrap();
    rig.silence().await;
    assert!(rig.events.try_recv().is_err());

    // Y si la conexión se corta a mitad, la sesión acaba.
    rig.input
        .send(DesktopInput::Type(TypedText::password(&text)))
        .unwrap();
    rig.key().await;
    drop(rig.server);
    let ended = tokio::time::timeout(PATIENCE, rig.session).await;
    assert!(ended.is_ok(), "la sesión sigue tecleando sin servidor");
}

/// El salto de línea de Windows son dos caracteres, pero un solo Intro.
#[tokio::test]
async fn a_windows_line_break_is_a_single_enter() {
    let mut rig = start().await;
    let text = "a\r\nb\rc\n";
    rig.input.send(DesktopInput::Text(text.into())).unwrap();
    let [a, b, c] = ['a', 'b', 'c'].map(char_keysym);
    for keysym in [a, ENTER, b, ENTER, c, ENTER] {
        for down in [true, false] {
            let (pressed, received, _) = rig.key().await;
            assert_eq!((pressed, received), (down, keysym));
        }
    }
    rig.silence().await;
}
