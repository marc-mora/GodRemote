//! Modo presentación: tapar en la pantalla los nombres de los equipos, los
//! usuarios y las direcciones IP mientras se comparte la pantalla, se graba
//! un vídeo o se pide ayuda.
//!
//! Aquí vive lo común a los dos sitios que tapan nombres:
//!
//! - el **informe de diagnóstico**, que ya lo hacía (véase
//!   [`crate::diagnostics::Redactor`], que usa [`Kind`], [`Names`] y
//!   [`Known`] de aquí);
//! - la **interfaz entera**, cuando el modo presentación está puesto: un
//!   registro global ([`on`], [`set`]) con la correspondencia de cada
//!   nombre, que se calcula una vez y se guarda, porque esto se pinta
//!   sesenta veces por segundo.
//!
//! Tapar es cosa de pintar: ni el árbol, ni los ajustes, ni el baúl
//! cambian, y **lo que se manda a un servidor es siempre el dato de
//! verdad** (ninguna de estas funciones se usa al conectar). Tampoco cambia
//! lo que se copia al portapapeles ni lo que se escribe en un fichero: ahí
//! el usuario pide los datos de verdad.
//!
//! Las notas de los equipos no se tapan, porque puede haber cualquier cosa
//! en ellas (también contraseñas): con el modo puesto no se enseñan en
//! ningún sitio, y solo se dice que las hay (véase `crate::ui::notes_view`).
//!
//! Cada valor sale siempre con el mismo marcador mientras dure la
//! ejecución, aunque se quite y se vuelva a poner el modo: en una reunión
//! hay que poder seguir hablando de «equipo-3». Una dirección IP se tapa
//! con otra dirección (`10.0.0.3`, `fd00::3`), para que siga pareciendo una
//! dirección y no descuadre la interfaz; el equipo y su dirección llevan el
//! mismo número, así que `equipo-3` conecta a `10.0.0.3`.

use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::bitwarden::BitwardenRef;
use crate::keepass::KeePassRef;
use crate::model::{Node, Session, Tree};
use crate::trf;

#[cfg(test)]
mod tests;

/// Los nombres que se conocen y sus marcadores son de todo el proceso, así
/// que las pruebas que tocan el modo presentación van de una en una. Lo usan
/// también las pruebas de las ventanas que tapan nombres (véase
/// [`crate::ui::activity_view`]).
#[cfg(test)]
static LOCK: Mutex<()> = Mutex::new(());

/// Con el modo puesto.
#[cfg(test)]
pub(crate) fn presenting<T>(test: impl FnOnce() -> T) -> T {
    let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set(true);
    let out = test();
    set(false);
    drop(guard);
    out
}

/// Y sin él (que es como está mientras nadie lo ponga).
#[cfg(test)]
pub(crate) fn plain_mode<T>(test: impl FnOnce() -> T) -> T {
    let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set(false);
    let out = test();
    drop(guard);
    out
}

/// Marcas (invisibles) de un dato variable dentro de un texto: los nombres
/// que podrían confundirse con una palabra solo se tapan dentro de ellas
/// (véase [`crate::diagnostics::v`]).
pub const OPEN: char = '\u{2068}';
pub const CLOSE: char = '\u{2069}';

/// Qué es un valor que hay que tapar (decide su marcador).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Host,
    Ip,
    User,
    Folder,
    Path,
    /// El nombre de una entrada de KeePass o de Bitwarden.
    Entry,
    /// Lo que sigue son nombres que se inventa el usuario para sus cosas, y
    /// que pueden llevar el de un cliente que no esté en el árbol: una
    /// credencial del baúl…
    Credential,
    /// …una vista guardada (o la búsqueda que hace de nombre)…
    View,
    /// …un espacio de trabajo…
    Workspace,
    /// …y una pestaña rebautizada.
    Tab,
}

/// Cómo se nombra lo tapado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Naming {
    /// En el informe de diagnóstico, que es texto: `equipo-1`, `ip-1`…
    Report,
    /// En la pantalla: igual, pero una dirección se tapa con otra
    /// dirección, para que la interfaz no se descuadre.
    Screen,
}

impl Kind {
    fn placeholder(self, n: usize, naming: Naming, v6: bool) -> String {
        match self {
            Kind::Host => trf!("equipo-{n}", n),
            Kind::Ip if naming == Naming::Screen => fake_ip(n, v6),
            Kind::Ip => trf!("ip-{n}", n),
            Kind::User => trf!("usuario-{n}", n),
            Kind::Folder => trf!("carpeta-{n}", n),
            Kind::Path => trf!("ruta-{n}", n),
            Kind::Entry => trf!("entrada-{n}", n),
            Kind::Credential => trf!("credencial-{n}", n),
            Kind::View => trf!("vista-{n}", n),
            Kind::Workspace => trf!("espacio-{n}", n),
            Kind::Tab => trf!("pestaña-{n}", n),
        }
    }
}

/// Una dirección que no dice nada pero sigue pareciendo una dirección.
fn fake_ip(n: usize, v6: bool) -> String {
    if v6 {
        format!("fd00::{n:x}")
    } else {
        let n = n as u32;
        format!("10.{}.{}.{}", n >> 16 & 0xff, n >> 8 & 0xff, n & 0xff)
    }
}

/// Valores más cortos que esto solo se tapan donde se ve que son un nombre
/// (`a@`, `@b`, `b:22`, `b · c`): si no, se comerían palabras del texto.
const SHORT: usize = 3;

/// El marcador de cada valor: siempre el mismo, y nunca dos valores
/// distintos con el mismo.
pub struct Names {
    naming: Naming,
    /// Valor → (su número, su marcador).
    assigned: HashMap<(Kind, String), (usize, String)>,
    counts: HashMap<Kind, usize>,
}

impl Names {
    pub fn new(naming: Naming) -> Self {
        Self {
            naming,
            assigned: HashMap::new(),
            counts: HashMap::new(),
        }
    }

    /// Clave de un valor: los nombres y las direcciones no distinguen
    /// mayúsculas.
    fn key(kind: Kind, value: &str) -> (Kind, String) {
        match kind {
            Kind::Host | Kind::Ip => (kind, fold(value)),
            _ => (kind, value.to_string()),
        }
    }

    /// El marcador de este valor; si no tenía, se le da uno nuevo.
    pub fn marker(&mut self, kind: Kind, value: &str) -> String {
        self.assign(kind, value, None).1.clone()
    }

    /// Igual, pero con un número ya dado, para que un equipo y su dirección
    /// salgan con el mismo.
    pub fn numbered(&mut self, kind: Kind, value: &str, n: usize) -> String {
        self.assign(kind, value, Some(n)).1.clone()
    }

    /// El número de este valor (si no tenía, se le da uno).
    pub fn number(&mut self, kind: Kind, value: &str) -> usize {
        self.assign(kind, value, None).0
    }

    fn assign(&mut self, kind: Kind, value: &str, n: Option<usize>) -> &(usize, String) {
        let key = Self::key(kind, value);
        if !self.assigned.contains_key(&key) {
            let n = n.unwrap_or_else(|| self.next(kind));
            let marker = kind.placeholder(n, self.naming, is_v6(value));
            self.assigned.insert(key.clone(), (n, marker));
        }
        &self.assigned[&key]
    }

    /// Un número nuevo para un valor de este tipo.
    pub fn next(&mut self, kind: Kind) -> usize {
        let count = self.counts.entry(kind).or_default();
        *count += 1;
        *count
    }
}

/// `true` si el valor es una dirección IPv6 (`[::1]` incluido).
fn is_v6(value: &str) -> bool {
    matches!(parse_ip(value), Some(IpAddr::V6(_)))
}

/// `true` si no hay nada que tapar: esta máquina misma (`localhost`,
/// `127.0.0.1`, `::1`, `0.0.0.0`), que no dice quién es nadie y, tapada,
/// solo confunde.
pub fn nothing_to_hide(value: &str) -> bool {
    let value = value.trim();
    value.eq_ignore_ascii_case("localhost")
        || parse_ip(value).is_some_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

/// Un valor conocido.
struct Value {
    /// En minúsculas (véase [`fold`]): los nombres se reconocen se escriban
    /// como se escriban.
    folded: String,
    /// Su primera letra, para descartar deprisa los demás.
    first: char,
    kind: Kind,
}

/// Los valores que hay que tapar, del más largo al más corto: así
/// «web.ejemplo.com» se reconoce entero antes que «web».
#[derive(Default)]
pub struct Known {
    values: Vec<Value>,
    /// Lo mismo, en minúsculas, para preguntar por uno suelto.
    kinds: HashMap<String, Kind>,
    /// Y como están escritos: «ACME» y «Acme» son dos carpetas distintas,
    /// aunque en `values` solo haga falta una.
    written: HashSet<String>,
}

impl Known {
    pub fn new(values: &[(Kind, String)]) -> Self {
        let mut known = Self::default();
        for (kind, value) in values {
            known.add(*kind, value);
        }
        known
    }

    /// Añade un valor. Devuelve `true` si no estaba (escrito así).
    pub fn add(&mut self, kind: Kind, value: &str) -> bool {
        let value = value.trim();
        // Se pregunta en cada fotograma por todo el árbol: lo ya sabido no
        // puede costar más que esta búsqueda.
        if value.is_empty() || self.written.contains(value) {
            return false;
        }
        self.written.insert(value.to_string());
        let folded = fold(value);
        let Some(first) = folded.chars().next() else {
            return false;
        };
        // Un nombre de equipo que es una dirección se tapa como dirección.
        let kind = match kind {
            Kind::Host if parse_ip(value).is_some() => Kind::Ip,
            other => other,
        };
        // Manda el primero que lo dijo: si no, un equipo y una carpeta que
        // se llamen igual saldrían cada vez con el marcador de uno.
        if let Entry::Vacant(entry) = self.kinds.entry(folded.clone()) {
            entry.insert(kind);
            let at = self
                .values
                .partition_point(|known| known.folded.len() > folded.len());
            self.values.insert(
                at,
                Value {
                    folded,
                    first,
                    kind,
                },
            );
        }
        true
    }

    /// Qué se sabe de un valor, si se conoce.
    pub fn kind_of(&self, value: &str) -> Option<Kind> {
        self.kinds.get(&fold(value)).copied()
    }

    /// Un valor conocido que empieza aquí (tras `prefix`), entero: no dentro
    /// de una palabra. Con `only_addresses` (fuera de un dato marcado), solo
    /// los que no pueden ser una palabra del texto.
    pub fn at(&self, prefix: &str, rest: &str, only_addresses: bool) -> Option<(usize, Kind)> {
        self.find(prefix, rest, is_word_char, |written, around| {
            (!only_addresses || looks_like_an_address(written))
                && (is_long(written) || around.is_named())
        })
    }

    /// Igual, para lo que se ve en la pantalla. En un texto hecho de nombres
    /// (`all`) se tapa todo lo conocido. En una frase, lo que no puede ser
    /// una palabra, lo que está donde solo puede ir un nombre («a@b:22»,
    /// «b») y lo que está escrito tal cual en el árbol: que una frase diga
    /// «el equipo-3» donde ponía «el servidor» se entiende igual; que se vea
    /// el nombre de un cliente, no tiene arreglo.
    ///
    /// Aquí un guion separa: con una carpeta «ACME», de un «acme-web-07» que
    /// no está en el árbol se tapa al menos de quién es.
    fn on_screen(&self, prefix: &str, rest: &str, all: bool) -> Option<(usize, Kind)> {
        self.find(prefix, rest, char::is_alphanumeric, |written, around| {
            let is_long = is_long(written);
            if around.is_certain() {
                true
            } else if all {
                is_long
                    || around.is_named()
                    || around.is_apart()
                    || (written.chars().any(char::is_uppercase) && self.written.contains(written))
            } else if is_long {
                // («acme-web» o «Acme Web» no son una palabra, estén
                // escritos como estén.)
                !written.chars().all(char::is_alphabetic)
                    || self.written.contains(written)
                    || around.is_between_colons()
            } else {
                looks_like_an_address(written) && around.is_named()
            }
        })
    }

    /// El valor más largo que empieza aquí, entero, y que se da por bueno
    /// (`accept` recibe lo que pone en el texto y lo que tiene alrededor):
    /// cuánto ocupa en el texto, y qué es. `joins` dice con qué letras a los
    /// lados sería solo un trozo de otra palabra.
    fn find(
        &self,
        prefix: &str,
        rest: &str,
        joins: impl Fn(char) -> bool,
        accept: impl Fn(&str, &Around) -> bool,
    ) -> Option<(usize, Kind)> {
        let before = prefix.trim_end_matches([OPEN, CLOSE]);
        if before.chars().next_back().is_some_and(&joins) {
            return None;
        }
        let first = rest.chars().next()?.to_lowercase().next()?;
        for value in self.values.iter().filter(|value| value.first == first) {
            let Some(len) = folded_prefix(rest, &value.folded) else {
                continue;
            };
            let after = rest[len..].trim_start_matches([OPEN, CLOSE]);
            if after.chars().next().is_some_and(&joins) {
                continue;
            }
            let around = Around {
                before,
                after,
                marked: prefix.ends_with(OPEN) || rest[len..].starts_with(CLOSE),
            };
            if accept(&rest[..len], &around) {
                return Some((len, value.kind));
            }
        }
        None
    }
}

/// Lo que un valor tiene a los lados en un texto: por ahí se sabe si es un
/// nombre o una palabra que se escribe igual.
struct Around<'a> {
    before: &'a str,
    after: &'a str,
    /// Va pegado a una marca de dato variable.
    marked: bool,
}

impl Around<'_> {
    /// Ahí solo puede ir un nombre: «a@», «@b», «b:22», ««b»», «“b”».
    fn is_certain(&self) -> bool {
        self.marked
            || self.before.ends_with(['@', '«', '“', '"'])
            || self.after.starts_with(['@', '»', '”', '"'])
            || self
                .after
                .strip_prefix(':')
                .is_some_and(|port| port.starts_with(|c: char| c.is_ascii_digit()))
    }

    /// Ahí suele ir un nombre: lo de antes, «Usuario: b», «b: …» o al final
    /// del texto.
    fn is_named(&self) -> bool {
        self.is_certain()
            || self.before.ends_with(": ")
            || self.after.is_empty()
            || self.after.starts_with(':')
    }

    /// En un error, lo que va tras dos puntos o antes de ellos es de lo que
    /// se habla: «ssh: acme: nombre desconocido».
    fn is_between_colons(&self) -> bool {
        self.before.ends_with(": ") || self.after.starts_with(':')
    }

    /// Va solo entre separadores, como en «b · ficheros», «HP / Correo» o
    /// «b (2)».
    fn is_apart(&self) -> bool {
        const MARKS: [char; 14] = [
            '·', '/', '\\', '|', '—', '–', '-', '›', '▸', '→', '…', ',', '(', ')',
        ];
        let before = self.before.trim_end();
        let after = self.after.trim_start();
        (before.is_empty() || before.ends_with(MARKS))
            && (after.is_empty() || after.starts_with(MARKS))
    }
}

fn is_long(value: &str) -> bool {
    value.chars().count() >= SHORT
}

/// Un texto en minúsculas, letra a letra. No es `to_lowercase`, que mira
/// también las de al lado (la sigma griega): [`folded_prefix`] tiene que
/// poder comparar sin saber qué viene después.
fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// Lo que ocupa al principio de `text` un valor ya en minúsculas, esté ahí
/// escrito como esté (puede no medir lo mismo que en minúsculas).
fn folded_prefix(text: &str, folded: &str) -> Option<usize> {
    let mut wanted = folded.chars();
    let mut len = 0;
    for c in text.chars() {
        if wanted.as_str().is_empty() {
            break;
        }
        for lower in c.to_lowercase() {
            if wanted.next() != Some(lower) {
                return None;
            }
        }
        len += c.len_utf8();
    }
    wanted.as_str().is_empty().then_some(len)
}

/// Un nombre que no se confunde con una palabra: lleva puntos, cifras,
/// arrobas o barras («web-01», «srv.lan», «10.0.0.5»).
pub fn looks_like_an_address(value: &str) -> bool {
    value
        .chars()
        .any(|c| c.is_ascii_digit() || matches!(c, '.' | ':' | '@' | '/' | '\\' | '_'))
}

pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

pub fn parse_ip(text: &str) -> Option<IpAddr> {
    text.trim_start_matches('[')
        .trim_end_matches(']')
        .parse()
        .ok()
}

/// Una dirección IP que empieza aquí: su longitud en bytes y la dirección.
pub fn ip_at(rest: &str, before: Option<char>) -> Option<(usize, IpAddr)> {
    if before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | ':' | '_' | '-')) {
        return None;
    }
    let first = rest.chars().next()?;
    if !first.is_ascii_hexdigit() && first != ':' {
        return None;
    }
    // Lo más largo que puede ser una dirección.
    let run = rest
        .find(|c: char| !(c.is_ascii_hexdigit() || c == ':' || c == '.'))
        .unwrap_or(rest.len());
    let run = &rest[..run.min(45)];
    if run.matches(':').count() >= 2 && run.chars().any(|c| c.is_ascii_hexdigit()) {
        // Se prueba del más largo al más corto: «::1]:22» o «fe80::1.» acaban
        // en algo que no es de la dirección.
        let mut len = run.len();
        while len >= 2 {
            let candidate = &run[..len];
            if let Ok(ip) = candidate.parse::<Ipv6Addr>() {
                return Some((len, IpAddr::V6(ip)));
            }
            len -= 1;
        }
    }
    if first.is_ascii_digit() {
        let digits = run
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(run.len());
        let mut candidate = &run[..digits];
        // El punto final es de la frase («…en 10.0.0.5.»).
        while candidate.ends_with('.') {
            candidate = &candidate[..candidate.len() - 1];
        }
        if let Ok(ip) = candidate.parse::<Ipv4Addr>() {
            let after = &rest[candidate.len()..];
            let mut next = after.chars();
            let continues = match next.next() {
                Some('.') => next.next().is_some_and(|c| c.is_ascii_digit()),
                Some(c) => c.is_alphanumeric() || c == '_',
                None => false,
            };
            if !continues {
                return Some((candidate.len(), IpAddr::V4(ip)));
            }
        }
    }
    None
}

// --- El modo presentación de la interfaz -------------------------------------

/// Si está puesto (se consulta en cada texto que se pinta: un átomo).
#[cfg(not(test))]
fn mode<T>(with: impl FnOnce(&AtomicBool) -> T) -> T {
    static ON: AtomicBool = AtomicBool::new(false);
    with(&ON)
}

/// En las pruebas, cada hilo tiene el suyo: van varias a la vez, y la que lo
/// pone no puede tapar los nombres que esperan ver las demás.
#[cfg(test)]
fn mode<T>(with: impl FnOnce(&AtomicBool) -> T) -> T {
    thread_local!(static ON: AtomicBool = const { AtomicBool::new(false) });
    ON.with(with)
}

/// Con cuánto cuidado se mira un texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Care {
    /// Una frase: lo conocido que no se confunde con una palabra.
    Phrase,
    /// Un texto hecho de nombres: todo lo conocido.
    Names,
    /// Uno de fuera: todo lo conocido y, además, lo que por su forma es un
    /// destino, aunque no se conozca (`ana@srv.lan`, `https://srv.lan/…`).
    Foreign,
}

/// Lo que se sabe de los nombres de la pantalla.
struct Screen {
    known: Known,
    names: Names,
    /// Textos ya tapados, para no recorrerlos en cada fotograma.
    cache: HashMap<(Care, String), String>,
    /// Idioma en el que se repartieron los marcadores («equipo-1» o
    /// «host-1»).
    lang: crate::i18n::Lang,
}

/// Tope de textos recordados: si se pasa, se vacía (los avisos y los
/// títulos van cambiando). Con miles de equipos, cuatro por cada nombre
/// conocido: si no cupiera lo que se pinta en un fotograma, se volvería a
/// tapar todo en cada uno.
const MAX_CACHE: usize = 4096;

fn screen() -> MutexGuard<'static, Screen> {
    static SCREEN: OnceLock<Mutex<Screen>> = OnceLock::new();
    let screen = SCREEN.get_or_init(|| {
        Mutex::new(Screen {
            known: Known::default(),
            names: Names::new(Naming::Screen),
            cache: HashMap::new(),
            lang: crate::i18n::current(),
        })
    });
    // Un envenenamiento solo puede venir de un pánico al pintar: lo que hay
    // dentro sigue valiendo (nombres y marcadores).
    let mut screen = screen.lock().unwrap_or_else(|e| e.into_inner());
    // Al cambiar de idioma se reparten de nuevo: los marcadores llevan la
    // palabra del idioma en uso («equipo-1», «host-1»). Los números salen
    // igual, porque se reparten recorriendo el árbol.
    let lang = crate::i18n::current();
    if screen.lang != lang {
        screen.lang = lang;
        screen.names = Names::new(Naming::Screen);
        screen.cache.clear();
    }
    screen
}

/// ¿Está puesto el modo presentación?
pub fn on() -> bool {
    mode(|on| on.load(Ordering::Relaxed))
}

/// Lo pone o lo quita. La correspondencia nombre → marcador no se olvida al
/// quitarlo: si se vuelve a poner, cada equipo sale como antes.
pub fn set(value: bool) {
    mode(|on| on.store(value, Ordering::Relaxed));
}

impl Screen {
    /// Apunta un valor y, si es nuevo, olvida los textos ya tapados (podían
    /// llevarlo sin tapar).
    fn learn(&mut self, kind: Kind, value: &str) {
        if nothing_to_hide(value) {
            return;
        }
        if self.known.add(kind, value) {
            self.cache.clear();
        }
    }

    /// Apunta un valor y le reserva su marcador (con `n`, el número que
    /// tiene que llevar).
    fn keep(&mut self, kind: Kind, value: &str, n: Option<usize>) {
        let value = value.trim();
        if value.is_empty() || nothing_to_hide(value) {
            return;
        }
        self.learn(kind, value);
        let kind = self.known.kind_of(value).unwrap_or(kind);
        match n {
            Some(n) => self.names.numbered(kind, value, n),
            None => self.names.marker(kind, value),
        };
    }

    /// El marcador de un valor suelto (un campo de la ficha).
    fn marker(&mut self, kind: Kind, value: &str) -> String {
        self.learn(kind, value);
        let kind = self.known.kind_of(value).unwrap_or(kind);
        self.names.marker(kind, value)
    }

    /// El marcador de un valor que no está en ninguna lista (se ha visto en
    /// un texto): no se apunta, que podría no ser el nombre de nada.
    fn passing(&mut self, kind: Kind, value: &str) -> String {
        if nothing_to_hide(value) {
            return value.to_string();
        }
        let kind = match self.known.kind_of(value) {
            Some(kind) => kind,
            None if parse_ip(value).is_some() => Kind::Ip,
            None => kind,
        };
        self.names.marker(kind, value)
    }

    /// Un destino (`ana@srv.lan`, `srv:/ruta`), una carpeta de red
    /// (`//srv/copias`) o el principio de una dirección web
    /// (`https://ana@srv.lan:8080`) que empieza aquí: lo que ocupa y cómo se
    /// enseña. Lo de detrás (`/ruta`) se sigue mirando aparte.
    fn address_at(&mut self, rest: &str, before: Option<char>) -> Option<(usize, String)> {
        if before.is_some_and(|c| is_word_char(c) || matches!(c, '.' | '+' | '%' | '\\')) {
            return None;
        }
        let end = rest
            .find(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '"' | '\''
                            | '`'
                            | '«'
                            | '»'
                            | '“'
                            | '”'
                            | '<'
                            | '>'
                            | '('
                            | ')'
                            | '|'
                            | ';'
                            | ','
                            | '…'
                            | OPEN
                            | CLOSE
                    )
            })
            .unwrap_or(rest.len());
        let word = &rest[..end];
        // Las formas en las que solo una barra dice que hay un equipo valen al
        // principio de una palabra: «/usr/bin:/bin» no nombra a ninguno.
        let is_apart = before.is_none_or(|c| {
            c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '«' | '“' | '(' | '=')
        });
        for slashes in ["//", r"\\"] {
            let Some(place) = word.strip_prefix(slashes).filter(|_| is_apart) else {
                continue;
            };
            let end = place
                .find(|c: char| !is_word_char(c) && c != '.')
                .unwrap_or(place.len());
            if end > 0 && place[end..].starts_with(['/', '\\']) {
                let shown = self.passing(Kind::Host, &place[..end]);
                return Some((slashes.len() + end, format!("{slashes}{shown}")));
            }
        }
        let (scheme, place) = match word.split_once("://") {
            Some((scheme, place)) if !scheme.is_empty() && scheme.chars().all(is_word_char) => (
                Some(scheme),
                &place[..place.find(['/', '?', '#']).unwrap_or(place.len())],
            ),
            Some(_) => return None,
            None => (None, word),
        };
        let (user, host) = match place.split_once('@') {
            Some((user, host)) => (Some(user), host),
            None if scheme.is_some() => (None, place),
            // (Con una letra sola es un disco de Windows: «C:/copias».)
            None => match place.split_once(":/") {
                Some((host, _))
                    if is_apart
                        && host.chars().nth(1).is_some()
                        && host.chars().all(|c| is_word_char(c) || c == '.') =>
                {
                    (None, host)
                }
                _ => return None,
            },
        };
        // El equipo acaba donde acaba el nombre: «srv:22», «srv:/ruta».
        let bracket = host.starts_with('[').then(|| host.find(']')).flatten();
        let host = match bracket {
            Some(end) => &host[..=end],
            None => {
                let end = host
                    .find(|c: char| !is_word_char(c) && c != '.')
                    .unwrap_or(host.len());
                host[..end].trim_end_matches('.')
            }
        };
        let is_user = |c: char| is_word_char(c) || matches!(c, '.' | '+' | '%' | '\\' | ':');
        if host.is_empty()
            || user.is_some_and(|user| user.is_empty() || !user.chars().all(is_user))
            || (scheme.is_none() && user.is_some_and(|user| user.contains(':')))
            || (parse_ip(host).is_none() && !host.contains(char::is_alphabetic))
        {
            return None;
        }
        let mut len = 0;
        let mut shown = String::new();
        if let Some(scheme) = scheme {
            len += scheme.len() + 3;
            shown.push_str(scheme);
            shown.push_str("://");
        }
        if let Some(user) = user {
            // (`usuario:contraseña@`, en una dirección web.)
            let name = user.split(':').next().unwrap_or_default();
            len += user.len() + 1;
            shown.push_str(&self.passing(Kind::User, name));
            shown.push('@');
        }
        len += host.len();
        shown.push_str(&self.passing(Kind::Host, host));
        Some((len, shown))
    }

    /// El texto con lo que hay que tapar cambiado por sus marcadores (y sin
    /// las marcas de los datos variables).
    fn apply(&mut self, text: &str, care: Care) -> String {
        let key = (care, text.to_string());
        if let Some(done) = self.cache.get(&key) {
            return done.clone();
        }
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        // Dentro de cuántas marcas de dato variable se está.
        let mut depth = 0usize;
        // Y de cuántas comillas, que en los textos de GodRemote envuelven
        // casi siempre un nombre: «…» en español y “…” en inglés. Las rectas
        // no dicen si abren o cierran: se van turnando.
        let mut quoted = 0usize;
        let mut straight = false;
        while at < text.len() {
            let rest = &text[at..];
            if rest.starts_with(OPEN) {
                depth += 1;
                at += OPEN.len_utf8();
                continue;
            }
            if rest.starts_with(CLOSE) {
                depth = depth.saturating_sub(1);
                at += CLOSE.len_utf8();
                continue;
            }
            match rest.chars().next() {
                Some('«' | '“') => quoted += 1,
                Some('»' | '”') => quoted = quoted.saturating_sub(1),
                Some('"') => straight = !straight,
                _ => {}
            }
            let before = text[..at]
                .trim_end_matches([OPEN, CLOSE])
                .chars()
                .next_back();
            // Un destino se mira antes que sus partes: conocer al usuario no
            // puede dejar a la vista el equipo.
            if care == Care::Foreign
                && let Some((len, shown)) = self.address_at(rest, before)
            {
                out.push_str(&shown);
                at += len;
                continue;
            }
            let all = care != Care::Phrase || depth > 0 || quoted > 0 || straight;
            if let Some((len, kind)) = self.known.on_screen(&text[..at], rest, all) {
                let marker = self.names.marker(kind, &rest[..len]);
                out.push_str(&marker);
                at += len;
                continue;
            }
            // Una dirección de este equipo mismo (127.0.0.1, ::1, 0.0.0.0)
            // no dice quién es nadie: se deja, que tapar «localhost» solo
            // confunde.
            if let Some((len, ip)) = ip_at(rest, before)
                && !ip.is_loopback()
                && !ip.is_unspecified()
            {
                let marker = self.names.marker(Kind::Ip, &ip.to_string());
                out.push_str(&marker);
                at += len;
                continue;
            }
            let c = rest.chars().next().unwrap_or_default();
            out.push(c);
            at += c.len_utf8().max(1);
        }
        if self.cache.len() >= MAX_CACHE.max(4 * self.known.values.len()) {
            self.cache.clear();
        }
        self.cache.insert(key, out.clone());
        out
    }
}

/// Un texto sin las marcas de los datos variables.
fn plain(text: &str) -> Cow<'_, str> {
    if text.contains([OPEN, CLOSE]) {
        Cow::Owned(text.replace([OPEN, CLOSE], ""))
    } else {
        Cow::Borrowed(text)
    }
}

/// El nombre (o la dirección) de un equipo, tapado.
pub fn host(value: &str) -> Cow<'_, str> {
    value_of(Kind::Host, value)
}

/// El usuario de una conexión, tapado.
pub fn user(value: &str) -> Cow<'_, str> {
    value_of(Kind::User, value)
}

/// El nombre de una carpeta del árbol, tapado.
pub fn folder(value: &str) -> Cow<'_, str> {
    value_of(Kind::Folder, value)
}

/// El nombre de una entrada de KeePass o de Bitwarden, tapado. No se apunta:
/// una base puede tener miles, y muchas se llaman «Correo» o «Banco», que
/// saldrían tapadas en cualquier frase. (Las que usa un equipo, sí: véase
/// [`learn_session`].)
pub fn entry(value: &str) -> Cow<'_, str> {
    told(Kind::Entry, value)
}

/// Un nombre que cuenta un servidor (los usuarios que tiene conectados, los de
/// sus procesos), tapado. Tampoco se apunta: muchos son palabras corrientes
/// («mail», «backup»).
pub fn told(kind: Kind, value: &str) -> Cow<'_, str> {
    if !on() || value.trim().is_empty() {
        return Cow::Borrowed(value);
    }
    Cow::Owned(screen().passing(kind, value.trim()))
}

/// El nombre de una credencial del baúl, tapado.
pub fn credential(value: &str) -> Cow<'_, str> {
    value_of(Kind::Credential, value)
}

/// El nombre de una vista guardada, tapado.
pub fn view(value: &str) -> Cow<'_, str> {
    value_of(Kind::View, value)
}

/// El nombre de un espacio de trabajo, tapado.
pub fn workspace(value: &str) -> Cow<'_, str> {
    value_of(Kind::Workspace, value)
}

/// El título de una pestaña del que no se sabe nada (uno puesto a mano, el
/// de un equipo que ya no está en el árbol), tapado entero. El de una
/// pestaña abierta va por [`names`], que deja lo que no es un nombre.
pub fn tab(value: &str) -> Cow<'_, str> {
    value_of(Kind::Tab, value)
}

/// La ruta de un registro o de una grabación, que lleva en su nombre el de
/// la sesión (`web-01_20260131-101500.log`, véase
/// [`crate::session_log::create_session_file`]) con los espacios cambiados,
/// así que no se reconocería como tal: del fichero queda la fecha.
pub fn session_file(path: &Path) -> String {
    let shown = path.display().to_string();
    if !on() {
        return shown;
    }
    let Some(file) = path.file_name().map(|name| name.to_string_lossy()) else {
        return names(&shown).into_owned();
    };
    // Solo cifras y guiones: si el usuario lo ha rebautizado, puede poner ahí
    // cualquier cosa.
    let is_date = |when: &str| {
        let name = when.split('.').next().unwrap_or_default();
        name.len() >= 15 && name.chars().all(|c| c.is_ascii_digit() || c == '-')
    };
    let rest = match (file.rsplit_once('_'), path.extension()) {
        (Some((_, when)), _) if is_date(when) => format!("_{when}"),
        (_, Some(extension)) => format!(".{}", extension.to_string_lossy()),
        (_, None) => String::new(),
    };
    let folder = shown.strip_suffix(file.as_ref()).unwrap_or_default();
    format!("{}…{rest}", names(folder))
}

fn value_of(kind: Kind, value: &str) -> Cow<'_, str> {
    if !on() || value.trim().is_empty() || nothing_to_hide(value) {
        return Cow::Borrowed(value);
    }
    Cow::Owned(screen().marker(kind, value.trim()))
}

/// Un texto hecho de nombres (el título de una pestaña, una fila del árbol,
/// una orden de la paleta): se tapa todo lo que se conoce.
pub fn names(text: &str) -> Cow<'_, str> {
    if !on() {
        return plain(text);
    }
    Cow::Owned(screen().apply(text, Care::Names))
}

/// Una frase (un aviso de la barra de estado, un error, una línea del
/// informe de diagnóstico): se tapan las direcciones, los nombres que no se
/// confunden con una palabra o que están escritos igual que en el árbol, y
/// todo lo que venga entre comillas o marcado como dato variable (véase
/// [`crate::diagnostics::v`]).
pub fn message(text: &str) -> Cow<'_, str> {
    if !on() {
        return plain(text);
    }
    Cow::Owned(screen().apply(text, Care::Phrase))
}

/// Un texto que no ha escrito GodRemote (una orden del historial, un enlace
/// del terminal, el título de una grabación): se tapa todo lo que se conoce
/// y también los destinos que se reconocen por su forma, porque puede
/// nombrar a equipos que no están en el árbol.
pub fn foreign(text: &str) -> Cow<'_, str> {
    if !on() {
        return plain(text);
    }
    Cow::Owned(screen().apply(text, Care::Foreign))
}

/// Un destino `usuario@host:puerto` (o `host`, o `[::1]:22`): tapa el
/// usuario y el equipo y deja el puerto, que no dice quién es nadie.
pub fn target(value: &str) -> Cow<'_, str> {
    if !on() || value.trim().is_empty() {
        return Cow::Borrowed(value);
    }
    let (user, rest) = match value.rsplit_once('@') {
        Some((user, rest)) => (Some(user), rest),
        None => (None, value),
    };
    // Lo que no tenga esa forma (un dispositivo serie, una frase) se trata
    // como un texto de nombres. (El usuario sí puede llevar espacios: los de
    // Windows.)
    if rest.contains([' ', '·', ',']) {
        return names(value);
    }
    // El puerto solo se separa si no es parte de una IPv6 sin corchetes.
    let (host, port) = match rest.rsplit_once(':') {
        Some((host, port))
            if !port.is_empty()
                && port.chars().all(|c| c.is_ascii_digit())
                && parse_ip(rest).is_none() =>
        {
            (host, Some(port))
        }
        _ => (rest, None),
    };
    let mut out = String::new();
    if let Some(user) = user {
        out.push_str(&self::user(user));
        out.push('@');
    }
    out.push_str(&self::host(host));
    if let Some(port) = port {
        out.push(':');
        out.push_str(port);
    }
    Cow::Owned(out)
}

/// Apunta los nombres de un equipo: su nombre, su dirección, su usuario, y
/// los de lo que lleva dentro (sus túneles, su entrada de KeePass…). El
/// equipo y su dirección llevan el mismo número (`equipo-3` conecta a
/// `10.0.0.3`), que es lo que deja seguir una reunión.
pub fn learn_session(session: &Session) {
    if on() {
        let mut screen = screen();
        learn_host(&mut screen, session);
        learn_details(&mut screen, session);
    }
}

fn learn_host(screen: &mut Screen, session: &Session) {
    let (name, host) = (session.name.trim(), session.host.trim());
    // El número lo decide el primero de los dos que haya.
    let first = if name.is_empty() { host } else { name };
    if !first.is_empty() {
        screen.learn(Kind::Host, first);
        let kind = screen.known.kind_of(first).unwrap_or(Kind::Host);
        let n = screen.names.number(kind, first);
        screen.keep(Kind::Host, name, Some(n));
        screen.keep(Kind::Host, host, Some(n));
    }
    learn_user(screen, &session.username);
}

fn learn_user(screen: &mut Screen, user: &str) {
    let user = user.trim();
    screen.keep(Kind::User, user, None);
    // «ACME\ana» y «ana@acme.local» también se ven por partes.
    if let Some((domain, name)) = user.split_once('\\') {
        screen.keep(Kind::User, name, None);
        screen.keep(Kind::User, domain, None);
    } else if let Some((name, domain)) = user.split_once('@') {
        screen.keep(Kind::User, name, None);
        screen.keep(Kind::User, domain, None);
    }
}

fn learn_details(screen: &mut Screen, session: &Session) {
    screen.keep(Kind::User, &session.rdp.domain, None);
    for tunnel in &session.tunnels {
        screen.keep(Kind::Host, &tunnel.listen_host, None);
        screen.keep(Kind::Host, &tunnel.target_host, None);
    }
    learn_entries(screen, &session.keepass, &session.bitwarden);
}

/// Las entradas de los gestores de contraseñas: su nombre sale en los avisos
/// al conectar.
fn learn_entries(
    screen: &mut Screen,
    keepass: &Option<KeePassRef>,
    bitwarden: &Option<BitwardenRef>,
) {
    if let Some(entry) = keepass {
        screen.keep(Kind::Entry, &entry.path, None);
    }
    if let Some(entry) = bitwarden {
        screen.keep(Kind::Entry, &entry.name, None);
    }
}

/// Apunta los nombres de todo el árbol, en su orden (así los números no
/// dependen de por dónde se empiece a pintar). Un equipo que ya se conoce
/// solo cuesta una búsqueda.
pub fn learn_tree(tree: &Tree) {
    if !on() {
        return;
    }
    fn names(screen: &mut Screen, nodes: &[Node]) {
        for node in nodes {
            match node {
                Node::Session(s) => learn_host(screen, s),
                Node::Folder(f) => {
                    screen.keep(Kind::Folder, &f.name, None);
                    learn_user(screen, &f.defaults.username);
                    names(screen, &f.children);
                }
            }
        }
    }
    fn details(screen: &mut Screen, nodes: &[Node]) {
        for node in nodes {
            match node {
                Node::Session(s) => learn_details(screen, s),
                Node::Folder(f) => {
                    learn_entries(screen, &f.defaults.keepass, &f.defaults.bitwarden);
                    details(screen, &f.children);
                }
            }
        }
    }
    let mut screen = screen();
    names(&mut screen, &tree.nodes);
    // Después de todos: el destino de un túnel lleva también número de
    // equipo, y no puede correr los de los equipos del árbol.
    details(&mut screen, &tree.nodes);
}

/// Apunta un valor que no está en el árbol (el equipo al que va un túnel, el
/// título que se le ha puesto a una pestaña).
pub fn learn_name(kind: Kind, value: &str) {
    // Las rutas no se tapan en la pantalla: son contenido, como el nombre de
    // un fichero del explorador (el usuario que llevan dentro sí se tapa,
    // porque se conoce aparte).
    if on() && kind != Kind::Path {
        screen().keep(kind, value, None);
    }
}

/// Apunta una lista de valores ya clasificados (los del informe de
/// diagnóstico, que sabe cuáles son privados).
pub fn learn(values: &[(Kind, String)]) {
    for (kind, value) in values {
        learn_name(*kind, value);
    }
}
