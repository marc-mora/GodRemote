//! macOS (experimental: solo se ha compilado, no se ha visto funcionar).
//!
//! - **Verificación**: Touch ID o la contraseña del Mac con
//!   `LocalAuthentication` (`LAContext.evaluatePolicy`, política
//!   «propietario del dispositivo»). Es una puerta de la aplicación.
//! - **El secreto**: en el llavero del usuario (contraseña genérica del
//!   servicio «GodRemote»). No se usa el llavero de protección de datos ni
//!   un control de acceso biométrico: los dos exigen una aplicación firmada
//!   con identidad de desarrollador, y GodRemote solo lleva firma «ad hoc».
//!   Por eso mismo el llavero ata la entrada a la firma de cada compilación
//!   y puede volver a pedir permiso tras cada actualización.

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LAContext, LAError, LAPolicy};
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use zeroize::Zeroizing;

use super::{Keystore, LoadError};
use crate::i18n::tr;
use crate::trf;

/// Servicio de las entradas del llavero.
const SERVICE: &str = "GodRemote";
/// `errSecItemNotFound`: no hay ninguna entrada así.
const NOT_FOUND: i32 = -25300;
/// Lo que se espera como mucho a que el usuario conteste a Touch ID.
const VERIFY_TIMEOUT: Duration = Duration::from_secs(300);

/// La contraseña maestra de un baúl en el llavero, tras Touch ID.
pub struct Keychain {
    /// Ruta del baúl: distingue los de varios perfiles (`GODREMOTE_HOME`).
    account: String,
}

impl Keychain {
    pub fn new(vault: &Path) -> Self {
        Self {
            account: vault.display().to_string(),
        }
    }
}

/// Lo que dice un error de LocalAuthentication.
fn describe(error: &NSError) -> String {
    error.localizedDescription().to_string()
}

/// Política: Touch ID o, si no lo hay, la contraseña del Mac.
const POLICY: LAPolicy = LAPolicy::DeviceOwnerAuthentication;

/// Si el Mac puede verificar al usuario.
fn availability() -> Result<(), String> {
    // SAFETY: un contexto nuevo, usado solo aquí.
    unsafe {
        let context = LAContext::new();
        context
            .canEvaluatePolicy_error(POLICY)
            .map_err(|error| trf!("macOS no puede verificarte: {e}", e = describe(&error)))
    }
}

/// Pide al Mac que verifique al usuario (Touch ID o su contraseña).
fn verify(reason: &str) -> Result<(), LoadError> {
    availability().map_err(LoadError::Failed)?;
    let (tx, rx) = mpsc::channel::<(bool, isize, String)>();
    let reply = RcBlock::new(move |ok: Bool, error: *mut NSError| {
        // SAFETY: si no es nulo, `error` es un NSError válido mientras dura
        // la llamada.
        let (code, text) = match unsafe { error.as_ref() } {
            Some(error) => (error.code(), describe(error)),
            None => (0, String::new()),
        };
        let _ = tx.send((ok.as_bool(), code, text));
    });
    let reason = NSString::from_str(reason);
    // SAFETY: el bloque solo envía por un canal (se puede llamar desde
    // cualquier hilo) y el contexto vive hasta que contesta o se invalida.
    let context = unsafe { LAContext::new() };
    unsafe { context.evaluatePolicy_localizedReason_reply(POLICY, &reason, &reply) };
    let answer = rx.recv_timeout(VERIFY_TIMEOUT);
    match answer {
        Ok((true, _, _)) => Ok(()),
        Ok((false, code, text)) => {
            let cancelled = [
                LAError::UserCancel,
                LAError::SystemCancel,
                LAError::AppCancel,
                LAError::UserFallback,
            ]
            .iter()
            .any(|known| known.0 == code);
            if cancelled {
                Err(LoadError::Cancelled)
            } else if code == LAError::AuthenticationFailed.0 {
                Err(LoadError::Failed(
                    tr("macOS no ha podido verificar que eres tú").into(),
                ))
            } else {
                Err(LoadError::Failed(text))
            }
        }
        Err(_) => {
            // SAFETY: invalidar termina la evaluación pendiente.
            unsafe { context.invalidate() };
            Err(LoadError::Cancelled)
        }
    }
}

impl Keystore for Keychain {
    fn probe(&self) -> Result<(), String> {
        availability()
    }

    fn save(&self, secret: &str) -> Result<(), String> {
        set_generic_password(SERVICE, &self.account, secret.as_bytes())
            .map_err(|e| trf!("el llavero no la ha guardado: {e}", e))
    }

    fn load(&self, reason: &str) -> Result<Option<Zeroizing<String>>, LoadError> {
        verify(reason)?;
        match get_generic_password(SERVICE, &self.account) {
            Ok(bytes) => {
                let bytes = Zeroizing::new(bytes);
                let text = std::str::from_utf8(&bytes)
                    .map_err(|_| LoadError::Failed(tr("lo guardado no es texto").into()))?;
                Ok((!text.is_empty()).then(|| Zeroizing::new(text.to_string())))
            }
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(LoadError::Failed(trf!("el llavero no la devuelve: {e}", e))),
        }
    }

    fn delete(&self) -> Result<(), String> {
        match delete_generic_password(SERVICE, &self.account) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == NOT_FOUND => Ok(()),
            Err(e) => Err(trf!("el llavero no la ha borrado: {e}", e)),
        }
    }
}
