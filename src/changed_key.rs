//! Un servidor que enseña una clave (o, en RDP y FTPS, un certificado) que no
//! es la que se guardó. O se ha reinstalado, o alguien se está haciendo pasar
//! por él, y eso solo lo puede decidir quien conoce el equipo: la conexión se
//! corta antes de enviar nada y se le enseñan las dos huellas.
//!
//! Se le pregunta solo a quien acaba de pedir esa conexión y la está esperando
//! ([`Prompter::attended`]). Lo que GodRemote conecta por su cuenta (una
//! reconexión, un panel, una copia programada) falla y manda a conectarse a
//! mano: esto no se decide con una ventana que sale mientras se está en otra
//! cosa.

use std::fmt;

use anyhow::{Context, Result};
use russh::keys::{HashAlg, PublicKey};

use crate::i18n::tr;
use crate::known_hosts;
use crate::model::Session;
use crate::ssh::Prompter;
use crate::trust::{self, TrustStatus};
use crate::{mark, trf};

/// Una clave o un certificado tal como se enseñan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// El tipo de una clave SSH (`ssh-ed25519`…). Vacío en un certificado.
    pub kind: String,
    pub fingerprint: String,
}

impl Shown {
    fn key(key: &PublicKey) -> Self {
        Self {
            kind: key.algorithm().to_string(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
        }
    }

    fn certificate(fingerprint: String) -> Self {
        Self {
            kind: String::new(),
            fingerprint,
        }
    }
}

/// Lo que hay que saber para decidir: qué equipo es, qué había guardado y qué
/// enseña ahora.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub host: String,
    pub port: u16,
    /// Cómo se llama el equipo en el árbol (su dirección, si no tiene nombre).
    pub name: String,
    /// Es un salto: se pasa por él para llegar a otro equipo.
    pub hop: bool,
    /// Es un certificado TLS y no una clave SSH.
    pub certificate: bool,
    /// Lo guardado (`known_hosts` puede tener más de una clave del mismo).
    pub saved: Vec<Shown>,
    pub received: Shown,
}

/// Por qué no se ha conectado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// No había a quién preguntar.
    Unattended,
    /// El usuario no ha querido sustituir la guardada.
    Declined,
    /// La clave está marcada como revocada: no se pregunta, no se acepta.
    Revoked,
}

/// El error con el que se para una conexión cuando el servidor no enseña lo
/// que se guardó.
#[derive(Debug, Clone)]
pub struct ChangedKey {
    pub change: Change,
    why: Why,
    /// La clave SSH que ha enseñado, para guardarla si se acepta. Un
    /// certificado se recuerda por su huella.
    key: Option<PublicKey>,
}

/// Las preguntas, de una en una en toda la aplicación: con dos pestañas al
/// mismo equipo, la segunda espera a la primera y vuelve a mirar lo guardado.
static ASKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

impl ChangedKey {
    /// Una clave SSH que no es ninguna de las guardadas de ese servidor.
    pub fn ssh(host: &str, port: u16, saved: &[PublicKey], key: &PublicKey) -> Self {
        Self {
            change: Change {
                host: host.to_string(),
                port,
                name: host.to_string(),
                hop: false,
                certificate: false,
                saved: saved.iter().map(Shown::key).collect(),
                received: Shown::key(key),
            },
            why: Why::Unattended,
            key: Some(key.clone()),
        }
    }

    /// Una clave SSH marcada con `@revoked` en `known_hosts`.
    pub fn revoked(host: &str, port: u16, key: &PublicKey) -> Self {
        Self {
            why: Why::Revoked,
            ..Self::ssh(host, port, &[], key)
        }
    }

    /// Un certificado TLS cuya huella no es la recordada.
    pub fn certificate(host: &str, port: u16, expected: String, received: String) -> Self {
        Self {
            change: Change {
                host: host.to_string(),
                port,
                name: host.to_string(),
                hop: false,
                certificate: true,
                saved: vec![Shown::certificate(expected)],
                received: Shown::certificate(received),
            },
            why: Why::Unattended,
            key: None,
        }
    }

    /// Lo que hay guardado ahora mismo, si sigue sin ser lo que enseña el
    /// servidor. `None` cuando ya no hay nada que preguntar aquí: al volver a
    /// conectar se verá si es la guardada o si no hay ninguna.
    fn saved_now(&self) -> Result<Option<Vec<Shown>>> {
        use known_hosts::Status;
        let Change {
            host,
            port,
            received,
            ..
        } = &self.change;
        Ok(match &self.key {
            Some(key) => {
                let file = crate::paths::known_hosts_file();
                match known_hosts::check(&file, host, *port, key)
                    .map_err(|e| anyhow::anyhow!("{}", trf!("error leyendo known_hosts: {e}", e)))?
                {
                    Status::Changed(saved) => Some(saved.iter().map(Shown::key).collect()),
                    Status::Known | Status::Unknown | Status::Revoked => None,
                }
            }
            None => {
                let file = crate::paths::tls_known_hosts_file();
                match trust::check(&file, host, *port, &received.fingerprint)? {
                    TrustStatus::Changed { expected } => Some(vec![Shown::certificate(expected)]),
                    TrustStatus::Trusted | TrustStatus::Unknown => None,
                }
            }
        })
    }

    fn replace(&self) -> Result<()> {
        let Change {
            host,
            port,
            received,
            ..
        } = &self.change;
        match &self.key {
            Some(key) => known_hosts::replace(&crate::paths::known_hosts_file(), host, *port, key)
                .context(tr(
                    "No se ha conectado: la clave nueva del servidor no se ha podido guardar",
                )),
            None => {
                let file = crate::paths::tls_known_hosts_file();
                trust::remember(&file, host, *port, &received.fingerprint).context(tr(
                    "No se ha conectado: el certificado nuevo del servidor no se ha podido guardar",
                ))
            }
        }
    }

    /// Lo que se cuenta. No dice qué equipo es: lo sabe quien lo enseña (la
    /// pestaña, la fila del panel, el salto en el que ha fallado) y, con el
    /// modo presentación, lo tapa él.
    fn text(&self) -> &'static str {
        match (self.why, self.change.certificate) {
            (Why::Unattended, false) => mark!(
                "La clave del servidor no es la que tenías guardada, así que no se ha conectado: \
                 o se ha reinstalado, o alguien se hace pasar por él. Conéctate a él a mano para \
                 comparar las huellas y decidir"
            ),
            (Why::Unattended, true) => mark!(
                "El certificado del servidor no es el que tenías guardado, así que no se ha \
                 conectado: o se ha renovado, o alguien se hace pasar por él. Conéctate a él a \
                 mano para comparar las huellas y decidir"
            ),
            (Why::Declined, false) => mark!(
                "No se ha conectado: la clave del servidor no es la que tenías guardada y no la \
                 has sustituido. Si vuelves a conectar, se te preguntará otra vez"
            ),
            (Why::Declined, true) => mark!(
                "No se ha conectado: el certificado del servidor no es el que tenías guardado y \
                 no lo has sustituido. Si vuelves a conectar, se te preguntará otra vez"
            ),
            (Why::Revoked, _) => mark!(
                "La clave que enseña el servidor está marcada como revocada (@revoked) en \
                 known_hosts, así que no se puede aceptar. Pregunta a quien lo administra"
            ),
        }
    }
}

impl fmt::Display for ChangedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(tr(self.text()))
    }
}

impl std::error::Error for ChangedKey {}

/// Qué hacer cuando falla el intento de conectar con `session`: si es que no
/// enseña lo que se guardó, se le pregunta al usuario, si está esperando esta
/// conexión, y si lo acepta se sustituye. Los demás errores vuelven tal cual.
///
/// Con `Ok` hay que **volver a conectar**: no se da por buena la conexión de
/// la que salió esa clave, sino que la siguiente se comprueba desde el
/// principio. Si entretanto el servidor enseña otra, se pregunta otra vez: no
/// vale nunca una huella que no se ha enseñado.
///
/// `hop` dice que el equipo es un salto y no el destino.
pub async fn settle(
    error: anyhow::Error,
    session: &Session,
    hop: bool,
    prompter: &Prompter,
    status: &(dyn Fn(String) + Send + Sync),
) -> Result<()> {
    let mut stopped = error.downcast::<ChangedKey>()?;
    if stopped.why == Why::Revoked || !prompter.is_attended() {
        return Err(stopped.into());
    }
    stopped.change.name = session.display_name();
    stopped.change.hop = hop;
    status(tr("Esperando tu respuesta…").to_string());
    let _turn = ASKING.lock().await;
    let mut accepted = false;
    loop {
        // Lo guardado puede haber cambiado mientras se esperaba el turno o la
        // respuesta (otra pestaña, el `ssh` del sistema).
        let Some(saved) = stopped.saved_now()? else {
            return Ok(());
        };
        if accepted && saved == stopped.change.saved {
            break;
        }
        stopped.change.saved = saved;
        accepted = prompter.confirm_changed_key(&stopped.change).await;
        if !accepted {
            stopped.why = Why::Declined;
            return Err(stopped.into());
        }
    }
    stopped.replace()?;
    let done = if stopped.change.certificate {
        tr("Certificado del servidor sustituido por el nuevo")
    } else {
        tr("Clave del servidor sustituida por la nueva")
    };
    status(done.to_string());
    Ok(())
}

/// Si una conexión se ha parado por esto: reintentarla no lo arregla.
pub fn is_changed_key(error: &anyhow::Error) -> bool {
    error.downcast_ref::<ChangedKey>().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, translate};

    /// Quien reconecta solo se guía por las palabras del error (véase
    /// `ssh::worth_retrying`): con estos no se insiste, estén en el idioma que
    /// estén. Y caben enteros donde se enseñan (300 caracteres, contando lo que
    /// se les ponga delante), que lo que hay que hacer va al final.
    #[test]
    fn nobody_insists_on_a_changed_key() {
        let certificate = || ChangedKey::certificate("web1", 3389, "a".into(), "b".into());
        let mut ssh = certificate();
        ssh.change.certificate = false;
        for why in [Why::Unattended, Why::Declined, Why::Revoked] {
            for mut stopped in [certificate(), ssh.clone()] {
                stopped.why = why;
                for lang in [Lang::Es, Lang::En] {
                    let text = translate(lang, stopped.text());
                    assert!(!crate::ssh::worth_retrying(text), "{text}");
                    assert!(text.chars().count() < 230, "{text}");
                }
            }
        }
    }
}
