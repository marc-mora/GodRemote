//! Avisos del sistema operativo: lo que GodRemote cuenta fuera de su propia
//! ventana, para enterarse con la aplicación minimizada o detrás de otra.
//!
//! Aquí está lo común —qué se avisa, cuándo y con qué texto— y en los
//! submódulos lo de cada sistema: `notify-send` o D-Bus en Linux, el globo
//! del área de notificación en Windows y `osascript` en macOS. Donde no hay
//! forma de avisar, se calla: esto nunca hace fallar nada.
//!
//! **Nada de datos de más**: el texto del aviso lo ve el escritorio y suele
//! quedar en su historial, así que solo lleva el nombre de la pestaña (el
//! del equipo) y qué ha pasado. Nunca contraseñas, ni órdenes, ni líneas de
//! la salida del terminal; [`clean`] además quita los saltos de línea y lo
//! recorta.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::mark;
use crate::ssh::Waker;

#[cfg(all(unix, not(target_os = "macos")))]
mod linux;
#[cfg(all(unix, not(target_os = "macos")))]
use linux as platform;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

/// Sistemas sin avisos (ninguno de los tres): se calla.
#[cfg(not(any(unix, windows)))]
mod platform {
    pub(super) fn available() -> bool {
        false
    }
    pub(super) fn send(_title: &str, _body: &str, _tab: Option<u64>) {}
}

#[cfg(test)]
mod tests;

/// Nombre con el que GodRemote se presenta al escritorio (no se traduce).
pub const APP_NAME: &str = "GodRemote";

/// Lo más largo que sale hacia el escritorio. Lo que pase se corta: en un
/// aviso no cabe más, y cuanto menos salga de aquí, mejor.
const MAX_TITLE: usize = 80;
const MAX_BODY: usize = 200;

/// Un aviso igual que otro reciente no se repite hasta pasado esto.
const SAME_AGAIN: Duration = Duration::from_secs(60);
/// Avisos como mucho en [`WINDOW`]: una ráfaga no llena el escritorio.
const MAX_IN_WINDOW: usize = 5;
const WINDOW: Duration = Duration::from_secs(60);
/// Textos recordados para no repetirlos (de sobra para [`MAX_IN_WINDOW`]).
const REMEMBERED: usize = 16;

/// Qué ha pasado. Cada cosa se puede activar o desactivar por separado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Event {
    /// Ha terminado una orden larga.
    CommandDone,
    /// Ha saltado un disparador.
    Trigger,
    /// Una comprobación programada del panel de estado ha fallado.
    CheckFailed,
    /// Ha terminado una transferencia de ficheros.
    TransferDone,
    /// Una pestaña ha perdido la conexión.
    Disconnected,
}

impl Event {
    pub const ALL: [Event; 5] = [
        Event::CommandDone,
        Event::Trigger,
        Event::CheckFailed,
        Event::TransferDone,
        Event::Disconnected,
    ];

    /// Su casilla en los ajustes (sin traducir: `tr` al pintarla).
    pub fn label(self) -> &'static str {
        match self {
            Event::CommandDone => mark!("Cuando termina una orden larga"),
            Event::Trigger => mark!("Cuando salta un disparador"),
            Event::CheckFailed => {
                mark!("Cuando avisa una comprobación, una copia programada o un fichero vigilado")
            }
            Event::TransferDone => mark!("Cuando termina una transferencia de ficheros"),
            Event::Disconnected => mark!("Cuando se pierde una conexión"),
        }
    }
}

/// Cuándo avisa el sistema operativo (en `Settings::system_notices`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemNotices {
    /// Avisar también por el escritorio, y no solo dentro de la ventana.
    #[serde(rename = "activados")]
    pub enabled: bool,
    /// Solo cuando la ventana de GodRemote no tiene el foco (de fábrica).
    #[serde(rename = "solo_sin_foco")]
    pub only_unfocused: bool,
    #[serde(rename = "fin_de_orden")]
    pub command_done: bool,
    #[serde(rename = "disparador")]
    pub trigger: bool,
    #[serde(rename = "comprobacion_fallida")]
    pub check_failed: bool,
    #[serde(rename = "transferencia")]
    pub transfer_done: bool,
    #[serde(rename = "desconexion")]
    pub disconnected: bool,
}

impl Default for SystemNotices {
    fn default() -> Self {
        Self {
            enabled: true,
            only_unfocused: true,
            command_done: true,
            trigger: true,
            check_failed: true,
            transfer_done: true,
            disconnected: true,
        }
    }
}

impl SystemNotices {
    /// La casilla de ese suceso (para pintarla y para mirarla).
    pub fn wants_mut(&mut self, event: Event) -> &mut bool {
        match event {
            Event::CommandDone => &mut self.command_done,
            Event::Trigger => &mut self.trigger,
            Event::CheckFailed => &mut self.check_failed,
            Event::TransferDone => &mut self.transfer_done,
            Event::Disconnected => &mut self.disconnected,
        }
    }

    pub fn wants(&self, event: Event) -> bool {
        match event {
            Event::CommandDone => self.command_done,
            Event::Trigger => self.trigger,
            Event::CheckFailed => self.check_failed,
            Event::TransferDone => self.transfer_done,
            Event::Disconnected => self.disconnected,
        }
    }
}

/// Decide qué avisos salen al escritorio: los ajustes, el foco de la
/// ventana y que no se repitan ni se acumulen. No sabe nada del sistema
/// operativo (así se puede probar entera).
#[derive(Default)]
pub struct Notifier {
    settings: SystemNotices,
    /// La ventana de GodRemote tiene el foco.
    focused: bool,
    /// Textos ya avisados, con cuándo (para no repetirlos).
    said: VecDeque<(String, Instant)>,
    /// Cuándo salió cada uno de los últimos avisos (para el tope).
    sent: VecDeque<Instant>,
    /// Cuántos se han callado por repetidos o por pasarse del tope.
    silenced: u64,
}

impl Notifier {
    /// Lo que hay que saber en cada fotograma.
    pub fn configure(&mut self, settings: &SystemNotices, focused: bool) {
        if self.settings != *settings {
            self.settings = settings.clone();
        }
        self.focused = focused;
    }

    /// Si este aviso sale al escritorio (y lo da por salido). `key` es su
    /// texto: dos avisos con el mismo texto seguidos son uno solo.
    pub fn accepts(&mut self, event: Event, key: &str, now: Instant) -> bool {
        if !self.settings.enabled || !self.settings.wants(event) {
            return false;
        }
        if self.focused && self.settings.only_unfocused {
            return false;
        }
        self.said
            .retain(|(_, at)| now.saturating_duration_since(*at) < SAME_AGAIN);
        if self.said.iter().any(|(text, _)| text == key) {
            self.silenced += 1;
            return false;
        }
        self.sent
            .retain(|at| now.saturating_duration_since(*at) < WINDOW);
        if self.sent.len() >= MAX_IN_WINDOW {
            self.silenced += 1;
            return false;
        }
        self.said.push_back((key.to_string(), now));
        while self.said.len() > REMEMBERED {
            self.said.pop_front();
        }
        self.sent.push_back(now);
        true
    }

    /// Cuántos avisos se han callado por repetidos o por el tope.
    pub fn silenced(&self) -> u64 {
        self.silenced
    }
}

/// El usuario ha pulsado un aviso del escritorio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Activation {
    /// La pestaña que lo provocó, si se sabe.
    pub tab: Option<u64>,
}

#[derive(Default)]
struct Shared {
    notifier: Notifier,
    /// Para despertar a la ventana cuando se pulsa un aviso.
    waker: Option<Waker>,
    /// Aviso pulsado, a la espera de que la ventana lo recoja.
    activation: Option<Activation>,
}

/// Un candado envenenado (alguien entró en pánico con él) no deja sin
/// avisos a lo que queda de sesión: aquí dentro no hay nada que corromper.
fn shared() -> MutexGuard<'static, Shared> {
    static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();
    SHARED
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Deja dicho cómo se despierta a la ventana (al arrancar).
pub fn install(waker: Waker) {
    shared().waker = Some(waker);
    // Averiguar con qué se avisa en este equipo cuesta lanzar un programa:
    // se hace ya, en un hilo, para que luego nadie espere por ello.
    let _ = std::thread::Builder::new()
        .name("godremote-aviso".into())
        .spawn(|| {
            available();
        });
}

/// Los ajustes y el foco de este fotograma.
pub fn configure(settings: &SystemNotices, focused: bool) {
    shared().notifier.configure(settings, focused);
}

/// Este sistema sabe enseñar avisos. Se mira una sola vez, y la primera
/// puede tardar (lanza un programa): [`install`] lo adelanta en un hilo.
pub fn available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(platform::available)
}

/// Avisa por el escritorio, si toca. `title` suele ser el nombre de la
/// pestaña y `body` qué ha pasado; `tab` es la pestaña que se enseñará si
/// el usuario pulsa el aviso.
///
/// No bloquea: el sistema se atiende en otro hilo.
pub fn post(event: Event, title: &str, body: &str, tab: Option<u64>) {
    // El aviso sale en la pantalla (y lleva el nombre de la pestaña, y a
    // veces lo que dice un servidor): con el modo presentación va tapado
    // (véase [`crate::mask`]).
    let title = clean(&crate::mask::foreign(title), MAX_TITLE);
    let body = clean(&crate::mask::foreign(body), MAX_BODY);
    {
        // (Sin el candado puesto al lanzar el hilo: él también lo pide.)
        let mut shared = shared();
        if !shared
            .notifier
            .accepts(event, &format!("{title}\n{body}"), Instant::now())
        {
            return;
        }
    }
    let _ = std::thread::Builder::new()
        .name("godremote-aviso".into())
        .spawn(move || {
            if available() {
                platform::send(&title, &body, tab);
            }
        });
}

/// Un aviso de prueba, el que pide el usuario desde los ajustes: sale
/// aunque la ventana esté delante y aunque se repita.
pub fn test(title: &str, body: &str) {
    let title = clean(title, MAX_TITLE);
    let body = clean(body, MAX_BODY);
    let _ = std::thread::Builder::new()
        .name("godremote-aviso".into())
        .spawn(move || {
            if available() {
                platform::send(&title, &body, None);
            }
        });
}

/// Un aviso pulsado por el usuario (lo llaman los submódulos; en macOS no se
/// sabe cuándo se pulsa).
#[cfg(any(not(target_os = "macos"), test))]
fn activated(tab: Option<u64>) {
    let waker = {
        let mut shared = shared();
        shared.activation = Some(Activation { tab });
        shared.waker.clone()
    };
    if let Some(waker) = waker {
        waker();
    }
}

/// Recoge el aviso pulsado, si lo hay.
pub fn take_activation() -> Option<Activation> {
    shared().activation.take()
}

/// Cuántos avisos se han callado por repetidos o por el tope.
pub fn silenced() -> u64 {
    shared().notifier.silenced()
}

/// Deja un texto en condiciones de salir al escritorio: en una sola línea,
/// sin caracteres de control ni signos de marcado, y recortado a `max`
/// caracteres (con «…» si se ha cortado).
pub fn clean(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max * 4));
    let mut space = true;
    for c in text.chars() {
        // Los saltos de línea y los tabuladores pasan a ser un espacio; el
        // marcado («<b>») lo interpretan algunos escritorios, así que sus
        // signos también.
        let c = if c.is_control() || c == '<' || c == '>' {
            ' '
        } else {
            c
        };
        if c == ' ' {
            if !space {
                out.push(' ');
                space = true;
            }
            continue;
        }
        space = false;
        out.push(c);
    }
    let out = out.trim_end();
    match out.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", out[..at].trim_end()),
        None => out.to_string(),
    }
}
