//! Soltar dentro de una carpeta del otro panel: adónde va lo que se arrastra
//! según lo que haya bajo el puntero, y la regla que impide copiar una
//! carpeta dentro de sí misma.
//!
//! Las listas de los paneles no enseñan la entrada `..` (para subir está el
//! botón `⬆` de la barra), pero si alguna vez la enseñaran, soltar encima
//! vale: es la carpeta superior. Un enlace que apunta a una carpeta sí se
//! ve en la lista como carpeta, y soltar encima deja las cosas donde el
//! enlace lleve: el destino lo resuelve el servidor, no esta vista.

use std::path::{Path, PathBuf};

use crate::i18n::tr;
use crate::sftp::{join_remote, parent_remote};
use crate::trf;

/// Dónde cae lo que se suelta en un panel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum DropSpot {
    /// En la carpeta que ve el panel: el hueco de la lista, una entrada que
    /// no es carpeta, la cabecera… (lo de siempre).
    #[default]
    Pane,
    /// Dentro de esa carpeta de la lista.
    Into(String),
    /// En la entrada `..`: la carpeta superior.
    Parent,
}

impl DropSpot {
    /// Qué pasaría al soltar encima de la entrada que hay bajo el puntero.
    pub(super) fn at(name: &str, is_dir: bool) -> Self {
        match name {
            ".." => Self::Parent,
            _ if is_dir => Self::Into(name.to_string()),
            // Un fichero no es destino: lo que se suelte encima va a la
            // carpeta del panel.
            _ => Self::Pane,
        }
    }

    /// `true` si el destino es una entrada de la lista y no la carpeta que
    /// ve el panel.
    pub(super) fn is_entry(&self) -> bool {
        !matches!(self, Self::Pane)
    }

    /// Carpeta remota de destino, partiendo de la que ve el panel.
    pub(super) fn remote(&self, current: &str) -> String {
        match self {
            Self::Pane => current.to_string(),
            Self::Into(name) => join_remote(current, name),
            Self::Parent => parent_remote(current),
        }
    }

    /// Carpeta de destino en este equipo.
    pub(super) fn local(&self, current: &Path) -> PathBuf {
        match self {
            Self::Pane => current.to_path_buf(),
            Self::Into(name) => current.join(name),
            Self::Parent => current.parent().unwrap_or(current).to_path_buf(),
        }
    }
}

/// Por qué no se puede copiar algo donde se ha soltado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum NoDrop {
    /// El destino es la misma carpeta de la que sale.
    SameFolder,
    /// El destino es esa carpeta que se arrastra, o algo que cuelga de ella.
    Inside(String),
}

impl NoDrop {
    /// Lo que se le dice al usuario.
    pub(super) fn text(&self) -> String {
        match self {
            Self::SameFolder => tr(
                "El origen y el destino son la misma carpeta del mismo servidor: no hay nada \
                 que copiar",
            )
            .to_string(),
            Self::Inside(name) => trf!("No se puede copiar «{name}» dentro de sí misma", name),
        }
    }
}

/// Comprueba que lo que se arrastra no vaya a su propia carpeta ni dentro
/// de sí mismo: sería copiar sin fin. Solo tiene sentido cuando los dos
/// paneles enseñan el mismo servidor; con dos servidores distintos, dos
/// rutas iguales son sitios distintos.
pub(super) fn self_copy(source_dir: &str, names: &[String], dest_dir: &str) -> Option<NoDrop> {
    if trim(source_dir) == trim(dest_dir) {
        return Some(NoDrop::SameFolder);
    }
    names.iter().find_map(|name| {
        let source = join_remote(source_dir, name);
        under(&source, dest_dir).then(|| NoDrop::Inside(name.clone()))
    })
}

/// Una ruta remota en forma comparable: sin las barras del final.
fn trim(path: &str) -> &str {
    let cut = path.trim_end_matches('/');
    if cut.is_empty() { "/" } else { cut }
}

/// `true` si `path` es `root` o algo que cuelga de ella.
fn under(root: &str, path: &str) -> bool {
    let (root, path) = (trim(root), trim(path));
    path == root
        || path
            .strip_prefix(root.trim_end_matches('/'))
            .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drop_spot_depends_on_what_is_under_the_pointer() {
        // Una carpeta: dentro de ella.
        assert_eq!(
            DropSpot::at("informes", true),
            DropSpot::Into("informes".into())
        );
        // Un enlace que apunta a una carpeta se ve como carpeta.
        assert_eq!(
            DropSpot::at("enlace-a-carpeta", true),
            DropSpot::Into("enlace-a-carpeta".into())
        );
        // Un fichero (o un enlace a un fichero) no es destino.
        assert_eq!(DropSpot::at("informe.pdf", false), DropSpot::Pane);
        // La carpeta superior.
        assert_eq!(DropSpot::at("..", false), DropSpot::Parent);
        assert_eq!(DropSpot::at("..", true), DropSpot::Parent);
        // Nombres que se parecen pero no lo son.
        assert_eq!(DropSpot::at("...", true), DropSpot::Into("...".into()));
        assert_eq!(DropSpot::at(".", true), DropSpot::Into(".".into()));
        assert!(!DropSpot::Pane.is_entry());
        assert!(DropSpot::Into("x".into()).is_entry() && DropSpot::Parent.is_entry());
    }

    #[test]
    fn the_destination_path_is_the_folder_under_the_pointer() {
        let spot = DropSpot::Into("informes".into());
        assert_eq!(spot.remote("/srv/datos"), "/srv/datos/informes");
        // Con barra al final no se duplica, y la raíz también vale.
        assert_eq!(spot.remote("/srv/datos/"), "/srv/datos/informes");
        assert_eq!(spot.remote("/"), "/informes");
        assert_eq!(
            spot.local(Path::new("/home/ana")),
            PathBuf::from("/home/ana/informes")
        );

        // Sobre un fichero o el hueco: la carpeta que ve el panel.
        assert_eq!(DropSpot::Pane.remote("/srv/datos"), "/srv/datos");
        assert_eq!(
            DropSpot::Pane.local(Path::new("/home/ana")),
            PathBuf::from("/home/ana")
        );

        // Sobre `..`: la carpeta de arriba (y en la raíz, la raíz).
        assert_eq!(DropSpot::Parent.remote("/srv/datos"), "/srv");
        assert_eq!(DropSpot::Parent.remote("/srv"), "/");
        assert_eq!(DropSpot::Parent.remote("/"), "/");
        assert_eq!(
            DropSpot::Parent.local(Path::new("/home/ana")),
            PathBuf::from("/home")
        );
        assert_eq!(DropSpot::Parent.local(Path::new("/")), PathBuf::from("/"));
    }

    #[test]
    fn nothing_can_be_copied_into_itself() {
        let names =
            |names: &[&str]| -> Vec<String> { names.iter().map(|n| n.to_string()).collect() };
        let copias = names(&["copias"]);

        // Dentro de sí misma, y dentro de una subcarpeta suya.
        assert_eq!(
            self_copy("/srv", &copias, "/srv/copias"),
            Some(NoDrop::Inside("copias".into()))
        );
        assert_eq!(
            self_copy("/srv", &copias, "/srv/copias/2024/enero"),
            Some(NoDrop::Inside("copias".into()))
        );
        // Basta con que lo sea uno de los elementos arrastrados.
        assert_eq!(
            self_copy("/srv", &names(&["notas.txt", "copias"]), "/srv/copias"),
            Some(NoDrop::Inside("copias".into()))
        );
        // La misma carpeta de origen: no hay nada que copiar.
        assert_eq!(self_copy("/srv", &copias, "/srv"), Some(NoDrop::SameFolder));
        assert_eq!(
            self_copy("/srv/", &copias, "/srv"),
            Some(NoDrop::SameFolder)
        );
        assert_eq!(self_copy("/", &copias, "/"), Some(NoDrop::SameFolder));

        // Lo que sí vale: otra rama, una carpeta hermana, o una cuyo nombre
        // empieza igual.
        assert_eq!(self_copy("/srv", &copias, "/otro"), None);
        assert_eq!(self_copy("/srv", &copias, "/srv/otras"), None);
        assert_eq!(self_copy("/srv", &copias, "/srv/copias-viejas"), None);
        assert_eq!(self_copy("/srv", &copias, "/srv/otras/copias"), None);
        // Y de la raíz hacia abajo, salvo que sea la propia carpeta.
        assert_eq!(
            self_copy("/", &copias, "/copias"),
            Some(NoDrop::Inside("copias".into()))
        );
        assert_eq!(self_copy("/", &copias, "/otras"), None);
    }
}
