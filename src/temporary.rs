//! Conexiones temporales: equipos que no están en el árbol y no dejan
//! rastro.
//!
//! Una conexión temporal es una [`crate::model::Session`] con
//! `temporary = true` que nunca se guarda: no entra en el árbol, ni en los
//! recientes (véase [`crate::recents::QuickHost::of`]), ni en las pestañas
//! que se reabren al arrancar o en un espacio de trabajo (que solo guardan
//! equipos del árbol).
//!
//! Sus secretos (la contraseña, la passphrase o la clave privada pegada) no
//! van al baúl: viven aquí, en memoria, mientras la pestaña está abierta, y
//! se borran de la memoria al cerrarla.

use std::sync::Arc;

use zeroize::Zeroize;

/// Secretos de una conexión temporal. Solo en memoria: no se serializan
/// nunca (el campo de la sesión es `#[serde(skip)]`), no se enseñan (su
/// `Debug` los tapa) y se borran al soltarlos.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secrets {
    pub password: String,
    pub passphrase: String,
    /// Texto de la clave privada pegada en la ficha.
    pub private_key: String,
}

/// Los secretos de una conexión temporal, compartidos por las copias de la
/// sesión (las pestañas, los saltos) sin repetirlos en memoria.
pub type Held = Option<Arc<Secrets>>;

impl Secrets {
    /// `true` si no hay ningún secreto que llevar.
    pub fn is_empty(&self) -> bool {
        self.password.is_empty() && self.passphrase.is_empty() && self.private_key.is_empty()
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
            passphrase: String::new(),
            private_key: String::new(),
        };
        assert!(!secrets.is_empty());
        assert_eq!(format!("{secrets:?}"), "Secrets(oculto)");
        let session = Session {
            temporary: true,
            secrets: secrets.clone().held(),
            host: "equipo".into(),
            username: "ana".into(),
            ..Default::default()
        };
        // Ni al guardar el árbol ni en una traza.
        let json = serde_json::to_string(&session).unwrap();
        assert!(!json.contains("la contraseña"), "{json}");
        assert!(
            !json.contains("temporary") && !json.contains("temporal"),
            "{json}"
        );
        let shown = format!("{session:?}");
        assert!(!shown.contains("la contraseña"), "{shown}");
        assert!(shown.contains("Secrets(oculto)"), "{shown}");

        // Y una sesión que se lee del disco nunca es temporal.
        let back: Session = serde_json::from_str(&json).unwrap();
        assert!(!back.temporary && back.secrets.is_none());

        assert!(Secrets::default().is_empty());
        assert!(Secrets::default().held().is_none());
    }
}
