//! TLS de FTPS, con la misma pila que el resto de la edición completa
//! (rustls con aws-lc-rs).
//!
//! El certificado se comprueba primero contra las autoridades habituales
//! (las de Mozilla, de `webpki-roots`). Si no pasa (autofirmado, de otro
//! nombre, caducado…) no se corta la negociación: se apunta el motivo y
//! quien conecta decide después, con la huella, como en RDP (véase
//! [`crate::trust`]). La firma del intercambio se comprueba siempre: sin
//! ella, un intermediario podría presentar el certificado legítimo sin
//! tener su clave privada.
//!
//! Cada conexión de control tiene su propia configuración y, con ella, su
//! propia caché de sesiones: los canales de datos reanudan la sesión TLS
//! del canal de control, como exigen servidores como vsftpd
//! (`require_ssl_reuse`).

use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow};
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls;
use tokio_rustls::rustls::client::WebPkiServerVerifier;
use tokio_rustls::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};

use crate::i18n::tr;
use crate::ssh::NetStream;

/// Resultado de la comprobación contra las autoridades.
type Verdict = Arc<Mutex<Option<Result<(), rustls::Error>>>>;

#[derive(Debug)]
struct Verifier {
    webpki: Arc<WebPkiServerVerifier>,
    verdict: Verdict,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let result = self
            .webpki
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
            .map(|_| ());
        *self.verdict.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        // Se decide después, con la huella, si no es de confianza.
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.webpki.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.webpki.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.webpki.supported_verify_schemes()
    }
}

/// TLS de una conexión de control y de sus canales de datos.
pub(super) struct TlsSetup {
    config: Arc<rustls::ClientConfig>,
    name: ServerName<'static>,
    verdict: Verdict,
}

impl TlsSetup {
    /// `host` es el nombre con el que se comprueba el certificado (y se
    /// anuncia por SNI); si no es un nombre válido, se usa `peer_ip`.
    pub fn new(host: &str, peer_ip: Option<IpAddr>) -> Result<Self> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let roots = Arc::new(rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        });
        let webpki = WebPkiServerVerifier::builder_with_provider(roots, provider.clone())
            .build()
            .map_err(|e| anyhow!("{}: {e}", tr("No se pudo preparar TLS")))?;
        let verdict = Verdict::default();
        let mut config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .context(tr("No se pudo preparar TLS"))?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Verifier {
                webpki,
                verdict: verdict.clone(),
            }))
            .with_no_client_auth();
        // Reanudar la sesión en los canales de datos (es lo que hay de
        // fábrica; se deja escrito porque el servidor puede exigirlo).
        config.resumption = rustls::client::Resumption::in_memory_sessions(64);
        let host = host.trim().trim_start_matches('[').trim_end_matches(']');
        let name = match ServerName::try_from(host.to_string()) {
            Ok(name) => name,
            Err(_) => ServerName::IpAddress(
                peer_ip
                    .ok_or_else(|| anyhow!("{}", tr("Nombre de equipo no válido para TLS")))?
                    .into(),
            ),
        };
        Ok(Self {
            config: Arc::new(config),
            name,
            verdict,
        })
    }

    /// Negocia TLS sobre una conexión ya abierta. El futuro no toma nada
    /// prestado: se puede esperar a la vez que otra cosa de la conexión.
    pub fn connect(
        &self,
        stream: NetStream,
    ) -> impl std::future::Future<Output = Result<TlsStream<NetStream>>> + Send + 'static {
        let connector = tokio_rustls::TlsConnector::from(self.config.clone());
        let name = self.name.clone();
        async move {
            connector
                .connect(name, stream)
                .await
                .context(tr("Fallo en la negociación TLS"))
        }
    }

    /// Lo que dijeron las autoridades del último certificado recibido (en
    /// una sesión reanudada no se vuelve a comprobar: `None`).
    pub fn take_verdict(&self) -> Option<Result<(), rustls::Error>> {
        self.verdict
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }
}

/// Por qué no es de confianza un certificado, para la pregunta.
pub(super) fn describe(error: &rustls::Error) -> String {
    use rustls::CertificateError as E;
    let unknown = || {
        tr("No lo firma ninguna autoridad conocida (¿autofirmado o de una autoridad propia?).")
            .to_string()
    };
    match error {
        rustls::Error::InvalidCertificate(cert) => match cert {
            E::UnknownIssuer => unknown(),
            // El de `openssl req -x509` de siempre: autofirmado y marcado
            // como de autoridad.
            other if format!("{other:?}").contains("CaUsedAsEndEntity") => unknown(),
            E::NotValidForName | E::NotValidForNameContext { .. } => {
                tr("Es de otro nombre: no corresponde a este equipo.").to_string()
            }
            E::Expired | E::ExpiredContext { .. } => tr("Ha caducado.").to_string(),
            E::NotValidYet | E::NotValidYetContext { .. } => tr("Aún no es válido.").to_string(),
            E::Revoked => tr("Está revocado.").to_string(),
            other => crate::trf!("No es válido: {error}", error = format!("{other:?}")),
        },
        other => crate::trf!("No es válido: {error}", error = other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::CertificateError as E;

    /// Lo que webpki dice de un certificado autofirmado de `openssl req
    /// -x509` (llega envuelto como error «otro»).
    #[derive(Debug)]
    struct CaUsedAsEndEntity;

    impl std::fmt::Display for CaUsedAsEndEntity {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("CaUsedAsEndEntity")
        }
    }

    impl std::error::Error for CaUsedAsEndEntity {}

    #[test]
    fn reasons_are_readable() {
        let reason = |e: E| describe(&rustls::Error::InvalidCertificate(e));
        assert!(reason(E::UnknownIssuer).contains("autofirmado"));
        let other = E::Other(rustls::OtherError(Arc::new(CaUsedAsEndEntity)));
        assert!(reason(other).contains("autofirmado"));
        assert!(reason(E::NotValidForName).contains("otro nombre"));
        assert!(reason(E::Expired).contains("caducado"));
        assert!(reason(E::BadSignature).starts_with("No es válido"));
    }

    #[test]
    fn names_and_addresses() {
        assert!(TlsSetup::new("ftp.ejemplo.org", None).is_ok());
        assert!(TlsSetup::new("192.0.2.1", None).is_ok());
        assert!(TlsSetup::new("[2001:db8::1]", None).is_ok());
        // Un nombre imposible: la dirección a la que se ha conectado.
        let ip = "192.0.2.1".parse().ok();
        assert!(TlsSetup::new("no valido!", ip).is_ok());
        assert!(TlsSetup::new("no valido!", None).is_err());
    }
}
