//! Lo guardado con lo que un servidor no ha dejado entrar.
//!
//! Los ficheros vigilados, las copias programadas y las carpetas de inventario
//! se conectan solos cada poco. Volver a enviar en cada vuelta una contraseña
//! que el servidor acaba de rechazar no sirve de nada y puede bloquear la
//! cuenta: no se repite hasta que cambia lo guardado, o hasta que se pide a mano
//! y sale bien.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};

use crate::mark;
use crate::ssh::{Endpoint, Refusal};
use crate::totp::Totp;

/// Lo que se dice cuando no se vuelve a probar.
pub(super) const REFUSED: &str = mark!(
    "la contraseña guardada no ha servido para entrar, y no se vuelve a mandar sola: \
     corrígela y pídelo a mano"
);

/// Lo que se dice cuando se va a probar otra vez.
const ONCE: &str = mark!("La contraseña guardada o el código de verificación fueron rechazados");

/// Veces que se prueba algo que no vale.
const TRIES: u8 = 2;

/// La huella de lo que se enviaría al conectar.
pub(super) type Mark = u64;

#[derive(Default)]
pub(super) struct Refused {
    /// La clave de las huellas, distinta en cada ejecución: de una huella no se
    /// saca la contraseña, y no se guardan en ningún sitio.
    key: RandomState,
    /// Las veces que no ha valido cada una.
    failed: HashMap<Mark, u8>,
}

impl Refused {
    /// Huella de adónde se va, por dónde, cómo se entra y con qué secretos
    /// guardados; `None` si no hay ninguno, que entonces no hay nada que se
    /// pueda rechazar.
    pub(super) fn mark(&self, endpoint: &Endpoint) -> Option<Mark> {
        let route: Vec<_> = std::iter::successors(Some(endpoint), |hop| hop.via.as_deref())
            .map(|hop| {
                let (session, creds) = (&hop.session, &hop.creds);
                // (Lo de un gestor se lee al conectar: aquí solo se sabe cuál es.)
                let managed = (
                    session.keepass.as_ref().map(|k| (&k.file, k.entry)),
                    session.bitwarden.as_ref().map(|b| b.item),
                );
                (
                    (&session.host, session.port, &session.username),
                    (session.auth as u8, &session.key_path, &creds.private_key),
                    (&creds.password, &creds.passphrase),
                    creds.totp.as_ref().map(Totp::fingerprint),
                    managed,
                )
            })
            .collect();
        let saved = route.iter().any(|(_, _, secrets, totp, managed)| {
            *secrets != (&None, &None) || totp.is_some() || *managed != (None, None)
        });
        saved.then(|| self.key.hash_one(&route))
    }

    /// Si con eso mismo ya no se pudo entrar.
    pub(super) fn holds(&self, mark: Option<Mark>) -> bool {
        let failed = mark.and_then(|mark| self.failed.get(&mark));
        failed.is_some_and(|times| *times >= TRIES)
    }

    /// Anota cómo ha ido un intento: si algo de lo guardado no ha valido, y si se
    /// ha podido entrar. Devuelve lo que hay que decir, si es por lo guardado.
    pub(super) fn note(
        &mut self,
        mark: Option<Mark>,
        refusal: Refusal,
        entered: bool,
    ) -> Option<&'static str> {
        let mark = mark?;
        if entered {
            self.failed.remove(&mark);
            return None;
        }
        let failed = self.failed.get(&mark).copied().unwrap_or(0);
        let failed = match refusal {
            Refusal::No => return None,
            Refusal::Maybe => failed.saturating_add(1),
            Refusal::Yes => TRIES,
        };
        self.failed.insert(mark, failed);
        Some(if failed < TRIES { ONCE } else { REFUSED })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Session;
    use crate::ssh::Credentials;

    fn to(host: &str, password: Option<&str>) -> Endpoint {
        let session = Session {
            host: host.into(),
            username: "ana".into(),
            ..Default::default()
        };
        let creds = Credentials {
            password: password.map(Into::into),
            ..Default::default()
        };
        Endpoint::direct(session, creds)
    }

    #[test]
    fn a_refused_password_waits_until_it_changes() {
        let mut refused = Refused::default();
        let old = refused.mark(&to("db", Some("vieja")));
        assert!(!refused.holds(old));
        assert_eq!(refused.note(old, Refusal::Yes, false), Some(REFUSED));
        // La misma, sola, ya no se envía; la nueva, y la de otro equipo, sí.
        assert!(refused.holds(refused.mark(&to("db", Some("vieja")))));
        assert!(!refused.holds(refused.mark(&to("db", Some("nueva")))));
        assert!(!refused.holds(refused.mark(&to("web", Some("vieja")))));
        // Y si se entra de otra manera (con otra clave, por ejemplo), también.
        let mut with_key = to("db", Some("vieja"));
        with_key.session.key_path = "~/.ssh/nueva".into();
        assert!(!refused.holds(refused.mark(&with_key)));
        with_key.session.key_path.clear();
        with_key.creds.private_key = Some("otra".into());
        assert!(!refused.holds(refused.mark(&with_key)));
        with_key.creds.private_key = None;
        with_key.session.auth = crate::model::AuthMethod::Agent;
        assert!(!refused.holds(refused.mark(&with_key)));
        // A mano sí se puede probar. Si no hay red sigue igual; si entra,
        // vuelve a ir sola.
        assert_eq!(refused.note(old, Refusal::No, false), None);
        assert!(refused.holds(old));
        assert_eq!(refused.note(old, Refusal::No, true), None);
        assert!(!refused.holds(old));
    }

    /// Un código de un solo uso puede haberse gastado en otro sitio: se prueba
    /// una vez más, y solo una.
    #[test]
    fn with_a_code_it_is_tried_once_more() {
        let mut refused = Refused::default();
        let mark = refused.mark(&to("db", Some("suya")));
        assert_eq!(refused.note(mark, Refusal::Maybe, false), Some(ONCE));
        assert!(!refused.holds(mark));
        refused.note(mark, Refusal::No, true);
        assert_eq!(refused.note(mark, Refusal::Maybe, false), Some(ONCE));
        assert_eq!(refused.note(mark, Refusal::Maybe, false), Some(REFUSED));
        assert!(refused.holds(mark));
    }

    /// Lo que sale de KeePass o de Bitwarden, y los códigos, también se guardan.
    #[test]
    fn a_manager_or_a_code_counts_as_saved() {
        let mut refused = Refused::default();
        let (mut keepass, mut bitwarden) = (to("db", None), to("db", None));
        keepass.session.keepass = Some(Default::default());
        bitwarden.session.bitwarden = Some(Default::default());
        let mut totp = to("db", None);
        totp.creds.totp = Totp::parse("JBSWY3DPEHPK3PXP").ok();
        let marks = [&keepass, &bitwarden, &totp].map(|to| refused.mark(to));
        for (n, mark) in marks.iter().enumerate() {
            assert!(mark.is_some() && !marks[..n].contains(mark), "{n}");
            refused.note(*mark, Refusal::Yes, false);
            assert!(refused.holds(*mark), "{n}");
        }
        // Otra entrada es otra contraseña.
        keepass.session.keepass.as_mut().unwrap().entry = uuid::Uuid::new_v4();
        assert!(!refused.holds(refused.mark(&keepass)));
    }

    /// Con el baúl bloqueado no se envía nada: se sigue mirando, y en cuanto se
    /// abre se conecta.
    #[test]
    fn without_a_saved_password_there_is_nothing_to_refuse() {
        let mut refused = Refused::default();
        let nothing = refused.mark(&to("db", None));
        assert_eq!(nothing, None);
        assert_eq!(refused.note(nothing, Refusal::Yes, false), None);
        assert!(!refused.holds(nothing));
    }

    /// La de un salto cuenta igual que la del destino.
    #[test]
    fn the_password_of_a_hop_counts() {
        let through = |password| {
            let mut endpoint = to("db", None);
            endpoint.via = Some(Box::new(to("bastion", Some(password))));
            endpoint
        };
        let mut refused = Refused::default();
        let old = refused.mark(&through("vieja"));
        assert!(refused.note(old, Refusal::Yes, false).is_some());
        assert!(refused.holds(refused.mark(&through("vieja"))));
        assert!(!refused.holds(refused.mark(&through("nueva"))));
    }
}
