//! La tecla Alt y, en macOS, la tecla Opción.
//!
//! En Windows y Linux, Alt es Meta en el terminal (`Alt+b` envía `Esc b`,
//! lo de bash y emacs) y los caracteres que no están en la tecla (`@ # € [
//! ] { } \ |` en un teclado español) se escriben con AltGr, que es otra
//! tecla: egui no la ve como Alt (en Windows, winit la quita de los
//! modificadores aunque el sistema la presente como Ctrl+Alt; en Linux es
//! ISO_Level3_Shift) y lo que escribe llega como texto, sin más.
//!
//! En macOS no hay AltGr: esos caracteres se escriben con Opción, que para
//! egui es Alt. De fábrica, como Terminal.app e iTerm2, Opción escribe lo
//! que da la distribución: lo tecleado con Opción es texto, no Meta ni un
//! atajo (ni de la aplicación, ni de los snippets, ni del terminal). El
//! ajuste «Tecla Opción (macOS)» la convierte en Meta, para quien use los
//! atajos de bash o emacs.
//!
//! La lógica recibe el sistema como dato ([`System`]), para poder probar el
//! caso de macOS en cualquier sistema.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Key, Modifiers};
use serde::{Deserialize, Serialize};

use crate::macros::Shortcut;
use crate::mark;

/// Qué hace la tecla Opción en macOS (ajuste de cada máquina).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OptionKey {
    /// Escribe los caracteres de la distribución (`@`, `#`, `€`…).
    #[default]
    #[serde(rename = "caracteres")]
    Characters,
    /// Funciona como Meta: Opción+tecla envía Esc y la tecla.
    #[serde(rename = "meta")]
    Meta,
}

impl OptionKey {
    pub const ALL: [OptionKey; 2] = [OptionKey::Characters, OptionKey::Meta];

    /// Nombre visible (sin traducir: `tr` al pintarlo).
    pub fn label(self) -> &'static str {
        match self {
            OptionKey::Characters => mark!("Escribe caracteres (@, #, €…)"),
            OptionKey::Meta => mark!("Funciona como Meta (Esc+tecla)"),
        }
    }
}

/// El sistema, en lo que importa para Alt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    /// macOS: Opción escribe caracteres (no hay AltGr).
    Mac,
    /// Windows y Linux: los caracteres van con AltGr, y Alt es Alt.
    Other,
}

impl System {
    /// En el que corre GodRemote.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            System::Mac
        } else {
            System::Other
        }
    }
}

/// Cómo se tratan las teclas con Alt: el sistema y el ajuste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AltKeys {
    pub system: System,
    pub option: OptionKey,
}

/// El ajuste en vigor (lo pone la aplicación en cada fotograma).
static OPTION_META: AtomicBool = AtomicBool::new(false);

/// Pone en vigor el ajuste de la tecla Opción.
pub fn set_option_key(option: OptionKey) {
    OPTION_META.store(option == OptionKey::Meta, Ordering::Relaxed);
}

impl AltKeys {
    /// Las de este sistema con el ajuste en vigor.
    pub fn current() -> Self {
        AltKeys {
            system: System::current(),
            option: if OPTION_META.load(Ordering::Relaxed) {
                OptionKey::Meta
            } else {
                OptionKey::Characters
            },
        }
    }

    /// Con estos modificadores, Alt compone caracteres: es la tecla Opción
    /// de macOS escribiendo lo que da la distribución. (Con Ctrl o Comando
    /// no: esas combinaciones son atajos.)
    pub fn composes(&self, modifiers: Modifiers) -> bool {
        self.system == System::Mac
            && self.option == OptionKey::Characters
            && modifiers.alt
            && !modifiers.ctrl
            && !modifiers.mac_cmd
    }

    /// Con estos modificadores, Alt es Meta en el terminal (Esc+tecla).
    pub fn is_meta(&self, modifiers: Modifiers) -> bool {
        modifiers.alt && !modifiers.ctrl && !self.composes(modifiers)
    }
}

/// El carácter que escribe una tecla por sí sola: la letra (en minúscula),
/// el número, el signo o el espacio. `None` para las que no escriben
/// (flechas, las de función, Intro, Tab…).
pub fn key_char(key: Key) -> Option<char> {
    let mut name = key.name().chars();
    if let (Some(c), None) = (name.next(), name.next())
        && c.is_ascii_alphanumeric()
    {
        return Some(c.to_ascii_lowercase());
    }
    Some(match key {
        Key::Space => ' ',
        Key::Colon => ':',
        Key::Comma => ',',
        Key::Backslash => '\\',
        Key::Slash => '/',
        Key::Pipe => '|',
        Key::Questionmark => '?',
        Key::Exclamationmark => '!',
        Key::OpenBracket => '[',
        Key::CloseBracket => ']',
        Key::OpenCurlyBracket => '{',
        Key::CloseCurlyBracket => '}',
        Key::Backtick => '`',
        Key::Minus => '-',
        Key::Period => '.',
        Key::Plus => '+',
        Key::Equals => '=',
        Key::Semicolon => ';',
        Key::Quote => '\'',
        _ => return None,
    })
}

/// Las teclas que escriben algo (véase [`key_char`]).
pub fn types_text(key: Key) -> bool {
    key_char(key).is_some()
}

/// La combinación escribe un carácter en lugar de ser un atajo: Opción
/// (sin Ctrl ni Comando) con una tecla que escribe, en macOS y con Opción
/// escribiendo caracteres. Esos atajos no actúan ni se tragan la tecla.
pub fn option_types(alt: AltKeys, shortcut: &Shortcut) -> bool {
    alt.composes(shortcut.modifiers()) && types_text(shortcut.key)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: AltKeys = AltKeys {
        system: System::Mac,
        option: OptionKey::Characters,
    };
    const MAC_META: AltKeys = AltKeys {
        system: System::Mac,
        option: OptionKey::Meta,
    };
    const OTHER: AltKeys = AltKeys {
        system: System::Other,
        option: OptionKey::Characters,
    };

    #[test]
    fn option_composes_only_on_macos_and_by_default() {
        let alt = Modifiers::ALT;
        let alt_shift = Modifiers::ALT | Modifiers::SHIFT;
        assert!(MAC.composes(alt) && MAC.composes(alt_shift));
        assert!(!MAC.is_meta(alt));
        // Con Ctrl o Comando son atajos, no caracteres.
        assert!(!MAC.composes(Modifiers::ALT | Modifiers::CTRL));
        assert!(!MAC.composes(Modifiers::ALT | Modifiers::MAC_CMD));
        assert!(!MAC.composes(Modifiers::SHIFT));
        // Como Meta, o en Windows y Linux (AltGr no llega como Alt), Alt es
        // Meta.
        for keys in [MAC_META, OTHER] {
            assert!(!keys.composes(alt), "{keys:?}");
            assert!(keys.is_meta(alt) && keys.is_meta(alt_shift), "{keys:?}");
            assert!(!keys.is_meta(Modifiers::ALT | Modifiers::CTRL), "{keys:?}");
            assert!(!keys.is_meta(Modifiers::NONE), "{keys:?}");
        }
        // De fábrica, Opción escribe caracteres.
        assert_eq!(OptionKey::default(), OptionKey::Characters);
        assert_eq!(
            serde_json::to_string(&OptionKey::ALL).unwrap(),
            r#"["caracteres","meta"]"#
        );
    }

    #[test]
    fn keys_that_type() {
        for key in [
            Key::A,
            Key::Z,
            Key::Num2,
            Key::Num0,
            Key::Space,
            Key::Minus,
            Key::Backslash,
            Key::Pipe,
            Key::OpenBracket,
            Key::CloseCurlyBracket,
            Key::Period,
        ] {
            assert!(types_text(key), "{key:?}");
        }
        for key in [
            Key::ArrowLeft,
            Key::Enter,
            Key::Tab,
            Key::Backspace,
            Key::Delete,
            Key::Escape,
            Key::F1,
            Key::F12,
            Key::Home,
            Key::PageDown,
            Key::Insert,
        ] {
            assert!(!types_text(key), "{key:?}");
        }
        // El carácter de la tecla, en ASCII (el menos de egui es otro).
        assert_eq!(key_char(Key::Q), Some('q'));
        assert_eq!(key_char(Key::Num7), Some('7'));
        assert_eq!(key_char(Key::Minus), Some('-'));
        assert_eq!(key_char(Key::Space), Some(' '));
        assert_eq!(key_char(Key::F3), None);
    }

    #[test]
    fn option_shortcuts_give_way_to_characters_on_macos() {
        let s = |text: &str| Shortcut::parse(text).unwrap();
        // Opción+número u Opción+letra (con o sin Mayús) escriben en macOS…
        for text in [
            "Alt+2",
            "Alt+3",
            "Alt+L",
            "Alt+Shift+7",
            "Alt+Space",
            "Alt+Minus",
        ] {
            assert!(option_types(MAC, &s(text)), "{text}");
            // …salvo con Opción como Meta, o fuera de macOS.
            assert!(!option_types(MAC_META, &s(text)), "{text}");
            assert!(!option_types(OTHER, &s(text)), "{text}");
        }
        // Con Ctrl o Comando, o con teclas que no escriben, son atajos.
        for text in [
            "Ctrl+Alt+2",
            "Cmd+Alt+L",
            "Alt+F4",
            "Alt+Left",
            "Alt+Enter",
            "Ctrl+2",
        ] {
            assert!(!option_types(MAC, &s(text)), "{text}");
        }
    }
}
