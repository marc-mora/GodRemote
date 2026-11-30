//! Imágenes en el terminal: sixel, el protocolo gráfico de kitty y el de
//! iTerm2 (véanse [`super::sixel`], [`super::kitty`] y [`super::iterm`]).
//!
//! Las secuencias llegan troceadas por [`super::intercept`] y se atienden en
//! [`TerminalView::feed_screen`]. Cada imagen que se muestra es una
//! [`Placement`]: una [`Picture`] (los píxeles, compartidos, y su textura)
//! anclada a la celda donde estaba el cursor, en filas absolutas (véase
//! [`super::cells`]), con el tamaño en celdas que le tocaba con la letra de
//! ese momento. Así se desplaza con el texto y con el historial, y al
//! cambiar el tamaño de letra conserva sus celdas.
//!
//! - vt100 no sabe nada de las imágenes: tras cada una se le dan los saltos
//!   de línea y los movimientos que haría xterm (sixel: a la línea de debajo,
//!   columna 0; con `CSI ? 8452 h`, a su derecha) o kitty e iTerm2 (a la
//!   derecha de su última fila).
//! - Se pintan por debajo del texto: lo que se escriba encima se ve encima,
//!   y la imagen sigue mientras no se borre toda su zona visible (`CSI J`,
//!   `CSI K`, `clear`…). Desaparece también al caerse del historial, con
//!   «Limpiar historial», con `ESC c` y al salir de la pantalla alternativa
//!   (que tiene las suyas). Una imagen opaca nueva que tapa del todo a otra
//!   la sustituye (sixel e iTerm2; así no se amontonan los fotogramas de un
//!   vídeo).
//! - Los ficheros de imagen (PNG, JPEG, GIF…) y los datos de kitty se
//!   decodifican fuera del hilo de la interfaz; el tamaño se sabe antes, por
//!   la cabecera, para mover el cursor en su sitio. Un sixel se decodifica al
//!   llegar: su tamaño es lo que pinta.
//! - Todo está acotado antes de reservar memoria (la salida del servidor es
//!   hostil): el tamaño de cada secuencia, el de cada imagen (lo que dice su
//!   cabecera, antes de decodificar), la descompresión, el número de
//!   imágenes y la memoria de todas las de un terminal (se sueltan las más
//!   antiguas).

use std::borrow::Cow;
use std::collections::VecDeque;
use std::io::{Cursor, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use egui::{Color32, Pos2, Rect, Stroke, Vec2, pos2};
use image::{ImageFormat, RgbaImage};

use super::TerminalView;
use super::cells::{Erased, Scrolled, View};
use super::intercept::{self, Kind, Piece, Splitter};
use super::iterm;
use super::kitty::{self, Command, Step, Stored};
use super::sixel;
use crate::i18n::tr;
use crate::trf;

/// Lo más que ocupa una secuencia de sixel.
pub const SIXEL_LIMIT: usize = 16 * 1024 * 1024;
/// Una APC de kitty (un trozo, o la transmisión entera de una vez).
pub const KITTY_LIMIT: usize = 48 * 1024 * 1024;
/// Una OSC 1337 de iTerm2 (el fichero en base64).
pub const ITERM_LIMIT: usize = 32 * 1024 * 1024;
/// El paso de tmux (`ESC P tmux; … ESC \`), con su contenido dentro.
pub const PASSTHROUGH_LIMIT: usize = 48 * 1024 * 1024;

/// Lado máximo de lo que se guarda de una imagen, en píxeles.
pub const MAX_SIDE: u32 = 4096;
/// Píxeles que se guardan como mucho de una imagen (32 MiB en RGBA). Una
/// mayor se reduce al decodificarla.
pub const MAX_PIXELS: u64 = 4096 * 2048;
/// Lo más grande que se llega a decodificar (por lo que diga la cabecera).
pub const DECODE_SIDE: u32 = 8192;
pub const DECODE_PIXELS: u64 = 4096 * 4096;
/// Memoria que puede pedir el decodificador para una imagen.
const DECODE_ALLOC: u64 = 96 * 1024 * 1024;
/// Lo más que se descomprime de unos datos de kitty con `o=z`.
const INFLATE_LIMIT: usize = 64 * 1024 * 1024;
/// Lo que se descomprime para leer solo la cabecera.
const PROBE_LIMIT: usize = 1024 * 1024;
/// Memoria de todas las imágenes de un terminal (más su copia en la
/// tarjeta gráfica). Pasada, se sueltan las más antiguas.
pub const BUDGET: usize = 64 * 1024 * 1024;
/// Imágenes que se muestran a la vez en un terminal.
pub const MAX_PLACEMENTS: usize = 256;
/// Lo más que ocupa una imagen en celdas (lo más grande que puede ser un
/// terminal): unas cabeceras disparatadas no mueven el cursor sin fin.
const MAX_CELLS: (f32, f32) = (500.0, 300.0);
/// Decodificaciones a la vez (entre todos los terminales) y en cola (en
/// cada uno: cuántas y cuántos datos).
const MAX_RUNNING: usize = 2;
const MAX_QUEUED: usize = 64;
const QUEUE_BYTES: usize = 96 * 1024 * 1024;
/// Hasta aquí una imagen se decodifica en el momento.
const INLINE_PIXELS: u64 = 512 * 512;
const INLINE_BYTES: usize = 1024 * 1024;
/// Un mismo aviso no se repite antes de esto.
const NOTICE_EVERY: Duration = Duration::from_secs(10);
/// Tamaño de una celda, en píxeles, mientras no se sepa el de verdad.
const DEFAULT_CELL: (f32, f32) = (9.0, 18.0);

/// Formatos de fichero que se muestran (PNG, JPEG, GIF, BMP, WebP y TIFF;
/// el TIFF es el que manda `chafa -f iterm`).
const FORMATS: [ImageFormat; 6] = [
    ImageFormat::Png,
    ImageFormat::Jpeg,
    ImageFormat::Gif,
    ImageFormat::Bmp,
    ImageFormat::WebP,
    ImageFormat::Tiff,
];

const SIXEL_LIMITS: sixel::Limits = sixel::Limits {
    side: MAX_SIDE,
    pixels: MAX_PIXELS,
};

static ENABLED: AtomicBool = AtomicBool::new(true);
/// Tamaño de la celda del último terminal que se ha pintado, en
/// centésimas de píxel (ancho en los 32 bits altos): lo que se cuenta al
/// otro lado del pseudoterminal.
static LAST_CELL: AtomicU64 = AtomicU64::new(0);
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// Muestra o no las imágenes en todos los terminales (ajuste de la
/// aplicación). Sin ellas, las secuencias se descartan y el terminal no
/// anuncia sixel.
pub fn set_images(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

fn last_cell() -> Option<(f32, f32)> {
    let packed = LAST_CELL.load(Ordering::Relaxed);
    let (w, h) = (
        (packed >> 32) as f32 / 100.0,
        (packed & 0xFFFF_FFFF) as f32 / 100.0,
    );
    (w >= 1.0 && h >= 1.0).then_some((w, h))
}

/// Tamaño en píxeles de un terminal de `cols` × `rows` con la letra que se
/// está usando (lo que se cuenta al pseudoterminal local y al servidor
/// SSH, para que programas como chafa o tmux sepan qué tamaño tienen las
/// imágenes). `(0, 0)` si aún no se sabe.
pub fn pixel_size(cols: u16, rows: u16) -> (u32, u32) {
    match last_cell() {
        Some((w, h)) => (
            (cols as f32 * w).round().min(u16::MAX as f32) as u32,
            (rows as f32 * h).round().min(u16::MAX as f32) as u32,
        ),
        None => (0, 0),
    }
}

/// Lo que necesitan las respuestas del terminal: si se muestran imágenes y
/// el tamaño de la celda, en píxeles.
#[derive(Debug, Clone, Copy)]
pub(super) struct Graphics {
    pub enabled: bool,
    pub cell: (f32, f32),
}

impl Default for Graphics {
    fn default() -> Self {
        Self {
            enabled: true,
            cell: DEFAULT_CELL,
        }
    }
}

/// Las preguntas sobre imágenes y tamaños: `CSI 14 t` (el área de texto en
/// píxeles), `CSI 16 t` (la celda), `CSI 18 t` (filas y columnas) y
/// XTSMGRAPHICS (`CSI ? Pi ; Pa ; Pv S`: registros de color y tamaño
/// máximo de un sixel).
pub(super) fn report(
    graphics: &Graphics,
    screen: &vt100::Screen,
    intermediate: Option<u8>,
    params: &[&[u16]],
    c: char,
) -> Option<Vec<u8>> {
    let param = |i: usize| params.get(i).and_then(|p| p.first()).copied();
    let (rows, cols) = screen.size();
    let (rows, cols) = (rows.get() as u32, cols.get() as u32);
    let cw = graphics.cell.0.round().max(1.0) as u32;
    let ch = graphics.cell.1.round().max(1.0) as u32;
    let text = match (intermediate, c) {
        (None, 't') => match param(0)? {
            14 => format!("\x1b[4;{};{}t", rows * ch, cols * cw),
            16 => format!("\x1b[6;{ch};{cw}t"),
            18 => format!("\x1b[8;{rows};{cols}t"),
            _ => return None,
        },
        (Some(b'?'), 'S') => {
            let item = param(0)?;
            let action = param(1).unwrap_or(1);
            if !graphics.enabled {
                return Some(format!("\x1b[?{item};3;0S").into_bytes());
            }
            let geometry = ((cols * cw).min(MAX_SIDE), (rows * ch).min(MAX_SIDE));
            match (item, action) {
                (1, 1..=4) => format!("\x1b[?1;0;{}S", sixel::REGISTERS),
                (2, 1..=3) => format!("\x1b[?2;0;{};{}S", geometry.0, geometry.1),
                (2, 4) => format!("\x1b[?2;0;{MAX_SIDE};{MAX_SIDE}S"),
                (1 | 2, _) => format!("\x1b[?{item};2;0S"),
                // ReGIS y lo demás, no.
                _ => format!("\x1b[?{item};1;0S"),
            }
        }
        _ => return None,
    };
    Some(text.into_bytes())
}

/// Tamaño que se guarda de una imagen de `width` × `height`: la misma, o
/// reducida a los límites y, si se sabe cuánto se va a ver (`shown`, en
/// píxeles), a no más del doble de eso (de sobra aunque se agrande la
/// letra; una foto de 12 megapíxeles en un rincón del terminal no ocupa 48
/// MiB).
pub fn stored_size(width: u32, height: u32, shown: Option<(f32, f32)>) -> (u32, u32) {
    let (w, h) = (width.max(1) as f64, height.max(1) as f64);
    let mut scale = (MAX_SIDE as f64 / w.max(h))
        .min((MAX_PIXELS as f64 / (w * h)).sqrt())
        .min(1.0);
    if let Some((sw, sh)) = shown
        && sw > 0.0
        && sh > 0.0
    {
        scale = scale.min((2.0 * sw as f64 / w).max(2.0 * sh as f64 / h));
    }
    if scale >= 1.0 {
        return (width.max(1), height.max(1));
    }
    (
        (w * scale).floor().max(1.0) as u32,
        (h * scale).floor().max(1.0) as u32,
    )
}

/// Los píxeles de una imagen, compartidos por sus colocaciones (y por el
/// almacén de kitty), y su textura.
pub struct Picture {
    /// Tamaño de la imagen original, en píxeles (con él se reparten las
    /// celdas, aunque se guarde reducida).
    pub width: u32,
    pub height: u32,
    /// Tamaño de lo que se guarda (véase [`stored_size`]).
    stored: (u32, u32),
    /// La imagen (reducida si era muy grande) o por qué no se ha podido
    /// decodificar. Vacío mientras se decodifica.
    pixels: OnceLock<Result<RgbaImage, String>>,
    /// Se sube a la tarjeta gráfica una vez, al pintarla por primera vez, y
    /// se libera al soltar la imagen.
    texture: OnceLock<egui::TextureHandle>,
}

impl Picture {
    fn decoded(image: RgbaImage) -> Arc<Self> {
        let picture = Self::pending(image.width(), image.height(), None);
        let _ = picture.pixels.set(Ok(image));
        picture
    }

    /// Una imagen por decodificar; `shown`, lo que se va a ver de ella en
    /// píxeles, si se sabe.
    fn pending(width: u32, height: u32, shown: Option<(f32, f32)>) -> Arc<Self> {
        Arc::new(Self {
            width: width.max(1),
            height: height.max(1),
            stored: stored_size(width, height, shown),
            pixels: OnceLock::new(),
            texture: OnceLock::new(),
        })
    }

    /// Lo que ocupa (u ocupará) en memoria.
    pub fn bytes(&self) -> usize {
        self.stored.0 as usize * self.stored.1 as usize * 4
    }

    /// Los píxeles, si ya están.
    pub fn pixels(&self) -> Option<&RgbaImage> {
        self.pixels.get()?.as_ref().ok()
    }

    fn failed(&self) -> Option<&str> {
        self.pixels.get()?.as_ref().err().map(String::as_str)
    }

    fn is_pending(&self) -> bool {
        self.pixels.get().is_none()
    }

    fn texture(&self, ctx: &egui::Context) -> Option<egui::TextureId> {
        let pixels = self.pixels()?;
        let texture = self.texture.get_or_init(|| {
            // Lo que no quepa en una textura de esta tarjeta, se reduce.
            let max = ctx.input(|i| i.max_texture_side).max(64) as u32;
            let (w, h) = pixels.dimensions();
            let image = if w > max || h > max {
                let scale = max as f32 / w.max(h) as f32;
                Cow::Owned(image::imageops::resize(
                    pixels,
                    ((w as f32 * scale) as u32).max(1),
                    ((h as f32 * scale) as u32).max(1),
                    image::imageops::FilterType::Triangle,
                ))
            } else {
                Cow::Borrowed(pixels)
            };
            let size = [image.width() as usize, image.height() as usize];
            let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
            ctx.load_texture("terminal-image", color, egui::TextureOptions::LINEAR)
        });
        Some(texture.id())
    }
}

/// De dónde salen los píxeles de una imagen que se decodifica aparte.
pub(super) enum Source {
    /// RGB o RGBA en crudo (kitty, `f=24` y `f=32`).
    Raw {
        data: Vec<u8>,
        channels: usize,
        compressed: bool,
    },
    /// Un fichero de imagen (PNG, JPEG…).
    Encoded {
        data: Vec<u8>,
        format: ImageFormat,
        compressed: bool,
    },
}

impl Source {
    fn len(&self) -> usize {
        match self {
            Source::Raw { data, .. } | Source::Encoded { data, .. } => data.len(),
        }
    }
}

struct Job {
    picture: Arc<Picture>,
    source: Source,
}

fn limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(DECODE_SIDE);
    limits.max_image_height = Some(DECODE_SIDE);
    limits.max_alloc = Some(DECODE_ALLOC);
    limits
}

/// Descomprime (zlib) como mucho `limit` bytes. Con `truncate`, lo que pase
/// de ahí se ignora; si no, es un error.
fn inflate(data: &[u8], limit: usize, truncate: bool) -> Result<Vec<u8>, String> {
    let mut out = vec![];
    let mut decoder = flate2::read::ZlibDecoder::new(data).take(limit as u64 + 1);
    match decoder.read_to_end(&mut out) {
        Ok(_) => {}
        // Una cabecera puede salir de un trozo que no está entero.
        Err(_) if truncate && !out.is_empty() => {}
        Err(e) => return Err(format!("zlib: {e}")),
    }
    if out.len() > limit {
        if !truncate {
            return Err("decompressed data is too large".into());
        }
        out.truncate(limit);
    }
    Ok(out)
}

/// El formato y el tamaño de un fichero de imagen, por su cabecera, sin
/// decodificarlo.
pub(super) fn probe(
    data: &[u8],
    compressed: bool,
    only: Option<ImageFormat>,
) -> Result<(u32, u32, ImageFormat), String> {
    let prefix;
    let bytes: &[u8] = if compressed {
        prefix = inflate(data, PROBE_LIMIT, true)?;
        &prefix
    } else {
        data
    };
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let format = reader
        .format()
        .filter(|f| FORMATS.contains(f))
        .ok_or_else(|| "unsupported image format".to_string())?;
    if only.is_some_and(|only| only != format) {
        return Err("unexpected image format".into());
    }
    let (w, h) = reader.into_dimensions().map_err(|e| e.to_string())?;
    check_size(w, h)?;
    Ok((w, h, format))
}

fn check_size(w: u32, h: u32) -> Result<(), String> {
    if w == 0 || h == 0 {
        return Err("empty image".into());
    }
    if w > DECODE_SIDE || h > DECODE_SIDE || w as u64 * h as u64 > DECODE_PIXELS {
        return Err(format!("image is too large ({w}×{h})"));
    }
    Ok(())
}

/// Decodifica una imagen y la deja en el tamaño que se guarda.
fn decode(source: &Source, picture: &Picture) -> Result<RgbaImage, String> {
    let (width, height) = (picture.width, picture.height);
    let image = match source {
        Source::Raw {
            data,
            channels,
            compressed,
        } => {
            let expected = width as usize * height as usize * channels;
            let bytes = if *compressed {
                Cow::Owned(inflate(data, expected, false)?)
            } else {
                Cow::Borrowed(&data[..])
            };
            // Como kitty: lo que sobre al final se ignora (chafa manda algún
            // byte de más).
            if bytes.len() < expected {
                return Err("the image data does not match its size".into());
            }
            let rgba = if *channels == 4 {
                let mut rgba = bytes.into_owned();
                rgba.truncate(expected);
                rgba
            } else {
                let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
                for rgb in bytes[..expected].chunks_exact(3) {
                    rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                }
                rgba
            };
            RgbaImage::from_raw(width, height, rgba).ok_or("bad image size")?
        }
        Source::Encoded {
            data,
            format,
            compressed,
        } => {
            let bytes = if *compressed {
                Cow::Owned(inflate(data, INFLATE_LIMIT, false)?)
            } else {
                Cow::Borrowed(&data[..])
            };
            let mut reader = image::ImageReader::with_format(Cursor::new(&bytes[..]), *format);
            reader.limits(limits());
            reader.decode().map_err(|e| e.to_string())?.into_rgba8()
        }
    };
    let (w, h) = if image.dimensions() == (width, height) {
        picture.stored
    } else {
        stored_size(image.width(), image.height(), None)
    };
    Ok(if (w, h) == image.dimensions() {
        image
    } else {
        image::imageops::resize(&image, w, h, image::imageops::FilterType::Triangle)
    })
}

/// Decodifica en otro hilo; al terminar pide que se vuelva a pintar.
fn spawn(job: Job, ctx: Option<egui::Context>) {
    struct Running;
    impl Drop for Running {
        fn drop(&mut self) {
            RUNNING.fetch_sub(1, Ordering::Relaxed);
        }
    }
    RUNNING.fetch_add(1, Ordering::Relaxed);
    let picture = job.picture.clone();
    let spawned = std::thread::Builder::new()
        .name("terminal-image".into())
        .spawn(move || {
            let _running = Running;
            let Job { picture, source } = job;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                decode(&source, &picture)
            }))
            .unwrap_or_else(|_| Err("the decoder failed".into()));
            drop(source);
            let _ = picture.pixels.set(result);
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
    if let Err(e) = spawned {
        RUNNING.fetch_sub(1, Ordering::Relaxed);
        let _ = picture.pixels.set(Err(e.to_string()));
    }
}

/// Con qué protocolo llegó una imagen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Sixel,
    Kitty,
    Iterm,
}

/// Una imagen que se muestra, atada a sus celdas.
struct Placement {
    serial: u64,
    picture: Arc<Picture>,
    protocol: Protocol,
    alternate: bool,
    /// Fila absoluta y columna de su esquina de arriba a la izquierda.
    row: u64,
    col: u16,
    /// Lo que ocupa, en celdas (con decimales).
    size: (f32, f32),
    /// Desplazamiento dentro de su primera celda, en fracción de celda.
    offset: (f32, f32),
    /// La parte de la imagen que se muestra (kitty puede recortarla).
    uv: Rect,
    /// La parte del hueco que ocupa lo pintado (un sixel puede declarar un
    /// tamaño mayor que lo que pinta).
    fill: (f32, f32),
    /// Debajo se pinta el fondo del terminal (un sixel sin transparencia).
    opaque: bool,
    z: i32,
    /// Identificador de la imagen y de la colocación (kitty).
    kitty: Option<(u32, u32)>,
}

impl Placement {
    /// Filas y columnas que toca.
    fn span(&self) -> (u64, u16) {
        (
            (self.offset.1 + self.size.1).ceil().max(1.0) as u64,
            (self.offset.0 + self.size.0).ceil().max(1.0) as u16,
        )
    }

    fn contains(&self, row: u64, col: u16) -> bool {
        let (rows, cols) = self.span();
        (self.row..self.row + rows).contains(&row)
            && (self.col..self.col.saturating_add(cols)).contains(&col)
    }

    /// Dónde se pinta, con la celda de `cell` puntos y `origin` en la
    /// esquina de lo que se ve.
    fn rect(&self, view: &View, origin: Pos2, cell: Vec2) -> Rect {
        let row = self.row as f64 - view.view_top() as f64;
        let min = Pos2::new(
            origin.x + (self.col as f32 + self.offset.0) * cell.x,
            origin.y + (row as f32 + self.offset.1) * cell.y,
        );
        Rect::from_min_size(min, Vec2::new(self.size.0 * cell.x, self.size.1 * cell.y))
    }
}

/// Lo que se sabe de una imagen que se muestra (para las pruebas y la
/// interfaz).
#[derive(Debug, Clone, PartialEq)]
pub struct ImageInfo {
    pub protocol: Protocol,
    pub alternate: bool,
    /// Fila de su esquina respecto a la de arriba de la pantalla (negativa
    /// si está en el historial) y columna.
    pub screen_row: i64,
    pub col: u16,
    /// Lo que ocupa, en celdas.
    pub cells: (f32, f32),
    /// Tamaño de la imagen original, en píxeles.
    pub pixels: (u32, u32),
    /// Ya está decodificada.
    pub ready: bool,
    /// Identificador de kitty.
    pub kitty_id: Option<u32>,
}

/// Las imágenes de un terminal.
pub struct Images {
    /// Por `z` y, a igualdad, por orden de llegada.
    placements: Vec<Placement>,
    pub(super) kitty: kitty::Kitty,
    queue: VecDeque<Job>,
    serial: u64,
    /// `CSI ? 80 h` (DECSDM): el sixel va a la esquina de la pantalla y el
    /// cursor no se mueve.
    sixel_origin: bool,
    /// `CSI ? 8452 h`: el cursor queda a la derecha del sixel.
    sixel_right: bool,
    /// Tamaño de una celda, en píxeles (el del último fotograma).
    pub(super) cell: (f32, f32),
    /// Para que el hilo que decodifica pida pintar al acabar.
    ctx: Option<egui::Context>,
    /// Avisos para la barra de estado y cuándo se dio cada clase.
    infos: Vec<String>,
    told: Vec<(&'static str, Instant)>,
}

impl Default for Images {
    fn default() -> Self {
        Self {
            placements: vec![],
            kitty: Default::default(),
            queue: VecDeque::new(),
            serial: 0,
            sixel_origin: false,
            sixel_right: false,
            cell: last_cell().unwrap_or(DEFAULT_CELL),
            ctx: None,
            infos: vec![],
            told: vec![],
        }
    }
}

impl Images {
    /// Un aviso para la barra de estado, si no se ha dado hace poco.
    fn tell(&mut self, kind: &'static str, text: String) {
        let now = Instant::now();
        if let Some((_, at)) = self.told.iter_mut().find(|(k, _)| *k == kind) {
            if now.duration_since(*at) < NOTICE_EVERY {
                return;
            }
            *at = now;
        } else {
            self.told.push((kind, now));
        }
        if self.infos.len() < 8 {
            self.infos.push(text);
        }
    }

    pub(super) fn take_infos(&mut self) -> Vec<String> {
        std::mem::take(&mut self.infos)
    }

    /// Decodifica una imagen: si es pequeña, ahora mismo (cuesta menos que
    /// mandarla a otro hilo); si no, aparte, por orden de llegada. Lo que
    /// espera está acotado: si no cabe, se descarta lo más antiguo.
    fn queue(&mut self, picture: Arc<Picture>, source: Source) {
        let small = picture.width as u64 * picture.height as u64 <= INLINE_PIXELS
            && source.len() <= INLINE_BYTES;
        if small {
            let _ = picture.pixels.set(decode(&source, &picture));
            return;
        }
        let waiting = |queue: &VecDeque<Job>| queue.iter().map(|j| j.source.len()).sum::<usize>();
        while !self.queue.is_empty()
            && (self.queue.len() >= MAX_QUEUED || waiting(&self.queue) + source.len() > QUEUE_BYTES)
        {
            if let Some(old) = self.queue.pop_front() {
                let _ = old
                    .picture
                    .pixels
                    .set(Err("too many images at once".into()));
            }
        }
        self.queue.push_back(Job { picture, source });
        self.pump();
    }

    /// Arranca las decodificaciones que quepan (las de imágenes que ya no
    /// se muestran ni se guardan, no).
    fn pump(&mut self) {
        while RUNNING.load(Ordering::Relaxed) < MAX_RUNNING {
            let Some(job) = self.queue.pop_front() else {
                break;
            };
            if Arc::strong_count(&job.picture) > 1 {
                spawn(job, self.ctx.clone());
            }
        }
    }

    /// Lo de cada fotograma: suelta las imágenes que no se han podido
    /// decodificar y arranca las que esperan. Devuelve si queda alguna por
    /// decodificar.
    pub(super) fn tick(&mut self) -> bool {
        let mut errors = vec![];
        self.placements.retain(|p| match p.picture.failed() {
            Some(e) => {
                errors.push(e.to_string());
                false
            }
            None => true,
        });
        self.kitty.remove(|s| s.picture.failed().is_some());
        if let Some(error) = errors.into_iter().next() {
            self.tell(
                "decode",
                trf!("No se ha podido mostrar una imagen: {error}", error),
            );
        }
        self.pump();
        !self.queue.is_empty()
            || self.placements.iter().any(|p| p.picture.is_pending())
            || self.kitty.stored().any(|s| s.picture.is_pending())
    }

    fn next_serial(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    /// Muestra una imagen. Con `covers`, las que quedan tapadas del todo
    /// por ella (en celdas) se sueltan.
    fn add(&mut self, placement: Placement, covers: bool) {
        if covers {
            let (rows, cols) = placement.span();
            let (r0, c0) = (placement.row, placement.col);
            self.placements.retain(|p| {
                let (pr, pc) = p.span();
                p.alternate != placement.alternate
                    || p.protocol == Protocol::Kitty
                    || p.row < r0
                    || p.row + pr > r0 + rows
                    || p.col < c0
                    || p.col as u32 + pc as u32 > c0 as u32 + cols as u32
            });
        }
        let at = self
            .placements
            .iter()
            .position(|p| p.z > placement.z)
            .unwrap_or(self.placements.len());
        self.placements.insert(at, placement);
        self.trim();
    }

    /// Memoria de todas las imágenes (cada una una vez, aunque se muestre
    /// en varios sitios).
    fn bytes(&self) -> usize {
        let mut seen: Vec<*const Picture> = self
            .placements
            .iter()
            .map(|p| Arc::as_ptr(&p.picture))
            .chain(self.kitty.stored().map(|s| Arc::as_ptr(&s.picture)))
            .collect();
        seen.sort_unstable();
        seen.dedup();
        let pictures = self
            .placements
            .iter()
            .map(|p| &p.picture)
            .chain(self.kitty.stored().map(|s| &s.picture));
        let mut total = 0;
        for picture in pictures {
            if let Ok(at) = seen.binary_search(&Arc::as_ptr(picture)) {
                seen.remove(at);
                total += picture.bytes();
            }
        }
        total
    }

    /// Se queda dentro de los límites soltando lo más antiguo: primero las
    /// imágenes de kitty guardadas que no se muestran, después lo que se ve.
    fn trim(&mut self) {
        loop {
            let too_many = self.placements.len() > MAX_PLACEMENTS;
            let too_big = self.bytes() > BUDGET;
            if !too_many && !too_big {
                return;
            }
            if too_big {
                let shown: Vec<*const Picture> = self
                    .placements
                    .iter()
                    .map(|p| Arc::as_ptr(&p.picture))
                    .collect();
                if self
                    .kitty
                    .drop_oldest(|s| !shown.contains(&Arc::as_ptr(&s.picture)))
                {
                    continue;
                }
            }
            if let Some(at) = self
                .placements
                .iter()
                .enumerate()
                .min_by_key(|(_, p)| p.serial)
                .map(|(at, _)| at)
            {
                self.placements.remove(at);
                continue;
            }
            if !self.kitty.drop_oldest(|_| true) {
                return;
            }
        }
    }

    /// Suelta las imágenes cuya zona visible ha quedado borrada entera.
    pub(super) fn erase(&mut self, erased: &Erased, view: &View) {
        let bottom = view.top + view.rows as u64;
        self.placements.retain(|p| {
            if p.alternate != erased.alternate {
                return true;
            }
            let (rows, cols) = p.span();
            let first = p.row.max(view.top);
            let last = (p.row + rows).min(bottom);
            if first >= last {
                // No está en la pantalla (está en el historial).
                return true;
            }
            let c0 = p.col.min(view.cols);
            let c1 = (p.col as u32 + cols as u32).min(view.cols as u32) as u16;
            if c0 >= c1 {
                return true;
            }
            let covered = (first..last).all(|row| {
                (erased.rows.0..=erased.rows.1).contains(&row)
                    && (row != erased.rows.0 || c0 >= erased.first_col)
                    && (row != erased.rows.1 || c1 - 1 <= erased.last_col)
            });
            !covered
        });
    }

    /// Olvida lo que se ha caído entero del historial (o de la pantalla
    /// alternativa).
    pub(super) fn forget(&mut self, scrolled: Scrolled) {
        self.placements.retain(|p| {
            let first = if p.alternate {
                scrolled.alternate
            } else {
                scrolled.main
            };
            p.row + p.span().0 > first
        });
    }

    /// Se ha entrado o salido de la pantalla alternativa: empieza vacía.
    pub(super) fn screen_switched(&mut self) {
        self.placements.retain(|p| !p.alternate);
    }

    /// Todo de nuevo (`ESC c`).
    pub(super) fn clear(&mut self) {
        self.placements.clear();
        self.kitty.clear();
        self.queue.clear();
        self.sixel_origin = false;
        self.sixel_right = false;
    }

    /// Los modos del sixel (`CSI ? 80 h/l` y `CSI ? 8452 h/l`).
    pub(super) fn track_modes(&mut self, sequence: &[u8]) {
        let Some(body) = sequence.strip_prefix(b"\x1b[?") else {
            return;
        };
        let Some((&last, params)) = body.split_last() else {
            return;
        };
        let set = match last {
            b'h' => true,
            b'l' => false,
            _ => return,
        };
        for param in params.split(|b| *b == b';') {
            match param {
                b"80" => self.sixel_origin = set,
                b"8452" => self.sixel_right = set,
                _ => {}
            }
        }
    }

    /// Las de kitty que cumplan `which` (en la pantalla en uso) se quitan.
    /// Devuelve sus identificadores.
    fn remove_kitty(&mut self, which: impl Fn(&Placement) -> bool) -> Vec<u32> {
        let mut ids = vec![];
        self.placements.retain(|p| match p.kitty {
            Some((id, _)) if which(p) => {
                ids.push(id);
                false
            }
            _ => true,
        });
        ids
    }

    /// Pinta las imágenes que se ven. `cell` es el tamaño de una celda en
    /// puntos; `grid`, la zona de las celdas.
    pub(super) fn paint(
        &self,
        painter: &egui::Painter,
        view: &View,
        origin: Pos2,
        cell: Vec2,
        grid: Rect,
        background: Color32,
    ) {
        let painter = painter.with_clip_rect(painter.clip_rect().intersect(grid));
        let ctx = painter.ctx().clone();
        for p in self
            .placements
            .iter()
            .filter(|p| p.alternate == view.alternate)
        {
            let rect = p.rect(view, origin, cell);
            if !rect.intersects(grid) {
                continue;
            }
            if p.opaque {
                painter.rect_filled(rect, 0.0, background);
            }
            match p.picture.texture(&ctx) {
                Some(texture) => {
                    let shown =
                        Rect::from_min_size(rect.min, rect.size() * Vec2::new(p.fill.0, p.fill.1));
                    painter.image(texture, shown, p.uv, Color32::WHITE);
                }
                // Aún se decodifica: un marco tenue en su sitio.
                None if p.picture.is_pending() => {
                    painter.rect_stroke(
                        rect.shrink(0.5),
                        2.0,
                        Stroke::new(1.0, ctx.global_style().visuals.weak_text_color()),
                        egui::StrokeKind::Inside,
                    );
                }
                None => {}
            }
        }
    }

    /// La imagen que se ve en `pos`, si hay alguna (la de encima).
    pub(super) fn at(
        &self,
        pos: Pos2,
        view: &View,
        origin: Pos2,
        cell: Vec2,
        grid: Rect,
    ) -> Option<u64> {
        self.placements
            .iter()
            .rev()
            .filter(|p| p.alternate == view.alternate)
            .find(|p| p.rect(view, origin, cell).intersect(grid).contains(pos))
            .map(|p| p.serial)
    }

    /// Esa imagen se muestra y ya está decodificada.
    pub(super) fn is_ready(&self, serial: u64) -> bool {
        self.placements
            .iter()
            .any(|p| p.serial == serial && p.picture.pixels().is_some())
    }

    /// La imagen tal como se ve (recortada, con su fondo si lo tiene), para
    /// copiarla o guardarla.
    pub(super) fn export(&self, serial: u64, background: Color32) -> Option<RgbaImage> {
        let p = self.placements.iter().find(|p| p.serial == serial)?;
        let pixels = p.picture.pixels()?;
        let (w, h) = pixels.dimensions();
        let x0 = ((p.uv.min.x * w as f32).round() as u32).min(w - 1);
        let y0 = ((p.uv.min.y * h as f32).round() as u32).min(h - 1);
        let x1 = ((p.uv.max.x * w as f32).round() as u32).clamp(x0 + 1, w);
        let y1 = ((p.uv.max.y * h as f32).round() as u32).clamp(y0 + 1, h);
        let crop = image::imageops::crop_imm(pixels, x0, y0, x1 - x0, y1 - y0).to_image();
        if !p.opaque && p.fill == (1.0, 1.0) {
            return Some(crop);
        }
        let size = (
            ((crop.width() as f32 / p.fill.0).round() as u32).clamp(1, MAX_SIDE),
            ((crop.height() as f32 / p.fill.1).round() as u32).clamp(1, MAX_SIDE),
        );
        let base = if p.opaque {
            image::Rgba(background.to_srgba_unmultiplied())
        } else {
            image::Rgba([0, 0, 0, 0])
        };
        let mut canvas = RgbaImage::from_pixel(size.0, size.1, base);
        image::imageops::overlay(&mut canvas, &crop, 0, 0);
        Some(canvas)
    }

    /// Lo que se sabe de cada imagen que se muestra.
    pub(super) fn info(&self, view: &View) -> Vec<ImageInfo> {
        self.placements
            .iter()
            .map(|p| ImageInfo {
                protocol: p.protocol,
                alternate: p.alternate,
                screen_row: p.row as i64 - view.top as i64,
                col: p.col,
                cells: p.size,
                pixels: (p.picture.width, p.picture.height),
                ready: p.picture.pixels().is_some(),
                kitty_id: p.kitty.map(|(id, _)| id),
            })
            .collect()
    }

    #[cfg(test)]
    pub(super) fn memory(&self) -> usize {
        self.bytes()
    }

    #[cfg(test)]
    pub(super) fn stored_count(&self) -> usize {
        self.kitty.stored().count()
    }
}

/// Dónde queda el cursor tras una imagen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    /// A la línea de debajo, columna 0 (sixel, como xterm).
    Below,
    /// A la derecha de la última fila (kitty, iTerm2; sixel con
    /// `CSI ? 8452 h`).
    Right,
    /// Donde estaba.
    Stay,
}

/// Dónde y cómo se muestra una imagen de kitty.
struct Layout {
    size: (f32, f32),
    offset: (f32, f32),
    uv: Rect,
}

fn clamp_cells(size: (f32, f32)) -> (f32, f32) {
    let fix = |v: f32, max: f32| {
        if v.is_finite() {
            v.clamp(0.01, max)
        } else {
            1.0
        }
    };
    (fix(size.0, MAX_CELLS.0), fix(size.1, MAX_CELLS.1))
}

fn full_uv() -> Rect {
    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
}

impl TerminalView {
    /// Se muestran imágenes en este terminal.
    pub(super) fn images_on(&self) -> bool {
        #[cfg(test)]
        if let Some(on) = self.extras.images_on {
            return on;
        }
        enabled()
    }

    /// Fija el tamaño de una celda en píxeles: lo hace la interfaz en cada
    /// fotograma (y las pruebas, que no pintan). Las imágenes que lleguen
    /// después ocupan las celdas que les toquen con él.
    pub fn set_cell_pixels(&mut self, width: f32, height: f32) {
        if !(width >= 1.0 && height >= 1.0 && width.is_finite() && height.is_finite()) {
            return;
        }
        self.extras.images.cell = (width, height);
        if !self.viewer {
            let packed = (((width * 100.0) as u64) << 32) | (height * 100.0) as u64 & 0xFFFF_FFFF;
            LAST_CELL.store(packed, Ordering::Relaxed);
        }
    }

    /// Lo de cada fotograma: el tamaño de la celda (en píxeles) y, mientras
    /// quede alguna imagen por decodificar, volver a pintar en un rato.
    pub(super) fn images_frame(&mut self, ctx: &egui::Context, cell_w: f32, cell_h: f32) {
        self.set_cell_pixels(cell_w, cell_h);
        if self.extras.images.ctx.is_none() {
            self.extras.images.ctx = Some(ctx.clone());
        }
        if self.tick_images() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// Lo que se sabe de las imágenes que se muestran.
    pub fn images(&self) -> Vec<ImageInfo> {
        self.extras.images.info(&self.cell_view())
    }

    /// Lo que necesitan las respuestas, antes de dar salida a vt100.
    pub(super) fn sync_graphics(&mut self) {
        let graphics = Graphics {
            enabled: self.images_on(),
            cell: self.extras.images.cell,
        };
        self.parser.callbacks_mut().graphics = graphics;
    }

    /// Lo de cada fotograma (o cada lectura): imágenes que fallaron y las
    /// que esperan a decodificarse. Devuelve si queda alguna por decodificar.
    pub(super) fn tick_images(&mut self) -> bool {
        if !self.images_on() {
            self.extras.images.placements.clear();
            self.extras.images.kitty.clear();
            return false;
        }
        let pending = self.extras.images.tick();
        for info in self.extras.images.take_infos() {
            self.extras.info(info);
        }
        pending
    }

    /// Esquina de una imagen nueva: la celda del cursor.
    fn anchor(&self) -> (bool, u64, u16) {
        let view = self.cell_view();
        let (row, col) = self.parser.screen().cursor_position();
        (
            view.alternate,
            view.absolute(row),
            col.min(view.cols.saturating_sub(1)),
        )
    }

    /// Mueve el cursor tras una imagen de `size` celdas (y `offset` dentro
    /// de la primera) que empieza en la columna `col`.
    fn move_after(&mut self, after: After, size: (f32, f32), offset: (f32, f32), col: u16) {
        let rows = (offset.1 + size.1).ceil().max(1.0) as usize;
        let cols = (offset.0 + size.0).ceil().max(1.0) as usize;
        let screen_cols = self.cell_view().cols as usize;
        let mut moves = Vec::with_capacity(rows + 8);
        match after {
            After::Below => {
                moves.push(b'\r');
                moves.resize(rows + 1, b'\n');
            }
            After::Right => {
                moves.resize(rows - 1, b'\n');
                let next = col as usize + cols;
                if next >= screen_cols {
                    moves.extend_from_slice(b"\r\n");
                } else {
                    moves.extend_from_slice(format!("\x1b[{}G", next + 1).as_bytes());
                }
            }
            After::Stay => return,
        }
        self.parser.process(&moves);
    }

    /// Una DCS interceptada: un sixel o el paso de tmux.
    pub(super) fn image_dcs(
        &mut self,
        params: &[u8],
        intermediates: &[u8],
        final_byte: u8,
        data: &[u8],
        depth: u8,
    ) {
        if !self.images_on() || !intermediates.is_empty() {
            return;
        }
        match final_byte {
            b'q' => self.sixel(params, data),
            b't' if params.is_empty() && depth < 3 => self.passthrough(data, depth),
            _ => {}
        }
    }

    /// El paso de tmux (`ESC P tmux; … ESC \`, con los ESC de dentro
    /// duplicados, que ya vienen sencillos): se atienden las imágenes de
    /// dentro; lo demás se descarta.
    fn passthrough(&mut self, data: &[u8], depth: u8) {
        let Some(inner) = data.strip_prefix(b"mux;") else {
            return;
        };
        let mut splitter = Splitter::new(&intercept::PASSTHROUGH);
        for piece in splitter.feed(inner) {
            match piece {
                Piece::Dcs {
                    params,
                    intermediates,
                    final_byte,
                    data,
                } => self.image_dcs(&params, &intermediates, final_byte, &data, depth + 1),
                Piece::Apc(data) => self.kitty_apc(&data),
                Piece::Osc(payload) => self.iterm_osc(&payload),
                Piece::TooLong(kind) => self.image_too_long(&kind),
                Piece::Text(_) | Piece::Pass(_) => {}
            }
        }
    }

    fn sixel(&mut self, params: &[u8], data: &[u8]) {
        let mut again = b"\x1bP".to_vec();
        again.extend_from_slice(params);
        again.push(b'q');
        again.extend_from_slice(data);
        again.extend_from_slice(b"\x1b\\");
        self.record_cast(&again);
        let Some(sixel) = sixel::decode(params, data, SIXEL_LIMITS) else {
            return;
        };
        let cell = self.extras.images.cell;
        let size = clamp_cells((
            sixel.width as f32 / cell.0,
            sixel.height as f32 * sixel.aspect / cell.1,
        ));
        let fill = (
            sixel.image.width() as f32 / sixel.width as f32,
            sixel.image.height() as f32 / sixel.height as f32,
        );
        let origin = self.extras.images.sixel_origin;
        let (alternate, row, col) = if origin {
            let view = self.cell_view();
            (view.alternate, view.top, 0)
        } else {
            self.anchor()
        };
        let serial = self.extras.images.next_serial();
        let placement = Placement {
            serial,
            picture: Picture::decoded(sixel.image),
            protocol: Protocol::Sixel,
            alternate,
            row,
            col,
            size,
            offset: (0.0, 0.0),
            uv: full_uv(),
            fill,
            opaque: !sixel.transparent,
            z: 0,
            kitty: None,
        };
        self.extras.images.add(placement, !sixel.transparent);
        let after = if origin {
            After::Stay
        } else if self.extras.images.sixel_right {
            After::Right
        } else {
            After::Below
        };
        self.move_after(after, size, (0.0, 0.0), col);
    }

    /// Una APC interceptada: una orden de kitty (empieza por `G`).
    pub(super) fn kitty_apc(&mut self, data: &[u8]) {
        if !self.images_on() || data.first() != Some(&b'G') {
            return;
        }
        let mut again = b"\x1b_".to_vec();
        again.extend_from_slice(data);
        again.extend_from_slice(b"\x1b\\");
        self.record_cast(&again);
        match self.extras.images.kitty.feed(&data[1..]) {
            Step::More => {}
            Step::Failed(command, error) => self.kitty_reply(&command, Err(error)),
            Step::Ready(mut command, payload) => {
                let result = self.kitty_run(&mut command, payload);
                // Borrar no se contesta.
                if command.action != b'd' {
                    self.kitty_reply(&command, result);
                }
            }
        }
    }

    fn kitty_reply(&mut self, command: &Command, result: Result<(), String>) {
        let replies = &mut self.parser.callbacks_mut().replies;
        if let Some(reply) = kitty::response(command, &result)
            && replies.len() < 64
        {
            replies.push(reply);
        }
    }

    fn kitty_run(&mut self, command: &mut Command, payload: Vec<u8>) -> Result<(), String> {
        match command.action {
            b't' | b'T' | b'q' => {
                let (source, width, height) = kitty_source(command, payload)?;
                if command.action == b'q' {
                    return Ok(());
                }
                // Si se va a mostrar ya, se sabe cuánto se verá.
                let shown = if command.action == b'T' {
                    let layout = self.kitty_layout(command, width, height)?;
                    let cell = self.extras.images.cell;
                    Some((
                        layout.size.0 * cell.0 / layout.uv.width(),
                        layout.size.1 * cell.1 / layout.uv.height(),
                    ))
                } else {
                    None
                };
                let picture = Picture::pending(width, height, shown);
                self.extras.images.queue(picture.clone(), source);
                if command.id == 0 && command.number != 0 {
                    command.id = self.extras.images.kitty.free_id();
                }
                if command.id != 0 {
                    // Una imagen nueva con el mismo identificador sustituye
                    // a la anterior, y sus colocaciones se van con ella.
                    let id = command.id;
                    self.extras
                        .images
                        .remove_kitty(|p| p.kitty.is_some_and(|(i, _)| i == id));
                    self.extras.images.kitty.store(Stored {
                        id,
                        number: command.number,
                        picture: picture.clone(),
                    });
                    self.extras.images.trim();
                }
                if command.action == b'T' {
                    self.kitty_put(command, picture)?;
                }
                Ok(())
            }
            b'p' => {
                let stored = self
                    .extras
                    .images
                    .kitty
                    .find(command.id, command.number)
                    .cloned()
                    .ok_or_else(|| "ENOENT:no such image".to_string())?;
                command.id = stored.id;
                self.kitty_put(command, stored.picture)
            }
            b'd' => {
                self.kitty_delete(command);
                Ok(())
            }
            b'f' | b'a' | b'c' => Err("ENOTSUPPORTED:animation is not supported".into()),
            other => Err(format!("EINVAL:unknown action {}", other as char)),
        }
    }

    /// Muestra una imagen de kitty donde está el cursor.
    fn kitty_put(&mut self, command: &Command, picture: Arc<Picture>) -> Result<(), String> {
        let Layout { size, offset, uv } =
            self.kitty_layout(command, picture.width, picture.height)?;
        if command.id != 0 && command.placement != 0 {
            // La misma colocación otra vez: se mueve.
            let key = (command.id, command.placement);
            self.extras.images.remove_kitty(|p| p.kitty == Some(key));
        }
        let (alternate, row, col) = self.anchor();
        let serial = self.extras.images.next_serial();
        let placement = Placement {
            serial,
            picture,
            protocol: Protocol::Kitty,
            alternate,
            row,
            col,
            size,
            offset,
            uv,
            fill: (1.0, 1.0),
            opaque: false,
            z: command.z,
            kitty: Some((command.id, command.placement)),
        };
        self.extras.images.add(placement, false);
        if !command.keep_cursor {
            self.move_after(After::Right, size, offset, col);
        }
        Ok(())
    }

    /// Lo que ocupa una imagen de kitty de `w` × `h` píxeles según la orden:
    /// la parte que se muestra, el desplazamiento en su primera celda y las
    /// celdas.
    fn kitty_layout(&self, command: &Command, w: u32, h: u32) -> Result<Layout, String> {
        if command.virtual_placement {
            return Err("ENOTSUPPORTED:Unicode placeholders are not supported".into());
        }
        if command.parent != 0 {
            return Err("ENOTSUPPORTED:relative placements are not supported".into());
        }
        let (w, h) = (w.max(1), h.max(1));
        let (x, y) = (command.source.0.min(w), command.source.1.min(h));
        let sw = match command.source.2 {
            0 => w - x,
            n => n.min(w - x),
        };
        let sh = match command.source.3 {
            0 => h - y,
            n => n.min(h - y),
        };
        if sw == 0 || sh == 0 {
            return Err("EINVAL:the source rectangle is empty".into());
        }
        let uv = Rect::from_min_max(
            pos2(x as f32 / w as f32, y as f32 / h as f32),
            pos2((x + sw) as f32 / w as f32, (y + sh) as f32 / h as f32),
        );
        let cell = self.extras.images.cell;
        let offset = (
            (command.offset.0 as f32).min(cell.0 - 1.0).max(0.0) / cell.0,
            (command.offset.1 as f32).min(cell.1 - 1.0).max(0.0) / cell.1,
        );
        let (sw, sh) = (sw as f32, sh as f32);
        let size = clamp_cells(match command.cells {
            (0, 0) => (sw / cell.0, sh / cell.1),
            (c, 0) => (c as f32, c as f32 * cell.0 * sh / sw / cell.1),
            (0, r) => (r as f32 * cell.1 * sw / sh / cell.0, r as f32),
            (c, r) => (c as f32, r as f32),
        });
        Ok(Layout { size, offset, uv })
    }

    /// `a=d`: borra colocaciones de kitty (y, en mayúscula, también las
    /// imágenes que ya no se usen).
    fn kitty_delete(&mut self, command: &Command) {
        let view = self.cell_view();
        let (cursor_row, cursor_col) = self.parser.screen().cursor_position();
        let cell = |x: u32, y: u32| {
            (
                view.top + y.saturating_sub(1) as u64,
                x.saturating_sub(1).min(u16::MAX as u32) as u16,
            )
        };
        // (`x=` e `y=` son la celda, desde 1, o el intervalo de `d=r`.)
        let (px, py) = (command.source.0, command.source.1);
        let alternate = view.alternate;
        let on_screen = |p: &Placement| {
            p.alternate == alternate
                && p.row + p.span().0 > view.top
                && p.row < view.top + view.rows as u64
        };
        let mine = |p: &Placement| p.alternate == alternate;
        let number_id = (command.delete.eq_ignore_ascii_case(&b'n'))
            .then(|| {
                self.extras
                    .images
                    .kitty
                    .find(0, command.number)
                    .map(|s| s.id)
            })
            .flatten();
        let target = match command.delete.to_ascii_lowercase() {
            b'n' => number_id,
            _ => Some(command.id),
        };
        let images = &mut self.extras.images;
        let ids = match command.delete.to_ascii_lowercase() {
            b'a' => images.remove_kitty(on_screen),
            b'i' | b'n' => {
                let Some(id) = target.filter(|id| *id != 0) else {
                    return;
                };
                let placement = command.placement;
                images.remove_kitty(|p| {
                    p.kitty
                        .is_some_and(|(i, pl)| i == id && (placement == 0 || pl == placement))
                })
            }
            b'c' => {
                let row = view.absolute(cursor_row);
                images.remove_kitty(|p| mine(p) && p.contains(row, cursor_col))
            }
            b'p' | b'q' => {
                let (row, col) = cell(px, py);
                let z = command.z;
                let check_z = command.delete.eq_ignore_ascii_case(&b'q');
                images.remove_kitty(|p| mine(p) && p.contains(row, col) && (!check_z || p.z == z))
            }
            b'x' => {
                let (_, col) = cell(px, 1);
                images.remove_kitty(|p| {
                    mine(p) && (p.col..p.col.saturating_add(p.span().1)).contains(&col)
                })
            }
            b'y' => {
                let (row, _) = cell(1, py);
                images.remove_kitty(|p| mine(p) && (p.row..p.row + p.span().0).contains(&row))
            }
            b'z' => {
                let z = command.z;
                images.remove_kitty(|p| mine(p) && p.z == z)
            }
            b'r' => {
                let (from, to) = (px, py);
                images.remove_kitty(|p| p.kitty.is_some_and(|(i, _)| (from..=to).contains(&i)))
            }
            _ => return,
        };
        if command.delete.is_ascii_uppercase() {
            // Las imágenes afectadas que ya no se muestran en ningún sitio.
            let mut affected = ids;
            match command.delete {
                b'I' | b'N' => affected.extend(target),
                b'R' => {
                    let (from, to) = (px, py);
                    affected.extend(
                        images
                            .kitty
                            .stored()
                            .map(|s| s.id)
                            .filter(|i| (from..=to).contains(i)),
                    );
                }
                _ => {}
            }
            let shown: Vec<u32> = images
                .placements
                .iter()
                .filter_map(|p| p.kitty.map(|(id, _)| id))
                .collect();
            images
                .kitty
                .remove(|s| affected.contains(&s.id) && !shown.contains(&s.id));
        }
    }

    /// Una OSC 1337 interceptada: si es una imagen de iTerm2, se muestra.
    pub(super) fn iterm_osc(&mut self, payload: &[u8]) {
        if !self.images_on() {
            return;
        }
        let Some(rest) = payload.strip_prefix(b"1337;File=") else {
            return;
        };
        let file = match iterm::parse(rest) {
            Ok(file) => file,
            Err(error) => {
                self.extras.images.tell(
                    "decode",
                    trf!("No se ha podido mostrar una imagen: {error}", error),
                );
                return;
            }
        };
        if !file.inline {
            // Un fichero para «descargar»: aquí no se guarda nada.
            self.extras.images.tell(
                "download",
                tr("El servidor ha intentado enviar un fichero (iTerm2): GodRemote no lo guarda")
                    .to_string(),
            );
            return;
        }
        let mut again = b"\x1b]".to_vec();
        again.extend_from_slice(payload);
        again.push(0x07);
        self.record_cast(&again);
        let (width, height, format) = match probe(&file.data, false, None) {
            Ok(found) => found,
            Err(error) => {
                self.extras.images.tell(
                    "decode",
                    trf!("No se ha podido mostrar una imagen: {error}", error),
                );
                return;
            }
        };
        let view = self.cell_view();
        let cell = self.extras.images.cell;
        let size = clamp_cells(iterm::cells(
            &file,
            (width, height),
            cell,
            (view.cols, view.rows),
        ));
        let stay = file.stay;
        let shown = (size.0 * cell.0, size.1 * cell.1);
        let picture = Picture::pending(width, height, Some(shown));
        self.extras.images.queue(
            picture.clone(),
            Source::Encoded {
                data: file.data,
                format,
                compressed: false,
            },
        );
        let (alternate, row, col) = self.anchor();
        let serial = self.extras.images.next_serial();
        let placement = Placement {
            serial,
            picture,
            protocol: Protocol::Iterm,
            alternate,
            row,
            col,
            size,
            offset: (0.0, 0.0),
            uv: full_uv(),
            fill: (1.0, 1.0),
            opaque: false,
            z: 0,
            kitty: None,
        };
        self.extras.images.add(placement, true);
        if !stay {
            self.move_after(After::Right, size, (0.0, 0.0), col);
        }
    }

    /// Una secuencia de imagen que se pasaba de su límite y se ha
    /// descartado.
    pub(super) fn image_too_long(&mut self, kind: &Kind) {
        if !self.images_on() {
            return;
        }
        let image = match kind {
            Kind::Dcs(b'q' | b't') => true,
            Kind::Osc(number) => number == b"1337",
            Kind::Apc(b'G') => {
                // Un trozo disparatado: la transmisión entera falla.
                if let Some(command) = self.extras.images.kitty.abort() {
                    self.kitty_reply(&command, Err("EFBIG:image data is too large".into()));
                }
                true
            }
            _ => false,
        };
        if image {
            self.extras.images.tell(
                "big",
                tr("Se ha descartado una imagen demasiado grande").to_string(),
            );
        }
    }

    /// Pinta las imágenes (por debajo del texto).
    pub(super) fn paint_images(
        &self,
        painter: &egui::Painter,
        origin: Pos2,
        cell: Vec2,
        grid: Rect,
        background: Color32,
    ) {
        if self.images_on() {
            let view = self.cell_view();
            self.extras
                .images
                .paint(painter, &view, origin, cell, grid, background);
        }
    }

    /// La imagen bajo el puntero, para el menú del botón derecho.
    pub(super) fn image_at(&self, pos: Pos2, origin: Pos2, cell: Vec2, grid: Rect) -> Option<u64> {
        let view = self.cell_view();
        self.extras.images.at(pos, &view, origin, cell, grid)
    }

    /// Entradas del menú del botón derecho sobre una imagen: copiarla y
    /// guardarla.
    pub(super) fn images_menu(&mut self, ui: &mut egui::Ui) {
        let Some(serial) = self.extras.menu_image else {
            return;
        };
        let ready = self.extras.images.is_ready(serial);
        if ui
            .add_enabled(ready, egui::Button::new(tr("Copiar imagen")))
            .on_disabled_hover_text(tr("La imagen aún se está preparando"))
            .clicked()
        {
            let background = crate::theme::terminal_palette().background;
            if let Some(image) = self.extras.images.export(serial, background) {
                ui.ctx().copy_image(color_image(&image));
                self.extras
                    .info(tr("Imagen copiada al portapapeles").to_string());
            }
            ui.close();
        }
        if ui
            .add_enabled(ready, egui::Button::new(tr("Guardar imagen…")))
            .clicked()
        {
            self.extras.save_image = Some(serial);
            ui.close();
        }
        ui.separator();
    }

    /// «Guardar imagen…»: pide dónde y la guarda en PNG.
    pub(super) fn save_image_dialog(&mut self) {
        let Some(serial) = self.extras.save_image.take() else {
            return;
        };
        let background = crate::theme::terminal_palette().background;
        let Some(image) = self.extras.images.export(serial, background) else {
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .set_title(tr("Guardar imagen"))
            .set_file_name(tr("imagen.png"))
            .add_filter(tr("Imagen PNG"), &["png"])
            .save_file()
        else {
            return;
        };
        match save_png(&image, &path) {
            Ok(saved) => self
                .extras
                .info(trf!("Imagen guardada en {path}", path = saved.display())),
            Err(e) => self
                .notices
                .push(trf!("No se pudo guardar la imagen: {e}", e)),
        }
    }

    /// Exporta una imagen que se muestra (para las pruebas).
    #[cfg(test)]
    pub(super) fn exported(&self, index: usize) -> Option<RgbaImage> {
        let serial = self.extras.images.placements.get(index)?.serial;
        self.extras.images.export(serial, Color32::BLACK)
    }
}

/// La imagen para el portapapeles.
fn color_image(image: &RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    )
}

/// Guarda una imagen en PNG (con la extensión, si no la tenía). Devuelve
/// dónde.
pub(super) fn save_png(
    image: &RgbaImage,
    path: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    let path = if path.extension().is_none() {
        path.with_extension("png")
    } else {
        path.to_path_buf()
    };
    image
        .save_with_format(&path, ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(path)
}

/// Lo que ocupa y de dónde sale una imagen de kitty que se transmite.
fn kitty_source(command: &Command, payload: Vec<u8>) -> Result<(Source, u32, u32), String> {
    let compressed = match command.compression {
        0 => false,
        b'z' => true,
        _ => return Err("EINVAL:unknown compression".into()),
    };
    match command.format {
        24 | 32 => {
            let (w, h) = (command.width, command.height);
            if w == 0 || h == 0 {
                return Err("EINVAL:the width and height (s, v) are needed".into());
            }
            check_size(w, h).map_err(|e| format!("EFBIG:{e}"))?;
            let channels = command.format as usize / 8;
            if !compressed && payload.len() < w as usize * h as usize * channels {
                return Err("ENODATA:the image data does not match its size".into());
            }
            Ok((
                Source::Raw {
                    data: payload,
                    channels,
                    compressed,
                },
                w,
                h,
            ))
        }
        100 => {
            let (w, h, format) = probe(&payload, compressed, Some(ImageFormat::Png))
                .map_err(|e| format!("EBADPNG:{e}"))?;
            Ok((
                Source::Encoded {
                    data: payload,
                    format,
                    compressed,
                },
                w,
                h,
            ))
        }
        _ => Err("EINVAL:unknown format".into()),
    }
}

#[cfg(test)]
mod tests;
