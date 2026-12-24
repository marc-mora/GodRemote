//! Por qué no ha salido bien una descarga o una instalación. Lo que se
//! guarda en disco es un código fijo (el texto depende del idioma); el
//! detalle técnico va aparte.

use crate::i18n::tr;
use crate::update_check::{Failed, Reason, clean};

use super::manifest::Refused;

/// Largo máximo del detalle.
const MAX_DETAIL: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    // --- Al bajarla ---------------------------------------------------------
    /// No se ha podido hablar con el servidor (los motivos de la consulta de
    /// versiones).
    Net(Reason),
    /// Se estaba hablando con él y se ha cortado.
    Cut,
    /// El fichero no está (todavía).
    Missing,
    /// La descarga lleva a un sitio que no es GitHub.
    Redirect,
    /// Lo que se ha bajado no vale (véase [`Refused`]).
    Refused(Refused),
    /// El paquete no mide lo que dice la firma, o su SHA-256 es otro.
    Damaged,
    /// No se ha podido guardar en la carpeta de datos.
    Disk,
    /// No queda sitio en el disco.
    Full,
    // --- Al instalarla ------------------------------------------------------
    /// El paquete no se puede abrir.
    Package,
    /// El programa nuevo no contesta lo que debe.
    Program,
    /// El sistema no deja cambiar el programa donde está.
    Folder,
    /// No se ha podido abrir el instalador.
    Launch,
    /// El instalador no ha terminado.
    Installer,
    /// El programa nuevo se cerró nada más abrirse.
    Crashed,
    /// No se sabe.
    Unknown,
}

/// Los de instalar, que son los que se recuerdan entre arranques.
const REMEMBERED: [(Trouble, &str); 9] = [
    (Trouble::Refused(Refused::Signature), "firma"),
    (Trouble::Damaged, "suma"),
    (Trouble::Full, "lleno"),
    (Trouble::Package, "paquete"),
    (Trouble::Program, "programa"),
    (Trouble::Folder, "carpeta"),
    (Trouble::Launch, "abrir_instalador"),
    (Trouble::Installer, "instalador"),
    (Trouble::Crashed, "se_cierra"),
];

impl Trouble {
    /// Con qué código se guarda.
    pub fn code(self) -> &'static str {
        REMEMBERED
            .iter()
            .find(|(trouble, _)| *trouble == self)
            .map_or("otro", |(_, code)| code)
    }

    pub fn from_code(code: &str) -> Self {
        REMEMBERED
            .iter()
            .find(|(_, known)| *known == code)
            .map_or(Trouble::Unknown, |(trouble, _)| *trouble)
    }

    /// Qué ha pasado, para completar una frase.
    pub fn describe(self) -> &'static str {
        match self {
            Trouble::Net(reason) => reason.describe(),
            Trouble::Cut => tr("la conexión se cortó a medias"),
            Trouble::Missing => tr("esa versión no trae lo que hace falta para instalarse sola"),
            Trouble::Redirect => tr("la descarga lleva a un sitio que no es GitHub"),
            Trouble::Refused(Refused::Signature) => {
                tr("la firma no es la de GodRemote, así que no se instala")
            }
            Trouble::Refused(Refused::NewerFormat) => {
                tr("esa versión hay que instalarla a mano esta vez")
            }
            Trouble::Refused(Refused::Malformed) => {
                tr("no se entiende el fichero que describe esa versión")
            }
            Trouble::Refused(Refused::Version) => tr("lo publicado es de otra versión"),
            Trouble::Refused(Refused::NoPackage) => {
                tr("esa versión no trae el paquete de esta copia")
            }
            Trouble::Damaged => tr("el paquete ha llegado incompleto o estropeado"),
            Trouble::Disk => tr("no se ha podido guardar en la carpeta de datos de GodRemote"),
            Trouble::Full => tr("no queda sitio en el disco"),
            Trouble::Package => tr("no se ha podido abrir el paquete"),
            Trouble::Program => tr("el programa nuevo no funciona en este equipo"),
            Trouble::Folder => tr("el sistema no ha dejado cambiar el programa donde está"),
            Trouble::Launch => tr("no se ha podido abrir el instalador"),
            Trouble::Installer => tr("el instalador no terminó"),
            Trouble::Crashed => tr("la versión nueva se cerraba nada más abrirse"),
            Trouble::Unknown => tr("no se sabe por qué"),
        }
    }
}

/// Un intento que no ha salido bien, con su detalle técnico.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub trouble: Trouble,
    pub detail: String,
}

impl Failure {
    pub fn new(trouble: Trouble, detail: impl AsRef<str>) -> Self {
        Self {
            trouble,
            detail: clean(detail.as_ref(), MAX_DETAIL),
        }
    }

    /// Un error del sistema al escribir. El disco lleno se dice aparte.
    pub fn io(trouble: Trouble, error: &std::io::Error) -> Self {
        let full = matches!(
            error.kind(),
            std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded
        );
        Self::new(
            if full { Trouble::Full } else { trouble },
            error.to_string(),
        )
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.trouble.describe())?;
        if !self.detail.is_empty() {
            write!(f, " ({})", self.detail)?;
        }
        Ok(())
    }
}

impl From<Failed> for Failure {
    fn from(failed: Failed) -> Self {
        Self {
            trouble: Trouble::Net(failed.reason),
            detail: failed.detail,
        }
    }
}

impl From<Refused> for Failure {
    fn from(refused: Refused) -> Self {
        Self::new(Trouble::Refused(refused), "")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_remembered_survives_a_restart() {
        for (trouble, code) in REMEMBERED {
            assert_eq!(trouble.code(), code);
            assert_eq!(Trouble::from_code(code), trouble);
            assert!(!trouble.describe().is_empty());
        }
        // Lo que solo pasa al bajar, y lo que apunte una versión posterior.
        assert_eq!(Trouble::Missing.code(), "otro");
        assert_eq!(Trouble::from_code("otro"), Trouble::Unknown);
        assert_eq!(Trouble::from_code("algo de la 0.20"), Trouble::Unknown);
    }

    #[test]
    fn a_full_disk_is_told_apart() {
        let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
        assert_eq!(Failure::io(Trouble::Disk, &full).trouble, Trouble::Full);
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert_eq!(Failure::io(Trouble::Disk, &denied).trouble, Trouble::Disk);
        assert_eq!(
            Failure::io(Trouble::Folder, &denied).trouble,
            Trouble::Folder
        );
    }
}
