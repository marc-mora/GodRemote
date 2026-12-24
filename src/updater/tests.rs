//! La tarea de fondo entera, con un GitHub de mentira.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::exit::Order;
use super::fetch::sha256;
use super::fetch::tests::{Reply, World, sized};
use super::manifest::Refused;
use super::manifest::tests::{keys, sign};
use super::origin::System;
use super::store::{Attempt, Back, Exit, MAX_ATTEMPTS};
use super::*;

const RUNNING: &str = "0.16.0";
const NEW: &str = "0.17.0";
const FILE: &str = "GodRemote-linux-x64.tar.gz";
const PACKAGE: &[u8] = b"los bytes del paquete";

fn url(file: &str) -> String {
    format!("github.com/marc-mora/GodRemote/releases/download/v{NEW}/{file}")
}

/// El fichero de la versión, para los dos paquetes de Linux.
fn manifest() -> Vec<u8> {
    let entry = |kind: &str, file: &str| {
        serde_json::json!({
            "edicion": manifest::EDITION, "sistema": "linux-x64", "tipo": kind,
            "fichero": file, "tamano": PACKAGE.len(), "sha256": sha256(PACKAGE),
        })
    };
    serde_json::to_vec(&serde_json::json!({
        "formato": 1,
        "version": NEW,
        "paquetes": [entry("tar.gz", FILE), entry("deb", "godremote.deb")],
    }))
    .unwrap()
}

/// Una copia de GodRemote con su carpeta de datos y su GitHub.
struct Bench {
    rt: tokio::runtime::Runtime,
    dir: tempfile::TempDir,
    world: World,
    support: Support,
    /// Las veces que se ha mirado qué puede hacer esta copia.
    looked: Arc<AtomicUsize>,
}

impl Bench {
    fn new() -> Self {
        let bench = Self {
            rt: tokio::runtime::Runtime::new().unwrap(),
            dir: tempfile::tempdir().unwrap(),
            world: World::default(),
            support: Support::Full(Origin::Portable(System::Linux)),
            looked: Arc::default(),
        };
        std::fs::write(bench.dir.path().join("GodRemote"), b"x").unwrap();
        bench
    }

    /// Con la versión ya publicada.
    fn published() -> Self {
        let bench = Self::new();
        bench.publish();
        bench
    }

    fn publish(&self) {
        let manifest = manifest();
        self.world.set(&url(SIGNATURE), sized(&sign(1, &manifest)));
        self.world.set(&url(MANIFEST), sized(&manifest));
        self.world.set(&url(FILE), sized(PACKAGE));
        self.world.set(&url("godremote.deb"), sized(PACKAGE));
    }

    fn store(&self) -> Store {
        Store::new(
            self.dir.path().join("actualizaciones"),
            self.dir.path().join("GodRemote"),
        )
    }

    fn open(&self, auto: bool) -> (Updater, Welcome) {
        let (world, support, looked) = (
            self.world.clone(),
            self.support.clone(),
            self.looked.clone(),
        );
        Updater::spawn(
            self.rt.handle(),
            Options {
                auto,
                store: Some(self.store()),
                running: RUNNING,
                keys: keys(&[1]),
                detect: Arc::new(move || {
                    looked.fetch_add(1, Ordering::Relaxed);
                    support.clone()
                }),
                connect: Arc::new(move || {
                    let world = world.clone();
                    Box::pin(async move { Ok(world.client("github.com").0) })
                }),
                settled: Duration::from_millis(100),
            },
            Arc::new(|| {}),
        )
    }

    /// Abierta, y con la versión nueva anunciada.
    fn told(&self, auto: bool) -> Updater {
        let (updater, _) = self.open(auto);
        updater.sync(Some(NEW), auto);
        updater
    }

    fn asked(&self) -> usize {
        self.world.asked.lock().unwrap().len()
    }

    fn folder(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.store().folder(NEW))
            .map(|entries| {
                entries
                    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

/// Espera a que pase algo de lo que se ocupa la tarea de fondo.
fn until(what: &str, mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "no ha pasado: {what}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn phase(updater: &Updater) -> Option<Phase> {
    updater.status().map(|status| status.phase)
}

/// Espera a que esté en ese punto.
fn reaches(updater: &Updater, expected: Phase) -> Status {
    let start = Instant::now();
    loop {
        let status = updater.status();
        if let Some(status) = &status
            && status.phase == expected
        {
            return status.clone();
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "no llega a {expected:?}: {status:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Espera a que algo haya salido mal, y da qué ha sido. (Antes de empezar a
/// descargar también está ofrecida.)
fn fails(updater: &Updater) -> Problem {
    let problem = || updater.status().and_then(|status| status.problem);
    until("falla", || problem().is_some());
    problem().unwrap()
}

/// Deja pasar un rato para lo que **no** tiene que pasar.
fn a_while() {
    std::thread::sleep(Duration::from_millis(150));
}

#[test]
fn a_new_version_gets_ready_on_its_own() {
    let bench = Bench::published();
    let (updater, welcome) = bench.open(true);
    assert_eq!(welcome, Welcome::default());
    // Sin versión nueva no se mira ni se pide nada, ni se crea la carpeta.
    a_while();
    assert_eq!(updater.status(), None);
    assert_eq!(
        (bench.asked(), bench.looked.load(Ordering::Relaxed)),
        (0, 0)
    );
    assert!(!bench.dir.path().join("actualizaciones").exists());

    updater.sync(Some(NEW), true);
    let status = reaches(&updater, Phase::Ready);
    assert_eq!(status.version, NEW);
    assert_eq!(
        (status.obstacle, status.by_hand, status.problem),
        (None, None, None)
    );
    // Primero lo que se comprueba, y luego el paquete.
    assert_eq!(
        *bench.world.asked.lock().unwrap(),
        [url(MANIFEST), url(SIGNATURE), url(FILE)]
    );
    assert_eq!(bench.folder(), [FILE, MANIFEST, SIGNATURE]);
    let package = updater.package().unwrap().unwrap();
    assert_eq!(std::fs::read(package).unwrap(), PACKAGE);
    assert_eq!(
        bench.store().record().ready,
        Some(Ready {
            version: NEW.into(),
            file: FILE.into(),
            requested: false
        })
    );
    // Y ya no se pide nada más.
    updater.sync(Some(NEW), true);
    updater.look();
    a_while();
    assert_eq!(bench.asked(), 3);

    // Al cerrar, se instala.
    updater.leave(None);
    let exit = bench.store().record().exit.unwrap();
    assert_eq!(
        exit,
        Exit {
            pid: std::process::id(),
            install: true,
            reopen: false
        }
    );
    // Con el ajuste recién apagado, no: hay que pedirlo.
    updater.sync(Some(NEW), false);
    assert_eq!(phase(&updater), Some(Phase::Offered));
    updater.leave(None);
    assert_eq!(bench.store().record().exit, None);

    // Otra ventana de esta copia, o esta misma al volver a abrirla, la tiene
    // lista sin pedir nada.
    let (other, _) = bench.open(true);
    other.sync(Some(NEW), true);
    reaches(&other, Phase::Ready);
    // Y otra copia que quiera el mismo paquete lo aprovecha.
    let portable = Store::new(
        bench.dir.path().join("actualizaciones"),
        bench.dir.path().join("otra"),
    );
    assert_eq!(portable.record().ready, None);
    assert_eq!(bench.asked(), 3);
}

#[test]
fn with_the_setting_off_it_waits_to_be_asked() {
    let bench = Bench::published();
    let updater = bench.told(false);
    reaches(&updater, Phase::Offered);
    a_while();
    assert_eq!(bench.asked(), 0);
    updater.leave(None);
    assert_eq!(bench.store().record().exit, None);

    // «Descargar y actualizar».
    assert!(!updater.status().unwrap().requested);
    updater.download();
    assert!(updater.status().unwrap().requested);
    reaches(&updater, Phase::Ready);
    assert!(bench.store().record().ready.unwrap().requested);
    updater.leave(None);
    assert!(bench.store().record().exit.unwrap().install);

    // Lo pedido sigue pedido al volver a abrir GodRemote.
    let again = bench.told(false);
    assert!(reaches(&again, Phase::Ready).requested);
    assert_eq!(bench.asked(), 3);
}

#[test]
fn a_version_without_its_packages_is_being_published() {
    let bench = Bench::new();
    let updater = bench.told(true);
    let status = reaches(&updater, Phase::Publishing);
    assert_eq!(status.problem, None, "no es un fallo");
    assert_eq!(bench.asked(), 1);
    // No se insiste: se vuelve a mirar al cabo de un rato.
    updater.look();
    a_while();
    assert_eq!(bench.asked(), 1);
    {
        let state = updater.shared.lock();
        let wait = state.retry_at - now();
        assert!(
            (PUBLISHING_RETRY - 60..=PUBLISHING_RETRY).contains(&wait),
            "{wait}"
        );
    }
    // Falta solo la firma: sigue subiéndose.
    bench.world.set(&url(MANIFEST), sized(&manifest()));
    updater.shared.lock().retry_at = 0;
    updater.look();
    until("vuelve a mirar", || bench.asked() == 3);
    reaches(&updater, Phase::Publishing);
    // Ya está.
    bench.publish();
    updater.shared.lock().retry_at = 0;
    updater.look();
    reaches(&updater, Phase::Ready);
    assert_eq!(bench.store().record().publishing, None);
}

#[test]
fn a_version_that_never_gets_its_packages_is_only_offered() {
    let bench = Bench::new();
    bench
        .store()
        .update(|record| {
            record.publishing = Some(Publishing {
                version: NEW.into(),
                since: now() - PUBLISHING_FOR - 1,
            });
        })
        .unwrap();
    let updater = bench.told(true);
    let problem = fails(&updater);
    assert_eq!(problem.failure.trouble, Trouble::Missing);
    assert!(!problem.installing);
    // Por si acaso, se vuelve a mirar más tarde.
    assert!(problem.retry.unwrap() > now());
}

#[test]
fn what_is_not_well_signed_is_never_kept() {
    let bench = Bench::published();
    let manifest = manifest();
    bench.world.set(&url(SIGNATURE), sized(&sign(2, &manifest)));
    let updater = bench.told(true);
    let failure = fails(&updater).failure;
    assert_eq!(failure.trouble, Trouble::Refused(Refused::Signature));
    assert_eq!(bench.asked(), 2, "el paquete ni se pide");
    assert_eq!(bench.folder(), Vec::<String>::new());
    updater.leave(None);
    assert_eq!(bench.store().record().exit, None);

    // El fichero está bien firmado, pero el paquete es otro.
    bench.publish();
    bench.world.set(&url(FILE), sized(b"LOS BYTES DEL PAQUETE"));
    updater.download();
    until("falla de otra manera", || {
        let failure = updater.status().unwrap().problem.map(|p| p.failure.trouble);
        failure == Some(Trouble::Damaged)
    });
    assert_eq!(bench.folder(), Vec::<String>::new());

    // Cada fallo espera más que el anterior, y lo que se pide a mano no
    // espera.
    for wait in [RETRIES[1], RETRIES[2], RETRIES[2]] {
        let left = updater.shared.lock().retry_at - now();
        assert!(
            (wait - 60..=wait).contains(&left),
            "{left} en lugar de {wait}"
        );
        let before = bench.asked();
        updater.download();
        until("lo vuelve a intentar", || bench.asked() == before + 3);
        until("vuelve a fallar", || {
            phase(&updater) == Some(Phase::Offered)
        });
    }
    bench.publish();
    updater.download();
    assert_eq!(reaches(&updater, Phase::Ready).problem, None);
}

/// Un paquete que no acaba de llegar.
fn stalled() -> Reply {
    let mut reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
        PACKAGE.len()
    )
    .into_bytes();
    reply.extend_from_slice(&PACKAGE[..7]);
    Reply::Stall(reply)
}

#[test]
fn a_download_can_be_stopped() {
    let bench = Bench::published();
    bench.world.set(&url(FILE), stalled());
    let updater = bench.told(true);
    until("empieza", || bench.asked() == 3);
    let total = PACKAGE.len() as u64;
    until(
        "se sabe cuánto mide",
        || matches!(phase(&updater), Some(Phase::Downloading { total: t, .. }) if t == total),
    );
    until("lo que llega está a medias", || {
        bench.folder() == [format!("{FILE}.part")]
    });

    updater.stop();
    assert_eq!(phase(&updater), Some(Phase::Offered));
    until("no deja nada a medias", || bench.folder().is_empty());
    // Y no vuelve a empezar sola…
    updater.look();
    a_while();
    assert_eq!(bench.asked(), 3);
    assert_eq!(updater.status().unwrap().problem, None);
    // … pero sí si se pide.
    bench.publish();
    updater.download();
    reaches(&updater, Phase::Ready);
}

/// Con dos ventanas, la que espera no la baja por su cuenta en cuanto se para
/// en la otra.
#[test]
fn a_download_that_is_stopped_is_stopped_in_every_window() {
    let bench = Bench::published();
    bench.world.set(&url(FILE), stalled());
    let one = bench.told(true);
    until("empieza", || bench.asked() == 3);
    let other = bench.told(true);
    reaches(&other, Phase::Elsewhere);
    one.stop();
    until("no deja nada a medias", || bench.folder().is_empty());
    until("se entera", || {
        other.look();
        phase(&other) == Some(Phase::Offered)
    });
    a_while();
    other.look();
    a_while();
    assert_eq!(bench.asked(), 3);
    assert_eq!(phase(&other), Some(Phase::Offered));

    // Pedirla en cualquiera la vuelve a bajar.
    bench.publish();
    other.download();
    reaches(&other, Phase::Ready);
    one.look();
    reaches(&one, Phase::Ready);

    // Y si la había pedido la que espera, también se para: vale lo último.
    let bench = Bench::published();
    bench.world.set(&url(FILE), stalled());
    let one = bench.told(true);
    until("empieza", || bench.asked() == 3);
    let other = bench.told(false);
    reaches(&other, Phase::Offered);
    other.download();
    reaches(&other, Phase::Elsewhere);
    one.stop();
    other.look();
    let stopped = reaches(&other, Phase::Offered);
    assert!(!stopped.requested);
    a_while();
    assert_eq!(bench.asked(), 3);
    drop((one, other));

    // Al volver a abrir GodRemote ya no cuenta.
    assert_eq!(bench.store().record().stopped, NEW);
    bench.publish();
    let again = bench.told(true);
    reaches(&again, Phase::Ready);
    assert_eq!(bench.store().record().stopped, "");
}

#[test]
fn turning_the_setting_off_stops_it_too() {
    let bench = Bench::published();
    bench.world.set(&url(FILE), stalled());
    let updater = bench.told(true);
    until("empieza", || bench.asked() == 3);
    updater.sync(Some(NEW), false);
    until("para", || phase(&updater) == Some(Phase::Offered));
    until("no deja nada a medias", || bench.folder().is_empty());
    // Lo mismo si se apaga el aviso entero.
    updater.sync(Some(NEW), true);
    until("empieza otra vez", || bench.asked() == 6);
    updater.sync(None, true);
    assert_eq!(updater.status(), None);
    until("no deja nada a medias", || bench.folder().is_empty());
}

/// Las demás ventanas lo saben, aunque guarden encima sus ajustes, y dejan de
/// bajarla. Al volver a abrir GodRemote manda lo que digan los ajustes.
#[test]
fn turning_the_setting_off_is_told_to_the_other_windows() {
    let bench = Bench::published();
    bench.world.set(&url(FILE), stalled());
    let one = bench.told(true);
    until("empieza", || bench.asked() == 3);
    let updater = bench.told(true);
    assert!(!bench.store().record().off);
    for auto in [false, true, false] {
        updater.sync(Some(NEW), auto);
        assert_eq!(bench.store().record().off, !auto);
    }
    one.look();
    until("para", || phase(&one) == Some(Phase::Offered));
    assert_eq!(one.status().unwrap().problem, None);
    until("no deja nada a medias", || bench.folder().is_empty());
    // Se abre otra, que lo lee apagado: sigue así.
    let (_third, _) = bench.open(false);
    assert!(bench.store().record().off);
    // Y si se vuelve a encender, se baja.
    bench.publish();
    updater.sync(Some(NEW), true);
    reaches(&updater, Phase::Ready);
    one.look();
    reaches(&one, Phase::Ready);

    updater.sync(Some(NEW), false);
    let _again = bench.open(true);
    assert!(!bench.store().record().off);
}

#[test]
fn a_download_that_is_cut_is_told_and_leaves_nothing() {
    let bench = Bench::published();
    let mut cut = b"HTTP/1.1 200 OK\r\nContent-Length: 21\r\n\r\n".to_vec();
    cut.extend_from_slice(&PACKAGE[..7]);
    bench.world.set(&url(FILE), Reply::Bytes(cut));
    let updater = bench.told(true);
    assert_eq!(fails(&updater).failure.trouble, Trouble::Cut);
    assert_eq!(bench.folder(), Vec::<String>::new());
}

#[test]
fn a_skipped_version_is_not_talked_about() {
    let bench = Bench::published();
    let updater = bench.told(true);
    reaches(&updater, Phase::Ready);
    updater.skip();
    assert_eq!(updater.status(), None);
    assert_eq!(updater.skipped().as_deref(), Some(NEW));
    // Está escrito ya, por si la ventana se cierra ahora mismo.
    assert_eq!(bench.store().record().ready, None);
    updater.leave(None);
    assert_eq!(bench.store().record().exit, None);
    until("se borra lo que se bajó", || {
        !bench.store().folder(NEW).exists()
    });

    // La próxima vez, igual.
    let again = bench.told(true);
    a_while();
    assert_eq!(again.status(), None);
    assert_eq!(bench.asked(), 3);
    // Con una posterior se vuelve a hablar. (No está en este GitHub.)
    again.sync(Some("0.18.0"), true);
    assert_eq!(reaches(&again, Phase::Publishing).version, "0.18.0");
    assert_eq!(again.skipped(), None);

    // Y se puede cambiar de idea.
    let third = bench.told(true);
    a_while();
    third.offer_again();
    assert_eq!(third.skipped(), None);
    reaches(&third, Phase::Ready);
}

/// Aunque justo entonces otra ventana esté recogiendo lo que sobra.
#[test]
fn what_was_downloaded_of_a_skipped_version_is_deleted() {
    let bench = Bench::published();
    let updater = bench.told(true);
    reaches(&updater, Phase::Ready);
    let held = bench.store().lock_downloads().unwrap();
    assert!(held.is_some());
    updater.skip();
    a_while();
    assert!(bench.store().folder(NEW).exists());
    drop(held);
    until("se borra", || !bench.store().folder(NEW).exists());
}

/// Lo que se dice en una ventana vale también para la que la está bajando.
#[test]
fn a_version_skipped_in_another_window_is_not_installed() {
    let bench = Bench::published();
    bench.world.set(&url(FILE), stalled());
    let one = bench.told(true);
    until("empieza", || bench.asked() == 3);
    let other = bench.told(true);
    reaches(&other, Phase::Elsewhere);
    other.skip();
    assert_eq!(other.status(), None);
    // Aquí se deja de bajar, sin esperar a que acabe.
    one.look();
    until("deja de bajarla", || one.status().is_none());
    until("no deja nada", || !bench.store().folder(NEW).exists());
    one.leave(None);
    assert_eq!(bench.store().record().exit, None);

    // Ni aunque acabe de llegar antes de que se vuelva a mirar, y también si
    // aquí se había pedido.
    let bench = Bench::published();
    let Reply::Bytes(package) = sized(PACKAGE) else {
        unreachable!()
    };
    let late = Reply::Late(Duration::from_millis(500), package);
    bench.world.set(&url(FILE), late);
    let one = bench.told(false);
    reaches(&one, Phase::Offered);
    one.download();
    until("empieza", || bench.asked() == 3);
    let store = bench.store();
    let skip = |record: &mut Record| {
        record.skipped = NEW.into();
        record.ready = None;
    };
    store.update(skip).unwrap();
    until("acaba", || one.status().is_none());
    until("no deja nada", || !store.folder(NEW).exists());
    assert_eq!(store.record().ready, None);

    // Vale lo último que se diga: si se vuelve a pedir, se baja.
    bench.publish();
    one.download();
    assert!(reaches(&one, Phase::Ready).requested);
    assert_eq!(store.record().skipped, "");
    one.leave(None);
    assert!(store.record().exit.unwrap().install);
}

#[test]
fn two_windows_do_not_download_it_twice() {
    let bench = Bench::published();
    // La otra ventana la está bajando.
    let held = bench.store().lock_downloads().unwrap();
    assert!(held.is_some());
    let updater = bench.told(true);
    reaches(&updater, Phase::Elsewhere);
    assert_eq!(bench.asked(), 0);
    // Cada vez que vuelve a mirar si ya puede, lo que se ve no cambia.
    for _ in 0..200 {
        updater.shared.lock().retry_at = 0;
        updater.look();
        std::thread::sleep(Duration::from_micros(200));
        assert_eq!(updater.status().unwrap().phase, Phase::Elsewhere);
    }
    // Acaba, y se nota también aquí. (Deja el paquete con lo que lo describe:
    // esta puede estar mirando si le toca justo cuando la otra termina.)
    let folder = bench.store().folder(NEW);
    std::fs::create_dir_all(&folder).unwrap();
    let manifest = manifest();
    std::fs::write(folder.join(FILE), PACKAGE).unwrap();
    std::fs::write(folder.join(SIGNATURE), sign(1, &manifest)).unwrap();
    std::fs::write(folder.join(MANIFEST), manifest).unwrap();
    bench
        .store()
        .update(|record| {
            record.ready = Some(Ready {
                version: NEW.into(),
                file: FILE.into(),
                requested: false,
            });
        })
        .unwrap();
    drop(held);
    updater.look();
    reaches(&updater, Phase::Ready);
    assert_eq!(bench.asked(), 0);

    // Si la instala al cerrarse, aquí se dice y no se vuelve a bajar.
    bench
        .store()
        .update(|record| {
            record.ready = None;
            record.installed = NEW.into();
        })
        .unwrap();
    updater.look();
    reaches(&updater, Phase::Installed);
    a_while();
    assert_eq!(bench.asked(), 0);
    // Al cerrar esta no hay nada que instalar; volver a abrir, sí se puede.
    updater.leave(None);
    assert_eq!(bench.store().record().exit, None);
    updater.leave(Some(serde_json::json!([])));
    let exit = bench.store().record().exit.unwrap();
    assert!(exit.reopen && !exit.install);
}

#[test]
fn a_copy_that_cannot_change_itself_only_warns() {
    let mut bench = Bench::published();
    bench.support = Support::None(Obstacle::NoKey);
    let updater = bench.told(true);
    let status = reaches(&updater, Phase::Offered);
    assert_eq!(status.obstacle, Some(Obstacle::NoKey));
    // Ni pidiéndolo.
    updater.download();
    a_while();
    assert_eq!(bench.asked(), 0);
    updater.leave(None);
    assert!(!bench.dir.path().join("actualizaciones").exists());
}

#[test]
fn what_the_user_has_to_finish_is_only_prepared() {
    let mut bench = Bench::published();
    bench.support = Support::ByHand(Origin::Deb, ByHand::Administrator);
    let updater = bench.told(true);
    let status = reaches(&updater, Phase::Ready);
    assert_eq!(status.by_hand, Some(ByHand::Administrator));
    let package = updater.package().unwrap().unwrap();
    assert!(package.ends_with(Path::new("0.17.0/godremote.deb")));
    // Se comprueba al pedirlo, que puede ser mucho después de bajarlo. Si ya
    // no es el que se firmó, no se da: se vuelve a bajar.
    std::fs::write(&package, b"otra cosa").unwrap();
    assert_eq!(updater.package().unwrap_err().trouble, Trouble::Damaged);
    reaches(&updater, Phase::Ready);
    assert_eq!(updater.package().unwrap().as_ref(), Some(&package));
    assert_eq!(std::fs::read(&package).unwrap(), PACKAGE);
    updater.leave(None);
    assert_eq!(bench.store().record().exit, None);

    // La aplicación de macOS, cuando ya se ha visto que el sistema no deja:
    // se prepara igual, para abrir la imagen a mano, y no se insiste.
    let mut bench = Bench::new();
    bench.support = Support::Full(Origin::Bundle("/Applications/GodRemote.app".into()));
    let mut attempt = Attempt {
        version: NEW.into(),
        from: RUNNING.into(),
        automatic: MAX_ATTEMPTS,
        ..Attempt::default()
    };
    attempt.fail(&Failure::new(Trouble::Folder, "Operation not permitted"));
    bench
        .store()
        .update(|record| record.attempt = Some(attempt))
        .unwrap();
    let updater = bench.told(true);
    let status = reaches(&updater, Phase::Publishing);
    assert_eq!(status.by_hand, Some(ByHand::ReadOnly));
    let problem = status.problem.unwrap();
    assert!(problem.installing);
    assert_eq!(problem.failure.trouble, Trouble::Folder);
}

#[test]
fn after_two_failed_attempts_it_only_warns() {
    let bench = Bench::published();
    let attempts = |automatic: u32, requested: bool| {
        let mut attempt = Attempt {
            version: NEW.into(),
            from: RUNNING.into(),
            automatic,
            requested,
            ..Attempt::default()
        };
        attempt.fail(&Failure::new(Trouble::Program, "GLIBC_2.99"));
        bench
            .store()
            .update(|record| record.attempt = Some(attempt))
            .unwrap();
    };
    // Una vez: se prepara para probar otra, y se cuenta lo que pasó.
    attempts(1, false);
    let (updater, welcome) = bench.open(true);
    assert!(!welcome.failed, "nadie lo había pedido");
    updater.sync(Some(NEW), true);
    let problem = reaches(&updater, Phase::Ready).problem.unwrap();
    assert!(problem.installing);
    assert_eq!(problem.failure.detail, "GLIBC_2.99");

    // Dos: se acabó, salvo que se pida.
    bench.store().update(|record| record.ready = None).unwrap();
    attempts(2, false);
    let updater = bench.told(true);
    assert_eq!(fails(&updater).failure.trouble, Trouble::Program);
    a_while();
    assert_eq!(phase(&updater), Some(Phase::Offered));
    updater.leave(None);
    assert_eq!(bench.store().record().exit, None);
    updater.download();
    reaches(&updater, Phase::Ready);
    assert!(bench.store().record().ready.unwrap().requested);

    // Lo que se pidió a mano y no salió se cuenta nada más abrir…
    attempts(0, true);
    assert!(bench.open(true).1.failed);
    let (updater, welcome) = bench.open(true);
    assert!(welcome.failed, "aún no se ha contado");
    updater.sync(Some(NEW), true);
    assert!(reaches(&updater, Phase::Ready).problem.unwrap().installing);
    // … una vez. El motivo se sigue sabiendo.
    updater.told();
    let (updater, welcome) = bench.open(true);
    assert!(!welcome.failed, "ya se contó");
    updater.sync(Some(NEW), true);
    assert!(reaches(&updater, Phase::Ready).problem.unwrap().installing);
    // Si aún no se sabe qué pasó, no se da por contado.
    let store = bench.store();
    store
        .update(|record| {
            record.attempt = Some(Attempt {
                version: NEW.into(),
                from: RUNNING.into(),
                requested: true,
                ..Attempt::default()
            });
        })
        .unwrap();
    let (updater, _) = bench.open(true);
    updater.told();
    assert!(store.record().attempt.unwrap().requested);
}

#[test]
fn the_tabs_come_back_after_updating() {
    let bench = Bench::new();
    let tabs = serde_json::json!({"pestanas": ["una"]});
    exit::leave(
        &bench.store(),
        Order {
            install: true,
            reopen: Some(tabs.clone()),
        },
    );
    assert!(matches!(bench.store().record().back, Some(Back { .. })));
    let (_, welcome) = bench.open(true);
    assert_eq!(welcome.tabs, Some(tabs));
    // Una vez.
    assert_eq!(bench.open(true).1, Welcome::default());
}

#[test]
fn what_the_installer_says_is_read_when_it_ends() {
    let bench = Bench::new();
    let store = bench.store();
    let attempt = |at: u64| {
        store
            .update(|record| {
                record.attempt = Some(Attempt {
                    version: NEW.into(),
                    from: RUNNING.into(),
                    installer: true,
                    requested: true,
                    at,
                    ..Attempt::default()
                });
            })
            .unwrap();
    };
    let trouble = || store.record().attempt.unwrap().failure();
    // Está en marcha: todavía no se dice nada.
    attempt(now());
    let updater = bench.told(true);
    assert_eq!(reaches(&updater, Phase::Installing).problem, None);
    assert_eq!(bench.asked(), 0);
    std::fs::write(store.log(), "2026-12-24 10:00:00.000   Log opened.\n").unwrap();
    assert!(settle_installer(&store, RUNNING));
    assert_eq!(trouble(), None);
    // Ha terminado sin conseguirlo.
    std::fs::write(
        store.log(),
        "2026-12-24 10:00:00.000   Message box (OK/Cancel):\n   GodRemote está abierto.\n\
         2026-12-24 10:00:09.300   Log closed.\n",
    )
    .unwrap();
    updater.look();
    until("se sabe qué pasó", || trouble().is_some());
    let failure = trouble().unwrap();
    assert_eq!(failure.trouble, Trouble::Installer);
    assert_eq!(failure.detail, "GodRemote está abierto.");
    // Uno del que no se sabe nada hace rato se da por perdido.
    std::fs::remove_file(store.log()).unwrap();
    attempt(now() - INSTALLER_FOR - 1);
    assert!(!settle_installer(&store, RUNNING));
    assert_eq!(trouble().unwrap().trouble, Trouble::Installer);
    // Y si la versión ya es la nueva, salió bien, diga lo que diga.
    attempt(now());
    assert!(!settle_installer(&store, NEW));
    assert_eq!(trouble(), None);
}

#[test]
fn once_the_new_version_runs_the_old_one_goes() {
    let bench = Bench::new();
    let store = bench.store();
    let aside = bench.dir.path().join("GodRemote.anterior");
    std::fs::write(&aside, b"la de antes").unwrap();
    std::fs::create_dir_all(store.folder("0.16.0")).unwrap();
    store
        .update(|record| {
            record.installed = RUNNING.into();
            record.attempt = Some(Attempt {
                version: RUNNING.into(),
                from: "0.15.9".into(),
                ..Attempt::default()
            });
        })
        .unwrap();
    let (_updater, welcome) = bench.open(true);
    assert_eq!(welcome, Welcome::default());
    assert_eq!(store.record().attempt, None);
    until("se borra la de antes", || !aside.exists());
    until("y lo que se bajó", || !store.folder("0.16.0").exists());
}

#[test]
fn where_nothing_is_allowed_nothing_happens() {
    let bench = Bench::published();
    let (updater, welcome) = Updater::spawn(
        bench.rt.handle(),
        Options {
            auto: true,
            // (Es lo que hace `start` en la prueba de arranque.)
            store: None,
            running: RUNNING,
            keys: keys(&[1]),
            detect: Arc::new(|| unreachable!()),
            connect: Arc::new(|| unreachable!()),
            settled: Duration::ZERO,
        },
        Arc::new(|| {}),
    );
    assert_eq!(welcome, Welcome::default());
    updater.sync(Some(NEW), true);
    updater.download();
    updater.leave(Some(serde_json::json!([])));
    a_while();
    // Queda el aviso de siempre.
    let status = updater.status().unwrap();
    assert_eq!(status.phase, Phase::Offered);
    assert_eq!(status.obstacle, Some(Obstacle::Unknown));
    updater.skip();
    assert_eq!(updater.status(), None);
    assert!(!bench.dir.path().join("actualizaciones").exists());
}
