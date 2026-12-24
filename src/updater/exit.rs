//! Al cerrarse la ventana: instalar lo que haya listo y, si se ha pedido,
//! volver a abrir GodRemote.
//!
//! La ventana deja escrito el encargo al cerrarse ([`leave`]) y lo cumple
//! ([`finish`]) `main`, cuando ya no queda nada de ella: ni conexiones, ni
//! terminales, ni hilos. En Windows puede hacerlo otro proceso, el que
//! relanzó la ventana porque no pudo abrir la suya con el primer motor de
//! dibujo: mientras siga vivo, el ejecutable está en uso.
//!
//! No se vuelve a confiar en nada de lo que se comprobó al bajarla: se
//! empieza otra vez por la firma.

use std::path::PathBuf;
use std::time::Duration;

use super::install::{self, Done, Job};
use super::manifest::{self, Keys, MANIFEST, Package, SIGNATURE};
use super::origin::{Origin, Support, detect};
use super::store::{Attempt, Back, Exit, MAX_ATTEMPTS, Ready, Store, now, wait_for};
use super::trouble::{Failure, Trouble};
use crate::update_check::is_newer;

/// Lo que se espera, con la ventana ya cerrada, a que otra acabe de cambiar
/// el programa.
const TURN: Duration = Duration::from_secs(10);

/// Lo que quiere la ventana que se cierra.
#[derive(Debug, Clone, Default)]
pub struct Order {
    /// Instalar lo que haya listo.
    pub install: bool,
    /// Volver a abrir GodRemote, con estas pestañas.
    pub reopen: Option<serde_json::Value>,
}

/// Cómo ha acabado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// No había nada que hacer.
    Nothing,
    /// Había algo listo, pero no era el momento: se queda para la próxima.
    Postponed,
    /// La versión nueva está en su sitio.
    Installed,
    /// Se está encargando el instalador de Windows.
    HandedOver,
    /// No se ha podido, y todo sigue como estaba.
    Failed,
}

/// Deja encargado lo que hay que hacer cuando acabe este proceso.
pub fn leave(store: &Store, order: Order) {
    let pid = std::process::id();
    let wanted = order.install || order.reopen.is_some();
    // (Casi siempre no hay nada que encargar, y entonces no se escribe.)
    if !wanted && store.record().exit.is_none_or(|exit| exit.pid != pid) {
        return;
    }
    let result = store.update(|record| {
        record.exit = wanted.then_some(Exit {
            pid,
            install: order.install,
            reopen: order.reopen.is_some(),
        });
        if let Some(tabs) = order.reopen {
            record.back = Some(Back { at: now(), tabs });
        }
    });
    if let Err(error) = result {
        eprintln!("No se pudo apuntar la actualización: {error}");
    }
}

/// Cumple el encargo de la ventana que tenía el proceso `pid`, que ya ha
/// terminado (o es este mismo, que ya la ha cerrado).
pub fn finish(pid: u32) -> End {
    let Some(store) = super::current_store() else {
        return End::Nothing;
    };
    // (Lo normal: no hay nada. Se sale sin escribir en el disco.)
    if store.record().exit.is_none_or(|exit| exit.pid != pid) {
        return End::Nothing;
    }
    if shutting_down() {
        // No se empieza nada que pueda quedar a medias, ni se abre nada.
        let _ = store.update(|record| record.exit = None);
        return End::Postponed;
    }
    let keys = Keys::built_in();
    // El ajuste, del disco: ha podido apagarse en otra ventana, y esta no se
    // entera mientras está abierta.
    let settings = crate::theme::Settings::load(&crate::paths::settings_file());
    let place = Place {
        support: &detect(Some(store.program()), !keys.is_empty()),
        store: &store,
        keys: &keys,
        running: env!("CARGO_PKG_VERSION"),
        auto: settings.check_updates && settings.install_updates,
        blocked: &blocked,
    };
    place.finish(pid)
}

/// ¿Hay que dejarlo para otro momento? El instalador no puede cambiar un
/// programa abierto: lo hará la última ventana que se cierre. (Un ejecutable
/// suelto sí se puede cambiar: las demás siguen con el suyo.)
pub fn blocked(origin: &Origin) -> bool {
    *origin == Origin::Installer && crate::running::others()
}

/// ¿Se está apagando Windows?
#[cfg(windows)]
fn shutting_down() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    // SAFETY: solo lee un dato del sistema.
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

#[cfg(not(windows))]
fn shutting_down() -> bool {
    false
}

/// Lo que hace falta saber para instalar (aparte, para probarlo).
pub struct Place<'a> {
    pub store: &'a Store,
    pub support: &'a Support,
    pub keys: &'a Keys,
    pub running: &'a str,
    /// El ajuste: instalar lo que nadie ha pedido.
    pub auto: bool,
    /// ¿Hay que dejarlo para otro momento?
    pub blocked: &'a dyn Fn(&Origin) -> bool,
}

impl Place<'_> {
    pub fn finish(&self, pid: u32) -> End {
        // El encargo se recoge una sola vez.
        let order = self
            .store
            .update(|record| record.exit.take_if(|exit| exit.pid == pid));
        let Ok(Some(order)) = order else {
            return End::Nothing;
        };
        let origin = match self.support {
            Support::Full(origin) => Some(origin),
            _ => None,
        };
        let installs = origin.filter(|origin| order.install && !(self.blocked)(origin));
        // Desde antes de empezar hasta que se ha visto arrancar la nueva, que
        // otra ventana no recoja lo que se deja al lado del programa: es lo
        // que hay para volver atrás.
        let turn = installs.map(|_| wait_for(TURN, || self.store.lock_program()));
        let (end, change) = match installs {
            None if order.install && origin.is_some() => (End::Postponed, None),
            None => (End::Nothing, None),
            // (Hay otra cambiándolo, y no acaba.)
            Some(_) if matches!(turn, Some(Ok(None))) => (End::Postponed, None),
            Some(origin) => self.install(origin, order.reopen),
        };
        // El instalador vuelve a abrir GodRemote él mismo.
        if order.reopen && end != End::HandedOver {
            self.open_again(origin, change);
        }
        drop(turn);
        end
    }

    /// Instala lo que haya listo. Si lo cambia aquí, dice qué ha cambiado.
    fn install(&self, origin: &Origin, reopen: bool) -> (End, Option<Change>) {
        // Lo listo se coge antes de empezar (así no lo instalan dos ventanas
        // que se cierren a la vez) y el intento se cuenta también antes: si
        // algo lo corta, la próxima vez se sabe que lo hubo.
        let taken = self.store.update(|record| {
            let asked = reopen || record.ready.as_ref().is_some_and(|r| r.requested);
            if !asked && (!self.auto || record.off) {
                return None;
            }
            // (Lo que se ha saltado no se instala, tampoco si otra ventana
            // acabó de bajarlo después.)
            let ready = record.ready.take().filter(|ready| {
                is_newer(&ready.version, self.running) && ready.version != record.skipped
            })?;
            let before = record
                .attempt
                .take()
                .filter(|attempt| attempt.version == ready.version)
                .map_or(0, |attempt| attempt.automatic);
            let attempt = Attempt {
                version: ready.version.clone(),
                from: self.running.to_string(),
                automatic: before + u32::from(!asked),
                requested: asked,
                at: now(),
                installer: *origin == Origin::Installer,
                ..Attempt::default()
            };
            record.attempt = Some(attempt.clone());
            Some((ready, attempt))
        });
        let Ok(Some((ready, attempt))) = taken else {
            return (End::Nothing, None);
        };
        match self.try_install(origin, &ready, reopen) {
            Ok(Done::HandedOver) => (End::HandedOver, None),
            Ok(Done::Replaced(aside)) => {
                self.note(|record| record.installed = ready.version.clone());
                (End::Installed, Some(Change { aside, attempt }))
            }
            Err(failure) => {
                self.failed(attempt, &failure);
                (End::Failed, None)
            }
        }
    }

    fn try_install(&self, origin: &Origin, ready: &Ready, reopen: bool) -> Result<Done, Failure> {
        let version = &ready.version;
        let (file, package) = signed(self.store, version, self.keys, self.running, origin)?;
        install::install(&Job {
            origin,
            program: self.store.program(),
            version,
            file: &file,
            package: &package,
            reopen,
            log: &self.store.log(),
        })
    }

    /// Vuelve a abrir GodRemote. Si es el que se acaba de poner y no se puede
    /// abrir, o se cierra nada más abrirse, vuelve el de antes.
    fn open_again(&self, origin: Option<&Origin>, change: Option<Change>) {
        let program = self.store.program();
        let open = || {
            install::open_again(origin, program)
                .inspect_err(|e| eprintln!("No se pudo volver a abrir GodRemote: {e}"))
        };
        // (El nuevo las coge al arrancar: si hay que volver atrás, son para
        // el de antes.)
        let back = self.store.record().back;
        let child = open();
        let Some(mut change) = change else {
            return;
        };
        let failure = match child.map(|mut child| install::stays_open(&mut child)) {
            Ok(Ok(())) => return,
            Ok(Err(status)) => Failure::new(Trouble::Crashed, status),
            Err(error) => Failure::new(Trouble::Program, error.to_string()),
        };
        match install::go_back(program, &change.aside) {
            Ok(()) => {
                // Con esta no se vuelve a probar si no se pide.
                change.attempt.automatic = MAX_ATTEMPTS;
                self.failed(change.attempt, &failure);
                self.note(|record| record.back = back);
                let _ = open();
            }
            Err(error) => eprintln!("No se pudo volver a la versión de antes: {error}"),
        }
    }

    fn failed(&self, mut attempt: Attempt, failure: &Failure) {
        eprintln!("No se pudo instalar la versión nueva: {failure}");
        attempt.fail(failure);
        self.note(|record| {
            record.installed.clear();
            record.attempt = Some(attempt);
        });
    }

    fn note(&self, change: impl FnOnce(&mut super::store::Record)) {
        if let Err(error) = self.store.update(change) {
            eprintln!("No se pudo apuntar cómo ha ido la actualización: {error}");
        }
    }
}

/// Dónde está el paquete bajado de esa versión y lo que dice de él la firma,
/// que se comprueba otra vez. (Que lo que hay ahí sea eso lo mira quien lo
/// va a usar.)
pub fn signed(
    store: &Store,
    version: &str,
    keys: &Keys,
    running: &str,
    origin: &Origin,
) -> Result<(PathBuf, Package), Failure> {
    let folder = store.folder(version);
    let read = |name: &str| {
        std::fs::read(folder.join(name))
            .map_err(|e| Failure::new(Trouble::Damaged, format!("{name}: {e}")))
    };
    let (manifest, signature) = (read(MANIFEST)?, read(SIGNATURE)?);
    let wanted = origin.wanted();
    let package = manifest::choose(&manifest, &signature, keys, version, running, wanted)?;
    Ok((folder.join(&package.file), package))
}

/// Un programa cambiado por otro.
struct Change {
    /// Dónde está el de antes.
    aside: PathBuf,
    attempt: Attempt,
}

#[cfg(test)]
mod tests;
