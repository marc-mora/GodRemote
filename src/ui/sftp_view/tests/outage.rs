//! La pestaña que se queda sin conexión y vuelve: qué se ve mientras tanto, qué
//! se puede tocar y qué se pide al conectar otra vez.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::*;
use crate::ui::Reconnect;
use crate::ui::watch_view::Declined;

const LOST: &str = "Se perdió la conexión con el servidor";
const FILES: [&str; 3] = ["carpeta-remota", "enlace-remoto", "script-remoto.sh"];

fn fake() -> (SftpClient, UnboundedReceiver<SftpCmd>, Sender<SftpEvent>) {
    let (cmd, cmds) = tokio::sync::mpsc::unbounded_channel();
    let (events, rx) = std::sync::mpsc::channel();
    (
        SftpClient {
            cmd,
            events: rx,
            algorithms: Default::default(),
        },
        cmds,
        events,
    )
}

impl Harness {
    /// Se cae la conexión de la pestaña.
    pub(super) fn lose(&mut self) {
        self.event(SftpEvent::Closed(Some(LOST.into())));
        self.settle();
    }

    /// La aplicación le pone otra, que aún está conectando.
    pub(super) fn reconnect(&mut self, declined: Option<Arc<Declined>>) {
        let (client, cmds, events) = fake();
        self.view.reconnect(Place::Right, client, declined);
        (self.cmds, self.events) = (cmds, events);
        self.settle();
    }

    /// Que no se mire si se ha guardado algo de lo que se edita hasta que la
    /// prueba lo diga, por despacio que vaya la máquina.
    pub(super) fn dont_look(&mut self) {
        self.view.last_edit_check = Instant::now() + Duration::from_secs(600);
    }

    /// Y conecta. Devuelve la carpeta que pide.
    fn connects(&mut self) -> String {
        self.dont_look();
        self.event(SftpEvent::Ready {
            home: "/home/ana".into(),
        });
        self.settle();
        // (Si estaba con sudo, además se renueva el enlace de lo que se abrió
        // como root.)
        match &self.sent()[..] {
            [SftpCmd::ListNearest(dir)] | [SftpCmd::ListNearest(dir), SftpCmd::ShareFs(_)] => {
                dir.clone()
            }
            sent => panic!("se esperaba volver a una carpeta ({} órdenes)", sent.len()),
        }
    }

    fn listing(&mut self, path: &str, names: &[&str]) {
        let entries = names.iter().map(|n| entry(n, false, false, 0o100644));
        self.event(SftpEvent::Listing {
            path: path.into(),
            entries: entries.collect(),
        });
        self.settle();
    }

    /// Todo seguido: se cae, se le pone otra y vuelve donde estaba.
    pub(super) fn come_back(&mut self) {
        self.reconnect(None);
        assert_eq!(self.connects(), "/srv/datos");
        self.listing("/srv/datos", &FILES);
    }
}

/// Se sigue viendo lo último, sin poder tocarlo; al volver, la carpeta y lo
/// que siga estando de lo que había marcado.
#[test]
fn a_dropped_tab_keeps_its_screen_and_comes_back_to_the_same_folder() {
    let mut h = Harness::new();
    h.view.right_session = Some(uuid::Uuid::from_u128(9));
    h.settle();
    h.key(egui::Key::A, egui::Modifiers::COMMAND);
    assert_eq!(h.view.remote.sel.names(), FILES);

    h.lose();
    assert!(
        h.sees("Desconectado") && h.sees(LOST),
        "{:?}",
        h.all_texts()
    );
    assert!(h.sees("carpeta-remota") && h.sees("script-remoto.sh"));
    // Ni marcar, ni menús, ni botones, ni teclas, ni soltar ficheros.
    h.click("carpeta-remota");
    h.right_click("script-remoto.sh");
    assert!(!h.sees("Renombrar…"));
    h.click("⬅ Descargar");
    h.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.drop_files(&["/tmp/x/informe.pdf"]).is_empty());
    assert!(h.sees("No hay conexión con el servidor"));
    assert_eq!(h.view.remote.sel.names(), FILES);
    assert!(h.view.dialog.is_none() && h.view.transfers.is_empty());

    // El botón, y buscar qué pasa, se le piden a la aplicación.
    h.click("⟳ Reconectar");
    assert!(std::mem::take(&mut h.view.requests.reconnect));
    h.reconnect(None);
    assert!(h.sees("Reconectando…") && h.sees("carpeta-remota"));
    assert!(!h.sees("⟳ Reconectar") && !h.sees("Desconectado"));

    assert_eq!(h.connects(), "/srv/datos");
    h.listing("/srv/datos", &["nuevo.txt", "script-remoto.sh"]);
    assert_eq!(h.view.remote.sel.names(), ["script-remoto.sh"]);
    assert!(h.sees("nuevo.txt") && !h.sees("carpeta-remota"));
    assert!(!h.sees("Reconectando…") && !h.sees("Desconectado"));
    h.click("nuevo.txt");
    assert_eq!(h.view.remote.sel.names(), ["nuevo.txt"]);
}

/// Si la carpeta ya no está, se dice cuál era y cuál se enseña.
#[test]
fn a_folder_that_is_gone_is_told_along_with_the_one_shown_instead() {
    let mut h = Harness::new();
    h.event(SftpEvent::Sudo {
        on: true,
        error: None,
    });
    h.settle();
    h.lose();
    assert!(h.view.has_dropped());
    h.reconnect(None);
    h.connects();
    // El modo sudo no vuelve solo, y se dice.
    assert_eq!(h.view.remote.sudo, super::super::sudo::Sudo::Off);
    assert!(h.sees("el modo sudo se queda apagado"));
    h.listing("/srv", &["otros"]);
    h.event(SftpEvent::Moved {
        wanted: "/srv/datos".into(),
        shown: "/srv".into(),
        error: "No such file".into(),
    });
    h.settle();
    let told = "Ya no se puede abrir /srv/datos (No such file): se enseña /srv, la más cercana. \
                Al volver a conectar, el modo sudo se queda apagado";
    assert!(h.sees(told), "{:?}", h.all_texts());

    // Una segunda caída, ya sin sudo, no lo repite.
    h.lose();
    h.reconnect(None);
    assert_eq!(h.connects(), "/srv");
    h.listing("/srv", &["otros"]);
    h.click("×");
    assert!(!h.sees("el modo sudo se queda apagado"));
}

/// El error de una consulta se quita cuando esa misma carpeta se puede ver
/// otra vez (en FTP basta con volver a pedirla); los demás, no.
#[test]
fn a_failed_listing_is_forgotten_once_it_works() {
    let mut h = Harness::new();
    for (error, stays) in [
        ("No se pudo listar /srv/datos: sin red", false),
        ("No se pudo listar /srv/datos/dentro: sin permiso", true),
        ("No se pudo crear /srv/datos/dentro: sin permiso", true),
    ] {
        h.event(SftpEvent::Error(error.into()));
        h.settle();
        assert!(h.sees(error));
        h.listing("/srv/datos", &FILES);
        assert_eq!(h.sees(error), stays, "{error}");
    }
}

/// Si no llegó a verse nada, no hay nada que enseñar: el motivo y el botón.
#[test]
fn a_tab_that_never_connected_says_why_and_offers_to_try_again() {
    let mut h = Harness::connecting();
    h.event(SftpEvent::Closed(Some("no route to host".into())));
    h.settle();
    assert!(h.sees("Conexión cerrada: no route to host") && !h.sees("⟳ Reconectar"));
    // (Solo si hay un equipo detrás.)
    h.view.right_session = Some(uuid::Uuid::from_u128(9));
    h.settle();
    h.click("⟳ Reconectar");
    assert!(h.view.requests.reconnect && !h.view.has_dropped());
    // Y no se insiste sola con lo que no ha llegado a conectar.
    h.view.max_attempts = 3;
    assert_eq!(h.view.retry_due(Place::Right, true, &h.ctx), None);
    assert!(!h.view.is_retrying());
}

/// Lo que cortó la caída queda como fallido, con la forma de repetirlo.
#[test]
fn what_the_outage_cuts_is_told_and_can_be_repeated() {
    let mut h = Harness::new();
    let ids = h.drop_files(&["/tmp/x/informe.pdf", "/tmp/x/copia.tar"]);
    h.event(SftpEvent::TransferFinished {
        id: ids[0],
        error: None,
        stats: TransferStats::default(),
    });
    // (La segunda, con una pregunta a la vista.)
    let _answer = h.conflict(ids[1], 10, 20, false);
    assert_eq!(h.view.conflicts.len(), 1);
    h.sent();

    h.lose();
    assert!(h.view.conflicts.is_empty() && !h.view.is_transferring());
    assert!(matches!(h.view.transfers[0].state, TransferState::Done(_)));
    assert!(matches!(&h.view.transfers[1].state, TransferState::Failed(why) if why == LOST));
    // Sin conexión no hay cómo.
    h.click("Repetir");
    assert_eq!(h.view.transfers[1].id, ids[1]);

    h.come_back();
    h.click("Repetir");
    let sent = h.sent();
    let [
        SftpCmd::Upload {
            id,
            local,
            remote,
            on_conflict: OnConflict::Ask,
        },
    ] = &sent[..]
    else {
        panic!("se esperaba la subida otra vez");
    };
    assert!(!ids.contains(id));
    assert_eq!(local, Path::new("/tmp/x/copia.tar"));
    assert_eq!(remote, "/srv/datos/copia.tar");
    // Ocupa el sitio de la que falló.
    assert_eq!(h.view.transfers.len(), 2);

    // Varias, de una vez (y en el mismo lote, para contestar por todas).
    h.drop_files(&["/tmp/x/otra.tar"]);
    h.lose();
    h.come_back();
    h.click("Repetir las que fallaron");
    assert_eq!(h.sent().len(), 2);
    assert_eq!(h.view.transfers.len(), 3);
    assert_eq!(h.view.transfers[1].batch, h.view.transfers[2].batch);
}

/// Un final que llega tarde solo cambia lo que se dio por cortado si acabó
/// bien.
#[test]
fn a_late_ending_only_counts_if_it_went_well() {
    let mut h = Harness::new();
    let ids = h.drop_files(&["/tmp/x/a", "/tmp/x/b"]);
    h.lose();
    for (id, error) in [(ids[0], Some("Cancelada".to_string())), (ids[1], None)] {
        h.event(SftpEvent::TransferFinished {
            id,
            error,
            stats: TransferStats::default(),
        });
    }
    h.settle();
    assert!(matches!(&h.view.transfers[0].state, TransferState::Failed(why) if why == LOST));
    assert!(matches!(h.view.transfers[1].state, TransferState::Done(_)));
}

/// Un diálogo a medias espera a que vuelva la conexión, pero no a hacerse en
/// otra carpeta.
#[test]
fn an_open_dialog_waits_but_never_acts_on_another_folder() {
    let mut h = Harness::new();
    let asks = |h: &Harness| h.sees("Eliminar del servidor");
    h.right_click("script-remoto.sh");
    h.click("🗑 Eliminar…");
    assert!(matches!(h.view.dialog, Some(Dialog::ConfirmDelete { .. })));
    assert!(asks(&h), "{:?}", h.all_texts());

    h.lose();
    assert!(!asks(&h) && h.view.dialog.is_some());
    h.come_back();
    assert!(asks(&h));

    h.lose();
    h.reconnect(None);
    h.connects();
    h.listing("/srv", &["script-remoto.sh"]);
    assert!(h.view.dialog.is_none() && !asks(&h));
}

/// El otro servidor va por su cuenta: si se cae, el de la derecha sigue, y al
/// volver enseña lo que enseñaba.
#[test]
fn the_left_server_drops_and_comes_back_on_its_own() {
    let mut h = Harness::new();
    // (Uno que no use otra prueba: se recuerda la carpeta de cada equipo.)
    let id = uuid::Uuid::from_u128(77);
    let host = PaneHost {
        id,
        ..hosts()[1].clone()
    };
    let left = h.attach_left(host);
    h.view.max_attempts = 3;
    let lost = SftpEvent::Closed(Some(LOST.into()));
    left.events.send(lost).unwrap();
    h.settle();
    assert!(h.sees("Desconectado") && h.sees("vieja copia.tar"));
    assert!(h.view.place_ready(Place::Right) && !h.view.has_dropped());
    // Lo de la izquierda no se toca; lo de la derecha, sí.
    h.click("vieja copia.tar");
    h.click("script-remoto.sh");
    assert!(h.view.pane(Place::Left).unwrap().sel.names().is_empty());
    assert_eq!(h.view.remote.sel.names(), ["script-remoto.sh"]);
    assert_eq!(h.view.retry_due(Place::Right, true, &h.ctx), None);
    assert_eq!(h.view.retry_due(Place::Left, true, &h.ctx), None);
    assert!(h.view.is_retrying());
    h.settle();
    h.click("⟳ Reconectar");
    assert_eq!(h.view.requests.open_left, Some(id));

    let (client, mut cmds, events) = fake();
    h.view.reconnect(Place::Left, client, None);
    h.settle();
    assert!(h.sees("Reconectando…"));
    let home = "/home/backup".into();
    events.send(SftpEvent::Ready { home }).unwrap();
    h.settle();
    assert!(matches!(cmds.try_recv(), Ok(SftpCmd::ListNearest(dir)) if dir == "/copias"));
    assert!(cmds.try_recv().is_err() && h.sent().is_empty());

    // Si se caen los dos, cada uno lo dice encima de lo suyo.
    let lost = SftpEvent::Closed(Some(LOST.into()));
    events.send(lost).unwrap();
    h.lose();
    let left_of = |what: &str| -> Vec<f32> {
        let found = h.texts.iter().filter(|(text, _)| text.starts_with(what));
        found.map(|(_, rect)| rect.left()).collect()
    };
    let (told, columns) = (left_of("Desconectado"), left_of("Nombre"));
    assert_eq!((told.len(), columns.len()), (2, 2), "{:?}", h.all_texts());
    let middle = columns[1] / 2.0;
    assert!(told[0] < middle && middle < told[1], "{told:?} {columns:?}");
}

/// La cuenta atrás se ve y se puede parar; donde no hay quien avise de la
/// caída (FTP), se espera al botón.
#[test]
fn the_countdown_is_shown_and_can_be_stopped() {
    let mut h = Harness::new();
    h.view.max_attempts = 3;
    h.lose();
    assert_eq!(h.view.retry_due(Place::Right, false, &h.ctx), None);
    assert!(!h.view.is_retrying(), "los ajustes dicen que no");
    assert_eq!(h.view.retry_due(Place::Right, true, &h.ctx), None);
    assert!(h.view.is_retrying());
    h.settle();
    assert!(h.sees("Reconectando en ") && h.sees(" s (intento 1 de 3)"));
    // Mientras vuelve el terminal del que salió, la cuenta la lleva él.
    h.view
        .wait_for_terminal(Place::Right, Duration::from_secs(1));
    h.settle();
    assert!(h.sees("Esperando a que vuelva su terminal") && !h.sees("Reconectando en "));
    // Cumplida la espera, toca el primero.
    h.view.wait_for_terminal(Place::Right, Duration::ZERO);
    assert_eq!(h.view.retry_due(Place::Right, true, &h.ctx), Some(1));
    h.settle();
    assert!(!h.sees("Esperando a que vuelva su terminal"));
    h.click("Cancelar");
    assert!(!h.view.is_retrying());
    assert_eq!(h.view.retry_due(Place::Right, true, &h.ctx), None);

    let mut h = Harness::new();
    h.event(SftpEvent::Features(Features {
        protocol: "FTP",
        ssh: false,
        chmod: false,
    }));
    h.lose();
    assert!(h.sees("Desconectado"));
    assert_eq!(h.view.retry_due(Place::Right, true, &h.ctx), None);
    assert!(!h.view.is_retrying());
}

/// Un intento que va solo no pregunta: si hacía falta, lo dice y se queda ahí.
#[test]
fn what_an_automatic_attempt_could_not_ask_is_told() {
    let mut h = Harness::new();
    h.view.max_attempts = 3;
    for (host_key, told) in [
        (false, "Hace falta escribir la contraseña o el código"),
        (true, "La clave del servidor no es la que se conoce"),
    ] {
        h.lose();
        h.view.set_retry(
            Place::Right,
            Some(Reconnect {
                attempt: 1,
                next: None,
            }),
        );
        let declined = Arc::new(Declined::default());
        h.reconnect(Some(declined.clone()));
        declined.secret.store(true, Ordering::Relaxed);
        declined.host_key.store(host_key, Ordering::Relaxed);
        h.event(SftpEvent::Closed(Some("todos los métodos fallaron".into())));
        h.settle();
        assert!(h.sees(told), "{:?}", h.all_texts());
        assert_eq!(h.view.retry_due(Place::Right, true, &h.ctx), None);
        assert!(!h.view.is_retrying());
    }
    // Si conecta sin preguntar nada, la siguiente caída cuenta la suya.
    h.reconnect(Some(Arc::new(Declined::default())));
    h.connects();
    h.lose();
    assert!(h.sees(LOST) && !h.sees("La clave del servidor"));
}

/// Al reabrir la pestaña se vuelve a las carpetas de la última vez, y son las
/// que se recuerdan aunque aún no haya dado tiempo a llegar.
#[test]
fn a_reopened_tab_returns_to_its_folders() {
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("proyecto").join("dentro");
    std::fs::create_dir(dir.path().join("proyecto")).unwrap();
    let mut h = Harness::connecting();
    h.view.return_to(Place::Right, "~/datos");
    h.view.return_to(Place::Local, &gone.display().to_string());
    let kept = |h: &Harness, place| h.view.folder_to_keep(place).unwrap_or_default();
    assert_eq!(kept(&h, Place::Right), "~/datos");
    assert_eq!(kept(&h, Place::Local), gone.display().to_string());
    assert_eq!(h.view.folder_to_keep(Place::Left), None);

    // La de este equipo ya no está: la más cercana.
    let deadline = Instant::now() + Duration::from_secs(20);
    while h.view.is_watching() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
        h.frame();
    }
    assert_eq!(h.view.local_path, dir.path().join("proyecto"));
    // La del servidor, al conectar; hasta que llegue sigue siendo esa.
    assert_eq!(h.connects(), "/home/ana/datos");
    assert_eq!(kept(&h, Place::Right), "~/datos");
    h.listing("/home/ana/datos", &["uno.txt"]);
    assert!(h.sees("uno.txt") && h.sees("Ya no se puede abrir"));
    assert_eq!(kept(&h, Place::Right), "/home/ana/datos");

    // Y si no se puede abrir ninguna, a la personal.
    let mut h = Harness::connecting();
    h.view.return_to(Place::Right, "/prohibida");
    assert_eq!(h.connects(), "/prohibida");
    h.event(SftpEvent::Error("No se pudo listar /prohibida".into()));
    h.settle();
    assert!(matches!(&h.sent()[..], [SftpCmd::List(home)] if home == "/home/ana"));

    // Algo que no es una carpeta de este equipo no cambia nada.
    let before = h.view.local_path.clone();
    h.view.return_to(Place::Local, "relativa/sin/raiz");
    h.view.return_to(Place::Local, "  ");
    assert!(!h.view.is_watching() && h.view.local_path == before);
    assert_eq!(h.view.folder_to_keep(Place::Local), None);
}

/// Mientras se compara, lo comparado se puede seguir mirando, pero no hacer
/// nada con ello.
#[test]
fn a_comparison_survives_the_outage() {
    let mut h = Harness::new();
    h.open_compare();
    h.lose();
    // Lo dicen la franja y la comparación, que se ha quedado a medias.
    let told = |h: &Harness| h.texts.iter().filter(|(t, _)| t.contains(LOST)).count();
    assert!(
        h.sees("Desconectado") && told(&h) == 2,
        "{:?}",
        h.all_texts()
    );
    h.click("⟳ Volver a comparar");
    assert!(h.sent().is_empty() && told(&h) == 2);
    h.come_back();
    assert!(told(&h) == 1);
    h.click("⟳ Volver a comparar");
    assert!(matches!(h.sent()[..], [SftpCmd::SyncScan { .. }]) && told(&h) == 0);
}

/// Que el terminal del que salió vuelva a conectar no mueve el panel: su shell
/// empieza en la carpeta personal, pero nadie ha cambiado de carpeta.
#[test]
fn following_a_terminal_survives_its_reconnection() {
    let mut h = Harness::new();
    h.view.linked = true;
    h.view.follow_dir("/srv/datos");
    assert!(h.sent().is_empty());
    h.lose();
    h.view.follow_dir("/etc");
    h.come_back();
    assert!(h.sent().is_empty());
    h.view.follow_dir("/srv/datos");
    h.view.terminal_shell = 1;
    h.view.follow_dir("~");
    assert!(h.sent().is_empty(), "la shell nueva empieza en la personal");
    h.view.follow_dir("/var/log");
    assert!(matches!(&h.sent()[..], [SftpCmd::List(dir)] if dir == "/var/log"));
}
