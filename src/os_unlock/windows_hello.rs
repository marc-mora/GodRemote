//! Windows (experimental: solo se ha compilado, no se ha visto funcionar).
//!
//! - **Verificación**: Windows Hello (huella, cara o PIN) con
//!   `Windows.Security.Credentials.UI.UserConsentVerifier`. Para una
//!   aplicación de escritorio se usa `IUserConsentVerifierInterop`, que ata
//!   el diálogo a la ventana de GodRemote; si no se encuentra la ventana, la
//!   llamada normal.
//! - **El secreto**: cifrado con DPAPI (`CryptProtectData`, ligado a la
//!   cuenta de Windows del usuario) en `vault-unlock.dpapi`, junto al baúl.
//!
//! Qué protege cada cosa: Hello aquí es solo una puerta de la aplicación;
//! el secreto lo protege la cuenta de Windows, y cualquier programa que se
//! ejecute con esa cuenta podría descifrarlo sin pasar por Hello.

use std::path::{Path, PathBuf};

use ::windows::Security::Credentials::UI::{
    UserConsentVerificationResult, UserConsentVerifier, UserConsentVerifierAvailability,
};
use ::windows::Win32::Foundation::HWND;
use ::windows::Win32::System::WinRT::IUserConsentVerifierInterop;
use ::windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use ::windows::core::HSTRING;
use windows_future::IAsyncOperation;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use zeroize::Zeroizing;

use super::{Keystore, LoadError};
use crate::i18n::tr;
use crate::trf;

/// Nombre del fichero, junto al baúl, con la contraseña cifrada con DPAPI.
const FILE: &str = "vault-unlock.dpapi";
/// Tamaño máximo de ese fichero (una contraseña cifrada ocupa poco).
const MAX_FILE: u64 = 64 * 1024;

/// La contraseña maestra de un baúl, cifrada con DPAPI y tras Windows Hello.
pub struct Hello {
    file: PathBuf,
    /// «Entropía» adicional de DPAPI: ata el cifrado a GodRemote y a este
    /// baúl (otro programa tendría que conocerla para descifrarlo).
    entropy: Vec<u8>,
}

impl Hello {
    pub fn new(vault: &Path) -> Self {
        let mut entropy = b"godremote-desbloqueo-v1\0".to_vec();
        entropy.extend(vault.display().to_string().as_bytes());
        Self {
            file: vault.with_file_name(FILE),
            entropy,
        }
    }
}

fn windows_error(e: ::windows::core::Error) -> String {
    trf!("error de Windows: {e}", e = e.message())
}

/// Si Windows Hello está listo para verificar al usuario.
fn availability() -> Result<(), String> {
    let available = UserConsentVerifier::CheckAvailabilityAsync()
        .and_then(|operation| operation.join())
        .map_err(windows_error)?;
    match available {
        UserConsentVerifierAvailability::Available => Ok(()),
        UserConsentVerifierAvailability::DeviceNotPresent => {
            Err(tr("este equipo no tiene lector de huella, cámara ni PIN de Windows Hello").into())
        }
        UserConsentVerifierAvailability::NotConfiguredForUser => {
            Err(tr("Windows Hello no está configurado en tu cuenta").into())
        }
        UserConsentVerifierAvailability::DisabledByPolicy => {
            Err(tr("una directiva del equipo desactiva Windows Hello").into())
        }
        UserConsentVerifierAvailability::DeviceBusy => {
            Err(tr("Windows Hello está ocupado; inténtalo de nuevo").into())
        }
        _ => Err(tr("Windows Hello no está disponible").into()),
    }
}

/// La ventana de GodRemote, si es la que está delante.
fn own_window() -> Option<HWND> {
    // SAFETY: llamadas sin punteros salvo `pid`, que vive en esta pila.
    unsafe {
        let window = GetForegroundWindow();
        if window.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, Some(&mut pid));
        (pid == std::process::id()).then_some(window)
    }
}

/// Pide a Windows Hello que verifique al usuario.
fn verify(reason: &str) -> Result<(), LoadError> {
    let message = HSTRING::from(format!("GodRemote: {reason}"));
    let failed = |e| LoadError::Failed(windows_error(e));
    let operation: IAsyncOperation<UserConsentVerificationResult> = match own_window() {
        Some(window) => {
            let interop =
                ::windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()
                    .map_err(failed)?;
            // SAFETY: `window` es una ventana de este proceso y el tipo
            // pedido es el que devuelve esta llamada.
            unsafe { interop.RequestVerificationForWindowAsync(window, &message) }
                .map_err(failed)?
        }
        None => UserConsentVerifier::RequestVerificationAsync(&message).map_err(failed)?,
    };
    match operation.join().map_err(failed)? {
        UserConsentVerificationResult::Verified => Ok(()),
        UserConsentVerificationResult::Canceled => Err(LoadError::Cancelled),
        UserConsentVerificationResult::RetriesExhausted => Err(LoadError::Failed(
            tr("Windows Hello no te ha reconocido tras varios intentos").into(),
        )),
        _ => Err(LoadError::Failed(availability().err().unwrap_or_else(
            || tr("Windows Hello no ha podido verificarte").into(),
        ))),
    }
}

fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    }
}

/// Lo que devuelve DPAPI: se copia y se libera (borrándolo antes si era el
/// secreto en claro).
///
/// SAFETY: `out` debe venir de `CryptProtectData`/`CryptUnprotectData`.
unsafe fn take(out: CRYPT_INTEGER_BLOB, wipe: bool) -> Zeroizing<Vec<u8>> {
    if out.pbData.is_null() {
        return Zeroizing::new(vec![]);
    }
    let len = out.cbData as usize;
    // SAFETY: DPAPI deja `cbData` bytes en `pbData`, reservados con
    // `LocalAlloc`; se liberan con `LocalFree`.
    unsafe {
        let data = Zeroizing::new(std::slice::from_raw_parts(out.pbData, len).to_vec());
        if wipe {
            std::ptr::write_bytes(out.pbData, 0, len);
        }
        LocalFree(out.pbData.cast());
        data
    }
}

impl Hello {
    fn protect(&self, secret: &[u8]) -> Result<Vec<u8>, String> {
        let input = blob(secret);
        let entropy = blob(&self.entropy);
        let mut out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        // SAFETY: los bloques de entrada apuntan a datos vivos durante la
        // llamada; la salida la libera `take`.
        let ok = unsafe {
            CryptProtectData(
                &input,
                std::ptr::null(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(trf!(
                "DPAPI no ha podido cifrarla: {e}",
                e = std::io::Error::last_os_error()
            ));
        }
        // SAFETY: `out` viene de `CryptProtectData`.
        Ok(unsafe { take(out, false) }.to_vec())
    }

    fn unprotect(&self, data: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        let input = blob(data);
        let entropy = blob(&self.entropy);
        let mut out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        // SAFETY: como en `protect`.
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(trf!(
                "DPAPI no ha podido descifrarla (¿otra cuenta de Windows?): {e}",
                e = std::io::Error::last_os_error()
            ));
        }
        // SAFETY: `out` viene de `CryptUnprotectData` y es el secreto.
        Ok(unsafe { take(out, true) })
    }

    fn read_file(&self) -> Result<Option<Vec<u8>>, String> {
        use std::io::Read;
        let file = match std::fs::File::open(&self.file) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", self.file.display())),
        };
        let mut data = vec![];
        file.take(MAX_FILE)
            .read_to_end(&mut data)
            .map_err(|e| format!("{}: {e}", self.file.display()))?;
        Ok(Some(data))
    }
}

impl Keystore for Hello {
    fn probe(&self) -> Result<(), String> {
        availability()
    }

    fn save(&self, secret: &str) -> Result<(), String> {
        let sealed = self.protect(secret.as_bytes())?;
        crate::paths::write_private(&self.file, &sealed)
            .map_err(|e| format!("{}: {e}", self.file.display()))
    }

    fn load(&self, reason: &str) -> Result<Option<Zeroizing<String>>, LoadError> {
        // Sin nada guardado no se molesta al usuario con Hello.
        let Some(sealed) = self.read_file().map_err(LoadError::Failed)? else {
            return Ok(None);
        };
        verify(reason)?;
        let plain = self.unprotect(&sealed).map_err(LoadError::Failed)?;
        let text = std::str::from_utf8(&plain)
            .map_err(|_| LoadError::Failed(tr("lo guardado no es texto").into()))?;
        Ok((!text.is_empty()).then(|| Zeroizing::new(text.to_string())))
    }

    fn delete(&self) -> Result<(), String> {
        match std::fs::remove_file(&self.file) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("{}: {e}", self.file.display())),
        }
    }
}
