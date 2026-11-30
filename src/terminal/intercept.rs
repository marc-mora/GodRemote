//! Lo que llega de la shell pasa por aquí antes de llegar a vt100.
//!
//! [`Splitter`] trocea el flujo de bytes en texto, secuencias que vt100
//! entiende (y que se le pasan tal cual) y secuencias que GodRemote atiende
//! por su cuenta, que vt100 no llega a ver: hoy el portapapeles (OSC 52) y
//! los enlaces con texto (OSC 8); mañana, por ejemplo, imágenes (DCS de
//! sixel, APC de kitty). Qué se intercepta, y cuánto puede ocupar como
//! mucho, lo dice una tabla [`Claims`].
//!
//! El troceado imita al analizador que usa vt100 (la crate `vte`): los dos
//! tienen que estar de acuerdo en dónde empieza y dónde acaba cada
//! secuencia, o lo que siga a una interceptada saldría mal. En concreto:
//!
//! - Solo ESC saca del texto: no hay introductores de 8 bits (C1).
//! - Una OSC acaba en BEL, en ESC (normalmente `ESC \`), en CAN o en SUB;
//!   los demás controles C0 de dentro se ignoran.
//! - Una DCS acaba en ESC, CAN, SUB o el byte 0x9C; una APC, PM o SOS, en
//!   ESC, CAN o SUB (BEL no la termina).
//! - Una secuencia puede llegar partida entre dos lecturas: se guarda lo
//!   que haya hasta que llegue el resto. Lo mismo un carácter UTF-8 partido
//!   al final del texto, para que cada trozo de texto acabe en un carácter
//!   entero.
//!
//! vt100 no hace nada con las DCS, APC, PM ni SOS, así que no se le pasan
//! nunca: las que no se interceptan, simplemente, se descartan.
//!
//! El paso de tmux (`ESC P tmux; … ESC \`, una DCS con byte final `t`)
//! lleva dentro otras secuencias con cada ESC duplicado: dentro de ella,
//! `ESC ESC` es un ESC de su contenido y no la termina (como en kitty o
//! iTerm2). Lo de dentro se vuelve a trocear con [`PASSTHROUGH`].

use std::borrow::Cow;

/// Secuencias que se interceptan (no llegan a vt100) y el tamaño máximo de
/// su contenido, en bytes. Una que lo supere se descarta entera y se avisa
/// con [`Piece::TooLong`].
pub struct Claims {
    /// OSC, por su número (`b"52"`, `b"8"`…).
    pub osc: &'static [(&'static [u8], usize)],
    /// DCS, por sus bytes intermedios y su byte final (`(b"", b'q')`:
    /// sixel; `(b"$", b'q')` sería DECRQSS).
    pub dcs: &'static [(&'static [u8], u8, usize)],
    /// APC, por su primer byte (`b'G'`: gráficos de kitty).
    pub apc: &'static [(u8, usize)],
}

/// Lo que intercepta el terminal: el portapapeles y los enlaces, y las
/// imágenes (sixel, kitty, iTerm2 y el paso de tmux).
pub const CLAIMS: Claims = Claims {
    osc: &[
        (b"52", super::osc::CLIPBOARD_LIMIT),
        (b"8", super::osc::LINK_LIMIT),
        (b"1337", super::images::ITERM_LIMIT),
    ],
    dcs: &[
        (b"", b'q', super::images::SIXEL_LIMIT),
        (b"", b't', super::images::PASSTHROUGH_LIMIT),
    ],
    apc: &[(b'G', super::images::KITTY_LIMIT)],
};

/// Lo que se atiende dentro del paso de tmux: solo imágenes.
pub const PASSTHROUGH: Claims = Claims {
    osc: &[(b"1337", super::images::ITERM_LIMIT)],
    dcs: &[
        (b"", b'q', super::images::SIXEL_LIMIT),
        (b"", b't', super::images::PASSTHROUGH_LIMIT),
    ],
    apc: &[(b'G', super::images::KITTY_LIMIT)],
};

/// Lo más que ocupa una OSC que no se intercepta (un título, OSC 7, OSC
/// 133…). Una más larga no le sirve a nadie y se descarta, en lugar de
/// dejar que vt100 la vaya guardando sin límite.
pub const PASS_OSC_LIMIT: usize = 64 * 1024;
/// Hasta aquí se espera al `;` que cierra el número de una OSC.
const OSC_NUMBER_LIMIT: usize = 16;
/// Una secuencia ESC o CSI más larga se pasa a vt100 a trozos (vt100 ya
/// la tratará como errónea).
const ESCAPE_LIMIT: usize = 512;
/// Parámetros e intermedios de una DCS.
const DCS_HEADER_LIMIT: usize = 64;

/// Qué secuencia era la que se ha descartado por larga.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// OSC con su número.
    Osc(Vec<u8>),
    /// DCS con su byte final.
    Dcs(u8),
    /// APC con su primer byte.
    Apc(u8),
}

/// Un trozo del flujo, en el orden en que llegó.
#[derive(Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    /// Texto y controles sueltos (CR, LF, BS…), para vt100. Siempre acaba
    /// en un carácter UTF-8 entero.
    Text(Cow<'a, [u8]>),
    /// Una secuencia de escape completa que vt100 entiende (ESC…, CSI…,
    /// OSC que no se interceptan), para pasársela tal cual.
    Pass(Cow<'a, [u8]>),
    /// OSC interceptada: su contenido, sin `ESC ]` ni terminador, y sin los
    /// controles C0 que vt100 habría ignorado.
    Osc(Vec<u8>),
    /// DCS interceptada.
    Dcs {
        /// Parámetros (`0;1;8`).
        params: Vec<u8>,
        /// Bytes intermedios (`$`…).
        intermediates: Vec<u8>,
        final_byte: u8,
        data: Vec<u8>,
    },
    /// APC interceptada: su contenido (desde su primer byte), sin `ESC _`
    /// ni terminador.
    Apc(Vec<u8>),
    /// Una secuencia interceptada que superaba su límite: se ha descartado.
    TooLong(Kind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Data {
    Dcs,
    Apc,
    /// DCS mal formada, PM o SOS: se espera a su final sin guardar nada.
    Ignored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Ground,
    /// Tras ESC; `inter`: ya han llegado bytes intermedios (`ESC ( B`).
    Escape {
        inter: bool,
    },
    Csi,
    /// Dentro de una OSC; `esc`: acaba de llegar un ESC (¿será `ESC \`?).
    Osc {
        esc: bool,
    },
    /// Cabecera de una DCS, hasta su byte final. `ignore`: mal formada.
    DcsHeader {
        ignore: bool,
    },
    /// Contenido de una DCS, APC, PM o SOS, hasta su final.
    Data {
        kind: Data,
        esc: bool,
    },
}

/// Separa lo que va a vt100 de lo que se intercepta. Guarda el estado entre
/// lecturas: una secuencia puede llegar partida en varias.
pub struct Splitter {
    claims: &'static Claims,
    state: State,
    /// Lo que llegó en lecturas anteriores de la secuencia ESC o CSI en
    /// curso; el contenido de la OSC, DCS o APC en curso.
    buf: Vec<u8>,
    /// Dónde empieza, en la lectura actual, lo de la secuencia ESC o CSI en
    /// curso (lo de antes está en `buf`).
    from: Option<usize>,
    /// Límite de la secuencia interceptada en curso (`None`: no se
    /// intercepta). En una OSC se decide al conocer su número.
    claim: Option<usize>,
    /// Ya se sabe si la OSC o APC en curso se intercepta.
    decided: bool,
    /// La secuencia en curso ha superado su límite: se descarta lo que
    /// llegue hasta su final.
    overflow: bool,
    /// Número de la OSC en curso (para avisar si se descarta).
    number: Vec<u8>,
    dcs_params: Vec<u8>,
    dcs_inter: Vec<u8>,
    dcs_final: u8,
    apc_first: u8,
    /// La DCS en curso es el paso de tmux: `ESC ESC` es un ESC de dentro.
    passthrough: bool,
    /// Principio de un carácter UTF-8 partido al final de la última lectura.
    carry: Vec<u8>,
}

impl Default for Splitter {
    fn default() -> Self {
        Self::new(&CLAIMS)
    }
}

/// Longitud de un carácter UTF-8 por su primer byte.
fn utf8_len(lead: u8) -> usize {
    match lead {
        0xF0.. => 4,
        0xE0.. => 3,
        0xC0.. => 2,
        _ => 1,
    }
}

fn is_continuation(byte: u8) -> bool {
    byte & 0xC0 == 0x80
}

/// Bytes del final de `text` que son el principio de un carácter UTF-8 aún
/// sin completar.
fn incomplete_tail(text: &[u8]) -> usize {
    for back in 1..=text.len().min(3) {
        let byte = text[text.len() - back];
        if is_continuation(byte) {
            continue;
        }
        return if byte >= 0xC0 && utf8_len(byte) > back {
            back
        } else {
            0
        };
    }
    0
}

impl Splitter {
    pub fn new(claims: &'static Claims) -> Self {
        Self {
            claims,
            state: State::Ground,
            buf: vec![],
            from: None,
            claim: None,
            decided: false,
            overflow: false,
            number: vec![],
            dcs_params: vec![],
            dcs_inter: vec![],
            dcs_final: 0,
            apc_first: 0,
            passthrough: false,
            carry: vec![],
        }
    }

    /// Olvida lo que hubiera a medias (la conexión se ha cerrado o es otra).
    pub fn reset(&mut self) {
        *self = Self::new(self.claims);
    }

    /// Trocea un bloque de salida. Lo que quede a medias al final se guarda
    /// para la próxima llamada.
    pub fn feed<'a>(&mut self, data: &'a [u8]) -> Vec<Piece<'a>> {
        let mut out = Vec::new();
        let mut i = 0;
        // Un carácter partido en la lectura anterior.
        if !self.carry.is_empty() {
            let need = utf8_len(self.carry[0]) - self.carry.len();
            let got = data
                .iter()
                .take(need)
                .take_while(|b| is_continuation(**b))
                .count();
            self.carry.extend_from_slice(&data[..got]);
            i = got;
            if got < need && got == data.len() {
                return out;
            }
            out.push(Piece::Text(Cow::Owned(std::mem::take(&mut self.carry))));
        }
        // Una secuencia ESC o CSI que sigue de la lectura anterior.
        if matches!(self.state, State::Escape { .. } | State::Csi) {
            self.from = Some(i);
        }
        // Principio del texto en curso.
        let mut text_from = i;
        while i < data.len() {
            let byte = data[i];
            match self.state {
                State::Ground => match data[i..].iter().position(|b| *b == 0x1b) {
                    None => {
                        let keep = incomplete_tail(&data[text_from..]);
                        let end = data.len() - keep;
                        if end > text_from {
                            out.push(Piece::Text(Cow::Borrowed(&data[text_from..end])));
                        }
                        self.carry.extend_from_slice(&data[end..]);
                        return out;
                    }
                    Some(at) => {
                        let esc = i + at;
                        if esc > text_from {
                            out.push(Piece::Text(Cow::Borrowed(&data[text_from..esc])));
                        }
                        self.start_escape(esc);
                        i = esc + 1;
                    }
                },
                State::Escape { inter } => {
                    i += 1;
                    match byte {
                        // CAN y SUB la abortan (vt100 los ejecuta).
                        0x18 | 0x1A => {
                            self.finish_escape(data, i, &mut out);
                            self.state = State::Ground;
                            text_from = i;
                        }
                        // Otra secuencia: la de antes va a vt100 tal cual.
                        0x1b => {
                            self.finish_escape(data, i - 1, &mut out);
                            self.start_escape(i - 1);
                        }
                        0x20..=0x2F => {
                            self.state = State::Escape { inter: true };
                            self.limit_escape(data, i, &mut out);
                        }
                        b'[' if !inter => {
                            self.state = State::Csi;
                            self.limit_escape(data, i, &mut out);
                        }
                        b']' if !inter => self.start_string(State::Osc { esc: false }),
                        b'P' if !inter => {
                            self.start_string(State::DcsHeader { ignore: false });
                            self.dcs_params.clear();
                            self.dcs_inter.clear();
                        }
                        b'_' if !inter => self.start_string(State::Data {
                            kind: Data::Apc,
                            esc: false,
                        }),
                        b'X' | b'^' if !inter => self.start_string(State::Data {
                            kind: Data::Ignored,
                            esc: false,
                        }),
                        0x30..=0x7E => {
                            self.finish_escape(data, i, &mut out);
                            self.state = State::Ground;
                            text_from = i;
                        }
                        // Controles C0, DEL y bytes altos: vt100 sigue en la
                        // secuencia (los controles los ejecuta en su sitio).
                        _ => self.limit_escape(data, i, &mut out),
                    }
                }
                State::Csi => {
                    i += 1;
                    match byte {
                        0x40..=0x7E | 0x18 | 0x1A => {
                            self.finish_escape(data, i, &mut out);
                            self.state = State::Ground;
                            text_from = i;
                        }
                        0x1b => {
                            self.finish_escape(data, i - 1, &mut out);
                            self.start_escape(i - 1);
                        }
                        _ => self.limit_escape(data, i, &mut out),
                    }
                }
                State::Osc { esc: true } => {
                    self.finish_osc(&mut out);
                    self.after_string_esc(byte, &mut i, &mut text_from);
                }
                State::Osc { esc: false } => {
                    i += 1;
                    match byte {
                        0x07 => {
                            self.finish_osc(&mut out);
                            self.state = State::Ground;
                            text_from = i;
                        }
                        0x18 | 0x1A => {
                            self.finish_osc(&mut out);
                            out.push(Piece::Pass(Cow::Borrowed(&data[i - 1..i])));
                            self.state = State::Ground;
                            text_from = i;
                        }
                        0x1b => self.state = State::Osc { esc: true },
                        // Los demás controles, vt100 los ignora dentro de una OSC.
                        0x00..=0x1F => {}
                        _ => self.osc_byte(byte),
                    }
                }
                State::DcsHeader { ignore } => {
                    i += 1;
                    let inter = !self.dcs_inter.is_empty();
                    match byte {
                        0x18 | 0x1A => {
                            out.push(Piece::Pass(Cow::Borrowed(&data[i - 1..i])));
                            self.state = State::Ground;
                            text_from = i;
                        }
                        0x1b => self.start_escape(i - 1),
                        0x20..=0x2F => {
                            if self.dcs_inter.len() < DCS_HEADER_LIMIT {
                                self.dcs_inter.push(byte);
                            }
                        }
                        0x30..=0x3F => {
                            // Como vte: un parámetro tras los intermedios, o un
                            // marcador privado que no va al principio, la
                            // estropean.
                            let late_private =
                                (0x3C..=0x3F).contains(&byte) && !self.dcs_params.is_empty();
                            if self.dcs_params.len() < DCS_HEADER_LIMIT {
                                self.dcs_params.push(byte);
                            }
                            self.state = State::DcsHeader {
                                ignore: ignore || inter || late_private,
                            };
                        }
                        0x40..=0x7E => {
                            self.dcs_final = byte;
                            self.claim = if ignore {
                                None
                            } else {
                                self.claims
                                    .dcs
                                    .iter()
                                    .find(|(inter, last, _)| {
                                        *last == byte && *inter == self.dcs_inter.as_slice()
                                    })
                                    .map(|(_, _, limit)| *limit)
                            };
                            let kind = if ignore { Data::Ignored } else { Data::Dcs };
                            self.passthrough = kind == Data::Dcs
                                && byte == b't'
                                && self.dcs_params.is_empty()
                                && self.dcs_inter.is_empty()
                                && self.claim.is_some();
                            self.state = State::Data { kind, esc: false };
                        }
                        _ => {}
                    }
                }
                State::Data {
                    kind: Data::Dcs,
                    esc: true,
                } if self.passthrough && byte == 0x1b => {
                    // Un ESC duplicado del paso de tmux: es de su contenido.
                    i += 1;
                    self.push_data(0x1b);
                    self.state = State::Data {
                        kind: Data::Dcs,
                        esc: false,
                    };
                }
                State::Data { kind, esc: true } => {
                    self.finish_data(kind, &mut out);
                    self.after_string_esc(byte, &mut i, &mut text_from);
                }
                State::Data { kind, esc: false } => {
                    i += 1;
                    match byte {
                        0x18 | 0x1A => {
                            self.finish_data(kind, &mut out);
                            out.push(Piece::Pass(Cow::Borrowed(&data[i - 1..i])));
                            self.state = State::Ground;
                            text_from = i;
                        }
                        0x1b => self.state = State::Data { kind, esc: true },
                        0x9C if kind == Data::Dcs => {
                            self.finish_data(kind, &mut out);
                            self.state = State::Ground;
                            text_from = i;
                        }
                        _ => self.data_byte(kind, byte),
                    }
                }
            }
        }
        // Se acaba la lectura con una secuencia ESC o CSI a medias: se guarda.
        if let Some(from) = self.from.take() {
            self.buf.extend_from_slice(&data[from..]);
        }
        out
    }

    /// Empieza una secuencia ESC en `at` (de la lectura actual).
    fn start_escape(&mut self, at: usize) {
        self.buf.clear();
        self.from = Some(at);
        self.state = State::Escape { inter: false };
    }

    /// Pasa a vt100 la secuencia ESC o CSI en curso, que acaba justo antes
    /// de `end` en la lectura actual.
    fn finish_escape<'a>(&mut self, data: &'a [u8], end: usize, out: &mut Vec<Piece<'a>>) {
        let from = self.from.take().unwrap_or(end);
        if self.buf.is_empty() {
            out.push(Piece::Pass(Cow::Borrowed(&data[from..end])));
        } else {
            self.buf.extend_from_slice(&data[from..end]);
            out.push(Piece::Pass(Cow::Owned(std::mem::take(&mut self.buf))));
        }
    }

    /// Una secuencia ESC o CSI disparatada de larga (hasta `end`, sin
    /// incluir) se pasa a trozos.
    fn limit_escape<'a>(&mut self, data: &'a [u8], end: usize, out: &mut Vec<Piece<'a>>) {
        let len = self.buf.len() + end - self.from.unwrap_or(end);
        if len >= ESCAPE_LIMIT {
            self.finish_escape(data, end, out);
            self.from = Some(end);
        }
    }

    /// Lo que viene tras el ESC que ha terminado una OSC, DCS o APC: `\` es
    /// el terminador de siempre; otra cosa empieza una secuencia nueva, y el
    /// byte se vuelve a mirar en ella.
    fn after_string_esc(&mut self, byte: u8, i: &mut usize, text_from: &mut usize) {
        if byte == b'\\' {
            self.state = State::Ground;
            *i += 1;
            *text_from = *i;
            return;
        }
        self.buf.clear();
        if *i > 0 {
            // El ESC era el byte anterior, en esta misma lectura.
            self.from = Some(*i - 1);
        } else {
            // Llegó al final de la lectura anterior.
            self.buf.push(0x1b);
            self.from = Some(0);
        }
        self.state = State::Escape { inter: false };
    }

    /// Empieza una OSC, DCS, APC, PM o SOS: lo que se guarda es su contenido.
    fn start_string(&mut self, state: State) {
        self.buf.clear();
        self.from = None;
        self.claim = None;
        self.decided = false;
        self.overflow = false;
        self.number.clear();
        self.state = state;
    }

    /// Un byte del contenido de una OSC.
    fn osc_byte(&mut self, byte: u8) {
        if !self.decided && (byte == b';' || self.buf.len() >= OSC_NUMBER_LIMIT) {
            self.decide_osc();
        }
        if self.overflow {
            return;
        }
        self.buf.push(byte);
        let limit = match (self.decided, self.claim) {
            (false, _) => usize::MAX,
            (true, Some(limit)) => limit,
            (true, None) => PASS_OSC_LIMIT,
        };
        if self.buf.len() > limit {
            self.overflow = true;
            self.buf = vec![];
        }
    }

    /// Ya se sabe el número de la OSC en curso: ¿se intercepta?
    fn decide_osc(&mut self) {
        self.decided = true;
        let end = self
            .buf
            .iter()
            .position(|b| *b == b';')
            .unwrap_or(self.buf.len());
        self.number = self.buf[..end].to_vec();
        self.claim = self
            .claims
            .osc
            .iter()
            .find(|(number, _)| *number == self.number.as_slice())
            .map(|(_, limit)| *limit);
    }

    /// Termina la OSC en curso.
    fn finish_osc(&mut self, out: &mut Vec<Piece<'_>>) {
        if !self.decided {
            self.decide_osc();
        }
        let content = std::mem::take(&mut self.buf);
        match (self.claim, self.overflow) {
            (Some(_), true) => {
                out.push(Piece::TooLong(Kind::Osc(std::mem::take(&mut self.number))))
            }
            (Some(_), false) => out.push(Piece::Osc(content)),
            // Una que no se intercepta y no cabe no le sirve a nadie.
            (None, true) => {}
            // Las demás, a vt100 (siempre terminadas en BEL: para vt100 es
            // lo mismo que ST).
            (None, false) => {
                let mut bytes = Vec::with_capacity(content.len() + 3);
                bytes.extend_from_slice(b"\x1b]");
                bytes.extend_from_slice(&content);
                bytes.push(0x07);
                out.push(Piece::Pass(Cow::Owned(bytes)));
            }
        }
    }

    /// Un byte del contenido de una DCS o APC.
    fn data_byte(&mut self, kind: Data, byte: u8) {
        match kind {
            Data::Ignored => return,
            Data::Apc if !self.decided => {
                self.decided = true;
                self.apc_first = byte;
                self.claim = self
                    .claims
                    .apc
                    .iter()
                    .find(|(first, _)| *first == byte)
                    .map(|(_, limit)| *limit);
            }
            _ => {}
        }
        // Lo mismo que vt100 habría recibido: en una DCS, también los
        // controles C0; en una APC, solo lo imprimible.
        let kept = match kind {
            Data::Dcs => matches!(byte, 0x00..=0x17 | 0x19 | 0x1C..=0x7E),
            _ => matches!(byte, 0x20..=0x7E),
        };
        if kept {
            self.push_data(byte);
        }
    }

    /// Guarda un byte del contenido de la DCS o APC en curso, si se
    /// intercepta y aún cabe.
    fn push_data(&mut self, byte: u8) {
        if self.overflow {
            return;
        }
        let Some(limit) = self.claim else {
            return;
        };
        self.buf.push(byte);
        if self.buf.len() > limit {
            self.overflow = true;
            self.buf = vec![];
        }
    }

    /// Termina la DCS o APC en curso.
    fn finish_data(&mut self, kind: Data, out: &mut Vec<Piece<'_>>) {
        let data = std::mem::take(&mut self.buf);
        if self.claim.is_none() || kind == Data::Ignored {
            return;
        }
        out.push(match (kind, self.overflow) {
            (Data::Dcs, true) => Piece::TooLong(Kind::Dcs(self.dcs_final)),
            (_, true) => Piece::TooLong(Kind::Apc(self.apc_first)),
            (Data::Dcs, false) => Piece::Dcs {
                params: std::mem::take(&mut self.dcs_params),
                intermediates: std::mem::take(&mut self.dcs_inter),
                final_byte: self.dcs_final,
                data,
            },
            (_, false) => Piece::Apc(data),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lo que sale de trocear `data` en lecturas de `chunk` bytes, con el
    /// texto que haya quedado partido entre lecturas juntado.
    fn split(claims: &'static Claims, data: &[u8], chunk: usize) -> Vec<Piece<'static>> {
        let mut splitter = Splitter::new(claims);
        let mut out: Vec<Piece<'static>> = vec![];
        for part in data.chunks(chunk.max(1)) {
            for piece in splitter.feed(part) {
                let owned = match piece {
                    Piece::Text(t) => Piece::Text(Cow::Owned(t.into_owned())),
                    Piece::Pass(p) => Piece::Pass(Cow::Owned(p.into_owned())),
                    Piece::Osc(o) => Piece::Osc(o),
                    Piece::Dcs {
                        params,
                        intermediates,
                        final_byte,
                        data,
                    } => Piece::Dcs {
                        params,
                        intermediates,
                        final_byte,
                        data,
                    },
                    Piece::Apc(a) => Piece::Apc(a),
                    Piece::TooLong(k) => Piece::TooLong(k),
                };
                if let (Some(Piece::Text(last)), Piece::Text(next)) = (out.last_mut(), &owned) {
                    last.to_mut().extend_from_slice(next);
                    continue;
                }
                out.push(owned);
            }
        }
        out
    }

    fn text(t: &str) -> Piece<'static> {
        Piece::Text(Cow::Owned(t.as_bytes().to_vec()))
    }

    fn pass(p: &[u8]) -> Piece<'static> {
        Piece::Pass(Cow::Owned(p.to_vec()))
    }

    const IMAGES: Claims = Claims {
        osc: &[(b"52", 64), (b"8", 32)],
        dcs: &[(b"", b'q', 32)],
        apc: &[(b'G', 32)],
    };

    #[test]
    fn text_and_sequences_come_out_in_order_however_they_are_cut() {
        let data = "hola \x1b[31mrojo\x1b[0m\r\n\x1b]0;título\x07año 日本\
                    \x1b]52;c;aG9sYQ==\x1b\\fin\x1b(B."
            .as_bytes();
        let expected = vec![
            text("hola "),
            pass(b"\x1b[31m"),
            text("rojo"),
            pass(b"\x1b[0m"),
            text("\r\n"),
            pass("\x1b]0;título\x07".as_bytes()),
            text("año 日本"),
            Piece::Osc(b"52;c;aG9sYQ==".to_vec()),
            text("fin"),
            pass(b"\x1b(B"),
            text("."),
        ];
        for chunk in [usize::MAX, 1, 2, 3, 5, 7] {
            assert_eq!(split(&CLAIMS, data, chunk), expected, "trozos de {chunk}");
        }
    }

    #[test]
    fn text_pieces_never_split_a_character() {
        let mut splitter = Splitter::default();
        let bytes = "ñ€😀".as_bytes();
        // Cortado dentro de cada carácter: nada sale hasta que está entero.
        assert!(splitter.feed(&bytes[..1]).is_empty());
        assert_eq!(splitter.feed(&bytes[1..3]), vec![text("ñ")]);
        assert_eq!(splitter.feed(&bytes[3..6]), vec![text("€")]);
        assert!(splitter.feed(&bytes[6..8]).is_empty());
        assert_eq!(splitter.feed(&bytes[8..]), vec![text("😀")]);
        // Un principio que no se completa sale tal cual (vt100 lo cambiará
        // por el carácter de sustitución).
        assert!(splitter.feed(b"\xc3").is_empty());
        assert_eq!(
            splitter.feed(b"a"),
            vec![Piece::Text(Cow::Owned(vec![0xc3])), text("a")]
        );
    }

    #[test]
    fn osc_terminators_follow_vte() {
        // BEL, ST, ESC suelto (que empieza otra secuencia), CAN y SUB.
        let data = b"\x1b]2;a\x07\x1b]2;b\x1b\\\x1b]2;c\x1b[1m\x1b]2;d\x18x\x1b]2;e\x1ay";
        for chunk in [usize::MAX, 1, 3] {
            assert_eq!(
                split(&CLAIMS, data, chunk),
                vec![
                    pass(b"\x1b]2;a\x07"),
                    pass(b"\x1b]2;b\x07"),
                    pass(b"\x1b]2;c\x07"),
                    pass(b"\x1b[1m"),
                    pass(b"\x1b]2;d\x07"),
                    pass(b"\x18"),
                    text("x"),
                    pass(b"\x1b]2;e\x07"),
                    pass(b"\x1a"),
                    text("y"),
                ],
                "trozos de {chunk}"
            );
        }
        // Los controles de dentro se ignoran, como hace vt100 (base64 en
        // varias líneas).
        assert_eq!(
            split(&CLAIMS, b"\x1b]52;c;aG9s\r\nYQ==\x07", 4),
            vec![Piece::Osc(b"52;c;aG9sYQ==".to_vec())]
        );
    }

    #[test]
    fn claimed_sequences_have_a_limit() {
        // Dentro del límite, entera; fuera, se descarta y se avisa.
        let fits = format!("\x1b]52;c;{}\x07ok", "A".repeat(50));
        assert_eq!(
            split(&IMAGES, fits.as_bytes(), 3)[0],
            Piece::Osc(format!("52;c;{}", "A".repeat(50)).into_bytes())
        );
        let big = format!("\x1b]52;c;{}\x07ok", "A".repeat(500));
        assert_eq!(
            split(&IMAGES, big.as_bytes(), 7),
            vec![Piece::TooLong(Kind::Osc(b"52".to_vec())), text("ok")]
        );
        // Una que no se intercepta tiene el suyo, más holgado.
        let title = format!("\x1b]2;{}\x07ok", "t".repeat(PASS_OSC_LIMIT + 1));
        assert_eq!(split(&IMAGES, title.as_bytes(), 4096), vec![text("ok")]);
        // Lo que se guarda de una descartada no crece.
        let mut splitter = Splitter::new(&IMAGES);
        assert!(splitter.feed(b"\x1b]52;c;").is_empty());
        for _ in 0..1000 {
            assert!(splitter.feed(&[b'A'; 1000]).is_empty());
        }
        assert!(splitter.buf.capacity() < 1000);
        assert_eq!(
            splitter.feed(b"\x07"),
            vec![Piece::TooLong(Kind::Osc(b"52".to_vec()))]
        );
    }

    #[test]
    fn dcs_and_apc_are_kept_out_of_vt100() {
        let data = b"a\x1bP0;1q#0;2;0;0;0~-\x1b\\b\x1b_Gf=24;AAAA\x1b\\c\x1bP$qm\x1b\\d\
                     \x1b_Xnada\x07\x1b\\e\x1b^pm\x1b\\f";
        let expected = vec![
            text("a"),
            Piece::Dcs {
                params: b"0;1".to_vec(),
                intermediates: vec![],
                final_byte: b'q',
                data: b"#0;2;0;0;0~-".to_vec(),
            },
            text("b"),
            Piece::Apc(b"Gf=24;AAAA".to_vec()),
            // Las que nadie reclama desaparecen (vt100 no haría nada con
            // ellas): DECRQSS (`$q`), otra APC (que no acaba en BEL) y PM.
            text("cdef"),
        ];
        for chunk in [usize::MAX, 1, 4] {
            assert_eq!(split(&IMAGES, data, chunk), expected, "trozos de {chunk}");
        }
        // Sin nadie que las reclame, ni rastro.
        const NONE: Claims = Claims {
            osc: &[],
            dcs: &[],
            apc: &[],
        };
        assert_eq!(split(&NONE, data, 3), vec![text("abcdef")]);
        // Una DCS mal formada se ignora entera; 0x9C también termina una DCS.
        assert_eq!(
            split(&IMAGES, b"\x1bP1$2qmal\x1b\\x\x1bPqbien\x9cy", 2),
            vec![
                text("x"),
                Piece::Dcs {
                    params: vec![],
                    intermediates: vec![],
                    final_byte: b'q',
                    data: b"bien".to_vec()
                },
                text("y")
            ]
        );
        // Y la que se pasa de su límite se descarta.
        let big = format!("\x1bPq{}\x1b\\z", "~".repeat(100));
        assert_eq!(
            split(&IMAGES, big.as_bytes(), 9),
            vec![Piece::TooLong(Kind::Dcs(b'q')), text("z")]
        );
    }

    #[test]
    fn tmux_passthrough_keeps_its_doubled_escapes() {
        // Lo que manda `chafa --passthrough tmux`: un sixel dentro del paso
        // de tmux, con sus ESC duplicados, y un ST de más al final.
        let data = b"a\x1bPtmux;\x1b\x1bP0;0;0q#0~-\x1b\x1b\\\x1b\\\x1b\\b";
        let expected = vec![
            text("a"),
            Piece::Dcs {
                params: vec![],
                intermediates: vec![],
                final_byte: b't',
                data: b"mux;\x1bP0;0;0q#0~-\x1b\\".to_vec(),
            },
            pass(b"\x1b\\"),
            text("b"),
        ];
        for chunk in [usize::MAX, 1, 2, 3] {
            assert_eq!(split(&CLAIMS, data, chunk), expected, "trozos de {chunk}");
        }
        // Lo de dentro se trocea otra vez, como si llegara solo.
        let Piece::Dcs { data: inner, .. } = &expected[1] else {
            unreachable!()
        };
        assert_eq!(
            split(&PASSTHROUGH, &inner[4..], 1),
            vec![Piece::Dcs {
                params: b"0;0;0".to_vec(),
                intermediates: vec![],
                final_byte: b'q',
                data: b"#0~-".to_vec(),
            }]
        );
        // En una DCS que no es el paso de tmux, ESC ESC la termina.
        assert_eq!(
            split(&CLAIMS, b"\x1bPq#0~\x1b\x1b[1mz", 1),
            vec![
                Piece::Dcs {
                    params: vec![],
                    intermediates: vec![],
                    final_byte: b'q',
                    data: b"#0~".to_vec(),
                },
                pass(b"\x1b"),
                pass(b"\x1b[1m"),
                text("z"),
            ]
        );
    }

    #[test]
    fn escape_sequences_abort_like_in_vte() {
        // CAN aborta una CSI; ESC empieza otra; ESC ESC [ es una CSI.
        for chunk in [usize::MAX, 1, 2] {
            assert_eq!(
                split(&CLAIMS, b"\x1b[3\x18a\x1b[1\x1b[2mb\x1b\x1b[0mc", chunk),
                vec![
                    pass(b"\x1b[3\x18"),
                    text("a"),
                    pass(b"\x1b[1"),
                    pass(b"\x1b[2m"),
                    text("b"),
                    pass(b"\x1b"),
                    pass(b"\x1b[0m"),
                    text("c"),
                ],
                "trozos de {chunk}"
            );
        }
        // Los controles dentro de una CSI siguen en ella, en su sitio.
        assert_eq!(
            split(&CLAIMS, b"\x1b[1\n2Hz", usize::MAX),
            vec![pass(b"\x1b[1\n2H"), text("z")]
        );
        // Una disparatada de larga sale a trozos, sin guardarla entera, y
        // sin perder ni un byte.
        let long = format!("\x1b[{}m.", "1;".repeat(2000));
        for chunk in [100, 7, usize::MAX] {
            let pieces = split(&CLAIMS, long.as_bytes(), chunk);
            assert!(pieces.len() > 2);
            let joined: Vec<u8> = pieces
                .iter()
                .flat_map(|p| match p {
                    Piece::Pass(b) | Piece::Text(b) => b.to_vec(),
                    _ => vec![],
                })
                .collect();
            assert_eq!(joined, long.as_bytes());
        }
    }

    #[test]
    fn reset_forgets_half_sequences() {
        let mut splitter = Splitter::default();
        assert!(splitter.feed(b"\x1b]52;c;aG9s").is_empty());
        splitter.reset();
        assert_eq!(splitter.feed(b"YQ==\x07"), vec![text("YQ==\x07")]);
    }
}
