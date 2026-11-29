//! Resaltado sencillo, hecho a mano, para el editor de ficheros remotos:
//! comentarios, cadenas, números y claves de lo que se suele tocar en un
//! servidor (shell, YAML, JSON, TOML/INI/`.conf` y uno genérico).
//!
//! Trabaja línea a línea: cada línea recibe lo que la anterior dejó abierto
//! (una cadena o un comentario de varias líneas) y devuelve lo que deja ella.
//! Así, al escribir, solo se vuelven a mirar las líneas que cambian. No
//! pretende entender el lenguaje: ante la duda, deja el texto sin color.

use crate::remote_edit::Syntax;

/// Qué es un trozo de una línea.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Token {
    Plain,
    Comment,
    String,
    Number,
    /// Nombre de una clave, de una variable o primera palabra de una orden.
    Key,
    /// Palabra reservada, sección o valor lógico.
    Keyword,
}

/// Lo que una línea deja abierto para la siguiente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Carry {
    #[default]
    None,
    /// Cadena entre comillas simples.
    Single,
    /// Cadena entre comillas dobles.
    Double,
    /// Cadena de TOML entre `'''`.
    TripleSingle,
    /// Cadena de TOML entre `"""`.
    TripleDouble,
    /// Comentario `/* … */`.
    Block,
}

/// Un trozo de línea: el byte en el que acaba (sin incluirlo) y qué es. Los
/// trozos de una línea van seguidos y la cubren entera.
pub type Span = (usize, Token);

/// Las líneas más largas no se resaltan: no son para leerlas.
pub const MAX_LINE: usize = 4000;

/// Clasifica una línea (sin su salto final). Añade a `out` los trozos, que
/// cubren la línea entera y acaban siempre en límites de carácter, y
/// devuelve lo que queda abierto para la siguiente.
pub fn highlight_line(syntax: Syntax, line: &str, carry: Carry, out: &mut Vec<Span>) -> Carry {
    let first = out.len();
    let mut scanner = Scanner {
        bytes: line.as_bytes(),
        out,
        first,
        done: 0,
    };
    let carry = if line.len() > MAX_LINE {
        Carry::None
    } else {
        match syntax {
            Syntax::Plain => Carry::None,
            Syntax::Shell => shell(&mut scanner, carry),
            Syntax::Yaml => yaml(&mut scanner, carry),
            Syntax::Json => json(&mut scanner, carry),
            Syntax::Config => config(&mut scanner, carry),
            Syntax::Generic => generic(&mut scanner, carry),
        }
    };
    scanner.finish();
    carry
}

struct Scanner<'a> {
    bytes: &'a [u8],
    out: &'a mut Vec<Span>,
    /// Primer trozo de esta línea en `out`.
    first: usize,
    /// Hasta dónde está clasificada la línea.
    done: usize,
}

impl Scanner<'_> {
    /// Clasifica `start..end` como `token`; lo que quedara sin clasificar
    /// antes de `start` es texto corriente.
    fn mark(&mut self, start: usize, end: usize, token: Token) {
        let end = end.min(self.bytes.len());
        let start = start.clamp(self.done, end.max(self.done));
        self.push(start, Token::Plain);
        self.push(end, token);
    }

    fn push(&mut self, end: usize, token: Token) {
        let mut end = end.min(self.bytes.len());
        // Nunca en medio de un carácter de varios bytes.
        while end < self.bytes.len() && self.bytes[end] & 0xC0 == 0x80 {
            end += 1;
        }
        if end <= self.done {
            return;
        }
        // Se une al trozo anterior de esta línea si es de lo mismo.
        let own = self.out.len() > self.first;
        match self.out.last_mut() {
            Some(last) if own && last.1 == token => last.0 = end,
            _ => self.out.push((end, token)),
        }
        self.done = end;
    }

    fn finish(&mut self) {
        self.push(self.bytes.len(), Token::Plain);
    }
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

fn skip_spaces(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    i
}

fn word_end(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && is_word(bytes[i]) {
        i += 1;
    }
    i
}

fn find(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from > bytes.len() {
        return None;
    }
    bytes[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|at| from + at)
}

/// Busca desde `from` la comilla `quote` que cierra una cadena y devuelve
/// la posición siguiente a ella. Con `escapes`, `\` protege al carácter que
/// le sigue.
fn close_from(bytes: &[u8], from: usize, quote: u8, escapes: bool) -> Option<usize> {
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if escapes => i += 1,
            byte if byte == quote => return Some(i + 1),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Unidades que pueden ir pegadas a un número (tamaños y tiempos).
const UNITS: &[&str] = &[
    "b", "k", "m", "g", "t", "kb", "mb", "gb", "tb", "ki", "mi", "gi", "ti", "s", "ms", "us", "ns",
    "h", "d", "w", "y", "px", "em", "pt",
];

/// Si en `i` empieza un número, dónde acaba: enteros, decimales, hexadecimal,
/// direcciones (`10.0.0.1`), exponentes y una unidad corta (`10m`, `64k`,
/// `50%`). Lo que sigue pegado a letras (`2fa`, `3fa9c1`) no es un número.
fn number_end(bytes: &[u8], i: usize) -> Option<usize> {
    let digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
    let mut j = i;
    if matches!(bytes.get(j), Some(b'-' | b'+')) {
        j += 1;
    }
    if !digit(j) {
        return None;
    }
    if bytes[j] == b'0'
        && matches!(bytes.get(j + 1), Some(b'x' | b'X'))
        && bytes.get(j + 2).is_some_and(u8::is_ascii_hexdigit)
    {
        j += 2;
        while bytes
            .get(j)
            .is_some_and(|b| b.is_ascii_hexdigit() || *b == b'_')
        {
            j += 1;
        }
    } else {
        while j < bytes.len()
            && (bytes[j].is_ascii_digit()
                || (bytes[j] == b'_' && digit(j + 1))
                || (bytes[j] == b'.' && digit(j + 1)))
        {
            j += 1;
        }
        if matches!(bytes.get(j), Some(b'e' | b'E')) {
            let mut k = j + 1;
            if matches!(bytes.get(k), Some(b'+' | b'-')) {
                k += 1;
            }
            if digit(k) {
                while digit(k) {
                    k += 1;
                }
                j = k;
            }
        }
        let mut k = j;
        while k < bytes.len() && k - j < 3 && bytes[k].is_ascii_alphabetic() {
            k += 1;
        }
        let is_unit = UNITS
            .iter()
            .any(|unit| unit.as_bytes().eq_ignore_ascii_case(&bytes[j..k]));
        if is_unit && !bytes.get(k).is_some_and(|b| is_word(*b)) {
            j = k;
        } else if bytes.get(j) == Some(&b'%') {
            j += 1;
        }
    }
    if bytes.get(j).is_some_and(|b| is_word(*b)) {
        return None;
    }
    Some(j)
}

/// Cómo se tratan unas comillas.
#[derive(Clone, Copy, PartialEq)]
enum Quote {
    /// La cadena acaba en la misma línea; si no se cierra, no era cadena
    /// (un apóstrofo en una frase).
    Line { escapes: bool },
    /// La cadena puede seguir en las líneas siguientes.
    Multi { escapes: bool },
}

struct Rules {
    /// `#` abre un comentario a principio de palabra.
    hash: bool,
    /// También detrás de `;`, `&`, `|` y `(` (shell).
    hash_after_operator: bool,
    /// `//` y `/* … */`.
    slash: bool,
    single: Quote,
    double: Quote,
    /// Cadenas de TOML entre tres comillas.
    triple: bool,
    /// `\` protege al carácter siguiente fuera de las cadenas.
    backslash: bool,
    /// `$NOMBRE`, `${…}` y `NOMBRE=` (shell).
    variables: bool,
    keywords: &'static [&'static str],
    /// Las palabras reservadas valen en mayúsculas o minúsculas.
    keywords_any_case: bool,
}

const SHELL_KEYWORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "in", "function", "select", "return", "exit", "break", "continue", "export", "local",
    "readonly", "declare", "unset", "source", "alias", "set", "shift", "trap", "eval", "exec",
];

const VALUE_KEYWORDS: &[&str] = &["true", "false", "yes", "no", "on", "off", "null", "none"];

const SHELL: Rules = Rules {
    hash: true,
    hash_after_operator: true,
    slash: false,
    single: Quote::Multi { escapes: false },
    double: Quote::Multi { escapes: true },
    triple: false,
    backslash: true,
    variables: true,
    keywords: SHELL_KEYWORDS,
    keywords_any_case: false,
};

const YAML: Rules = Rules {
    hash: true,
    hash_after_operator: false,
    slash: false,
    single: Quote::Multi { escapes: false },
    double: Quote::Multi { escapes: true },
    triple: false,
    backslash: false,
    variables: false,
    keywords: VALUE_KEYWORDS,
    keywords_any_case: true,
};

const CONFIG: Rules = Rules {
    hash: true,
    hash_after_operator: false,
    slash: false,
    single: Quote::Line { escapes: false },
    double: Quote::Line { escapes: true },
    triple: true,
    backslash: false,
    variables: false,
    keywords: VALUE_KEYWORDS,
    keywords_any_case: true,
};

const GENERIC: Rules = Rules {
    hash: true,
    hash_after_operator: false,
    slash: true,
    single: Quote::Line { escapes: true },
    double: Quote::Line { escapes: true },
    triple: false,
    backslash: true,
    variables: false,
    keywords: &[],
    keywords_any_case: false,
};

/// Dónde acaba la variable de shell que empieza en el `$` de `i`.
fn variable_end(bytes: &[u8], i: usize) -> usize {
    match bytes.get(i + 1) {
        Some(b'{') => close_from(bytes, i + 2, b'}', false).unwrap_or(i + 1),
        Some(b'?' | b'#' | b'@' | b'*' | b'$' | b'!' | b'-') => i + 2,
        Some(byte) if is_word(*byte) => word_end(bytes, i + 1),
        _ => i + 1,
    }
}

/// Recorre el resto de una línea desde `i`: comentarios, cadenas, números,
/// variables y palabras reservadas, según `rules`.
fn scan_rest(s: &mut Scanner<'_>, mut i: usize, rules: &Rules) -> Carry {
    let bytes = s.bytes;
    // Si de un tipo de comillas ya no queda ninguna que cierre, no se vuelve
    // a buscar: una línea llena de comillas sueltas no cuesta más.
    let mut unclosed = [false; 2];
    while i < bytes.len() {
        let byte = bytes[i];
        let previous = if i == 0 { b' ' } else { bytes[i - 1] };
        let after_space = previous == b' ' || previous == b'\t';
        let word_start = !is_word(previous);
        match byte {
            b'#' if rules.hash
                && (after_space
                    || (rules.hash_after_operator
                        && matches!(previous, b';' | b'&' | b'|' | b'('))) =>
            {
                s.mark(i, bytes.len(), Token::Comment);
                return Carry::None;
            }
            b'/' if rules.slash && after_space && bytes.get(i + 1) == Some(&b'/') => {
                s.mark(i, bytes.len(), Token::Comment);
                return Carry::None;
            }
            b'/' if rules.slash && bytes.get(i + 1) == Some(&b'*') => {
                match find(bytes, i + 2, b"*/") {
                    Some(end) => {
                        s.mark(i, end + 2, Token::Comment);
                        i = end + 2;
                    }
                    None => {
                        s.mark(i, bytes.len(), Token::Comment);
                        return Carry::Block;
                    }
                }
            }
            b'"' | b'\'' => {
                let double = byte == b'"';
                if rules.triple && bytes[i..].starts_with(&[byte; 3]) {
                    match find(bytes, i + 3, &[byte; 3]) {
                        Some(end) => {
                            s.mark(i, end + 3, Token::String);
                            i = end + 3;
                        }
                        None => {
                            s.mark(i, bytes.len(), Token::String);
                            return if double {
                                Carry::TripleDouble
                            } else {
                                Carry::TripleSingle
                            };
                        }
                    }
                    continue;
                }
                let (kind, multi_carry) = if double {
                    (rules.double, Carry::Double)
                } else {
                    (rules.single, Carry::Single)
                };
                let (escapes, multi) = match kind {
                    Quote::Line { escapes } => (escapes, false),
                    Quote::Multi { escapes } => (escapes, true),
                };
                let close = if unclosed[double as usize] {
                    None
                } else {
                    close_from(bytes, i + 1, byte, escapes)
                };
                match close {
                    Some(end) => {
                        s.mark(i, end, Token::String);
                        i = end;
                    }
                    None if multi => {
                        s.mark(i, bytes.len(), Token::String);
                        return multi_carry;
                    }
                    None => {
                        unclosed[double as usize] = true;
                        i += 1;
                    }
                }
            }
            b'\\' if rules.backslash => i += 2,
            b'$' if rules.variables => {
                let end = variable_end(bytes, i);
                if end > i + 1 {
                    s.mark(i, end, Token::Key);
                }
                i = end;
            }
            _ if word_start
                && (byte.is_ascii_digit()
                    || (matches!(byte, b'-' | b'+')
                        && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))) =>
            {
                match number_end(bytes, i) {
                    Some(end) => {
                        s.mark(i, end, Token::Number);
                        i = end;
                    }
                    // Una palabra que empieza por cifras: se salta entera.
                    None => i = word_end(bytes, i + 1).max(i + 1),
                }
            }
            _ if word_start && is_word(byte) => {
                let end = word_end(bytes, i);
                let word = &bytes[i..end];
                // Dentro de un nombre con guiones, puntos o barras no es una
                // palabra reservada («no-reply», «on.example», «/bin/true»).
                let glued = |b: Option<&u8>| {
                    b.is_some_and(|b| matches!(b, b'-' | b'.' | b'/' | b':' | b'@' | b'$' | b'='))
                };
                let before = if i == 0 { None } else { bytes.get(i - 1) };
                if rules.variables
                    && bytes.get(end) == Some(&b'=')
                    && !byte.is_ascii_digit()
                    && !glued(before)
                {
                    s.mark(i, end, Token::Key);
                } else if !glued(before)
                    && !glued(bytes.get(end))
                    && rules.keywords.iter().any(|keyword| {
                        if rules.keywords_any_case {
                            keyword.as_bytes().eq_ignore_ascii_case(word)
                        } else {
                            keyword.as_bytes() == word
                        }
                    })
                {
                    s.mark(i, end, Token::Keyword);
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    Carry::None
}

/// Sigue con la cadena o el comentario que dejó abierto la línea anterior.
/// Devuelve dónde continuar, o `None` si la línea entera sigue dentro.
fn resume(s: &mut Scanner<'_>, carry: Carry) -> Option<usize> {
    let bytes = s.bytes;
    let (end, token) = match carry {
        Carry::None => return Some(0),
        Carry::Single => (close_from(bytes, 0, b'\'', false), Token::String),
        Carry::Double => (close_from(bytes, 0, b'"', true), Token::String),
        Carry::TripleSingle => (find(bytes, 0, b"'''").map(|at| at + 3), Token::String),
        Carry::TripleDouble => (find(bytes, 0, b"\"\"\"").map(|at| at + 3), Token::String),
        Carry::Block => (find(bytes, 0, b"*/").map(|at| at + 2), Token::Comment),
    };
    s.mark(0, end.unwrap_or(bytes.len()), token);
    end
}

fn shell(s: &mut Scanner<'_>, carry: Carry) -> Carry {
    let carry = match carry {
        Carry::Single | Carry::Double => carry,
        _ => Carry::None,
    };
    match resume(s, carry) {
        Some(i) => scan_rest(s, i, &SHELL),
        None => carry,
    }
}

/// Si en `i` empieza una clave de YAML (`clave:` seguida de espacio o del
/// final), dónde acaba la clave y dónde están sus dos puntos.
fn yaml_key(bytes: &[u8], i: usize) -> Option<(usize, usize)> {
    let is_colon = |at: usize| {
        bytes.get(at) == Some(&b':') && matches!(bytes.get(at + 1), None | Some(b' ' | b'\t'))
    };
    match *bytes.get(i)? {
        quote @ (b'"' | b'\'') => {
            let end = close_from(bytes, i + 1, quote, quote == b'"')?;
            let colon = skip_spaces(bytes, end);
            is_colon(colon).then_some((end, colon))
        }
        b'{' | b'[' | b'|' | b'>' | b'&' | b'*' | b'!' | b'%' | b'@' | b'`' | b'#' | b',' => None,
        _ => {
            let mut j = i;
            while j < bytes.len() {
                if is_colon(j) {
                    return (j > i).then_some((j, j));
                }
                if bytes[j] == b'#' && j > i && bytes[j - 1] == b' ' {
                    return None;
                }
                j += 1;
            }
            None
        }
    }
}

fn yaml(s: &mut Scanner<'_>, carry: Carry) -> Carry {
    let carry = match carry {
        Carry::Single | Carry::Double => carry,
        _ => Carry::None,
    };
    let bytes = s.bytes;
    let Some(mut i) = resume(s, carry) else {
        return carry;
    };
    if carry == Carry::None {
        i = skip_spaces(bytes, 0);
        if i == 0 && (bytes.starts_with(b"---") || bytes.starts_with(b"...")) {
            let rest = bytes.get(3);
            if matches!(rest, None | Some(b' ' | b'\t')) {
                s.mark(0, 3, Token::Keyword);
                i = 3;
            }
        }
        // Elementos de lista, que pueden encadenarse: «- - a».
        while bytes.get(i) == Some(&b'-') && matches!(bytes.get(i + 1), None | Some(b' ')) {
            i = skip_spaces(bytes, i + 1);
        }
        if let Some((end, colon)) = yaml_key(bytes, i) {
            s.mark(i, end, Token::Key);
            i = colon + 1;
        }
    }
    scan_rest(s, i, &YAML)
}

fn json(s: &mut Scanner<'_>, carry: Carry) -> Carry {
    let bytes = s.bytes;
    let carry = if carry == Carry::Block {
        carry
    } else {
        Carry::None
    };
    let Some(mut i) = resume(s, carry) else {
        return carry;
    };
    while i < bytes.len() {
        let byte = bytes[i];
        let word_start = i == 0 || !is_word(bytes[i - 1]);
        match byte {
            b'"' => {
                // Sin cerrar, hasta el final: en JSON no siguen en otra línea.
                let end = close_from(bytes, i + 1, b'"', true).unwrap_or(bytes.len());
                let next = skip_spaces(bytes, end);
                let token = if bytes.get(next) == Some(&b':') {
                    Token::Key
                } else {
                    Token::String
                };
                s.mark(i, end, token);
                i = end;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                s.mark(i, bytes.len(), Token::Comment);
                return Carry::None;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => match find(bytes, i + 2, b"*/") {
                Some(end) => {
                    s.mark(i, end + 2, Token::Comment);
                    i = end + 2;
                }
                None => {
                    s.mark(i, bytes.len(), Token::Comment);
                    return Carry::Block;
                }
            },
            _ if word_start && (byte.is_ascii_digit() || byte == b'-') => {
                match number_end(bytes, i) {
                    Some(end) => {
                        s.mark(i, end, Token::Number);
                        i = end;
                    }
                    None => i = word_end(bytes, i + 1).max(i + 1),
                }
            }
            _ if word_start && is_word(byte) => {
                let end = word_end(bytes, i);
                if matches!(&bytes[i..end], b"true" | b"false" | b"null") {
                    s.mark(i, end, Token::Keyword);
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    Carry::None
}

fn config(s: &mut Scanner<'_>, carry: Carry) -> Carry {
    let carry = match carry {
        Carry::TripleSingle | Carry::TripleDouble => carry,
        _ => Carry::None,
    };
    let bytes = s.bytes;
    let Some(mut i) = resume(s, carry) else {
        return carry;
    };
    if carry == Carry::None {
        i = skip_spaces(bytes, 0);
        match bytes.get(i).copied() {
            Some(b'#' | b';') => {
                s.mark(i, bytes.len(), Token::Comment);
                return Carry::None;
            }
            Some(b'[') => {
                // Sección: «[nombre]», «[[tabla]]».
                if let Some(close) = find(bytes, i, b"]") {
                    let mut end = close + 1;
                    while bytes.get(end) == Some(&b']') {
                        end += 1;
                    }
                    s.mark(i, end, Token::Keyword);
                    i = end;
                }
            }
            Some(quote @ (b'"' | b'\'')) if !bytes[i..].starts_with(&[quote; 3]) => {
                // Clave entre comillas («"a b" = 1»).
                if let Some(end) = close_from(bytes, i + 1, quote, quote == b'"') {
                    let next = skip_spaces(bytes, end);
                    if matches!(bytes.get(next), Some(b'=' | b':')) {
                        s.mark(i, end, Token::Key);
                        i = end;
                    }
                }
            }
            Some(byte) if byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80 => {
                // La primera palabra: «clave = valor», «clave: valor» o
                // «Directiva valor».
                let mut end = i;
                while end < bytes.len()
                    && (is_word(bytes[end]) || matches!(bytes[end], b'.' | b'-'))
                {
                    end += 1;
                }
                s.mark(i, end, Token::Key);
                i = end;
            }
            _ => {}
        }
    }
    scan_rest(s, i, &CONFIG)
}

fn generic(s: &mut Scanner<'_>, carry: Carry) -> Carry {
    let carry = if carry == Carry::Block {
        carry
    } else {
        Carry::None
    };
    let bytes = s.bytes;
    let Some(mut i) = resume(s, carry) else {
        return carry;
    };
    if carry == Carry::None {
        i = skip_spaces(bytes, 0);
        // La primera palabra: la directiva de nginx, la instrucción de un
        // Dockerfile, el objetivo de un Makefile…
        if bytes
            .get(i)
            .is_some_and(|b| b.is_ascii_alphabetic() || matches!(b, b'_' | b'@') || *b >= 0x80)
        {
            let mut end = i + 1;
            while end < bytes.len() && (is_word(bytes[end]) || matches!(bytes[end], b'.' | b'-')) {
                end += 1;
            }
            s.mark(i, end, Token::Key);
            i = end;
        }
    }
    scan_rest(s, i, &GENERIC)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Syntax; 6] = Syntax::ALL;
    const CARRIES: [Carry; 6] = [
        Carry::None,
        Carry::Single,
        Carry::Double,
        Carry::TripleSingle,
        Carry::TripleDouble,
        Carry::Block,
    ];

    /// Los trozos con color de una línea y lo que deja abierto.
    fn colored(syntax: Syntax, line: &str, carry: Carry) -> (Vec<(&str, Token)>, Carry) {
        let mut spans = vec![];
        let carry = highlight_line(syntax, line, carry, &mut spans);
        let mut start = 0;
        let mut out = vec![];
        for (end, token) in spans {
            if token != Token::Plain {
                out.push((&line[start..end], token));
            }
            start = end;
        }
        assert_eq!(start, line.len(), "{line:?}");
        (out, carry)
    }

    fn tokens(syntax: Syntax, line: &str) -> Vec<(&str, Token)> {
        colored(syntax, line, Carry::None).0
    }

    use Token::{Comment, Key, Keyword, Number, String as Str};

    #[test]
    fn shell_lines() {
        let t = |line| tokens(Syntax::Shell, line);
        assert_eq!(
            t("# copia de seguridad"),
            [("# copia de seguridad", Comment)]
        );
        assert_eq!(
            t("if [ \"$1\" = 'x' ]; then # nota"),
            [
                ("if", Keyword),
                ("\"$1\"", Str),
                ("'x'", Str),
                ("then", Keyword),
                ("# nota", Comment)
            ]
        );
        assert_eq!(
            t("PUERTO=8080 exec nginx -g $OPTS ${HOME}/x $?"),
            [
                ("PUERTO", Key),
                ("8080", Number),
                ("exec", Keyword),
                ("$OPTS", Key),
                ("${HOME}", Key),
                ("$?", Key)
            ]
        );
        // `#` dentro de una palabra, tras `$` o en una cadena no es comentario.
        assert_eq!(t("echo a#b $# \"# no\""), [("$#", Key), ("\"# no\"", Str)]);
        assert_eq!(t("ls;# sí"), [("# sí", Comment)]);
        // Una comilla protegida no abre cadena.
        assert_eq!(t("echo \\\" hola"), []);
        // Palabras reservadas dentro de rutas o nombres con guiones, no.
        assert_eq!(t("/usr/bin/time do-it in.txt"), []);
    }

    #[test]
    fn shell_strings_continue_on_the_next_line() {
        let (first, carry) = colored(Syntax::Shell, "echo \"uno", Carry::None);
        assert_eq!(first, [("\"uno", Str)]);
        assert_eq!(carry, Carry::Double);
        let (middle, carry) = colored(Syntax::Shell, "dos # no es comentario", carry);
        assert_eq!(middle, [("dos # no es comentario", Str)]);
        assert_eq!(carry, Carry::Double);
        let (last, carry) = colored(Syntax::Shell, "tres\" && exit 1", carry);
        assert_eq!(last, [("tres\"", Str), ("exit", Keyword), ("1", Number)]);
        assert_eq!(carry, Carry::None);
        // Comillas simples: la barra no protege nada.
        let (_, carry) = colored(Syntax::Shell, "awk '{", Carry::None);
        assert_eq!(carry, Carry::Single);
        let (line, carry) = colored(Syntax::Shell, "print \\' }", carry);
        assert_eq!(line, [("print \\'", Str)]);
        assert_eq!(carry, Carry::None);
    }

    #[test]
    fn yaml_lines() {
        let t = |line| tokens(Syntax::Yaml, line);
        assert_eq!(
            t("  imagen: \"nginx:1.25\"  # estable"),
            [
                ("imagen", Key),
                ("\"nginx:1.25\"", Str),
                ("# estable", Comment)
            ]
        );
        assert_eq!(t("- nombre: web"), [("nombre", Key)]);
        assert_eq!(t("  replicas: 3"), [("replicas", Key), ("3", Number)]);
        assert_eq!(t("activo: true"), [("activo", Key), ("true", Keyword)]);
        assert_eq!(t("activo: Yes"), [("activo", Key), ("Yes", Keyword)]);
        assert_eq!(t("---"), [("---", Keyword)]);
        assert_eq!(t("# solo comentario"), [("# solo comentario", Comment)]);
        // Una URL no es una clave ni un comentario.
        assert_eq!(t("- http://ejemplo.com/a#b"), []);
        assert_eq!(
            t("url: http://ejemplo.com:8080/a#b"),
            [("url", Key), ("8080", Number)]
        );
        assert_eq!(
            t("\"clave rara\": 1"),
            [("\"clave rara\"", Key), ("1", Number)]
        );
        assert_eq!(t("correo: no-reply@ejemplo.com"), [("correo", Key)]);
        assert_eq!(t("clave:"), [("clave", Key)]);
        assert_eq!(t("- { a: 1 }"), [("1", Number)]);
        assert_eq!(
            t("puertos: [80, 443]"),
            [("puertos", Key), ("80", Number), ("443", Number)]
        );
    }

    #[test]
    fn json_lines() {
        let t = |line| tokens(Syntax::Json, line);
        assert_eq!(
            t("  \"puerto\": 8080,"),
            [("\"puerto\"", Key), ("8080", Number)]
        );
        assert_eq!(
            t("{\"a\": \"b\\\"c\", \"d\": [true, null, -1.5e3]}"),
            [
                ("\"a\"", Key),
                ("\"b\\\"c\"", Str),
                ("\"d\"", Key),
                ("true", Keyword),
                ("null", Keyword),
                ("-1.5e3", Number)
            ]
        );
        assert_eq!(t("\"sin cerrar"), [("\"sin cerrar", Str)]);
        assert_eq!(t("// nota"), [("// nota", Comment)]);
        assert_eq!(
            t("\"u\": \"http://x//y\""),
            [("\"u\"", Key), ("\"http://x//y\"", Str)]
        );
        let (line, carry) = colored(Syntax::Json, "1 /* dos", Carry::None);
        assert_eq!(line, [("1", Number), ("/* dos", Comment)]);
        assert_eq!(carry, Carry::Block);
        let (line, carry) = colored(Syntax::Json, "tres */ 4", carry);
        assert_eq!(line, [("tres */", Comment), ("4", Number)]);
        assert_eq!(carry, Carry::None);
    }

    #[test]
    fn config_lines() {
        let t = |line| tokens(Syntax::Config, line);
        assert_eq!(t("[Unit]"), [("[Unit]", Keyword)]);
        assert_eq!(
            t("[[servidores]] # dos"),
            [("[[servidores]]", Keyword), ("# dos", Comment)]
        );
        assert_eq!(t("; comentario de INI"), [("; comentario de INI", Comment)]);
        assert_eq!(t("  # comentario"), [("# comentario", Comment)]);
        assert_eq!(
            t("worker_processes  4;"),
            [("worker_processes", Key), ("4", Number)]
        );
        // El punto y coma de nginx no es un comentario.
        assert_eq!(
            t("    listen 443 ssl; # https"),
            [("listen", Key), ("443", Number), ("# https", Comment)]
        );
        assert_eq!(
            t("nombre = \"web # 1\""),
            [("nombre", Key), ("\"web # 1\"", Str)]
        );
        assert_eq!(
            t("PermitRootLogin no"),
            [("PermitRootLogin", Key), ("no", Keyword)]
        );
        assert_eq!(
            t("client_max_body_size 10m;"),
            [("client_max_body_size", Key), ("10m", Number)]
        );
        assert_eq!(
            t("net.ipv4.ip_forward = 1"),
            [("net.ipv4.ip_forward", Key), ("1", Number)]
        );
        // Un apóstrofo suelto no abre cadena.
        assert_eq!(t("motd = it's fine 5"), [("motd", Key), ("5", Number)]);
        assert_eq!(t("\"a b\" = 1"), [("\"a b\"", Key), ("1", Number)]);
        assert_eq!(t("color = #fff"), [("color", Key), ("#fff", Comment)]);
        assert_eq!(t("}"), []);
        // Cadenas de varias líneas de TOML.
        let (line, carry) = colored(Syntax::Config, "texto = \"\"\"uno", Carry::None);
        assert_eq!(line, [("texto", Key), ("\"\"\"uno", Str)]);
        assert_eq!(carry, Carry::TripleDouble);
        let (line, carry) = colored(Syntax::Config, "[no es sección]", carry);
        assert_eq!(line, [("[no es sección]", Str)]);
        assert_eq!(carry, Carry::TripleDouble);
        let (line, carry) = colored(Syntax::Config, "fin\"\"\" # ya", carry);
        assert_eq!(line, [("fin\"\"\"", Str), ("# ya", Comment)]);
        assert_eq!(carry, Carry::None);
        assert_eq!(
            t("a = '''b''' 2"),
            [("a", Key), ("'''b'''", Str), ("2", Number)]
        );
    }

    #[test]
    fn generic_lines() {
        let t = |line| tokens(Syntax::Generic, line);
        assert_eq!(
            t("FROM debian:12 AS base # imagen"),
            [("FROM", Key), ("12", Number), ("# imagen", Comment)]
        );
        assert_eq!(
            t("0 5 * * 1 /usr/local/bin/copia.sh"),
            [("0", Number), ("5", Number), ("1", Number)]
        );
        assert_eq!(t("127.0.0.1 localhost"), [("127.0.0.1", Number)]);
        assert_eq!(t("// comentario"), [("// comentario", Comment)]);
        assert_eq!(t("  # comentario"), [("# comentario", Comment)]);
        // Una URL no es un comentario.
        assert_eq!(
            t("deb http://deb.debian.org/debian bookworm main"),
            [("deb", Key)]
        );
        assert_eq!(
            t("opcion \"a // b\" 'c' it's 3fa9c1 0x1F 50%"),
            [
                ("opcion", Key),
                ("\"a // b\"", Str),
                ("'c'", Str),
                ("0x1F", Number),
                ("50%", Number)
            ]
        );
        let (line, carry) = colored(Syntax::Generic, "x /* uno", Carry::None);
        assert_eq!(line, [("x", Key), ("/* uno", Comment)]);
        assert_eq!(carry, Carry::Block);
        let (line, carry) = colored(Syntax::Generic, "dos", carry);
        assert_eq!(line, [("dos", Comment)]);
        assert_eq!(carry, Carry::Block);
        assert_eq!(
            colored(Syntax::Generic, "*/ tres 3", carry),
            (vec![("*/", Comment), ("3", Number)], Carry::None)
        );
    }

    #[test]
    fn plain_text_and_long_lines_are_left_alone() {
        assert_eq!(tokens(Syntax::Plain, "# nada \"de\" 123"), []);
        let long = format!("clave = \"{}\" # fin", "x".repeat(MAX_LINE));
        for syntax in ALL {
            assert_eq!(colored(syntax, &long, Carry::Double), (vec![], Carry::None));
        }
        // Una línea vacía no produce trozos y conserva lo abierto.
        let mut spans = vec![];
        assert_eq!(
            highlight_line(Syntax::Shell, "", Carry::Double, &mut spans),
            Carry::Double
        );
        assert!(spans.is_empty());
    }

    #[test]
    fn numbers() {
        let ok = [
            "0", "42", "3.14", "1_000", "0x1F", "0755", "10.0.0.1", "1e9", "2.5E-3", "64k", "10m",
            "30s", "512MB", "50%", "-7", "+3",
        ];
        for text in ok {
            assert_eq!(number_end(text.as_bytes(), 0), Some(text.len()), "{text}");
        }
        for text in ["2fa", "3fa9c1d2", "80abc", "1st_try", "x1", "-", "", "1ñ"] {
            assert_eq!(number_end(text.as_bytes(), 0), None, "{text}");
        }
        // Solo la parte numérica.
        assert_eq!(number_end(b"80;", 0), Some(2));
        assert_eq!(number_end(b"1.2.3-beta", 0), Some(5));
        assert_eq!(number_end(b"5.", 0), Some(1));
        assert_eq!(number_end(b"12:30", 0), Some(2));
    }

    /// Comprueba que los trozos cubren la línea, en orden y sin partir
    /// caracteres.
    fn check(syntax: Syntax, line: &str, carry: Carry) -> Carry {
        let mut spans = vec![(7, Token::Comment)];
        let carry = highlight_line(syntax, line, carry, &mut spans);
        // Lo que hubiera en la lista no se toca.
        assert_eq!(spans[0], (7, Token::Comment));
        let mut previous = 0;
        for (index, (end, token)) in spans[1..].iter().enumerate() {
            assert!(*end > previous, "{syntax:?} {line:?}: trozo vacío");
            assert!(line.is_char_boundary(*end), "{syntax:?} {line:?}: {end}");
            if index > 0 {
                assert_ne!(spans[index].1, *token, "{syntax:?} {line:?}: sin unir");
            }
            previous = *end;
        }
        assert_eq!(previous, line.len(), "{syntax:?} {line:?}");
        carry
    }

    #[test]
    fn odd_text_never_breaks_the_spans() {
        let lines = [
            "",
            " ",
            "\t",
            "\"",
            "'",
            "\"\"\"",
            "'''",
            "\\",
            "\\\"",
            "$",
            "${",
            "${sin cerrar",
            "$(",
            "#",
            "/",
            "/*",
            "*/",
            "//",
            "[",
            "[sin cerrar",
            "]",
            ":",
            "-",
            "- ",
            "- - - a: 'b",
            "a: \"sin cerrar",
            "'comilla 'tras' comilla",
            "clave = \"valor sin cerrar # y un comentario",
            "ñandú = \"añil\" # ¿qué tal?",
            "日本語: \"テスト\" # コメント",
            "emoji 🐧🦀 = '🎉' 42",
            "\"🐧",
            "'🐧\\",
            "\u{feff}bom: 1",
            "a\u{0}b\u{1b}[0m",
            "x\r",
            "0x",
            "1e",
            "1e+",
            "-",
            "+5-",
            "9999999999999999999999999999999999999999",
            "= = = =",
            ";;;;",
            "\"a\":\"b\":\"c\":",
            "a=1 b=2 c=\"3\" d='4' # e=5",
        ];
        for syntax in ALL {
            for carry in CARRIES {
                for line in lines {
                    check(syntax, line, carry);
                }
            }
        }
    }

    #[test]
    fn huge_and_hostile_lines_are_handled() {
        // Líneas hechas solo de aquello que más trabajo da, justo hasta el
        // máximo que se resalta, y otras mucho más largas.
        let pieces = [
            "\"", "'", "\\", "$", "${", "#", "/*", "é'", "🐧\"", " \"a", "1e", "[", ": ",
        ];
        for piece in pieces {
            let mut line = piece.repeat(MAX_LINE / piece.len());
            for syntax in ALL {
                for carry in CARRIES {
                    check(syntax, &line, carry);
                }
            }
            line = piece.repeat(300_000 / piece.len());
            for syntax in ALL {
                check(syntax, &line, Carry::None);
            }
        }
        // Un megabyte en una sola línea.
        let line = "clave: \"valor\" # x ".repeat(60_000);
        for syntax in ALL {
            assert_eq!(check(syntax, &line, Carry::Single), Carry::None);
        }
    }

    #[test]
    fn random_text_keeps_the_spans_valid() {
        // Un generador fijo: la prueba es siempre la misma.
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let alphabet: Vec<char> =
            "ab z09_-+.:=;,#/*\\\"'$${}[]()<>|&!?%@ \t\u{e9}\u{f1}\u{4e2d}\u{1f427}\u{301}\r"
                .chars()
                .collect();
        for round in 0..3000 {
            let length = (next() % 60) as usize;
            let line: String = (0..length)
                .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
                .collect();
            let syntax = ALL[round % ALL.len()];
            let carry = CARRIES[(next() % CARRIES.len() as u64) as usize];
            check(syntax, &line, carry);
        }
    }

    #[test]
    fn carries_only_come_out_of_the_syntax_that_uses_them() {
        // Un resto de otra sintaxis (al cambiarla en el desplegable) no
        // deja una línea a medias para siempre.
        for carry in CARRIES {
            assert_eq!(check(Syntax::Plain, "texto", carry), Carry::None);
            assert_eq!(check(Syntax::Json, "\"a\": 1", Carry::Double), Carry::None);
        }
        assert_eq!(check(Syntax::Shell, "echo", Carry::Block), Carry::None);
        assert_eq!(
            check(Syntax::Yaml, "a: 1", Carry::TripleDouble),
            Carry::None
        );
        assert_eq!(check(Syntax::Config, "a = 1", Carry::Single), Carry::None);
        assert_eq!(check(Syntax::Generic, "a 1", Carry::Double), Carry::None);
    }
}
