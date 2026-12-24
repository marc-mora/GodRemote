//! La versión nueva: se baja sola, se comprueba y se instala al cerrar
//! GodRemote.
//!
//! Que hay una versión nueva lo dice el aviso (`crate::update_check`); aquí
//! está lo demás:
//!
//! - [`fetch`]: bajarla, solo de GitHub y siempre por HTTPS.
//! - [`manifest`]: decidir si vale. De nada de lo que llega se hace caso sin
//!   la firma de quien publica GodRemote.
//! - [`origin`]: de qué paquete salió esta copia, y si puede cambiarse sola.
//! - [`store`]: lo que se guarda en disco, que comparten todas las ventanas.
//! - [`install`] y [`exit`]: poner la nueva en su sitio, con la ventana ya
//!   cerrada.
//!
//! GodRemote no se cierra ni se reinicia nunca por su cuenta (cortaría las
//! sesiones): la versión nueva espera a que se cierre. Y ante cualquier
//! duda se queda como estaba y se vuelve al aviso con el enlace a la página
//! de descargas.
//!
//! Solo existe en las ediciones compiladas con `aviso-versiones`; en las
//! demás hay una fachada vacía en su lugar (`updater/none.rs`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

pub mod archive;
pub mod exit;
pub mod fetch;
pub mod install;
pub mod manifest;
pub mod origin;
pub mod store;
pub mod trouble;

use crate::update_check::Waker;
use exit::Order;
pub use exit::finish;
use fetch::{Client, Site};
use manifest::{Keys, MANIFEST, MAX_SIZE, Package, SIGNATURE};
pub use origin::{ByHand, Obstacle, Origin, Support};
use store::{Outcome, Publishing, Ready, Record, Store, now, outcome, wait_for};
pub use trouble::{Failure, Trouble};

/// ¿Sabe esta edición descargar e instalar versiones?
pub const AVAILABLE: bool = true;

/// Esperas tras uno, dos y tres o más fallos seguidos al bajar (segundos).
const RETRIES: [u64; 3] = [15 * 60, 3600, 6 * 3600];
/// Una versión recién creada tarda en tener sus paquetes: cada cuánto se
/// mira si ya están (segundos)…
const PUBLISHING_RETRY: u64 = 15 * 60;
/// … y cuánto se espera antes de pensar que no los va a tener.
const PUBLISHING_FOR: u64 = 6 * 3600;
/// Cada cuánto se vuelve a leer lo que haya escrito otra ventana, si hay una
/// versión nueva (segundos).
const GLANCE: u64 = 60;
/// Lo mismo, cuando se está esperando a que otra ventana acabe de bajarla o
/// a que termine el instalador.
const CLOSE_GLANCE: u64 = 5;
/// Cuánto se espera por el instalador de Windows antes de darlo por perdido.
const INSTALLER_FOR: u64 = 10 * 60;
/// Con la aplicación abierta este rato, la versión nueva ha arrancado bien:
/// se borra la de antes y lo que sobre.
const SETTLED: Duration = Duration::from_secs(20);
/// Cada cuánto se avisa a la interfaz de cómo va la descarga.
const PROGRESS: Duration = Duration::from_millis(250);

/// La página con los cambios de una versión.
pub fn changes_url(version: &str) -> String {
    format!(
        "{}/releases/tag/v{version}",
        crate::update_check::PROJECT_URL
    )
}

/// En qué punto está la versión nueva.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Existe, y no se está haciendo nada con ella.
    Offered,
    /// Recién creada: sus paquetes se están subiendo todavía.
    Publishing,
    /// Se está bajando (`total` es cero mientras no se sabe cuánto mide).
    Downloading { done: u64, total: u64 },
    /// La está bajando otra ventana.
    Elsewhere,
    /// Bajada y comprobada.
    Ready,
    /// La está poniendo en su sitio el instalador de Windows.
    Installing,
    /// Ya está en su sitio: la ha instalado otra ventana.
    Installed,
}

/// Algo que no ha salido bien con la versión nueva.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub failure: Failure,
    /// Fue al instalarla; si no, al bajarla.
    pub installing: bool,
    /// Se vuelve a intentar solo a esta hora (segundos desde 1970).
    pub retry: Option<u64>,
}

/// Cómo va la versión nueva, para enseñarlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub version: String,
    pub phase: Phase,
    /// La ha pedido el usuario, diga lo que diga el ajuste.
    pub requested: bool,
    /// Por qué no se puede actualizar sola esta copia, si no puede.
    pub obstacle: Option<Obstacle>,
    /// El último paso lo tiene que dar el usuario, y por qué.
    pub by_hand: Option<ByHand>,
    pub problem: Option<Problem>,
}

/// Lo que hay que hacer nada más abrir la ventana.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Welcome {
    /// Las pestañas que había al pulsar «Actualizar y volver a abrir».
    pub tabs: Option<serde_json::Value>,
    /// Se pidió actualizar y no se ha podido: hay que contarlo, si no se ha
    /// hecho ya ([`Updater::told`]).
    pub failed: bool,
}

/// Lo que comparten la tarea de fondo y la interfaz.
struct State {
    // Lo que dice la aplicación.
    /// La versión nueva, si la hay y el aviso está activado.
    newer: Option<String>,
    /// «Descargarla e instalarla sola».
    auto: bool,
    /// Alguien quiere saber qué puede hacer esta copia (los ajustes).
    curious: bool,
    // Lo que pide el usuario en esta ejecución.
    /// «Descargar y actualizar».
    requested: Option<String>,
    // Lo que se sabe.
    support: Option<Support>,
    /// Lo guardado de esta copia, tal como estaba la última vez que se leyó.
    record: Record,
    /// Cuántas veces se ha cambiado desde aquí. Lo que la tarea estuviera
    /// leyendo mientras tanto ya no vale.
    changes: u64,
    /// Se está bajando esta, y cuánto se lleva.
    downloading: Option<(String, u64, u64)>,
    /// La está bajando otra ventana.
    elsewhere: bool,
    /// Lo que falló al bajar qué versión, y cuántas veces seguidas.
    trouble: Option<(String, Failure, u32)>,
    /// No volver a bajar nada por su cuenta antes de esta hora.
    retry_at: u64,
    /// El instalador de Windows aún no ha terminado.
    installing: bool,
    /// Lo que se bajó de la versión nueva ya no hace falta.
    unwanted: bool,
}

impl State {
    fn new(auto: bool, record: Record) -> Self {
        Self {
            newer: None,
            auto,
            curious: false,
            requested: None,
            support: None,
            record,
            changes: 0,
            downloading: None,
            elsewhere: false,
            trouble: None,
            retry_at: 0,
            installing: false,
            unwanted: false,
        }
    }

    fn is_requested(&self, version: &str) -> bool {
        self.requested.as_deref() == Some(version)
    }

    /// Lo que hay ahora en el disco. Si en otra ventana se ha saltado o
    /// parado lo que se pidió aquí, vale aquello, que se ha dicho después
    /// (pedirla borra lo que se hubiera dicho antes: [`Updater::download`]).
    fn take_in(&mut self, record: Record) {
        self.record = record;
        self.requested
            .take_if(|version| self.record.refused(version));
    }

    /// El último paso lo tiene que dar el usuario: porque esta copia es así,
    /// o porque con esta versión ya se ha visto que el sistema no deja.
    fn by_hand(&self) -> Option<ByHand> {
        match self.support.as_ref()? {
            Support::ByHand(_, why) => Some(*why),
            Support::Full(Origin::Bundle(_)) => {
                let attempt = self.record.attempt.as_ref()?;
                (Some(&attempt.version) == self.newer.as_ref()
                    && Trouble::from_code(&attempt.trouble) == Trouble::Folder)
                    .then_some(ByHand::ReadOnly)
            }
            _ => None,
        }
    }

    /// Lista para instalar esa versión, si toca.
    fn ready(&self, version: &str) -> Option<&Ready> {
        let ready = self.record.ready.as_ref()?;
        // (Con el ajuste apagado, lo que se bajó solo ya no cuenta.)
        (ready.version == version
            && self.record.skipped != version
            && (self.is_auto() || ready.requested))
            .then_some(ready)
    }

    /// Se baja y se instala sola: lo dice el ajuste de esta ventana, y en otra
    /// no se ha apagado.
    fn is_auto(&self) -> bool {
        self.auto && !self.record.off
    }

    /// ¿Hay que bajar esa versión, si no está ya?
    fn wants(&self, version: &str) -> bool {
        if self.newer.as_deref() != Some(version) || self.record.skipped == version {
            return false;
        }
        if self.is_requested(version) {
            return true;
        }
        self.is_auto()
            && self.record.stopped != version
            // (Lo que va a instalar el usuario no se «intenta».)
            && (!self.record.exhausted(version) || self.by_hand().is_some())
    }

    /// Qué toca ahora.
    fn decide(&self, now: u64) -> Step {
        let Some(version) = &self.newer else {
            return if self.curious && self.support.is_none() {
                Step::Look
            } else {
                Step::Rest
            };
        };
        let Some(support) = &self.support else {
            return Step::Look;
        };
        if self.installing {
            return Step::Wait(CLOSE_GLANCE);
        }
        if support.origin().is_none()
            || self.ready(version).is_some()
            || self.record.installed == *version
            || !self.wants(version)
        {
            return Step::Wait(GLANCE);
        }
        if now < self.retry_at {
            return Step::Wait((self.retry_at - now).min(GLANCE));
        }
        Step::Fetch(version.clone())
    }

    fn status(&self) -> Option<Status> {
        let version = self.newer.as_ref()?;
        // (Mientras no se sabe qué puede hacer esta copia, que es un
        // instante, no se dice nada: lo que se dijera cambiaría enseguida.)
        let support = self.support.as_ref()?;
        if self.record.skipped == *version {
            return None;
        }
        let phase = if self.installing {
            Phase::Installing
        } else if self.record.installed == *version {
            Phase::Installed
        } else if self.ready(version).is_some() {
            Phase::Ready
        } else if self.elsewhere && self.wants(version) {
            // (Antes que lo de abajo: cada poco se mira si ya se puede
            // bajar, y mientras se mira no hay nada nuevo que contar.)
            Phase::Elsewhere
        } else if let Some((_, done, total)) =
            self.downloading.as_ref().filter(|(v, ..)| v == version)
        {
            Phase::Downloading {
                done: *done,
                total: *total,
            }
        } else if self.publishing(version) && self.wants(version) {
            Phase::Publishing
        } else {
            Phase::Offered
        };
        let asked_before = |ready: &Ready| ready.version == *version && ready.requested;
        Some(Status {
            version: version.clone(),
            phase,
            requested: self.is_requested(version)
                || self.record.ready.as_ref().is_some_and(asked_before),
            obstacle: match support {
                Support::None(obstacle) => Some(*obstacle),
                _ => None,
            },
            by_hand: self.by_hand(),
            problem: self.problem(version, phase),
        })
    }

    fn publishing(&self, version: &str) -> bool {
        self.trouble.is_none()
            && self
                .record
                .publishing
                .as_ref()
                .is_some_and(|publishing| publishing.version == version)
    }

    fn problem(&self, version: &str, phase: Phase) -> Option<Problem> {
        if let Some((failed, failure, _)) = &self.trouble
            && failed == version
            && phase == Phase::Offered
        {
            return Some(Problem {
                failure: failure.clone(),
                installing: false,
                retry: self.wants(version).then_some(self.retry_at),
            });
        }
        let attempt = self.record.attempt.as_ref()?;
        (attempt.version == version && !matches!(phase, Phase::Installing | Phase::Installed))
            .then(|| attempt.failure())
            .flatten()
            .map(|failure| Problem {
                failure,
                installing: true,
                retry: None,
            })
    }
}

/// Lo que hace la tarea de fondo en cada vuelta.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// Nada, hasta que cambie algo.
    Rest,
    /// Volver a mirar dentro de tantos segundos.
    Wait(u64),
    /// Averiguar qué puede hacer esta copia.
    Look,
    /// Bajar esta versión.
    Fetch(String),
}

struct Shared {
    state: Mutex<State>,
    wake: tokio::sync::Notify,
    store: Option<Store>,
    keys: Keys,
    running: &'static str,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// La actualización de esta copia. Clonarlo da otra asa de la misma.
#[derive(Clone)]
pub struct Updater {
    shared: Arc<Shared>,
}

static CURRENT: RwLock<Option<Updater>> = RwLock::new(None);

/// La de la aplicación (para los ajustes).
pub fn current() -> Option<Updater> {
    CURRENT
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Dónde se guarda lo de esta copia.
fn current_store() -> Option<Store> {
    let program = crate::paths::program().ok()?;
    Some(Store::new(crate::paths::updates_dir(), program))
}

/// Con qué se trabaja (en las pruebas, otras cosas).
struct Options {
    auto: bool,
    store: Option<Store>,
    running: &'static str,
    keys: Keys,
    detect: Arc<dyn Fn() -> Support + Send + Sync>,
    connect: Connect,
    /// Cuánto se espera para recoger lo que sobra.
    settled: Duration,
}

type Connecting =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<Client, Failure>> + Send>>;
type Connect = Arc<dyn Fn() -> Connecting + Send + Sync>;

impl Updater {
    /// Arranca la de la aplicación. `auto`: lo dicen los ajustes (se puede
    /// cambiar luego, véase [`Self::sync`]). Con `allowed` a falso (la prueba
    /// de arranque) no se hace nada de nada.
    pub fn start(
        rt: &tokio::runtime::Handle,
        auto: bool,
        allowed: bool,
        waker: Waker,
    ) -> (Self, Welcome) {
        let store = current_store().filter(|_| allowed);
        let keys = Keys::built_in();
        let known = !keys.is_empty();
        let (updater, welcome) = Self::spawn(
            rt,
            Options {
                auto,
                store,
                running: env!("CARGO_PKG_VERSION"),
                keys,
                detect: Arc::new(move || {
                    let program = crate::paths::program().ok();
                    origin::detect(program.as_deref(), known)
                }),
                connect: Arc::new(|| Box::pin(Client::open(Site::current()))),
                settled: SETTLED,
            },
            waker,
        );
        *CURRENT.write().unwrap_or_else(PoisonError::into_inner) = Some(updater.clone());
        (updater, welcome)
    }

    fn spawn(rt: &tokio::runtime::Handle, options: Options, waker: Waker) -> (Self, Welcome) {
        let mut welcome = Welcome::default();
        let mut record = Record::default();
        if let Some(store) = &options.store {
            record = store.record();
            // (Si no hay nada guardado, tampoco se escribe.)
            if record != Record::default() {
                let settled = store.update(|record| {
                    let failed = outcome(record, options.running) == Outcome::Failed;
                    record.settle(options.running);
                    record.off = !options.auto;
                    let welcome = Welcome {
                        tabs: record.take_back(now()),
                        failed: failed && record.attempt.as_ref().is_some_and(|a| a.requested),
                    };
                    (welcome, record.clone())
                });
                // (Si no se ha podido escribir, las pestañas volverían a
                // abrirse cada vez: mejor ninguna.)
                if let Ok((found, settled)) = settled {
                    (welcome, record) = (found, settled);
                }
            }
        }
        let mut state = State::new(options.auto, record);
        if options.store.is_none() {
            // Sin sitio donde guardar nada, solo queda avisar.
            state.support = Some(Support::None(Obstacle::Unknown));
        }
        let shared = Arc::new(Shared {
            state: Mutex::new(state),
            wake: tokio::sync::Notify::new(),
            store: options.store.clone(),
            keys: options.keys.clone(),
            running: options.running,
        });
        if let Some(store) = options.store.clone() {
            let task = Task {
                shared: shared.clone(),
                store,
                options,
                waker,
            };
            rt.spawn(task.run());
        }
        (Self { shared }, welcome)
    }

    /// Dice cómo están las cosas: la versión nueva que haya (con el aviso
    /// activado) y el ajuste. Se llama en cada vuelta de la aplicación.
    pub fn sync(&self, newer: Option<&str>, auto: bool) {
        let mut state = self.shared.lock();
        let turned = state.auto != auto;
        if state.newer.as_deref() != newer || turned {
            // Con otra versión se empieza de cero.
            if state.newer.as_deref() != newer {
                state.newer = newer.map(str::to_string);
                state.retry_at = 0;
                state.trouble = None;
            }
            state.auto = auto;
            self.shared.wake.notify_one();
        }
        drop(state);
        if turned {
            drop(self.write(|record| record.off = !auto));
            self.shared.wake.notify_one();
        }
    }

    /// Cómo va la versión nueva. `None` si no hay nada que contar.
    pub fn status(&self) -> Option<Status> {
        self.shared.lock().status()
    }

    /// Vuelve a leer ya lo que haya escrito otra ventana, sin esperar a que
    /// toque.
    pub fn look(&self) {
        self.shared.wake.notify_one();
    }

    /// Qué puede hacer esta copia con una versión nueva. La primera vez no
    /// se sabe: se averigua en segundo plano.
    pub fn support(&self) -> Option<Support> {
        let mut state = self.shared.lock();
        if state.support.is_none() && !state.curious {
            state.curious = true;
            self.shared.wake.notify_one();
        }
        state.support.clone()
    }

    /// La versión que se ha pedido saltar, si sigue siendo la última.
    pub fn skipped(&self) -> Option<String> {
        let state = self.shared.lock();
        let version = state.newer.as_ref()?;
        (state.record.skipped == *version).then(|| version.clone())
    }

    /// El paquete listo, si lo hay, para lo que tiene que hacer el usuario.
    /// Se comprueba otra vez desde la firma: desde que se bajó ha podido
    /// pasar mucho tiempo. Si ya no vale, se dice y se vuelve a bajar.
    pub fn package(&self) -> Result<Option<PathBuf>, Failure> {
        let ready = {
            let state = self.shared.lock();
            let ready = state.newer.as_deref().and_then(|v| state.ready(v));
            let origin = state.support.as_ref().and_then(Support::origin);
            ready.map(|r| r.version.clone()).zip(origin.cloned())
        };
        let (Some((version, origin)), Some(store)) = (ready, &self.shared.store) else {
            return Ok(None);
        };
        let (keys, running) = (&self.shared.keys, self.shared.running);
        let found = exit::signed(store, &version, keys, running, &origin);
        match found {
            Ok((file, package)) if install::is_downloaded(&file, &package) => Ok(Some(file)),
            other => {
                self.change(|record| record.ready = None);
                self.download();
                Err(other.map_or_else(
                    |failure| failure,
                    |(_, package)| Failure::new(Trouble::Damaged, package.file),
                ))
            }
        }
    }

    /// «Descargar y actualizar»: la quiere, diga lo que diga el ajuste.
    pub fn download(&self) {
        let Some(version) = self.shared.lock().newer.clone() else {
            return;
        };
        // Vale lo último que se diga: si se había saltado o parado, aunque
        // fuera en otra ventana, ya no.
        let here = self.shared.lock().record.refused(&version);
        let store = self.shared.store.as_ref();
        if here || store.is_some_and(|store| store.record().refused(&version)) {
            self.offer_again();
        }
        let mut state = self.shared.lock();
        state.requested = Some(version);
        state.retry_at = 0;
        self.shared.wake.notify_one();
    }

    /// «Parar»: deja de bajarla, y ninguna ventana lo vuelve a intentar por
    /// su cuenta hasta que se abra otra vez GodRemote.
    pub fn stop(&self) {
        let version = self.shared.lock().newer.clone();
        if let Some(version) = version {
            self.change(|record| record.stopped = version.clone());
            let mut state = self.shared.lock();
            state.downloading = None;
            state.trouble = None;
        }
    }

    /// «Saltar esta versión»: no se vuelve a hablar de ella hasta que haya
    /// otra.
    pub fn skip(&self) {
        let version = self.shared.lock().newer.clone();
        if let Some(version) = version {
            self.change(|record| {
                record.skipped = version.clone();
                record.ready = None;
            });
        }
    }

    /// «Volver a ofrecerla».
    pub fn offer_again(&self) {
        self.change(|record| {
            record.skipped.clear();
            record.stopped.clear();
        });
    }

    /// Ya se ha contado que no se pudo instalar lo que se pidió: la próxima
    /// vez que se abra GodRemote no se repite (véase [`Welcome::failed`]).
    pub fn told(&self) {
        let untold = |record: &Record| {
            let attempt = record.attempt.as_ref();
            attempt.is_some_and(|a| a.requested && a.failure().is_some())
        };
        if untold(&self.shared.lock().record) {
            drop(self.write(|record| {
                if let Some(attempt) = &mut record.attempt {
                    attempt.requested = false;
                }
            }));
        }
    }

    /// Un cambio del usuario.
    fn change(&self, change: impl Fn(&mut Record)) {
        let mut state = self.write(change);
        state.unwanted = state.newer.as_ref() == Some(&state.record.skipped);
        state.requested = None;
        self.shared.wake.notify_one();
    }

    /// Cambia lo guardado. Se escribe en el acto (la ventana puede cerrarse
    /// justo después).
    fn write(&self, change: impl Fn(&mut Record)) -> MutexGuard<'_, State> {
        let written = self.shared.store.as_ref().and_then(|store| {
            store
                .update(|record| {
                    change(record);
                    record.clone()
                })
                .ok()
        });
        let mut state = self.shared.lock();
        state.changes += 1;
        match written {
            Some(record) => state.record = record,
            None => change(&mut state.record),
        }
        state
    }

    /// ¿Hay otra ventana abierta que impida instalarla ahora? (Solo pasa con
    /// el instalador de Windows.)
    pub fn blocked(&self) -> bool {
        let support = self.shared.lock().support.clone();
        support.is_some_and(|support| support.origin().is_some_and(exit::blocked))
    }

    /// La ventana se cierra: deja encargado instalar lo que haya listo, y
    /// volver a abrir GodRemote con esas pestañas si se ha pedido.
    pub fn leave(&self, reopen: Option<serde_json::Value>) {
        let Some(store) = &self.shared.store else {
            return;
        };
        let install = {
            let state = self.shared.lock();
            // (Lo que tiene que hacer el usuario no se intenta.)
            state.by_hand().is_none()
                && state
                    .newer
                    .as_deref()
                    .is_some_and(|version| state.ready(version).is_some())
        };
        exit::leave(store, Order { install, reopen });
    }
}

/// La tarea de fondo.
struct Task {
    shared: Arc<Shared>,
    store: Store,
    options: Options,
    waker: Waker,
}

/// Ejecuta algo que toca el disco fuera de los hilos de tokio.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok()
}

impl Task {
    async fn run(self) {
        // Con la ventana abierta un rato, se recoge lo que sobre.
        let tidy = {
            let (shared, store) = (self.shared.clone(), self.store.clone());
            let (settled, running) = (self.options.settled, self.options.running);
            async move {
                tokio::time::sleep(settled).await;
                let keep = shared.lock().newer.clone();
                blocking(move || clean(&store, running, keep.as_deref())).await;
            }
        };
        tokio::join!(tidy, self.watch());
    }

    async fn watch(&self) {
        // Lo que puede hacer esta copia, recién averiguado. Se apunta a la vez
        // que se decide qué toca: si no, por un instante se ofrecería bajar lo
        // que se va a bajar solo.
        let mut found = None;
        loop {
            // Lo que haya escrito otra ventana mientras tanto.
            let store = self.store.clone();
            let running = self.shared.running;
            let changes = self.shared.lock().changes;
            let read = blocking(move || {
                let installing = settle_installer(&store, running);
                (store.record(), installing)
            });
            let read = read.await;
            let (step, changed, unwanted) = {
                let mut state = self.shared.lock();
                let before = state.status();
                if let Some((record, installing)) = read {
                    if state.changes == changes {
                        state.take_in(record);
                    }
                    state.installing = installing;
                }
                if let Some(support) = found.take() {
                    state.support = Some(support);
                }
                let step = self.begin(&mut state);
                let unwanted = std::mem::take(&mut state.unwanted);
                (step, before != state.status(), unwanted)
            };
            if changed {
                (self.waker)();
            }
            if unwanted {
                let store = self.store.clone();
                blocking(move || clean_downloads(&store, None)).await;
            }
            let wait = match step {
                Step::Look => {
                    let detect = self.options.detect.clone();
                    let support = blocking(move || detect()).await;
                    found = Some(support.unwrap_or(Support::None(Obstacle::Unknown)));
                    continue;
                }
                Step::Fetch(version) => {
                    self.fetch(&version).await;
                    continue;
                }
                Step::Wait(seconds) => Duration::from_secs(seconds),
                // (Un año: hasta que cambie algo.)
                Step::Rest => Duration::from_secs(365 * 24 * 3600),
            };
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = self.shared.wake.notified() => {}
            }
        }
    }

    /// Decide qué toca. Si es bajar algo, ya se cuenta como que se está
    /// bajando.
    fn begin(&self, state: &mut State) -> Step {
        let step = state.decide(now());
        if let Step::Fetch(version) = &step {
            state.downloading = Some((version.clone(), 0, 0));
        }
        step
    }

    /// Baja una versión y apunta cómo ha ido. Se deja a medias si mientras
    /// tanto deja de hacer falta: «Parar» o «Saltar», aquí o en otra
    /// ventana, el ajuste…
    async fn fetch(&self, version: &str) {
        let result = {
            let mut work = std::pin::pin!(self.download(version));
            let mut glance = tokio::time::interval(Duration::from_secs(CLOSE_GLANCE));
            glance.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    result = &mut work => break Some(result),
                    _ = self.shared.wake.notified() => {}
                    _ = glance.tick() => {}
                }
                let store = self.store.clone();
                let changes = self.shared.lock().changes;
                let read = blocking(move || store.record()).await;
                let mut state = self.shared.lock();
                if let Some(record) = read
                    && state.changes == changes
                {
                    state.take_in(record);
                }
                if !state.wants(version) {
                    break None;
                }
            }
        };
        let mut state = self.shared.lock();
        state.downloading = None;
        state.elsewhere = matches!(result, Some(Ok(None)));
        match result {
            // Se ha parado.
            None => {}
            Some(Ok(Some(record))) => {
                state.record = record;
                state.trouble = None;
                state.retry_at = 0;
            }
            Some(Ok(None)) => state.retry_at = now() + CLOSE_GLANCE,
            Some(Err(failure)) => {
                if failure.trouble == Trouble::Missing
                    && state
                        .record
                        .publishing
                        .as_ref()
                        .is_some_and(|p| now().abs_diff(p.since) < PUBLISHING_FOR)
                {
                    state.trouble = None;
                    state.retry_at = now() + PUBLISHING_RETRY;
                } else {
                    let times = match &state.trouble {
                        Some((failed, _, times)) if failed == version => times + 1,
                        _ => 1,
                    };
                    let wait = RETRIES[(times as usize - 1).min(RETRIES.len() - 1)];
                    state.trouble = Some((version.to_string(), failure, times));
                    state.retry_at = now() + wait;
                }
            }
        }
        // (La ventana donde se ha saltado no ha podido borrar lo que se
        // estaba bajando aquí.)
        state.unwanted |= state.record.skipped == version;
        drop(state);
        (self.waker)();
    }

    /// Baja una versión, si no estaba ya, y la deja lista. `None` si la está
    /// bajando otra ventana.
    async fn download(&self, version: &str) -> Result<Option<Record>, Failure> {
        let lost = || Failure::new(Trouble::Disk, "");
        let wanted = {
            let state = self.shared.lock();
            state
                .support
                .as_ref()
                .and_then(Support::origin)
                .map(Origin::wanted)
        }
        .ok_or_else(lost)?;
        let store = self.store.clone();
        let lock = blocking(move || store.lock_downloads())
            .await
            .ok_or_else(lost)?
            .map_err(|e| Failure::io(Trouble::Disk, &e))?;
        // (Se suelta al salir de aquí, se acabe como se acabe.)
        let Some(_lock) = lock else {
            return Ok(None);
        };
        self.shared.lock().elsewhere = false;

        let folder = self.store.folder(version);
        let keys = self.options.keys.clone();
        let running = self.shared.running;
        let choose = {
            let version = version.to_string();
            move |manifest: &[u8], signature: &[u8]| {
                manifest::choose(manifest, signature, &keys, &version, running, wanted)
            }
        };
        // Puede estar ya: de otra copia de GodRemote, o de antes.
        let (known, place) = (choose.clone(), folder.clone());
        let found = blocking(move || {
            let read = |name: &str| std::fs::read(place.join(name)).ok();
            let package = known(&read(MANIFEST)?, &read(SIGNATURE)?).ok()?;
            install::is_downloaded(&place.join(&package.file), &package).then_some(package)
        });
        let package = match found.await.flatten() {
            Some(package) => package,
            None => {
                let client = (self.options.connect)().await?;
                let small = async |file: &str| {
                    let result = client.small(version, file, MAX_SIZE).await;
                    if result
                        .as_ref()
                        .is_err_and(|f| f.trouble == Trouble::Missing)
                    {
                        self.publishing(version).await;
                    }
                    result
                };
                // De lo que diga el primero no se hace caso hasta tener la
                // firma.
                let manifest = small(MANIFEST).await?;
                let signature = small(SIGNATURE).await?;
                let package = choose(&manifest, &signature)?;
                self.package(&client, version, &package, folder.clone())
                    .await?;
                // Lo que lo describe, lo último: con ello, el paquete está.
                let place = folder.clone();
                blocking(move || {
                    crate::paths::write_private(&place.join(MANIFEST), &manifest)?;
                    std::fs::write(place.join(SIGNATURE), &signature)
                })
                .await
                .ok_or_else(lost)?
                .map_err(|e| Failure::io(Trouble::Disk, &e))?;
                package
            }
        };

        let ready = Ready {
            version: version.to_string(),
            file: package.file,
            requested: self.shared.lock().is_requested(version),
        };
        let store = self.store.clone();
        blocking(move || {
            store.update(|record| {
                // (Mientras se bajaba se ha podido saltar en otra ventana.)
                if record.skipped != ready.version {
                    record.ready = Some(ready);
                }
                record.publishing = None;
                record.clone()
            })
        })
        .await
        .ok_or_else(lost)?
        .map(Some)
        .map_err(|e| Failure::io(Trouble::Disk, &e))
    }

    /// Baja el paquete a su carpeta. Mientras llega se llama de otra manera.
    async fn package(
        &self,
        client: &Client,
        version: &str,
        package: &Package,
        folder: PathBuf,
    ) -> Result<(), Failure> {
        let disk = |e: std::io::Error| Failure::io(Trouble::Disk, &e);
        tokio::fs::create_dir_all(&folder).await.map_err(disk)?;
        let part = Partial(folder.join(format!("{}.part", package.file)));
        let told = Mutex::new(None::<Instant>);
        let progress = |done: u64| {
            {
                let mut told = told.lock().unwrap_or_else(PoisonError::into_inner);
                if told.is_some_and(|at| at.elapsed() < PROGRESS) {
                    return;
                }
                *told = Some(Instant::now());
            }
            if let Some((_, so_far, total)) = &mut self.shared.lock().downloading {
                (*so_far, *total) = (done, package.size);
            }
            (self.waker)();
        };
        progress(0);
        client.package(version, package, &part.0, progress).await?;
        tokio::fs::rename(&part.0, folder.join(&package.file))
            .await
            .map_err(disk)
    }

    /// Apunta que esa versión existe pero aún no tiene sus paquetes, y desde
    /// cuándo se sabe.
    async fn publishing(&self, version: &str) {
        let (store, version) = (self.store.clone(), version.to_string());
        let record = blocking(move || {
            store.update(|record| {
                if record
                    .publishing
                    .as_ref()
                    .is_none_or(|p| p.version != version)
                {
                    record.publishing = Some(Publishing {
                        version,
                        since: now(),
                    });
                }
                record.clone()
            })
        });
        if let Some(Ok(record)) = record.await {
            self.shared.lock().record = record;
        }
    }
}

/// Un fichero a medias: se borra solo si no se le ha cambiado el nombre.
struct Partial(PathBuf);

impl Drop for Partial {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Con `running` en marcha hace un rato, borra la versión de antes, que ya no
/// hace falta, y lo bajado que no quiera nadie.
fn clean(store: &Store, running: &str, keep: Option<&str>) {
    // (Quien nunca se ha actualizado así no tiene ni la carpeta.)
    if !store.exists() {
        return;
    }
    if let Ok(Some(_held)) = store.lock_program() {
        // Si entretanto se ha instalado otra, esta ventana no sabe si aquella
        // arranca: la de antes la recogerá ella.
        let installed = store.record().installed;
        if installed.is_empty() || installed == running {
            install::tidy(store.program());
        }
    }
    clean_downloads(store, keep);
}

fn clean_downloads(store: &Store, keep: Option<&str>) {
    // (Otra ventana puede estar haciendo lo mismo, que es un instante. Si lo
    // que hace es bajar algo, ya lo recogerá ella.)
    let turn = wait_for(Duration::from_secs(1), || store.lock_downloads());
    if let Ok(Some(_held)) = turn {
        store.clean(keep);
    }
}

/// Si el último intento lo siguió el instalador de Windows y esta versión
/// sigue siendo la de antes, averigua qué pasó. Devuelve si aún está en
/// marcha.
fn settle_installer(store: &Store, running: &str) -> bool {
    let record = store.record();
    let Some(attempt) = record.attempt.as_ref().filter(|attempt| {
        attempt.installer
            && attempt.trouble.is_empty()
            && outcome(&record, running) == Outcome::Failed
    }) else {
        return false;
    };
    let log = install::read_installer_log(&store.log());
    if log.as_ref().is_none_or(|log| !log.finished) && now().abs_diff(attempt.at) < INSTALLER_FOR {
        return true;
    }
    let message = log.map(|log| log.message).unwrap_or_default();
    let _ = store.update(|record| {
        if let Some(attempt) = &mut record.attempt {
            attempt.fail(&Failure::new(Trouble::Installer, message));
        }
    });
    false
}

#[cfg(test)]
mod tests;
