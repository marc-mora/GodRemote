//! La señal de que GodRemote está abierto, para el instalador de Windows.
//!
//! El instalador no puede cambiar un ejecutable que está en marcha, y no
//! debe cerrarlo él: cortaría las sesiones. Así que cada ventana mantiene
//! abierto un mutex con nombre (`AppMutex` en
//! `empaquetado/windows/instalador.iss`): mientras exista, el instalador
//! pide que se cierre GodRemote. El sistema lo borra con el último proceso
//! que lo tenga, también si se cierra de mala manera.
//!
//! El actualizador lo usa al revés: suelta el suyo y, si el mutex sigue
//! existiendo, hay otra ventana abierta y no toca nada.
//!
//! En los demás sistemas no hace falta, y aquí no hay nada.

/// Con qué identificador se instala esta edición
/// (`empaquetado/empaquetar.sh`).
pub const IDENTIFIER: &str = if crate::HAS_EMBEDDED_RDP {
    "godremote"
} else {
    "godremote-reforzado"
};

/// Cómo se llama el mutex, que es también el `AppId` del instalador.
pub fn name() -> String {
    format!("GodRemote.{IDENTIFIER}")
}

/// Mientras exista, el instalador sabe que hay una ventana abierta.
pub struct Announcement(());

/// Lo dice. Se llama al abrir la ventana, y se deja de decir al soltar lo
/// que devuelve.
pub fn announce() -> Announcement {
    platform::hold();
    Announcement(())
}

impl Drop for Announcement {
    fn drop(&mut self) {
        platform::release();
    }
}

/// ¿Hay otra ventana de GodRemote abierta? Vale con la de este proceso
/// abierta o ya cerrada. (Fuera de Windows no se sabe, ni hace falta: siempre
/// dice que no.)
pub fn others() -> bool {
    platform::others()
}

#[cfg(windows)]
mod platform {
    use std::sync::{Mutex, PoisonError};

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE,
    };

    /// El nuestro, abierto (como número: un `HANDLE` no se puede compartir
    /// entre hilos tal cual). Cero si no hay.
    static HELD: Mutex<isize> = Mutex::new(0);

    fn wide_name() -> Vec<u16> {
        super::name().encode_utf16().chain(Some(0)).collect()
    }

    fn open() -> isize {
        let name = wide_name();
        // SAFETY: el nombre acaba en nulo y vive durante la llamada. No se
        // pide ser su dueño: lo que cuenta es que exista.
        unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) as isize }
    }

    fn close(handle: isize) {
        if handle != 0 {
            // SAFETY: lo abrió `open` y se cierra una sola vez.
            unsafe { CloseHandle(handle as HANDLE) };
        }
    }

    pub fn hold() {
        let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        if *held == 0 {
            *held = open();
        }
    }

    pub fn release() {
        let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        close(std::mem::take(&mut *held));
    }

    pub fn others() -> bool {
        // Se suelta el nuestro un momento: si sigue existiendo, es de otro.
        let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        let ours = std::mem::take(&mut *held);
        close(ours);
        let name = wide_name();
        // SAFETY: como en `open`; si devuelve algo, se cierra aquí mismo.
        let found = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr()) as isize };
        close(found);
        if ours != 0 {
            *held = open();
        }
        found != 0
    }
}

#[cfg(not(windows))]
mod platform {
    pub fn hold() {}

    pub fn release() {}

    pub fn others() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_the_name_the_installer_looks_for() {
        // `AppMutex=GodRemote.{#Identificador}` en el instalador.
        assert!(name().starts_with("GodRemote.godremote"));
    }

    /// (Con una sola ventana, la de esta prueba. Si en el equipo hay un
    /// GodRemote abierto de verdad, cuenta como otra: por eso solo se mira
    /// que con la nuestra no cambie nada.)
    #[test]
    fn our_own_window_does_not_count() {
        let before = others();
        {
            let _open = announce();
            assert_eq!(others(), before);
            assert_eq!(others(), before, "y la nuestra sigue puesta");
        }
        assert_eq!(others(), before);
    }
}
