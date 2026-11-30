//! Aviso de versión nueva: la consulta confía también en las autoridades del
//! sistema, no solo en las de Mozilla. Es lo que pasa tras un proxy de
//! empresa que inspecciona HTTPS: el certificado que llega lo firma la
//! autoridad de la empresa, instalada en el sistema.
//!
//! Un servidor TLS local hace de github.com, con un certificado de una
//! autoridad propia que solo está en el almacén «del sistema» simulado
//! (`SSL_CERT_FILE`, que `rustls-native-certs` usa en lugar del almacén en
//! todos los sistemas). Sin ella en el almacén, la consulta falla con el
//! motivo de la autoridad desconocida; con ella, da la versión.
//!
//! Solo en la edición completa (la reforzada no tiene TLS ni aviso). Se
//! omite si falta `openssl`, que genera los certificados.
#![cfg(feature = "aviso-versiones")]

use std::path::Path;
use std::sync::Arc;

use godremote::update_check::{Reason, query};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio_rustls::rustls;
use tokio_rustls::rustls::pki_types::pem::PemObject as _;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};

fn openssl(dir: &Path, args: &[&str]) -> bool {
    std::process::Command::new("openssl")
        .current_dir(dir)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Una autoridad (`name.pem`, `name.key`).
fn authority(dir: &Path, name: &str) -> bool {
    openssl(
        dir,
        &[
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "2",
            "-subj",
            &format!("/CN=Autoridad de pruebas {name}"),
            "-addext",
            "basicConstraints=critical,CA:TRUE",
            "-addext",
            "keyUsage=critical,keyCertSign,cRLSign",
            "-keyout",
            &format!("{name}.key"),
            "-out",
            &format!("{name}.pem"),
        ],
    )
}

/// El certificado del servidor («localhost»), firmado por `ca`.
fn server_certificate(dir: &Path, ca: &str) -> bool {
    std::fs::write(
        dir.join("ext.cnf"),
        "subjectAltName=DNS:localhost\nbasicConstraints=CA:FALSE\n\
         keyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n",
    )
    .unwrap();
    openssl(
        dir,
        &[
            "req",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-subj",
            "/CN=localhost",
            "-keyout",
            "server.key",
            "-out",
            "server.csr",
        ],
    ) && openssl(
        dir,
        &[
            "x509",
            "-req",
            "-in",
            "server.csr",
            "-CA",
            &format!("{ca}.pem"),
            "-CAkey",
            &format!("{ca}.key"),
            "-CAcreateserial",
            "-days",
            "2",
            "-extfile",
            "ext.cnf",
            "-out",
            "server.pem",
        ],
    )
}

/// Un «github.com» local: contesta a cada conexión la redirección a la
/// versión 7.8.9. Devuelve el puerto.
async fn serve(dir: &Path) -> u16 {
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(dir.join("server.pem"))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let key = PrivateKeyDer::from_pem_file(dir.join("server.key")).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                return;
            };
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                // Sin la autoridad, el cliente corta la negociación.
                let Ok(mut tls) = acceptor.accept(tcp).await else {
                    return;
                };
                let mut request = Vec::new();
                let mut chunk = [0u8; 512];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match tls.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => request.extend_from_slice(&chunk[..n]),
                    }
                }
                let _ = tls
                    .write_all(
                        b"HTTP/1.1 302 Found\r\nLocation: https://github.com/marc-mora/GodRemote/releases/tag/v7.8.9\r\nContent-Length: 0\r\n\r\n",
                    )
                    .await;
                let _ = tls.shutdown().await;
            });
        }
    });
    port
}

/// Elige el almacén «del sistema». (Es la única prueba de este ejecutable:
/// nadie más lee el entorno a la vez.)
fn system_store(file: &Path) {
    unsafe {
        std::env::set_var("SSL_CERT_FILE", file);
        std::env::remove_var("SSL_CERT_DIR");
    }
}

#[test]
fn the_query_trusts_the_system_authorities() {
    let dir = tempfile::tempdir().unwrap();
    if !(authority(dir.path(), "empresa")
        && authority(dir.path(), "otra")
        && server_certificate(dir.path(), "empresa"))
    {
        eprintln!("OMITIDA: hace falta openssl para los certificados");
        return;
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let port = rt.block_on(serve(dir.path()));

    // Sin la autoridad de la «empresa» en el sistema (solo otra), no pasa,
    // y el motivo lo dice.
    system_store(&dir.path().join("otra.pem"));
    let failed = rt
        .block_on(query("localhost", port))
        .expect_err("sin la autoridad no debe pasar");
    assert_eq!(failed.reason, Reason::UnknownIssuer, "{failed:?}");
    // (En Windows se leen además las del almacén del equipo, que
    // `SSL_CERT_FILE` no sustituye: allí son más de una.)
    let counted = if cfg!(windows) {
        " del sistema"
    } else {
        "1 del sistema"
    };
    assert!(
        failed.detail.contains(counted),
        "se dice cuántas del sistema se probaron: {failed:?}"
    );
    assert!(
        failed
            .reason
            .describe()
            .contains("¿un proxy de la empresa que inspecciona HTTPS?")
    );

    // Con ella, sí.
    system_store(&dir.path().join("empresa.pem"));
    assert_eq!(
        rt.block_on(query("localhost", port)).as_deref(),
        Ok("7.8.9")
    );

    // Un nombre que no corresponde al certificado sigue sin valer.
    let failed = rt
        .block_on(query("127.0.0.1", port))
        .expect_err("el certificado es de «localhost»");
    assert_eq!(failed.reason, Reason::Certificate, "{failed:?}");

    // Y sin nadie escuchando, el motivo es la conexión.
    drop(rt);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let free = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let failed = rt
        .block_on(query("127.0.0.1", free))
        .expect_err("nadie escucha");
    assert_eq!(failed.reason, Reason::Connect, "{failed:?}");
    assert!(failed.detail.contains(&free.to_string()), "{failed:?}");
}
