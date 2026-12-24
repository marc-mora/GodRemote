//! El teclado del terminal con el mapa de teclas ([`crate::keymap`]):
//! copiar, pegar, buscar y saltar entre indicadores; lo que llega ya
//! convertido por el sistema (Ctrl+C, Ctrl+V…); y Alt, que es Meta
//! (Esc+tecla) salvo la tecla Opción de macOS mientras escriba caracteres
//! (véase `crate::keymap::AltKeys`).

use egui::{Event, Key, Modifiers};

use super::{TermInput, TerminalView};
use crate::keymap::{
    Action, AltKeys, Keymap, System, clipboard_combos, is_control_key, key_char, types_text,
};
use crate::macros::Shortcut;

/// Lo que el terminal pide a la interfaz tras una pulsación.
#[derive(Debug, PartialEq)]
pub(super) enum Clip {
    Nothing,
    /// Poner este texto en el portapapeles.
    Copy(String),
    /// Pedir el portapapeles al sistema: llega después como `Event::Paste`.
    RequestPaste,
}

impl Clip {
    pub(super) fn apply(self, ctx: &egui::Context) {
        match self {
            Clip::Nothing => {}
            Clip::Copy(text) => ctx.copy_text(text),
            Clip::RequestPaste => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
        }
    }
}

/// Una tecla pulsada: con qué modificadores, si es una repetición por
/// mantenerla y si el Ctrl es el de la derecha. `physical`: la tecla en la
/// posición de un teclado estadounidense (para Opción como Meta en macOS).
#[derive(Debug, Clone, Copy)]
pub(super) struct KeyPress {
    pub key: Key,
    pub physical: Option<Key>,
    pub modifiers: Modifiers,
    pub repeat: bool,
    pub right_ctrl: bool,
}

/// Lo que puede tardar en llegar el portapapeles pedido (segundos). Si el
/// sistema no tiene texto que dar, no llega nada.
const PASTE_WAIT: f64 = 2.0;

/// Lo que se envía por un texto tecleado (`Event::Text`, que llega aparte de
/// la tecla) con estos modificadores; `None`: nada, porque ya lo ha enviado
/// la tecla.
///
/// - Sin Alt, o con Opción escribiendo caracteres en macOS (`@` con
///   Opción+2 en un Mac español), o con AltGr (que no llega como Alt): el
///   texto tal cual.
/// - Alt como Meta en Windows y Linux: con una letra, nada (la tecla ya ha
///   enviado Esc+letra, con su mayúscula si la lleva); con otro carácter
///   ASCII (`Alt+.`, `Alt+2`, `Alt+_`), Esc y el carácter; lo demás, tal
///   cual.
/// - Opción como Meta en macOS: nada. El texto es el carácter que habría
///   compuesto Opción; Esc y la tecla los envía la propia tecla.
pub(super) fn typed_text(alt: AltKeys, modifiers: Modifiers, text: &str) -> Option<Vec<u8>> {
    if !alt.is_meta(modifiers) {
        return Some(text.as_bytes().to_vec());
    }
    if alt.system == System::Mac {
        return None;
    }
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphabetic() => None,
        (Some(c), None) if c == ' ' || c.is_ascii_graphic() => Some(vec![0x1b, c as u8]),
        _ => Some(text.as_bytes().to_vec()),
    }
}

/// Opción como Meta en macOS, con una tecla que escribe y no es una letra
/// (las letras ya las envía `key_bytes` como Esc+letra): Esc y lo que da la
/// tecla sin Opción. Los números, por su posición (Opción+2 es Esc 2 aunque
/// la distribución ponga ahí otra cosa con Opción).
fn mac_meta_bytes(alt: AltKeys, press: &KeyPress) -> Option<Vec<u8>> {
    if alt.system != System::Mac || !alt.is_meta(press.modifiers) {
        return None;
    }
    let digit = press
        .physical
        .and_then(key_char)
        .filter(|c| c.is_ascii_digit() && !press.modifiers.shift);
    let c = digit.or_else(|| key_char(press.key).filter(|c| !c.is_ascii_alphabetic()))?;
    Some(vec![0x1b, c as u8])
}

/// Lo que se sigue de un evento de teclado al siguiente en un fotograma.
pub(super) struct Typing {
    /// Los modificadores al final del fotograma (para copiar y pegar, que
    /// llegan sin los suyos).
    frame: Modifiers,
    /// Los de la última tecla: el texto llega detrás de su tecla y vale con
    /// ellos, no con los del final del fotograma (Alt puede haberse soltado
    /// ya).
    text: Modifiers,
    /// Con qué Ctrl se pulsa cada combinación (véase
    /// [`crate::keymap::right_ctrl_after`]).
    right_ctrl: bool,
}

impl Typing {
    /// Al empezar a mirar los eventos del fotograma.
    pub(super) fn new(frame: Modifiers, right_ctrl: bool) -> Self {
        Self {
            frame,
            text: frame,
            right_ctrl,
        }
    }
}

impl TerminalView {
    /// Un evento de teclado (o de copiar y pegar) con el foco en el
    /// terminal, en el orden en que llegan. `alt`: cómo se trata Alt
    /// (Opción en macOS); `rows`: filas que se ven; `now`: la hora de egui.
    pub(super) fn keyboard_event(
        &mut self,
        keymap: &Keymap,
        alt: AltKeys,
        typing: &mut Typing,
        event: Event,
        rows: u16,
        now: f64,
    ) -> Clip {
        typing.right_ctrl = crate::keymap::right_ctrl_after(&event, typing.right_ctrl);
        match event {
            Event::Text(text) => {
                if let Some(bytes) = typed_text(alt, typing.text, &text) {
                    self.input(TermInput::Bytes(bytes));
                }
                Clip::Nothing
            }
            // Copiar, cortar y pegar con la tecla del sistema (Ctrl+C…), y
            // el portapapeles pedido para pegar.
            Event::Copy | Event::Cut | Event::Paste(_) => {
                self.clipboard_event(keymap, event, typing.frame, typing.right_ctrl, now)
            }
            Event::Key {
                key,
                physical_key,
                pressed: true,
                modifiers,
                repeat,
            } => {
                typing.text = modifiers;
                let press = KeyPress {
                    key,
                    physical: physical_key,
                    modifiers,
                    repeat,
                    right_ctrl: typing.right_ctrl,
                };
                self.key_pressed(keymap, alt, press, rows, now)
            }
            Event::ModifiersChanged(modifiers) => {
                typing.text = modifiers;
                Clip::Nothing
            }
            _ => Clip::Nothing,
        }
    }

    /// Una tecla pulsada con el foco en el terminal. `alt`: cómo se trata
    /// Alt (Opción en macOS); `rows`: filas que se ven; `now`: la hora de
    /// egui (segundos).
    pub(super) fn key_pressed(
        &mut self,
        keymap: &Keymap,
        alt: AltKeys,
        press: KeyPress,
        rows: u16,
        now: f64,
    ) -> Clip {
        let KeyPress {
            key,
            modifiers,
            repeat,
            right_ctrl,
            ..
        } = press;
        // Opción escribiendo caracteres (macOS): lo que escribe llega como
        // texto; la tecla no es Meta ni un atajo.
        if alt.composes(modifiers) && types_text(key) {
            return Clip::Nothing;
        }
        if let Some((shortcut, action)) = keymap
            .lookup(key, modifiers, right_ctrl)
            .filter(|(_, a)| a.in_terminal())
        {
            return self.key_action(action, &shortcut, modifiers, repeat, now);
        }
        if let Some(bytes) = mac_meta_bytes(alt, &press) {
            self.input(TermInput::Bytes(bytes));
        } else if modifiers.shift && key == Key::PageUp {
            let cur = self.parser.screen().scrollback();
            self.parser
                .screen_mut()
                .set_scrollback(cur + rows as usize / 2);
        } else if modifiers.shift && key == Key::PageDown {
            let cur = self.parser.screen().scrollback();
            self.parser
                .screen_mut()
                .set_scrollback(cur.saturating_sub(rows as usize / 2));
        } else {
            self.input(TermInput::Key(key, modifiers));
        }
        Clip::Nothing
    }

    /// Una acción del terminal pulsada con su combinación.
    fn key_action(
        &mut self,
        action: Action,
        shortcut: &Shortcut,
        modifiers: Modifiers,
        repeat: bool,
        now: f64,
    ) -> Clip {
        match action {
            Action::Search => {
                if !repeat {
                    self.open_search();
                }
            }
            Action::PreviousPrompt | Action::NextPrompt => {
                // En un programa a pantalla completa (vim, less…) la tecla
                // es suya.
                if self.parser.screen().alternate_screen() {
                    self.input(TermInput::Key(shortcut.key, modifiers));
                } else {
                    self.prompt_shortcut(action == Action::PreviousPrompt);
                }
            }
            // Mantener pulsado no repite ni la copia, ni el pegado, ni abre
            // más de una consola.
            Action::Copy if !repeat => return self.copy_or_pass(&[*shortcut]),
            Action::Paste if !repeat => return self.request_paste(now),
            Action::Console if !repeat => self.request_console(now),
            // (Las de la aplicación se atienden antes de llegar aquí.)
            _ => {}
        }
        Clip::Nothing
    }

    /// Copiar: lo seleccionado. Sin nada seleccionado, una combinación que
    /// es una tecla de control (Ctrl+C) llega al terminal como siempre, y
    /// las demás (Ctrl+Mayús+C, Ctrl+Insert) no envían nada.
    fn copy_or_pass(&mut self, combos: &[Shortcut]) -> Clip {
        if let Some(text) = self.selected_text() {
            self.selection = None;
            return Clip::Copy(text);
        }
        if let Some(control) = combos.iter().find(|c| is_control_key(c)) {
            self.input(TermInput::Key(control.key, Modifiers::CTRL));
        }
        Clip::Nothing
    }

    /// Pide el portapapeles para pegarlo aquí (Ctrl+Mayús+V, el menú, el
    /// botón derecho). Lo que llegue pasa por la protección de pegado de
    /// varias líneas.
    pub(super) fn request_paste(&mut self, now: f64) -> Clip {
        if self.viewer {
            return Clip::Nothing;
        }
        self.paste_requested = Some(now);
        Clip::RequestPaste
    }

    /// Un evento de copiar, cortar o pegar: el sistema ya ha convertido la
    /// combinación (véase [`crate::keymap`]), que se busca en el mapa como
    /// cualquier otra.
    pub(super) fn clipboard_event(
        &mut self,
        keymap: &Keymap,
        event: Event,
        modifiers: Modifiers,
        right_ctrl: bool,
        now: f64,
    ) -> Clip {
        // El portapapeles que se pidió: se pega sin más.
        if let Event::Paste(text) = &event
            && self
                .paste_requested
                .take()
                .is_some_and(|at| (0.0..=PASTE_WAIT).contains(&(now - at)))
        {
            self.user_paste(text.clone());
            return Clip::Nothing;
        }
        let combos = clipboard_combos(&event, modifiers, right_ctrl);
        let bound = combos.iter().find_map(|combo| {
            keymap
                .action(combo)
                .filter(|a| a.in_terminal())
                .map(|action| (*combo, action))
        });
        match (bound, event) {
            (Some((_, Action::Copy)), _) => self.copy_or_pass(&combos),
            (Some((_, Action::Paste)), Event::Paste(text)) => {
                self.user_paste(text);
                Clip::Nothing
            }
            (Some((_, Action::Paste)), _) => self.request_paste(now),
            (Some((combo, action)), _) => {
                self.key_action(action, &combo, combo.modifiers(), false, now)
            }
            // Sin acción: la combinación llega al terminal como tecla
            // (Ctrl+C es la interrupción, Ctrl+V es ^V, Mayús+Supr es Supr).
            (None, _) => {
                if let Some(combo) = combos.first() {
                    self.input(TermInput::Key(combo.key, combo.modifiers()));
                }
                Clip::Nothing
            }
        }
    }

    /// Al soltar el ratón tras seleccionar: copiar lo seleccionado si el
    /// ajuste lo pide.
    pub(super) fn selection_finished(&mut self, keymap: &Keymap) -> Clip {
        match self.selected_text() {
            Some(text) if keymap.copy_on_select => Clip::Copy(text),
            _ => Clip::Nothing,
        }
    }
}

/// Los eventos de un fotograma que son del terminal habiendo un menú (`open`)
/// o acabándose de cerrar (`was_open`): mientras está abierto, lo que se
/// teclea es suyo. También el Esc que lo cierra, que a la shell le cambiaría
/// la letra siguiente; lo que venga detrás ya no.
pub(super) fn past_menu(mut events: Vec<Event>, open: bool, was_open: bool) -> Vec<Event> {
    if !open && !was_open {
        return events;
    }
    let closes = |event: &Event| {
        matches!(
            event,
            Event::Key {
                key: Key::Escape,
                pressed: true,
                ..
            }
        )
    };
    match events.iter().position(closes) {
        Some(at) => events.split_off(at + 1),
        None if open => vec![],
        None => events,
    }
}

/// El menú contextual del terminal: se abre con el botón derecho o, si el
/// botón derecho pega, con Ctrl+clic derecho (`open`).
pub(crate) fn context_popup(response: &egui::Response, open: bool) -> egui::Popup<'static> {
    use egui::{PointerButton, SetOpenCommand};
    // (Con `clicked` lo cerrarían también Intro y Espacio.)
    let clicked = response.clicked_by(PointerButton::Primary);
    let command = if open {
        Some(SetOpenCommand::Bool(true))
    } else if clicked || response.secondary_clicked() {
        Some(SetOpenCommand::Bool(false))
    } else {
        None
    };
    egui::Popup::menu(response)
        .open_memory(command)
        .at_pointer_fixed()
}

#[cfg(test)]
mod tests;
