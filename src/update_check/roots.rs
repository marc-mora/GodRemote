//! Autoridades con las que se comprueba el certificado de github.com: las
//! de Mozilla (`webpki-roots`, las de siempre) más las del sistema.
//!
//! Las del sistema hacen falta tras un proxy de empresa que inspecciona
//! HTTPS (Netskope, Zscaler…): presenta certificados firmados por una
//! autoridad propia que la empresa instala en los equipos, y que no está
//! entre las de Mozilla. Se usan para la consulta y para bajar las versiones
//! nuevas, y en ninguna de las dos hay que fiarse de ellas: la respuesta a
//! la consulta es un número de versión (lo peor que puede hacer una
//! autoridad falsa es anunciar una que no existe), y lo que se baja no se
//! instala sin la firma de quien publica GodRemote
//! (`crate::updater::manifest`), que no depende de quién haya por el medio.
//!
//! - Windows: el almacén «ROOT» del usuario (`rustls-native-certs`, que
//!   incluye las del equipo) y, por si acaso, el del equipo leído aparte
//!   (donde suelen instalarse las de empresa por directiva de grupo).
//! - macOS: el llavero (autoridades de confianza del usuario y del sistema).
//! - Linux: las de la distribución (`/etc/ssl/certs`…). `SSL_CERT_FILE` y
//!   `SSL_CERT_DIR`, si están, sustituyen al almacén en todos los sistemas
//!   (lo usa la prueba con un servidor TLS propio).

use tokio_rustls::rustls;
use tokio_rustls::rustls::RootCertStore;
use tokio_rustls::rustls::pki_types::CertificateDer;

use super::{Failed, Reason};
use crate::trf;

/// Las autoridades de Mozilla más las del sistema, y cuántas del sistema
/// se han podido añadir.
pub(super) fn load() -> (RootCertStore, usize) {
    let mut roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    // Lo que no se pueda leer (un almacén que falta, un certificado roto)
    // se salta: siempre quedan las de Mozilla.
    #[allow(unused_mut)]
    let mut system: Vec<CertificateDer<'static>> = rustls_native_certs::load_native_certs().certs;
    #[cfg(windows)]
    system.extend(machine_store());
    let (added, _ignored) = roots.add_parsable_certificates(system);
    (roots, added)
}

/// El almacén «ROOT» del equipo (LocalMachine), que `rustls-native-certs`
/// no abre por separado.
#[cfg(windows)]
fn machine_store() -> Vec<CertificateDer<'static>> {
    use windows_sys::Win32::Security::Cryptography::{
        CERT_CONTEXT, CERT_STORE_OPEN_EXISTING_FLAG, CERT_STORE_PROV_SYSTEM_W,
        CERT_STORE_READONLY_FLAG, CERT_SYSTEM_STORE_LOCAL_MACHINE, CertCloseStore,
        CertEnumCertificatesInStore, CertOpenStore,
    };
    let name: Vec<u16> = "ROOT\0".encode_utf16().collect();
    let mut certs = Vec::new();
    // SAFETY: `name` vive hasta el final; cada contexto que devuelve
    // CertEnumCertificatesInStore es válido hasta pasarlo a la llamada
    // siguiente (que lo libera), y sus bytes se copian antes; el almacén se
    // cierra al terminar.
    unsafe {
        let store = CertOpenStore(
            CERT_STORE_PROV_SYSTEM_W,
            0,
            0,
            CERT_SYSTEM_STORE_LOCAL_MACHINE
                | CERT_STORE_READONLY_FLAG
                | CERT_STORE_OPEN_EXISTING_FLAG,
            name.as_ptr().cast(),
        );
        if store.is_null() {
            return certs;
        }
        let mut context: *const CERT_CONTEXT = std::ptr::null();
        loop {
            context = CertEnumCertificatesInStore(store, context);
            if context.is_null() {
                break;
            }
            let cert = &*context;
            if !cert.pbCertEncoded.is_null() && cert.cbCertEncoded > 0 {
                let der =
                    std::slice::from_raw_parts(cert.pbCertEncoded, cert.cbCertEncoded as usize);
                certs.push(CertificateDer::from(der.to_vec()));
            }
        }
        CertCloseStore(store, 0);
    }
    certs
}

/// El fallo de la negociación TLS, con su motivo. `system`: cuántas
/// autoridades del sistema se usaron (para el detalle).
pub(super) fn failure(error: &std::io::Error, system: usize) -> Failed {
    use rustls::{CertificateError as C, Error as E};
    let inner = error
        .get_ref()
        .and_then(|e| e.downcast_ref::<rustls::Error>());
    match inner {
        Some(E::InvalidCertificate(C::UnknownIssuer)) => Failed::new(
            Reason::UnknownIssuer,
            trf!(
                "{error} (se han probado las autoridades de Mozilla y {n} del sistema)",
                error = E::InvalidCertificate(C::UnknownIssuer),
                n = system
            ),
        ),
        Some(error @ E::InvalidCertificate(_)) => {
            Failed::new(Reason::Certificate, error.to_string())
        }
        Some(error) => Failed::new(Reason::Tls, error.to_string()),
        // La conexión se cortó a medias (la cerró un cortafuegos…).
        None => Failed::new(Reason::Tls, error.to_string()),
    }
}
