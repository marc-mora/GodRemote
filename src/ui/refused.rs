//! Lo guardado con lo que un servidor no ha dejado entrar.
//!
//! Los ficheros vigilados, las copias programadas y las carpetas de inventario
//! se conectan solos cada poco. Volver a enviar en cada vuelta una contraseña
//! que el servidor acaba de rechazar no sirve de nada y puede bloquear la
//! cuenta: no se repite hasta que cambia lo guardado, o hasta que se pide a mano
//! y sale bien. Si el servidor corta en vez de contestar, que es lo que hace uno
//! en mantenimiento aunque valga, se vuelve a probar de tarde en tarde.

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

/// Lo que se dice con un código de por medio, cuando se va a probar otra vez…
const ONCE: &str = mark!("La contraseña guardada o el código de verificación fueron rechazados");

/// … y cuando ya no.
const CODE: &str = mark!(
    "la contraseña guardada o el código de verificación no han servido para entrar, y no se \
     vuelven a mandar solos: revísalos y pídelo a mano"
);

/// Lo que se dice cuando el servidor corta.
const CUT: &str = mark!(
    "el servidor ha cortado la conexión al recibir la contraseña guardada o el código. Puede que \
     ya no valgan, o que el servidor esté en mantenimiento: se vuelve a probar más tarde, o \
     cuando lo pidas a mano"
);

/// Lo que se espera, desde la segunda vez que corta, para volver a probar. (Algo
/// menos de una hora: a lo que va cada hora le toca justo entonces.)
const LATER: Duration = Duration::from_secs(50 * 60);

/// La huella de lo que se enviaría al conectar.
pub(super) type Mark = u64;

/// Algo con lo que no se ha podido entrar.
#[derive(Clone, Copy)]
struct Failed {
    refusal: Refusal,
    /// Desde cuándo se puede volver a probar; `None`, si es que no vale.
    again: Option<Instant>,
}

impl Failed {
    fn why(self) -> &'static str {
        match self.refusal {
            Refusal::Cut => CUT,
            Refusal::Maybe if self.again.is_some() => ONCE,
            Refusal::Maybe => CODE,
            Refusal::Yes | Refusal::No => REFUSED,
        }
    }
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

    /// Si con eso mismo ya no se pudo entrar y no toca volver a probarlo, lo que
    /// hay que decir.
    pub(super) fn holds(&self, mark: Option<Mark>) -> Option<&'static str> {
        self.holds_at(mark, Instant::now())
    }

    fn holds_at(&self, mark: Option<Mark>, now: Instant) -> Option<&'static str> {
        let failed = self.failed.get(&mark?)?;
        let wait = failed.again.is_none_or(|again| again > now);
        wait.then(|| failed.why())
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
        if refusal == Refusal::No {
            return None;
        }
        let before = self.failed.get(&mark).copied();
        let again = match (refusal, before.map(|before| before.refusal)) {
            (Refusal::Cut, None) | (Refusal::Maybe, None | Some(Refusal::Cut)) => Some(now),
            (Refusal::Cut, _) => Some(now + LATER),
            _ => None,
        };
        // (Lo que es seguro que no vale no deja de serlo porque luego corte.)
        let sure = before.filter(|before| before.again.is_none() && refusal != Refusal::Yes);
        let failed = sure.unwrap_or(Failed { refusal, again });
        self.failed.insert(mark, failed);
        Some(failed.why())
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

    /// Un código de un solo uso puede haberse gastado en otro sitio: se prueba
    /// una vez más, y solo una.
    #[test]
    fn with_a_code_it_is_tried_once_more() {
        let mut refused = Refused::default();
        let mark = refused.mark(&to("db", Some("suya")));
        assert_eq!(refused.note(mark, Refusal::Maybe, false), Some(ONCE));
        assert_eq!(refused.holds(mark), None);
        refused.note(mark, Refusal::No, true);
        // (Que antes haya cortado no le quita esa vez.)
        assert_eq!(refused.note(mark, Refusal::Cut, false), Some(CUT));
        assert_eq!(refused.note(mark, Refusal::Maybe, false), Some(ONCE));
        assert_eq!(refused.holds(mark), None);
        assert_eq!(refused.note(mark, Refusal::Maybe, false), Some(CODE));
        let much_later = Instant::now() + LATER * 100;
        assert_eq!(refused.holds_at(mark, much_later), Some(CODE));
    }

    /// Un servidor en mantenimiento corta al recibir la contraseña buena: se
    /// prueba una vez más y, si sigue cortando, de tarde en tarde.
    #[test]
    fn after_a_cut_it_is_tried_again_later() {
        let mut refused = Refused::default();
        let mark = refused.mark(&to("db", Some("suya")));
        let mut now = Instant::now();
        let cut = |refused: &mut Refused, at| {
            assert_eq!(refused.note_at(mark, Refusal::Cut, false, at), Some(CUT));
        };
        cut(&mut refused, now);
        assert_eq!(refused.holds_at(mark, now), None);
        for _ in 0..3 {
            cut(&mut refused, now);
            let soon = now + LATER - Duration::from_secs(1);
            assert_eq!(refused.holds_at(mark, soon), Some(CUT));
            now += LATER;
            assert_eq!(refused.holds_at(mark, now), None);
            // (Sin red no se ha llegado a probar: sigue tocando.)
            assert_eq!(refused.note_at(mark, Refusal::No, false, now), None);
            assert_eq!(refused.holds_at(mark, now), None);
        }
        // En cuanto se entra, se empieza de nuevo.
        refused.note_at(mark, Refusal::No, true, now);
        cut(&mut refused, now);
        assert_eq!(refused.holds_at(mark, now), None);
        // Y si contesta que no vale, ya no, aunque después corte.
        for refusal in [Refusal::Yes, Refusal::Cut] {
            let why = refused.note_at(mark, refusal, false, now);
            assert_eq!(why, Some(REFUSED));
            assert_eq!(refused.holds_at(mark, now + LATER * 100), Some(REFUSED));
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
