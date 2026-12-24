//! Teclear un texto en un escritorio remoto (el portapapeles o la contraseña
//! del equipo) carácter a carácter, como si se pulsara cada tecla.
//!
//! Sirve donde no se puede pegar: la pantalla de inicio de sesión, la de
//! bloqueo o la consola de una máquina virtual. Ahí nadie contesta si ha
//! recibido o no cada tecla, así que lo único que evita que se pierdan es ir
//! despacio: [`KEY_PAUSE`] por cada pulsación y cada suelta. El ritmo lo
//! lleva la sesión (RDP o VNC) y no la interfaz, para que no dependa de que
//! la ventana se pinte ni de lo que tarde en hacerlo.
//!
//! Cada carácter sale entero de una vez, con su Mayús, pulsado y soltado:
//! pararse entre uno y otro, o perder la conexión, no deja ninguna tecla
//! pulsada en el equipo remoto.
//!
//! Aquí está lo que no depende del protocolo: el texto que se teclea
//! ([`TypedText`]) y por dónde va ([`Typist`]). La hora la pone la sesión.

use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::rdp::keyboard::US;

/// Pausa por cada pulsación y cada suelta de tecla: unos 40 caracteres por
/// segundo, la mitad si todo son mayúsculas. Las consolas de las máquinas
/// virtuales de QEMU (Proxmox, por ejemplo) atienden una cada 10 ms: si
/// llegan más deprisa se les llena la cola y pierden letras. Windows aguanta
/// bastante más (véase `rdp_client::pacing`), pero dentro de un escritorio
/// suyo puede haber abierta una consola de esas.
pub const KEY_PAUSE: Duration = Duration::from_millis(12);

/// Cada cuánto se cuenta, como mucho, por dónde va: la interfaz se repinta
/// con cada aviso.
const REPORT_EVERY: Duration = Duration::from_millis(100);

/// ¿Va con Mayús? Las mayúsculas y los signos que la llevan en un teclado
/// estadounidense, que es el que da por hecho quien no sabe la distribución
/// del que teclea (las consolas de máquinas virtuales por VNC).
pub fn needs_shift(c: char) -> bool {
    c.is_uppercase() || US.stroke(c).is_some_and(|stroke| stroke.shift)
}

/// Los caracteres de un texto, con sus saltos de línea de una sola forma
/// (`\n`): cada uno es un Intro, y el de Windows son dos caracteres.
pub fn typed_chars(text: &str) -> impl Iterator<Item = char> {
    let mut chars = text.chars().peekable();
    std::iter::from_fn(move || {
        let c = chars.next()?;
        if c != '\r' {
            return Some(c);
        }
        chars.next_if_eq(&'\n');
        Some('\n')
    })
}

/// Lo que se va a teclear. Puede ser una contraseña: su `Debug` la tapa y se
/// borra de la memoria al soltarla.
#[derive(Clone, PartialEq, Eq)]
pub struct TypedText(Zeroizing<String>);

impl TypedText {
    /// El texto del portapapeles: los saltos de línea quedan de una sola
    /// forma (cada uno será un Intro) y los del final se quitan, porque al
    /// acabar no se pulsa Intro. Lo demás que no es texto se descarta, salvo
    /// el tabulador.
    pub fn from_clipboard(text: &str) -> Self {
        // (Con sitio de sobra desde el principio: al crecer, la cadena
        // dejaría en la memoria copias sin borrar.)
        let mut out = Zeroizing::new(String::with_capacity(text.len()));
        for c in typed_chars(text) {
            match c {
                '\n' | '\t' => out.push(c),
                c if c.is_control() => {}
                c => out.push(c),
            }
        }
        while out.ends_with('\n') {
            out.pop();
        }
        Self(out)
    }

    /// Una contraseña, tal cual. Lo que no es texto se descarta: un salto de
    /// línea la enviaría a medias y un tabulador escribiría el resto, a la
    /// vista, en otro campo.
    pub fn password(password: &str) -> Self {
        let mut out = Zeroizing::new(String::with_capacity(password.len()));
        out.extend(password.chars().filter(|c| !c.is_control()));
        Self(out)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Cuántos caracteres tiene.
    pub fn chars(&self) -> usize {
        self.0.chars().count()
    }

    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.0.split('\n')
    }

    /// Lo que se tarda en teclearlo, más o menos (con otra distribución de
    /// teclado cambia qué signos llevan Mayús).
    pub fn duration(&self) -> Duration {
        let keys = |c| if needs_shift(c) { 4 } else { 2 };
        KEY_PAUSE * self.0.chars().map(keys).sum::<u32>()
    }
}

/// Nunca enseña lo que guarda, tampoco su longitud: un `{:?}` de una orden
/// (en una traza, en un registro) no puede sacar una contraseña.
impl std::fmt::Debug for TypedText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TypedText(oculto)")
    }
}

/// Lo que cuenta la sesión de lo que está tecleando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypingEvent {
    /// Van `done` caracteres de `total`.
    Progress { done: usize, total: usize },
    /// Ya no se teclea nada: se ha acabado o se ha pedido parar. `missing`
    /// dice si algún carácter no tenía forma de teclearse en ese equipo.
    Finished { missing: bool },
}

/// Lleva la cuenta de lo que se está tecleando: qué toca y cuándo. No envía
/// nada: la sesión pide el siguiente carácter ([`Self::next`]), lo envía y
/// lo dice ([`Self::typed`]).
#[derive(Debug, Default)]
pub struct Typist {
    job: Option<Job>,
}

#[derive(Debug)]
struct Job {
    text: TypedText,
    /// Por dónde va, en bytes del texto.
    at: usize,
    done: usize,
    total: usize,
    /// Cuándo toca el siguiente carácter.
    due: Instant,
    /// Cuándo se contó por última vez cómo iba.
    told: Option<Instant>,
    missing: bool,
}

impl Typist {
    /// Empieza a teclear `text`, y deja lo que estuviera tecleando. Devuelve
    /// lo que hay que contarle a la interfaz, si hay algo.
    pub fn start(&mut self, text: TypedText, now: Instant) -> Option<TypingEvent> {
        if text.is_empty() {
            self.job = None;
            return Some(TypingEvent::Finished { missing: false });
        }
        self.job = Some(Job {
            total: text.chars(),
            text,
            at: 0,
            done: 0,
            due: now,
            told: None,
            missing: false,
        });
        None
    }

    /// Deja de teclear. Devuelve el aviso para la interfaz, si estaba
    /// tecleando.
    pub fn stop(&mut self) -> Option<TypingEvent> {
        self.job.take().map(|job| TypingEvent::Finished {
            missing: job.missing,
        })
    }

    /// Cuándo toca el siguiente carácter. `None`: no hay nada que teclear.
    pub fn deadline(&self) -> Option<Instant> {
        self.job.as_ref().map(|job| job.due)
    }

    /// Espera a que toque el siguiente carácter; sin nada que teclear, para
    /// siempre.
    pub async fn wait(&self) {
        match self.deadline() {
            Some(at) => tokio::time::sleep_until(at.into()).await,
            None => std::future::pending().await,
        }
    }

    /// El carácter que toca ya, si toca alguno. No avanza hasta que se diga
    /// que se ha enviado.
    pub fn next(&self, now: Instant) -> Option<char> {
        let job = self.job.as_ref().filter(|job| job.due <= now)?;
        job.text.0[job.at..].chars().next()
    }

    /// El carácter de [`Self::next`] se ha enviado con `keys` pulsaciones y
    /// sueltas de tecla (ninguna: no había forma de teclearlo). Devuelve lo
    /// que hay que contarle a la interfaz, si toca.
    pub fn typed(&mut self, keys: usize, now: Instant) -> Option<TypingEvent> {
        let job = self.job.as_mut()?;
        let c = job.text.0[job.at..].chars().next()?;
        job.at += c.len_utf8();
        job.done += 1;
        job.missing |= keys == 0;
        if job.at >= job.text.0.len() {
            return self.stop();
        }
        job.due = now + KEY_PAUSE * u32::try_from(keys).unwrap_or(u32::MAX);
        if job.told.is_some_and(|told| now < told + REPORT_EVERY) {
            return None;
        }
        job.told = Some(now);
        Some(TypingEvent::Progress {
            done: job.done,
            total: job.total,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl TypedText {
        pub(crate) fn exposed(&self) -> &str {
            &self.0
        }
    }

    #[test]
    fn the_clipboard_is_made_ready_to_type() {
        let ready = |text: &str| TypedText::from_clipboard(text).exposed().to_string();
        assert_eq!(ready("Contraseña €"), "Contraseña €");
        // Un salto de línea es uno, venga como venga, y al final ninguno.
        assert_eq!(ready("a\r\nb\rc\nd"), "a\nb\nc\nd");
        assert_eq!(ready("una línea\r\n"), "una línea");
        assert_eq!(ready("una\n\notra\n\n\n"), "una\n\notra");
        assert_eq!(ready("  con espacios  \n"), "  con espacios  ");
        // Nada que no se pueda teclear, salvo el tabulador.
        assert_eq!(ready("a\tb\u{7}\u{1b}[31mc\u{0}"), "a\tb[31mc");
        assert!(TypedText::from_clipboard("\r\n\n").is_empty());
        assert!(TypedText::from_clipboard("").is_empty());

        let text = TypedText::from_clipboard("uno\ndos\n");
        assert_eq!(text.lines().collect::<Vec<_>>(), ["uno", "dos"]);
        assert_eq!(text.chars(), 7);
    }

    #[test]
    fn a_password_never_presses_enter_nor_jumps_to_another_field() {
        let password = TypedText::password(" se\ncre\tta\r\n€ ");
        assert_eq!(password.exposed(), " secreta€ ");
    }

    #[test]
    fn what_is_typed_is_never_shown() {
        let order = crate::desktop::DesktopInput::Type(TypedText::password("secretísima"));
        assert_eq!(format!("{order:?}"), "Type(TypedText(oculto))");
        let mut typist = Typist::default();
        typist.start(TypedText::password("secretísima"), Instant::now());
        assert!(!format!("{typist:?}").contains("secret"));
    }

    /// Teclea hasta el final: cada carácter con el momento en que sale.
    fn type_all(typist: &mut Typist, start: Instant) -> (Vec<(char, Duration)>, Vec<TypingEvent>) {
        let (mut typed, mut events) = (vec![], vec![]);
        while let Some(now) = typist.deadline() {
            if now > start {
                // Antes de su hora no toca nada.
                assert_eq!(typist.next(now - Duration::from_millis(1)), None);
            }
            let c = typist.next(now).expect("a su hora toca");
            typed.push((c, now - start));
            events.extend(typist.typed(if needs_shift(c) { 4 } else { 2 }, now));
        }
        (typed, events)
    }

    #[test]
    fn it_types_in_order_and_without_haste() {
        let start = Instant::now();
        let mut typist = Typist::default();
        assert_eq!(typist.deadline(), None);
        assert_eq!(typist.next(start), None);
        let text = TypedText::from_clipboard("aÑ€b");
        let estimate = text.duration();
        assert_eq!(typist.start(text, start), None);
        let (typed, events) = type_all(&mut typist, start);
        let ms = |ms| Duration::from_millis(ms);
        // Lo que lleva Mayús son el doble de pulsaciones: el doble de pausa.
        assert_eq!(
            typed,
            [('a', ms(0)), ('Ñ', ms(24)), ('€', ms(72)), ('b', ms(96))]
        );
        assert_eq!(estimate, ms(120));
        // Se cuenta al empezar y al acabar; entre medias, sin atosigar.
        assert_eq!(
            events,
            [
                TypingEvent::Progress { done: 1, total: 4 },
                TypingEvent::Finished { missing: false }
            ]
        );
        assert_eq!(typist.deadline(), None);
    }

    #[test]
    fn a_long_text_reports_how_it_goes_every_so_often() {
        let start = Instant::now();
        let mut typist = Typist::default();
        typist.start(TypedText::from_clipboard(&"abcde ".repeat(200)), start);
        let (typed, events) = type_all(&mut typist, start);
        // (El espacio del final es texto: también se teclea.)
        assert_eq!(typed.len(), 1200);
        let took = typed.last().unwrap().1;
        assert_eq!(took, KEY_PAUSE * 2 * 1199);
        let expected = took.as_millis() / REPORT_EVERY.as_millis();
        assert!(events.len() as u128 <= expected + 2, "{}", events.len());
        assert!(events.len() as u128 >= expected / 2, "{}", events.len());
        assert_eq!(
            events.last(),
            Some(&TypingEvent::Finished { missing: false })
        );
    }

    #[test]
    fn stopping_halfway_forgets_the_rest() {
        let start = Instant::now();
        let mut typist = Typist::default();
        assert_eq!(typist.stop(), None);
        typist.start(TypedText::password("secreta"), start);
        assert_eq!(typist.next(start), Some('s'));
        typist.typed(2, start);
        assert_eq!(
            typist.stop(),
            Some(TypingEvent::Finished { missing: false })
        );
        assert_eq!(typist.next(start + Duration::from_secs(1)), None);
        assert_eq!(typist.deadline(), None);
        assert!(typist.job.is_none());
        // Y otra vez no hay nada que parar.
        assert_eq!(typist.stop(), None);
    }

    #[test]
    fn what_cannot_be_typed_is_skipped_and_told() {
        let now = Instant::now();
        let mut typist = Typist::default();
        typist.start(TypedText::from_clipboard("a☃b"), now);
        typist.typed(2, now);
        let later = now + KEY_PAUSE * 2;
        assert_eq!(typist.next(later), Some('☃'));
        assert_eq!(typist.typed(0, later), None);
        // Sin pulsaciones no hay nada que esperar.
        assert_eq!(typist.next(later), Some('b'));
        assert_eq!(
            typist.typed(2, later),
            Some(TypingEvent::Finished { missing: true })
        );
        // Sin texto no hay nada que teclear, y se dice.
        assert_eq!(
            typist.start(TypedText::password("\n"), now),
            Some(TypingEvent::Finished { missing: false })
        );
        assert_eq!(typist.deadline(), None);
    }
}
