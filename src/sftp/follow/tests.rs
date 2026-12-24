//! Pruebas de «seguir un fichero»: lo que se guarda (tope, filtro, líneas a
//! medias) y el bucle de lectura (lo nuevo, truncado, rotado, cortes).

use std::sync::Mutex;

use super::*;

fn texts(buffer: &Buffer, filter: &str) -> Vec<String> {
    buffer
        .visible(filter)
        .map(|line| line.text.clone())
        .collect()
}

#[test]
fn lines_arrive_piece_by_piece_and_the_last_may_be_incomplete() {
    let mut buffer = Buffer::new(DEFAULT_LINES);
    buffer.push_text("primera\nsegunda\n");
    assert_eq!(texts(&buffer, ""), ["primera", "segunda"]);
    assert_eq!(buffer.received(), 2);
    assert!(buffer.lines().iter().all(|line| !line.partial));

    // Un trozo sin salto de línea queda a medias y crece con el siguiente.
    buffer.push_text("ter");
    assert_eq!(texts(&buffer, ""), ["primera", "segunda", "ter"]);
    assert_eq!(buffer.received(), 3);
    assert!(buffer.lines().back().unwrap().partial);
    buffer.push_text("cera\ncuarta");
    assert_eq!(
        texts(&buffer, ""),
        ["primera", "segunda", "tercera", "cuarta"]
    );
    assert_eq!(buffer.received(), 4);
    buffer.push_text("\n");
    assert_eq!(buffer.received(), 4);
    assert!(!buffer.lines().back().unwrap().partial);

    // Líneas vacías del fichero sí son líneas.
    buffer.push_text("\n\n");
    assert_eq!(buffer.received(), 6);
    assert_eq!(buffer.lines().len(), 6);

    // Lo que escribe el servidor no se interpreta: se ve.
    let mut buffer = Buffer::new(DEFAULT_LINES);
    buffer.push_text("\u{1b}[31mrojo\u{1b}[0m\ttab\r\nfin\n");
    assert_eq!(texts(&buffer, ""), ["·[31mrojo·[0m\ttab", "fin"]);

    // Una línea larguísima se corta (y lo que venga detrás ya no se guarda).
    let mut buffer = Buffer::new(DEFAULT_LINES);
    buffer.push_text(&"x".repeat(MAX_LINE_CHARS + 50));
    buffer.push_text("y");
    let line = &buffer.lines()[0].text;
    assert_eq!(line.chars().count(), MAX_LINE_CHARS + 1);
    assert!(line.ends_with('…'));
}

#[test]
fn only_the_last_lines_are_kept_and_it_is_said() {
    let mut buffer = Buffer::new(MIN_LINES);
    for i in 0..(MIN_LINES + 25) {
        buffer.push_text(&format!("línea {i}\n"));
    }
    assert_eq!(buffer.lines().len(), MIN_LINES as usize);
    assert_eq!(buffer.received(), u64::from(MIN_LINES) + 25);
    assert_eq!(buffer.dropped(), 25);
    assert_eq!(buffer.lines()[0].text, "línea 25");

    // El tope tiene sus límites y recorta al bajarlo.
    assert_eq!(Buffer::new(1).max(), MIN_LINES as usize);
    assert_eq!(Buffer::new(u32::MAX).max(), MAX_LINES as usize);
    buffer.set_max(MIN_LINES + 10);
    assert_eq!(buffer.max(), (MIN_LINES + 10) as usize);
    buffer.set_max(10);
    assert_eq!(buffer.lines().len(), MIN_LINES as usize);
}

#[test]
fn the_filter_hides_lines_without_losing_them() {
    let mut buffer = Buffer::new(DEFAULT_LINES);
    buffer.push_text("todo bien\nERROR de disco\naviso\n");
    buffer.note("Se ha perdido la conexión");
    buffer.push_text("otro error\n");
    // Sin distinguir mayúsculas ni tildes; los avisos se ven siempre.
    assert_eq!(
        texts(&buffer, "error"),
        ["ERROR de disco", "Se ha perdido la conexión", "otro error"]
    );
    assert_eq!(
        texts(&buffer, "AVISO"),
        ["aviso", "Se ha perdido la conexión"]
    );
    // Quitarlo devuelve todo: nada se ha perdido.
    assert_eq!(texts(&buffer, "").len(), 5);
    assert_eq!(buffer.received(), 4, "los avisos no son líneas del fichero");
    // El texto que se copia o se guarda es el que se ve.
    // Lo que se copia lleva también los avisos: son parte del registro.
    assert_eq!(
        buffer.text("de disco"),
        "ERROR de disco\nSe ha perdido la conexión\n"
    );
    assert!(buffer.text("").ends_with("otro error\n"));
    // Un aviso cierra la línea que estuviera a medias.
    let mut buffer = Buffer::new(DEFAULT_LINES);
    buffer.push_text("a medias");
    buffer.note("corte");
    buffer.push_text("otra\n");
    assert_eq!(texts(&buffer, ""), ["a medias", "corte", "otra"]);
}

// --- El bucle de lectura ------------------------------------------------

/// Un fichero de mentira: se le puede escribir, truncar, quitar y romper la
/// «conexión».
#[derive(Default)]
struct Fake {
    bytes: Vec<u8>,
    /// No está (lo han rotado).
    gone: bool,
    /// Veces que la «conexión» va a fallar antes de volver a funcionar.
    broken: u32,
    /// Vueltas que ha dado el bucle: las pruebas esperan a que avance, en
    /// vez de a un tiempo fijo.
    polls: u32,
}

type Shared = Arc<Mutex<Fake>>;

struct FakeSource(Shared);

impl Source for FakeSource {
    async fn size(&mut self) -> Result<Option<u64>> {
        let mut fake = self.0.lock().unwrap();
        fake.polls += 1;
        if fake.broken > 0 {
            fake.broken -= 1;
            anyhow::bail!("conexión caída");
        }
        if fake.gone {
            return Ok(None);
        }
        Ok(Some(fake.bytes.len() as u64))
    }

    async fn read_at(&mut self, offset: u64, max: usize) -> Result<Vec<u8>> {
        let fake = self.0.lock().unwrap();
        let start = (offset as usize).min(fake.bytes.len());
        let end = (start + max).min(fake.bytes.len());
        Ok(fake.bytes[start..end].to_vec())
    }

    async fn revive(&mut self) -> Result<()> {
        if self.0.lock().unwrap().broken > 0 {
            anyhow::bail!("sigue caída");
        }
        Ok(())
    }
}

fn write(shared: &Shared, text: &str) {
    shared
        .lock()
        .unwrap()
        .bytes
        .extend_from_slice(text.as_bytes());
}

/// Sigue el fichero de mentira: primero con lo que [`before`] le deje
/// escrito, y luego cambiándolo paso a paso. Devuelve lo que se habría visto
/// en la ventana. No espera tiempos: entre un paso y el siguiente espera a
/// que el bucle haya dado dos vueltas enteras.
fn run(
    start_tail: u64,
    before: impl FnOnce(&Shared),
    script: impl Fn(&Shared, u32) -> bool,
) -> Buffer {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let shared: Shared = Arc::default();
    before(&shared);
    let buffer = Arc::new(Mutex::new(Buffer::new(DEFAULT_LINES)));
    let stop = Arc::new(AtomicBool::new(false));
    let emit = {
        let buffer = buffer.clone();
        move |ev: FollowEvent| {
            let mut buffer = buffer.lock().unwrap();
            match ev {
                FollowEvent::Text(text) => buffer.push_text(&text),
                // Un corte o una rotación se cuentan y se sigue, como hace
                // `tail -F`: no se borra lo que ya se había visto.
                FollowEvent::Note(text) | FollowEvent::Restart(text) => buffer.note(text),
                FollowEvent::SaveSecrets(_) | FollowEvent::Closed(_) => {}
            }
            true
        }
    };
    let timing = Timing {
        poll: Duration::from_millis(1),
        retries: vec![Duration::from_millis(1)],
    };
    rt.block_on(async {
        let follower = follow(
            FakeSource(shared.clone()),
            start_tail,
            &timing,
            &stop,
            &emit,
        );
        let driver = async {
            let mut step = 0;
            loop {
                if !script(&shared, step) {
                    stop.store(true, Ordering::Relaxed);
                    return;
                }
                let seen = shared.lock().unwrap().polls;
                while shared.lock().unwrap().polls < seen + 2 {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                step += 1;
            }
        };
        tokio::join!(follower, driver);
    });
    drop(emit);
    Arc::try_unwrap(buffer).unwrap().into_inner().unwrap()
}

#[test]
fn what_gets_appended_is_read_from_where_it_was() {
    let buffer = run(
        TAIL_BYTES,
        |_| {},
        |shared, step| {
            match step {
                0 => write(shared, "uno\ndos\n"),
                1 => write(shared, "tres\n"),
                // Un carácter partido entre dos lecturas no se estropea.
                2 => shared.lock().unwrap().bytes.push(0xC3),
                3 => shared
                    .lock()
                    .unwrap()
                    .bytes
                    .extend_from_slice(&[0xB1, b'\n']),
                _ => return false,
            }
            true
        },
    );
    assert_eq!(texts(&buffer, ""), ["uno", "dos", "tres", "ñ"]);
    assert_eq!(buffer.received(), 4);
}

#[test]
fn it_starts_at_the_end_of_a_long_file() {
    let buffer = run(
        10,
        |shared| write(shared, "vieja larguísima\nla última\n"),
        |shared, step| {
            match step {
                0 => write(shared, "nueva\n"),
                _ => return false,
            }
            true
        },
    );
    // Con 10 bytes de cola, lo de antes no se ve y la línea que queda
    // partida se tira: solo se ve lo que llega después.
    let lines = texts(&buffer, "");
    assert!(lines[0].contains("final del fichero"), "{lines:?}");
    assert_eq!(&lines[1..], ["nueva"]);
}

#[test]
fn a_truncated_file_starts_over() {
    let buffer = run(
        TAIL_BYTES,
        |shared| write(shared, "antes\n"),
        |shared, step| {
            match step {
                // Lo han vaciado y han escrito algo más corto.
                0 => shared.lock().unwrap().bytes = b"fin\n".to_vec(),
                _ => return false,
            }
            true
        },
    );
    let lines = texts(&buffer, "");
    assert_eq!(lines[0], "antes");
    assert!(lines[1].contains("truncado o sustituido"), "{lines:?}");
    assert_eq!(&lines[2..], ["fin"]);
}

#[test]
fn a_rotated_file_is_noticed_and_read_from_the_start() {
    let buffer = run(
        TAIL_BYTES,
        |_| {},
        |shared, step| {
            match step {
                0 => write(shared, "antes del giro\n"),
                1 => {
                    let mut fake = shared.lock().unwrap();
                    fake.gone = true;
                    fake.bytes.clear();
                }
                2 => {
                    let mut fake = shared.lock().unwrap();
                    fake.gone = false;
                    fake.bytes = b"el nuevo\n".to_vec();
                }
                _ => return false,
            }
            true
        },
    );
    let lines = texts(&buffer, "");
    assert_eq!(lines[0], "antes del giro");
    assert!(lines[1].contains("ya no está"), "{lines:?}");
    assert!(lines[2].contains("de nuevo por el principio"), "{lines:?}");
    assert_eq!(&lines[3..], ["el nuevo"]);
}

#[test]
fn a_broken_connection_is_told_and_it_carries_on_where_it_was() {
    let buffer = run(
        TAIL_BYTES,
        |_| {},
        |shared, step| {
            match step {
                0 => write(shared, "antes del corte\n"),
                1 => shared.lock().unwrap().broken = 1,
                // Mientras estaba caída, el fichero ha seguido creciendo.
                2 => write(shared, "después del corte\n"),
                _ => return false,
            }
            true
        },
    );
    let lines = texts(&buffer, "");
    assert_eq!(lines[0], "antes del corte");
    assert!(lines[1].contains("perdido la conexión"), "{lines:?}");
    assert!(lines[2].contains("Conexión recuperada"), "{lines:?}");
    // Lo de después llega una sola vez y sin repetir lo de antes.
    assert_eq!(&lines[3..], ["después del corte"]);
}

/// Lo que se lee como root no se vuelve a abrir solo: cuando se acaba, se dice
/// por qué y se deja de seguir.
#[test]
fn a_source_that_is_over_is_not_opened_again() {
    struct Ending(u32);
    impl Source for Ending {
        async fn size(&mut self) -> Result<Option<u64>> {
            anyhow::ensure!(self.0 > 0, "Se ha apagado el modo sudo");
            self.0 -= 1;
            Ok(Some(5))
        }
        async fn read_at(&mut self, offset: u64, _: usize) -> Result<Vec<u8>> {
            Ok(b"hola\n"[offset as usize..].to_vec())
        }
        async fn revive(&mut self) -> Result<()> {
            panic!("se ha intentado volver a abrir");
        }
        fn is_over(&self) -> bool {
            self.0 == 0
        }
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let seen = Mutex::new(vec![]);
    let emit = |ev: FollowEvent| {
        seen.lock().unwrap().push(match ev {
            FollowEvent::Text(text) => text,
            FollowEvent::Closed(why) => format!("fin: {}", why.unwrap_or_default()),
            FollowEvent::Note(text) | FollowEvent::Restart(text) => text,
            FollowEvent::SaveSecrets(_) => unreachable!(),
        });
        true
    };
    let timing = Timing {
        poll: Duration::from_millis(1),
        retries: vec![Duration::from_millis(1)],
    };
    let stop = AtomicBool::new(false);
    rt.block_on(follow(Ending(3), TAIL_BYTES, &timing, &stop, &emit));
    assert_eq!(
        *seen.lock().unwrap(),
        ["hola\n", "fin: Se ha apagado el modo sudo"]
    );
}

/// Un servidor de mentira que cuenta las veces que se conecta con él.
struct Server {
    /// Lo que pasa en cada conexión nueva; cuando se acaban, salen bien.
    refusals: VecDeque<&'static str>,
    /// Lo que contesta a cada lectura; cuando se acaban, salen bien.
    denials: VecDeque<Denial>,
    /// Vueltas buenas que da antes de que la prueba acabe.
    left: u32,
    connections: u32,
    connected: bool,
    over: bool,
    secrets: Vec<(String, String)>,
}

/// Lo que puede pasar al leer.
#[derive(Clone, Copy)]
enum Denial {
    /// Contesta que no, y la conexión sigue.
    Refused,
    /// Se corta la conexión.
    Cut,
}

impl Server {
    fn connect(&mut self) -> Result<()> {
        if !self.connected {
            self.connections += 1;
            if let Some(error) = self.refusals.pop_front() {
                self.over = !crate::ssh::worth_retrying(error);
                anyhow::bail!("{error}");
            }
            self.connected = true;
            self.secrets = vec![("id/password".into(), "la clave".into())];
        }
        Ok(())
    }
}

/// (Prestado, para poder mirar las cuentas al acabar.)
struct ServerSource(Arc<Mutex<Server>>, Arc<AtomicBool>);

impl Source for ServerSource {
    async fn size(&mut self) -> Result<Option<u64>> {
        let mut server = self.0.lock().unwrap();
        server.connect()?;
        match server.left.checked_sub(1) {
            Some(left) => server.left = left,
            None => self.1.store(true, Ordering::Relaxed),
        }
        Ok(Some(5))
    }
    async fn read_at(&mut self, offset: u64, _: usize) -> Result<Vec<u8>> {
        let mut server = self.0.lock().unwrap();
        server.connect()?;
        match server.denials.pop_front() {
            Some(Denial::Refused) => anyhow::bail!("Permission denied"),
            Some(Denial::Cut) => {
                server.connected = false;
                anyhow::bail!("Connection reset by peer")
            }
            None => Ok(b"hola\n"[offset as usize..].to_vec()),
        }
    }
    async fn revive(&mut self) -> Result<()> {
        let mut server = self.0.lock().unwrap();
        server.connected = false;
        server.connect()
    }
    fn is_connected(&self) -> bool {
        self.0.lock().unwrap().connected
    }
    fn is_over(&self) -> bool {
        self.0.lock().unwrap().over
    }
    fn take_secrets(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.0.lock().unwrap().secrets)
    }
}

/// Sigue un fichero de ese servidor: lo que se ha visto y las conexiones que
/// ha hecho falta abrir.
fn follow_server(refusals: &[&'static str], denials: &[Denial]) -> (Vec<String>, u32) {
    let server = Arc::new(Mutex::new(Server {
        refusals: refusals.iter().copied().collect(),
        denials: denials.iter().copied().collect(),
        left: denials.len() as u32 + 3,
        connections: 0,
        connected: false,
        over: false,
        secrets: vec![],
    }));
    let stop = Arc::new(AtomicBool::new(false));
    let seen = Mutex::new(vec![]);
    let emit = |ev: FollowEvent| {
        seen.lock().unwrap().push(match ev {
            FollowEvent::Text(text) => text.trim_end().to_string(),
            FollowEvent::Note(text) | FollowEvent::Restart(text) => text,
            FollowEvent::SaveSecrets(secrets) => format!("guardar {}", secrets.len()),
            FollowEvent::Closed(why) => format!("fin: {}", why.unwrap_or_default()),
        });
        true
    };
    let timing = Timing {
        poll: Duration::from_millis(1),
        retries: vec![Duration::from_millis(1)],
    };
    let source = ServerSource(server.clone(), stop.clone());
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    rt.block_on(async {
        let follower = follow(source, TAIL_BYTES, &timing, &stop, &emit);
        let limit = Duration::from_secs(20);
        tokio::time::timeout(limit, follower)
            .await
            .expect("sigue insistiendo");
    });
    let connections = server.lock().unwrap().connections;
    (seen.into_inner().unwrap(), connections)
}

/// Una contraseña que se rechaza o se cancela no se vuelve a probar: varios
/// intentos seguidos pueden bloquear la cuenta.
#[test]
fn a_refused_password_is_not_tried_again() {
    for error in [
        "La autenticación ha fallado: contraseña incorrecta",
        "Conexión cancelada",
        "Authentication failed: wrong password",
    ] {
        let (seen, connections) = follow_server(&[error; 5], &[]);
        assert_eq!(seen, [format!("fin: {error}")]);
        assert_eq!(connections, 1);
        // Tampoco si es al volver de un corte.
        let refusals = ["No hay red", error, error, error];
        let (seen, connections) = follow_server(&refusals, &[]);
        assert_eq!(
            seen,
            [
                "Se ha perdido la conexión: No hay red".to_string(),
                format!("fin: {error}")
            ]
        );
        assert_eq!(connections, 2);
    }
}

/// Mientras no hay red, cada espera acaba en un solo intento.
#[test]
fn every_wait_is_followed_by_a_single_attempt() {
    let (seen, connections) = follow_server(&["No hay red"; 6], &[]);
    // (Seis que fallan y el que sale.)
    assert_eq!(connections, 7);
    assert_eq!(
        seen,
        [
            "Se ha perdido la conexión: No hay red",
            "Conexión recuperada: se sigue desde el byte 0.",
            "guardar 1",
            "hola"
        ]
    );
}

/// Si el servidor no deja leer el fichero, la conexión vale: se dice una vez y
/// se vuelve a mirar por ella, sin abrir otra cada vez.
#[test]
fn a_file_that_cannot_be_read_does_not_open_more_connections() {
    let (seen, connections) = follow_server(&[], &[Denial::Refused; 5]);
    assert_eq!(connections, 1);
    assert_eq!(
        seen,
        ["guardar 1", "No se pudo leer: Permission denied", "hola"]
    );
    // Un corte a mitad sí pide otra, con su espera y su aviso.
    let (seen, connections) = follow_server(&[], &[Denial::Cut; 2]);
    assert_eq!(connections, 3);
    let cut = "Se ha perdido la conexión: Connection reset by peer";
    let back = "Conexión recuperada: se sigue desde el byte 0.";
    assert_eq!(
        seen,
        [
            "guardar 1",
            cut,
            back,
            "guardar 1",
            cut,
            back,
            "guardar 1",
            "hola"
        ]
    );
}

/// Qué es una respuesta del servidor y qué un fallo de la conexión.
#[test]
fn answers_are_told_from_broken_connections() {
    use russh_sftp::protocol::Status;
    let status = |status_code| {
        SftpError::Status(Status {
            id: 1,
            status_code,
            error_message: "no".into(),
            language_tag: String::new(),
        })
    };
    let denied = StatusCode::PermissionDenied;
    assert_eq!(answer(&status(denied).into()), Some(denied));
    // Al leer llega envuelto en un error de entrada y salida.
    let wrapped = std::io::Error::from(status(denied));
    assert_eq!(answer(&wrapped.into()), Some(denied));
    let context = anyhow::Error::new(status(denied)).context("al abrir");
    assert_eq!(answer(&context), Some(denied));
    let only_text = std::io::Error::other("Failure");
    assert_eq!(answer(&only_text.into()), Some(StatusCode::Failure));
    for broken in [
        SftpError::Timeout.into(),
        std::io::Error::from(SftpError::Timeout).into(),
        std::io::Error::from(std::io::ErrorKind::BrokenPipe).into(),
        anyhow!("otra cosa"),
    ] {
        assert_eq!(answer(&broken), None, "{broken:?}");
    }
}
