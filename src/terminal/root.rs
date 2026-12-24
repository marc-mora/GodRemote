//! «⬆ Elevar a root» en el terminal: abrir una shell de root **en la
//! sesión que ya está abierta**, sin conectarse otra vez.
//!
//! Se escribe `sudo -i` por el mismo pseudo-terminal, como si lo teclease
//! el usuario, y luego se mira lo que contesta el servidor:
//!
//! - si sudo pide la contraseña, se pide al usuario igual que en el
//!   explorador (`crate::sftp::sudo` y `crate::ui::sftp_view::sudo`): una
//!   pregunta con el texto tapado, que **no se guarda** en ningún sitio;
//!   la contraseña va por la entrada del propio sudo (que la lee con el eco
//!   apagado), nunca en una línea de órdenes ni en un fichero, y no pasa
//!   por la grabación de macros, ni por la difusión, ni por el historial de
//!   órdenes, ni por el registro de la sesión;
//! - si no hace falta (sudo sin contraseña, o con la que ya tenía
//!   guardada), la shell de root se abre sin más.
//!
//! La contraseña solo se escribe mientras sudo la espera. Si se tarda en
//! contestar más de lo que espera él (`passwd_timeout`), quien lee ya es otra
//! vez la shell: iría a la pantalla, al historial de órdenes y al registro.
//! Por eso, si sudo dice algo con la pregunta abierta, la pregunta se quita y
//! no se manda nada.
//!
//! Para saber de verdad si la shell es de root no se adivina leyendo el
//! indicador: se le pregunta con `id -u`, cuya respuesta solo puede ser un
//! número. Las dos marcas ([`ASK_MARK`] y [`WHO_MARK`]) van partidas en
//! trozos entrecomillados dentro de la orden, para que el eco de la propia
//! línea que se teclea no se confunda con lo que escriben sudo y `printf`.

use std::time::{Duration, Instant};

use egui::RichText;
use tokio::sync::oneshot::{Receiver, error::TryRecvError};

use super::{ConnState, TerminalView};
use crate::i18n::tr;
use crate::trf;

/// Lo que escribe sudo al pedir la contraseña (es su `-p`). No se traduce:
/// se compara con lo que escribe sudo.
pub const ASK_MARK: &str = "[GodRemotesudo]:";

/// Lo que escribe la orden que pregunta quién es la shell. Tampoco se
/// traduce, por lo mismo.
pub const WHO_MARK: &str = "[GodRemoteroot]: ";

/// Silencio que se espera tras lo último que escriba el servidor antes de
/// dar por hecho que sudo ya no va a pedir nada.
const QUIET: Duration = Duration::from_millis(600);

/// Lo menos que se espera antes de preguntar quién es la shell: sudo pide
/// la contraseña enseguida, y no conviene adelantarse a su pregunta.
const MIN_WAIT: Duration = Duration::from_millis(400);

/// A partir de aquí se deja de esperar a que el servidor diga algo. Es
/// largo a propósito: sudo tarda un par de segundos en rechazar una
/// contraseña que no vale, y preguntarle a la shell antes de eso sería
/// darle a sudo la pregunta por contraseña.
const START_TIMEOUT: Duration = Duration::from_secs(10);

/// Lo que se espera a que la shell conteste quién es.
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);

/// Lo que se le deja a sudo para enterarse del Ctrl+C con el que se le
/// corta. Hasta entonces no se vuelve a escribir nada: lo que se escribiera
/// se lo quedaría como otro intento de contraseña.
const ABORT_WAIT: Duration = Duration::from_millis(1200);

/// Tope de lo que se guarda de lo que escribe el servidor mientras se
/// eleva (para buscar las marcas y poder explicar un fallo).
const MAX_SEEN: usize = 8 * 1024;

/// Tope de lo que se recuerda de la línea que el usuario está escribiendo.
const MAX_TYPED: usize = 64;

/// La orden que abre la shell de root.
fn elevate_command() -> Vec<u8> {
    b"sudo -p '[GodRemote'sudo']:' -i\r".to_vec()
}

/// La orden que pregunta quién es la shell: escribe la marca y el número
/// de usuario (`0` es root).
fn who_command() -> Vec<u8> {
    b"printf '[GodRemote'root']: %s\\n' \"$(id -u)\"\r".to_vec()
}

/// En qué anda la elevación a root de una pestaña.
#[derive(Default)]
enum State {
    /// No se ha pedido (o ya no se es root).
    #[default]
    Off,
    /// Se ha escrito `sudo -i` y se espera: o pide la contraseña, o ya ha
    /// abierto la shell de root. `tried`: ya se le ha mandado una
    /// contraseña, así que si vuelve a pedirla es que no valía.
    Starting { since: Instant, tried: bool },
    /// Sudo pide la contraseña; la aplicación todavía no la ha preguntado.
    Needed,
    /// Se le ha preguntado al usuario y se espera su respuesta.
    Asking(Receiver<Option<String>>),
    /// Se ha preguntado a la shell quién es.
    Checking { since: Instant },
    /// Se le ha cortado a sudo con Ctrl+C y se le deja enterarse antes de
    /// dejar volver a elevar.
    Aborting { since: Instant },
    /// La shell es de root.
    On,
}

/// Cómo se ve la elevación en la cabecera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// No se es root: se puede elevar.
    Off,
    /// Se está elevando (o preguntando la contraseña).
    Busy,
    /// La pestaña está en una shell de root.
    Root,
}

/// La elevación a root de una pestaña.
#[derive(Default)]
pub struct Elevation {
    state: State,
    /// Lo último que ha escrito el servidor mientras se eleva: para buscar
    /// las marcas y para poder decir por qué no ha podido. Se vacía al
    /// terminar.
    seen: String,
    /// Cuándo llegó lo último que escribió.
    last_output: Option<Instant>,
    /// Lo que el usuario lleva escrito en la línea (mientras es root), para
    /// notar que sale de la shell de root.
    typed: String,
    /// Lo que sudo dijo antes de que se le preguntara a la shell quién es
    /// (ahí está la explicación de un fallo: «no está en el fichero
    /// sudoers»…), ya acotado y saneado.
    said: Option<String>,
}

impl Elevation {
    /// Olvida lo que llevara mirado (se vuelve a leer desde cero).
    fn forget(&mut self) {
        self.seen.clear();
        self.last_output = None;
        self.typed.clear();
        self.said = None;
    }
}

impl TerminalView {
    /// Cómo se ve ahora la elevación a root de esta pestaña.
    pub fn root_shown(&self) -> Shown {
        match self.root.state {
            State::Off => Shown::Off,
            State::On => Shown::Root,
            _ => Shown::Busy,
        }
    }

    /// Hay algo en marcha: conviene volver a dibujar pronto.
    pub fn is_elevating(&self) -> bool {
        !matches!(self.root.state, State::Off | State::On)
    }

    /// Escribe `sudo -i` en la sesión que ya está abierta. No hace nada si
    /// ya es root o si hay algo en marcha.
    pub fn elevate_to_root(&mut self) {
        if self.state != ConnState::Connected || !matches!(self.root.state, State::Off) {
            return;
        }
        self.root.forget();
        self.root.state = State::Starting {
            since: Instant::now(),
            tried: false,
        };
        let line = elevate_command();
        self.send_raw(line);
    }

    /// Escribe `exit` para cerrar la shell de root y volver a la de antes.
    pub fn leave_root(&mut self) {
        if !matches!(self.root.state, State::On) {
            return;
        }
        self.root.state = State::Off;
        self.root.forget();
        self.send_raw(b"exit\r".to_vec());
    }

    /// Sudo pide la contraseña y aún no se ha preguntado: la aplicación lo
    /// mira en cada fotograma para abrir la pregunta.
    pub fn root_needs_password(&self) -> bool {
        matches!(self.root.state, State::Needed)
    }

    /// La aplicación ya está preguntando la contraseña; por aquí llegará
    /// (o no, si el usuario cancela).
    pub fn root_asking(&mut self, answer: Receiver<Option<String>>) {
        if matches!(self.root.state, State::Needed) {
            self.root.state = State::Asking(answer);
        }
    }

    /// Todo lo de root vuelve a cero: la conexión se ha cerrado o se ha
    /// vuelto a abrir, así que la shell de root (si la había) ya no existe.
    pub(super) fn root_reset(&mut self) {
        self.root.state = State::Off;
        self.root.forget();
    }

    /// Lo que escribe el servidor, para buscar las marcas de sudo y la
    /// respuesta de `id -u`.
    pub(super) fn root_output(&mut self, data: &[u8]) {
        if matches!(self.root.state, State::Off | State::On) {
            return;
        }
        let text = String::from_utf8_lossy(data);
        // Solo cuenta como «ha dicho algo» lo que lleva letras: tras leer
        // la contraseña, sudo escribe un salto de línea y se queda un par
        // de segundos comprobándola, y en ese rato no se le puede escribir
        // nada (se lo quedaría como otro intento).
        if text.chars().any(|c| !c.is_whitespace() && !c.is_control()) {
            self.root.last_output = Some(Instant::now());
        }
        self.root.seen.push_str(&text);
        // Solo hace falta el final: lo de antes ya se ha mirado.
        if self.root.seen.len() > MAX_SEEN {
            let keep = self.root.seen.len() - MAX_SEEN;
            let keep = (keep..self.root.seen.len())
                .find(|at| self.root.seen.is_char_boundary(*at))
                .unwrap_or(self.root.seen.len());
            self.root.seen = self.root.seen.split_off(keep);
        }
        if matches!(self.root.state, State::Needed | State::Asking(_)) {
            if let Some(why) = gave_up(&self.root.seen) {
                self.root_reset();
                self.notices.push(trf!(
                    "sudo ha dejado de esperar la contraseña: {detalle}",
                    detalle = why
                ));
            }
        } else if self.root.seen.contains(ASK_MARK) {
            self.asked_for_a_password();
        } else if let State::Checking { .. } = self.root.state
            && let Some(uid) = uid_told(&self.root.seen)
        {
            self.root_answered(uid);
        }
    }

    /// Sudo ha pedido la contraseña.
    fn asked_for_a_password(&mut self) {
        let tried = match self.root.state {
            State::Starting { tried, .. } => tried,
            // Si la pide mientras se le preguntaba quién era, lo que se
            // escribió se lo ha quedado como contraseña: no era secreto,
            // pero hay que volver a preguntar.
            State::Checking { .. } => true,
            _ => return,
        };
        let why = sudo_said(&self.root.seen);
        self.root.forget();
        if tried {
            // No valía: se le corta a sudo y se deja el terminal como
            // estaba.
            self.abort();
            self.notices.push(match why {
                Some(detail) => trf!("La contraseña de sudo no vale: {detalle}", detalle = detail),
                None => tr("La contraseña de sudo no vale").to_string(),
            });
            return;
        }
        self.root.state = State::Needed;
    }

    /// La shell ha dicho quién es.
    fn root_answered(&mut self, uid: u32) {
        let why = self.root.said.take().or_else(|| sudo_said(&self.root.seen));
        self.root.forget();
        if uid == 0 {
            self.root.state = State::On;
            self.extras
                .info(tr("Esta pestaña está como root").to_string());
            return;
        }
        self.root.state = State::Off;
        self.notices.push(match why {
            Some(detail) => trf!(
                "sudo no ha abierto una shell de root: {detalle}",
                detalle = detail
            ),
            None => tr("sudo no ha abierto una shell de root").to_string(),
        });
    }

    /// Lo que hay que hacer en cada fotograma mientras se eleva.
    pub(super) fn root_tick(&mut self) {
        let now = Instant::now();
        match &mut self.root.state {
            State::Off | State::On | State::Needed => {}
            State::Starting { since, .. } => {
                // Cuando el servidor se calla (o ya ha tardado bastante),
                // se le pregunta a la shell quién es.
                let waited = now.duration_since(*since);
                // Solo cuando el servidor ha dicho algo y luego se ha
                // callado: mientras no diga nada puede estar a punto de
                // pedir la contraseña, y lo que se escribiera se lo
                // quedaría como tal.
                let quiet = self
                    .root
                    .last_output
                    .is_some_and(|at| now.duration_since(at) >= QUIET);
                if waited >= MIN_WAIT && (quiet || waited >= START_TIMEOUT) {
                    // Lo que sudo haya dicho se guarda: es la explicación
                    // de un fallo, y lo que viene ahora es la respuesta de
                    // la shell.
                    self.root.said = sudo_said(&self.root.seen);
                    self.root.seen.clear();
                    self.root.state = State::Checking { since: now };
                    self.send_raw(who_command());
                }
            }
            State::Asking(answer) => match answer.try_recv() {
                Ok(Some(password)) => self.send_sudo_password(password),
                // Ha cancelado (o la pregunta se ha perdido): se deja el
                // terminal como estaba.
                Ok(None) | Err(TryRecvError::Closed) => {
                    self.abort();
                    self.extras.info(tr("Cancelado").to_string());
                }
                Err(TryRecvError::Empty) => {}
            },
            State::Aborting { since } => {
                if now.duration_since(*since) >= ABORT_WAIT {
                    self.root_reset();
                }
            }
            State::Checking { since } => {
                if now.duration_since(*since) >= CHECK_TIMEOUT {
                    self.root.state = State::Off;
                    self.root.forget();
                    self.notices.push(
                        tr(
                            "No se ha podido saber si sudo ha abierto una shell de root: la \
                            pestaña sigue como estaba",
                        )
                        .to_string(),
                    );
                }
            }
        }
    }

    /// Le corta a sudo con Ctrl+C y espera a que se entere: hasta entonces
    /// no se vuelve a elevar, porque lo que se escribiera se lo quedaría
    /// como otro intento de contraseña.
    fn abort(&mut self) {
        self.root.forget();
        self.root.state = State::Aborting {
            since: Instant::now(),
        };
        self.send_raw(vec![0x03]);
    }

    /// Manda la contraseña a sudo por la entrada del terminal y la suelta.
    /// No pasa por nada que la guarde (ni macro, ni difusión, ni historial,
    /// ni disparadores): va derecha al pseudo-terminal, donde sudo la lee
    /// con el eco apagado.
    fn send_sudo_password(&mut self, password: String) {
        self.root.forget();
        self.root.state = State::Starting {
            since: Instant::now(),
            tried: true,
        };
        if self.state != ConnState::Connected {
            return;
        }
        let mut line = Vec::with_capacity(password.len() + 1);
        line.extend_from_slice(password.as_bytes());
        line.push(b'\n');
        let _ = self.backend.cmd.send(super::TermCmd::Input(line));
    }

    /// Lo que el usuario envía mientras la pestaña es root: `exit`,
    /// `logout` o Ctrl+D cierran la shell de root, así que el aviso deja de
    /// verse.
    ///
    /// Si lo que termina es otra cosa (un `exit` dentro de otro programa),
    /// el aviso desaparece antes de tiempo y basta con volver a elevar: más
    /// vale eso que decir que se es root cuando ya no se es.
    pub(super) fn root_input(&mut self, data: &[u8]) {
        if !matches!(self.root.state, State::On) {
            return;
        }
        for byte in data {
            match byte {
                // Intro: se mira la línea entera.
                b'\r' | b'\n' => {
                    let line = std::mem::take(&mut self.root.typed);
                    if leaves_the_shell(&line) {
                        self.root_reset();
                        return;
                    }
                }
                // Ctrl+D con la línea vacía termina la shell; Ctrl+C y
                // Ctrl+U la borran.
                0x04 => {
                    if self.root.typed.trim().is_empty() {
                        self.root_reset();
                        return;
                    }
                }
                0x03 | 0x15 => self.root.typed.clear(),
                0x7f | 0x08 => {
                    self.root.typed.pop();
                }
                byte if *byte >= 0x20 && self.root.typed.len() < MAX_TYPED => {
                    self.root.typed.push(*byte as char)
                }
                _ => {}
            }
        }
    }
}

/// `true` si la línea termina la shell en la que se escribe.
fn leaves_the_shell(line: &str) -> bool {
    let line = line.trim();
    matches!(line, "exit" | "logout") || line.starts_with("exit ")
}

/// El número de usuario que ha dicho la shell, si lo ha dicho.
fn uid_told(seen: &str) -> Option<u32> {
    let (_, rest) = seen.rsplit_once(WHO_MARK)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    // Puede que el número esté partido en dos trozos de lo que llega: se
    // espera a tenerlo entero (hasta el salto de línea).
    if digits.is_empty() || !rest[digits.len()..].contains(['\r', '\n']) {
        return None;
    }
    digits.parse().ok()
}

/// La línea con la que sudo dice que ya no espera la contraseña, si lo ha
/// dicho. (Mientras la espera no escribe nada; lo que llegue de otros, como la
/// barra de tmux o un aviso a todos los terminales, no cuenta.)
fn gave_up(seen: &str) -> Option<String> {
    let mut whole = seen.split_inclusive('\n').filter(|l| l.ends_with('\n'));
    let said = whole.find(|line| line.trim_start().starts_with("sudo: "))?;
    Some(crate::containers::shown(said.trim(), 200))
}

/// La línea con la que sudo ha explicado el fallo, si ha dicho algo. Es
/// texto del servidor: se recorta y se le quitan los caracteres de control
/// y los que invierten la escritura, como en el explorador.
fn sudo_said(seen: &str) -> Option<String> {
    let said = seen
        .lines()
        .map(str::trim)
        .filter(|line| !line.contains(ASK_MARK) && !line.contains('\u{1b}'))
        .rfind(|line| {
            let lower = line.to_lowercase();
            lower.starts_with("sudo:")
                || lower.contains("sudoers")
                || lower.contains("not allowed to")
                || lower.contains("incorrect password")
                || lower.contains("try again")
        })?;
    Some(crate::containers::shown(said, 200))
}

/// El botón de la cabecera del terminal: elevar a root, o salir de la
/// shell de root cuando ya se es.
pub fn header_button(ui: &mut egui::Ui, term: &mut TerminalView) {
    match term.root_shown() {
        Shown::Busy => {
            ui.spinner();
            ui.label(tr("Elevando a root…"));
        }
        Shown::Root => {
            ui.label(
                RichText::new(tr("⚠ root"))
                    .color(crate::theme::warn_color())
                    .strong(),
            )
            .on_hover_text(tr(
                "Esta pestaña está en una shell de root: cuidado con lo que se hace.",
            ));
            if ui
                .small_button(tr("⬇ Salir de root"))
                .on_hover_text(tr("Escribe «exit» para volver a tu shell de antes"))
                .clicked()
            {
                term.leave_root();
            }
        }
        Shown::Off => {
            // Con una aplicación a pantalla completa (un editor, htop…) lo
            // que se escriba no es para la shell.
            let busy = term.in_alternate_screen();
            let response = ui
                .add_enabled(!busy, egui::Button::new(tr("⬆ Elevar a root")))
                .on_hover_text(tr(
                    "Abre una shell de root en esta misma sesión con «sudo -i»: no se abre otra \
                     conexión. Si sudo pide la contraseña, se pregunta y no se guarda.",
                ))
                .on_disabled_hover_text(tr(
                    "Hay una aplicación ocupando el terminal: sal de ella para elevar a root",
                ));
            if response.clicked() {
                term.elevate_to_root();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Las dos órdenes llevan la marca partida, para que el eco de la línea
    /// que se teclea no se confunda con lo que escriben sudo y `printf`.
    #[test]
    fn the_commands_do_not_carry_the_marks_they_look_for() {
        let elevate = String::from_utf8(elevate_command()).unwrap();
        assert!(elevate.starts_with("sudo -p "), "{elevate}");
        assert!(elevate.contains(" -i"), "{elevate}");
        assert!(!elevate.contains(ASK_MARK), "{elevate}");
        let who = String::from_utf8(who_command()).unwrap();
        assert!(!who.contains(WHO_MARK), "{who}");
        assert!(who.contains("id -u"), "{who}");
        // Y las dos acaban en Intro, y en nada más.
        for line in [&elevate, &who] {
            assert!(line.ends_with('\r'), "{line}");
            assert_eq!(line.matches('\r').count(), 1, "{line}");
            assert!(!line.contains('\n'), "{line}");
        }
        // La contraseña no aparece en ninguna orden: va por la entrada.
        assert!(!elevate.contains("-S") && !who.contains("-S"));
    }

    /// Lo que las órdenes escriben de verdad, tal como lo haría una shell
    /// con las comillas: eso es lo que se busca.
    #[test]
    fn a_shell_would_write_just_the_marks() {
        assert_eq!(shell_would_write("'[GodRemote'sudo']:'"), ASK_MARK);
        assert_eq!(
            shell_would_write("'[GodRemote'root']: %s\\n'"),
            format!("{WHO_MARK}%s\\n")
        );
    }

    /// Quita las comillas simples de una palabra, como haría una shell.
    fn shell_would_write(word: &str) -> String {
        word.replace('\'', "")
    }

    #[test]
    fn the_shell_says_who_it_is_with_a_number() {
        assert_eq!(uid_told(&format!("{WHO_MARK}0\n")), Some(0));
        assert_eq!(uid_told(&format!("{WHO_MARK}1000\r\n")), Some(1000));
        // Aún no ha llegado entero: se espera.
        assert_eq!(uid_told(&format!("{WHO_MARK}10")), None);
        assert_eq!(uid_told(WHO_MARK), None);
        // El eco de la propia orden no dice nada.
        assert_eq!(
            uid_told("printf '[GodRemote'root']: %s\\n' \"$(id -u)\"\r\n"),
            None
        );
        // Lo que diga el servidor no cuela: solo un número.
        assert_eq!(uid_told(&format!("{WHO_MARK}root\n")), None);
        assert_eq!(uid_told(&format!("{WHO_MARK}0x0\n")), Some(0));
        assert_eq!(uid_told("nada de nada\n"), None);
        // Si lo dice dos veces, la última.
        assert_eq!(uid_told(&format!("{WHO_MARK}1000\n{WHO_MARK}0\n")), Some(0));
    }

    #[test]
    fn what_sudo_said_is_cut_down_before_being_shown() {
        let said = sudo_said("sudo: 3 incorrect password attempts\n").unwrap();
        assert!(said.contains("3 incorrect password attempts"), "{said}");
        let said = sudo_said("ana is not in the sudoers file.\n").unwrap();
        assert!(said.contains("not in the sudoers file"), "{said}");
        // Sin nada que contar, nada.
        assert_eq!(sudo_said("Last login: hoy\n$ "), None);
        assert_eq!(sudo_said(""), None);
        // Caracteres de control y de los que invierten la escritura: nada
        // de eso llega tal cual, y se acota.
        let nasty = format!("sudo: \u{202e}odanrob\u{7} {}", "x".repeat(400));
        let said = sudo_said(&nasty).unwrap();
        assert!(!said.contains('\u{202e}'), "{said}");
        assert!(!said.chars().any(char::is_control), "{said}");
        assert!(said.chars().count() <= 201, "{}", said.chars().count());
        // La propia pregunta de sudo no es una explicación.
        assert_eq!(sudo_said(&format!("{ASK_MARK} ")), None);
    }

    #[test]
    fn leaving_the_root_shell_is_noticed() {
        assert!(leaves_the_shell("exit"));
        assert!(leaves_the_shell("  logout  "));
        assert!(leaves_the_shell("exit 0"));
        assert!(!leaves_the_shell("exits"));
        assert!(!leaves_the_shell("echo exit"));
        assert!(!leaves_the_shell(""));
    }
}
