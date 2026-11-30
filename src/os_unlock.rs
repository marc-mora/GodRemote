//! Desbloquear el baúl con el sistema (huella, PIN o la sesión del usuario).
//!
//! Con la opción activada, la contraseña maestra del baúl se guarda en el
//! almacén seguro del sistema y, cada vez que se abre el diálogo de
//! desbloqueo (al arrancar, o tras el bloqueo por inactividad), se le pide
//! al sistema que verifique al usuario y la devuelva. Si algo falla, se
//! cancela o no hay almacén, se escribe la contraseña como siempre: esto
//! nunca deja al usuario sin entrar.
//!
//! Cada sistema va en su módulo, detrás de [`Keystore`]:
//! - **Linux** (y demás Unix): el llavero del escritorio (Secret Service:
//!   GNOME Keyring, KWallet) a través de `secret-tool`. No hay huella: lo
//!   protege la sesión del usuario.
//! - **Windows**: Windows Hello (huella, cara o PIN) como
//!   puerta de la aplicación; el secreto, cifrado con DPAPI (lo protege la
//!   cuenta de Windows), en un fichero junto al baúl.
//! - **macOS** (experimental): Touch ID o la contraseña del Mac
//!   (LocalAuthentication) como puerta; el secreto, en el llavero del
//!   usuario.
//!
//! La lógica común (activar, olvidar, cambiar la contraseña maestra, fallo →
//! pedir la contraseña) está aquí y se prueba con un almacén de pruebas.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use zeroize::Zeroizing;

use crate::i18n::tr;
use crate::mark;
use crate::trf;
use crate::vault::Vault;

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(all(unix, not(target_os = "macos")))]
pub mod secret_service;
#[cfg(windows)]
pub mod windows_hello;

/// Windows: la ventana de GodRemote, a la que se ata el diálogo de Windows
/// Hello (la interfaz la da al arrancar).
#[cfg(windows)]
pub fn set_window(hwnd: isize) {
    windows_hello::set_window(hwnd);
}

// ----------------------------------------------------------------------
// El almacén de cada sistema
// ----------------------------------------------------------------------

/// Por qué no se ha podido sacar la contraseña del almacén.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// El usuario ha cancelado la verificación (o no la ha superado).
    Cancelled,
    /// El almacén no está o ha fallado; el motivo, listo para enseñar.
    Failed(String),
}

/// El almacén seguro del sistema donde se guarda la contraseña maestra de
/// un baúl (cada valor se crea para un fichero de baúl concreto).
pub trait Keystore: Send + Sync {
    /// Comprueba, sin preguntar nada al usuario, que el almacén funciona en
    /// este equipo. El error es el motivo, listo para enseñar.
    fn probe(&self) -> Result<(), String>;
    /// Guarda el secreto, en lugar del que hubiera.
    fn save(&self, secret: &str) -> Result<(), String>;
    /// Pide al sistema que verifique al usuario (`reason` es lo que se le
    /// dice) y devuelve el secreto guardado; `Ok(None)` si no hay ninguno.
    fn load(&self, reason: &str) -> Result<Option<Zeroizing<String>>, LoadError>;
    /// Borra lo guardado. No es un error que no hubiera nada.
    fn delete(&self) -> Result<(), String>;
}

/// Cómo es el desbloqueo en este sistema, para la interfaz.
pub struct Platform {
    /// Nombre del almacén (para traducir con `tr`).
    pub store: &'static str,
    /// Lo que se gana y lo que se cede (para traducir con `tr`).
    pub explanation: &'static str,
    /// Lo que se enseña mientras se espera al sistema (para traducir).
    pub waiting: &'static str,
    /// La opción de los ajustes (para traducir).
    pub option: &'static str,
    /// El botón del diálogo «Desbloquear baúl» (para traducir).
    pub button: &'static str,
    /// La casilla de los diálogos de desbloquear y crear el baúl, para
    /// activarlo sin ir a los ajustes (para traducir).
    pub next_time: &'static str,
    /// No se ha visto funcionar: solo se ha compilado.
    pub experimental: bool,
}

#[cfg(all(unix, not(target_os = "macos")))]
pub const PLATFORM: Platform = Platform {
    store: mark!("el llavero del escritorio"),
    explanation: mark!(
        "Ganas no tener que escribir la contraseña maestra en este equipo. A cambio, queda \
         guardada en el llavero de tu sesión (GNOME Keyring, KWallet…): quien pueda usar tu \
         sesión de este equipo podrá abrir el baúl. Aquí no hay huella: lo protege la sesión."
    ),
    waiting: mark!("Leyendo la contraseña maestra del llavero del escritorio…"),
    option: mark!("Desbloquear el baúl con el llavero del escritorio"),
    button: mark!("🔓 Con el llavero"),
    next_time: mark!("Guardarla en el llavero del escritorio para no escribirla más"),
    experimental: false,
};

#[cfg(windows)]
pub const PLATFORM: Platform = Platform {
    store: mark!("Windows Hello"),
    explanation: mark!(
        "Ganas abrir el baúl con Windows Hello (huella, cara o PIN) sin escribir la contraseña \
         maestra. A cambio, queda guardada en este equipo cifrada con tu cuenta de Windows \
         (DPAPI): Hello es solo una puerta de GodRemote, y un programa que se ejecute con tu \
         cuenta podría leerla sin pasar por él. Quien pueda usar tu sesión de este equipo podrá \
         abrir el baúl."
    ),
    waiting: mark!("Confirma con Windows Hello que eres tú…"),
    option: mark!("Desbloquear el baúl con Windows Hello (huella, cara o PIN)"),
    button: mark!("🔓 Con Windows Hello"),
    next_time: mark!("Usar Windows Hello (huella, cara o PIN) la próxima vez"),
    experimental: false,
};

#[cfg(target_os = "macos")]
pub const PLATFORM: Platform = Platform {
    store: mark!("Touch ID o la contraseña del Mac"),
    explanation: mark!(
        "Ganas abrir el baúl con Touch ID o la contraseña del Mac sin escribir la contraseña \
         maestra. A cambio, queda guardada en tu llavero; Touch ID es solo una puerta de \
         GodRemote. Quien pueda usar tu sesión de este equipo podrá abrir el baúl. Como \
         GodRemote no está firmado con identidad de desarrollador, el llavero puede volver a \
         pedir permiso tras cada actualización. Experimental: en macOS no se ha visto \
         funcionar todavía."
    ),
    waiting: mark!("Confirma con Touch ID o con la contraseña del Mac que eres tú…"),
    option: mark!("Desbloquear el baúl con Touch ID"),
    button: mark!("🔓 Con Touch ID"),
    next_time: mark!("Usar Touch ID la próxima vez"),
    experimental: true,
};

#[cfg(not(any(unix, windows)))]
pub const PLATFORM: Platform = Platform {
    store: mark!("el almacén del sistema"),
    explanation: mark!("Este sistema no tiene un almacén seguro que GodRemote sepa usar."),
    waiting: mark!("Esperando al sistema…"),
    option: mark!("Desbloquear el baúl con este equipo"),
    button: mark!("🔓 Con este equipo"),
    next_time: mark!("Recordarla en este equipo"),
    experimental: true,
};

/// El almacén de este sistema para el baúl de `vault`.
pub fn system_store(vault: &Path) -> Arc<dyn Keystore> {
    #[cfg(all(unix, not(target_os = "macos")))]
    let store = secret_service::SecretTool::new(vault);
    #[cfg(windows)]
    let store = windows_hello::Hello::new(vault);
    #[cfg(target_os = "macos")]
    let store = macos::Keychain::new(vault);
    #[cfg(not(any(unix, windows)))]
    let store = {
        let _ = vault;
        Unsupported
    };
    Arc::new(store)
}

/// Un sistema sin almacén conocido.
#[cfg(not(any(unix, windows)))]
struct Unsupported;

#[cfg(not(any(unix, windows)))]
impl Keystore for Unsupported {
    fn probe(&self) -> Result<(), String> {
        Err(tr("este sistema no tiene un almacén seguro que GodRemote sepa usar").into())
    }
    fn save(&self, _: &str) -> Result<(), String> {
        self.probe()
    }
    fn load(&self, _: &str) -> Result<Option<Zeroizing<String>>, LoadError> {
        Ok(None)
    }
    fn delete(&self) -> Result<(), String> {
        Ok(())
    }
}

/// Lo que se le dice al sistema al pedirle que verifique al usuario.
pub fn reason() -> &'static str {
    tr("abrir el baúl de credenciales de GodRemote")
}

// ----------------------------------------------------------------------
// La lógica común
// ----------------------------------------------------------------------

/// Activa el desbloqueo: comprueba que `master` abre el baúl, la guarda y
/// la vuelve a leer (así se sabe que el camino entero funciona, verificación
/// del usuario incluida). Si algo falla no queda nada guardado. Bloquea: no
/// es para el hilo de la interfaz.
pub fn enable(store: &dyn Keystore, vault: &Path, master: &str) -> Result<(), String> {
    if master.is_empty() {
        return Err(tr("escribe la contraseña maestra").into());
    }
    store.probe()?;
    Vault::unlock(vault, master).map_err(|e| format!("{e:#}"))?;
    store.save(master)?;
    let problem = match store.load(reason()) {
        Ok(Some(back)) if back.as_str() == master => return Ok(()),
        Ok(_) => tr("el almacén del sistema no devuelve lo que se ha guardado").to_string(),
        Err(LoadError::Cancelled) => tr("se ha cancelado la verificación").to_string(),
        Err(LoadError::Failed(e)) => e,
    };
    let _ = store.delete();
    Err(problem)
}

/// Resultado de intentar abrir el baúl con el sistema.
pub enum Attempt {
    Opened(Vault),
    /// No hay nada guardado en este equipo.
    NothingStored,
    /// Lo guardado ya no abre el baúl (se cambió la contraseña maestra en
    /// otro sitio, o el baúl es otro): con el error del baúl.
    Stale(String),
    /// El usuario ha cancelado la verificación.
    Cancelled,
    /// El almacén no está o ha fallado.
    Failed(String),
}

/// Intenta abrir el baúl con lo guardado en el sistema. Bloquea (verifica
/// al usuario y deriva la clave del baúl): no es para el hilo de la
/// interfaz.
pub fn unlock(store: &dyn Keystore, vault: &Path) -> Attempt {
    match store.load(reason()) {
        Ok(Some(master)) => match Vault::unlock(vault, &master) {
            Ok(opened) => Attempt::Opened(opened),
            Err(e) => Attempt::Stale(format!("{e:#}")),
        },
        Ok(None) => Attempt::NothingStored,
        Err(LoadError::Cancelled) => Attempt::Cancelled,
        Err(LoadError::Failed(e)) => Attempt::Failed(e),
    }
}

/// Guarda `master` en lugar de lo que hubiera (la contraseña maestra ha
/// cambiado, o lo guardado se había quedado viejo). Si no se puede, borra
/// lo guardado, para que no quede una contraseña que ya no vale.
pub fn update(store: &dyn Keystore, master: &str) -> Result<(), String> {
    store.save(master).inspect_err(|_| {
        let _ = store.delete();
    })
}

// ----------------------------------------------------------------------
// Sin bloquear la interfaz
// ----------------------------------------------------------------------

/// Lo que la aplicación tiene que hacer o contar.
pub enum Outcome {
    /// El sistema ha abierto el baúl.
    Opened(Vault),
    /// La opción queda activada.
    Enabled,
    /// La opción queda desactivada; el aviso (`true` si es un error).
    Disabled(String, bool),
    /// Un aviso (`true` si es un error) que no cambia la opción.
    Notice(String, bool),
}

/// En qué está un intento de abrir el baúl, para el diálogo de desbloqueo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// No se ha intentado (o el diálogo es otro).
    Idle,
    /// Esperando al sistema.
    Waiting,
    /// No ha salido: el motivo, para enseñarlo junto al campo de la
    /// contraseña.
    Failed(String),
}

enum Done {
    Unlock(Attempt),
    Enable(Result<(), String>),
    Forget(Result<(), String>),
    Update(Result<(), String>),
}

/// Lleva el desbloqueo con el sistema sin bloquear la interfaz: cada
/// operación va a un hilo y [`Unlocker::poll`] recoge lo que termina.
pub struct Unlocker {
    store: Arc<dyn Keystore>,
    vault: PathBuf,
    waker: Arc<dyn Fn() + Send + Sync>,
    tasks: Vec<Receiver<Done>>,
    status: Status,
    /// Lo guardado no abría el baúl: la contraseña que se escriba y lo
    /// abra se guarda en su lugar.
    stale: bool,
}

impl Unlocker {
    /// `waker` se llama al terminar cada operación (para repintar).
    pub fn new(
        store: Arc<dyn Keystore>,
        vault: PathBuf,
        waker: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            store,
            vault,
            waker,
            tasks: vec![],
            status: Status::Idle,
            stale: false,
        }
    }

    fn spawn(&mut self, work: impl FnOnce(&dyn Keystore, &Path) -> Done + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        let (store, vault, waker) = (self.store.clone(), self.vault.clone(), self.waker.clone());
        std::thread::spawn(move || {
            let _ = tx.send(work(store.as_ref(), &vault));
            waker();
        });
        self.tasks.push(rx);
    }

    /// Hay alguna operación en marcha.
    pub fn busy(&self) -> bool {
        !self.tasks.is_empty()
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// Vuelve a empezar (el diálogo de desbloqueo se ha cerrado).
    pub fn reset(&mut self) {
        if self.status != Status::Waiting {
            self.status = Status::Idle;
        }
    }

    /// Pide al sistema que abra el baúl.
    pub fn start_unlock(&mut self) {
        if self.status != Status::Waiting {
            self.status = Status::Waiting;
            self.spawn(|store, vault| Done::Unlock(unlock(store, vault)));
        }
    }

    /// Activa la opción con esa contraseña maestra.
    pub fn enable(&mut self, master: Zeroizing<String>) {
        self.spawn(move |store, vault| Done::Enable(enable(store, vault, &master)));
    }

    /// Olvida lo guardado en este equipo.
    pub fn forget(&mut self) {
        self.stale = false;
        self.spawn(|store, _| Done::Forget(store.delete()));
    }

    /// Se ha abierto el baúl escribiendo `master`. Si lo guardado se había
    /// quedado viejo (y la opción sigue activada), se pone esta en su lugar.
    pub fn typed(&mut self, enabled: bool, master: &str) {
        self.status = Status::Idle;
        let stale = std::mem::take(&mut self.stale);
        if enabled && stale {
            let master = Zeroizing::new(master.to_string());
            self.spawn(move |store, _| Done::Update(update(store, &master)));
        }
    }

    /// La contraseña maestra ha cambiado: se actualiza lo guardado (o se
    /// borra, si no se puede).
    pub fn master_changed(&mut self, enabled: bool, master: &str) {
        self.stale = false;
        if enabled {
            let master = Zeroizing::new(master.to_string());
            self.spawn(move |store, _| Done::Update(update(store, &master)));
        }
    }

    /// Recoge lo que ha terminado.
    pub fn poll(&mut self) -> Vec<Outcome> {
        let mut done = vec![];
        self.tasks.retain(|rx| match rx.try_recv() {
            Ok(result) => {
                done.push(result);
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
        done.into_iter().filter_map(|d| self.digest(d)).collect()
    }

    fn digest(&mut self, done: Done) -> Option<Outcome> {
        let store = tr(PLATFORM.store);
        match done {
            Done::Unlock(attempt) => {
                let (status, outcome) = match attempt {
                    Attempt::Opened(vault) => {
                        self.stale = false;
                        (Status::Idle, Some(Outcome::Opened(vault)))
                    }
                    Attempt::NothingStored => (
                        Status::Failed(
                            tr("En este equipo no hay ninguna contraseña maestra guardada.").into(),
                        ),
                        Some(Outcome::Disabled(
                            tr("Desbloqueo con este equipo desactivado: ya no había nada \
                                guardado")
                            .into(),
                            false,
                        )),
                    ),
                    Attempt::Stale(_) => {
                        self.stale = true;
                        (
                            Status::Failed(
                                tr("La contraseña guardada en este equipo ya no abre el baúl \
                                    (¿la cambiaste en otro equipo?). Escríbela: se actualizará \
                                    lo guardado.")
                                .into(),
                            ),
                            None,
                        )
                    }
                    Attempt::Cancelled => (
                        Status::Failed(tr("Cancelado: escribe la contraseña maestra.").into()),
                        None,
                    ),
                    Attempt::Failed(e) => (
                        Status::Failed(trf!(
                            "No se ha podido usar {store}: {e}. Escribe la contraseña maestra.",
                            store,
                            e
                        )),
                        None,
                    ),
                };
                self.status = status;
                outcome
            }
            Done::Enable(Ok(())) => {
                self.stale = false;
                Some(Outcome::Enabled)
            }
            Done::Enable(Err(e)) => Some(Outcome::Notice(
                trf!("No se ha activado el desbloqueo con este equipo: {e}", e),
                true,
            )),
            Done::Forget(Ok(())) => Some(Outcome::Disabled(
                tr("Contraseña maestra olvidada en este equipo").into(),
                false,
            )),
            Done::Forget(Err(e)) => Some(Outcome::Disabled(
                trf!(
                    "No se ha podido borrar la contraseña maestra guardada en este equipo: {e}",
                    e
                ),
                true,
            )),
            Done::Update(Ok(())) => Some(Outcome::Notice(
                tr("Actualizada la contraseña maestra guardada en este equipo").into(),
                false,
            )),
            Done::Update(Err(e)) => Some(Outcome::Disabled(
                trf!(
                    "No se ha podido actualizar la contraseña maestra guardada en este equipo \
                     ({e}): el desbloqueo con este equipo queda desactivado",
                    e
                ),
                true,
            )),
        }
    }
}

#[cfg(test)]
mod tests;
