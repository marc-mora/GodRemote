//! El protocolo gráfico de kitty: la APC `ESC _ G clave=valor,… ; datos ESC \`.
//!
//! Aquí se leen las órdenes, se juntan las que llegan en trozos (`m=1`) y
//! se guardan las imágenes transmitidas para mostrarlas después (`a=t` y
//! `a=p`). Lo que se hace con cada orden (mostrarla, borrar, contestar) está
//! en [`super::images`].
//!
//! Solo se admite la transmisión directa (`t=d`, los datos en la propia
//! secuencia): las otras harían leer a GodRemote ficheros o memoria
//! compartida de este equipo a petición del servidor.

use std::collections::VecDeque;
use std::sync::Arc;

use base64::Engine as _;

use super::images::Picture;

/// Lo más que ocupan, ya sin base64, los datos de una transmisión (en uno
/// o en varios trozos).
pub const DATA_LIMIT: usize = 40 * 1024 * 1024;
/// Imágenes transmitidas que se guardan para mostrarlas después.
pub const MAX_STORED: usize = 64;

/// Una orden, con los valores de fábrica en lo que no diga.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// `a`: `t` transmitir, `T` transmitir y mostrar, `p` mostrar, `d`
    /// borrar, `q` consultar…
    pub action: u8,
    /// `q`: 1, no contestar si va bien; 2, tampoco si va mal.
    pub quiet: u8,
    /// `f`: 24 (RGB), 32 (RGBA) o 100 (PNG).
    pub format: u32,
    /// `t`: de dónde salen los datos (`d`: de la propia secuencia).
    pub medium: u8,
    /// `o`: `z` si los datos van comprimidos con zlib.
    pub compression: u8,
    /// `s` y `v`: ancho y alto, en píxeles, de los datos en crudo.
    pub width: u32,
    pub height: u32,
    /// `i`, `I` y `p`: identificador de la imagen, su número y el de la
    /// colocación.
    pub id: u32,
    pub number: u32,
    pub placement: u32,
    /// `m`: quedan trozos.
    pub more: bool,
    /// `x`, `y`, `w`, `h`: la parte de la imagen que se muestra.
    pub source: (u32, u32, u32, u32),
    /// `X`, `Y`: desplazamiento dentro de la primera celda, en píxeles.
    pub offset: (u32, u32),
    /// `c`, `r`: columnas y filas que ocupa.
    pub cells: (u32, u32),
    /// `C=1`: el cursor no se mueve.
    pub keep_cursor: bool,
    /// `U=1`: colocación virtual (para los marcadores Unicode).
    pub virtual_placement: bool,
    /// `z`: orden entre imágenes.
    pub z: i32,
    /// `d`: qué borrar.
    pub delete: u8,
    /// `P`: colocación relativa a otra imagen.
    pub parent: u32,
}

impl Default for Command {
    fn default() -> Self {
        Self {
            action: b't',
            quiet: 0,
            format: 32,
            medium: b'd',
            compression: 0,
            width: 0,
            height: 0,
            id: 0,
            number: 0,
            placement: 0,
            more: false,
            source: (0, 0, 0, 0),
            offset: (0, 0),
            cells: (0, 0),
            keep_cursor: false,
            virtual_placement: false,
            z: 0,
            delete: b'a',
            parent: 0,
        }
    }
}

impl Command {
    /// ¿Lleva datos (una transmisión o una consulta)?
    pub fn carries_data(&self) -> bool {
        matches!(self.action, b't' | b'T' | b'q')
    }
}

/// Lee la parte de control de una orden (`a=T,f=100,…`).
pub fn parse(control: &[u8]) -> Result<Command, String> {
    let mut command = Command::default();
    for pair in control.split(|b| *b == b',') {
        if pair.is_empty() {
            continue;
        }
        let Some((&key, rest)) = pair.split_first() else {
            continue;
        };
        let Some(value) = rest.strip_prefix(b"=") else {
            return Err(format!("EINVAL:malformed key {}", key as char));
        };
        let letter = || match value {
            [byte] if byte.is_ascii_alphanumeric() => Ok(*byte),
            _ => Err(format!("EINVAL:bad value for {}", key as char)),
        };
        let number = || -> Result<i64, String> {
            std::str::from_utf8(value)
                .ok()
                .filter(|v| !v.is_empty() && v.len() <= 11)
                .and_then(|v| v.parse::<i64>().ok())
                .ok_or_else(|| format!("EINVAL:bad value for {}", key as char))
        };
        let unsigned = || -> Result<u32, String> {
            u32::try_from(number()?).map_err(|_| format!("EINVAL:bad value for {}", key as char))
        };
        match key {
            b'a' => command.action = letter()?,
            b'q' => command.quiet = unsigned()?.min(2) as u8,
            b'f' => command.format = unsigned()?,
            b't' => command.medium = letter()?,
            b'o' => command.compression = letter()?,
            b's' => command.width = unsigned()?,
            b'v' => command.height = unsigned()?,
            b'i' => command.id = unsigned()?,
            b'I' => command.number = unsigned()?,
            b'p' => command.placement = unsigned()?,
            b'm' => command.more = unsigned()? == 1,
            b'x' => command.source.0 = unsigned()?,
            b'y' => command.source.1 = unsigned()?,
            b'w' => command.source.2 = unsigned()?,
            b'h' => command.source.3 = unsigned()?,
            b'X' => command.offset.0 = unsigned()?,
            b'Y' => command.offset.1 = unsigned()?,
            b'c' => command.cells.0 = unsigned()?,
            b'r' => command.cells.1 = unsigned()?,
            b'C' => command.keep_cursor = unsigned()? == 1,
            b'U' => command.virtual_placement = unsigned()? == 1,
            b'z' => {
                command.z =
                    i32::try_from(number()?).map_err(|_| "EINVAL:bad value for z".to_string())?
            }
            b'd' => command.delete = letter()?,
            b'P' => command.parent = unsigned()?,
            // Lo demás (tamaño y posición en un fichero, animación,
            // colocaciones relativas…) no hace falta para lo que se admite.
            _ => {}
        }
    }
    Ok(command)
}

/// La respuesta a una orden, si toca: solo cuando trae identificador o
/// número, y según `q`.
pub fn response(command: &Command, result: &Result<(), String>) -> Option<Vec<u8>> {
    if command.id == 0 && command.number == 0 {
        return None;
    }
    let message = match result {
        Ok(()) if command.quiet >= 1 => return None,
        Err(_) if command.quiet >= 2 => return None,
        Ok(()) => "OK",
        Err(error) => error.as_str(),
    };
    let mut keys = vec![];
    if command.id != 0 {
        keys.push(format!("i={}", command.id));
    }
    if command.number != 0 {
        keys.push(format!("I={}", command.number));
    }
    if command.placement != 0 {
        keys.push(format!("p={}", command.placement));
    }
    // Un mensaje de error no puede cerrar la secuencia.
    let message: String = message
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    Some(format!("\x1b_G{};{message}\x1b\\", keys.join(",")).into_bytes())
}

/// Una transmisión en trozos a medias.
#[derive(Debug)]
struct Pending {
    command: Command,
    /// Lo que va llegando, ya sin base64.
    data: Vec<u8>,
    /// Lo que quedó sin decodificar del último trozo (menos de 4 letras).
    carry: Vec<u8>,
    error: Option<String>,
}

/// Lo que sale de un trozo.
#[derive(Debug)]
pub enum Step {
    /// Faltan trozos.
    More,
    /// Una orden completa, con sus datos ya sin base64.
    Ready(Command, Vec<u8>),
    /// Mal formada (o los datos no caben): se contesta con el error.
    Failed(Command, String),
}

/// Una imagen transmitida que se guarda para mostrarla después.
#[derive(Clone)]
pub struct Stored {
    pub id: u32,
    pub number: u32,
    pub picture: Arc<Picture>,
}

/// Lo que se recuerda del protocolo de kitty en un terminal.
#[derive(Default)]
pub struct Kitty {
    pending: Option<Pending>,
    /// De la más antigua a la más reciente.
    stored: VecDeque<Stored>,
    /// Para los identificadores que se asignan a las imágenes con número.
    next_id: u32,
}

/// Base64 sin exigir el relleno ni que los bits que sobran sean cero (chafa
/// manda cada trozo con su relleno y esos bits sin limpiar).
fn engine() -> base64::engine::GeneralPurpose {
    base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent)
            .with_decode_allow_trailing_bits(true),
    )
}

impl Pending {
    /// Añade un trozo de base64: se decodifica lo que forme grupos de
    /// cuatro letras y el resto espera al siguiente.
    fn push(&mut self, base64: &[u8], last: bool) {
        if self.error.is_some() {
            return;
        }
        let mut text = std::mem::take(&mut self.carry);
        text.extend(base64.iter().filter(|b| !b.is_ascii_whitespace()));
        let whole = if last { text.len() } else { text.len() / 4 * 4 };
        self.carry = text[whole..].to_vec();
        let text = &text[..whole];
        if text.is_empty() {
            return;
        }
        if self.data.len() + text.len() / 4 * 3 > DATA_LIMIT {
            self.error = Some("EFBIG:image data is too large".into());
            self.data = vec![];
            return;
        }
        if let Err(e) = engine().decode_vec(text, &mut self.data) {
            self.error = Some(format!("EINVAL:bad base64 data: {e}"));
            self.data = vec![];
        }
    }
}

impl Kitty {
    /// Atiende una APC de kitty (sin la `G` del principio).
    pub fn feed(&mut self, apc: &[u8]) -> Step {
        let (control, payload) = match apc.iter().position(|b| *b == b';') {
            Some(at) => (&apc[..at], &apc[at + 1..]),
            None => (apc, &[][..]),
        };
        let parsed = parse(control);
        // Un trozo de una transmisión en curso: solo dice si quedan más.
        if let Some(mut pending) = self.pending.take() {
            let (more, quiet) = match &parsed {
                Ok(c) => (c.more, control.contains(&b'q').then_some(c.quiet)),
                Err(_) => (false, None),
            };
            if let Some(quiet) = quiet {
                pending.command.quiet = quiet;
            }
            if let Err(e) = parsed {
                pending.error.get_or_insert(e);
            }
            pending.push(payload, !more);
            if more {
                // (Con error, también: se espera al último trozo, sin
                // guardar nada, para contestar entonces.)
                self.pending = Some(pending);
                return Step::More;
            }
            pending.command.more = false;
            return match pending.error {
                Some(e) => Step::Failed(pending.command, e),
                None => Step::Ready(pending.command, pending.data),
            };
        }
        let command = match parsed {
            Ok(c) => c,
            Err(e) => return Step::Failed(Command::default(), e),
        };
        if !command.carries_data() {
            return Step::Ready(command, vec![]);
        }
        let mut pending = Pending {
            command,
            data: vec![],
            carry: vec![],
            error: None,
        };
        if pending.command.medium != b'd' {
            // Nada de leer ficheros ni memoria de este equipo; lo que venga
            // en los datos (una ruta) ni se mira.
            pending.error = Some(
                "EPERM:only direct transmission (t=d) is allowed; files and shared memory are \
                 refused"
                    .into(),
            );
        } else {
            pending.push(payload, !pending.command.more);
        }
        if pending.command.more {
            self.pending = Some(pending);
            return Step::More;
        }
        match pending.error {
            Some(e) => Step::Failed(pending.command, e),
            None => Step::Ready(pending.command, pending.data),
        }
    }

    /// Una transmisión a medias que se ha pasado de su límite: se olvida y
    /// se devuelve su orden, para contestar.
    pub fn abort(&mut self) -> Option<Command> {
        self.pending.take().map(|p| p.command)
    }

    /// Hay una transmisión a medias.
    #[cfg(test)]
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Un identificador libre para una imagen que solo trae número.
    pub fn free_id(&mut self) -> u32 {
        loop {
            self.next_id = self.next_id.wrapping_add(1).max(1 << 30);
            if !self.stored.iter().any(|s| s.id == self.next_id) {
                return self.next_id;
            }
        }
    }

    /// Guarda una imagen; la que tuviera el mismo identificador se
    /// sustituye. Devuelve las que se han soltado (la sustituida o, si no
    /// caben, las más antiguas).
    pub fn store(&mut self, image: Stored) -> Vec<Stored> {
        let mut gone = vec![];
        if let Some(at) = self.stored.iter().position(|s| s.id == image.id)
            && let Some(old) = self.stored.remove(at)
        {
            gone.push(old);
        }
        self.stored.push_back(image);
        while self.stored.len() > MAX_STORED {
            gone.extend(self.stored.pop_front());
        }
        gone
    }

    /// La imagen con ese identificador o, si no lo hay, la más reciente con
    /// ese número.
    pub fn find(&self, id: u32, number: u32) -> Option<&Stored> {
        if id != 0 {
            self.stored.iter().find(|s| s.id == id)
        } else if number != 0 {
            self.stored.iter().rev().find(|s| s.number == number)
        } else {
            None
        }
    }

    /// Quita las imágenes que cumplan `which`.
    pub fn remove(&mut self, which: impl Fn(&Stored) -> bool) -> Vec<Stored> {
        let mut gone = vec![];
        self.stored.retain(|s| {
            if which(s) {
                gone.push(s.clone());
                false
            } else {
                true
            }
        });
        gone
    }

    /// Las imágenes guardadas, de la más antigua a la más reciente.
    pub fn stored(&self) -> impl Iterator<Item = &Stored> {
        self.stored.iter()
    }

    /// Suelta la más antigua de las que cumplan `which` (para hacer sitio).
    pub fn drop_oldest(&mut self, which: impl Fn(&Stored) -> bool) -> bool {
        match self.stored.iter().position(which) {
            Some(at) => self.stored.remove(at).is_some(),
            None => false,
        }
    }

    /// Todo de nuevo (`ESC c`).
    pub fn clear(&mut self) {
        *self = Self {
            next_id: self.next_id,
            ..Self::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(data: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(data)
    }

    #[test]
    fn commands_are_parsed_with_their_defaults() {
        let c = parse(b"a=T,f=100,i=31,q=2,c=10,r=5,C=1,z=-3,X=4").unwrap();
        assert_eq!(
            (
                c.action,
                c.format,
                c.id,
                c.quiet,
                c.cells,
                c.keep_cursor,
                c.z
            ),
            (b'T', 100, 31, 2, (10, 5), true, -3)
        );
        assert_eq!(c.offset, (4, 0));
        let c = parse(b"").unwrap();
        assert_eq!(
            (c.action, c.format, c.medium, c.delete),
            (b't', 32, b'd', b'a')
        );
        // Claves desconocidas se ignoran; valores malos, no.
        assert!(parse(b"a=t,Z=9,k=1").is_ok());
        for bad in [
            &b"i=-1"[..],
            b"i=x",
            b"a=tt",
            b"i",
            b"i=99999999999999",
            b"z=3000000000",
        ] {
            assert!(parse(bad).is_err(), "{:?}", String::from_utf8_lossy(bad));
        }
    }

    #[test]
    fn responses_follow_q_and_need_an_id() {
        let mut c = parse(b"i=7,p=2").unwrap();
        assert_eq!(
            response(&c, &Ok(())).unwrap(),
            b"\x1b_Gi=7,p=2;OK\x1b\\".to_vec()
        );
        assert_eq!(
            response(&c, &Err("ENOENT:no such image\x1b\\x".into())).unwrap(),
            b"\x1b_Gi=7,p=2;ENOENT:no such image\\x\x1b\\".to_vec()
        );
        c.quiet = 1;
        assert!(response(&c, &Ok(())).is_none());
        assert!(response(&c, &Err("E".into())).is_some());
        c.quiet = 2;
        assert!(response(&c, &Err("E".into())).is_none());
        // Sin identificador ni número, nunca se contesta.
        assert!(response(&Command::default(), &Err("E".into())).is_none());
        let n = parse(b"I=5").unwrap();
        assert_eq!(
            response(&n, &Ok(())).unwrap(),
            b"\x1b_GI=5;OK\x1b\\".to_vec()
        );
    }

    #[test]
    fn chunks_are_joined() {
        let data: Vec<u8> = (0..=255u8).cycle().take(3000).collect();
        let text = b64(&data);
        let mut kitty = Kitty::default();
        // El primer trozo lleva la orden; los demás, solo `m`. Trozos que no
        // son múltiplos de cuatro también se aceptan.
        let parts: Vec<&[u8]> = text.as_bytes().chunks(1001).collect();
        let first = [&b"a=T,f=24,s=10,v=100,i=3,m=1;"[..], parts[0]].concat();
        assert!(matches!(kitty.feed(&first), Step::More));
        for part in &parts[1..parts.len() - 1] {
            assert!(matches!(kitty.feed(&[b"m=1;", *part].concat()), Step::More));
        }
        let last = [&b"m=0;"[..], parts[parts.len() - 1]].concat();
        match kitty.feed(&last) {
            Step::Ready(c, got) => {
                assert_eq!((c.action, c.id, c.width), (b'T', 3, 10));
                assert_eq!(got, data);
            }
            other => panic!("{other:?}"),
        }
        assert!(!kitty.is_pending());
        // Una orden sin datos (mostrar, borrar) sale entera.
        assert!(
            matches!(kitty.feed(b"a=p,i=3"), Step::Ready(c, d) if c.action == b'p' && d.is_empty())
        );
    }

    #[test]
    fn files_and_shared_memory_are_refused() {
        let mut kitty = Kitty::default();
        for medium in ["f", "t", "s"] {
            let path = b64(b"/etc/passwd");
            let apc = format!("a=T,t={medium},i=9;{path}");
            match kitty.feed(apc.as_bytes()) {
                Step::Failed(c, e) => {
                    assert_eq!(c.id, 9);
                    assert!(e.starts_with("EPERM"), "{e}");
                }
                other => panic!("{other:?}"),
            }
        }
        // También en trozos: se espera al último y se contesta el error.
        assert!(matches!(kitty.feed(b"a=t,t=f,i=4,m=1;AAAA"), Step::More));
        assert!(matches!(kitty.feed(b"m=0;AAAA"), Step::Failed(c, _) if c.id == 4));
    }

    #[test]
    fn bad_and_huge_data_fail() {
        let mut kitty = Kitty::default();
        assert!(
            matches!(kitty.feed(b"a=T,i=1;!!!!"), Step::Failed(_, e) if e.starts_with("EINVAL"))
        );
        // Más de lo que cabe, en trozos: no se guarda nada y falla al final.
        assert!(matches!(kitty.feed(b"a=T,i=2,m=1;"), Step::More));
        let chunk = [&b"m=1;"[..], &b"A".repeat(4 * 1024 * 1024)].concat();
        for _ in 0..16 {
            assert!(matches!(kitty.feed(&chunk), Step::More));
        }
        assert!(kitty.pending.as_ref().unwrap().data.capacity() < DATA_LIMIT / 2);
        assert!(
            matches!(kitty.feed(b"m=0;"), Step::Failed(c, e) if c.id == 2 && e.starts_with("EFBIG"))
        );
    }
}
