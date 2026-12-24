//! Cómo se escriben las novedades de una versión. Es Markdown, lo justo para
//! que el fichero también se lea bien en GitHub:
//!
//! ```text
//! # El lema de la versión
//!
//! Uno o dos párrafos de entrada: lo que más se va a notar.
//!
//! ## 💻 Un grupo, con su icono
//!
//! ### Una mejora
//!
//! Una o dos frases que digan qué hace.
//!
//! > Dónde está: el camino por los menús
//! ```
//!
//! - En los textos valen **negrita**, `código` y [enlaces](https://…), y con
//!   `\` delante, un `*`, un `` ` `` o un `[` son solo eso. Lo que se quede sin
//!   cerrar sale tal cual.
//! - Una mejora puede llevar una lista: líneas con `- ` y, con dos espacios
//!   delante, un nivel más. Un grupo de arreglos puede ser solo una lista, sin
//!   mejoras.
//! - `{completa}` al final de un título, de un párrafo o de un punto dice que
//!   eso solo lo lleva la edición completa: la reforzada no lo enseña. En el
//!   título de un grupo vale para el grupo entero.
//!
//! Un párrafo puede ir partido en varias líneas; lo separa una en blanco.

/// Un trozo de texto y cómo se pinta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Style {
    Plain,
    Strong,
    Code,
    /// A una dirección, que siempre es http o https.
    Link(String),
}

/// Un párrafo o un punto de una lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph(Vec<Span>),
    /// `nested` es un punto debajo de otro.
    Bullet {
        nested: bool,
        text: Vec<Span>,
    },
}

/// Una mejora: qué es, qué hace y dónde está.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Improvement {
    pub title: Vec<Span>,
    pub body: Vec<Block>,
    pub place: Option<Vec<Span>>,
}

/// Mejoras de una misma parte de la aplicación.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Group {
    /// Vacío si el título no empieza por uno.
    pub icon: String,
    pub title: Vec<Span>,
    /// Lo que va suelto, antes de la primera mejora.
    pub body: Vec<Block>,
    pub improvements: Vec<Improvement>,
}

impl Group {
    fn is_empty(&self) -> bool {
        self.body.is_empty() && self.improvements.is_empty()
    }
}

/// Las novedades de una versión en un idioma, listas para pintar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notes {
    pub tagline: Vec<Span>,
    pub intro: Vec<Block>,
    pub groups: Vec<Group>,
}

/// Un trozo del fichero, con sus líneas ya juntas.
struct Piece {
    kind: Kind,
    text: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// `#`, `##` o `###`, por su número de almohadillas.
    Heading(usize),
    Paragraph,
    Bullet {
        nested: bool,
    },
    Place,
}

/// La marca de lo que solo lleva la edición completa.
const FULL_ONLY: &str = "{completa}";

/// Lee un fichero de novedades. Sin `full`, deja fuera lo que solo lleva la
/// edición completa, y los grupos que por eso se queden sin nada.
pub(super) fn parse(text: &str, full: bool) -> Notes {
    let mut notes = Notes::default();
    // Se está dentro de algo que no se enseña, abierto por un título de este
    // nivel: hasta otro del mismo o de más arriba.
    let mut hidden: Option<usize> = None;
    for piece in pieces(text) {
        let (text, full_only) = match piece.text.strip_suffix(FULL_ONLY) {
            Some(text) => (text.trim_end(), true),
            None => (piece.text.as_str(), false),
        };
        if let Kind::Heading(level) = piece.kind {
            if hidden.is_some_and(|by| level > by) {
                continue;
            }
            hidden = (full_only && !full).then_some(level);
        }
        if hidden.is_some() || (full_only && !full) {
            continue;
        }
        match piece.kind {
            Kind::Heading(1) => notes.tagline = spans(text),
            Kind::Heading(2) => {
                let (icon, title) = split_icon(text);
                notes.groups.push(Group {
                    icon: icon.to_string(),
                    title: spans(title),
                    ..Group::default()
                });
            }
            Kind::Heading(_) => match notes.groups.last_mut() {
                Some(group) => group.improvements.push(Improvement {
                    title: spans(text),
                    ..Improvement::default()
                }),
                // Una mejora sin grupo: al menos, que se lea.
                None => notes.intro.push(Block::Paragraph(spans(text))),
            },
            Kind::Paragraph => notes.body().push(Block::Paragraph(spans(text))),
            Kind::Bullet { nested } => notes.body().push(Block::Bullet {
                nested,
                text: spans(text),
            }),
            Kind::Place => match notes
                .groups
                .last_mut()
                .and_then(|g| g.improvements.last_mut())
            {
                Some(improvement) => improvement.place = Some(spans(text)),
                None => notes.body().push(Block::Paragraph(spans(text))),
            },
        }
    }
    notes.groups.retain(|group| !group.is_empty());
    notes
}

impl Notes {
    /// Adónde va un párrafo: a la última mejora, a su grupo o a la entrada.
    fn body(&mut self) -> &mut Vec<Block> {
        match self.groups.last_mut() {
            Some(group) => match group.improvements.last_mut() {
                Some(improvement) => &mut improvement.body,
                None => &mut group.body,
            },
            None => &mut self.intro,
        }
    }
}

/// Parte el fichero en títulos, párrafos, puntos y «dónde está».
fn pieces(text: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = vec![];
    // El trozo de antes sigue abierto: una línea más es suya.
    let mut open = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            open = false;
            continue;
        }
        let marks = trimmed.bytes().take_while(|b| *b == b'#').count();
        if (1..=3).contains(&marks)
            && let Some(title) = trimmed[marks..].strip_prefix(' ')
        {
            out.push(Piece {
                kind: Kind::Heading(marks),
                text: title.trim().to_string(),
            });
            open = false;
            continue;
        }
        let (kind, rest) = if let Some(rest) = trimmed.strip_prefix("- ") {
            let nested = line.starts_with("  ") || line.starts_with('\t');
            (Some(Kind::Bullet { nested }), rest.trim_start())
        } else if let Some(rest) = trimmed.strip_prefix('>') {
            // (Varias líneas con `>` seguidas son una sola indicación.)
            let more = open && out.last().is_some_and(|p| p.kind == Kind::Place);
            ((!more).then_some(Kind::Place), rest.trim_start())
        } else {
            ((!open).then_some(Kind::Paragraph), trimmed)
        };
        match (kind, out.last_mut()) {
            (None, Some(piece)) => {
                piece.text.push(' ');
                piece.text.push_str(rest);
            }
            (kind, _) => out.push(Piece {
                kind: kind.unwrap_or(Kind::Paragraph),
                text: rest.to_string(),
            }),
        }
        open = true;
    }
    out
}

/// Separa el icono de un título: lo que va hasta el primer espacio, si no
/// tiene ni letras ni cifras.
fn split_icon(title: &str) -> (&str, &str) {
    match title.split_once(' ') {
        Some((icon, rest)) if !icon.chars().any(|c| c.is_alphanumeric() || c.is_ascii()) => {
            (icon, rest.trim_start())
        }
        _ => ("", title),
    }
}

/// El texto de una línea, partido por estilos.
fn spans(text: &str) -> Vec<Span> {
    let mut out: Vec<Span> = vec![];
    let mut plain = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '\\'
            && let Some(escaped) = rest[1..].chars().next()
            && escaped.is_ascii_punctuation()
        {
            plain.push(escaped);
            rest = &rest[1 + escaped.len_utf8()..];
            continue;
        }
        if let Some((span, after)) = styled(rest) {
            if !plain.is_empty() {
                out.push(Span {
                    text: std::mem::take(&mut plain),
                    style: Style::Plain,
                });
            }
            out.push(span);
            rest = after;
            continue;
        }
        plain.push(c);
        rest = &rest[c.len_utf8()..];
    }
    if !plain.is_empty() {
        out.push(Span {
            text: plain,
            style: Style::Plain,
        });
    }
    out
}

/// Si `text` empieza por algo con estilo y bien cerrado, eso y lo que sigue.
fn styled(text: &str) -> Option<(Span, &str)> {
    let between = |open: &str, close: &str| {
        let inside = text.strip_prefix(open)?;
        let end = inside.find(close).filter(|end| *end > 0)?;
        Some((&inside[..end], &inside[end + close.len()..]))
    };
    let span = |text: &str, style| Span {
        text: text.to_string(),
        style,
    };
    if let Some((inside, after)) = between("**", "**")
        && inside.trim() == inside
    {
        return Some((span(inside, Style::Strong), after));
    }
    if let Some((inside, after)) = between("`", "`") {
        return Some((span(inside, Style::Code), after));
    }
    let (label, after) = between("[", "](")?;
    if label.contains(['[', ']']) {
        return None;
    }
    let (url, after) = after.split_once(')')?;
    // Lo demás no se podría abrir: mejor que se vea lo que pone.
    let web = url.starts_with("https://") || url.starts_with("http://");
    (web && !url.contains(char::is_whitespace))
        .then(|| (span(label, Style::Link(url.to_string())), after))
}
