//! Lo guardado en el baúl con lo que un servidor no ha dejado entrar.
//!
//! Los ficheros vigilados y las copias programadas se conectan solos cada
//! poco. Volver a enviar en cada vuelta una contraseña que el servidor acaba de
//! rechazar no sirve de nada y puede bloquear la cuenta: no se repite hasta que
//! cambia lo guardado, o hasta que se pide a mano y sale bien.

use std::collections::HashSet;
use std::hash::{BuildHasher, RandomState};

use crate::mark;
use crate::ssh::Endpoint;

/// Lo que se dice cuando no se vuelve a probar.
pub(super) const REFUSED: &str = mark!(
    "la contraseña guardada no ha servido para entrar: no se vuelve a probar hasta que la \
     cambies o lo pidas a mano"
);

/// La huella de lo que se enviaría al conectar.
pub(super) type Mark = u64;

#[derive(Default)]
pub(super) struct Refused {
    /// La clave de las huellas, distinta en cada ejecución: de una huella no se
    /// saca la contraseña, y no se guardan en ningún sitio.
    key: RandomState,
    marks: HashSet<Mark>,
}

impl Refused {
    /// Huella de adónde se va, por dónde y con qué secretos guardados; `None`
    /// si no hay ninguno, que entonces no hay nada que se pueda rechazar.
    pub(super) fn mark(&self, endpoint: &Endpoint) -> Option<Mark> {
        let route: Vec<_> = std::iter::successors(Some(endpoint), |hop| hop.via.as_deref())
            .map(|hop| {
                (
                    (&hop.session.host, hop.session.port, &hop.session.username),
                    [&hop.creds.password, &hop.creds.passphrase],
                )
            })
            .collect();
        let saved = route
            .iter()
            .any(|(_, secrets)| secrets.iter().any(|secret| secret.is_some()));
        saved.then(|| self.key.hash_one(&route))
    }

    /// Si con eso mismo ya no se pudo entrar.
    pub(super) fn holds(&self, mark: Option<Mark>) -> bool {
        mark.is_some_and(|mark| self.marks.contains(&mark))
    }

    /// Anota cómo ha ido un intento: `asked`, si el servidor ha pedido otra
    /// contraseña (que nadie ha contestado); `entered`, si se ha podido entrar.
    /// Devuelve si lo guardado no sirve.
    pub(super) fn note(&mut self, mark: Option<Mark>, asked: bool, entered: bool) -> bool {
        let Some(mark) = mark else {
            return false;
        };
        if entered {
            self.marks.remove(&mark);
        } else if asked {
            self.marks.insert(mark);
        }
        asked && !entered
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
        assert!(refused.note(old, true, false));
        // La misma, sola, ya no se envía; la nueva, y la de otro equipo, sí.
        assert!(refused.holds(refused.mark(&to("db", Some("vieja")))));
        assert!(!refused.holds(refused.mark(&to("db", Some("nueva")))));
        assert!(!refused.holds(refused.mark(&to("web", Some("vieja")))));
        // A mano sí se puede probar. Si no hay red sigue igual; si entra,
        // vuelve a ir sola.
        assert!(!refused.note(old, false, false));
        assert!(refused.holds(old));
        assert!(!refused.note(old, false, true));
        assert!(!refused.holds(old));
    }

    /// Con el baúl bloqueado no se envía nada: se sigue mirando, y en cuanto se
    /// abre se conecta.
    #[test]
    fn without_a_saved_password_there_is_nothing_to_refuse() {
        let mut refused = Refused::default();
        let nothing = refused.mark(&to("db", None));
        assert_eq!(nothing, None);
        assert!(!refused.note(nothing, true, false));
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
        assert!(refused.note(old, true, false));
        assert!(refused.holds(refused.mark(&through("vieja"))));
        assert!(!refused.holds(refused.mark(&through("nueva"))));
    }
}
