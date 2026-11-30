//! El teclado del terminal con el mapa de teclas ([`crate::keymap`]):
//! copiar, pegar, buscar y saltar entre indicadores; y lo que llega ya
//! convertido por el sistema (Ctrl+C, Ctrl+V…).

use egui::{Event, Key, Modifiers};

use super::{TermInput, TerminalView};
use crate::keymap::{Action, Keymap, clipboard_combos, is_control_key};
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
/// mantenerla y si el Ctrl es el de la derecha.
#[derive(Debug, Clone, Copy)]
pub(super) struct KeyPress {
    pub key: Key,
    pub modifiers: Modifiers,
    pub repeat: bool,
    pub right_ctrl: bool,
}

/// Lo que puede tardar en llegar el portapapeles pedido (segundos). Si el
/// sistema no tiene texto que dar, no llega nada.
const PASTE_WAIT: f64 = 2.0;

impl TerminalView {
    /// Una tecla pulsada con el foco en el terminal. `rows`: filas que se
    /// ven; `now`: la hora de egui (segundos).
    pub(super) fn key_pressed(
        &mut self,
        keymap: &Keymap,
        press: KeyPress,
        rows: u16,
        now: f64,
    ) -> Clip {
        let KeyPress {
            key,
            modifiers,
            repeat,
            right_ctrl,
        } = press;
        if let Some((shortcut, action)) = keymap
            .lookup(key, modifiers, right_ctrl)
            .filter(|(_, a)| a.in_terminal())
        {
            return self.key_action(action, &shortcut, modifiers, repeat, now);
        }
        if modifiers.shift && key == Key::PageUp {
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
            // Mantener pulsado no repite ni la copia ni el pegado.
            Action::Copy if !repeat => return self.copy_or_pass(&[*shortcut]),
            Action::Paste if !repeat => return self.request_paste(now),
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
    pub(super) fn selection_finished(&self, keymap: &Keymap) -> Clip {
        match self.selected_text() {
            Some(text) if keymap.copy_on_select => Clip::Copy(text),
            _ => Clip::Nothing,
        }
    }
}

/// El menú contextual del terminal: se abre con el botón derecho o, si el
/// botón derecho pega, con Ctrl+clic derecho (`open`).
pub(super) fn context_popup(response: &egui::Response, open: bool) -> egui::Popup<'static> {
    use egui::SetOpenCommand;
    let command = if open {
        Some(SetOpenCommand::Bool(true))
    } else if response.clicked() || response.secondary_clicked() {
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
