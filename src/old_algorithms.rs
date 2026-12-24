//! Algoritmos SSH antiguos: los que ya no se consideran seguros y GodRemote
//! no ofrece, pero son lo único que hablan muchos switches, routers y
//! servidores viejos. Se permiten equipo a equipo (o en su carpeta), y de
//! fábrica no lo están.
//!
//! Con el permiso se añaden **al final** de la lista de siempre. En SSH se usa
//! lo primero de la lista del cliente que admita el servidor, así que quien
//! sepa hablar algo mejor sigue hablándolo.
//!
//! De ellos se cuentan dos cosas: por qué el servidor y GodRemote no se
//! entienden, con lo que ofrece y si permitirlos lo arregla ([`Refused`]), y
//! con cuáles se ha conectado ([`Used`]). Las dos llegan a la pestaña por
//! [`Notes`], que va con el [`crate::ssh::Prompter`] de su conexión y no con
//! los avisos de cada tipo de pestaña: vale igual para un terminal, para SFTP,
//! para un escritorio que pasa por un salto o para lo que se conecte mañana.
//!
//! La edición «SSH reforzada» no los lleva. Ahí el permiso se conserva (los
//! datos son los mismos en las dos), pero no se aplica, y el mensaje lo dice.

use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::task::{Context, Poll};

use russh::{Preferred, cipher, client, kex, mac};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use uuid::Uuid;

use crate::i18n::tr;
use crate::model::Session;
use crate::{HAS_OLD_ALGORITHMS, trf};

/// Lo que se añade, de mejor a peor.
///
/// Las tres curvas del NIST no son ni viejas ni débiles, pero russh no las
/// ofrece de fábrica: van las primeras para que un equipo que las tenga no
/// acabe usando un SHA-1.
const KEX: [&str; 6] = [
    "ecdh-sha2-nistp256",
    "ecdh-sha2-nistp384",
    "ecdh-sha2-nistp521",
    "diffie-hellman-group14-sha1",
    "diffie-hellman-group-exchange-sha1",
    "diffie-hellman-group1-sha1",
];
const CIPHERS: [&str; 4] = ["aes256-cbc", "aes192-cbc", "aes128-cbc", "3des-cbc"];
const MACS: [&str; 2] = ["hmac-sha1-etm@openssh.com", "hmac-sha1"];
// (La clave `ssh-rsa`, con SHA-1, no está aquí: russh la ofrece siempre, la
// última. Y con una clave RSA de usuario firma también con SHA-1 si el
// servidor no anuncia nada mejor. Ninguna de las dos cosas depende del permiso.)

/// Uno de los que ya no se consideran seguros.
fn is_old(name: &str) -> bool {
    name.ends_with("-sha1")
        || name.starts_with("hmac-sha1")
        || name.ends_with("-cbc")
        || name == "ssh-rsa"
}

/// Uno de los que añade el permiso.
fn is_added(name: &str) -> bool {
    KEX.contains(&name) || CIPHERS.contains(&name) || MACS.contains(&name)
}

/// El nombre de uno acordado, para enseñarlo: se dice si es de los antiguos.
pub fn label(name: &str) -> String {
    if is_old(name) {
        trf!("{name} (antiguo)", name)
    } else {
        name.to_string()
    }
}

/// Señales que SSH mete en la lista del intercambio de claves sin que sean
/// ningún algoritmo.
fn is_signal(name: &str) -> bool {
    name.starts_with("ext-info-") || name.starts_with("kex-strict-")
}

/// Este equipo los tiene permitidos: él, su carpeta o solo su pestaña.
pub fn allowed(session: &Session) -> bool {
    session.old_algorithms == Some(true)
}

/// Y además esta edición los lleva.
fn in_force(session: &Session) -> bool {
    HAS_OLD_ALGORITHMS && allowed(session)
}

/// Los añade a lo que se ofrece a este equipo, si los tiene permitidos.
pub fn apply(session: &Session, config: &mut client::Config) {
    if in_force(session) {
        extend(config);
    }
}

fn extend(config: &mut client::Config) {
    fn known<N>(names: &'static [&'static str]) -> impl Iterator<Item = N>
    where
        N: TryFrom<&'static str>,
    {
        names.iter().filter_map(|name| N::try_from(name).ok())
    }
    let offered = &mut config.preferred;
    offered.kex.to_mut().extend(known::<kex::Name>(&KEX));
    offered
        .cipher
        .to_mut()
        .extend(known::<cipher::Name>(&CIPHERS));
    offered.mac.to_mut().extend(known::<mac::Name>(&MACS));
    // El tamaño de los grupos de «group-exchange»: russh los pide de 3072 bits
    // para arriba y prefiere 8192. Los equipos viejos se quedan en 2048, y
    // algunos cortan si se prefieren de más de 4096. (Por debajo de 2048 russh
    // no baja.)
    if let Ok(gex) = client::GexParams::new(2048, 4096, 8192) {
        config.gex = gex;
    }
}

/// Cada cosa en la que hay que ponerse de acuerdo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Exchange,
    HostKey,
    Cipher,
    Mac,
}

impl What {
    const ALL: [What; 4] = [What::Exchange, What::HostKey, What::Cipher, What::Mac];

    /// Los nombres de lo que ofrecemos; con `old`, contando los antiguos.
    fn ours(self, offered: &Preferred, old: bool) -> Vec<&str> {
        let (mut names, more): (Vec<&str>, &[&'static str]) = match self {
            What::Exchange => (offered.kex.iter().map(AsRef::as_ref).collect(), &KEX),
            What::HostKey => (offered.key.iter().map(|key| key.as_str()).collect(), &[]),
            What::Cipher => (offered.cipher.iter().map(AsRef::as_ref).collect(), &CIPHERS),
            What::Mac => (offered.mac.iter().map(AsRef::as_ref).collect(), &MACS),
        };
        if old {
            names.extend(more);
        }
        names.retain(|name| !is_signal(name));
        names
    }

    /// Esta cosa, con esos algoritmos.
    fn with(self, names: &str) -> String {
        match self {
            What::Exchange => trf!("intercambio de claves ({names})", names),
            What::HostKey => trf!("clave del servidor ({names})", names),
            What::Cipher => trf!("cifrado ({names})", names),
            What::Mac => trf!("integridad ({names})", names),
        }
    }
}

/// Los que añade el permiso, para enseñarlos.
pub fn added() -> String {
    [
        What::Exchange.with(&KEX.join(", ")),
        What::Cipher.with(&CIPHERS.join(", ")),
        What::Mac.with(&MACS.join(", ")),
    ]
    .join("; ")
}

/// Con estos cifrados la integridad va incluida: la que se acuerde aparte no
/// se usa.
fn includes_mac(cipher: &str) -> bool {
    cipher.contains("gcm") || cipher.contains("poly1305")
}

/// Lo que dice admitir el servidor, por orden de preferencia.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Offer {
    exchange: Vec<String>,
    host_key: Vec<String>,
    cipher: Vec<String>,
    /// De aquí al servidor y del servidor aquí.
    mac: [Vec<String>; 2],
}

/// El mensaje de SSH con esa lista.
const KEXINIT: u8 = 20;
/// Lo más largo que puede ser un nombre (RFC 4251, 6).
const LONGEST_NAME: usize = 64;

impl Offer {
    /// La saca de lo primero que manda el servidor: su presentación y, todavía
    /// sin cifrar, su lista (RFC 4253, 4.2 y 7.1). `None` si no llegó a
    /// mandarla entera.
    fn parse(received: &[u8]) -> Option<Self> {
        let mut rest = received;
        // (Antes de presentarse puede mandar otras líneas.)
        loop {
            let end = rest.iter().position(|byte| *byte == b'\n')?;
            let line;
            (line, rest) = rest.split_at(end + 1);
            if line.starts_with(b"SSH-") {
                break;
            }
        }
        loop {
            // Un paquete en claro: su largo, cuánto relleno lleva y qué dice.
            let packet = chunk(&mut rest)?;
            let padding = usize::from(*packet.first()?);
            let payload = packet.get(1..packet.len().checked_sub(padding)?)?;
            if payload.first() == Some(&KEXINIT) {
                // Tras el tipo van 16 bytes al azar.
                return Self::lists(payload.get(17..)?);
            }
        }
    }

    fn lists(mut rest: &[u8]) -> Option<Self> {
        let mut next = || {
            let names = chunk(&mut rest)?.split(|byte| *byte == b',');
            // Los pone el servidor y acaban en un mensaje: solo lo que puede
            // llevar un nombre.
            let names = names.filter(|name| {
                (1..=LONGEST_NAME).contains(&name.len()) && name.iter().all(u8::is_ascii_graphic)
            });
            Some(
                names
                    .map(|name| String::from_utf8_lossy(name).into_owned())
                    .filter(|name| !is_signal(name))
                    .collect::<Vec<_>>(),
            )
        };
        let (exchange, host_key, cipher) = (next()?, next()?, next()?);
        // (El cifrado de vuelta: russh usa el mismo para los dos sentidos y no
        // mira esta lista.)
        next()?;
        Some(Self {
            exchange,
            host_key,
            cipher,
            mac: [next()?, next()?],
        })
    }

    /// Lo que ofrece de una cosa, para enseñarlo.
    fn of(&self, what: What) -> &[String] {
        match what {
            What::Exchange => &self.exchange,
            What::HostKey => &self.host_key,
            What::Cipher => &self.cipher,
            What::Mac => &self.mac[0],
        }
    }

    /// En qué no hay nada en común. Con `old`, contando con los antiguos: vacío
    /// quiere decir que permitirlos basta para entenderse.
    fn unmatched(&self, offered: &Preferred, old: bool) -> Vec<What> {
        // Lo que se usaría: lo primero de lo nuestro que admita el servidor.
        let common = |what: What, theirs: &[String]| {
            what.ours(offered, old)
                .into_iter()
                .find(|ours| theirs.iter().any(|name| name == ours))
        };
        let cipher = common(What::Cipher, &self.cipher);
        What::ALL
            .into_iter()
            .filter(|what| match what {
                What::Mac => {
                    !cipher.is_some_and(includes_mac)
                        && self
                            .mac
                            .iter()
                            .any(|theirs| common(*what, theirs).is_none())
                }
                _ => common(*what, self.of(*what)).is_none(),
            })
            .collect()
    }
}

/// Lo que llevan delante su largo en cuatro bytes, y avanza hasta lo siguiente.
fn chunk<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (length, after) = rest.split_first_chunk::<4>()?;
    let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
    let found;
    (found, *rest) = after.split_at_checked(length)?;
    Some(found)
}

/// Lo que se puede hacer cuando no hay nada en común.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Remedy {
    /// Permitir los antiguos con ese equipo.
    Allow,
    /// Lo arreglaría la edición completa: esta no los lleva, aunque el equipo
    /// los tenga permitidos (`allowed`).
    OtherEdition { allowed: bool },
    /// Nada que esté en GodRemote: ni con los antiguos hay algo en común.
    Nothing,
}

/// El error con el que se para una conexión cuando el servidor y GodRemote no
/// tienen algoritmos en común.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// El equipo con el que pasa: el de la pestaña o uno de sus saltos.
    pub host: Uuid,
    pub name: String,
    pub remedy: Remedy,
    /// Lo que ofrece el servidor de cada cosa en la que no coinciden.
    offer: Vec<(What, Vec<String>)>,
}

/// Cuántos nombres se enseñan de cada cosa.
const SHOWN: usize = 8;

impl Refused {
    /// `None` si sí que hay algo en común: el fallo será otro. `available`
    /// dice si esta edición lleva los antiguos.
    fn new(session: &Session, offer: &Offer, offered: &Preferred, available: bool) -> Option<Self> {
        let missing = offer.unmatched(offered, false);
        if missing.is_empty() {
            return None;
        }
        let remedy = match offer.unmatched(offered, true).is_empty() {
            false => Remedy::Nothing,
            true if available => Remedy::Allow,
            true => Remedy::OtherEdition {
                allowed: allowed(session),
            },
        };
        Some(Self {
            host: session.id,
            name: session.display_name(),
            remedy,
            offer: missing
                .into_iter()
                .map(|what| (what, offer.of(what).to_vec()))
                .collect(),
        })
    }

    /// Lo que pasa y qué se puede hacer. No dice qué equipo es: lo sabe quien
    /// lo enseña (la pestaña, la fila del panel, el salto en el que ha fallado)
    /// y, con el modo presentación, lo tapa él.
    pub fn explain(&self) -> (&'static str, &'static str) {
        match self.remedy {
            Remedy::Allow => (
                tr(
                    "El servidor solo admite algoritmos SSH antiguos, y GodRemote no los usa sin \
                     tu permiso porque ya no son seguros.",
                ),
                tr("Se permiten en la ficha de ese equipo: «Permitir algoritmos SSH antiguos»."),
            ),
            Remedy::OtherEdition { allowed: false } => (
                tr(
                    "El servidor solo admite algoritmos SSH antiguos, que ya no son seguros, y la \
                     edición «SSH reforzada» no los lleva.",
                ),
                tr("La edición completa sí, si los permites en la ficha de ese equipo."),
            ),
            Remedy::OtherEdition { allowed: true } => (
                tr(
                    "El servidor solo admite algoritmos SSH antiguos. Ese equipo los tiene \
                     permitidos, pero la edición «SSH reforzada» no los lleva.",
                ),
                tr("Para conectarte a él, usa la edición completa."),
            ),
            Remedy::Nothing => (
                tr(
                    "El servidor y GodRemote no tienen algoritmos SSH en común, ni contando los \
                     antiguos.",
                ),
                tr("Se arregla actualizando el servidor o cambiando los que admite."),
            ),
        }
    }

    /// Lo que ofrece el servidor de aquello en lo que no coinciden.
    pub fn offers(&self) -> String {
        let mut parts = vec![];
        for (what, offered) in &self.offer {
            let mut names = offered[..offered.len().min(SHOWN)].join(", ");
            if offered.len() > SHOWN {
                names.push('…');
            }
            parts.push(what.with(&names));
        }
        trf!("Ofrece: {list}.", list = parts.join("; "))
    }
}

#[cfg(test)]
impl Refused {
    /// Uno cualquiera, para probar lo que se enseña de él.
    pub(crate) fn sample(session: &Session, remedy: Remedy) -> Self {
        Self {
            host: session.id,
            name: session.display_name(),
            remedy,
            offer: vec![(What::Cipher, vec!["3des-cbc".into()])],
        }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Lo que ofrece, al final: donde el mensaje no quepa entero, lo que
        // hay que leer es lo de antes.
        let (problem, remedy) = self.explain();
        write!(f, "{problem} {remedy} {}", self.offers())
    }
}

impl std::error::Error for Refused {}

/// Si una conexión ha fallado por esto, lo que haya que saber: repetirla no lo
/// arregla.
pub fn refused(error: &anyhow::Error) -> Option<&Refused> {
    error.downcast_ref()
}

/// Lo primero que llega de un servidor, para poder decir qué ofrecía si el
/// saludo no sale: russh solo cuenta la primera cosa en la que no coinciden, y
/// nada si es el servidor quien corta antes.
#[derive(Default)]
pub struct Greeting(Arc<Mutex<Vec<u8>>>);

/// Cuánto se guarda. (La lista de un servidor actual ronda los 1500 bytes.)
const KEPT: usize = 16 * 1024;

impl Greeting {
    /// `stream`, que va guardando lo que llega mientras exista el `Greeting`.
    pub fn listen<S>(&self, stream: S) -> Listened<S> {
        Listened {
            stream,
            received: Arc::downgrade(&self.0),
        }
    }

    /// El error de un saludo que no ha salido: si es que no hay algoritmos en
    /// común, lo cuenta; si no, es el que era. `offered` es lo que se ofreció.
    pub fn explain(
        self,
        error: anyhow::Error,
        session: &Session,
        offered: &Preferred,
    ) -> anyhow::Error {
        let refused = Offer::parse(&lock(&self.0))
            .and_then(|offer| Refused::new(session, &offer, offered, HAS_OLD_ALGORITHMS));
        match refused {
            Some(refused) => refused.into(),
            None => error,
        }
    }
}

/// Véase [`Greeting::listen`].
pub struct Listened<S> {
    stream: S,
    received: Weak<Mutex<Vec<u8>>>,
}

impl<S: AsyncRead + Unpin> AsyncRead for Listened<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let poll = Pin::new(&mut this.stream).poll_read(cx, buf);
        // (Terminado el saludo ya no hay quien lo guarde, y no cuesta nada.)
        if let Some(received) = this.received.upgrade() {
            let mut received = lock(&received);
            let new = &buf.filled()[before..];
            let room = KEPT.saturating_sub(received.len());
            received.extend_from_slice(&new[..new.len().min(room)]);
        }
        poll
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Listened<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.get_mut().stream).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}

/// Lo acordado con un servidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agreed {
    pub exchange: String,
    pub host_key: String,
    pub cipher: String,
    /// De aquí al servidor y del servidor aquí.
    pub mac: [String; 2],
}

impl From<&russh::Names> for Agreed {
    fn from(names: &russh::Names) -> Self {
        Self {
            exchange: names.kex.as_ref().to_string(),
            host_key: names.key.as_str().to_string(),
            cipher: names.cipher.as_ref().to_string(),
            mac: [
                names.client_mac.as_ref().to_string(),
                names.server_mac.as_ref().to_string(),
            ],
        }
    }
}

impl Agreed {
    /// Los que de verdad se usan.
    pub fn algorithms(&self) -> Vec<(What, &str)> {
        let mut used = vec![
            (What::Exchange, self.exchange.as_str()),
            (What::HostKey, self.host_key.as_str()),
            (What::Cipher, self.cipher.as_str()),
        ];
        if !includes_mac(&self.cipher) {
            let [to_server, from_server] = &self.mac;
            used.push((What::Mac, to_server));
            if from_server != to_server {
                used.push((What::Mac, from_server));
            }
        }
        used
    }

    fn has_old(&self) -> bool {
        self.algorithms().iter().any(|(_, name)| is_old(name))
    }

    /// Sin el permiso no se habrían entendido: los que añade van los últimos, y
    /// solo se acuerda uno si no hay ninguno de los demás en común.
    fn needed_permission(&self) -> bool {
        let [to_server, from_server] = &self.mac;
        let names = [&self.exchange, &self.cipher, to_server, from_server];
        names.into_iter().any(|name| is_added(name))
    }
}

/// Con qué se ha conectado a un equipo que los tiene permitidos, cuando ha
/// hecho falta alguno.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Used {
    pub host: Uuid,
    pub name: String,
    pub agreed: Agreed,
}

/// Lo que una conexión, con sus saltos, cuenta de sus algoritmos a la pestaña
/// que la ha pedido. Cada conexión lleva la suya: la de una pestaña que se
/// reconecta es otra.
#[derive(Clone, Default)]
pub struct Notes(Arc<Mutex<Noted>>);

#[derive(Default)]
struct Noted {
    /// Con quién ha hecho falta el permiso.
    needed: Vec<Uuid>,
    used: Vec<Used>,
    refused: Option<Refused>,
}

impl Notes {
    /// Se ha hecho el saludo con este equipo. Solo queda anotado si los tiene
    /// permitidos y se está usando alguno.
    pub fn greeted(&self, session: &Session, agreed: Option<Agreed>) {
        let mut noted = lock(&self.0);
        noted.refused = None;
        if agreed.as_ref().is_some_and(Agreed::needed_permission) {
            noted.needed.push(session.id);
        }
        noted.used.retain(|used| used.host != session.id);
        if let Some(agreed) = agreed.filter(|agreed| in_force(session) && agreed.has_old()) {
            noted.used.push(Used {
                host: session.id,
                name: session.display_name(),
                agreed,
            });
        }
    }

    /// No se ha podido conectar: lo que haya que saber, si ha sido por esto.
    pub fn failed(&self, error: &anyhow::Error) {
        if let Some(refused) = refused(error) {
            lock(&self.0).refused = Some(refused.clone());
        }
    }

    /// Con ese equipo se ha conectado gracias al permiso, y su clave es la suya:
    /// la que ya se conocía o la que se ha aceptado.
    pub fn needed_by(&self, host: Uuid) -> bool {
        lock(&self.0).needed.contains(&host)
    }

    /// Los equipos con los que se usa alguno: los saltos, por orden, y el
    /// destino.
    pub fn used(&self) -> Vec<Used> {
        lock(&self.0).used.clone()
    }

    /// El equipo con el que no se ha podido por esto, si lo hay.
    pub fn refused(&self) -> Option<Refused> {
        lock(&self.0).refused.clone()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
