//! Pruebas de la lógica común del desbloqueo con el sistema, con un almacén
//! de pruebas en memoria. (El llavero de verdad de Linux se prueba en
//! `tests/os_unlock.rs`.)

use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;

/// Cómo se porta el almacén de pruebas.
#[derive(Clone, PartialEq)]
enum Mode {
    Works,
    /// El usuario cancela la verificación.
    Cancels,
    /// Falla al leer (con este motivo).
    FailsToLoad(&'static str),
    /// No deja guardar.
    FailsToSave,
    /// No hay almacén en este equipo.
    Missing,
}

struct Memory {
    mode: Mutex<Mode>,
    secret: Mutex<Option<String>>,
    /// Veces que se ha verificado al usuario.
    verified: Mutex<usize>,
}

impl Memory {
    fn new(mode: Mode) -> Arc<Self> {
        Arc::new(Self {
            mode: Mutex::new(mode),
            secret: Mutex::new(None),
            verified: Mutex::new(0),
        })
    }

    fn set_mode(&self, mode: Mode) {
        *self.mode.lock().unwrap() = mode;
    }

    fn stored(&self) -> Option<String> {
        self.secret.lock().unwrap().clone()
    }

    fn put(&self, secret: &str) {
        *self.secret.lock().unwrap() = Some(secret.into());
    }
}

impl Keystore for Memory {
    fn probe(&self) -> Result<(), String> {
        match *self.mode.lock().unwrap() {
            Mode::Missing => Err("no hay almacén".into()),
            _ => Ok(()),
        }
    }

    fn save(&self, secret: &str) -> Result<(), String> {
        match *self.mode.lock().unwrap() {
            Mode::FailsToSave | Mode::Missing => Err("no deja guardar".into()),
            _ => {
                self.put(secret);
                Ok(())
            }
        }
    }

    fn load(&self, _reason: &str) -> Result<Option<Zeroizing<String>>, LoadError> {
        let mode = self.mode.lock().unwrap().clone();
        match mode {
            Mode::Cancels => Err(LoadError::Cancelled),
            Mode::FailsToLoad(why) => Err(LoadError::Failed(why.into())),
            Mode::Missing => Err(LoadError::Failed("no hay almacén".into())),
            _ => {
                *self.verified.lock().unwrap() += 1;
                Ok(self.stored().map(Zeroizing::new))
            }
        }
    }

    fn delete(&self) -> Result<(), String> {
        *self.secret.lock().unwrap() = None;
        Ok(())
    }
}

/// Un baúl de verdad, con un secreto dentro.
fn vault(dir: &Path, master: &str) -> PathBuf {
    let path = dir.join("vault.json");
    let mut vault = Vault::create(&path, master).unwrap();
    vault.set("equipo/password", "s3cr3t").unwrap();
    path
}

#[test]
fn enabling_checks_the_master_password_and_the_whole_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = vault(dir.path(), "maestra");
    let store = Memory::new(Mode::Works);

    // Una contraseña que no abre el baúl no se guarda.
    let error = enable(store.as_ref(), &path, "otra").unwrap_err();
    assert!(error.contains("incorrecta"), "{error}");
    assert!(enable(store.as_ref(), &path, "").is_err());
    assert_eq!(store.stored(), None);

    // Con la buena, se guarda y se ha comprobado que se puede leer.
    enable(store.as_ref(), &path, "maestra").unwrap();
    assert_eq!(store.stored().as_deref(), Some("maestra"));
    assert_eq!(*store.verified.lock().unwrap(), 1);

    // Sin almacén, o si se cancela la verificación al activarla, no queda
    // nada guardado.
    let missing = Memory::new(Mode::Missing);
    assert_eq!(
        enable(missing.as_ref(), &path, "maestra").unwrap_err(),
        "no hay almacén"
    );
    let cancels = Memory::new(Mode::Cancels);
    let error = enable(cancels.as_ref(), &path, "maestra").unwrap_err();
    assert!(error.contains("cancelado"), "{error}");
    assert_eq!(cancels.stored(), None);
    let broken = Memory::new(Mode::FailsToLoad("se ha roto"));
    assert_eq!(
        enable(broken.as_ref(), &path, "maestra").unwrap_err(),
        "se ha roto"
    );
    assert_eq!(broken.stored(), None);
}

#[test]
fn unlocking_opens_the_vault_or_says_why_not() {
    let dir = tempfile::tempdir().unwrap();
    let path = vault(dir.path(), "maestra");
    let store = Memory::new(Mode::Works);

    // Nada guardado.
    assert!(matches!(
        unlock(store.as_ref(), &path),
        Attempt::NothingStored
    ));
    // Lo guardado abre el baúl.
    store.put("maestra");
    match unlock(store.as_ref(), &path) {
        Attempt::Opened(vault) => assert_eq!(vault.get("equipo/password"), Some("s3cr3t")),
        _ => panic!("se esperaba el baúl abierto"),
    }
    // Lo guardado ya no vale.
    store.put("vieja");
    assert!(matches!(unlock(store.as_ref(), &path), Attempt::Stale(_)));
    // Cancelado, o el almacén falla.
    store.set_mode(Mode::Cancels);
    assert!(matches!(unlock(store.as_ref(), &path), Attempt::Cancelled));
    store.set_mode(Mode::FailsToLoad("sin bus"));
    assert!(matches!(
        unlock(store.as_ref(), &path),
        Attempt::Failed(e) if e == "sin bus"
    ));
}

#[test]
fn a_failed_update_removes_what_was_stored() {
    let store = Memory::new(Mode::Works);
    update(store.as_ref(), "nueva").unwrap();
    assert_eq!(store.stored().as_deref(), Some("nueva"));
    store.set_mode(Mode::FailsToSave);
    assert!(update(store.as_ref(), "otra").is_err());
    // No queda la vieja, que ya no abriría el baúl.
    assert_eq!(store.stored(), None);
}

// --- Sin bloquear la interfaz -------------------------------------------

/// Un [`Unlocker`] con el almacén de pruebas.
fn unlocker(store: &Arc<Memory>, path: &Path) -> Unlocker {
    Unlocker::new(store.clone(), path.to_path_buf(), Arc::new(|| {}))
}

/// Espera a que termine lo que está en marcha y devuelve lo que salga.
fn settle(unlocker: &mut Unlocker) -> Vec<Outcome> {
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut all = vec![];
    while unlocker.busy() {
        assert!(Instant::now() < deadline, "no termina");
        all.extend(unlocker.poll());
        std::thread::sleep(Duration::from_millis(5));
    }
    all
}

/// Texto y gravedad de los avisos.
fn notices(outcomes: &[Outcome]) -> Vec<(String, bool)> {
    outcomes
        .iter()
        .filter_map(|o| match o {
            Outcome::Notice(text, error) | Outcome::Disabled(text, error) => {
                Some((text.clone(), *error))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn enable_unlock_and_forget_in_the_background() {
    let dir = tempfile::tempdir().unwrap();
    let path = vault(dir.path(), "maestra");
    let store = Memory::new(Mode::Works);
    let mut unlocker = unlocker(&store, &path);

    // Activar con una contraseña mala: aviso de error y nada más.
    unlocker.enable(Zeroizing::new("mala".into()));
    let out = settle(&mut unlocker);
    assert!(!out.iter().any(|o| matches!(o, Outcome::Enabled)));
    assert!(notices(&out)[0].1);

    // Con la buena, queda activada.
    unlocker.enable(Zeroizing::new("maestra".into()));
    let out = settle(&mut unlocker);
    assert!(matches!(out.as_slice(), [Outcome::Enabled]));

    // Abrir: mientras espera lo dice, y luego entrega el baúl.
    unlocker.start_unlock();
    assert_eq!(unlocker.status(), &Status::Waiting);
    let out = settle(&mut unlocker);
    assert!(matches!(out.as_slice(), [Outcome::Opened(_)]));
    assert_eq!(unlocker.status(), &Status::Idle);

    // Olvidar: se borra y la opción queda desactivada.
    unlocker.forget();
    let out = settle(&mut unlocker);
    assert!(matches!(out.as_slice(), [Outcome::Disabled(_, false)]));
    assert_eq!(store.stored(), None);

    // Ya sin nada guardado, abrir lo dice y desactiva la opción.
    unlocker.start_unlock();
    let out = settle(&mut unlocker);
    assert!(matches!(out.as_slice(), [Outcome::Disabled(_, false)]));
    assert!(matches!(unlocker.status(), Status::Failed(_)));
}

#[test]
fn every_failure_falls_back_to_typing_the_password() {
    let dir = tempfile::tempdir().unwrap();
    let path = vault(dir.path(), "maestra");
    let store = Memory::new(Mode::Works);
    store.put("maestra");
    let mut unlocker = unlocker(&store, &path);

    // Cancelado o fallido: no abre nada, lo dice junto al campo de la
    // contraseña y no toca lo guardado.
    for (mode, expected) in [
        (Mode::Cancels, "Cancelado"),
        (Mode::FailsToLoad("sin bus"), "sin bus"),
        (Mode::Missing, "no hay almacén"),
    ] {
        store.set_mode(mode);
        unlocker.start_unlock();
        let out = settle(&mut unlocker);
        assert!(out.is_empty(), "{:?}", notices(&out));
        match unlocker.status() {
            Status::Failed(text) => assert!(text.contains(expected), "{text}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(store.stored().as_deref(), Some("maestra"));
    }
    // Se puede volver a intentar.
    store.set_mode(Mode::Works);
    unlocker.start_unlock();
    assert!(matches!(
        settle(&mut unlocker).as_slice(),
        [Outcome::Opened(_)]
    ));
    // Cerrar el diálogo deja el estado limpio.
    unlocker.reset();
    assert_eq!(unlocker.status(), &Status::Idle);
}

#[test]
fn a_stale_password_is_replaced_by_the_one_typed() {
    let dir = tempfile::tempdir().unwrap();
    let path = vault(dir.path(), "maestra");
    let store = Memory::new(Mode::Works);
    // Se cambió la contraseña maestra en otro equipo: lo guardado aquí es
    // la de antes.
    store.put("de antes");
    let mut unlocker = unlocker(&store, &path);
    unlocker.start_unlock();
    assert!(settle(&mut unlocker).is_empty());
    match unlocker.status() {
        Status::Failed(text) => assert!(text.contains("ya no abre el baúl"), "{text}"),
        other => panic!("{other:?}"),
    }
    // Al escribir la buena, se pone en su lugar.
    unlocker.typed(true, "maestra");
    let out = settle(&mut unlocker);
    assert_eq!(notices(&out).len(), 1);
    assert_eq!(store.stored().as_deref(), Some("maestra"));
    // (Solo una vez, y nunca sin la opción activada.)
    unlocker.typed(true, "otra");
    assert!(!unlocker.busy());
    store.put("de antes");
    unlocker.start_unlock();
    settle(&mut unlocker);
    unlocker.typed(false, "maestra");
    assert!(!unlocker.busy());
    assert_eq!(store.stored().as_deref(), Some("de antes"));
}

#[test]
fn changing_the_master_password_updates_or_removes_what_is_stored() {
    let dir = tempfile::tempdir().unwrap();
    let path = vault(dir.path(), "maestra");
    let store = Memory::new(Mode::Works);
    store.put("maestra");
    let mut unlocker = unlocker(&store, &path);

    // Sin la opción activada no se toca nada.
    unlocker.master_changed(false, "nueva");
    assert!(!unlocker.busy());
    assert_eq!(store.stored().as_deref(), Some("maestra"));

    // Con ella, se actualiza…
    unlocker.master_changed(true, "nueva");
    let out = settle(&mut unlocker);
    assert!(matches!(out.as_slice(), [Outcome::Notice(_, false)]));
    assert_eq!(store.stored().as_deref(), Some("nueva"));

    // …y si no se puede, se borra y la opción queda desactivada.
    store.set_mode(Mode::FailsToSave);
    unlocker.master_changed(true, "tercera");
    let out = settle(&mut unlocker);
    assert!(matches!(out.as_slice(), [Outcome::Disabled(_, true)]));
    assert_eq!(store.stored(), None);
}

#[test]
fn an_unavailable_store_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let store = Memory::new(Mode::Missing);
    let mut unlocker = unlocker(&store, &dir.path().join("vault.json"));
    // No se puede activar, y se dice por qué.
    unlocker.enable(Zeroizing::new("maestra".into()));
    let out = settle(&mut unlocker);
    assert_eq!(
        notices(&out),
        [(
            "No se ha activado el desbloqueo con este equipo: no hay almacén".to_string(),
            true
        )]
    );
}
