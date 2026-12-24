//! «Conectar con todos»: abrir de una vez los equipos de una carpeta o de
//! una vista guardada, de cuatro en cuatro.
//!
//! Aquí está lo que no depende de la ventana: qué equipos salen en la lista
//! y cómo se abre cada uno ([`list`]), y el reparto de la tanda ([`Batch`]):
//! a quién le toca, si hay sitio, qué pasa al parar y qué se cuenta al
//! acabar. Quien abre las pestañas y mira cómo van es la aplicación (en
//! `ui::connect_all_view`).

use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::i18n::tr;
use crate::model::{Node, Protocol, Session, Tree};
use crate::tags::Found;
use crate::trf;
use crate::views::View;

/// Equipos que se conectan a la vez, como mucho: hasta que uno no entra o
/// falla, no empieza el siguiente.
pub const AT_ONCE: usize = 4;

/// Lo que se espera a un equipo que ni entra ni falla: el que acepta la
/// conexión y se queda callado no tiene por qué fallar nunca, y con cuatro
/// así la tanda no seguiría.
pub const PATIENCE: Duration = Duration::from_secs(60);

/// A partir de cuántos equipos se pide una segunda pulsación.
pub const CONFIRM_FROM: usize = 20;

/// Equipos que se nombran, como mucho, al contar cuáles no han entrado, y
/// caracteres que ocupan sus nombres: la lista entera tiene que caber en una
/// fila del panel de actividad (que recorta lo que pase de
/// [`crate::activity::MAX_TEXT`], y un nombre a medias no se sabría tapar en
/// el modo presentación).
const MAX_NAMED: usize = 8;
const MAX_LIST: usize = 105;

/// Caracteres que se enseñan del motivo de un fallo (viene del servidor).
const MAX_REASON: usize = 100;

// ----------------------------------------------------------------------
// Qué equipos hay
// ----------------------------------------------------------------------

/// Cómo se abre un equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opens {
    /// Un terminal en su pestaña: SSH, Telnet y serie.
    Terminal,
    /// El explorador de ficheros en su pestaña: SFTP y FTP.
    Files,
    /// Un escritorio en su pestaña: VNC y RDP integrado.
    Desktop,
    /// Un programa de fuera: el cliente RDP del sistema.
    Outside,
    /// De ninguna manera: esta edición no lleva su protocolo.
    Nowhere,
}

impl Opens {
    /// `embedded_rdp`: esta edición lleva el cliente RDP integrado y los
    /// ajustes no lo apagan.
    pub fn of(session: &Session, embedded_rdp: bool) -> Self {
        match session.protocol {
            Protocol::Ssh | Protocol::Telnet | Protocol::Serial => Opens::Terminal,
            Protocol::Ftp if !crate::HAS_FTP => Opens::Nowhere,
            Protocol::Sftp | Protocol::Ftp => Opens::Files,
            Protocol::Rdp if !(session.rdp.embedded && embedded_rdp) => Opens::Outside,
            Protocol::Rdp | Protocol::Vnc => Opens::Desktop,
        }
    }

    /// Se abre en una pestaña de GodRemote.
    pub fn in_a_tab(self) -> bool {
        matches!(self, Opens::Terminal | Opens::Files | Opens::Desktop)
    }
}

/// De dónde salen los equipos.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// Una carpeta, con sus subcarpetas.
    Folder(Uuid),
    /// Los que cumplen una vista guardada, estén en la carpeta que estén.
    View(View),
}

/// Un equipo de la lista.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub id: Uuid,
    pub name: String,
    /// La subcarpeta en la que está, desde la carpeta elegida («» si está
    /// directamente en ella); en una vista, desde la raíz del árbol.
    pub folder: String,
    /// `usuario@host:puerto`, con el usuario que hereda de su carpeta.
    pub target: String,
    pub protocol: Protocol,
    pub opens: Opens,
    /// Está en la vista solo por lo que dicen sus notas.
    pub only_in_notes: bool,
}

/// Cuántos equipos hay en una carpeta, con sus subcarpetas.
pub fn count(nodes: &[Node]) -> usize {
    nodes
        .iter()
        .map(|node| match node {
            Node::Session(_) => 1,
            Node::Folder(folder) => count(&folder.children),
        })
        .sum()
}

/// Los equipos de la carpeta o de la vista, en el orden del árbol.
pub fn list(tree: &Tree, source: &Source, embedded_rdp: bool) -> Vec<Listed> {
    let mut out = vec![];
    let mut add = |session: &Session, parent: Option<Uuid>, folder: &str, only_in_notes| {
        let session = tree.resolve(session, parent);
        out.push(Listed {
            id: session.id,
            name: session.display_name(),
            folder: folder.to_string(),
            target: session.target(),
            protocol: session.protocol,
            opens: Opens::of(&session, embedded_rdp),
            only_in_notes,
        });
    };
    match source {
        Source::Folder(id) => {
            if let Some(Node::Folder(folder)) = tree.find(*id) {
                let add = &mut |session: &Session, parent, path: &str| {
                    add(session, parent, path, false);
                };
                walk(&folder.children, Some(folder.id), "", add);
            }
        }
        Source::View(view) => {
            let found = Found::new(tree, &view.query);
            walk(&tree.nodes, None, "", &mut |session, parent, folder| {
                if found.contains(session.id) {
                    add(session, parent, folder, found.only_in_notes(session.id));
                }
            });
        }
    }
    out
}

/// Recorre los equipos de `nodes` diciendo de cada uno su carpeta y la ruta
/// legible hasta ella.
fn walk(
    nodes: &[Node],
    parent: Option<Uuid>,
    path: &str,
    each: &mut dyn FnMut(&Session, Option<Uuid>, &str),
) {
    for node in nodes {
        match node {
            Node::Session(session) => each(session, parent, path),
            Node::Folder(folder) => {
                let inside = if path.is_empty() {
                    folder.name.clone()
                } else {
                    format!("{path} / {}", folder.name)
                };
                walk(&folder.children, Some(folder.id), &inside, each);
            }
        }
    }
}

/// La pestaña de `open` lleva a donde se conectaría `wanted`: es el mismo
/// equipo y no ha cambiado de dirección ni de usuario desde que se abrió.
/// (Una conexión temporal no es de ningún equipo del árbol.)
pub fn same_place(open: &Session, wanted: &Session) -> bool {
    let (user, wanted_user) = (open.username.trim(), wanted.username.trim());
    open.id == wanted.id
        && !open.temporary
        && open.host.trim() == wanted.host.trim()
        && open.port == wanted.port
        // (Sin usuario en uno de los dos, lo puso el baúl o se preguntó.)
        && (user == wanted_user || user.is_empty() || wanted_user.is_empty())
        && (wanted.protocol != Protocol::Serial || open.serial.device == wanted.serial.device)
}

/// Para conectar puede hacer falta algo del baúl: la contraseña, la
/// passphrase, el segundo factor o los de sus saltos.
pub fn may_need_vault(session: &Session) -> bool {
    match session.protocol {
        Protocol::Serial => false,
        // (Telnet pregunta en el propio terminal: solo cuentan sus saltos.)
        Protocol::Telnet => !session.jumps.is_empty(),
        _ => true,
    }
}

// ----------------------------------------------------------------------
// La tanda
// ----------------------------------------------------------------------

/// En qué está un equipo de la tanda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Espera su turno.
    Queued,
    /// Conectando en una pestaña. `own`: la ha abierto la tanda (la que ya
    /// estaba no se cierra al parar).
    Connecting { tab: u64, own: bool },
    /// Pregunta algo en su propia pestaña: no ocupa sitio, pero la tanda no
    /// acaba hasta que se le conteste. `inside`: ya ha conectado (falta
    /// elegir la sesión de tmux).
    Choosing { tab: u64, own: bool, inside: bool },
    /// El programa de fuera espera a que se escriba la contraseña.
    Asking,
    /// Dentro. Sin pestaña, si se ha abierto en un programa de fuera.
    In { tab: Option<u64> },
    /// No ha entrado, y por qué. Con pestaña, también lo dice ella.
    Failed { tab: Option<u64>, why: String },
    /// Se ha cerrado su pestaña antes de que entrara.
    Closed,
    /// Se ha parado antes de que entrara.
    Stopped,
}

impl State {
    /// Ya no hay nada que esperar de él.
    fn is_over(&self) -> bool {
        matches!(
            self,
            State::In { .. } | State::Failed { .. } | State::Closed | State::Stopped
        )
    }
}

/// Lo que se ve ahora mismo en la pestaña de un equipo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    Connecting,
    /// Pregunta algo en ella: con `inside`, en qué sesión de tmux entrar; sin
    /// él, si se manda la contraseña por un FTP sin cifrar.
    Choosing {
        inside: bool,
    },
    In,
    Failed(String),
    /// La pestaña ya no está.
    Gone,
}

/// Un equipo de la tanda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub id: Uuid,
    pub name: String,
    pub state: State,
    /// Desde cuándo se le espera (véase [`Batch::give_up`]).
    since: Option<Instant>,
}

/// Una tanda: los equipos elegidos, en orden, y cómo va cada uno.
#[derive(Debug, Clone, Default)]
pub struct Batch {
    members: Vec<Member>,
    stopped: bool,
}

/// Lo que se cuenta al acabar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// El aviso; vacío si no hay nada que contar (se han cerrado a mano
    /// todas sus pestañas).
    pub text: String,
    /// Cuáles no han entrado, si hay alguno.
    pub failed: Option<String>,
}

impl Batch {
    pub fn new(hosts: impl IntoIterator<Item = (Uuid, String)>) -> Self {
        Self {
            members: hosts
                .into_iter()
                .map(|(id, name)| Member {
                    id,
                    name,
                    state: State::Queued,
                    since: None,
                })
                .collect(),
            stopped: false,
        }
    }

    pub fn members(&self) -> &[Member] {
        &self.members
    }

    pub fn total(&self) -> usize {
        self.members.len()
    }

    /// Los que ya han acabado, bien o mal.
    pub fn done(&self) -> usize {
        self.members.iter().filter(|m| m.state.is_over()).count()
    }

    /// Los que están conectando ahora mismo.
    fn busy(&self) -> usize {
        self.members
            .iter()
            .filter(|m| matches!(m.state, State::Connecting { .. } | State::Asking))
            .count()
    }

    /// Los que esperan su turno.
    pub fn queued(&self) -> impl Iterator<Item = &Member> {
        self.members.iter().filter(|m| m.state == State::Queued)
    }

    /// El siguiente al que le toca, si hay sitio.
    pub fn next(&self) -> Option<usize> {
        if self.stopped || self.busy() >= AT_ONCE {
            return None;
        }
        self.members.iter().position(|m| m.state == State::Queued)
    }

    pub fn set(&mut self, index: usize, state: State) {
        if let Some(member) = self.members.get_mut(index) {
            member.state = state;
        }
    }

    /// Pone al día los que estaban conectando con lo que se ve en su
    /// pestaña. También el que no había entrado: puede haberse arreglado en
    /// ella (la contraseña buena, «Reconectar») antes de que acaben los demás.
    pub fn look(&mut self, mut seen: impl FnMut(u64) -> Seen) {
        for member in &mut self.members {
            if let State::Failed { tab: Some(tab), .. } = member.state
                && seen(tab) == Seen::In
            {
                member.state = State::In { tab: Some(tab) };
            }
            let (State::Connecting { tab, own } | State::Choosing { tab, own, .. }) = member.state
            else {
                continue;
            };
            member.state = match seen(tab) {
                Seen::Connecting => State::Connecting { tab, own },
                Seen::Choosing { inside } => State::Choosing { tab, own, inside },
                Seen::In => State::In { tab: Some(tab) },
                Seen::Failed(why) => State::Failed {
                    tab: Some(tab),
                    why,
                },
                Seen::Gone => State::Closed,
            };
        }
    }

    /// Deja de esperar a los que llevan [`PATIENCE`] sin entrar ni fallar:
    /// se cuentan con los que no han entrado, aunque su pestaña siga
    /// intentándolo. `asking`: hay una pregunta en pantalla (contraseña,
    /// huella, baúl…). Mientras, el tiempo no corre: a quien se espera es al
    /// usuario.
    pub fn give_up(&mut self, now: Instant, asking: bool) {
        for member in &mut self.members {
            let State::Connecting { tab, .. } = member.state else {
                member.since = None;
                continue;
            };
            if asking {
                member.since = None;
                continue;
            }
            let since = *member.since.get_or_insert(now);
            if now.saturating_duration_since(since) >= PATIENCE {
                member.state = State::Failed {
                    tab: Some(tab),
                    why: tr("no contesta").into(),
                };
            }
        }
    }

    /// El que espera la contraseña de un programa de fuera, si lo hay.
    pub fn asking(&self) -> Option<usize> {
        self.members.iter().position(|m| m.state == State::Asking)
    }

    /// No empieza ninguno más. Devuelve las pestañas que hay que cerrar: las
    /// que abrió la tanda y aún no han conectado. Las que sí se quedan,
    /// aunque falte elegir su sesión de tmux.
    pub fn stop(&mut self) -> Vec<u64> {
        self.stopped = true;
        let mut unfinished = vec![];
        for member in &mut self.members {
            member.state = match member.state {
                State::Choosing {
                    tab, inside: true, ..
                } => State::In { tab: Some(tab) },
                State::Connecting { tab, own } | State::Choosing { tab, own, .. } => {
                    if own {
                        unfinished.push(tab);
                    }
                    State::Stopped
                }
                State::Queued | State::Asking => State::Stopped,
                _ => continue,
            };
        }
        unfinished
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    pub fn is_finished(&self) -> bool {
        self.members.iter().all(|m| m.state.is_over())
    }

    /// Las pestañas de la tanda que siguen esperando algo.
    pub fn waiting_tabs(&self) -> impl Iterator<Item = u64> {
        self.members.iter().filter_map(|m| match m.state {
            State::Connecting { tab, .. } | State::Choosing { tab, .. } => Some(tab),
            _ => None,
        })
    }

    /// Las pestañas que preguntan algo, en orden.
    pub fn asking_tabs(&self) -> impl Iterator<Item = u64> {
        self.members.iter().filter_map(|m| match m.state {
            State::Choosing { tab, .. } => Some(tab),
            _ => None,
        })
    }

    /// Lo único que falta es que el usuario conteste en alguna pestaña.
    pub fn only_answers_left(&self) -> bool {
        self.asking_tabs().next().is_some()
            && self
                .members
                .iter()
                .all(|m| m.state.is_over() || matches!(m.state, State::Choosing { .. }))
    }

    /// Las pestañas de los que han entrado, en orden.
    pub fn entered(&self) -> impl Iterator<Item = u64> {
        self.members.iter().filter_map(|m| match m.state {
            State::In { tab } => tab,
            _ => None,
        })
    }

    /// Las pestañas de los que no han entrado, en orden.
    pub fn failed_tabs(&self) -> impl Iterator<Item = u64> {
        self.members.iter().filter_map(|m| match m.state {
            State::Failed { tab, .. } => tab,
            _ => None,
        })
    }

    /// Los que han entrado, tengan pestaña o no.
    pub fn inside(&self) -> usize {
        self.members
            .iter()
            .filter(|m| matches!(m.state, State::In { .. }))
            .count()
    }

    /// Lo que está haciendo ahora, para el panel de actividad.
    pub fn doing(&self) -> String {
        let names = |wanted: fn(&State) -> bool| -> Vec<String> {
            self.members
                .iter()
                .filter(|m| wanted(&m.state))
                .map(|m| m.name.clone())
                .collect()
        };
        let connecting = names(|s| matches!(s, State::Connecting { .. } | State::Asking));
        if !connecting.is_empty() {
            return trf!("Conectando: {lista}", lista = enumerate(&connecting));
        }
        let choosing = names(|s| matches!(s, State::Choosing { .. }));
        if !choosing.is_empty() {
            return trf!(
                "Falta contestar en su pestaña: {lista}",
                lista = enumerate(&choosing)
            );
        }
        String::new()
    }

    /// El único aviso de la tanda, al acabar. `typing`: los terminales en
    /// los que se ha quedado escribiendo a la vez, si se pidió.
    pub fn report(&self, typing: usize) -> Report {
        let (inside, total) = (self.inside(), self.total());
        let failed = self.failures();
        let mut parts = vec![];
        if self.stopped {
            parts.push(trf!(
                "Parado: conectado con {n} de {total} equipos.",
                n = inside,
                total
            ));
        } else if inside == total {
            parts.push(match self.members.as_slice() {
                [only] => trf!("Conectado con {equipo}.", equipo = only.name),
                _ => trf!("Conectado con los {n} equipos.", n = total),
            });
        } else if inside > 0 {
            parts.push(trf!(
                "Conectado con {n} de {total} equipos.",
                n = inside,
                total
            ));
        }
        let failed_list = (!failed.is_empty()).then(|| enumerate(&failed));
        if let Some(list) = &failed_list {
            parts.push(match failed.len() {
                1 => trf!("No ha entrado {equipo}.", equipo = list),
                n if n == total => trf!(
                    "No ha entrado ninguno de los {n} equipos: {lista}.",
                    n,
                    lista = list
                ),
                _ => trf!("No han entrado: {lista}.", lista = list),
            });
        }
        if typing > 1 {
            parts.push(trf!("Lo que escribas en uno va a los {n}.", n = typing));
        }
        Report {
            text: parts.join(" "),
            failed: failed_list,
        }
    }

    /// Los que no han entrado, por su nombre. De uno solo se dice por qué;
    /// de varios, solo de los que no han dejado una pestaña donde leerlo.
    fn failures(&self) -> Vec<String> {
        let failed: Vec<(&str, Option<u64>, &str)> = self
            .members
            .iter()
            .filter_map(|m| match &m.state {
                State::Failed { tab, why } => Some((m.name.as_str(), *tab, why.as_str())),
                _ => None,
            })
            .collect();
        let only = failed.len() == 1;
        failed
            .into_iter()
            .map(|(name, tab, why)| {
                if only || tab.is_none() {
                    format!("{name} ({})", reason(why))
                } else {
                    name.to_string()
                }
            })
            .collect()
    }
}

/// Unos cuantos nombres en una frase, sin que se haga eterna: los que caben
/// y cuántos quedan.
fn enumerate(names: &[String]) -> String {
    let mut shown = 0;
    let mut length = 0;
    for name in names.iter().take(MAX_NAMED) {
        length += name.chars().count() + 2;
        if shown > 0 && length > MAX_LIST {
            break;
        }
        shown += 1;
    }
    let list = names[..shown].join(", ");
    match names.len() - shown {
        0 => list,
        more => trf!("{lista} y {n} más", lista = list, n = more),
    }
}

/// El motivo de un fallo en una sola línea, saneado y sin el punto final (la
/// frase en la que va ya lo pone).
fn reason(why: &str) -> String {
    let line = why.lines().map(str::trim).find(|line| !line.is_empty());
    match line {
        Some(line) => crate::containers::shown(line.trim_end_matches('.'), MAX_REASON),
        None => tr("la conexión se ha cerrado").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(count: usize) -> Batch {
        Batch::new((1..=count).map(|n| (Uuid::from_u128(n as u128), format!("web-{n:02}"))))
    }

    /// Lo que hace la aplicación en cada paso: abrir todos los que quepan.
    /// La pestaña de cada equipo lleva su mismo número (empezando en cero).
    fn open_all_that_fit(batch: &mut Batch) -> Vec<u64> {
        let mut opened = vec![];
        while let Some(index) = batch.next() {
            let tab = index as u64;
            batch.set(index, State::Connecting { tab, own: true });
            opened.push(tab);
        }
        opened
    }

    fn session(name: &str, protocol: Protocol) -> Session {
        Session {
            name: name.into(),
            host: format!("{name}.example.org"),
            username: "root".into(),
            protocol,
            ..Default::default()
        }
    }

    #[test]
    fn four_at_a_time_and_the_next_one_waits_for_a_free_place() {
        let mut batch = batch(10);
        assert_eq!(open_all_that_fit(&mut batch), [0, 1, 2, 3]);
        // Mientras no pase nada, no empieza ninguno más.
        batch.look(|_| Seen::Connecting);
        assert_eq!(batch.next(), None);
        assert_eq!((batch.done(), batch.total()), (0, 10));

        // Uno entra y otro falla: dos sitios libres, dos nuevos.
        batch.look(|tab| match tab {
            1 => Seen::In,
            3 => Seen::Failed("Connection refused".into()),
            _ => Seen::Connecting,
        });
        assert_eq!(open_all_that_fit(&mut batch), [4, 5]);
        assert_eq!(batch.done(), 2);

        // El primero tarda mucho: los demás siguen pasando por los otros
        // tres sitios, y la tanda no acaba hasta que él conteste.
        for _ in 0..10 {
            batch.look(|tab| match tab {
                0 => Seen::Connecting,
                3 => Seen::Failed("Connection refused".into()),
                _ => Seen::In,
            });
            assert!(open_all_that_fit(&mut batch).len() < AT_ONCE);
        }
        assert_eq!(batch.done(), 9);
        assert!(!batch.is_finished());
        assert_eq!(batch.waiting_tabs().collect::<Vec<_>>(), [0]);
        batch.look(|_| Seen::Failed("tiempo agotado".into()));
        assert!(batch.is_finished());
        assert_eq!(batch.entered().count(), 8);
        assert_eq!(batch.failed_tabs().collect::<Vec<_>>(), [0, 3]);
    }

    #[test]
    fn closing_a_tab_halfway_frees_its_place_and_is_not_a_failure() {
        let mut batch = batch(6);
        open_all_that_fit(&mut batch);
        batch.look(|tab| {
            if tab == 2 {
                Seen::Gone
            } else {
                Seen::Connecting
            }
        });
        assert_eq!(batch.members()[2].state, State::Closed);
        assert_eq!(open_all_that_fit(&mut batch), [4]);
        batch.look(|_| Seen::In);
        open_all_that_fit(&mut batch);
        batch.look(|_| Seen::In);
        assert!(batch.is_finished());
        // La cerró quien la abrió: se cuenta, pero no como un fallo.
        let report = batch.report(0);
        assert_eq!(report.text, "Conectado con 5 de 6 equipos.");
        assert_eq!(report.failed, None);
    }

    #[test]
    fn a_host_fixed_in_its_tab_before_the_end_has_got_in() {
        let mut batch = batch(3);
        open_all_that_fit(&mut batch);
        // La pestaña de la primera, con la segunda aún conectando.
        let mut look = |first: Seen| {
            batch.look(|tab| match tab {
                0 => first.clone(),
                1 => Seen::Connecting,
                _ => Seen::In,
            });
            let failed: Vec<u64> = batch.failed_tabs().collect();
            (batch.entered().collect::<Vec<u64>>(), failed)
        };
        let refused = || Seen::Failed("Autenticación fallida".into());
        assert_eq!(look(refused()), (vec![2], vec![0]));
        // Se vuelve a intentar en ella: si no entra, sigue como estaba.
        assert_eq!(look(Seen::Connecting), (vec![2], vec![0]));
        assert_eq!(look(refused()), (vec![2], vec![0]));
        // Si entra, es una más: se escribe en ella como en las demás.
        assert_eq!(look(Seen::In), (vec![0, 2], vec![]));
        batch.look(|_| Seen::In);
        assert!(batch.is_finished());
        let report = batch.report(0);
        assert_eq!(report.text, "Conectado con los 3 equipos.");
        assert_eq!(report.failed, None);
    }

    #[test]
    fn a_question_in_its_own_tab_does_not_hold_the_queue_but_holds_the_end() {
        let mut batch = batch(5);
        open_all_that_fit(&mut batch);
        let look = |tab| match tab {
            0 => Seen::Choosing { inside: true },
            _ => Seen::In,
        };
        batch.look(look);
        assert_eq!(open_all_that_fit(&mut batch), [4]);
        // Aún hay uno conectando: no es solo cosa del usuario.
        assert!(!batch.only_answers_left());
        batch.look(look);
        assert!(!batch.is_finished() && batch.only_answers_left());
        assert_eq!(batch.asking_tabs().collect::<Vec<_>>(), [0]);
        assert_eq!(
            batch.doing(),
            "Falta contestar en su pestaña: web-01",
            "{:?}",
            batch.members()
        );
        // Al contestar, vuelve a conectar un momento.
        batch.look(|_| Seen::Connecting);
        assert!(!batch.only_answers_left());
        assert_eq!(batch.doing(), "Conectando: web-01");
        batch.look(|_| Seen::In);
        assert!(batch.is_finished() && batch.doing().is_empty());
        assert!(!batch.only_answers_left());
    }

    #[test]
    fn a_silent_host_does_not_hold_its_place_forever() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let mut batch = batch(6);
        open_all_that_fit(&mut batch);
        batch.give_up(at(0), false);
        // Sin prisa: hasta que no se acaba la paciencia, sigue en su sitio.
        batch.look(|tab| if tab < 2 { Seen::Connecting } else { Seen::In });
        batch.give_up(at(59), false);
        assert_eq!(batch.waiting_tabs().collect::<Vec<_>>(), [0, 1]);
        assert_eq!(open_all_that_fit(&mut batch), [4, 5]);

        // Con una pregunta en pantalla el tiempo no corre, y al contestarla
        // empieza de nuevo.
        batch.give_up(at(70), true);
        batch.give_up(at(71), false);
        batch.give_up(at(130), false);
        assert_eq!(batch.waiting_tabs().count(), 4);
        batch.look(|tab| if tab == 0 { Seen::Connecting } else { Seen::In });
        batch.give_up(at(131), false);

        // Se cuenta con los que no han entrado, y la tanda acaba.
        assert!(batch.is_finished());
        assert_eq!(batch.failed_tabs().collect::<Vec<_>>(), [0]);
        assert_eq!(
            batch.report(0).text,
            "Conectado con 5 de 6 equipos. No ha entrado web-01 (no contesta)."
        );
        // El que pregunta en su pestaña no está callado.
        let mut asking = Batch::new([(Uuid::from_u128(1), "ftp".into())]);
        open_all_that_fit(&mut asking);
        asking.look(|_| Seen::Choosing { inside: false });
        asking.give_up(at(0), false);
        asking.give_up(at(500), false);
        assert!(!asking.is_finished());
    }

    #[test]
    fn stopping_leaves_what_is_open_and_drops_the_rest() {
        let mut batch = batch(9);
        open_all_that_fit(&mut batch);
        // Una estaba ya abierta de antes, conectando: no es de la tanda.
        batch.set(2, State::Connecting { tab: 2, own: false });
        let look = |tab| match tab {
            0 | 6 => Seen::In,
            // Le falta elegir la sesión de tmux: ya ha conectado.
            1 => Seen::Choosing { inside: true },
            // Pregunta antes de mandar la contraseña: aún no.
            3 => Seen::Choosing { inside: false },
            _ => Seen::Connecting,
        };
        batch.look(look);
        assert_eq!(open_all_that_fit(&mut batch), [4, 5, 6]);
        batch.look(look);
        // Se cierran las que abrió y no han conectado; ni las que ya están
        // dentro ni la que no abrió.
        assert_eq!(batch.stop(), [3, 4, 5]);
        assert!(batch.is_stopped() && batch.is_finished());
        assert_eq!(batch.next(), None);
        assert_eq!(batch.entered().collect::<Vec<_>>(), [0, 1, 6]);
        assert_eq!(
            batch.report(0),
            Report {
                text: "Parado: conectado con 3 de 9 equipos.".into(),
                failed: None,
            }
        );
        // Y lo que diga después una pestaña ya no cambia nada.
        batch.look(|_| Seen::In);
        assert_eq!(batch.entered().count(), 3);
    }

    #[test]
    fn the_end_is_told_once_naming_only_those_that_did_not_get_in() {
        let failed = |tab: Option<u64>, why: &str| State::Failed {
            tab,
            why: why.into(),
        };
        let inside = |tab| State::In { tab: Some(tab) };

        // Todos dentro, o uno solo.
        let mut all = batch(3);
        (0..3).for_each(|n| all.set(n, inside(n as u64)));
        assert_eq!(all.report(0).text, "Conectado con los 3 equipos.");
        assert_eq!(
            all.report(3).text,
            "Conectado con los 3 equipos. Lo que escribas en uno va a los 3."
        );
        let mut one = batch(1);
        one.set(0, inside(0));
        assert_eq!(one.report(0).text, "Conectado con web-01.");

        // Uno no: con su motivo, en una línea y sin dos puntos finales.
        all.set(1, failed(Some(1), "  Connection refused.\nmás detalle"));
        assert_eq!(
            all.report(2),
            Report {
                text: "Conectado con 2 de 3 equipos. No ha entrado web-02 (Connection refused). \
                       Lo que escribas en uno va a los 2."
                    .into(),
                failed: Some("web-02 (Connection refused)".into()),
            }
        );
        // Varios: los nombres. El motivo está en su pestaña, salvo el del
        // que no la tiene.
        all.set(2, failed(None, "No existe /dev/ttyUSB0"));
        assert_eq!(
            all.report(0).text,
            "Conectado con 1 de 3 equipos. No han entrado: web-02, web-03 (No existe \
             /dev/ttyUSB0)."
        );
        // Ninguno.
        all.set(0, failed(Some(0), ""));
        assert_eq!(
            all.report(0).text,
            "No ha entrado ninguno de los 3 equipos: web-01, web-02, web-03 (No existe \
             /dev/ttyUSB0)."
        );
        // Y uno solo, sin un motivo que contar.
        one.set(0, failed(Some(0), ""));
        assert_eq!(
            one.report(0).text,
            "No ha entrado web-01 (la conexión se ha cerrado)."
        );
    }

    #[test]
    fn many_names_are_cut_by_the_name_so_they_fit_in_a_row() {
        let failed = |tab| State::Failed {
            tab: Some(tab),
            why: "x".into(),
        };
        let mut many = batch(40);
        (0..40).for_each(|n| many.set(n, failed(n as u64)));
        many.set(39, State::In { tab: Some(39) });
        let list = many.report(0).failed.unwrap();
        assert!(list.starts_with("web-01, web-02"), "{list}");
        assert!(list.ends_with("web-08 y 31 más"), "{list}");
        assert!(list.chars().count() <= crate::activity::MAX_TEXT, "{list}");

        // Con nombres largos caben menos, pero siempre enteros: uno a medias
        // no se sabría tapar en el modo presentación.
        let long = |n: u32| format!("servidor-de-aplicaciones-{n}.produccion.example.org");
        let mut long_names = Batch::new((1..=12).map(|n| (Uuid::from_u128(n as u128), long(n))));
        (0..12).for_each(|n| long_names.set(n, failed(n as u64)));
        let list = long_names.report(0).failed.unwrap();
        assert!(list.chars().count() <= crate::activity::MAX_TEXT, "{list}");
        assert_eq!(list, format!("{}, {} y 10 más", long(1), long(2)));
    }

    #[test]
    fn closing_every_tab_by_hand_has_nothing_to_tell() {
        let mut batch = batch(2);
        open_all_that_fit(&mut batch);
        batch.look(|_| Seen::Gone);
        assert!(batch.is_finished());
        assert_eq!(batch.report(0).text, "");
        // Con alguno que sí falló, se cuenta ese.
        batch.set(
            0,
            State::Failed {
                tab: Some(0),
                why: "x".into(),
            },
        );
        assert_eq!(batch.report(0).text, "No ha entrado web-01 (x).");
    }

    #[test]
    fn an_empty_batch_is_already_finished() {
        let batch = batch(0);
        assert!(batch.is_finished() && batch.next().is_none());
        assert_eq!((batch.done(), batch.total()), (0, 0));
    }

    /// Una carpeta con equipos de todo tipo y una subcarpeta.
    fn tree() -> (Tree, Uuid, Uuid) {
        let mut tree = Tree::default();
        let clients = tree.add_folder(None, "Clientes");
        let acme = tree.add_folder(Some(clients), "ACME");
        let racks = tree.add_folder(Some(acme), "Armarios");
        if let Some(Node::Folder(folder)) = tree.find_mut(clients) {
            folder.defaults.username = "admin".into();
            folder.defaults.tags = vec!["producción".into()];
        }
        let mut inherits = session("web-01", Protocol::Ssh);
        inherits.username.clear();
        tree.upsert_session(Some(clients), inherits);
        let mut external = session("win-01", Protocol::Rdp);
        external.rdp.embedded = false;
        tree.upsert_session(Some(clients), external);
        let mut desktop = session("win-02", Protocol::Rdp);
        desktop.rdp.embedded = true;
        tree.upsert_session(Some(acme), desktop);
        tree.upsert_session(Some(acme), session("ficheros", Protocol::Sftp));
        let mut serial = session("consola", Protocol::Serial);
        serial.serial.device = "/dev/ttyUSB0".into();
        tree.upsert_session(Some(racks), serial);
        tree.upsert_session(None, session("suelto", Protocol::Vnc));
        (tree, clients, acme)
    }

    #[test]
    fn a_folder_lists_every_host_inside_and_where_it_is() {
        let (tree, clients, acme) = tree();
        let hosts = list(&tree, &Source::Folder(clients), true);
        let shown: Vec<(&str, &str, Opens)> = hosts
            .iter()
            .map(|h| (h.name.as_str(), h.folder.as_str(), h.opens))
            .collect();
        // En el orden en que se ven en el árbol, y las subcarpetas desde la
        // carpeta elegida.
        assert_eq!(
            shown,
            [
                ("consola", "ACME / Armarios", Opens::Terminal),
                ("win-02", "ACME", Opens::Desktop),
                ("ficheros", "ACME", Opens::Files),
                ("web-01", "", Opens::Terminal),
                ("win-01", "", Opens::Outside),
            ]
        );
        // Con el usuario que hereda, que es con el que se conecta.
        let web = hosts.iter().find(|h| h.name == "web-01").unwrap();
        assert_eq!(web.target, "admin@web-01.example.org:22");
        // La cuenta del menú es la de la lista.
        let folder = |id| match tree.find(id) {
            Some(Node::Folder(folder)) => count(&folder.children),
            _ => 0,
        };
        assert_eq!((folder(clients), folder(acme)), (5, 3));
        assert_eq!(hosts.len(), 5);
        assert_eq!(list(&tree, &Source::Folder(acme), true).len(), 3);

        // Sin el cliente integrado (la otra edición, o apagado en los
        // ajustes), todos los RDP se abren fuera.
        let hosts = list(&tree, &Source::Folder(clients), false);
        let outside = |h: &&Listed| h.opens == Opens::Outside;
        assert_eq!(hosts.iter().filter(outside).count(), 2);
    }

    #[test]
    fn an_empty_or_missing_folder_lists_nothing() {
        let mut tree = Tree::default();
        let empty = tree.add_folder(None, "Vacía");
        tree.add_folder(Some(empty), "También");
        assert!(list(&tree, &Source::Folder(empty), true).is_empty());
        assert_eq!(count(&tree.nodes), 0);
        assert!(list(&tree, &Source::Folder(Uuid::from_u128(7)), true).is_empty());
    }

    #[test]
    fn a_view_lists_its_hosts_wherever_they_are() {
        let (mut tree, ..) = tree();
        let mut tagged = session("db-01", Protocol::Ssh);
        tagged.tags = vec!["producción".into()];
        tree.upsert_session(None, tagged);
        // Los de la carpeta (que da la etiqueta) y el suelto que la lleva;
        // no el suelto que no.
        let view = Source::View(View::new("Producción", "#producción"));
        let hosts = list(&tree, &view, true);
        let names: Vec<(&str, &str)> = hosts
            .iter()
            .map(|h| (h.name.as_str(), h.folder.as_str()))
            .collect();
        // (Aquí la carpeta es la ruta entera.)
        assert_eq!(
            names,
            [
                ("consola", "Clientes / ACME / Armarios"),
                ("win-02", "Clientes / ACME"),
                ("ficheros", "Clientes / ACME"),
                ("web-01", "Clientes"),
                ("win-01", "Clientes"),
                ("db-01", ""),
            ]
        );
        assert!(list(&tree, &Source::View(View::new("Nada", "#nadie")), true).is_empty());

        // De los que salen solo por sus notas, se sabe; en una carpeta están
        // todos por estar en ella.
        let mut noted = session("app-07", Protocol::Ssh);
        noted.notes = "Reserva de db-01".into();
        tree.upsert_session(None, noted);
        let by_notes = |source| {
            let hosts = list(&tree, &source, true);
            let shown = hosts.into_iter().map(|h| (h.name, h.only_in_notes));
            shown.collect::<Vec<_>>()
        };
        assert_eq!(
            by_notes(Source::View(View::new("Bases", "db-01"))),
            [("db-01".to_string(), false), ("app-07".to_string(), true)]
        );
        let folder = tree.nodes[0].id();
        assert!(
            by_notes(Source::Folder(folder))
                .iter()
                .all(|(_, only)| !only)
        );
    }

    #[test]
    fn ftp_opens_only_where_the_edition_has_it() {
        let ftp = Opens::of(&session("ftp", Protocol::Ftp), true);
        assert_eq!(ftp.in_a_tab(), crate::HAS_FTP);
        assert_eq!(ftp == Opens::Nowhere, !crate::HAS_FTP);
        assert!(!Opens::Outside.in_a_tab());
    }

    #[test]
    fn an_open_tab_is_reused_only_if_it_leads_to_the_same_place() {
        let host = session("web-01", Protocol::Ssh);
        assert!(same_place(&host, &host));
        // Otro equipo, aunque sea la misma dirección.
        let mut other = host.clone();
        other.id = Uuid::new_v4();
        assert!(!same_place(&other, &host));
        // El mismo, pero su ficha ha cambiado desde que se abrió.
        let mut moved = host.clone();
        moved.host = "10.0.0.9".into();
        assert!(!same_place(&host, &moved));
        let mut other_user = host.clone();
        other_user.username = "admin".into();
        assert!(!same_place(&host, &other_user));
        // Sin usuario en la ficha: lo puso el baúl o se preguntó.
        other_user.username.clear();
        assert!(same_place(&host, &other_user));
        // Una conexión temporal no es del árbol.
        let mut temporary = host.clone();
        temporary.temporary = true;
        assert!(!same_place(&temporary, &host));
        // Un puerto serie, por su dispositivo.
        let serial = session("consola", Protocol::Serial);
        let mut another = serial.clone();
        another.serial.device = "/dev/ttyUSB7".into();
        assert!(same_place(&serial, &serial) && !same_place(&serial, &another));
    }

    #[test]
    fn the_vault_matters_only_to_what_can_keep_a_secret() {
        for protocol in Protocol::ALL {
            let host = session("x", protocol);
            assert_eq!(
                may_need_vault(&host),
                !matches!(protocol, Protocol::Serial | Protocol::Telnet),
                "{protocol:?}"
            );
        }
        let mut telnet = session("x", Protocol::Telnet);
        telnet.jumps = vec![Uuid::from_u128(1)];
        assert!(may_need_vault(&telnet));
    }
}
