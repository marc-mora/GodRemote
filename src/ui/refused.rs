//! Lo guardado con lo que un servidor no ha dejado entrar.
//!
//! Los ficheros vigilados, las copias programadas y las carpetas de inventario
//! se conectan solos cada poco. Volver a enviar en cada vuelta una contraseña
//! que el servidor acaba de rechazar no sirve de nada y puede bloquear la
//! cuenta: no se repite hasta que cambia lo guardado, o hasta que se pide a mano
//! y sale bien. Si no es seguro que no valga, se vuelve a probar de tarde en
//! tarde.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::time::{Duration, Instant};

use crate::mark;
use crate::ssh::{Endpoint, Refusal};
use crate::totp::Totp;

/// Lo que se dice cuando no se vuelve a probar.
const REFUSED: &str = mark!(
    "la contraseña guardada no ha servido para entrar, y no se vuelve a mandar sola: \
     corrígela y pídelo a mano"
);

/// Lo que se dice cuando quizá sí valga: un código que se ha gastado en otro
/// sitio, un servidor en mantenimiento, que corta al recibir la contraseña buena…
const UNSURE: &str = mark!(
    "no se ha podido entrar con lo guardado: el servidor no ha aceptado la contraseña o el \
     código, o ha cortado al recibirlos. Se vuelve a probar más tarde, o cuando lo pidas a mano"
);

/// Veces seguidas que se prueba lo que quizá valga.
const TRIES: u8 = 2;

/// Lo que se espera después para probarlo otra vez. (Algo menos de una hora: a lo
/// que va cada hora le toca justo entonces.)
const LATER: Duration = Duration::from_secs(50 * 60);

/// La huella de lo que se enviaría al conectar.
pub(super) type Mark = u64;

/// Algo con lo que no se ha podido entrar.
#[derive(Clone, Copy)]
struct Failed {
    times: u8,
    /// Cuándo se puede volver a probar, si no es seguro que no valga.
    again: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Refused {
    /// La clave de las huellas, distinta en cada ejecución: de una huella no se
    /// saca la contraseña, y no se guardan en ningún sitio.
    key: RandomState,
    failed: HashMap<Mark, Failed>,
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

    /// Si con eso mismo ya no se pudo entrar y aún no toca volver a probarlo, lo
    /// que hay que decir.
    pub(super) fn holds(&mut self, mark: Option<Mark>) -> Option<&'static str> {
        self.holds_at(mark, Instant::now())
    }

    fn holds_at(&mut self, mark: Option<Mark>, now: Instant) -> Option<&'static str> {
        let failed = self.failed.get_mut(&mark?)?;
        if failed.times < TRIES {
            return None;
        }
        match &mut failed.again {
            None => Some(REFUSED),
            Some(again) if now < *again => Some(UNSURE),
            // Se prueba con este. Los demás que van con lo mismo, a ver cómo le va.
            Some(again) => {
                *again = now + LATER;
                None
            }
        }
    }

    /// Anota cómo ha ido un intento: si algo de lo guardado no ha valido, y si se
    /// ha podido entrar. Devuelve lo que hay que decir, si es por lo guardado.
    pub(super) fn note(
        &mut self,
        mark: Option<Mark>,
        refusal: Refusal,
        entered: bool,
    ) -> Option<&'static str> {
        self.note_at(mark, refusal, entered, Instant::now())
    }

    fn note_at(
        &mut self,
        mark: Option<Mark>,
        refusal: Refusal,
        entered: bool,
        now: Instant,
    ) -> Option<&'static str> {
        let mark = mark?;
        if entered {
            self.failed.remove(&mark);
            return None;
        }
        let before = self.failed.get_mut(&mark);
        if refusal == Refusal::No {
            // (No se ha llegado a probar, porque no hay red o el servidor está
            // apagado: lo que iba a probarse se prueba a la próxima.)
            if let Some(Failed { again, .. }) = before {
                *again = again.map(|_| now);
            }
            return None;
        }
        let sure = refusal == Refusal::Yes || before.as_ref().is_some_and(|b| b.again.is_none());
        let failed = Failed {
            times: match sure {
                true => TRIES,
                false => before.map_or(1, |before| before.times.saturating_add(1)),
            },
            again: (!sure).then(|| now + LATER),
        };
        self.failed.insert(mark, failed);
        Some(if sure { REFUSED } else { UNSURE })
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
        assert_eq!(refused.holds(old), None);
        assert_eq!(refused.note(old, Refusal::Yes, false), Some(REFUSED));
        // La misma, sola, ya no se envía; la nueva, y la de otro equipo, sí.
        assert_eq!(
            refused.holds(refused.mark(&to("db", Some("vieja")))),
            Some(REFUSED)
        );
        assert_eq!(refused.holds(refused.mark(&to("db", Some("nueva")))), None);
        assert_eq!(refused.holds(refused.mark(&to("web", Some("vieja")))), None);
        // Y si se entra de otra manera (con otra clave, por ejemplo), también.
        let mut with_key = to("db", Some("vieja"));
        with_key.session.key_path = "~/.ssh/nueva".into();
        assert_eq!(refused.holds(refused.mark(&with_key)), None);
        with_key.session.key_path.clear();
        with_key.creds.private_key = Some("otra".into());
        assert_eq!(refused.holds(refused.mark(&with_key)), None);
        with_key.creds.private_key = None;
        with_key.session.auth = crate::model::AuthMethod::Agent;
        assert_eq!(refused.holds(refused.mark(&with_key)), None);
        // A mano sí se puede probar. Si no hay red sigue igual; si entra,
        // vuelve a ir sola.
        assert_eq!(refused.note(old, Refusal::No, false), None);
        assert_eq!(refused.holds(old), Some(REFUSED));
        assert_eq!(refused.note(old, Refusal::No, true), None);
        assert_eq!(refused.holds(old), None);
    }

    /// Un código de un solo uso puede haberse gastado en otro sitio, y un servidor
    /// en mantenimiento corta al recibir la contraseña buena: se prueba una vez
    /// más, y luego de tarde en tarde.
    #[test]
    fn what_may_still_be_good_is_tried_again_later() {
        let mut refused = Refused::default();
        let mark = refused.mark(&to("db", Some("suya")));
        let start = Instant::now();
        let maybe = |refused: &mut Refused, at| {
            assert_eq!(
                refused.note_at(mark, Refusal::Maybe, false, at),
                Some(UNSURE)
            );
        };
        maybe(&mut refused, start);
        assert_eq!(refused.holds_at(mark, start), None);
        // (Si se entra, se empieza a contar de nuevo.)
        refused.note_at(mark, Refusal::No, true, start);
        for _ in 0..2 {
            assert_eq!(refused.holds_at(mark, start), None);
            maybe(&mut refused, start);
        }
        let soon = start + LATER - Duration::from_secs(1);
        assert_eq!(refused.holds_at(mark, soon), Some(UNSURE));
        // Al cabo de un rato prueba uno; otro que va con lo mismo, no.
        let then = start + LATER;
        assert_eq!(refused.holds_at(mark, then), None);
        assert_eq!(refused.holds_at(mark, then), Some(UNSURE));
        // Si no había red, a la próxima, y si sigue igual, otro rato.
        assert_eq!(refused.note_at(mark, Refusal::No, false, then), None);
        assert_eq!(refused.holds_at(mark, then), None);
        maybe(&mut refused, then);
        assert_eq!(refused.holds_at(mark, then), Some(UNSURE));
        assert_eq!(refused.holds_at(mark, then + LATER), None);
        // Cuando es seguro que no vale, ya no, diga lo que diga después.
        refused.note_at(mark, Refusal::Yes, false, then);
        for refusal in [Refusal::Maybe, Refusal::No] {
            refused.note_at(mark, refusal, false, then);
            let much_later = then + LATER * 100;
            assert_eq!(refused.holds_at(mark, much_later), Some(REFUSED));
        }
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
            assert_eq!(refused.holds(*mark), Some(REFUSED), "{n}");
        }
        // Otra entrada es otra contraseña.
        keepass.session.keepass.as_mut().unwrap().entry = uuid::Uuid::new_v4();
        assert_eq!(refused.holds(refused.mark(&keepass)), None);
    }

    /// Con el baúl bloqueado no se envía nada: se sigue mirando, y en cuanto se
    /// abre se conecta.
    #[test]
    fn without_a_saved_password_there_is_nothing_to_refuse() {
        let mut refused = Refused::default();
        let nothing = refused.mark(&to("db", None));
        assert_eq!(nothing, None);
        assert_eq!(refused.note(nothing, Refusal::Yes, false), None);
        assert_eq!(refused.holds(nothing), None);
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
        assert_eq!(
            refused.holds(refused.mark(&through("vieja"))),
            Some(REFUSED)
        );
        assert_eq!(refused.holds(refused.mark(&through("nueva"))), None);
    }
}
