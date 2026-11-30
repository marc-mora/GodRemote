//! Árbol de equipos: el color de cada carpeta y equipo (propio o heredado
//! de la carpeta más cercana que tenga uno), las marcas de protocolo y de
//! salto, y dónde se puede soltar lo que se arrastra.
//!
//! Soltar sigue las mismas reglas que «Mover a»: una carpeta no va dentro
//! de sí misma ni de una hija, y lo que no se puede mover (carpetas
//! compartidas, lo generado por una carpeta de inventario) tampoco se
//! suelta. Lo que depende de esas carpetas lo dice quien llama.

use std::collections::HashMap;

use uuid::Uuid;

use crate::mark;
use crate::model::{Node, Protocol, Session, Tree};
use crate::theme::Rgb;
use crate::trf;

// ----------------------------------------------------------------------
// Colores y marcas
// ----------------------------------------------------------------------

/// Color con el que se marca un nodo del árbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shade {
    pub color: Rgb,
    /// Es suyo; si no, lo hereda de la carpeta más cercana que tiene uno.
    pub own: bool,
}

/// Cómo se llega a un equipo que conecta a través de saltos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// Equipos por los que pasa, en orden: el primero es el más cercano a
    /// nosotros. Incluye los saltos que necesita cada salto.
    pub hops: Vec<String>,
    /// Carpeta de la que hereda los saltos (`None`: son suyos).
    pub folder: Option<String>,
    /// Por qué no se puede llegar así (un salto que ya no existe, un
    /// bucle…), si no se puede.
    pub problem: Option<String>,
}

impl Route {
    /// Texto emergente de la marca de salto: «Por salto: a ➡ b», y de qué
    /// carpeta salen los saltos si son heredados.
    pub fn describe(&self) -> String {
        let mut text = trf!("Por salto: {hops}", hops = self.hops.join(" ➡ "));
        if let Some(folder) = &self.folder {
            text.push('\n');
            text.push_str(&trf!("Saltos de la carpeta «{folder}»", folder));
        }
        if let Some(problem) = &self.problem {
            text.push('\n');
            text.push_str(&format!("⚠ {problem}"));
        }
        text
    }
}

/// Lo que el árbol pinta de cada nodo, calculado de una vez para todo él.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Look {
    shades: HashMap<Uuid, Shade>,
    routes: HashMap<Uuid, Route>,
    /// Algún equipo tiene color (propio o de su carpeta).
    hosts_colored: bool,
}

impl Look {
    pub fn build(tree: &Tree) -> Self {
        /// Lo que una carpeta pasa a lo que contiene.
        #[derive(Clone, Copy)]
        struct Above<'a> {
            parent: Option<Uuid>,
            color: Option<Rgb>,
            /// Los saltos de la carpeta más cercana que los define.
            jumps: Option<&'a [Uuid]>,
        }
        fn shade(own: Option<Rgb>, above: Option<Rgb>) -> Option<Shade> {
            match (own, above) {
                (Some(color), _) => Some(Shade { color, own: true }),
                (None, Some(color)) => Some(Shade { color, own: false }),
                (None, None) => None,
            }
        }
        fn walk<'a>(tree: &Tree, nodes: &'a [Node], above: Above<'a>, look: &mut Look) {
            for node in nodes {
                match node {
                    Node::Folder(f) => {
                        if let Some(shade) = shade(f.defaults.color, above.color) {
                            look.shades.insert(f.id, shade);
                        }
                        let inner = Above {
                            parent: Some(f.id),
                            color: f.defaults.color.or(above.color),
                            jumps: f.defaults.jumps.as_deref().or(above.jumps),
                        };
                        walk(tree, &f.children, inner, look);
                    }
                    Node::Session(s) => {
                        if let Some(shade) = shade(s.color, above.color) {
                            look.shades.insert(s.id, shade);
                            look.hosts_colored = true;
                        }
                        // (Lo caro, solo para los que tienen saltos.)
                        let jumps = match above.jumps {
                            Some(jumps) if s.inherit_jumps => jumps,
                            _ => &s.jumps,
                        };
                        if jumps.iter().any(|j| *j != s.id)
                            && let Some(route) = route(tree, s, above.parent)
                        {
                            look.routes.insert(s.id, route);
                        }
                    }
                }
            }
        }
        let mut look = Look::default();
        let top = Above {
            parent: None,
            color: None,
            jumps: None,
        };
        walk(tree, &tree.nodes, top, &mut look);
        look
    }

    /// Color de un nodo: el suyo o el de su carpeta.
    pub fn shade(&self, id: Uuid) -> Option<Shade> {
        self.shades.get(&id).copied()
    }

    /// Por dónde conecta un equipo, si lo hace a través de saltos.
    pub fn route(&self, id: Uuid) -> Option<&Route> {
        self.routes.get(&id)
    }

    /// Algún equipo lleva color: las filas de los equipos dejan sitio para
    /// el punto, para que sus nombres queden alineados.
    pub fn hosts_colored(&self) -> bool {
        self.hosts_colored
    }
}

/// Los saltos de un equipo situado en `parent`, como los usa al conectar
/// (propios o de su carpeta), con el camino completo.
pub fn route(tree: &Tree, session: &Session, parent: Option<Uuid>) -> Option<Route> {
    let resolved = tree.resolve(session, parent);
    if resolved.jumps.is_empty() {
        return None;
    }
    let folder = if session.inherit_jumps {
        tree.inherited(parent).jumps.map(|(folder, _)| folder)
    } else {
        None
    };
    let name = |id: &Uuid| {
        tree.session(*id)
            .map(Session::display_name)
            .unwrap_or_else(|| "?".to_string())
    };
    Some(match tree.jump_path(&resolved) {
        Ok(path) => Route {
            hops: path.iter().map(Session::display_name).collect(),
            folder,
            problem: None,
        },
        // Sin camino posible: los saltos que tiene, y por qué no vale.
        Err(problem) => Route {
            hops: resolved.jumps.iter().map(name).collect(),
            folder,
            problem: Some(problem),
        },
    })
}

/// Etiqueta corta del protocolo para la marca del árbol: nada para SSH,
/// que es lo normal.
pub fn protocol_mark(protocol: Protocol) -> Option<&'static str> {
    (protocol != Protocol::Ssh).then(|| protocol.label())
}

/// Marca de los equipos que conectan a través de saltos (un carácter que
/// tienen todas las letras: las comillas latinas se usan en toda la
/// interfaz).
pub const JUMP_MARK: &str = "»";

// ----------------------------------------------------------------------
// Arrastrar y soltar
// ----------------------------------------------------------------------

/// Dónde se suelta lo que se arrastra, según lo que hay bajo el puntero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    /// Justo antes de este nodo, en su misma carpeta.
    Before(Uuid),
    /// Justo después de este nodo, en su misma carpeta.
    After(Uuid),
    /// Dentro de esta carpeta (o en la raíz), al final.
    Into(Option<Uuid>),
    /// Dentro de esta carpeta, al principio.
    First(Uuid),
}

/// Qué hay en una fila del árbol, para saber dónde cae lo que se suelta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Host,
    /// La cabecera de una carpeta, abierta o cerrada.
    Folder {
        open: bool,
    },
    /// El «(vacía)» de una carpeta sin nada.
    Empty,
}

/// El sitio que corresponde a una fila según la altura del puntero en ella
/// (`t`: 0 arriba, 1 abajo). En un equipo, antes o después de él; en una
/// carpeta, la franja de arriba es antes de ella, la del medio es dentro y
/// la de abajo, después (o el principio de dentro, si está abierta y sus
/// hijos se ven debajo).
pub fn spot_in_row(id: Uuid, kind: RowKind, t: f32) -> Spot {
    match kind {
        RowKind::Host if t < 0.5 => Spot::Before(id),
        RowKind::Host => Spot::After(id),
        RowKind::Folder { .. } if t < 0.25 => Spot::Before(id),
        RowKind::Folder { open: true } if t > 0.75 => Spot::First(id),
        RowKind::Folder { open: false } if t > 0.75 => Spot::After(id),
        RowKind::Folder { .. } | RowKind::Empty => Spot::Into(Some(id)),
    }
}

/// Una carpeta (o la raíz) y una posición entre sus hijos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub parent: Option<Uuid>,
    pub index: usize,
}

/// Hijos de una carpeta, o de la raíz.
fn children(tree: &Tree, parent: Option<Uuid>) -> Option<&[Node]> {
    match parent {
        None => Some(&tree.nodes),
        Some(id) => match tree.find(id)? {
            Node::Folder(f) => Some(&f.children),
            Node::Session(_) => None,
        },
    }
}

fn children_mut(tree: &mut Tree, parent: Option<Uuid>) -> Option<&mut Vec<Node>> {
    match parent {
        None => Some(&mut tree.nodes),
        Some(id) => match tree.find_mut(id)? {
            Node::Folder(f) => Some(&mut f.children),
            Node::Session(_) => None,
        },
    }
}

impl Spot {
    /// La carpeta y la posición que corresponden a este sitio.
    pub fn place(self, tree: &Tree) -> Option<Place> {
        let beside = |id: Uuid, after: bool| {
            let parent = tree.parent_of(id);
            let index = children(tree, parent)?.iter().position(|n| n.id() == id)?;
            Some(Place {
                parent,
                index: index + usize::from(after),
            })
        };
        match self {
            Spot::Before(id) => beside(id, false),
            Spot::After(id) => beside(id, true),
            Spot::Into(parent) => Some(Place {
                parent,
                index: children(tree, parent)?.len(),
            }),
            Spot::First(folder) => {
                children(tree, Some(folder))?;
                Some(Place {
                    parent: Some(folder),
                    index: 0,
                })
            }
        }
    }
}

/// Por qué no se puede soltar algo en un sitio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Lo arrastrado o el destino ya no existen.
    Missing,
    /// Una carpeta no puede ir dentro de sí misma ni de una hija.
    IntoItself,
    /// Lo arrastrado no se puede mover (carpeta compartida, inventario…).
    Locked,
    /// En la carpeta de destino no se puede meter nada.
    Closed,
}

impl Refusal {
    /// El aviso para el usuario (sin traducir: se traduce al enseñarlo).
    pub fn message(self) -> &'static str {
        match self {
            Refusal::Missing => mark!("Lo que arrastrabas ya no está en el árbol"),
            Refusal::IntoItself => mark!("No se puede mover una carpeta dentro de sí misma"),
            Refusal::Locked => mark!("Esto no se puede mover"),
            Refusal::Closed => mark!("En esa carpeta no se puede meter nada"),
        }
    }
}

/// Si `id` se puede soltar dentro de `parent` (`None` = raíz).
/// `movable` dice si un nodo se puede mover y `accepts`, si en una carpeta
/// se puede meter algo (las carpetas compartidas y las de inventario no).
pub fn check(
    tree: &Tree,
    id: Uuid,
    parent: Option<Uuid>,
    movable: impl Fn(Uuid) -> bool,
    accepts: impl Fn(Uuid) -> bool,
) -> Result<(), Refusal> {
    if tree.find(id).is_none() {
        return Err(Refusal::Missing);
    }
    if let Some(folder) = parent {
        if !matches!(tree.find(folder), Some(Node::Folder(_))) {
            return Err(Refusal::Missing);
        }
        if tree.is_inside(id, folder) {
            return Err(Refusal::IntoItself);
        }
    }
    if !movable(id) {
        return Err(Refusal::Locked);
    }
    if parent.is_some_and(|folder| !accepts(folder)) {
        return Err(Refusal::Closed);
    }
    Ok(())
}

/// Mueve `id` a la posición `index` entre los hijos de `parent` (`None` =
/// raíz); `index` cuenta con el nodo aún en su sitio, como se ve al
/// arrastrarlo. Devuelve `Ok(false)` si ya estaba ahí.
pub fn move_to(
    tree: &mut Tree,
    id: Uuid,
    parent: Option<Uuid>,
    index: usize,
) -> Result<bool, Refusal> {
    check(tree, id, parent, |_| true, |_| true)?;
    let from = tree.parent_of(id);
    let at = children(tree, from)
        .and_then(|nodes| nodes.iter().position(|n| n.id() == id))
        .ok_or(Refusal::Missing)?;
    let mut index = index;
    if from == parent {
        // Al sacarlo, lo que iba detrás sube un puesto.
        if at < index {
            index -= 1;
        }
        if at == index {
            return Ok(false);
        }
    }
    let node = tree.remove(id).ok_or(Refusal::Missing)?;
    let Some(nodes) = children_mut(tree, parent) else {
        // (No pasa: `check` ha visto la carpeta, que no está dentro.)
        tree.insert(from, node);
        return Err(Refusal::Missing);
    };
    let index = index.min(nodes.len());
    nodes.insert(index, node);
    Ok(true)
}

/// Un nodo (carpeta o equipo) para el texto que acompaña al puntero.
pub fn drag_label(tree: &Tree, id: Uuid) -> Option<String> {
    Some(match tree.find(id)? {
        Node::Folder(f) => format!("📁 {}", f.name),
        Node::Session(s) => format!("{} {}", s.protocol.icon(), s.display_name()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Folder, FolderDefaults};

    fn session(name: &str) -> Session {
        Session {
            name: name.into(),
            host: "example.org".into(),
            username: "root".into(),
            ..Default::default()
        }
    }

    fn folder(tree: &mut Tree, parent: Option<Uuid>, name: &str) -> Uuid {
        tree.add_folder(parent, name)
    }

    fn defaults(tree: &mut Tree, id: Uuid) -> &mut FolderDefaults {
        match tree.find_mut(id) {
            Some(Node::Folder(Folder { defaults, .. })) => defaults,
            _ => panic!("no es una carpeta"),
        }
    }

    fn names(tree: &Tree, parent: Option<Uuid>) -> Vec<String> {
        children(tree, parent)
            .unwrap()
            .iter()
            .map(Node::name)
            .collect()
    }

    #[test]
    fn colors_are_inherited_from_the_nearest_colored_folder() {
        let red = Rgb::hex(0xd9453c);
        let green = Rgb::hex(0x4fae5b);
        let blue = Rgb::hex(0x3f8fd9);
        let mut tree = Tree::default();
        let prod = folder(&mut tree, None, "Producción");
        let web = folder(&mut tree, Some(prod), "Web");
        let db = folder(&mut tree, Some(prod), "Bases de datos");
        let plain = folder(&mut tree, None, "Sin color");
        defaults(&mut tree, prod).color = Some(red);
        defaults(&mut tree, db).color = Some(green);
        let a = session("a");
        let mut b = session("b");
        b.color = Some(blue);
        let c = session("c");
        let d = session("d");
        let (a_id, b_id, c_id, d_id) = (a.id, b.id, c.id, d.id);
        tree.upsert_session(Some(web), a);
        tree.upsert_session(Some(web), b);
        tree.upsert_session(Some(db), c);
        tree.upsert_session(Some(plain), d);

        let look = Look::build(&tree);
        let own = |color| Some(Shade { color, own: true });
        let inherited = |color| Some(Shade { color, own: false });
        assert_eq!(look.shade(prod), own(red));
        // Una subcarpeta sin color lleva, hueco, el de arriba.
        assert_eq!(look.shade(web), inherited(red));
        assert_eq!(look.shade(db), own(green));
        assert_eq!(look.shade(plain), None);
        assert_eq!(look.shade(a_id), inherited(red));
        assert_eq!(look.shade(b_id), own(blue));
        // La carpeta más cercana con color manda.
        assert_eq!(look.shade(c_id), inherited(green));
        assert_eq!(look.shade(d_id), None);
        assert!(look.hosts_colored());
        // Lo mismo que usan las pestañas al conectar.
        for id in [a_id, b_id, c_id, d_id] {
            assert_eq!(
                look.shade(id).map(|s| s.color),
                tree.resolved_session(id).unwrap().color
            );
        }
        // Sin colores, las filas no dejan hueco para el punto.
        assert!(!Look::build(&Tree::default()).hosts_colored());
    }

    #[test]
    fn colors_travel_in_shared_folders() {
        // Un color es inofensivo: se publica y se recibe tal cual.
        let mut tree = Tree::default();
        let team = folder(&mut tree, None, "Equipo");
        defaults(&mut tree, team).color = Some(Rgb::hex(0x8c8c8c));
        let mut host = session("web");
        host.color = Some(Rgb::hex(0x9a63d6));
        tree.upsert_session(Some(team), host);
        let Some(Node::Folder(mut shared)) = tree.find(team).cloned() else {
            panic!("no es una carpeta");
        };
        crate::share::clean(&mut shared).unwrap();
        assert_eq!(shared.defaults.color, Some(Rgb::hex(0x8c8c8c)));
        let Node::Session(host) = &shared.children[0] else {
            panic!("no es un equipo");
        };
        assert_eq!(host.color, Some(Rgb::hex(0x9a63d6)));
    }

    #[test]
    fn jump_mark_text_with_inherited_jumps() {
        let mut tree = Tree::default();
        let bastion = session("bastion");
        let mut inner = session("interno");
        inner.jumps = vec![bastion.id];
        let (bastion_id, inner_id) = (bastion.id, inner.id);
        tree.upsert_session(None, bastion);
        tree.upsert_session(None, inner);
        let prod = folder(&mut tree, None, "Producción");
        let web = folder(&mut tree, Some(prod), "Web");
        defaults(&mut tree, prod).jumps = Some(vec![inner_id]);

        // Hereda los saltos de «Producción» desde una subcarpeta; el salto
        // necesita a su vez otro, que va delante.
        let mut heir = session("web-01");
        heir.inherit_jumps = true;
        // Sin heredar: los suyos.
        let mut own = session("web-02");
        own.jumps = vec![bastion_id];
        // Hereda, pero la carpeta no define saltos: conexión directa.
        let mut loose = session("suelto");
        loose.inherit_jumps = true;
        // Marca heredar, pero tiene los suyos y la carpeta no da: los suyos.
        let mut kept = session("propio");
        kept.inherit_jumps = true;
        kept.jumps = vec![bastion_id];
        let ids = [heir.id, own.id, loose.id, kept.id];
        tree.upsert_session(Some(web), heir);
        tree.upsert_session(Some(web), own);
        tree.upsert_session(None, loose);
        tree.upsert_session(None, kept);

        let look = Look::build(&tree);
        let route = look.route(ids[0]).unwrap();
        assert_eq!(route.hops, ["bastion", "interno"]);
        assert_eq!(route.folder.as_deref(), Some("Producción"));
        assert_eq!(
            route.describe(),
            "Por salto: bastion ➡ interno\nSaltos de la carpeta «Producción»"
        );
        let route = look.route(ids[1]).unwrap();
        assert_eq!(route.describe(), "Por salto: bastion");
        assert_eq!(look.route(ids[2]), None);
        assert_eq!(look.route(ids[3]).unwrap().describe(), "Por salto: bastion");
        assert_eq!(look.route(inner_id).unwrap().hops, ["bastion"]);
        assert_eq!(look.route(bastion_id), None);

        // Un salto que ya no existe: se dice, sin perder la marca.
        tree.remove(bastion_id);
        let look = Look::build(&tree);
        let route = look.route(inner_id).unwrap();
        assert_eq!(route.hops, ["?"]);
        assert!(route.describe().starts_with("Por salto: ?\n⚠ "));
    }

    #[test]
    fn protocol_marks_only_for_what_is_not_ssh() {
        assert_eq!(protocol_mark(Protocol::Ssh), None);
        assert_eq!(protocol_mark(Protocol::Rdp), Some("RDP"));
        assert_eq!(protocol_mark(Protocol::Serial), Some("Serie"));
        assert_eq!(protocol_mark(Protocol::Sftp), Some("SFTP"));
    }

    #[test]
    fn valid_drop_targets() {
        let mut tree = Tree::default();
        let a = folder(&mut tree, None, "A");
        let b = folder(&mut tree, Some(a), "B");
        let c = folder(&mut tree, Some(b), "C");
        let other = folder(&mut tree, None, "Otra");
        let s = session("s");
        let sid = s.id;
        tree.upsert_session(Some(b), s);
        let all = |_| true;

        // Una carpeta no va dentro de sí misma ni de una hija o nieta.
        for target in [a, b, c] {
            assert_eq!(
                check(&tree, a, Some(target), all, all),
                Err(Refusal::IntoItself)
            );
        }
        assert_eq!(check(&tree, a, Some(other), all, all), Ok(()));
        assert_eq!(check(&tree, a, None, all, all), Ok(()));
        assert_eq!(check(&tree, c, Some(a), all, all), Ok(()));
        // Un equipo no es una carpeta.
        assert_eq!(check(&tree, a, Some(sid), all, all), Err(Refusal::Missing));
        assert_eq!(
            check(&tree, Uuid::new_v4(), None, all, all),
            Err(Refusal::Missing)
        );
        // Lo que no se puede mover (compartido, de inventario) no se suelta,
        // ni se mete nada en una carpeta cerrada.
        assert_eq!(
            check(&tree, sid, Some(other), |id| id != sid, all),
            Err(Refusal::Locked)
        );
        assert_eq!(
            check(&tree, sid, Some(other), all, |f| f != other),
            Err(Refusal::Closed)
        );
        // A la raíz siempre se puede, si se puede mover.
        assert_eq!(check(&tree, sid, None, all, |_| false), Ok(()));

        // Los sitios, en carpeta y posición.
        assert_eq!(
            Spot::Before(b).place(&tree),
            Some(Place {
                parent: Some(a),
                index: 0
            })
        );
        assert_eq!(
            Spot::After(sid).place(&tree),
            Some(Place {
                parent: Some(b),
                index: 2
            })
        );
        assert_eq!(
            Spot::Into(None).place(&tree),
            Some(Place {
                parent: None,
                index: 2
            })
        );
        assert_eq!(
            Spot::First(other).place(&tree),
            Some(Place {
                parent: Some(other),
                index: 0
            })
        );
        assert_eq!(Spot::First(sid).place(&tree), None);
        assert_eq!(Spot::Before(Uuid::new_v4()).place(&tree), None);
    }

    #[test]
    fn where_a_row_drops() {
        let id = Uuid::new_v4();
        let host = RowKind::Host;
        assert_eq!(spot_in_row(id, host, 0.2), Spot::Before(id));
        assert_eq!(spot_in_row(id, host, 0.8), Spot::After(id));
        for open in [false, true] {
            let kind = RowKind::Folder { open };
            assert_eq!(spot_in_row(id, kind, 0.1), Spot::Before(id));
            assert_eq!(spot_in_row(id, kind, 0.5), Spot::Into(Some(id)));
        }
        // Abajo de una carpeta abierta, lo primero de dentro; de una
        // cerrada, lo siguiente.
        let open = RowKind::Folder { open: true };
        assert_eq!(spot_in_row(id, open, 0.9), Spot::First(id));
        let closed = RowKind::Folder { open: false };
        assert_eq!(spot_in_row(id, closed, 0.9), Spot::After(id));
        assert_eq!(spot_in_row(id, RowKind::Empty, 0.1), Spot::Into(Some(id)));
    }

    #[test]
    fn move_to_places_and_reorders() {
        let mut tree = Tree::default();
        let f = folder(&mut tree, None, "F");
        let [x, y, z] = ["x", "y", "z"].map(session);
        let (xi, yi, zi) = (x.id, y.id, z.id);
        tree.upsert_session(Some(f), x);
        tree.upsert_session(Some(f), y);
        tree.upsert_session(Some(f), z);
        let loose = session("suelto");
        let li = loose.id;
        tree.upsert_session(None, loose);

        // Reordenar dentro de la carpeta: el índice cuenta con él en su sitio.
        assert_eq!(move_to(&mut tree, xi, Some(f), 3), Ok(true));
        assert_eq!(names(&tree, Some(f)), ["y", "z", "x"]);
        assert_eq!(move_to(&mut tree, xi, Some(f), 0), Ok(true));
        assert_eq!(names(&tree, Some(f)), ["x", "y", "z"]);
        // Soltarlo justo antes o después de sí mismo no cambia nada.
        for index in [0, 1] {
            assert_eq!(move_to(&mut tree, xi, Some(f), index), Ok(false));
        }
        assert_eq!(names(&tree, Some(f)), ["x", "y", "z"]);
        // Entre dos de otra carpeta.
        let place = Spot::After(yi).place(&tree).unwrap();
        assert_eq!(move_to(&mut tree, li, place.parent, place.index), Ok(true));
        assert_eq!(names(&tree, Some(f)), ["x", "y", "suelto", "z"]);
        assert_eq!(tree.parent_of(li), Some(f));
        // A la raíz, al final.
        let place = Spot::Into(None).place(&tree).unwrap();
        assert_eq!(move_to(&mut tree, zi, place.parent, place.index), Ok(true));
        assert_eq!(names(&tree, None), ["F", "z"]);
        // Un índice de más va al final.
        assert_eq!(move_to(&mut tree, xi, None, 99), Ok(true));
        assert_eq!(names(&tree, None), ["F", "z", "x"]);
        // Una carpeta dentro de sí misma: no, y el árbol no cambia.
        let before = tree.clone();
        assert_eq!(move_to(&mut tree, f, Some(f), 0), Err(Refusal::IntoItself));
        assert_eq!(tree, before);
    }
}
