//! Distribución de teclado del cliente RDP integrado: cuál se anuncia al
//! servidor y cómo se teclea con ella.
//!
//! El servidor traduce los códigos de exploración que le llegan con la
//! distribución de la sesión, que al conectar es la que anuncia el cliente
//! (`keyboardLayout`, MS-RDPBCGR 2.2.1.3.2). La interfaz no entrega teclas
//! físicas sino texto ya compuesto por el sistema local (con sus teclas
//! muertas, AltGr…), así que cada carácter se teclea con la tecla, y la
//! Mayús o el AltGr, que lo producen en la distribución anunciada
//! ([`Layout::stroke`]). Lo que no tiene tecla propia en ella (las vocales
//! con tilde, que salen de una tecla muerta; los propios signos de las
//! teclas muertas; emojis…) viaja como evento Unicode, que no depende de la
//! distribución. Los atajos (Ctrl+C, Alt+letra) van con la tecla que da esa
//! letra en la distribución anunciada ([`Layout::key_for`]).
//!
//! De fábrica se anuncia la distribución de este equipo ([`detect`]): en
//! Windows la de la ventana; en Linux la de XKB (GNOME, KDE, `setxkbmap`,
//! `localectl` o la configuración del sistema); en macOS la fuente de
//! entrada actual; y si no, la que corresponde al idioma. Si es una que no
//! está en el catálogo ([`LAYOUTS`]), se anuncia igualmente y todo el texto
//! va como Unicode.
//!
//! Las tablas recogen solo lo seguro de cada distribución de Windows: ante
//! la duda, un carácter se deja fuera (y va como Unicode) antes que
//! arriesgarse a teclear otro.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::i18n::tr;
use crate::model::Session;
use crate::{mark, trf};

/// Valor de la elección «la de este equipo» en la ficha de un equipo (en
/// el ajuste general es la cadena vacía).
pub const AUTO: &str = "auto";

/// Cómo están colocadas las letras.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Letters {
    Qwerty,
    Azerty,
    Qwertz,
}

impl Letters {
    /// Las tres filas de letras, con el código de exploración de su primera
    /// tecla.
    fn rows(self) -> [(&'static str, u8); 3] {
        match self {
            Letters::Qwerty => [("qwertyuiop", 0x10), ("asdfghjkl", 0x1E), ("zxcvbnm", 0x2C)],
            Letters::Azerty => [("azertyuiop", 0x10), ("qsdfghjklm", 0x1E), ("wxcvbn", 0x2C)],
            Letters::Qwertz => [("qwertzuiop", 0x10), ("asdfghjkl", 0x1E), ("yxcvbnm", 0x2C)],
        }
    }

    /// Código de exploración de una letra minúscula de la `a` a la `z`.
    fn code(self, letter: char) -> Option<u8> {
        self.rows().into_iter().find_map(|(row, first)| {
            let index = row.find(letter)?;
            Some(first + u8::try_from(index).ok()?)
        })
    }
}

/// Cómo se teclea un carácter: la tecla y si hace falta Mayús o AltGr.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stroke {
    /// Código de exploración (conjunto 1, sin prefijo extendido).
    pub code: u8,
    pub shift: bool,
    pub altgr: bool,
}

/// Lo que da una tecla en cada nivel: sola, con Mayús, con AltGr y con
/// Mayús y AltGr. `'\0'`: nada (o una tecla muerta, que no se usa).
type Levels = [char; 4];

const NO: char = '\0';

/// Una distribución de teclado de Windows.
#[derive(Debug, PartialEq, Eq)]
pub struct Layout {
    /// Identificador estable (el que se guarda en los ajustes).
    pub id: &'static str,
    /// Nombre para el usuario (se traduce al pintarlo).
    pub name: &'static str,
    /// Identificador de la distribución en Windows (KLID).
    pub klid: u32,
    letters: Letters,
    /// Teclas que no son letras (y los niveles con AltGr de las letras),
    /// con su código de exploración.
    keys: &'static [(u8, Levels)],
}

impl Layout {
    /// Cómo se teclea `c` en esta distribución, si tiene tecla propia.
    pub fn stroke(&self, c: char) -> Option<Stroke> {
        if c == ' ' {
            return Some(Stroke {
                code: 0x39,
                shift: false,
                altgr: false,
            });
        }
        if c == NO {
            return None;
        }
        for (code, levels) in self.keys {
            if let Some(level) = levels.iter().position(|l| *l == c) {
                return Some(Stroke {
                    code: *code,
                    shift: level % 2 == 1,
                    altgr: level >= 2,
                });
            }
        }
        if c.is_ascii_alphabetic() {
            let code = self.letters.code(c.to_ascii_lowercase())?;
            return Some(Stroke {
                code,
                shift: c.is_ascii_uppercase(),
                altgr: false,
            });
        }
        None
    }

    /// La tecla que da `c` sin AltGr (sola o con Mayús): con ella van los
    /// atajos (Ctrl+Z, Ctrl+-…).
    pub fn key_for(&self, c: char) -> Option<u8> {
        self.stroke(c).filter(|s| !s.altgr).map(|s| s.code)
    }

    /// Nombre para el usuario, traducido.
    pub fn label(&self) -> &'static str {
        tr(self.name)
    }
}

/// Inglés (EE. UU.), KBDUS.
const US_KEYS: &[(u8, Levels)] = &[
    (0x29, ['`', '~', NO, NO]),
    (0x02, ['1', '!', NO, NO]),
    (0x03, ['2', '@', NO, NO]),
    (0x04, ['3', '#', NO, NO]),
    (0x05, ['4', '$', NO, NO]),
    (0x06, ['5', '%', NO, NO]),
    (0x07, ['6', '^', NO, NO]),
    (0x08, ['7', '&', NO, NO]),
    (0x09, ['8', '*', NO, NO]),
    (0x0A, ['9', '(', NO, NO]),
    (0x0B, ['0', ')', NO, NO]),
    (0x0C, ['-', '_', NO, NO]),
    (0x0D, ['=', '+', NO, NO]),
    (0x1A, ['[', '{', NO, NO]),
    (0x1B, [']', '}', NO, NO]),
    (0x27, [';', ':', NO, NO]),
    (0x28, ['\'', '"', NO, NO]),
    (0x2B, ['\\', '|', NO, NO]),
    (0x33, [',', '<', NO, NO]),
    (0x34, ['.', '>', NO, NO]),
    (0x35, ['/', '?', NO, NO]),
];

/// Inglés (Reino Unido), KBDUK.
const GB_KEYS: &[(u8, Levels)] = &[
    (0x29, ['`', '¬', '¦', NO]),
    (0x02, ['1', '!', NO, NO]),
    (0x03, ['2', '"', NO, NO]),
    (0x04, ['3', '£', NO, NO]),
    (0x05, ['4', '$', '€', NO]),
    (0x06, ['5', '%', NO, NO]),
    (0x07, ['6', '^', NO, NO]),
    (0x08, ['7', '&', NO, NO]),
    (0x09, ['8', '*', NO, NO]),
    (0x0A, ['9', '(', NO, NO]),
    (0x0B, ['0', ')', NO, NO]),
    (0x0C, ['-', '_', NO, NO]),
    (0x0D, ['=', '+', NO, NO]),
    (0x12, [NO, NO, 'é', 'É']),
    (0x16, [NO, NO, 'ú', 'Ú']),
    (0x17, [NO, NO, 'í', 'Í']),
    (0x18, [NO, NO, 'ó', 'Ó']),
    (0x1A, ['[', '{', NO, NO]),
    (0x1B, [']', '}', NO, NO]),
    (0x1E, [NO, NO, 'á', 'Á']),
    (0x27, [';', ':', NO, NO]),
    (0x28, ['\'', '@', NO, NO]),
    (0x2B, ['#', '~', NO, NO]),
    (0x56, ['\\', '|', NO, NO]),
    (0x33, [',', '<', NO, NO]),
    (0x34, ['.', '>', NO, NO]),
    (0x35, ['/', '?', NO, NO]),
];

/// Español (España), KBDSP. Teclas muertas: ` ^ (0x1A), ´ ¨ (0x28) y la
/// tilde de AltGr+4.
const ES_KEYS: &[(u8, Levels)] = &[
    (0x29, ['º', 'ª', '\\', NO]),
    (0x02, ['1', '!', '|', NO]),
    (0x03, ['2', '"', '@', NO]),
    (0x04, ['3', '·', '#', NO]),
    (0x05, ['4', '$', NO, NO]),
    (0x06, ['5', '%', NO, NO]),
    (0x07, ['6', '&', '¬', NO]),
    (0x08, ['7', '/', NO, NO]),
    (0x09, ['8', '(', NO, NO]),
    (0x0A, ['9', ')', NO, NO]),
    (0x0B, ['0', '=', NO, NO]),
    (0x0C, ['\'', '?', NO, NO]),
    (0x0D, ['¡', '¿', NO, NO]),
    (0x12, [NO, NO, '€', NO]),
    (0x1A, [NO, NO, '[', NO]),
    (0x1B, ['+', '*', ']', NO]),
    (0x27, ['ñ', 'Ñ', NO, NO]),
    (0x28, [NO, NO, '{', NO]),
    (0x2B, ['ç', 'Ç', '}', NO]),
    (0x56, ['<', '>', NO, NO]),
    (0x33, [',', ';', NO, NO]),
    (0x34, ['.', ':', NO, NO]),
    (0x35, ['-', '_', NO, NO]),
];

/// Español (Latinoamérica), KBDLA. Teclas muertas: ´ ¨ (0x1A) y las de
/// AltGr en 0x1B, 0x28 y 0x2B.
const LATAM_KEYS: &[(u8, Levels)] = &[
    (0x29, ['|', '°', '¬', NO]),
    (0x02, ['1', '!', NO, NO]),
    (0x03, ['2', '"', NO, NO]),
    (0x04, ['3', '#', NO, NO]),
    (0x05, ['4', '$', NO, NO]),
    (0x06, ['5', '%', NO, NO]),
    (0x07, ['6', '&', NO, NO]),
    (0x08, ['7', '/', NO, NO]),
    (0x09, ['8', '(', NO, NO]),
    (0x0A, ['9', ')', NO, NO]),
    (0x0B, ['0', '=', NO, NO]),
    (0x0C, ['\'', '?', '\\', NO]),
    (0x0D, ['¿', '¡', NO, NO]),
    (0x10, [NO, NO, '@', NO]),
    (0x1B, ['+', '*', NO, NO]),
    (0x27, ['ñ', 'Ñ', NO, NO]),
    (0x28, ['{', '[', NO, NO]),
    (0x2B, ['}', ']', NO, NO]),
    (0x56, ['<', '>', NO, NO]),
    (0x33, [',', ';', NO, NO]),
    (0x34, ['.', ':', NO, NO]),
    (0x35, ['-', '_', NO, NO]),
];

/// Francés (Francia), KBDFR: AZERTY, con los números con Mayús. Teclas
/// muertas: ^ ¨ (0x1A) y las de AltGr en 0x03 y 0x08.
const FR_KEYS: &[(u8, Levels)] = &[
    (0x29, ['²', NO, NO, NO]),
    (0x02, ['&', '1', NO, NO]),
    (0x03, ['é', '2', NO, NO]),
    (0x04, ['"', '3', '#', NO]),
    (0x05, ['\'', '4', '{', NO]),
    (0x06, ['(', '5', '[', NO]),
    (0x07, ['-', '6', '|', NO]),
    (0x08, ['è', '7', NO, NO]),
    (0x09, ['_', '8', '\\', NO]),
    (0x0A, ['ç', '9', NO, NO]),
    (0x0B, ['à', '0', '@', NO]),
    (0x0C, [')', '°', ']', NO]),
    (0x0D, ['=', '+', '}', NO]),
    (0x12, [NO, NO, '€', NO]),
    (0x1B, ['$', '£', '¤', NO]),
    (0x28, ['ù', '%', NO, NO]),
    (0x2B, ['*', 'µ', NO, NO]),
    (0x56, ['<', '>', NO, NO]),
    (0x32, [',', '?', NO, NO]),
    (0x33, [';', '.', NO, NO]),
    (0x34, [':', '/', NO, NO]),
    (0x35, ['!', '§', NO, NO]),
];

/// Alemán (Alemania), KBDGR: QWERTZ. Teclas muertas: ^ (0x29) y ´ ` (0x0D).
const DE_KEYS: &[(u8, Levels)] = &[
    (0x29, [NO, '°', NO, NO]),
    (0x02, ['1', '!', NO, NO]),
    (0x03, ['2', '"', '²', NO]),
    (0x04, ['3', '§', '³', NO]),
    (0x05, ['4', '$', NO, NO]),
    (0x06, ['5', '%', NO, NO]),
    (0x07, ['6', '&', NO, NO]),
    (0x08, ['7', '/', '{', NO]),
    (0x09, ['8', '(', '[', NO]),
    (0x0A, ['9', ')', ']', NO]),
    (0x0B, ['0', '=', '}', NO]),
    (0x0C, ['ß', '?', '\\', NO]),
    (0x10, [NO, NO, '@', NO]),
    (0x12, [NO, NO, '€', NO]),
    (0x1A, ['ü', 'Ü', NO, NO]),
    (0x1B, ['+', '*', '~', NO]),
    (0x27, ['ö', 'Ö', NO, NO]),
    (0x28, ['ä', 'Ä', NO, NO]),
    (0x2B, ['#', '\'', NO, NO]),
    (0x32, [NO, NO, 'µ', NO]),
    (0x56, ['<', '>', '|', NO]),
    (0x33, [',', ';', NO, NO]),
    (0x34, ['.', ':', NO, NO]),
    (0x35, ['-', '_', NO, NO]),
];

/// Italiano, KBDIT. Sin teclas muertas.
const IT_KEYS: &[(u8, Levels)] = &[
    (0x29, ['\\', '|', NO, NO]),
    (0x02, ['1', '!', NO, NO]),
    (0x03, ['2', '"', NO, NO]),
    (0x04, ['3', '£', NO, NO]),
    (0x05, ['4', '$', NO, NO]),
    (0x06, ['5', '%', NO, NO]),
    (0x07, ['6', '&', NO, NO]),
    (0x08, ['7', '/', NO, NO]),
    (0x09, ['8', '(', NO, NO]),
    (0x0A, ['9', ')', NO, NO]),
    (0x0B, ['0', '=', NO, NO]),
    (0x0C, ['\'', '?', NO, NO]),
    (0x0D, ['ì', '^', NO, NO]),
    (0x12, [NO, NO, '€', NO]),
    (0x1A, ['è', 'é', '[', '{']),
    (0x1B, ['+', '*', ']', '}']),
    (0x27, ['ò', 'ç', '@', NO]),
    (0x28, ['à', '°', '#', NO]),
    (0x2B, ['ù', '§', NO, NO]),
    (0x56, ['<', '>', NO, NO]),
    (0x33, [',', ';', NO, NO]),
    (0x34, ['.', ':', NO, NO]),
    (0x35, ['-', '_', NO, NO]),
];

/// Portugués (Portugal), KBDPO. Teclas muertas: AltGr en 0x1A, ´ ` (0x1B)
/// y ~ ^ (0x2B).
const PT_KEYS: &[(u8, Levels)] = &[
    (0x29, ['\\', '|', NO, NO]),
    (0x02, ['1', '!', NO, NO]),
    (0x03, ['2', '"', '@', NO]),
    (0x04, ['3', '#', '£', NO]),
    (0x05, ['4', '$', '§', NO]),
    (0x06, ['5', '%', NO, NO]),
    (0x07, ['6', '&', NO, NO]),
    (0x08, ['7', '/', '{', NO]),
    (0x09, ['8', '(', '[', NO]),
    (0x0A, ['9', ')', ']', NO]),
    (0x0B, ['0', '=', '}', NO]),
    (0x0C, ['\'', '?', NO, NO]),
    (0x0D, ['«', '»', NO, NO]),
    (0x12, [NO, NO, '€', NO]),
    (0x1A, ['+', '*', NO, NO]),
    (0x27, ['ç', 'Ç', NO, NO]),
    (0x28, ['º', 'ª', NO, NO]),
    (0x56, ['<', '>', NO, NO]),
    (0x33, [',', ';', NO, NO]),
    (0x34, ['.', ':', NO, NO]),
    (0x35, ['-', '_', NO, NO]),
];

/// Portugués (Brasil), KBDBR (ABNT2). Teclas muertas: ¨ (Mayús+6), ´ `
/// (0x1A) y ~ ^ (0x28). La barra y la interrogación de la tecla propia del
/// ABNT2 se dejan fuera: van como Unicode.
const BR_KEYS: &[(u8, Levels)] = &[
    (0x29, ['\'', '"', NO, NO]),
    (0x02, ['1', '!', '¹', NO]),
    (0x03, ['2', '@', '²', NO]),
    (0x04, ['3', '#', '³', NO]),
    (0x05, ['4', '$', '£', NO]),
    (0x06, ['5', '%', '¢', NO]),
    (0x07, ['6', NO, '¬', NO]),
    (0x08, ['7', '&', NO, NO]),
    (0x09, ['8', '*', NO, NO]),
    (0x0A, ['9', '(', NO, NO]),
    (0x0B, ['0', ')', NO, NO]),
    (0x0C, ['-', '_', NO, NO]),
    (0x0D, ['=', '+', '§', NO]),
    (0x1B, ['[', '{', 'ª', NO]),
    (0x27, ['ç', 'Ç', NO, NO]),
    (0x2B, [']', '}', 'º', NO]),
    (0x56, ['\\', '|', NO, NO]),
    (0x33, [',', '<', NO, NO]),
    (0x34, ['.', '>', NO, NO]),
    (0x35, [';', ':', NO, NO]),
];

const fn layout(
    id: &'static str,
    name: &'static str,
    klid: u32,
    letters: Letters,
    keys: &'static [(u8, Levels)],
) -> Layout {
    Layout {
        id,
        name,
        klid,
        letters,
        keys,
    }
}

/// La distribución estadounidense (la de siempre si no se sabe otra).
pub const US: Layout = layout(
    "us",
    mark!("Inglés (EE. UU.)"),
    0x0409,
    Letters::Qwerty,
    US_KEYS,
);

/// Las distribuciones que se ofrecen, en el orden en que se enseñan.
pub const LAYOUTS: [Layout; 9] = [
    layout(
        "es",
        mark!("Español (España)"),
        0x040A,
        Letters::Qwerty,
        ES_KEYS,
    ),
    layout(
        "latam",
        mark!("Español (Latinoamérica)"),
        0x080A,
        Letters::Qwerty,
        LATAM_KEYS,
    ),
    US,
    layout(
        "gb",
        mark!("Inglés (Reino Unido)"),
        0x0809,
        Letters::Qwerty,
        GB_KEYS,
    ),
    layout(
        "fr",
        mark!("Francés (Francia)"),
        0x040C,
        Letters::Azerty,
        FR_KEYS,
    ),
    layout(
        "de",
        mark!("Alemán (Alemania)"),
        0x0407,
        Letters::Qwertz,
        DE_KEYS,
    ),
    layout("it", mark!("Italiano"), 0x0410, Letters::Qwerty, IT_KEYS),
    layout(
        "pt",
        mark!("Portugués (Portugal)"),
        0x0816,
        Letters::Qwerty,
        PT_KEYS,
    ),
    layout(
        "br",
        mark!("Portugués (Brasil)"),
        0x0416,
        Letters::Qwerty,
        BR_KEYS,
    ),
];

/// La distribución del catálogo con este identificador.
pub fn by_id(id: &str) -> Option<&'static Layout> {
    LAYOUTS.iter().find(|layout| layout.id == id)
}

fn by_klid(klid: u32) -> Option<&'static Layout> {
    LAYOUTS.iter().find(|layout| layout.klid == klid)
}

// ---------------------------------------------------------------------------
// La elección del usuario
// ---------------------------------------------------------------------------

/// Deja en `choice` solo lo que se entiende: una distribución del catálogo,
/// [`AUTO`] o nada. (Lo que llega de fuera, como las carpetas compartidas.)
pub fn sanitize_choice(choice: &mut String) {
    if choice != AUTO && by_id(choice).is_none() {
        choice.clear();
    }
}

/// La elección que vale para un equipo: la suya o, si no tiene, la del
/// ajuste general (`global`). [`AUTO`] es «la de este equipo».
pub fn effective_choice(host: &str, global: &str) -> String {
    let known = |choice: &str| choice == AUTO || by_id(choice).is_some();
    if known(host) {
        host.to_string()
    } else if by_id(global).is_some() {
        global.to_string()
    } else {
        AUTO.to_string()
    }
}

/// La sesión tal como la necesita el cliente integrado: con la elección
/// efectiva de distribución (la suya o la del ajuste general).
pub fn with_settings(session: &Session, global: &str) -> Session {
    let mut session = session.clone();
    session.rdp.keyboard = effective_choice(&session.rdp.keyboard, global);
    session
}

// ---------------------------------------------------------------------------
// La distribución de este equipo
// ---------------------------------------------------------------------------

/// Una distribución averiguada: del catálogo u otra (por su KLID).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detected {
    Known(&'static Layout),
    Other(u32),
}

impl Detected {
    /// El identificador que se anuncia al servidor.
    pub fn klid(self) -> u32 {
        match self {
            Detected::Known(layout) => layout.klid,
            Detected::Other(klid) => klid,
        }
    }

    /// La tabla con la que se teclea (ninguna: todo el texto va como
    /// Unicode).
    pub fn layout(self) -> Option<&'static Layout> {
        match self {
            Detected::Known(layout) => Some(layout),
            Detected::Other(_) => None,
        }
    }

    /// Nombre para el usuario, ya traducido.
    pub fn describe(self) -> String {
        match self {
            Detected::Known(layout) => layout.label().to_string(),
            Detected::Other(klid) => trf!(
                "otra ({klid}; el texto irá como Unicode)",
                klid = format!("{klid:08X}")
            ),
        }
    }
}

/// Lo que se ha averiguado y de dónde (para la traza).
pub type Detection = Option<(Detected, &'static str)>;

/// Una distribución de Windows por su KLID (`0000040A`). Las variantes de
/// una distribución del catálogo (US internacional, español variante…) se
/// tratan como ella: se teclean caracteres, no posiciones, así que solo
/// importa que la tabla case con lo que se anuncia.
pub fn from_klid(klid: u32) -> Detected {
    if let Some(layout) = by_klid(klid) {
        return Detected::Known(layout);
    }
    let language = klid & 0xFFFF;
    match by_klid(language) {
        Some(layout) if klid >> 16 != 0 => Detected::Known(layout),
        // Los métodos de entrada (E0xxxxxx) no son distribuciones: se
        // anuncia la del idioma.
        _ if klid >> 28 == 0xE => Detected::Other(language),
        _ => Detected::Other(klid),
    }
}

/// Una distribución de XKB (`es`, `fr` con su variante…).
pub fn from_xkb(layout: &str, variant: &str) -> Option<Detected> {
    let layout = layout.trim().to_ascii_lowercase();
    let variant = variant.trim().to_ascii_lowercase();
    let known = |id| by_id(id).map(Detected::Known);
    let other = |klid| Some(Detected::Other(klid));
    match layout.as_str() {
        "es" => known("es"),
        "latam" => known("latam"),
        "us" => known("us"),
        "gb" | "uk" | "ie" => known("gb"),
        "fr" => known("fr"),
        "de" | "at" => known("de"),
        "it" => known("it"),
        "pt" => known("pt"),
        "br" => known("br"),
        "be" => other(0x080C),
        "ch" if variant.starts_with("fr") => other(0x100C),
        "ch" => other(0x0807),
        "ca" if variant == "eng" => known("us"),
        "ca" => other(0x1009),
        _ => xkb_language(&layout).map(Detected::Other),
    }
}

/// Distribuciones de XKB fuera del catálogo y su KLID.
fn xkb_language(layout: &str) -> Option<u32> {
    Some(match layout {
        "se" => 0x041D,
        "no" => 0x0414,
        "dk" => 0x0406,
        "fi" => 0x040B,
        "is" => 0x040F,
        "nl" => 0x0413,
        "pl" => 0x0415,
        "cz" => 0x0405,
        "sk" => 0x041B,
        "hu" => 0x040E,
        "ro" => 0x0418,
        "hr" => 0x041A,
        "si" => 0x0424,
        "rs" => 0x0C1A,
        "bg" => 0x0402,
        "gr" => 0x0408,
        "tr" => 0x041F,
        "ru" => 0x0419,
        "ua" => 0x0422,
        "ee" => 0x0425,
        "lv" => 0x0426,
        "lt" => 0x0427,
        "il" => 0x040D,
        "jp" => 0x0411,
        "kr" => 0x0412,
        _ => return None,
    })
}

/// La distribución que corresponde a un idioma (`es_ES.UTF-8`, `pt-BR`…).
pub fn from_locale(tag: &str) -> Option<Detected> {
    let tag = tag.split(['.', '@']).next().unwrap_or("").replace('-', "_");
    let mut parts = tag.split('_');
    let language = parts.next()?.to_ascii_lowercase();
    let country = parts.next().unwrap_or("").to_ascii_uppercase();
    let known = |id| by_id(id).map(Detected::Known);
    let other = |klid| Some(Detected::Other(klid));
    match (language.as_str(), country.as_str()) {
        ("es", "" | "ES") | ("ca" | "gl" | "eu" | "ast", _) => known("es"),
        ("es", _) => known("latam"),
        ("en", "GB" | "IE") => known("gb"),
        ("en", _) => known("us"),
        ("fr", "BE") => other(0x080C),
        ("fr", "CA") => other(0x1009),
        ("fr", "CH") => other(0x100C),
        ("fr", _) => known("fr"),
        ("de", "CH") => other(0x0807),
        ("de", _) => known("de"),
        ("it", _) => known("it"),
        ("pt", "BR") => known("br"),
        ("pt", _) => known("pt"),
        ("nl", "BE") => other(0x0813),
        ("sv", _) => other(0x041D),
        ("nb" | "nn" | "no", _) => other(0x0414),
        ("da", _) => other(0x0406),
        ("fi", _) => other(0x040B),
        ("nl", _) => other(0x0413),
        ("pl", _) => other(0x0415),
        ("cs", _) => other(0x0405),
        ("sk", _) => other(0x041B),
        ("hu", _) => other(0x040E),
        ("ro", _) => other(0x0418),
        ("el", _) => other(0x0408),
        ("tr", _) => other(0x041F),
        ("ru", _) => other(0x0419),
        ("uk", _) => other(0x0422),
        ("ja", _) => other(0x0411),
        ("ko", _) => other(0x0412),
        _ => None,
    }
}

/// Lo que dice `setxkbmap -query` (o `localectl status`, con sus nombres).
fn from_query(output: &str, layout_key: &str, variant_key: &str) -> Option<Detected> {
    let value = |key: &str| {
        output.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            (name.trim() == key).then(|| value.trim().to_string())
        })
    };
    let layouts = value(layout_key)?;
    let variants = value(variant_key).unwrap_or_default();
    let layout = layouts.split(',').next()?;
    let variant = variants.split(',').next().unwrap_or("");
    from_xkb(layout, variant)
}

/// `setxkbmap -query`.
pub fn from_setxkbmap(output: &str) -> Option<Detected> {
    from_query(output, "layout", "variant")
}

/// `localectl status`: la distribución de X11 o, si no, la de la consola.
pub fn from_localectl(output: &str) -> Option<Detected> {
    from_query(output, "X11 Layout", "X11 Variant").or_else(|| {
        let keymap = output.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            (name.trim() == "VC Keymap").then(|| value.trim().to_string())
        })?;
        from_console_keymap(&keymap)
    })
}

/// Un mapa de teclado de la consola (`es`, `la-latin1`, `uk`, `br-abnt2`…).
pub fn from_console_keymap(keymap: &str) -> Option<Detected> {
    let keymap = keymap.trim().trim_matches('"').to_ascii_lowercase();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| keymap.starts_with(p));
    if starts(&["fr_ch", "fr-ch", "sf"]) {
        return from_xkb("ch", "fr");
    }
    if starts(&["de_ch", "de-ch", "sg"]) {
        return from_xkb("ch", "");
    }
    match keymap.split(['-', '_']).next().unwrap_or("") {
        "la" => from_xkb("latam", ""),
        "uk" => from_xkb("gb", ""),
        "" => None,
        base => from_xkb(base, ""),
    }
}

/// Un fichero de asignaciones `CLAVE="valor"` (`/etc/default/keyboard`,
/// `/etc/vconsole.conf`, `kxkbrc`).
fn assignment(content: &str, key: &str) -> Option<String> {
    content.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == key).then(|| value.trim().trim_matches('"').to_string())
    })
}

/// `/etc/default/keyboard` (Debian y derivadas).
pub fn from_debian_keyboard(content: &str) -> Option<Detected> {
    let layouts = assignment(content, "XKBLAYOUT")?;
    let variants = assignment(content, "XKBVARIANT").unwrap_or_default();
    from_xkb(
        layouts.split(',').next()?,
        variants.split(',').next().unwrap_or(""),
    )
}

/// `~/.config/kxkbrc` (KDE): la primera de la lista.
pub fn from_kxkbrc(content: &str) -> Option<Detected> {
    let layouts = assignment(content, "LayoutList")?;
    let variants = assignment(content, "VariantList").unwrap_or_default();
    from_xkb(
        layouts.split(',').next()?,
        variants.split(',').next().unwrap_or(""),
    )
}

/// `gsettings get org.gnome.desktop.input-sources mru-sources` (o
/// `sources`): `[('xkb', 'es'), ('xkb', 'us')]`, la de uso más reciente
/// primero. Los métodos de entrada (`ibus`) se saltan.
pub fn from_gsettings(output: &str) -> Option<Detected> {
    output.split('(').skip(1).find_map(|entry| {
        let mut fields = entry.split('\'').skip(1).step_by(2);
        let (kind, name) = (fields.next()?, fields.next()?);
        if kind != "xkb" {
            return None;
        }
        let (layout, variant) = name.split_once('+').unwrap_or((name, ""));
        from_xkb(layout, variant)
    })
}

/// La fuente de entrada de macOS (`com.apple.keylayout.Spanish-ISO`).
pub fn from_mac_source(id: &str) -> Option<Detected> {
    let name = id.trim().trim_matches('"');
    let name = name.strip_prefix("com.apple.keylayout.").unwrap_or(name);
    // Sin espacios, puntos ni guiones: «U.S.», «Spanish - ISO», «British-PC».
    let name: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let known = |id| by_id(id).map(Detected::Known);
    let starts = |prefix: &str| name.starts_with(prefix);
    if starts("spanish") {
        known("es")
    } else if starts("latinamerican") {
        known("latam")
    } else if starts("british") || starts("irish") {
        known("gb")
    } else if starts("us") || starts("abc") || starts("dvorak") || starts("colemak") {
        known("us")
    } else if starts("french") {
        known("fr")
    } else if starts("german") || starts("austrian") {
        known("de")
    } else if starts("italian") {
        known("it")
    } else if starts("portuguese") {
        known("pt")
    } else if starts("brazilian") {
        known("br")
    } else if starts("swissfrench") {
        Some(Detected::Other(0x100C))
    } else if starts("swissgerman") {
        Some(Detected::Other(0x0807))
    } else if starts("belgian") {
        Some(Detected::Other(0x080C))
    } else {
        None
    }
}

/// El idioma del entorno (`LC_ALL`, `LC_CTYPE`, `LANG`).
fn from_environment() -> Option<Detected> {
    ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .and_then(|value| from_locale(&value))
}

/// Ejecuta una orden corta y devuelve lo que escribe, si termina bien en
/// menos de un segundo (alguna habla con servicios del sistema que pueden
/// no contestar).
#[cfg(not(windows))]
fn output_of(program: &str, args: &[&str]) -> Option<String> {
    use std::process::{Command, Stdio};

    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) | Err(_) => return None,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    let mut text = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut text).ok()?;
    Some(text)
}

#[cfg(windows)]
fn detect_now() -> Detection {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetKeyboardLayoutNameW(name: *mut u16) -> i32;
    }
    // KL_NAMELENGTH: ocho cifras y el terminador.
    let mut name = [0u16; 9];
    // SAFETY: el búfer tiene el tamaño que pide la función.
    let ok = unsafe { GetKeyboardLayoutNameW(name.as_mut_ptr()) } != 0;
    let text = String::from_utf16_lossy(&name[..8]);
    match u32::from_str_radix(text.trim_end_matches('\0'), 16) {
        Ok(klid) if ok => Some((from_klid(klid), "GetKeyboardLayoutName")),
        _ => from_environment().map(|d| (d, "el idioma")),
    }
}

#[cfg(target_os = "macos")]
fn detect_now() -> Detection {
    let read = |key: &str| output_of("defaults", &["read", "com.apple.HIToolbox", key]);
    if let Some(found) = read("AppleCurrentKeyboardLayoutInputSourceID")
        .as_deref()
        .and_then(from_mac_source)
    {
        return Some((found, "la fuente de entrada actual"));
    }
    // La lista de fuentes elegidas: la primera distribución que se entienda.
    if let Some(found) = read("AppleSelectedInputSources").and_then(|text| {
        text.split("KeyboardLayout Name\" = ")
            .skip(1)
            .find_map(|rest| from_mac_source(rest.split(';').next()?))
    }) {
        return Some((found, "las fuentes de entrada"));
    }
    output_of("defaults", &["read", "-g", "AppleLocale"])
        .as_deref()
        .and_then(from_locale)
        .map(|d| (d, "el idioma del sistema"))
        .or_else(|| from_environment().map(|d| (d, "el idioma")))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn detect_now() -> Detection {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_ascii_uppercase();
    let env = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    // GNOME (y derivados) cambia de distribución por su cuenta: la de uso
    // más reciente va primero.
    if ["GNOME", "UNITY", "BUDGIE", "CINNAMON", "PANTHEON"]
        .iter()
        .any(|name| desktop.contains(name))
    {
        for key in ["mru-sources", "sources"] {
            if let Some(found) = output_of(
                "gsettings",
                &["get", "org.gnome.desktop.input-sources", key],
            )
            .as_deref()
            .and_then(from_gsettings)
            {
                return Some((found, "GNOME"));
            }
        }
    }
    if desktop.contains("KDE")
        && let Some(found) = dirs::config_dir()
            .and_then(|dir| std::fs::read_to_string(dir.join("kxkbrc")).ok())
            .as_deref()
            .and_then(from_kxkbrc)
    {
        return Some((found, "KDE"));
    }
    if let Ok(layout) = std::env::var("XKB_DEFAULT_LAYOUT")
        && let Some(found) = from_xkb(
            layout.split(',').next().unwrap_or(""),
            &std::env::var("XKB_DEFAULT_VARIANT").unwrap_or_default(),
        )
    {
        return Some((found, "XKB_DEFAULT_LAYOUT"));
    }
    if env("DISPLAY")
        && let Some(found) = output_of("setxkbmap", &["-query"])
            .as_deref()
            .and_then(from_setxkbmap)
    {
        return Some((found, "setxkbmap"));
    }
    if let Some(found) = output_of("localectl", &["status"])
        .as_deref()
        .and_then(from_localectl)
    {
        return Some((found, "localectl"));
    }
    if let Some(found) = std::fs::read_to_string("/etc/default/keyboard")
        .ok()
        .as_deref()
        .and_then(from_debian_keyboard)
    {
        return Some((found, "/etc/default/keyboard"));
    }
    if let Some(found) = std::fs::read_to_string("/etc/vconsole.conf")
        .ok()
        .and_then(|content| assignment(&content, "KEYMAP"))
        .as_deref()
        .and_then(from_console_keymap)
    {
        return Some((found, "/etc/vconsole.conf"));
    }
    from_environment().map(|d| (d, "el idioma"))
}

#[cfg(not(any(windows, unix)))]
fn detect_now() -> Detection {
    from_environment().map(|d| (d, "el idioma"))
}

/// La distribución de este equipo, averiguada ahora mismo.
///
/// En Windows es la del hilo que llama: hay que llamarla desde el de la
/// ventana (el de la interfaz). En los demás sistemas puede ejecutar alguna
/// orden corta (como mucho un segundo cada una): mejor fuera de la
/// interfaz.
pub fn detect() -> Detection {
    let found = detect_now();
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some((Instant::now(), found));
    }
    found
}

/// Lo último que se averiguó (para enseñarlo en los ajustes sin parar la
/// interfaz). Si es viejo o no hay nada, se vuelve a averiguar en otro hilo
/// y `on_update` se llama al terminar; entretanto devuelve lo que hubiera
/// (`None` la primera vez).
pub fn detected_lately(on_update: impl FnOnce() + Send + 'static) -> Option<Detection> {
    const FRESH: Duration = Duration::from_secs(10);
    let (stale, last) = match CACHE.lock() {
        Ok(cache) => match *cache {
            Some((at, found)) => (at.elapsed() > FRESH, Some(found)),
            None => (true, None),
        },
        Err(_) => (true, None),
    };
    if stale && !REFRESHING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        // En Windows, la del hilo de la interfaz, que es este.
        if cfg!(windows) {
            let found = detect();
            REFRESHING.store(false, std::sync::atomic::Ordering::Release);
            return Some(found);
        }
        std::thread::spawn(move || {
            detect();
            REFRESHING.store(false, std::sync::atomic::Ordering::Release);
            on_update();
        });
    }
    last
}

static CACHE: Mutex<Option<(Instant, Detection)>> = Mutex::new(None);
static REFRESHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
mod tests;
