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

#[path = "common/tls.rs"]
mod tls;

use std::path::Path;

use godremote::update_check::{Reason, query};
use tls::{authority, serve, server_certificate};

/// Lo que contesta github.com: que la última es la versión 7.8.9.
const LATEST: &[u8] = b"HTTP/1.1 302 Found\r\nLocation: https://github.com/marc-mora/GodRemote/releases/tag/v7.8.9\r\nContent-Length: 0\r\n\r\n";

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
    let port = rt.block_on(serve(dir.path(), |_| LATEST.to_vec()));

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
