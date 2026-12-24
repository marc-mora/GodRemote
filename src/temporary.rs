//! Conexiones temporales: equipos que se usan sin guardarlos.
//!
//! Una conexión temporal es una [`crate::model::Session`] con
//! `temporary = true` que nunca se guarda: no entra en el árbol, ni en los
//! recientes (véase [`crate::recents::QuickHost::of`]), ni en las pestañas
//! que se reabren al arrancar o en un espacio de trabajo (que solo guardan
//! equipos del árbol).
//!
//! Sus secretos (la contraseña, la passphrase, la clave privada pegada o el
//! secreto del segundo factor) no van al baúl: viven aquí, en memoria,
//! mientras la pestaña está abierta, y se borran de la memoria al cerrarla. Si
//! la contraseña de la ficha no vale y se escribe otra al conectar, esa es la
//! que se usa desde entonces: reconectar no repite la mala.
//! Con ella se borra también el perfil de su navegador tunelizado (véase
//! [`crate::browser::discard`]); si GodRemote acaba de mala manera, al volver
//! a abrirlo ([`crate::browser::sweep`]).
//!
//! Lo que sí queda es lo que el usuario acepta o pide aparte: la clave (o el
//! certificado) del servidor que se dio por buena y, si están activados, el
//! registro y la grabación automáticos de las sesiones.

use std::sync::{Arc, Mutex};

use zeroize::{Zeroize, Zeroizing};

use crate::totp::Totp;

/// Secretos de una conexión temporal. Solo en memoria: no se serializan
/// nunca (el campo de la sesión es `#[serde(skip)]`), no se enseñan (su
/// `Debug` los tapa) y se borran al soltarlos.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secrets {
    pub password: String,
    pub passphrase: String,
    /// Texto de la clave privada pegada en la ficha.
    pub private_key: String,
    /// El segundo factor, para contestar solo cuando el servidor pida el
    /// código. (Se borra él mismo al soltarlo.)
    pub totp: Option<Totp>,
    corrected: Corrected,
}

/// La contraseña que ha valido cuando la de la ficha no. La ven todas las
/// copias de la sesión.
#[derive(Default)]
struct Corrected(Mutex<Option<Zeroizing<String>>>);

impl Corrected {
    fn get(&self) -> Option<Zeroizing<String>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set(&self, password: &str) {
        let corrected = Some(password.to_string().into());
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = corrected;
    }
}

impl Clone for Corrected {
    fn clone(&self) -> Self {
        Self(Mutex::new(self.get()))
    }
}

impl PartialEq for Corrected {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

impl Eq for Corrected {}

/// Los secretos de una conexión temporal, compartidos por las copias de la
/// sesión (las pestañas, los saltos) sin repetirlos en memoria.
pub type Held = Option<Arc<Secrets>>;

impl Secrets {
    /// `true` si no hay ningún secreto que llevar.
    pub fn is_empty(&self) -> bool {
        self.password.is_empty()
            && self.passphrase.is_empty()
            && self.private_key.is_empty()
            && self.totp.is_none()
    }

    /// La contraseña con la que conectar.
    pub fn password(&self) -> String {
        match self.corrected.get() {
            Some(corrected) => corrected.to_string(),
            None => self.password.clone(),
        }
    }

    /// El servidor ha aceptado esta. Si la de la ficha era otra, estaba mal: no
    /// se vuelve a mandar, que repetirla podría bloquear la cuenta.
    pub fn accepted(&self, password: &str) {
        if !self.password.is_empty() && self.password() != password {
            self.corrected.set(password);
        }
    }

    /// Los secretos listos para una sesión, o `None` si no hay ninguno.
    pub fn held(self) -> Held {
        (!self.is_empty()).then(|| Arc::new(self))
    }
}

impl Drop for Secrets {
    fn drop(&mut self) {
        self.password.zeroize();
        self.passphrase.zeroize();
        self.private_key.zeroize();
    }
}

/// Nunca enseña lo que guarda: un `{:?}` de una sesión temporal (en una
/// traza, un registro) no puede sacar su contraseña.
impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secrets(oculto)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Session;

    #[test]
    fn secrets_are_never_written_nor_shown() {
        let secrets = Secrets {
            password: "la contraseña".into(),
            passphrase: "la passphrase".into(),
            private_key: "-----BEGIN de mentira".into(),
            totp: Some(Totp::parse("JBSWY3DPEHPK3PXP").unwrap()),
            corrected: Corrected::default(),
        };
        assert!(!secrets.is_empty());
        assert_eq!(format!("{secrets:?}"), "Secrets(oculto)");
        let hidden = [
            "la contraseña",
            "la passphrase",
            "BEGIN",
            "JBSWY3DPEHPK3PXP",
        ];
        let session = Session {
            temporary: true,
            secrets: secrets.clone().held(),
            host: "equipo".into(),
            username: "ana".into(),
            ..Default::default()
        };
        // Ni al guardar el árbol ni en una traza.
        let json = serde_json::to_string(&session).unwrap();
        assert!(!hidden.iter().any(|s| json.contains(s)), "{json}");
        assert!(
            !json.contains("temporary") && !json.contains("temporal"),
            "{json}"
        );
        let shown = format!("{session:?}");
        assert!(!hidden.iter().any(|s| shown.contains(s)), "{shown}");
        assert!(shown.contains("Secrets(oculto)"), "{shown}");

        // Y una sesión que se lee del disco nunca es temporal.
        let back: Session = serde_json::from_str(&json).unwrap();
        assert!(!back.temporary && back.secrets.is_none());

        assert!(Secrets::default().is_empty());
        assert!(Secrets::default().held().is_none());
        // Con uno solo basta para que haya algo que llevar.
        let mut only_totp = Secrets::default();
        only_totp.totp = secrets.totp.clone();
        assert!(only_totp.held().is_some());
    }

    #[test]
    fn the_password_that_worked_replaces_the_one_that_did_not() {
        let mut typed = Secrets::default();
        typed.password = "la mala".into();
        let session = Session {
            temporary: true,
            secrets: typed.held(),
            ..Default::default()
        };
        // La usan también las demás pestañas de la misma conexión.
        let other_tab = session.clone();
        let password = |session: &Session| session.secrets.as_ref().unwrap().password();
        assert_eq!(password(&session), "la mala");
        session.secrets.as_ref().unwrap().accepted("la buena");
        assert_eq!(password(&session), "la buena");
        assert_eq!(password(&other_tab), "la buena");
        // Si vuelve a cambiar, la última.
        other_tab.secrets.as_ref().unwrap().accepted("la nueva");
        assert_eq!(password(&session), "la nueva");
        assert!(!format!("{session:?}").contains("la nueva"));

        // Quien la dejó sin escribir quiere que se le pregunte cada vez.
        let nothing = Secrets::default();
        nothing.accepted("la buena");
        assert!(nothing.password().is_empty());
        assert!(nothing.held().is_none());
    }
}
