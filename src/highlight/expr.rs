//! Expresiones regulares en las reglas de resaltado.
//!
//! El motor de la caja `regex` es lineal: ninguna expresión lo hace dar
//! vueltas sin fin. Pero esto se busca en el hilo de la ventana, al pintar,
//! y entre la expresión corriente (centésimas de milisegundo por línea) y
//! la más enrevesada hay un mundo. Los frenos, sacados de medir:
//!
//! - al prepararla, lo que mide y lo que ocupa ([`MAX_CHARS`],
//!   [`SIZE_LIMIT`] y [`STATES_LIMIT`]): la que no cabe no pinta, y Ajustes
//!   dice por qué;
//! - al buscarla, lo que se mira de cada línea ([`MAX_LINE_CHARS`] y
//!   [`MAX_MATCHES`]): con esto y lo anterior, la peor búsqueda que se ha
//!   encontrado dura unos 45 ms (sin ellos, más de medio segundo);
//! - un reloj para cada recálculo ([`Clock`]): lo que no dé tiempo a buscar
//!   queda para el fotograma siguiente;
//! - y a la que agota el reloj una vez tras otra se la apaga ([`Watch`])
//!   hasta que se cambie, se pida probarla otra vez o se vuelva a arrancar.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::{Duration, Instant};

use regex::{Regex, RegexBuilder};

use super::{Compiled, MAX_RULES};
use crate::mark;

/// Lo más larga que puede ser una expresión. Con su marcador cabe en lo que
/// se guarda de cada regla, también en la 0.15.
pub const MAX_CHARS: usize = 500;
/// Lo que puede ocupar preparada. Una sola `\w` son casi 50 KiB (vale para
/// las letras de cualquier idioma): así cabe hasta `\w{1,64}`, que tarda
/// unos 13 ms en prepararse.
const SIZE_LIMIT: usize = 4 << 20;
/// Memoria para recordar lo ya recorrido. Con la cuarta parte, expresiones
/// que van bien pasan a costar mil veces más.
const CACHE_LIMIT: usize = 1 << 20;
/// Lo que puede ocupar contando solo letras inglesas. Es, más o menos, lo
/// que cuesta cada carácter en el peor de los casos: unas 400 posiciones.
const STATES_LIMIT: usize = 32 << 10;
/// Y lo que puede ocupar en total la que no se puede contar así.
const UNCOUNTED_LIMIT: usize = 128 << 10;
/// Lo que se mira de cada línea.
pub const MAX_LINE_CHARS: usize = 2000;
/// Coincidencias que se pintan de cada línea.
const MAX_MATCHES: usize = 1000;
/// Lo que pueden gastar entre todas las expresiones en cada recálculo.
const BUDGET: Duration = Duration::from_millis(8);
/// Recálculos seguidos que tiene que agotar una expresión para apagarla.
/// Uno suelto puede ser un parón de la máquina.
const PATIENCE: u32 = 5;

/// Por qué no se puede usar una expresión.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// En español, para traducirlo al pintarlo.
    reason: &'static str,
    /// Lo que dice la caja `regex`: en inglés, y con la expresión y una
    /// marca donde falla.
    detail: String,
}

const TOO_BIG: &str = mark!("Es demasiado grande: acorta las repeticiones, como {1,500}.");

impl Problem {
    /// Qué le pasa, en el idioma de la interfaz.
    pub fn reason(&self) -> &'static str {
        crate::i18n::tr(self.reason)
    }

    /// El detalle, si lo hay.
    pub fn detail(&self) -> &str {
        &self.detail
    }

    fn new(reason: &'static str) -> Self {
        Self {
            reason,
            detail: String::new(),
        }
    }

    fn of(error: &regex::Error) -> Self {
        let regex::Error::Syntax(detail) = error else {
            return Self::new(TOO_BIG);
        };
        // El motivo va en la última línea; delante, la expresión.
        let last = detail.lines().last().unwrap_or_default();
        let reason = REASONS
            .iter()
            .find(|(text, _)| last.contains(text))
            .map_or(mark!("No está bien escrita."), |(_, reason)| reason);
        Self {
            reason,
            detail: detail.clone(),
        }
    }
}

/// Lo que dice la caja `regex` de los fallos más corrientes, y cómo se
/// cuenta aquí.
const REASONS: [(&str, &str); 14] = [
    ("unclosed group", mark!("Falta cerrar un paréntesis.")),
    ("unopened group", mark!("Sobra un paréntesis de cierre.")),
    (
        "unclosed character class",
        mark!("Falta cerrar un corchete."),
    ),
    (
        "repetition operator missing expression",
        mark!("Un *, un + o un ? no tiene delante nada que repetir."),
    ),
    (
        "repetition count range",
        mark!("En una repetición como {1,3}, el primer número tiene que ser el menor."),
    ),
    ("unclosed counted repetition", BRACES),
    ("repetition quantifier expects", BRACES),
    ("decimal literal", BRACES),
    (
        "class range",
        mark!("En un rango como [a-z], la primera letra tiene que ir antes que la segunda."),
    ),
    (
        "look-around",
        mark!("No se admiten (?=…), (?!…), (?<=…) ni (?<!…)."),
    ),
    (
        "backreferences",
        mark!("No se admiten las referencias a un paréntesis anterior, como \\1."),
    ),
    ("escape sequence", ESCAPE),
    ("hexadecimal", ESCAPE),
    (
        "Unicode",
        mark!("No se admiten las clases de letras de Unicode, como \\p{L}."),
    ),
];
const BRACES: &str = mark!("Una repetición entre llaves tiene que ser como {3}, {3,} o {1,3}.");
const ESCAPE: &str = mark!("Detrás de una barra (\\) hay algo que no se entiende.");

/// Una expresión ya preparada. La comparten todos los que la usan (los
/// terminales, los ficheros que se siguen y Ajustes), así que se prepara
/// una vez y, si se apaga, se apaga para todos.
pub struct Expression {
    regex: Result<Regex, Problem>,
    off: AtomicBool,
}

static KNOWN: LazyLock<Mutex<HashMap<String, Weak<Expression>>>> = LazyLock::new(Mutex::default);

impl Expression {
    /// La de `source`: la que ya haya en uso o una recién preparada.
    pub fn get(source: &str) -> Arc<Self> {
        let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(expression) = known.get(source).and_then(Weak::upgrade) {
            return expression;
        }
        let expression = Arc::new(Self {
            regex: build(source),
            off: AtomicBool::new(false),
        });
        known.retain(|_, other| other.strong_count() > 0);
        known.insert(source.to_string(), Arc::downgrade(&expression));
        expression
    }

    /// Por qué no se puede usar, si no se puede.
    pub fn problem(&self) -> Option<&Problem> {
        self.regex.as_ref().err()
    }

    /// Apagada por lo que tardaba.
    pub fn is_off(&self) -> bool {
        self.off.load(Ordering::Relaxed)
    }

    /// La apaga en todas partes.
    pub(crate) fn turn_off(&self) {
        self.off.store(true, Ordering::Relaxed);
        super::renew();
    }

    /// Se vuelve a probar una apagada.
    pub fn retry(&self) {
        self.off.store(false, Ordering::Relaxed);
        super::renew();
    }

    /// Los tramos de `text` que coinciden, en caracteres y en orden,
    /// mientras quede tiempo en `clock` (se apunta a la regla `rule`).
    pub(super) fn search(
        &self,
        text: &Text,
        rule: usize,
        clock: &mut Clock,
        mut found: impl FnMut(Range<usize>),
    ) {
        let Ok(regex) = &self.regex else { return };
        if self.is_off() {
            return;
        }
        if clock.is_spent() {
            clock.cut = true;
            return;
        }
        // Las posiciones vienen en bytes y en orden: se cuenta sobre la marcha.
        let (mut byte, mut index) = (0, 0);
        let mut chars_to = |to: usize| {
            index += text.0[byte..to].chars().count();
            byte = to;
            index
        };
        let mut matches = 0;
        let mut last = Instant::now();
        for hit in regex.find_iter(&text.0) {
            let now = Instant::now();
            clock.spend(rule, now - last);
            last = now;
            // (Una coincidencia vacía, la de «x*» donde no hay ninguna x,
            // no pinta nada.)
            if !hit.is_empty() {
                let start = chars_to(hit.start());
                found(start..chars_to(hit.end()));
                matches += 1;
                if matches == MAX_MATCHES {
                    return;
                }
            }
            if clock.is_spent() {
                clock.cut = true;
                return;
            }
        }
        // La última búsqueda, la que ya no encuentra nada.
        clock.spend(rule, last.elapsed());
    }
}

/// Prepara una expresión, sin distinguir mayúsculas, como las palabras.
fn build(source: &str) -> Result<Regex, Problem> {
    if source.chars().count() > MAX_CHARS {
        return Err(Problem::new(mark!(
            "Es demasiado larga: caben 500 caracteres."
        )));
    }
    // Primero, lo que ocupa solo con letras inglesas: de las demás, cada
    // byte cuenta por una.
    let plain: String = source
        .chars()
        .flat_map(|c| {
            let (c, times) = if c.is_ascii() {
                (c, 1)
            } else {
                ('\u{7f}', c.len_utf8())
            };
            std::iter::repeat_n(c, times)
        })
        .collect();
    let states = regex::bytes::RegexBuilder::new(&plain)
        .unicode(false)
        .size_limit(STATES_LIMIT)
        .build();
    let limit = match states {
        Ok(_) => SIZE_LIMIT,
        Err(regex::Error::CompiledTooBig(_)) => return Err(Problem::new(TOO_BIG)),
        // Está mal escrita, y lo dirá ahora; o pide una letra concreta por
        // su código, y así no se puede contar.
        Err(_) => UNCOUNTED_LIMIT,
    };
    RegexBuilder::new(source)
        .case_insensitive(true)
        .size_limit(limit)
        .dfa_size_limit(CACHE_LIMIT)
        .build()
        .map_err(|e| Problem::of(&e))
}

/// Una línea, como se le da a las expresiones: sin los espacios del final
/// (en un terminal son celdas vacías, y con ellos «$» no casaría nunca) y
/// sin lo que pase de [`MAX_LINE_CHARS`].
pub(super) struct Text(String);

impl Text {
    pub(super) fn new(line: &[char]) -> Self {
        let end = line.iter().rposition(|c| *c != ' ').map_or(0, |i| i + 1);
        Self(line[..end.min(MAX_LINE_CHARS)].iter().collect())
    }
}

/// El tiempo que tienen las expresiones en un recálculo: una pantalla
/// entera de un terminal, o las líneas nuevas de un fichero que se sigue.
pub struct Clock {
    left: Duration,
    cut: bool,
    /// Lo que ha gastado cada regla.
    spent: [Duration; MAX_RULES],
}

impl Default for Clock {
    fn default() -> Self {
        // (En las pruebas sobra tiempo: un parón de la máquina no puede
        // hacerlas fallar. Las que miran el reloj dicen cuánto quieren.)
        Self::new(if cfg!(test) {
            Duration::from_secs(60)
        } else {
            BUDGET
        })
    }
}

impl Clock {
    pub fn new(budget: Duration) -> Self {
        Self {
            left: budget,
            cut: false,
            spent: [Duration::ZERO; MAX_RULES],
        }
    }

    /// Se ha quedado algo sin buscar por falta de tiempo.
    pub fn is_cut(&self) -> bool {
        self.cut
    }

    /// No queda nada.
    fn is_spent(&self) -> bool {
        self.left.is_zero()
    }

    pub(super) fn spend(&mut self, rule: usize, time: Duration) {
        self.left = self.left.saturating_sub(time);
        if let Some(spent) = self.spent.get_mut(rule) {
            *spent += time;
        }
    }

    /// La regla que más ha gastado.
    fn slowest(&self) -> usize {
        (0..MAX_RULES)
            .max_by_key(|rule| self.spent[*rule])
            .unwrap_or(0)
    }
}

/// Los recálculos seguidos que han agotado su tiempo en una vista (un
/// terminal, un fichero que se sigue) por culpa de la misma expresión.
#[derive(Default)]
pub struct Watch {
    /// Versión de las reglas y número de la que más ha tardado.
    culprit: (u64, usize),
    times: u32,
}

impl Watch {
    /// Apunta cómo ha ido un recálculo. Si la misma expresión lleva varios
    /// seguidos agotándolo, la apaga en todas partes.
    pub fn note(&mut self, rules: &Compiled, clock: &Clock) {
        if !clock.is_spent() {
            self.times = 0;
            return;
        }
        let culprit = (rules.version, clock.slowest());
        if self.culprit != culprit {
            *self = Self { culprit, times: 0 };
        }
        self.times += 1;
        if self.times >= PATIENCE {
            self.times = 0;
            if let Some(expression) = rules.expression(culprit.1) {
                expression.turn_off();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(line: &str) -> Text {
        Text::new(&line.chars().collect::<Vec<char>>())
    }

    /// Lo que coincide en `line`, sin prisa.
    fn hits(source: &str, line: &str) -> Vec<String> {
        let expression = Expression::get(source);
        assert_eq!(expression.problem(), None, "{source}");
        let chars: Vec<char> = line.chars().collect();
        let mut clock = Clock::new(Duration::from_secs(60));
        let mut out = vec![];
        expression.search(&text(line), 0, &mut clock, |range| {
            out.push(chars[range].iter().collect());
        });
        assert!(!clock.is_cut());
        out
    }

    fn reason(source: &str) -> &'static str {
        Expression::get(source).problem().expect(source).reason
    }

    #[test]
    fn matches_come_in_characters_and_in_order() {
        assert_eq!(hits(r"\d+", "a1 ñ22 漢333"), ["1", "22", "333"]);
        // Sin distinguir mayúsculas, también con acentos, salvo que se pida.
        assert_eq!(hits("canción", "CANCIÓN y canción"), ["CANCIÓN", "canción"]);
        assert_eq!(hits("(?-i)Error", "error Error"), ["Error"]);
        // «$» es el final de lo escrito, no el de la fila.
        assert_eq!(hits(r"\w+$", "uno dos   "), ["dos"]);
        assert_eq!(hits(r"^\S+", "uno dos"), ["uno"]);
        // Lo vacío no pinta nada.
        assert_eq!(hits("x*", "axxa"), ["xx"]);
        assert!(hits("x*", "nada").is_empty());
        assert!(hits("a", "").is_empty());
        // De una línea larguísima, el principio.
        let long = format!("{}fin", " ".repeat(MAX_LINE_CHARS - 1));
        assert_eq!(hits("f|n", &long), ["f"]);
        assert_eq!(hits(".", &"a".repeat(3000)).len(), MAX_MATCHES);
    }

    #[test]
    fn a_wrong_expression_says_why() {
        for (source, expected) in [
            ("(abc", "Falta cerrar un paréntesis."),
            ("abc)", "Sobra un paréntesis de cierre."),
            ("[a-z", "Falta cerrar un corchete."),
            ("*a", "Un *, un + o un ? no tiene delante nada que repetir."),
            (
                "a{3,1}",
                "En una repetición como {1,3}, el primer número tiene que ser el menor.",
            ),
            ("a{3", BRACES),
            ("a{}", BRACES),
            ("a{,3}", BRACES),
            (
                "[z-a]",
                "En un rango como [a-z], la primera letra tiene que ir antes que la segunda.",
            ),
            ("(?=a)b", "No se admiten (?=…), (?!…), (?<=…) ni (?<!…)."),
            (
                r"(?<!\d)80",
                "No se admiten (?=…), (?!…), (?<=…) ni (?<!…).",
            ),
            (
                r"(a)\1",
                r"No se admiten las referencias a un paréntesis anterior, como \1.",
            ),
            (
                r"\p{L}+",
                r"No se admiten las clases de letras de Unicode, como \p{L}.",
            ),
            (r"\y", ESCAPE),
            (r"a\", ESCAPE),
            (r"\xzz", ESCAPE),
            ("(?z)a", "No está bien escrita."),
        ] {
            assert_eq!(reason(source), expected, "{source}");
            assert!(
                !Expression::get(source)
                    .problem()
                    .unwrap()
                    .detail()
                    .is_empty()
            );
            assert!(hits_nothing(source), "{source}");
        }
    }

    fn hits_nothing(source: &str) -> bool {
        let mut clock = Clock::default();
        let mut any = false;
        Expression::get(source).search(&text("abc 80"), 0, &mut clock, |_| any = true);
        !any && !clock.is_cut()
    }

    #[test]
    fn a_huge_expression_is_refused_before_it_can_be_slow() {
        let long = "a".repeat(MAX_CHARS + 1);
        assert_eq!(reason(&long), "Es demasiado larga: caben 500 caracteres.");
        assert_eq!(MAX_CHARS, 500, "el aviso lo dice con su número");
        assert!(Expression::get(&long[1..]).problem().is_none());
        for source in [
            r"\w{1,500}",
            "(((a{1,10}){1,10}){1,10})b",
            "(?:a?){900}a{900}",
            ".{0,500}b.{0,500}c",
            "(?:漢?){300}a",
            // Con una letra por su código, que no se puede contar igual.
            r"(?:\u{1F600}?){900}a{900}",
        ] {
            assert_eq!(reason(source), TOO_BIG, "{source}");
        }
        // Las de verdad, y las que solo parecen peligrosas, caben.
        for source in [
            "(a|aa)*b",
            "(.*a){20}",
            r"\w{1,64}",
            r"\b[0-9a-f]{128}\b",
            r#""[^"]{0,150}""#,
            r"[\w.+-]+@[\w-]+\.[\w.-]+",
            r"\u{1F600}+",
            "(?:error|fail(?:ed|ure)?|fatal|panic|denied|refused|timed out|unreachable)",
        ] {
            assert_eq!(Expression::get(source).problem(), None, "{source}");
        }
    }

    /// Las expresiones hostiles que caben, sobre una línea de 4000
    /// caracteres: o acaban pronto, o el reloj las corta.
    #[test]
    fn hostile_expressions_do_not_hold_the_window() {
        let lines = ["a".repeat(4000), "ab".repeat(2000), "漢a ".repeat(1400)];
        for source in [
            "(a|aa)*b",
            "(.*a){20}",
            "(.*a){100}",
            "(?:a+){300}b",
            r"(?:\w+\W+){1,10}z",
            // Cada coincidencia mira hasta el final de la línea.
            ".*[^A-Z]|[A-Z]",
            "(?:ab|a|b){100}c",
        ] {
            let expression = Expression::get(source);
            assert_eq!(expression.problem(), None, "{source}");
            for line in &lines {
                // (Lo mejor de tres, y con margen de sobra: la máquina puede
                // ser lenta o estar ocupada.)
                let best = (0..3)
                    .map(|_| {
                        let started = Instant::now();
                        expression.search(&text(line), 0, &mut Clock::new(BUDGET), |_| {});
                        started.elapsed()
                    })
                    .min()
                    .unwrap();
                assert!(best < Duration::from_millis(250), "{source}: {best:?}");
            }
        }
    }

    #[test]
    fn the_clock_cuts_and_says_so() {
        let expression = Expression::get("[ab]");
        let line = text(&"ab".repeat(50));
        // Sin tiempo no se busca nada; con un instante, algo se busca.
        let mut clock = Clock::new(Duration::ZERO);
        expression.search(&line, 3, &mut clock, |_| panic!("no quedaba tiempo"));
        assert!(clock.is_cut() && clock.spent[3].is_zero());
        let mut clock = Clock::new(Duration::from_nanos(1));
        let mut seen = 0;
        expression.search(&line, 3, &mut clock, |_| seen += 1);
        assert!(seen < 100 && clock.is_cut(), "{seen}");
        assert_eq!(clock.slowest(), 3);
    }

    #[test]
    fn the_same_expression_is_prepared_once() {
        let one = Expression::get("compartida: solo de esta prueba");
        let other = Expression::get("compartida: solo de esta prueba");
        assert!(Arc::ptr_eq(&one, &other));
        // Cuando ya nadie la usa, no se guarda.
        drop((one, other));
        let known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        assert!(
            known
                .get("compartida: solo de esta prueba")
                .is_none_or(|weak| weak.strong_count() == 0)
        );
    }
}
