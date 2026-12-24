use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::*;

const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;
const T0: u64 = 1_800_000_000;

#[test]
fn versions_are_parsed_strictly_and_compared() {
    assert_eq!(parse_version("v0.8.0"), Some((0, 8, 0)));
    assert_eq!(parse_version(" 1.20.3\n"), Some((1, 20, 3)));
    for bad in [
        "",
        "v",
        "1.2",
        "1.2.3.4",
        "1.2.x",
        "v1.2.3-beta",
        "1..3",
        "-1.2.3",
        "1.2.3 4",
        "9999999.1.1",
        "<b>1.2.3</b>",
    ] {
        assert_eq!(parse_version(bad), None, "{bad:?}");
    }
    assert!(is_newer("0.8.1", "0.8.0"));
    assert!(is_newer("v0.10.0", "0.9.9"));
    assert!(is_newer("1.0.0", "0.99.99"));
    assert!(!is_newer("0.8.0", "0.8.0"));
    assert!(!is_newer("0.7.9", "0.8.0"));
    // Lo que no es una versión nunca es «más nuevo».
    assert!(!is_newer("ultima", "0.8.0"));
    assert!(!is_newer("9.9.9", "desconocida"));
}

#[test]
fn the_redirect_gives_the_version() {
    let ok = "HTTP/1.1 302 Found\r\nServer: github.com\r\n\
              Location: https://github.com/marc-mora/GodRemote/releases/tag/v1.4.2\r\n\r\n";
    assert_eq!(version_from_response(ok).as_deref(), Some("1.4.2"));
    // Cabeceras en minúsculas (HTTP/2 traducido) y otros códigos de redirección.
    let lower = "HTTP/1.1 301 Moved\r\nlocation: /marc-mora/GodRemote/releases/tag/0.9.0\r\n\r\n";
    assert_eq!(version_from_response(lower).as_deref(), Some("0.9.0"));
    // Sin versiones publicadas se redirige a la lista: no hay nada.
    let none =
        "HTTP/1.1 302 Found\r\nLocation: https://github.com/marc-mora/GodRemote/releases\r\n\r\n";
    assert_eq!(version_from_response(none), None);
    // Ni un 200, ni una etiqueta rara, ni basura cuentan.
    for bad in [
        "HTTP/1.1 200 OK\r\nLocation: https://x/releases/tag/v1.2.3\r\n\r\n",
        "HTTP/1.1 302 Found\r\nLocation: https://x/releases/tag/v1.2.3-rc1\r\n\r\n",
        "HTTP/1.1 302 Found\r\nLocation: https://x/releases/tag/<script>\r\n\r\n",
        "HTTP/1.1 302 Found\r\n\r\n",
        "",
        "\u{0}\u{1}\u{2}",
    ] {
        assert_eq!(version_from_response(bad), None, "{bad:?}");
    }
}

#[test]
fn the_question_is_one_small_request() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let (mut client, mut server) = tokio::io::duplex(64 * 1024);
        let served = tokio::spawn(async move {
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                server.read_exact(&mut byte).await.unwrap();
                request.push(byte[0]);
            }
            server
                .write_all(
                    b"HTTP/1.1 302 Found\r\nLocation: https://github.com/marc-mora/GodRemote/releases/tag/v9.9.9\r\nContent-Length: 0\r\n\r\n",
                )
                .await
                .unwrap();
            String::from_utf8(request).unwrap()
        });
        assert_eq!(ask(&mut client).await.as_deref(), Ok("9.9.9"));
        let request = served.await.unwrap();
        assert!(request.starts_with("HEAD /marc-mora/GodRemote/releases/latest HTTP/1.1\r\n"));
        assert!(request.contains("\r\nHost: github.com\r\n"));
        // Nada más que la versión del programa viaja en la petición.
        let lines: Vec<&str> = request.trim_end().split("\r\n").collect();
        assert_eq!(lines.len(), 5, "{request}");
        assert!(lines.iter().all(|l| !l.to_lowercase().contains("cookie")));

        // Una respuesta enorme o que no termina no se lee sin límite, y el
        // detalle del fallo no la copia entera.
        let (mut client, mut server) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move {
            let junk = vec![b'x'; 8 * 1024];
            while server.write_all(&junk).await.is_ok() {}
        });
        let failed = ask(&mut client).await.unwrap_err();
        assert_eq!(failed.reason, Reason::Answer);
        assert!(failed.detail.chars().count() <= 81, "{}", failed.detail);

        // Lo que conteste otra cosa (un portal cautivo, un proxy que
        // bloquea) se dice con su primera línea, sin caracteres raros.
        let (mut client, mut server) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move {
            let mut buffer = [0u8; 1024];
            let _ = server.read(&mut buffer).await;
            let _ = server
                .write_all(b"HTTP/1.1 403 Forbidden\x1b[31m\r\nX: y\r\n\r\n")
                .await;
        });
        let failed = ask(&mut client).await.unwrap_err();
        assert_eq!(failed.reason, Reason::Answer);
        assert_eq!(failed.detail, "HTTP/1.1 403 Forbidden[31m");
    });
}

/// La consulta de verdad, contra github.com. No corre con las demás
/// (depende de la red): `cargo test --lib live_query -- --ignored`.
#[cfg(feature = "aviso-versiones")]
#[test]
#[ignore = "necesita salir a Internet"]
fn live_query_reaches_github() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let latest = rt
        .block_on(query(HOST, 443))
        .unwrap_or_else(|failed| panic!("la consulta falló: {failed:?}"));
    assert!(parse_version(&latest).is_some(), "{latest}");
    eprintln!("última versión publicada: {latest}");
}

#[test]
fn checks_are_spaced_a_day_apart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("version.json");
    // Sin fichero (o con uno roto) toca preguntar.
    assert!(Record::load(&path).is_due(1_000_000));
    std::fs::write(&path, "{").unwrap();
    assert_eq!(Record::load(&path), Record::default());
    let mut record = Record::default();
    record.note_success(1_000_000, "0.9.0");
    record.save(&path);
    assert_eq!(Record::load(&path), record);
    assert!(!record.is_due(1_000_000 + 3600));
    assert!(record.is_due(1_000_000 + 24 * 3600));
    // Si el reloj va hacia atrás, también (pero no por unos segundos: otra
    // instancia puede haber escrito justo después de leer la hora).
    assert!(!record.is_due(999_999));
    assert!(record.is_due(1_000_000 - 3600));
}

#[test]
fn failures_are_retried_sooner_with_growing_waits() {
    let mut record = Record::default();
    record.note_success(T0, "0.10.0");
    assert_eq!(record.next_due(), T0 + DAY);
    // Falla al día siguiente: 15 min, 1 h y luego cada 6 h.
    let mut at = T0 + DAY;
    for (n, wait) in [15 * 60, HOUR, 6 * HOUR, 6 * HOUR, 6 * HOUR]
        .into_iter()
        .enumerate()
    {
        record.note_failure(at, Reason::Connect);
        assert_eq!(record.failure().map(|f| f.1), Some(n as u32 + 1));
        assert_eq!(record.next_due(), at + wait, "fallo {}", n + 1);
        assert!(!record.is_due(at + wait - 1));
        assert!(record.is_due(at + wait));
        at += wait;
    }
    // Lo que se recuerda del fallo: la hora y el código del motivo.
    assert_eq!(record.reason, "conexion");
    assert_eq!(record.checked, T0, "la última correcta sigue siendo esa");
    // Una consulta correcta lo borra y vuelve al ritmo de un día.
    record.note_success(at, "0.10.0");
    assert_eq!(record.failure(), None);
    assert_eq!(record.next_due(), at + DAY);
    // El primer fallo tras una correcta vuelve a empezar por 15 min.
    record.note_failure(at + 10, Reason::Timeout);
    assert_eq!(record.next_due(), at + 10 + 15 * 60);
    // Un fallo sin ninguna consulta correcta antes, igual.
    let mut fresh = Record::default();
    assert!(fresh.is_due(T0));
    fresh.note_failure(T0, Reason::UnknownIssuer);
    assert_eq!(fresh.next_due(), T0 + 15 * 60);
}

#[test]
fn a_clock_that_went_back_asks_once_and_then_waits() {
    let mut record = Record::default();
    record.note_success(T0, "0.10.0");
    // El reloj vuelve un día atrás (se corrige una fecha adelantada): toca
    // preguntar, por si acaso…
    let now = T0 - DAY;
    assert!(record.is_due(now));
    // …pero si falla, se espera como tras cualquier fallo, no en cada vuelta.
    record.note_failure(now, Reason::Connect);
    assert!(!record.is_due(now + 60));
    assert_eq!(record.next_due(), now + 15 * 60);
    // Y si sale bien, el día se cuenta desde ahora.
    let mut record = Record::default();
    record.note_success(T0, "0.10.0");
    record.note_success(now, "0.10.0");
    assert!(!record.is_due(now + 60));
    assert_eq!(record.next_due(), now + DAY);
}

#[test]
fn a_late_answer_does_not_bring_the_latest_seen_down() {
    let mut record = Record::default();
    record.note_success(T0, "0.11.0");
    // Una instancia que preguntó justo antes de publicarse la 0.11.0 (o una
    // respuesta vieja de una caché) no la borra.
    record.note_success(T0 + 10, "0.10.1");
    assert_eq!(record.latest, "0.11.0");
    assert_eq!(record.checked, T0 + 10);
    // Lo mismo al juntar con lo que haya en el disco, en los dos sentidos.
    let mut disk = Record {
        checked: T0 + 20,
        latest: "0.10.0".into(),
        ..Record::default()
    };
    assert!(record.merge(&disk));
    assert_eq!(
        (record.latest.as_str(), record.checked),
        ("0.11.0", T0 + 20)
    );
    assert!(!record.merge(&disk), "nada nuevo");
    assert!(disk.merge(&record));
    assert_eq!(disk.latest, "0.11.0");
    // Lo que no es una versión no la sustituye ni la rompe.
    disk.latest = "<script>".into();
    record.merge(&disk);
    assert_eq!(record.latest, "0.11.0");
    assert_eq!(max_version("basura", "0.1.0"), "0.1.0");
    assert_eq!(max_version("basura", ""), "");
    // Un fallo que otra instancia anotó después también se adopta.
    let mut failed = record.clone();
    failed.note_failure(T0 + 30, Reason::Proxy);
    assert!(record.merge(&failed));
    assert_eq!(record.failure().map(|f| f.2), Some(Reason::Proxy));
    // …pero no si después hubo una correcta.
    record.note_success(T0 + 40, "0.11.0");
    record.merge(&failed);
    assert_eq!(record.failure(), None);
}

#[test]
fn a_version_that_is_withdrawn_is_forgotten() {
    let mut record = Record::default();
    record.note_success(T0, "0.17.1");
    // Al día siguiente ya no está: la última vuelve a ser la de antes.
    record.note_success(T0 + INTERVAL, "0.17.0");
    assert_eq!(record.latest, "0.17.0");
    // Las demás ventanas, que aún la recuerdan, hacen caso a quien preguntó
    // después; y al guardar lo suyo no la devuelven.
    let old = Record {
        checked: T0 + 60,
        latest: "0.17.1".into(),
        ..Record::default()
    };
    let mut window = old.clone();
    assert!(window.merge(&record));
    assert_eq!(window.latest, "0.17.0");
    record.merge(&old);
    assert_eq!(record.latest, "0.17.0");
    // Si el reloj iba adelantado, no se sabe cuál se vio después: la mayor.
    for (seen, expected) in [("0.17.0", "0.17.1"), ("0.17.2", "0.17.2")] {
        let mut record = Record::default();
        record.note_success(T0 + INTERVAL, "0.17.1");
        record.note_success(T0, seen);
        assert_eq!(record.latest, expected);
    }
}

#[test]
fn old_and_newer_version_files_load() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("version.json");
    // El de las versiones hasta la 0.10.
    std::fs::write(&path, r#"{"consultado": 1700000000, "ultima": "0.9.0"}"#).unwrap();
    let old = Record::load(&path);
    assert_eq!(old.checked, 1_700_000_000);
    assert_eq!(old.latest, "0.9.0");
    assert_eq!(old.failure(), None);
    assert_eq!(old.next_due(), 1_700_000_000 + DAY);
    // Uno de una versión futura, con un motivo que esta no conoce y campos
    // de más: se entiende lo que se puede.
    std::fs::write(
        &path,
        r#"{"consultado": 10, "ultima": "1.0.0", "fallo": 20, "fallos": 2,
            "motivo": "algo-nuevo", "otra_cosa": [1, 2]}"#,
    )
    .unwrap();
    let newer = Record::load(&path);
    assert_eq!(newer.failure(), Some((20, 2, Reason::Other)));
    assert_eq!(newer.latest, "1.0.0");

    // Lo que se guarda ahora lo siguen leyendo las versiones anteriores
    // (que solo conocen dos campos y no rechazan los demás).
    #[derive(Deserialize)]
    #[serde(default)]
    #[derive(Default)]
    struct Before {
        #[serde(rename = "consultado")]
        checked: u64,
        #[serde(rename = "ultima")]
        latest: String,
    }
    let mut record = Record::default();
    record.note_success(T0, "0.11.0");
    record.note_failure(T0 + 5, Reason::UnknownIssuer);
    record.save(&path);
    let text = std::fs::read_to_string(&path).unwrap();
    let before: Before = serde_json::from_str(&text).unwrap();
    assert_eq!((before.checked, before.latest.as_str()), (T0, "0.11.0"));
    // Y del fallo, solo la hora y un código: nada del usuario.
    assert!(text.contains("\"motivo\": \"autoridad\""), "{text}");
}

#[test]
fn the_scheduler_waits_a_little_after_a_resume() {
    let mut record = Record::default();
    record.note_success(T0, "0.10.0");
    let mut scheduler = Scheduler::new(RESUME_GRACE);
    // Con la aplicación abierta: no toca hasta el día siguiente.
    let mut now = T0 + 10;
    assert!(!scheduler.should_ask(now, &record, true, false));
    while now < T0 + DAY - 60 {
        now += 60;
        assert!(!scheduler.should_ask(now, &record, true, false), "{now}");
    }
    now += 60;
    assert!(scheduler.should_ask(now, &record, true, false));
    // Desactivado no pregunta por su cuenta, pero sí si se le pide.
    assert!(!scheduler.should_ask(now + 60, &record, false, false));
    assert!(scheduler.should_ask(now + 120, &record, false, true));

    // El equipo se suspende un día y medio: al volver toca, pero se da un
    // minuto a la red.
    let mut scheduler = Scheduler::new(RESUME_GRACE);
    assert!(!scheduler.should_ask(T0 + HOUR, &record, true, false));
    let back = T0 + HOUR + DAY + DAY / 2;
    assert!(!scheduler.should_ask(back, &record, true, false));
    assert!(!scheduler.should_ask(back + 30, &record, true, false));
    assert!(scheduler.should_ask(back + 60, &record, true, false));
    // «Comprobar ahora» no espera.
    let mut scheduler = Scheduler::new(RESUME_GRACE);
    scheduler.should_ask(T0, &record, true, false);
    assert!(scheduler.should_ask(T0 + DAY * 3, &record, true, true));
    // Una suspensión corta (que no deja nada pendiente) no hace preguntar.
    let mut scheduler = Scheduler::new(RESUME_GRACE);
    scheduler.should_ask(T0 + 60, &record, true, false);
    assert!(!scheduler.should_ask(T0 + 3 * HOUR, &record, true, false));
    assert!(!scheduler.should_ask(T0 + 3 * HOUR + 120, &record, true, false));
}

/// Un aviso con reloj simulado y una consulta de mentira.
struct Harness {
    rt: tokio::runtime::Runtime,
    dir: tempfile::TempDir,
    clock: Arc<AtomicU64>,
    /// Vueltas del bucle (cada una mira el reloj).
    turns: Arc<AtomicUsize>,
    /// Consultas hechas.
    asked: Arc<AtomicUsize>,
    /// Lo que contestará la próxima consulta.
    answer: Arc<Mutex<Result<String, Failed>>>,
    check: Option<UpdateCheck>,
}

impl Harness {
    fn new() -> Self {
        Self {
            rt: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap(),
            dir: tempfile::tempdir().unwrap(),
            clock: Arc::new(AtomicU64::new(T0)),
            turns: Arc::default(),
            asked: Arc::default(),
            answer: Arc::new(Mutex::new(Ok(env!("CARGO_PKG_VERSION").to_string()))),
            check: None,
        }
    }

    fn path(&self) -> PathBuf {
        self.dir.path().join("version.json")
    }

    fn start(&mut self, enabled: bool) -> UpdateCheck {
        let (clock, turns) = (self.clock.clone(), self.turns.clone());
        let (asked, answer) = (self.asked.clone(), self.answer.clone());
        let options = Options {
            path: self.path(),
            enabled,
            run: true,
            tick: Duration::from_millis(5),
            grace: 0,
            clock: Arc::new(move || {
                turns.fetch_add(1, Ordering::SeqCst);
                clock.load(Ordering::SeqCst)
            }),
            fetch: Arc::new(move || -> Query {
                asked.fetch_add(1, Ordering::SeqCst);
                let answer = answer.lock().unwrap().clone();
                Box::pin(async move { answer })
            }),
        };
        let check = UpdateCheck::spawn(self.rt.handle(), options, Arc::new(|| {}));
        self.check = Some(check.clone());
        check
    }

    fn set_time(&self, at: u64) {
        self.clock.store(at, Ordering::SeqCst);
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    fn answer(&self, answer: Result<String, Failed>) {
        *self.answer.lock().unwrap() = answer;
    }

    /// Espera a que el bucle dé unas cuantas vueltas más (para comprobar
    /// que algo NO pasa).
    fn let_it_turn(&self) {
        let start = self.turns.load(Ordering::SeqCst);
        wait_until("unas vueltas del bucle", || {
            self.turns.load(Ordering::SeqCst) >= start + 4
        });
        // Y que no quede una consulta a medias.
        wait_until("que acabe la consulta", || {
            !self.check.as_ref().unwrap().status().checking
        });
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "no llega: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// El caso del usuario: la instalada lleva abierta desde antes de
/// publicarse la versión nueva y no le toca preguntar; la portátil, que
/// comparte `version.json`, arranca después y se entera. La abierta tiene
/// que avisar sin reiniciarse, y sin preguntar ella.
#[test]
fn an_open_instance_learns_what_another_one_saw() {
    let mut h = Harness::new();
    let running = env!("CARGO_PKG_VERSION");
    std::fs::write(
        h.path(),
        format!(r#"{{"consultado": {T0}, "ultima": "{running}"}}"#),
    )
    .unwrap();
    h.set_time(T0 + HOUR);
    let check = h.start(true);
    h.let_it_turn();
    assert_eq!(h.asked(), 0, "no le tocaba preguntar");
    assert_eq!(check.notice(true), None);
    assert_eq!(check.status().latest.as_deref(), Some(running));

    // La otra (una versión anterior, con el formato viejo) escribe lo que
    // ha visto.
    h.set_time(T0 + 2 * HOUR);
    std::fs::write(
        h.path(),
        format!(r#"{{"consultado": {}, "ultima": "99.0.0"}}"#, T0 + 2 * HOUR),
    )
    .unwrap();
    wait_until("el aviso en la abierta", || {
        check.notice(true).as_deref() == Some("99.0.0")
    });
    assert_eq!(h.asked(), 0);
    let status = check.status();
    assert_eq!(status.newer.as_deref(), Some("99.0.0"));
    assert_eq!(status.checked, Some(T0 + 2 * HOUR));
    // Con el aviso desactivado en los ajustes, la barra de estado no lo dice.
    assert_eq!(check.notice(false), None);
    assert_eq!(check.notice(true).as_deref(), Some("99.0.0"));

    // Si otra que preguntó casi a la vez escribe una versión menor, no se
    // pierde el aviso. Si preguntó bastante después, es que se ha retirado.
    for (at, expected) in [(T0 + 2 * HOUR + 60, Some("99.0.0")), (T0 + 3 * HOUR, None)] {
        h.set_time(at);
        std::fs::write(
            h.path(),
            format!(r#"{{"consultado": {at}, "ultima": "{running}"}}"#),
        )
        .unwrap();
        wait_until("lo leído", || check.status().checked == Some(at));
        assert_eq!(check.notice(true).as_deref(), expected);
    }
    assert_eq!(h.asked(), 0);
}

/// Con la aplicación abierta (y el reloj simulado) se pregunta cada 24 h, y
/// tras un fallo antes, con esperas crecientes.
#[test]
fn an_open_instance_asks_again_when_it_is_due() {
    let mut h = Harness::new();
    let check = h.start(true);
    // Sin `version.json`, pregunta al arrancar.
    wait_until("la primera consulta", || {
        h.asked() == 1 && check.status().checked == Some(T0)
    });
    h.let_it_turn();
    assert_eq!(h.asked(), 1);
    let saved = Record::load(&h.path());
    assert_eq!(saved.checked, T0);

    // 23 h después, nada; a las 24 h, otra.
    h.set_time(T0 + 23 * HOUR);
    h.let_it_turn();
    assert_eq!(h.asked(), 1);
    h.answer(Ok("99.1.0".into()));
    h.set_time(T0 + DAY);
    wait_until("la consulta del día siguiente", || h.asked() == 2);
    wait_until("el aviso", || {
        check.notice(true).as_deref() == Some("99.1.0")
    });
    assert_eq!(Record::load(&h.path()).latest, "99.1.0");

    // Falla: se reintenta a los 15 min (no antes), luego a la hora.
    h.answer(Err(Failed::new(
        Reason::UnknownIssuer,
        "invalid peer certificate",
    )));
    let failed_at = T0 + 2 * DAY;
    h.set_time(failed_at);
    wait_until("la consulta que falla", || {
        h.asked() == 3 && check.status().failure.is_some()
    });
    let status = check.status();
    let failure = status.failure.clone().unwrap();
    assert_eq!(failure.reason, Reason::UnknownIssuer);
    assert_eq!(failure.detail.as_deref(), Some("invalid peer certificate"));
    assert_eq!(status.next, Some(failed_at + 15 * 60));
    // El aviso de antes sigue en pie.
    assert_eq!(status.newer.as_deref(), Some("99.1.0"));
    // En el disco, el código y la hora, no el detalle.
    let text = std::fs::read_to_string(h.path()).unwrap();
    assert!(!text.contains("invalid peer"), "{text}");
    assert_eq!(
        Record::load(&h.path()).failure(),
        Some((failed_at, 1, Reason::UnknownIssuer))
    );

    h.set_time(failed_at + 14 * 60);
    h.let_it_turn();
    assert_eq!(h.asked(), 3);
    h.set_time(failed_at + 15 * 60);
    wait_until("el primer reintento", || h.asked() == 4);
    h.let_it_turn();
    assert_eq!(check.status().next, Some(failed_at + 15 * 60 + HOUR));

    // Vuelve la red: al siguiente reintento sale bien y se olvida el fallo.
    h.answer(Ok("99.1.0".into()));
    h.set_time(failed_at + 15 * 60 + HOUR);
    wait_until("el segundo reintento", || {
        h.asked() == 5 && check.status().failure.is_none()
    });
    assert_eq!(check.status().next, Some(failed_at + 15 * 60 + HOUR + DAY));
}

#[test]
fn checking_now_and_switching_the_notice_on() {
    let mut h = Harness::new();
    let running = env!("CARGO_PKG_VERSION");
    std::fs::write(
        h.path(),
        format!(r#"{{"consultado": {T0}, "ultima": "{running}"}}"#),
    )
    .unwrap();
    // Desactivado y con la consulta vencida: no pregunta por su cuenta.
    h.set_time(T0 + 2 * DAY);
    let check = h.start(false);
    h.let_it_turn();
    assert_eq!(h.asked(), 0);
    assert_eq!(check.status().next, None);

    // «Comprobar ahora» sí (lo pide el usuario).
    h.answer(Ok("99.2.0".into()));
    check.check_now();
    assert!(check.status().checking, "se ve en el acto");
    wait_until("la consulta pedida", || {
        h.asked() == 1 && !check.status().checking
    });
    assert_eq!(check.status().newer.as_deref(), Some("99.2.0"));
    assert_eq!(check.status().checked, Some(T0 + 2 * DAY));
    // La barra de estado sigue sin decirlo mientras esté desactivado.
    assert_eq!(check.notice(false), None);

    // Al activarlo, vuelve a preguntar cuando toque.
    h.set_time(T0 + 3 * DAY);
    h.let_it_turn();
    assert_eq!(h.asked(), 1);
    assert_eq!(check.notice(true).as_deref(), Some("99.2.0"));
    wait_until("la consulta al activarlo", || h.asked() == 2);
}

#[test]
fn nothing_is_asked_where_there_is_no_notice() {
    // La edición reforzada (o la prueba de arranque): ni bucle ni consultas,
    // y «Comprobar ahora» no hace nada.
    let h = Harness::new();
    let check = UpdateCheck::spawn(
        h.rt.handle(),
        Options {
            path: h.path(),
            enabled: true,
            run: false,
            tick: Duration::from_millis(5),
            grace: 0,
            clock: Arc::new(|| T0),
            fetch: Arc::new(|| -> Query { panic!("no debe preguntar") }),
        },
        Arc::new(|| {}),
    );
    check.check_now();
    std::thread::sleep(Duration::from_millis(50));
    let status = check.status();
    assert!(!status.available && !status.checking);
    assert_eq!(status.next, None);
    assert!(!h.path().exists());
}

#[test]
fn reasons_are_stored_as_fixed_codes() {
    for reason in Reason::ALL {
        assert_eq!(Reason::from_code(reason.code()), reason);
        assert!(!reason.describe().is_empty());
    }
    assert_eq!(Reason::from_code(""), Reason::Other);
    // El detalle (que llega de fuera) se queda en una línea y acotado.
    let long = format!("a\u{1b}[2J\r\nb {}", "x".repeat(1000));
    let failed = Failed::new(Reason::Answer, long);
    assert!(failed.detail.starts_with("a[2J b x"), "{}", failed.detail);
    assert_eq!(failed.detail.chars().count(), MAX_DETAIL + 1);
}
