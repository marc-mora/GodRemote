//! Mapa de teclas: las acciones de la aplicación y del terminal que tienen
//! atajo, su combinación de fábrica y la que haya elegido el usuario en
//! ⚙ Ajustes → Teclado.
//!
//! Hay dos clases de acciones:
//! - las de la aplicación (paleta, pestañas): valen con el foco en cualquier
//!   parte y su pulsación se retira de los eventos antes de que nadie más la
//!   vea (tampoco llega a los escritorios remotos ni a los campos de texto);
//! - las del terminal (buscar, indicadores, copiar y pegar, otra consola):
//!   solo con el foco en un terminal, y las atiende él mismo
//!   (`terminal/keys.rs`).
//!
//! Copiar y pegar llegan a veces ya convertidos: egui-winit cambia Ctrl+C,
//! Ctrl+V y Ctrl+X (Comando en macOS; en Windows también Ctrl+Insert,
//! Mayús+Insert y Mayús+Supr) por `Event::Copy`, `Event::Paste` y
//! `Event::Cut`, sin la tecla. Con Mayús (Ctrl+Mayús+C/V) son teclas
//! normales en los tres sistemas. [`clipboard_combos`] devuelve la
//! combinación que había detrás de esos eventos, para tratarlas todas igual.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use egui::{Event, Key, Modifiers};
use serde::{Deserialize, Deserializer, Serialize};

use crate::i18n::tr;
use crate::macros::Shortcut;
use crate::{mark, trf};

// La tecla Alt y la tecla Opción de macOS (y su ajuste).
mod alt;
pub use alt::{AltKeys, OptionKey, System, key_char, option_types, set_option_key, types_text};

/// Lo que puede hacer un atajo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Palette,
    NextTab,
    PreviousTab,
    NewTerminal,
    CloseTab,
    /// Volver a abrir la última pestaña cerrada.
    ReopenTab,
    /// Buscar en el terminal y su historial.
    Search,
    /// Saltar al indicador anterior o al siguiente (marcas OSC 133).
    PreviousPrompt,
    NextPrompt,
    /// Copiar lo seleccionado en el terminal.
    Copy,
    /// Pegar el portapapeles en el terminal (con la protección de pegado
    /// de varias líneas).
    Paste,
    /// Abrir el navegador tunelizado del equipo de la pestaña activa.
    Browser,
    /// Poner o quitar el modo presentación (véase [`crate::mask`]).
    Presentation,
    /// Abrir el panel de actividad (véase `crate::activity`).
    Activity,
    /// Abrir otra consola por la conexión del terminal (véase
    /// `crate::console`).
    Console,
}

impl Action {
    /// En el orden en que se enseñan. Si dos acciones tienen la misma
    /// combinación (un fichero editado a mano), se la queda la primera.
    pub const ALL: [Action; 15] = [
        Action::Palette,
        Action::NextTab,
        Action::PreviousTab,
        Action::NewTerminal,
        Action::CloseTab,
        Action::ReopenTab,
        Action::Activity,
        Action::Browser,
        Action::Presentation,
        Action::Search,
        Action::PreviousPrompt,
        Action::NextPrompt,
        Action::Copy,
        Action::Paste,
        // La última: quien ya hubiera dado su combinación de fábrica a otra
        // acción la conserva.
        Action::Console,
    ];

    /// Nombre con el que se guarda (no se traduce).
    pub fn id(self) -> &'static str {
        match self {
            Action::Palette => "paleta",
            Action::NextTab => "pestana_siguiente",
            Action::PreviousTab => "pestana_anterior",
            Action::NewTerminal => "terminal_local",
            Action::CloseTab => "cerrar_pestana",
            Action::ReopenTab => "reabrir_pestana",
            Action::Search => "buscar_en_terminal",
            Action::PreviousPrompt => "indicador_anterior",
            Action::NextPrompt => "indicador_siguiente",
            Action::Copy => "copiar",
            Action::Paste => "pegar",
            Action::Browser => "navegador",
            Action::Presentation => "modo_presentacion",
            Action::Activity => "actividad",
            Action::Console => "otra_consola",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }

    /// Nombre visible (sin traducir: `tr` al pintarlo).
    pub fn label(self) -> &'static str {
        match self {
            Action::Palette => mark!("Abrir la paleta de órdenes"),
            Action::NextTab => mark!("Pestaña siguiente"),
            Action::PreviousTab => mark!("Pestaña anterior"),
            Action::NewTerminal => mark!("Abrir un terminal local"),
            Action::CloseTab => mark!("Cerrar la pestaña"),
            Action::ReopenTab => mark!("Reabrir la pestaña cerrada"),
            Action::Search => mark!("Buscar en el terminal"),
            Action::PreviousPrompt => mark!("Ir al indicador anterior"),
            Action::NextPrompt => mark!("Ir al indicador siguiente"),
            Action::Copy => mark!("Copiar lo seleccionado"),
            Action::Paste => mark!("Pegar"),
            Action::Browser => mark!("🌐 Navegador del equipo"),
            Action::Presentation => mark!("🕶 Modo presentación"),
            Action::Activity => mark!("⏱ Panel de actividad"),
            Action::Console => mark!("Otra consola aquí"),
        }
    }

    /// Solo con el foco en un terminal (y la atiende él).
    pub fn in_terminal(self) -> bool {
        matches!(
            self,
            Action::Search
                | Action::PreviousPrompt
                | Action::NextPrompt
                | Action::Copy
                | Action::Paste
                | Action::Console
        )
    }

    /// Por qué un snippet no puede usar una combinación de esta acción.
    pub fn reserved_message(self, shortcut: &Shortcut) -> String {
        let purpose = match self {
            Action::Search => {
                return trf!(
                    "{shortcut} está reservado para buscar en el terminal",
                    shortcut
                );
            }
            Action::PreviousPrompt | Action::NextPrompt => {
                return trf!(
                    "{shortcut} está reservado para saltar entre las órdenes del terminal",
                    shortcut
                );
            }
            Action::Copy | Action::Paste => {
                return trf!(
                    "{shortcut} está reservado para copiar, pegar y cortar",
                    shortcut
                );
            }
            Action::Palette => mark!("abrir la paleta de órdenes"),
            Action::NextTab => mark!("pasar a la pestaña siguiente"),
            Action::PreviousTab => mark!("pasar a la pestaña anterior"),
            Action::NewTerminal => mark!("abrir un terminal local"),
            Action::CloseTab => mark!("cerrar la pestaña"),
            Action::ReopenTab => mark!("reabrir la pestaña cerrada"),
            Action::Browser => mark!("abrir el navegador del equipo"),
            Action::Presentation => mark!("poner o quitar el modo presentación"),
            Action::Activity => mark!("abrir el panel de actividad"),
            Action::Console => mark!("abrir otra consola en el mismo equipo"),
        };
        trf!(
            "{shortcut} está reservado para {purpose}",
            shortcut,
            purpose = tr(purpose)
        )
    }

    /// Las combinaciones de fábrica (las de las versiones anteriores, que
    /// no le quitan ninguna al terminal: llevan Mayús o una tecla que la
    /// shell no usa con Ctrl). Copiar y pegar, además, con lo de cada
    /// sistema.
    pub fn defaults(self) -> Vec<Shortcut> {
        let mac = cfg!(target_os = "macos");
        let ctrl = |key| combo(Modifiers::CTRL, key);
        let ctrl_shift = |key| combo(Modifiers::CTRL | Modifiers::SHIFT, key);
        let system = |key| {
            if mac {
                combo(Modifiers::MAC_CMD, key)
            } else {
                ctrl(key)
            }
        };
        match self {
            Action::Palette => vec![ctrl_shift(Key::P)],
            // Sin combinación de fábrica: quien la quiera se la pone.
            Action::Browser => vec![],
            // El modo presentación se pone y se quita con la pantalla ya
            // compartida: tiene que estar a mano.
            Action::Presentation => vec![ctrl_shift(Key::M)],
            // Ctrl+Mayús+A no la usaba nadie (en el terminal, «todo» es
            // Ctrl+A a secas).
            Action::Activity => vec![ctrl_shift(Key::A)],
            Action::NextTab => vec![ctrl(Key::Tab), ctrl(Key::PageDown)],
            Action::PreviousTab => vec![ctrl_shift(Key::Tab), ctrl(Key::PageUp)],
            // Ctrl+Mayús+T sigue abriendo un terminal local, como siempre;
            // reabrir la pestaña cerrada va en Ctrl+Mayús+Z, que no se usaba.
            Action::NewTerminal => vec![ctrl_shift(Key::T)],
            Action::CloseTab => vec![ctrl_shift(Key::W)],
            Action::ReopenTab => vec![ctrl_shift(Key::Z)],
            // La de «otra ventana» de muchos programas. En el terminal,
            // Ctrl+Mayús+N llegaría igual que Ctrl+N, que sigue libre.
            Action::Console => vec![ctrl_shift(Key::N)],
            Action::Search => vec![ctrl_shift(Key::F)],
            Action::PreviousPrompt => vec![ctrl_shift(Key::ArrowUp)],
            Action::NextPrompt => vec![ctrl_shift(Key::ArrowDown)],
            Action::Copy => vec![system(Key::C), ctrl_shift(Key::C), ctrl(Key::Insert)],
            Action::Paste => vec![
                system(Key::V),
                ctrl_shift(Key::V),
                combo(Modifiers::SHIFT, Key::Insert),
            ],
        }
    }
}

fn combo(modifiers: Modifiers, key: Key) -> Shortcut {
    Shortcut::new(key, modifiers)
}

/// Topes para lo que se lee de los ajustes (que también llegan por la
/// sincronización): acciones, atajos por acción y largo de cada uno.
const MAX_ACTIONS: usize = 64;
pub const MAX_PER_ACTION: usize = 6;
const MAX_TEXT: usize = 64;

/// Caracteres que, además de letras y números, forman parte de una palabra
/// para el doble clic en el terminal (los del terminal de GNOME y los dos
/// puntos): rutas, `usuario@servidor:/ruta`, IP y direcciones web enteras.
pub const WORD_CHARS: &str = "-#%&+,./:=?@\\_~";

/// Largo máximo de esa lista.
const MAX_WORD_CHARS: usize = 32;

/// Ajustes del teclado y del ratón del terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyboardSettings {
    /// Atajos cambiados: acción → combinaciones (vacía: sin atajo). Las
    /// acciones que no están usan las de fábrica, así que una versión nueva
    /// puede cambiarlas a quien no las haya tocado. Las que esta versión no
    /// conoce se conservan.
    #[serde(rename = "atajos", deserialize_with = "lenient_map")]
    pub custom: BTreeMap<String, Vec<String>>,
    /// El botón derecho sobre el terminal pega (y Ctrl+clic derecho abre el
    /// menú).
    #[serde(rename = "boton_derecho_pega")]
    pub right_click_paste: bool,
    /// Al soltar el ratón tras seleccionar en el terminal, se copia.
    #[serde(rename = "copiar_al_seleccionar")]
    pub copy_on_select: bool,
    /// Caracteres de palabra para el doble clic (además de letras y
    /// números).
    #[serde(rename = "caracteres_palabra")]
    pub word_chars: String,
}

impl Default for KeyboardSettings {
    fn default() -> Self {
        Self {
            custom: BTreeMap::new(),
            right_click_paste: false,
            copy_on_select: false,
            word_chars: WORD_CHARS.to_string(),
        }
    }
}

/// Los caracteres de palabra que valen: sin espacios ni caracteres de
/// control, sin repetir y como mucho [`MAX_WORD_CHARS`].
pub fn clean_word_chars(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if !c.is_whitespace() && !c.is_control() && !out.contains(c) {
            out.push(c);
        }
        if out.chars().count() >= MAX_WORD_CHARS {
            break;
        }
    }
    out
}

/// Lo que no tenga la forma esperada se descarta, en lugar de invalidar
/// todos los ajustes.
fn lenient_map<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Vec<String>>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    let mut out = BTreeMap::new();
    let serde_json::Value::Object(map) = value else {
        return Ok(out);
    };
    for (action, list) in map.into_iter().take(MAX_ACTIONS) {
        let serde_json::Value::Array(items) = list else {
            continue;
        };
        if action.len() > MAX_TEXT {
            continue;
        }
        let list = items
            .iter()
            .filter_map(|item| item.as_str())
            .filter(|text| text.len() <= MAX_TEXT)
            .take(MAX_PER_ACTION)
            .map(str::to_string)
            .collect();
        out.insert(action, list);
    }
    Ok(out)
}

impl KeyboardSettings {
    /// Las combinaciones de una acción: las elegidas (las que se entienden
    /// y valen para ella) o las de fábrica.
    pub fn shortcuts(&self, action: Action) -> Vec<Shortcut> {
        let Some(list) = self.custom.get(action.id()) else {
            return action.defaults();
        };
        let mut out: Vec<Shortcut> = vec![];
        for shortcut in list.iter().filter_map(|text| Shortcut::parse(text)) {
            if check_keys(action, &shortcut).is_ok() && !out.contains(&shortcut) {
                out.push(shortcut);
            }
        }
        out
    }

    /// Cambia las combinaciones de una acción. Si son las de fábrica, se
    /// deja de guardar.
    pub fn set(&mut self, action: Action, list: Vec<Shortcut>) {
        if list == action.defaults() {
            self.custom.remove(action.id());
        } else {
            let list = list.iter().take(MAX_PER_ACTION).map(Shortcut::to_storage);
            self.custom.insert(action.id().to_string(), list.collect());
        }
    }

    pub fn is_default(&self, action: Action) -> bool {
        self.shortcuts(action) == action.defaults()
    }

    /// Todos los atajos como de fábrica (sin tocar lo de acciones que esta
    /// versión no conoce).
    pub fn reset_all(&mut self) {
        self.custom.retain(|id, _| Action::from_id(id).is_none());
    }

    /// Otra acción que ya tiene esa combinación.
    pub fn owner(&self, shortcut: &Shortcut, except: Action) -> Option<Action> {
        Action::ALL
            .into_iter()
            .filter(|a| *a != except)
            .find(|a| self.shortcuts(*a).contains(shortcut))
    }
}

/// Combinaciones que el sistema convierte en copiar, pegar y cortar (véase
/// el comentario del módulo). Solo pueden ser de copiar o de pegar: para
/// cualquier otra cosa no llegarían como tecla, y en los campos de texto
/// dejarían de copiar y pegar.
pub fn is_clipboard_combo(s: &Shortcut) -> bool {
    let only_shift = s.shift && !s.ctrl && !s.alt && !s.cmd;
    let only_ctrl = s.ctrl && !s.shift && !s.alt && !s.cmd;
    (s.is_plain_ctrl() && matches!(s.key, Key::C | Key::V | Key::X))
        || (only_ctrl && s.key == Key::Insert)
        || (only_shift && matches!(s.key, Key::Insert | Key::Delete))
}

/// Si una combinación vale para una acción, sin mirar las demás.
pub fn check_keys(action: Action, s: &Shortcut) -> Result<(), String> {
    // Mayús con una tecla que no escribe nada (Mayús+Insert pega en muchos
    // terminales) también vale.
    let shifted_special = s.shift
        && !s.ctrl
        && !s.alt
        && !s.cmd
        && matches!(
            s.key,
            Key::Insert | Key::Delete | Key::Home | Key::End | Key::PageUp | Key::PageDown
        );
    if !shifted_special {
        s.validate_keys()?;
    }
    if is_clipboard_combo(s) && !matches!(action, Action::Copy | Action::Paste) {
        return Err(trf!(
            "{shortcut} está reservado para copiar, pegar y cortar",
            shortcut = s
        ));
    }
    Ok(())
}

fn is_letter(key: Key) -> bool {
    let name = key.name().as_bytes();
    name.len() == 1 && name[0].is_ascii_alphabetic()
}

/// Para qué usa el terminal (la shell o los programas del servidor) una
/// combinación, si la usa. Ctrl+Mayús+letra no cuenta: llega igual que
/// Ctrl+letra, que sigue libre; ni las del Ctrl derecho, porque con el
/// izquierdo la combinación sigue llegando.
pub fn terminal_use(s: &Shortcut) -> Option<&'static str> {
    if s.cmd || s.right_ctrl {
        return None;
    }
    let only_ctrl = s.ctrl && !s.alt && !s.shift;
    let only_alt = s.alt && !s.ctrl && !s.shift;
    let plain = !s.ctrl && !s.alt;
    if only_ctrl && is_letter(s.key) {
        return Some(match s.key {
            Key::C => mark!("interrumpir la orden en marcha"),
            Key::D => mark!("terminar la entrada; en la shell, salir"),
            Key::W => mark!("en bash, borrar la palabra anterior"),
            Key::V => mark!("en bash, escribir tal cual la tecla siguiente"),
            Key::Z => mark!("suspender la orden en marcha"),
            Key::L => mark!("limpiar la pantalla"),
            Key::R => mark!("buscar en el historial de la shell"),
            Key::X => mark!("salir de nano, órdenes de emacs"),
            _ => mark!("una tecla de control de la shell y de los programas"),
        });
    }
    if only_ctrl
        && matches!(
            s.key,
            Key::Space | Key::OpenBracket | Key::Backslash | Key::CloseBracket
        )
    {
        return Some(mark!("una tecla de control de la shell y de los programas"));
    }
    if only_alt && is_letter(s.key) {
        return Some(mark!(
            "en bash y en emacs, las órdenes con Alt (Alt+B y Alt+F mueven por palabras)"
        ));
    }
    let moves = matches!(
        s.key,
        Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight | Key::Home | Key::End
    );
    if moves && (only_ctrl || only_alt) {
        return Some(mark!(
            "moverse por palabras o por líneas en la shell y en los editores"
        ));
    }
    if plain && s.shift && matches!(s.key, Key::PageUp | Key::PageDown) {
        return Some(mark!("recorrer el historial del terminal"));
    }
    if plain && s.is_function_key() {
        return Some(mark!(
            "las teclas de función las usan programas como mc o htop"
        ));
    }
    if plain && s.shift && matches!(s.key, Key::Home | Key::End) {
        return Some(mark!(
            "moverse por palabras o por líneas en la shell y en los editores"
        ));
    }
    None
}

/// Aviso al asignar una combinación que hoy usa el terminal: desde ese
/// momento ya no le llega. En macOS, también si es de las que la tecla
/// Opción usa para escribir caracteres.
pub fn warning(action: Action, s: &Shortcut) -> Option<String> {
    warning_with(AltKeys::current(), action, s)
}

fn warning_with(alt: AltKeys, action: Action, s: &Shortcut) -> Option<String> {
    // En macOS, mientras Opción escriba caracteres, el atajo no actúa.
    if option_types(alt, s) {
        return Some(trf!(
            "En macOS, {shortcut} escribe un carácter (@, #, €…): no actuará como atajo \
             mientras el ajuste «Tecla Opción (macOS)» sea «Escribe caracteres».",
            shortcut = s
        ));
    }
    // Copiar con Ctrl+letra (Ctrl+C) sigue llegando al terminal cuando no
    // hay nada seleccionado.
    if action == Action::Copy && s.is_plain_ctrl() && is_letter(s.key) {
        return None;
    }
    let what = terminal_use(s)?;
    let mut text = trf!(
        "{shortcut} lo usa el terminal ({uso}): desde ahora ya no le llegará al programa del \
         servidor.",
        shortcut = s,
        uso = tr(what)
    );
    if !action.in_terminal() {
        text.push(' ');
        text.push_str(tr(
            "Como vale en toda la aplicación, tampoco llegará a los escritorios remotos ni a \
             los campos de texto.",
        ));
    }
    Some(text)
}

/// Si se puede dar `s` a `action`: `Err` con el motivo si no, y `Ok` con un
/// aviso si la combinación la usa el terminal. `snippets`: los atajos de
/// los snippets, con su nombre.
pub fn check_assign(
    action: Action,
    s: &Shortcut,
    settings: &KeyboardSettings,
    snippets: &[(Shortcut, String)],
) -> Result<Option<String>, String> {
    check_keys(action, s)?;
    if let Some(other) = settings.owner(s, action) {
        return Err(trf!(
            "El atajo {shortcut} ya lo usa «{nombre}»",
            shortcut = s,
            nombre = tr(other.label())
        ));
    }
    // (Una de Ctrl a secas taparía también la del Ctrl derecho del snippet.)
    let clashes = |other: &Shortcut| other == s || (!s.right_ctrl && other.either_ctrl() == *s);
    if let Some((_, name)) = snippets.iter().find(|(other, _)| clashes(other)) {
        return Err(trf!(
            "El atajo {shortcut} ya lo usa el snippet «{nombre}» (cámbiaselo en ⚡ Snippets)",
            shortcut = s,
            nombre = name
        ));
    }
    Ok(warning(action, s))
}

/// Las combinaciones que había detrás de un evento de copiar, cortar o
/// pegar que el sistema ya ha convertido (véase el comentario del módulo),
/// de la más probable a la menos; vacía si no es uno de esos eventos.
///
/// `modifiers` son los del final del fotograma: si en un fotograma lento
/// se han juntado pulsar y soltar Ctrl (justo cuando se pulsa Ctrl+C para
/// cortar una salida que no para), o con las teclas propias de copiar y
/// pegar de algunos teclados, no dicen nada; entonces se toma la
/// combinación del sistema (Ctrl+C, o Comando+C en macOS).
pub fn clipboard_combos(event: &Event, modifiers: Modifiers, right_ctrl: bool) -> Vec<Shortcut> {
    let (letter, shifted) = match event {
        Event::Copy => (Key::C, None),
        Event::Cut => (Key::X, Some(Key::Delete)),
        Event::Paste(_) => (Key::V, Some(Key::Insert)),
        _ => return vec![],
    };
    let only = |m: Modifiers| {
        modifiers.ctrl == m.ctrl
            && modifiers.mac_cmd == m.mac_cmd
            && modifiers.shift == m.shift
            && modifiers.alt == m.alt
    };
    if only(Modifiers::CTRL) {
        let mut out = vec![];
        // Con el Ctrl derecho, primero la suya.
        if right_ctrl {
            out.push(Shortcut::pressed(letter, Modifiers::CTRL, true));
        }
        out.push(combo(Modifiers::CTRL, letter));
        // En Windows, Ctrl+Insert llega igual que Ctrl+C.
        if cfg!(windows) && letter == Key::C {
            out.push(combo(Modifiers::CTRL, Key::Insert));
        }
        return out;
    }
    if only(Modifiers::MAC_CMD) {
        return vec![Shortcut::new(letter, modifiers)];
    }
    // Mayús+Insert y Mayús+Supr (Windows).
    if only(Modifiers::SHIFT)
        && let Some(key) = shifted
    {
        return vec![combo(Modifiers::SHIFT, key)];
    }
    let system = if cfg!(target_os = "macos") {
        Modifiers::MAC_CMD
    } else {
        Modifiers::CTRL
    };
    vec![combo(system, letter)]
}

/// La combinación es una tecla de control para el terminal (Ctrl+letra, sin
/// Mayús ni Alt): es lo que se le envía si copiar no tiene nada que copiar.
pub fn is_control_key(s: &Shortcut) -> bool {
    s.ctrl && !s.cmd && !s.alt && !s.shift && is_letter(s.key)
}

/// Mapa de teclas en vigor: cada combinación con su acción.
#[derive(Debug, Clone, PartialEq)]
pub struct Keymap {
    bindings: Vec<(Shortcut, Action)>,
    /// El botón derecho pega en el terminal.
    pub right_click_paste: bool,
    /// Copiar lo seleccionado en el terminal al soltar el ratón.
    pub copy_on_select: bool,
    /// Caracteres de palabra para el doble clic.
    pub word_chars: String,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::new(&KeyboardSettings::default())
    }
}

impl Keymap {
    pub fn new(settings: &KeyboardSettings) -> Self {
        let mut bindings: Vec<(Shortcut, Action)> = vec![];
        for action in Action::ALL {
            for shortcut in settings.shortcuts(action) {
                if !bindings.iter().any(|(taken, _)| *taken == shortcut) {
                    bindings.push((shortcut, action));
                }
            }
        }
        // Las del Ctrl derecho, antes: las de Ctrl a secas también valen con
        // él. (Sin cambiar el orden de las demás.)
        bindings.sort_by_key(|(shortcut, _)| !shortcut.right_ctrl);
        Self {
            bindings,
            right_click_paste: settings.right_click_paste,
            copy_on_select: settings.copy_on_select,
            word_chars: clean_word_chars(&settings.word_chars),
        }
    }

    /// La acción de una combinación.
    pub fn action(&self, shortcut: &Shortcut) -> Option<Action> {
        self.bindings
            .iter()
            .find(|(taken, _)| taken == shortcut)
            .map(|(_, action)| *action)
    }

    /// La acción de una tecla pulsada (`right_ctrl`: con el Ctrl derecho):
    /// primero la del Ctrl derecho, si lo es, y si no la de Ctrl a secas.
    /// (Opción+tecla en macOS, si escribe caracteres, no es un atajo: lo
    /// mira quien llama, véase [`option_types`].)
    pub fn lookup(
        &self,
        key: Key,
        modifiers: Modifiers,
        right_ctrl: bool,
    ) -> Option<(Shortcut, Action)> {
        let pressed = Shortcut::pressed(key, modifiers, right_ctrl);
        [pressed, pressed.either_ctrl()]
            .into_iter()
            .find_map(|s| self.action(&s).map(|action| (s, action)))
    }

    /// Las combinaciones de una acción.
    pub fn shortcuts(&self, action: Action) -> Vec<Shortcut> {
        self.bindings
            .iter()
            .filter(|(_, a)| *a == action)
            .map(|(s, _)| *s)
            .collect()
    }

    /// Las combinaciones de una acción como se enseñan («Ctrl+Mayús+T ·
    /// Ctrl+RePág»); vacío si no tiene.
    pub fn label(&self, action: Action) -> String {
        let shortcuts: Vec<String> = self
            .shortcuts(action)
            .iter()
            .map(|s| s.to_string())
            .collect();
        shortcuts.join(" · ")
    }

    /// La primera combinación de una acción, como se enseña (vacía si no
    /// tiene): la de los menús.
    pub fn first(&self, action: Action) -> String {
        self.bindings
            .iter()
            .find(|(_, a)| *a == action)
            .map(|(s, _)| s.to_string())
            .unwrap_or_default()
    }

    /// Un texto con el atajo detrás, entre paréntesis, si lo tiene.
    pub fn with_shortcut(&self, text: &str, action: Action) -> String {
        match self.shortcuts(action).first() {
            Some(shortcut) => format!("{text} ({shortcut})"),
            None => text.to_string(),
        }
    }

    /// El atajo de una acción de la aplicación que se ha pulsado en este
    /// fotograma, si hay alguno. Retira la pulsación.
    pub fn take_app_action(&self, events: &mut Vec<Event>) -> Option<Action> {
        self.bindings
            .iter()
            .filter(|(_, action)| !action.in_terminal())
            .find(|(shortcut, _)| shortcut.consume(events))
            .map(|(_, action)| *action)
    }

    /// Por qué un snippet no puede usar esa combinación, si ya la tiene una
    /// acción.
    pub fn reserved(&self, shortcut: &Shortcut) -> Option<String> {
        // (Una de Ctrl a secas también tiene la del Ctrl derecho.)
        self.action(shortcut)
            .or_else(|| self.action(&shortcut.either_ctrl()))
            .map(|action| action.reserved_message(shortcut))
    }
}

struct Applied {
    settings: KeyboardSettings,
    keymap: Arc<Keymap>,
}

static CURRENT: RwLock<Option<Applied>> = RwLock::new(None);

/// Pone en vigor los ajustes del teclado (si han cambiado; cuesta una
/// comparación, así que se puede llamar en cada fotograma).
pub fn apply(settings: &KeyboardSettings) {
    let same = CURRENT
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|applied| applied.settings == *settings);
    if same {
        return;
    }
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(Applied {
        settings: settings.clone(),
        keymap: Arc::new(Keymap::new(settings)),
    });
}

/// El mapa de teclas en vigor (el de fábrica si aún no se ha aplicado
/// ninguno).
pub fn current() -> Arc<Keymap> {
    if let Some(applied) = CURRENT.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return applied.keymap.clone();
    }
    Arc::new(Keymap::default())
}

// --- El Ctrl derecho ---------------------------------------------------------
//
// Los modificadores de egui dicen si hay un Ctrl pulsado, no cuál (winit lo
// sabe, pero egui-winit no lo pasa). Sí llegan, como teclas propias, las
// pulsaciones de cada Ctrl (`Key::ControlLeft` y `Key::ControlRight`):
// siguiéndolas en orden se sabe con cuál se ha pulsado cada combinación.

/// El Ctrl derecho estaba pulsado al empezar el fotograma, y al acabar.
static RIGHT_CTRL_AT_START: AtomicBool = AtomicBool::new(false);
static RIGHT_CTRL_AT_END: AtomicBool = AtomicBool::new(false);

/// Si el Ctrl derecho sigue pulsado tras este evento (`down`: lo estaba).
pub fn right_ctrl_after(event: &Event, down: bool) -> bool {
    match event {
        Event::Key {
            key: Key::ControlRight,
            pressed,
            ..
        } => *pressed,
        // Sin ningún Ctrl pulsado, tampoco el derecho.
        Event::Key { modifiers, .. } | Event::ModifiersChanged(modifiers) if !modifiers.ctrl => {
            false
        }
        Event::WindowFocused(false) => false,
        _ => down,
    }
}

/// El Ctrl derecho estaba pulsado al empezar el fotograma: desde ahí se
/// siguen los eventos de este.
pub fn right_ctrl_at_frame_start() -> bool {
    RIGHT_CTRL_AT_START.load(Ordering::Relaxed)
}

/// Al empezar cada fotograma, antes de que nadie mire los atajos: pone en
/// vigor los ajustes del teclado y sigue el Ctrl derecho.
pub fn begin_frame(ctx: &egui::Context, settings: &KeyboardSettings) {
    apply(settings);
    let start = RIGHT_CTRL_AT_END.load(Ordering::Relaxed);
    let end = ctx.input(|i| {
        i.events
            .iter()
            .fold(start, |down, event| right_ctrl_after(event, down))
    });
    RIGHT_CTRL_AT_START.store(start, Ordering::Relaxed);
    RIGHT_CTRL_AT_END.store(end, Ordering::Relaxed);
}

/// Nombre visible de una tecla, en el idioma de la interfaz.
pub fn key_label(key: Key) -> String {
    match key {
        Key::ArrowUp => "⬆",
        Key::ArrowDown => "⬇",
        Key::ArrowLeft => "⬅",
        Key::ArrowRight => "➡",
        Key::PageUp => tr("RePág"),
        Key::PageDown => tr("AvPág"),
        Key::Delete => tr("Supr"),
        Key::Home => tr("Inicio"),
        Key::End => tr("Fin"),
        Key::Enter => tr("Intro"),
        Key::Space => tr("Barra espaciadora"),
        Key::Backspace => tr("Retroceso"),
        Key::Escape => "Esc",
        other => other.symbol_or_name(),
    }
    .to_string()
}

#[cfg(test)]
mod tests;
