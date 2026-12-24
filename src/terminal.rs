//! Emulador de terminal (vt100) dibujado con egui, y shell local.

use std::io::{Read, Write};
use std::num::NonZeroU16;

use anyhow::Result;
use egui::emath::GuiRounding as _;
use egui::{Align2, Color32, Event, EventFilter, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2};
use tokio::sync::mpsc;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::backdrop::Backdrop;
use crate::highlight::{Clock, Compiled, HlColor};
use crate::i18n::tr;
use crate::keymap::Action;
use crate::shell_marks::{Activity, Finished, Mark};
use crate::ssh::{SshHandle, Waker};
use crate::theme::TermPalette;
use crate::trf;

// Portapapeles desde el servidor (OSC 52), enlaces con texto (OSC 8) y
// navegación por órdenes (OSC 133). La salida pasa por `intercept` antes de
// llegar a vt100; `cells` ata cosas a las celdas de la pantalla.
mod cells;
mod integration;
pub mod intercept;
pub mod osc;
mod prompts;
// Imágenes: sixel, el protocolo gráfico de kitty e iTerm2 (también por el
// paso de tmux), atadas a sus celdas como los enlaces.
mod images;
mod iterm;
mod kitty;
mod sixel;
// Copiar, pegar y los demás atajos del terminal (mapa de teclas), la
// selección atada al texto (también al desplazar el historial) y por
// palabras y líneas (doble y triple clic). El menú del botón derecho
// (`keys::context_popup`) lo comparte el editor de ficheros remotos.
pub(crate) mod keys;
mod select;
mod selection;
// Abrir los enlaces con un clic (o con Ctrl+clic).
mod links;
// Colores de cada celda (atenuado legible incluido) y el aviso flotante
// del zoom y de la pista del ratón.
mod dim;
mod notice;
// «⬆ Elevar a root»: abrir una shell de root en la sesión que ya está
// abierta (sin conectarse otra vez).
pub mod root;
// «Otra consola aquí»: por la conexión de este terminal y en su carpeta.
pub mod another;

pub use images::{ImageInfo, Protocol, pixel_size, set_images};
pub use integration::{Integration, result_text, set_integration};
pub use links::{LinkRequest, set_link_click};

pub enum TermCmd {
    Input(Vec<u8>),
    Resize { cols: u16, rows: u16 },
    Close,
}

pub enum TermEvent {
    /// Mensaje de progreso (mientras conecta).
    Status(String),
    /// La shell está lista. Para SSH incluye la conexión (reutilizable por SFTP).
    Connected(Option<SshHandle>),
    Data(Vec<u8>),
    /// Secretos validados que el usuario pidió guardar en el baúl.
    SaveSecrets(Vec<(String, String)>),
    /// Estado de uno de los túneles de la sesión.
    Tunnel {
        index: usize,
        status: crate::tunnels::TunnelStatus,
    },
    /// La consola se ha sumado a una conexión que ya llevaba estos túneles
    /// (véase `crate::console`).
    Tunnels(Vec<(crate::model::Tunnel, crate::tunnels::TunnelStatus)>),
    /// Por dónde va la shell de un contenedor. (La conexión no llega con
    /// [`TermEvent::Connected`]: es del equipo, no del contenedor.)
    Carrier(std::sync::Weak<crate::ssh::SshConnection>),
    /// Lo que pasa con tmux al conectar (véase `crate::tmux`).
    Tmux(crate::tmux::Event),
    /// Fin de la sesión, con el error si lo hubo.
    Closed(Option<String>),
}

/// Algo que el usuario introduce en un terminal, antes de traducirlo a
/// bytes. Se guarda así para poder repetirlo en otros terminales (difusión):
/// cada uno lo traduce según su propio estado (modo de las flechas, pegado
/// entre corchetes…).
#[derive(Debug, Clone, PartialEq)]
pub enum TermInput {
    /// Texto tecleado o bytes ya preparados (un snippet).
    Bytes(Vec<u8>),
    /// Tecla especial (flechas, Intro, Ctrl+letra…).
    Key(Key, egui::Modifiers),
    /// Texto pegado del portapapeles.
    Paste(String),
}

/// Extremos de comunicación con una shell (local o remota).
pub struct TermBackend {
    pub cmd: mpsc::UnboundedSender<TermCmd>,
    pub events: std::sync::mpsc::Receiver<TermEvent>,
}

/// Lanza la shell local del sistema en un pseudo-terminal.
pub fn spawn_local_shell(waker: Waker, cols: u16, rows: u16) -> Result<TermBackend> {
    spawn_local_command("", waker, cols, rows)
}

/// Abre un terminal local con la shell indicada (programa y argumentos);
/// con la orden vacía, la shell habitual del sistema.
pub fn spawn_local_command(
    command: &str,
    waker: Waker,
    cols: u16,
    rows: u16,
) -> Result<TermBackend> {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};

    // El tamaño en píxeles también, para los programas que muestran
    // imágenes (chafa, tmux…).
    let pixels = |cols: u16, rows: u16| {
        let (w, h) = pixel_size(cols, rows);
        (w.min(u16::MAX as u32) as u16, h.min(u16::MAX as u32) as u16)
    };
    let (pixel_width, pixel_height) = pixels(cols, rows);
    let size = PtySize {
        rows,
        cols,
        pixel_width,
        pixel_height,
    };
    let pair = native_pty_system().openpty(size)?;
    let parts = crate::shells::split_command(command);
    let mut cmd = match parts.split_first() {
        None => CommandBuilder::new_default_prog(),
        Some((program, arguments)) => {
            let mut cmd = CommandBuilder::new(program);
            cmd.args(arguments);
            cmd
        }
    };
    cmd.env("TERM", "xterm-256color");
    cmd.cwd(crate::paths::home_dir());
    let mut child = pair.slave.spawn_command(cmd)?;
    drop(pair.slave);
    let mut killer = child.clone_killer();
    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let master = pair.master;

    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<TermCmd>();
    let (ev_tx, ev_rx) = std::sync::mpsc::channel();
    let _ = ev_tx.send(TermEvent::Connected(None));

    // Lector: salida de la shell -> interfaz.
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if ev_tx.send(TermEvent::Data(buf[..n].to_vec())).is_err() {
                        break;
                    }
                    waker();
                }
            }
        }
        let _ = child.wait();
        let _ = ev_tx.send(TermEvent::Closed(None));
        waker();
    });

    // Escritor: teclado / redimensionado -> shell.
    std::thread::spawn(move || {
        while let Some(cmd) = cmd_rx.blocking_recv() {
            match cmd {
                TermCmd::Input(data) => {
                    if writer
                        .write_all(&data)
                        .and_then(|_| writer.flush())
                        .is_err()
                    {
                        break;
                    }
                }
                TermCmd::Resize { cols, rows } => {
                    let (pixel_width, pixel_height) = pixels(cols, rows);
                    let _ = master.resize(PtySize {
                        rows,
                        cols,
                        pixel_width,
                        pixel_height,
                    });
                }
                TermCmd::Close => break,
            }
        }
        let _ = killer.kill();
    });

    Ok(TermBackend {
        cmd: cmd_tx,
        events: ev_rx,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConnState {
    Connecting,
    Connected,
    Closed(Option<String>),
}

const SCROLLBACK: usize = 10_000;
/// Historial de un terminal que reproduce una grabación.
const VIEWER_SCROLLBACK: usize = 2_000;

/// Una medida de la rejilla (ancho o alto de celda) llevada a un número
/// entero de píxeles de la pantalla, al menos uno.
///
/// Hace falta para que el texto no se mueva. egui coloca cada letra de un
/// trozo de texto en un píxel entero contado desde donde empieza ese trozo,
/// y el trozo entero se redondea también al píxel. Con una celda de ancho
/// decimal, dos trozos que empiezan en columnas distintas redondean distinto
/// y las mismas letras caen hasta un píxel más allá o más acá; como el
/// pintado junta en un trozo las celdas seguidas del mismo color, al
/// seleccionar (o al resaltar una palabra) los trozos se parten en otros y
/// las letras de alrededor bailan. Con la celda en píxeles enteros, la
/// columna `c` cae siempre en el mismo píxel, empiece donde empiece el trozo.
fn whole_pixels(size: f32, pixels_per_point: f32) -> f32 {
    let ppp = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    };
    // `max` con un NaN se queda con el otro: una medida absurda da una celda
    // de un píxel en vez de propagar el NaN a toda la rejilla.
    (size * ppp).round().max(1.0) / ppp
}

/// Un nombre en pantalla que no tiene nadie más.
pub(crate) fn own_id() -> egui::Id {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    egui::Id::unique(("own_id", NEXT.fetch_add(1, Ordering::Relaxed)))
}

/// `allocate_exact_size`, pero con ese nombre. El que da egui sale del orden
/// en que se pinta: si aparece algo antes, es otro, y el que tenía el teclado
/// se queda sin él.
pub(crate) fn named_area(ui: &mut egui::Ui, id: egui::Id, size: Vec2) -> (Rect, egui::Response) {
    let (_, outer) = ui.allocate_space(size);
    let response = ui.interact(outer, id, Sense::click_and_drag());
    (ui.layout().align_size_within_rect(size, outer), response)
}

fn indexed_color(i: u8, palette: &TermPalette) -> Color32 {
    match i {
        0..=15 => palette.ansi[i as usize],
        16..=231 => {
            let i = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color32::from_rgb(level(i / 36), level((i / 6) % 6), level(i % 6))
        }
        232..=255 => {
            let v = 8 + (i - 232) * 10;
            Color32::from_rgb(v, v, v)
        }
    }
}

fn resolve(color: vt100::Color, default: Color32, bold: bool, palette: &TermPalette) -> Color32 {
    match color {
        vt100::Color::Default => default,
        // La negrita se representa con la variante brillante del color.
        vt100::Color::Idx(i) if bold && i < 8 => indexed_color(i + 8, palette),
        vt100::Color::Idx(i) => indexed_color(i, palette),
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

/// Traduce una tecla especial a la secuencia que espera el terminal.
pub fn key_bytes(key: Key, mods: egui::Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    let csi = |c: char| -> Vec<u8> {
        if app_cursor && !mods.shift && !mods.ctrl && !mods.alt {
            format!("\x1bO{c}").into_bytes()
        } else if mods.ctrl || mods.shift || mods.alt {
            let m = 1 + mods.shift as u8 + 2 * mods.alt as u8 + 4 * mods.ctrl as u8;
            format!("\x1b[1;{m}{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    let tilde = |n: u8| format!("\x1b[{n}~").into_bytes();
    Some(match key {
        Key::Enter => {
            if mods.alt {
                b"\x1b\r".to_vec()
            } else {
                b"\r".to_vec()
            }
        }
        Key::Backspace => {
            if mods.alt {
                b"\x1b\x7f".to_vec()
            } else if mods.ctrl {
                b"\x08".to_vec()
            } else {
                b"\x7f".to_vec()
            }
        }
        Key::Tab => {
            if mods.shift {
                b"\x1b[Z".to_vec()
            } else {
                b"\t".to_vec()
            }
        }
        Key::Escape => b"\x1b".to_vec(),
        Key::ArrowUp => csi('A'),
        Key::ArrowDown => csi('B'),
        Key::ArrowRight => csi('C'),
        Key::ArrowLeft => csi('D'),
        Key::Home => csi('H'),
        Key::End => csi('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F1 => b"\x1bOP".to_vec(),
        Key::F2 => b"\x1bOQ".to_vec(),
        Key::F3 => b"\x1bOR".to_vec(),
        Key::F4 => b"\x1bOS".to_vec(),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        Key::Space if mods.ctrl => vec![0],
        _ => {
            // Ctrl+letra -> carácter de control; Alt+letra -> ESC + letra.
            let name = key.name();
            let b = name.as_bytes();
            if b.len() == 1 && b[0].is_ascii_alphabetic() {
                let lower = b[0].to_ascii_lowercase();
                if mods.ctrl && !mods.alt {
                    return Some(vec![lower & 0x1f]);
                }
                if mods.alt && !mods.ctrl {
                    let c = if mods.shift {
                        b[0].to_ascii_uppercase()
                    } else {
                        lower
                    };
                    return Some(vec![0x1b, c]);
                }
            }
            match key {
                Key::OpenBracket if mods.ctrl => vec![0x1b],
                Key::Backslash if mods.ctrl => vec![0x1c],
                Key::CloseBracket if mods.ctrl => vec![0x1d],
                _ => return None,
            }
        }
    })
}

/// Codifica un evento de ratón para la aplicación remota (xterm).
///
/// `code`: 0 izquierdo, 1 central, 2 derecho, 3 ninguno; +32 movimiento;
/// 64/65 rueda arriba/abajo. `col`/`row` empiezan en 0.
pub fn mouse_report(
    encoding: vt100::MouseProtocolEncoding,
    code: u8,
    mods: egui::Modifiers,
    col: u16,
    row: u16,
    release: bool,
) -> Option<Vec<u8>> {
    let mut cb = code as u32;
    if mods.shift {
        cb += 4;
    }
    if mods.alt {
        cb += 8;
    }
    if mods.ctrl {
        cb += 16;
    }
    let (x, y) = (col as u32 + 1, row as u32 + 1);
    match encoding {
        vt100::MouseProtocolEncoding::Sgr => {
            Some(format!("\x1b[<{cb};{x};{y}{}", if release { 'm' } else { 'M' }).into_bytes())
        }
        vt100::MouseProtocolEncoding::Default => {
            // El formato clásico no distingue qué botón se suelta y no puede
            // expresar coordenadas mayores de 223.
            let cb = if release { (cb & !3) | 3 } else { cb };
            if x > 223 || y > 223 {
                return None;
            }
            Some(vec![
                0x1b,
                b'[',
                b'M',
                (cb + 32) as u8,
                (x + 32) as u8,
                (y + 32) as u8,
            ])
        }
        vt100::MouseProtocolEncoding::Utf8 => {
            let cb = if release { (cb & !3) | 3 } else { cb };
            let mut out = vec![0x1b, b'[', b'M'];
            for v in [cb + 32, x + 32, y + 32] {
                let mut buf = [0u8; 4];
                out.extend_from_slice(char::from_u32(v)?.encode_utf8(&mut buf).as_bytes());
            }
            Some(out)
        }
    }
}

/// Lo que la shell remota cuenta de sí misma con secuencias de control: el
/// título de la ventana y, si lo anuncia (OSC 7), su carpeta de trabajo.
#[derive(Debug, Default)]
struct TermCallbacks {
    title: String,
    cwd: Option<String>,
    /// Cuántas veces ha empezado otra shell (al reconectar), contadas desde
    /// que cada una dice en qué carpeta está; y si se espera a que lo diga.
    shells: u32,
    new_shell: bool,
    /// Ha sonado la campana (BEL) desde la última vez que se miró.
    bell: bool,
    /// Respuestas que el terminal debe enviar a quien le pregunta por su
    /// estado o por la posición del cursor.
    replies: Vec<Vec<u8>>,
    /// Marcadores de integración de shell (OSC 133) aún sin atender, con el
    /// momento en que llegaron y, para el que cierra el indicador, lo que
    /// había delante del cursor: el indicador, exacto.
    marks: Vec<(Mark, std::time::Instant, Option<String>)>,
    /// Lo que contó la orden de enganche a tmux: si creó la sesión y el
    /// terminal de su cliente (véase `crate::tmux`).
    tmux_mark: Option<(bool, String)>,
    /// Filas que vt100 ha tirado por arriba (véase `cells`).
    scrolled: cells::Scrolled,
    /// Las órdenes que marca la shell, con su sitio en el terminal.
    prompts: prompts::Prompts,
    /// Si se muestran imágenes y el tamaño de la celda (para contestar a
    /// DA1, `CSI 14/16/18 t` y XTSMGRAPHICS).
    graphics: images::Graphics,
}

impl TermCallbacks {
    /// La shell acaba de decir en qué carpeta está.
    fn first_dir(&mut self) {
        self.shells += u32::from(std::mem::take(&mut self.new_shell));
    }
}

impl vt100::Callbacks for TermCallbacks {
    fn audible_bell(&mut self, _: &mut vt100::Screen) {
        self.bell = true;
    }

    fn on_scroll(&mut self, _: vt100::capture::RowContents<'_>, alternate: bool) {
        if alternate {
            self.scrolled.alternate += 1;
        } else {
            self.scrolled.main += 1;
        }
    }

    /// Preguntas que las aplicaciones hacen al terminal. La consola de
    /// Windows pide la posición del cursor al arrancar y no escribe nada
    /// hasta saberla; otras shells preguntan qué terminal tienen delante y
    /// esperan (o protestan) si nadie contesta.
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        intermediate: Option<u8>,
        _: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        if self.replies.len() >= MAX_PENDING_REPLIES {
            return;
        }
        // Tamaños en píxeles y lo que admiten los sixel (véase `images`).
        if let Some(reply) = images::report(&self.graphics, screen, intermediate, params, c) {
            self.replies.push(reply);
            return;
        }
        if intermediate.is_some() {
            return;
        }
        let param = params.first().and_then(|p| p.first()).copied();
        match (c, param) {
            // ¿Funciona el terminal? Sí.
            ('n', Some(5)) => self.replies.push(b"\x1b[0n".to_vec()),
            // ¿Dónde está el cursor? (fila y columna, desde 1).
            ('n', Some(6)) => {
                let (row, col) = screen.cursor_position();
                self.replies
                    .push(format!("\x1b[{};{}R", row + 1, col + 1).into_bytes());
            }
            // ¿Qué terminal eres? Un VT220 con colores y, si se muestran
            // imágenes, con sixel (el atributo 4).
            ('c', None | Some(0)) if self.graphics.enabled => {
                self.replies.push(b"\x1b[?62;4;22c".to_vec())
            }
            ('c', None | Some(0)) => self.replies.push(b"\x1b[?62;22c".to_vec()),
            _ => {}
        }
    }

    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.title = String::from_utf8_lossy(title).chars().take(300).collect();
        if self.new_shell && dir_from_title(&self.title).is_some() {
            // (La anunciada con OSC 7 es de la shell de antes.)
            self.cwd = None;
            self.first_dir();
        }
    }

    fn unhandled_osc(&mut self, screen: &mut vt100::Screen, params: &[&[u8]]) {
        // OSC 7: «file://equipo/ruta».
        if let [b"7", url] = params {
            self.cwd = dir_from_url(&String::from_utf8_lossy(url));
            self.first_dir();
        }
        // OSC 133: la shell marca su indicador y sus órdenes.
        if let Some(mark) = crate::shell_marks::parse_osc133(params) {
            // De una avalancha solo interesan los últimos (y no se lee la
            // pantalla por cada uno).
            let full = self.marks.len() >= MAX_PENDING_MARKS;
            if full {
                self.marks.remove(0);
            }
            let prompt = (mark == Mark::PromptEnd && !full).then(|| cursor_line(screen).0);
            // Dónde está la orden, para saltar a ella (en la pantalla normal).
            if !screen.alternate_screen() {
                let place = cursor_place(screen, self.scrolled);
                self.prompts.mark(&mark, place);
            }
            self.marks.push((mark, std::time::Instant::now(), prompt));
        }
        // La orden de enganche a tmux cuenta si ha creado la sesión.
        if let [mark, kind, created, tty] = params
            && *mark == crate::tmux::OSC_MARK
            && *kind == crate::tmux::OSC_KIND
        {
            let tty = String::from_utf8_lossy(tty).chars().take(80).collect();
            self.tmux_mark = Some((*created == b"1", tty));
        }
    }
}

/// Filas que como mucho se juntan al leer una línea que no cabe en una.
const MAX_WRAPPED_ROWS: u16 = 20;

/// Texto de la línea en la que está el cursor, partido en lo que hay antes
/// y después de él. Una línea que no cabe y sigue en la fila de debajo se
/// toma entera.
fn cursor_line(screen: &mut vt100::Screen) -> (String, String) {
    // Las celdas se leen de lo que se ve: sin desplazar el historial.
    let saved = screen.scrollback();
    if saved != 0 {
        screen.set_scrollback(0);
    }
    let (rows, cols) = screen.size();
    let (rows, cols) = (rows.get(), cols.get());
    let (row, col) = screen.cursor_position();
    let mut first = row;
    while first > 0 && row - first < MAX_WRAPPED_ROWS && screen.row_wrapped(first - 1) {
        first -= 1;
    }
    let mut last = row;
    while last + 1 < rows && last - row < MAX_WRAPPED_ROWS && screen.row_wrapped(last) {
        last += 1;
    }
    let (mut before, mut after) = (String::new(), String::new());
    for r in first..=last {
        for c in 0..cols {
            let Some(cell) = screen.cell(r, c) else {
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            let part = if (r, c) < (row, col) {
                &mut before
            } else {
                &mut after
            };
            match cell.contents() {
                "" => part.push(' '),
                text => part.push_str(text),
            }
        }
    }
    if saved != 0 {
        screen.set_scrollback(saved);
    }
    (before, after.trim_end().to_string())
}

/// Dónde está el cursor, en filas absolutas (véase `cells`), y lo que hay
/// en su fila delante de él.
fn cursor_place(screen: &mut vt100::Screen, scrolled: cells::Scrolled) -> prompts::Place {
    let saved = screen.scrollback();
    if saved != 0 {
        screen.set_scrollback(0);
    }
    let (row, col) = screen.cursor_position();
    let mut before = String::new();
    for c in 0..col.min(screen.size().1.get()) {
        let Some(cell) = screen.cell(row, c) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        match cell.contents() {
            "" => before.push(' '),
            text => before.push_str(text),
        }
    }
    let top = cells::View::of(screen, scrolled).top;
    if saved != 0 {
        screen.set_scrollback(saved);
    }
    prompts::Place {
        pos: prompts::Pos {
            row: top + row as u64,
            col,
        },
        before,
    }
}

/// Algo que ha pasado en un terminal y que interesa a la aplicación.
#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    /// Ha terminado una orden que ha durado lo bastante como para avisar.
    CommandDone(Finished),
    /// Se ha ejecutado esta orden (para el historial del equipo).
    Command(String),
}

/// Carpeta de una URL `file://equipo/ruta` (con `%XX` descodificado).
fn dir_from_url(url: &str) -> Option<String> {
    let rest = url.strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    let bytes = path.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = path.get(i + 1..i + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok().filter(|p| !p.is_empty())
}

/// Carpeta que aparece en el título habitual de las shells
/// (`usuario@equipo: ~/proyecto`, `usuario@equipo:/var/log`). Puede empezar
/// por `~`.
fn dir_from_title(title: &str) -> Option<String> {
    let at = title.find('@')?;
    let after = &title[at..];
    let dir = after[after.find(':')? + 1..].trim();
    (dir.starts_with('/') || dir == "~" || dir.starts_with("~/")).then(|| dir.to_string())
}

/// Búsqueda abierta sobre el contenido del terminal (pantalla e historial).
#[derive(Default)]
struct Search {
    query: String,
    /// Coincidencia actual: línea contada desde la última (0) y columna.
    current: Option<(usize, usize)>,
    /// Posición de la coincidencia actual y total de coincidencias.
    position: (usize, usize),
    /// Hay que dar el foco al campo de texto.
    focus: bool,
}

/// Posiciones (en caracteres) donde aparece `needle` en `line`, sin
/// distinguir mayúsculas. `needle` ya viene en minúsculas.
fn find_all(line: &[char], needle: &[char]) -> Vec<usize> {
    if needle.is_empty() || line.len() < needle.len() {
        return vec![];
    }
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    (0..=line.len() - needle.len())
        .filter(|&start| {
            line[start..start + needle.len()]
                .iter()
                .zip(needle)
                .all(|(a, b)| lower(*a) == *b)
        })
        .collect()
}

/// Respuestas a informes de estado que se guardan como mucho entre dos
/// lecturas: una salida que pregunte sin parar no llena la memoria.
const MAX_PENDING_REPLIES: usize = 8;
/// Lo mismo para los marcadores de la shell y para las señales que el
/// terminal deja a la aplicación.
const MAX_PENDING_MARKS: usize = 64;
const MAX_PENDING_SIGNALS: usize = 64;

/// Silencio tras el saludo de la shell antes de enviar las órdenes de
/// conexión, y espera máxima si la shell no dice nada.
const LOGIN_QUIET: std::time::Duration = std::time::Duration::from_millis(350);
const LOGIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(4);

/// Pedir confirmación antes de pegar varias líneas (ajuste de la aplicación).
static PASTE_GUARD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Activa o desactiva la confirmación al pegar varias líneas.
pub fn set_paste_guard(enabled: bool) {
    PASTE_GUARD.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

/// El texto tiene más de una línea (un salto final no cuenta).
fn is_multiline(text: &str) -> bool {
    text.trim_end_matches(['\r', '\n']).contains(['\r', '\n'])
}

/// Un enlace visible en pantalla.
#[derive(Clone)]
struct Link {
    url: String,
    /// Sus tramos: fila, primera columna y la siguiente a la última (un
    /// enlace largo sigue en la fila de debajo).
    spans: Vec<(u16, u16, u16)>,
    /// Lo ha marcado el servidor con su propio texto (OSC 8): si ese texto
    /// aparenta otra dirección, cuál.
    explicit: Option<Option<String>>,
}

/// Lo que se añade al texto de la pantalla: lo resaltado y los enlaces.
#[derive(Clone, Default)]
struct Decor {
    cols: u16,
    /// Color impuesto a cada celda (fila × columna).
    colors: Vec<Option<HlColor>>,
    links: Vec<Link>,
    /// Fila por la que hay que seguir buscando las expresiones de las
    /// reglas, si no ha dado tiempo a buscarlas en toda la pantalla.
    pending: Option<u16>,
}

impl Decor {
    fn color(&self, row: u16, col: u16) -> Option<HlColor> {
        self.colors
            .get(row as usize * self.cols as usize + col as usize)
            .copied()
            .flatten()
    }

    /// El enlace de esa celda, por su posición en la lista (puede haber
    /// dos con la misma dirección).
    fn link_at(&self, row: u16, col: u16) -> Option<usize> {
        self.links.iter().position(|link| {
            link.spans
                .iter()
                .any(|(r, start, end)| *r == row && (*start..*end).contains(&col))
        })
    }
}

/// Estado para el que se calculó un [`Decor`]: contenido, desplazamiento del
/// historial, filas, columnas y versión de las reglas.
type DecorKey = (u64, usize, u16, u16, u64);

/// Busca los enlaces y lo que pintan las reglas en lo que muestra la
/// pantalla. Una línea que no cabe y sigue en la fila siguiente se trata
/// entera. Con `half`, lo que quedó a medias por falta de tiempo, sigue
/// por donde se dejó.
fn decorate(
    screen: &vt100::Screen,
    rows: u16,
    cols: u16,
    rules: &Compiled,
    half: Option<Decor>,
    clock: &mut Clock,
) -> Decor {
    let width = cols as usize;
    let resuming = half.is_some();
    let mut decor = half.unwrap_or_else(|| Decor {
        cols,
        colors: vec![None; rows as usize * width],
        ..Default::default()
    });
    if rules.is_idle() {
        return decor;
    }
    let mut row = decor.pending.take().unwrap_or(0);
    while row < rows {
        let first = row as usize;
        let mut line: Vec<char> = Vec::with_capacity(width);
        loop {
            for col in 0..cols {
                let ch = screen
                    .cell(row, col)
                    .and_then(|cell| cell.contents().chars().next())
                    .unwrap_or(' ');
                line.push(ch);
            }
            let wrapped = screen.row_wrapped(row);
            row += 1;
            if !wrapped || row >= rows {
                break;
            }
        }
        if line.iter().all(|c| *c == ' ') {
            continue;
        }
        let cell_of = |index: usize| ((first + index / width) as u16, (index % width) as u16);
        let links = if rules.links {
            crate::highlight::find_links(&line)
        } else {
            vec![]
        };
        // Dentro de una dirección web no se resalta nada.
        let spans = rules.spans(&line, &links, clock);
        if clock.is_cut() && decor.pending.is_none() {
            decor.pending = Some(first as u16);
        }
        if resuming {
            // Lo que se pintó a falta de las expresiones puede ser suyo.
            decor.colors[first * width..row as usize * width].fill(None);
        }
        for (range, color) in spans {
            for index in range {
                // Lo que la aplicación remota ya coloreó se respeta.
                let (r, c) = cell_of(index);
                let plain = screen
                    .cell(r, c)
                    .is_some_and(|cell| cell.fgcolor() == vt100::Color::Default && !cell.inverse());
                if plain {
                    decor.colors[first * width + index] = Some(color);
                }
            }
        }
        if resuming {
            // Los enlaces ya estaban de la primera vez.
            continue;
        }
        for (range, url) in links {
            let mut spans = vec![];
            let mut start = range.start;
            while start < range.end {
                let line_row = start / width;
                let end = range.end.min((line_row + 1) * width);
                spans.push((
                    (first + line_row) as u16,
                    (start - line_row * width) as u16,
                    (end - line_row * width) as u16,
                ));
                start = end;
            }
            decor.links.push(Link {
                url,
                spans,
                explicit: None,
            });
        }
    }
    decor
}

/// Una pestaña de terminal: estado del emulador + conexión con la shell.
pub struct TerminalView {
    /// Su nombre entre lo que hay en pantalla. Es suyo, y no el que le toque
    /// por su sitio, para que el teclado siga en él cuando cambia lo que
    /// tiene alrededor: otra casilla del mosaico delante, un aviso encima…
    id: egui::Id,
    parser: vt100::Parser<TermCallbacks>,
    backend: TermBackend,
    cols: u16,
    rows: u16,
    pub state: ConnState,
    /// Conexión SSH subyacente (para abrir SFTP sobre ella).
    pub ssh: Option<SshHandle>,
    /// Lo que cuenta la conexión de sus algoritmos SSH (lo pone la app).
    pub algorithms: crate::old_algorithms::Notes,
    /// Secretos pendientes de guardar en el baúl (los recoge la app).
    pub secrets_to_save: Vec<(String, String)>,
    /// Estado de los túneles de la sesión (por índice).
    pub tunnels: Vec<Option<crate::tunnels::TunnelStatus>>,
    /// Cuáles son, si ya los llevaba la conexión a la que se ha sumado (véase
    /// [`Self::tunnels_of`]).
    carried: Option<Vec<crate::model::Tunnel>>,
    /// Selección, atada al texto (véase `selection`).
    selection: Option<selection::Selection>,
    /// El arrastre con el que se está seleccionando, si lo hay.
    drag: selection::Drag,
    /// Doble y triple clic: por palabras o por líneas.
    picking: select::Picking,
    /// Se ha pedido «Abrir SFTP» en el menú (lo recoge la aplicación).
    sftp_requested: bool,
    /// Se ha pedido «🌐 Navegador» en el menú (lo recoge la aplicación).
    browser_requested: bool,
    /// Se ha pedido «Otra consola aquí», en el menú o con su atajo (lo recoge
    /// la aplicación).
    console_requested: bool,
    /// Ajuste del tamaño de letra respecto al del tema (botones A+ / A−,
    /// Ctrl + rueda): el zoom de esta pestaña.
    pub font_delta: f32,
    scroll_accum: f32,
    /// Logaritmo del zoom de Ctrl + rueda aún sin convertir en pasos.
    zoom_accum: f32,
    /// Aviso flotante y efímero encima del terminal (el porcentaje del
    /// zoom, la pista del clic derecho).
    notice: notice::Notice,
    /// Veces que queda por recordar que, mientras la aplicación remota
    /// tiene cogido el ratón, el menú sale con Mayús + clic derecho.
    mouse_hints: u8,
    want_focus: bool,
    /// El menú del botón derecho estaba abierto en el fotograma anterior: al
    /// cerrarse, el teclado vuelve al terminal.
    menu_was_open: bool,
    /// El menú se acaba de cerrar: en el fotograma siguiente, si nadie más
    /// tiene el teclado (no se ha pulsado en otro campo), vuelve aquí.
    refocus_after_menu: bool,
    /// Botón pulsado mientras la aplicación remota controla el ratón.
    mouse_down: Option<u8>,
    mouse_cell: (u16, u16),
    /// Teclas grabadas para una macro (si se está grabando).
    recording: Option<Vec<u8>>,
    /// Ha llegado salida desde la última vez que la aplicación lo miró.
    activity: bool,
    /// Cambia cada vez que cambia el contenido de la pantalla.
    generation: u64,
    /// Enlaces y resaltado de lo que se ve, y para qué estado se calcularon
    /// (contenido, desplazamiento, tamaño y versión de las reglas).
    decor: Option<(DecorKey, Arc<Decor>)>,
    /// Veces seguidas que las expresiones de las reglas no han dado tiempo.
    overruns: crate::highlight::Watch,
    /// Enlace sobre el que se abrió el menú contextual.
    menu_link: Option<links::Target>,
    /// Los clics sobre los enlaces y lo que se ha pedido abrir.
    clicks: links::Clicks,
    /// Texto de varias líneas a la espera de que el usuario confirme que
    /// quiere pegarlo.
    pending_paste: Option<String>,
    /// Cuándo se pidió el portapapeles para pegarlo aquí (Ctrl+Mayús+V, el
    /// menú, el botón derecho): lo que llegue entonces se pega sin más.
    paste_requested: Option<f64>,
    /// Órdenes que se envían cada vez que la sesión conecta.
    on_connect: Vec<u8>,
    /// Envío pendiente de esas órdenes: cuándo conectó la sesión y cuándo
    /// llegó su última salida (se espera a que la shell termine de saludar).
    login_wait: Option<(std::time::Instant, Option<std::time::Instant>)>,
    /// Silencio que se espera tras la última salida antes de enviarlas.
    login_quiet: std::time::Duration,
    /// Avisos para el usuario (los recoge la aplicación).
    pub notices: Vec<String>,
    /// La sesión llegó a conectarse: si después se cierra con error es una
    /// caída de la conexión, no un fallo al conectar.
    pub was_connected: bool,
    /// Registro de la sesión en un fichero, si está activo.
    pub log: Option<crate::session_log::SessionLog>,
    /// Búsqueda en curso, si la barra de búsqueda está abierta.
    search: Option<Search>,
    /// Si es `Some`, lo que el usuario introduce se va anotando aquí para
    /// repetirlo en otros terminales (lo recoge la aplicación).
    pub mirror: Option<Vec<TermInput>>,
    /// El terminal tenía el foco del teclado la última vez que se dibujó.
    pub has_focus: bool,
    /// Fondo propio de la sesión (y el identificador de su imagen); si no
    /// hay, se usa el del tema.
    pub backdrop: Option<(Arc<Backdrop>, u64)>,
    /// Consulta del estado del servidor para la barra inferior.
    pub monitor: Option<crate::monitor::Monitor>,
    /// Vigilancia de la salida para los disparadores (si hay reglas).
    watch: Option<crate::triggers::Watcher>,
    /// Órdenes en marcha en la shell, por sus marcadores o por lo que se ve.
    shell: Activity,
    /// Duración a partir de la cual se avisa de que una orden ha terminado
    /// (`None`: no se avisa).
    long_command: Option<std::time::Duration>,
    /// Cosas que han pasado y que la aplicación recoge.
    pub signals: Vec<Signal>,
    /// Grabación de la sesión en un fichero `.cast`, si está activa.
    pub cast: Option<crate::cast::Recorder>,
    /// La aplicación ya ha mirado si este terminal debe grabarse solo.
    pub cast_offered: bool,
    /// Solo muestra una grabación: no hay shell al otro lado y su tamaño
    /// es el de la grabación, no el del hueco en el que se dibuja.
    viewer: bool,
    /// Seguimiento de lo que se teclea para reconocer las órdenes
    /// ejecutadas, si se recuerdan las de este terminal.
    tracker: Option<crate::cmd_history::Tracker>,
    /// Su sesión de tmux en el servidor, si la usa.
    pub tmux: crate::tmux::TabState,
    /// Lo que se intercepta antes de vt100 (portapapeles y enlaces con
    /// texto) y lo que se hace con las órdenes marcadas por la shell.
    extras: integration::Extras,
    /// «⬆ Elevar a root»: en qué anda la shell de root de esta pestaña
    /// (véase `root`).
    root: root::Elevation,
    /// Se ha abierto en la carpeta de otra o en una del explorador (véase
    /// `another`): las órdenes al conectar podrían sacarla de ella, así que
    /// no se envían hasta que vuelva a conectar.
    placed: bool,
    /// Es la shell de un contenedor, y por dónde va (véase `another`).
    container: Option<another::Container>,
}

/// Límites del zoom de una pestaña (puntos sobre el tamaño del tema) y
/// del tamaño de letra que sale de aplicarlo.
const ZOOM_MIN: f32 = -8.0;
const ZOOM_MAX: f32 = 24.0;
const FONT_MIN: f32 = 6.0;
const FONT_MAX: f32 = 60.0;
/// Cuánto zoom (en logaritmo) es una muesca de la rueda: egui convierte
/// Ctrl + rueda en un factor suavizado en varios fotogramas, 40 puntos
/// por línea entre los 200 de su `scroll_zoom_speed`.
const ZOOM_NOTCH: f32 = 0.2;
/// Veces que se recuerda lo de Mayús + clic derecho en cada pestaña.
const MOUSE_HINTS: u8 = 3;

pub const INITIAL_COLS: u16 = 100;
pub const INITIAL_ROWS: u16 = 30;

impl TerminalView {
    pub fn new(backend: TermBackend) -> Self {
        let rows = NonZeroU16::new(INITIAL_ROWS).unwrap();
        let cols = NonZeroU16::new(INITIAL_COLS).unwrap();
        Self {
            id: own_id(),
            parser: vt100::Parser::new_with_callbacks(
                rows,
                cols,
                SCROLLBACK,
                TermCallbacks::default(),
            ),
            backend,
            cols: INITIAL_COLS,
            rows: INITIAL_ROWS,
            state: ConnState::Connecting,
            ssh: None,
            algorithms: Default::default(),
            secrets_to_save: vec![],
            tunnels: vec![],
            carried: None,
            selection: None,
            drag: Default::default(),
            picking: Default::default(),
            sftp_requested: false,
            browser_requested: false,
            console_requested: false,
            font_delta: 0.0,
            scroll_accum: 0.0,
            zoom_accum: 0.0,
            notice: Default::default(),
            mouse_hints: MOUSE_HINTS,
            want_focus: true,
            menu_was_open: false,
            refocus_after_menu: false,
            mouse_down: None,
            mouse_cell: (0, 0),
            recording: None,
            activity: false,
            generation: 0,
            decor: None,
            overruns: Default::default(),
            menu_link: None,
            clicks: Default::default(),
            pending_paste: None,
            paste_requested: None,
            on_connect: vec![],
            login_wait: None,
            login_quiet: LOGIN_QUIET,
            notices: vec![],
            was_connected: false,
            log: None,
            search: None,
            mirror: None,
            has_focus: false,
            backdrop: None,
            monitor: None,
            watch: None,
            shell: Activity::default(),
            long_command: None,
            signals: vec![],
            cast: None,
            cast_offered: false,
            viewer: false,
            tracker: None,
            tmux: Default::default(),
            extras: Default::default(),
            root: Default::default(),
            placed: false,
            container: None,
        }
    }

    /// Activa o desactiva el reconocimiento de las órdenes que se ejecutan
    /// en este terminal (las recoge la aplicación en [`Self::signals`]).
    /// Desactivado no se sigue lo que se teclea.
    pub fn set_command_capture(&mut self, enabled: bool) {
        match (enabled && !self.viewer, self.tracker.is_some()) {
            (true, false) => self.tracker = Some(Default::default()),
            (false, true) => self.tracker = None,
            _ => {}
        }
    }

    /// Un terminal que solo muestra lo que se le da: lo usa el reproductor
    /// de grabaciones. No hay nada al otro lado, así que lo que se teclee
    /// en él no va a ninguna parte.
    pub fn viewer(cols: u16, rows: u16) -> Self {
        let (cmd, _) = mpsc::unbounded_channel();
        let (_, events) = std::sync::mpsc::channel();
        let mut view = Self::new(TermBackend { cmd, events });
        view.viewer = true;
        view.state = ConnState::Closed(None);
        view.viewer_reset(cols, rows);
        view
    }

    /// Vacía el terminal de reproducción y lo deja con este tamaño.
    pub fn viewer_reset(&mut self, cols: u16, rows: u16) {
        let (cols, rows) = (cols.clamp(2, 500), rows.clamp(1, 300));
        self.parser = vt100::Parser::new_with_callbacks(
            NonZeroU16::new(rows).unwrap_or(NonZeroU16::MIN),
            NonZeroU16::new(cols).unwrap_or(NonZeroU16::MIN),
            VIEWER_SCROLLBACK,
            TermCallbacks::default(),
        );
        self.cols = cols;
        self.rows = rows;
        self.selection = None;
        self.generation += 1;
        self.extras.reset();
    }

    /// Cambia el tamaño del terminal de reproducción.
    pub fn viewer_resize(&mut self, cols: u16, rows: u16) {
        let (cols, rows) = (cols.clamp(2, 500), rows.clamp(1, 300));
        if let (Some(r), Some(c)) = (NonZeroU16::new(rows), NonZeroU16::new(cols)) {
            self.parser.set_size(r, c);
            self.cols = cols;
            self.rows = rows;
            self.selection = None;
            self.generation += 1;
        }
    }

    /// Muestra salida grabada. Lo que esa salida pregunte al terminal no
    /// se contesta: no hay a quién.
    pub fn viewer_feed(&mut self, bytes: &[u8]) {
        self.feed_screen(bytes);
        self.generation += 1;
        let told = self.parser.callbacks_mut();
        told.replies.clear();
        told.marks.clear();
        told.tmux_mark = None;
        told.bell = false;
    }

    /// Columnas y filas del terminal.
    pub fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    /// Empieza a grabar la sesión en un fichero `.cast` nuevo de esa
    /// carpeta. La grabación arranca con lo que hay ahora en pantalla, para
    /// que lo que venga después tenga sentido al reproducirla.
    pub fn start_cast(&mut self, dir: &std::path::Path, name: &str) -> Result<std::path::PathBuf> {
        let mut recorder = crate::cast::Recorder::start(dir, name, self.cols, self.rows)?;
        let screen = self.parser.screen_mut();
        let saved = screen.scrollback();
        screen.set_scrollback(0);
        if !screen.contents().trim().is_empty() || screen.alternate_screen() {
            // Una aplicación a pantalla completa se dibuja en la suya.
            if screen.alternate_screen() {
                recorder.output(b"\x1b[?1049h");
            }
            recorder.output(screen.state_formatted().as_bytes());
        }
        screen.set_scrollback(saved);
        let path = recorder.path().to_path_buf();
        self.cast = Some(recorder);
        Ok(path)
    }

    /// Deja de grabar y devuelve el fichero de la grabación.
    pub fn stop_cast(&mut self) -> Option<std::path::PathBuf> {
        self.cast.take().map(|cast| cast.path().to_path_buf())
    }

    /// Texto que escribe el propio terminal (avisos, ajustes al reconectar):
    /// se muestra y, si se está grabando, se graba con lo demás.
    fn local_output(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
        if let Some(cast) = &mut self.cast {
            cast.output(bytes);
        }
    }

    /// Usa un fondo propio en lugar del del tema.
    pub fn set_backdrop(&mut self, backdrop: Option<&Backdrop>) {
        self.backdrop = backdrop.map(|b| (Arc::new(b.clone()), b.image_key()));
    }

    /// Vuelve a conectar el mismo terminal con otra conexión, conservando
    /// lo que había en pantalla, el historial y el registro.
    pub fn restart(&mut self, backend: TermBackend, message: &str) {
        let _ = self.backend.cmd.send(TermCmd::Close);
        self.backend = backend;
        self.state = ConnState::Connecting;
        self.was_connected = false;
        self.ssh = None;
        self.monitor = None;
        self.tunnels.clear();
        self.carried = None;
        self.mouse_down = None;
        self.shell.reset();
        self.watch = None;
        self.parser.callbacks_mut().new_shell = true;
        self.tmux.restarted();
        // La shell de root de la conexión anterior ya no existe.
        self.root_reset();
        self.placed = false;
        // Lo que la conexión anterior dejara a medias no sigue en la nueva.
        self.extras.splitter.reset();
        self.extras.links.close();
        self.extras.images.kitty.abort();
        if let Some(tracker) = &mut self.tracker {
            tracker.reset();
        }
        // La aplicación que hubiera a pantalla completa ya no existe: se
        // sale de la pantalla alternativa y se restablecen los modos.
        if self.parser.screen().alternate_screen() {
            self.local_output(b"\x1b[?1049l");
        }
        self.local_output(b"\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1l\x1b[?2004l\x1b[0m");
        self.note(33, message);
        if let Some(log) = &mut self.log {
            log.note(message);
        }
        // La conexión nueva arranca con el tamaño inicial: se le comunica
        // el real en el siguiente fotograma.
        let _ = self.backend.cmd.send(TermCmd::Resize {
            cols: self.cols,
            rows: self.rows,
        });
    }

    /// Devuelve si ha llegado salida y si ha sonado la campana desde la
    /// última llamada.
    pub fn take_activity(&mut self) -> (bool, bool) {
        let bell = std::mem::take(&mut self.parser.callbacks_mut().bell);
        (std::mem::take(&mut self.activity), bell)
    }

    /// Carpeta de trabajo de la shell, si esta la anuncia (con OSC 7 o en
    /// el título de la ventana). Puede empezar por `~`.
    pub fn working_dir(&self) -> Option<String> {
        let told = self.parser.callbacks();
        told.cwd.clone().or_else(|| dir_from_title(&told.title))
    }

    /// De qué shell es esa carpeta: el número cambia cuando el terminal se ha
    /// reconectado y la nueva dice la suya.
    pub fn shell_number(&self) -> u32 {
        self.parser.callbacks().shells
    }

    /// Texto visible actualmente (útil para pruebas y para copiar todo).
    pub fn contents(&self) -> String {
        self.parser.screen().contents()
    }

    pub fn request_focus(&mut self) {
        self.want_focus = true;
    }

    /// Ya no pide el teclado (lo pide al abrirse, y también el selector de
    /// tmux): se está usando otro.
    pub fn yield_focus(&mut self) {
        self.want_focus = false;
    }

    /// Aún no se ha enseñado nunca (se reabrió sin ser la pestaña activa).
    pub fn is_unseen(&self) -> bool {
        self.decor.is_none()
    }

    /// Ha pedido el teclado y aún no se ha pintado para tomarlo.
    pub fn awaits_focus(&self) -> bool {
        self.want_focus
    }

    /// Una línea de GodRemote en el terminal («Conectando a…», un error). Con
    /// el modo presentación se ve sin los nombres; a la grabación va entera,
    /// como lo demás que se guarda en un fichero.
    fn note(&mut self, color: u8, text: &str) {
        let line = |text: &str| format!("\r\x1b[{color}m{text}\x1b[0m\r\n");
        let shown = line(&crate::mask::foreign(text));
        self.parser.process(shown.as_bytes());
        if let Some(cast) = &mut self.cast {
            cast.output(line(text).as_bytes());
        }
        self.generation += 1;
    }

    /// Enlaces y resaltado de lo que se ve ahora. Solo se recalculan cuando
    /// cambia la pantalla, o para terminar lo que quedó a medias.
    fn decor(&mut self, rules: &Compiled) -> Arc<Decor> {
        let screen = self.parser.screen();
        let key = (
            self.generation,
            screen.scrollback(),
            self.rows,
            self.cols,
            rules.stamp(),
        );
        if let Some((cached, decor)) = &self.decor
            && *cached == key
            && decor.pending.is_none()
        {
            return decor.clone();
        }
        // Lo de esto mismo que quedó a medias, si es el caso.
        let half = self
            .decor
            .take_if(|(cached, _)| *cached == key)
            .map(|(_, decor)| Arc::unwrap_or_clone(decor));
        let resuming = half.is_some();
        let mut clock = Clock::default();
        let mut decor = decorate(screen, self.rows, self.cols, rules, half, &mut clock);
        self.overruns.note(rules, &clock);
        if rules.links && !resuming {
            self.explicit_links(&mut decor);
        }
        let decor = Arc::new(decor);
        self.decor = Some((key, decor.clone()));
        decor
    }

    /// Procesa los eventos pendientes de la shell.
    pub fn poll(&mut self) {
        let picking = self.tmux.picker.is_some();
        while let Ok(ev) = self.backend.events.try_recv() {
            match ev {
                TermEvent::Status(s) => self.note(33, &s),
                TermEvent::Connected(handle) => {
                    self.ssh = handle;
                    self.state = ConnState::Connected;
                    self.was_connected = true;
                    // Con tmux, solo si la sesión es nueva: lo dirá la orden
                    // de enganche.
                    if !self.on_connect.is_empty() && !self.tmux.awaiting() && !self.placed {
                        self.login_wait = Some((std::time::Instant::now(), None));
                    }
                }
                TermEvent::Data(data) => {
                    if let Some(log) = &mut self.log {
                        log.feed(&data);
                    }
                    // (La grabación la hace `feed_screen`, sin lo que el
                    // servidor copie al portapapeles.)
                    self.activity |= !data.is_empty();
                    let mut rest: &[u8] = &data;
                    if let Some(at) = self.tracker.as_ref().and_then(|t| t.echo_end(&data)) {
                        // Aquí termina el eco de un Intro: antes de que la
                        // salida de la orden mueva el cursor, se lee de la
                        // pantalla la orden que se acaba de ejecutar.
                        self.feed_screen(&data[..at]);
                        rest = &data[at..];
                        let readable = !self.parser.screen().alternate_screen();
                        let (before, after) = cursor_line(self.parser.screen_mut());
                        let command = self
                            .tracker
                            .as_mut()
                            .and_then(|t| t.resolve(&format!("{before}{after}"), readable));
                        if let Some(command) = command
                            && self.signals.len() < MAX_PENDING_SIGNALS
                        {
                            self.signals.push(Signal::Command(command));
                        }
                    }
                    self.feed_screen(rest);
                    self.generation += 1;
                    // Lo que la aplicación haya preguntado al terminal se
                    // contesta sin pasar por el teclado (ni por la difusión).
                    for reply in std::mem::take(&mut self.parser.callbacks_mut().replies) {
                        let _ = self.backend.cmd.send(TermCmd::Input(reply));
                    }
                    if let Some((_, last_output)) = &mut self.login_wait {
                        *last_output = Some(std::time::Instant::now());
                    }
                    // «⬆ Elevar a root»: lo que contesta sudo.
                    self.root_output(&data);
                    let now = std::time::Instant::now();
                    if let Some(watch) = &mut self.watch {
                        watch.feed(&data, now);
                    }
                    self.shell.output(now);
                    for (mark, at, prompt) in std::mem::take(&mut self.parser.callbacks_mut().marks)
                    {
                        if let Some(tracker) = &mut self.tracker {
                            tracker.mark(&mark, prompt);
                        }
                        if let Some(done) = self.shell.mark(&mark, at) {
                            self.command_done(done);
                        }
                    }
                    if let Some((created, tty)) = self.parser.callbacks_mut().tmux_mark.take()
                        && self.tmux.marked(created, &tty)
                    {
                        self.tmux_happened(vec![crate::tmux::Happened::Created]);
                    }
                }
                TermEvent::SaveSecrets(s) => self.secrets_to_save.extend(s),
                TermEvent::Tunnel { index, status } => {
                    if let crate::tunnels::TunnelStatus::Failed(e) = &status {
                        self.note(31, &trf!("Túnel {n}: {e}", n = index + 1, e));
                    }
                    if self.tunnels.len() <= index {
                        self.tunnels.resize(index + 1, None);
                    }
                    self.tunnels[index] = Some(status);
                }
                // (De los que no se pudieron abrir ya avisó la primera.)
                TermEvent::Tunnels(running) => {
                    let running = running.into_iter().map(|(t, status)| (t, Some(status)));
                    let (carried, statuses) = running.unzip();
                    self.carried = Some(carried);
                    self.tunnels = statuses;
                }
                TermEvent::Carrier(connection) => self.set_carrier(connection),
                TermEvent::Tmux(event) => {
                    if let Some(note) = self.tmux.event(event) {
                        self.note(33, &note);
                    }
                }
                TermEvent::Closed(err) => {
                    match &err {
                        Some(e) => self.note(31, &trf!("Error: {e}", e)),
                        None => self.note(33, tr("[Sesión finalizada]")),
                    }
                    if let Some(log) = &mut self.log {
                        match &err {
                            Some(e) => log.note(&format!("Conexión cerrada: {e}")),
                            None => log.note("Sesión finalizada"),
                        }
                    }
                    self.ssh = None;
                    self.monitor = None;
                    self.tunnels.clear();
                    self.carried = None;
                    self.login_wait = None;
                    self.root_reset();
                    self.tmux.closed();
                    self.shell.reset();
                    self.extras.splitter.reset();
                    self.extras.links.close();
                    self.extras.images.kitty.abort();
                    if let Some(tracker) = &mut self.tracker {
                        tracker.reset();
                    }
                    self.state = ConnState::Closed(err);
                }
            }
        }
        let happened = self.tmux.poll();
        self.tmux_happened(happened);
        // El selector de tmux que se acaba de abrir se maneja con el teclado.
        if !picking && self.tmux.picker.is_some() {
            self.want_focus = true;
        }
        // Un Intro cuyo eco no ha llegado en un buen rato ya no se espera.
        if let Some(tracker) = &mut self.tracker {
            tracker.expire(std::time::Instant::now());
        }
        // Sin marcadores de la shell: tras un silencio se mira si el cursor
        // ha vuelto a un indicador, es decir, si la orden ha terminado.
        if self.long_command.is_some() {
            let parser = &mut self.parser;
            // El último indicador que se vio, si se siguen las órdenes.
            let known = self.tracker.as_ref().and_then(|t| t.last_prompt());
            let done = self.shell.quiet_check(std::time::Instant::now(), || {
                if parser.screen().alternate_screen() {
                    return false;
                }
                let (before, after) = cursor_line(parser.screen_mut());
                crate::shell_marks::looks_like_prompt(&before, &after, known)
            });
            if let Some(done) = done {
                self.command_done(done);
            }
        }
        // Órdenes de conexión: cuando la shell ha terminado de saludar (o
        // si no dice nada en un rato).
        if let Some((connected, last_output)) = self.login_wait {
            let greeted = last_output.is_some_and(|at| at.elapsed() >= self.login_quiet);
            if greeted || connected.elapsed() >= LOGIN_TIMEOUT {
                self.login_wait = None;
                self.send_raw(self.on_connect.clone());
            }
        }
        // Lo que toque de «⬆ Elevar a root» (preguntar quién es la shell,
        // la contraseña que haya contestado el usuario…).
        self.root_tick();
        // Imágenes que ya se han decodificado (o no se ha podido).
        self.tick_images();
    }

    /// Órdenes que se envían solas cada vez que la sesión conecta.
    pub fn set_on_connect(&mut self, bytes: Vec<u8>) {
        self.on_connect = bytes;
    }

    /// Hace lo que pide lo ocurrido con tmux.
    fn tmux_happened(&mut self, happened: Vec<crate::tmux::Happened>) {
        for what in happened {
            match what {
                crate::tmux::Happened::Error(text) => self.notices.push(text),
                // Una sesión de tmux recién creada: tocan las órdenes al
                // conectar (en una que ya existía no se envían nunca).
                crate::tmux::Happened::Created if !self.on_connect.is_empty() => {
                    self.login_wait = Some((std::time::Instant::now(), None));
                }
                crate::tmux::Happened::Created => {}
            }
        }
    }

    /// Contesta al selector de sesiones de tmux (lo usan las pruebas y el
    /// propio selector).
    pub fn tmux_choose(&mut self, choice: crate::tmux::Choice) {
        let happened = self
            .tmux
            .answer(choice, self.ssh.as_ref(), self.cols, self.rows);
        self.tmux_happened(happened);
        self.want_focus = true;
    }

    /// Hay órdenes de conexión a la espera de enviarse: conviene volver a
    /// mirar pronto.
    pub fn is_waiting_login(&self) -> bool {
        self.login_wait.is_some()
    }

    /// Una orden ha terminado: se avisa a la aplicación si ha durado lo
    /// bastante.
    fn command_done(&mut self, done: Finished) {
        if self.long_command.is_some_and(|min| done.duration >= min)
            && self.signals.len() < MAX_PENDING_SIGNALS
        {
            self.signals.push(Signal::CommandDone(done));
        }
    }

    /// Evalúa los disparadores sobre la salida recibida desde la última
    /// llamada, envía lo que las reglas manden enviar y devuelve las que se
    /// han disparado. `in_scope` dice si una regla con ese ámbito vale para
    /// este terminal. La aplicación lo llama en cada fotograma.
    pub fn run_triggers(
        &mut self,
        rules: &crate::triggers::Compiled,
        in_scope: &dyn Fn(&crate::triggers::Scope) -> bool,
    ) -> Vec<crate::triggers::Fired> {
        self.long_command = rules.long_command.threshold();
        if rules.is_idle() {
            self.watch = None;
            return vec![];
        }
        let Some(watch) = &mut self.watch else {
            // Desde ahora, la salida que llegue pasa por el vigilante.
            self.watch = Some(Default::default());
            return vec![];
        };
        let full_screen = self.parser.screen().alternate_screen();
        let (before, after) = cursor_line(self.parser.screen_mut());
        let mut fired = watch.evaluate(
            rules,
            in_scope,
            &format!("{before}{after}"),
            full_screen,
            std::time::Instant::now(),
        );
        for rule in &mut fired {
            match rule.send.clone() {
                Some(bytes) if self.state == ConnState::Connected => self.send_raw(bytes),
                // Sin conexión no hay a quién contestar.
                _ => rule.send = None,
            }
        }
        fired
    }

    /// Cuánto falta para que este terminal necesite atención aunque no le
    /// llegue nada: hay comprobaciones que dependen del tiempo.
    pub fn next_wake(&self) -> Option<std::time::Duration> {
        let now = std::time::Instant::now();
        let watch = self.watch.as_ref().and_then(|w| w.next_check(now));
        let shell = self.long_command.and_then(|_| self.shell.next_check(now));
        match (watch, shell) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Envía bytes a la shell sin registrarlos en la macro en curso.
    fn send_raw(&mut self, data: Vec<u8>) {
        if self.state == ConnState::Connected && !data.is_empty() {
            self.parser.screen_mut().set_scrollback(0);
            let now = std::time::Instant::now();
            // Lo que se envía vuelve como eco: los disparadores no lo miran.
            if let Some(watch) = &mut self.watch {
                watch.note_sent(&data, now);
            }
            // Un Intro en la shell es una orden que empieza.
            if data.contains(&b'\r') && !self.parser.screen().alternate_screen() {
                self.shell.enter(now);
            }
            let _ = self.backend.cmd.send(TermCmd::Input(data));
        }
    }

    /// Lo que el usuario envía pasa antes por el seguimiento de órdenes,
    /// que así sabe qué había en la línea al empezar a teclear y cuándo se
    /// pulsa Intro.
    fn track_input(&mut self, data: &[u8]) {
        if self.state != ConnState::Connected {
            return;
        }
        let Some(tracker) = &mut self.tracker else {
            return;
        };
        // Con una aplicación a pantalla completa, o con una orden en marcha
        // según los marcadores de la shell, lo tecleado no es para la shell.
        let at_prompt = !self.parser.screen().alternate_screen()
            && !(self.shell.is_integrated() && self.shell.is_running());
        let parser = &mut self.parser;
        tracker.input(
            data,
            at_prompt,
            || cursor_line(parser.screen_mut()).0,
            std::time::Instant::now(),
        );
    }

    /// Envía entrada de teclado (se graba si hay una macro en curso).
    fn send(&mut self, data: Vec<u8>) {
        if self.state == ConnState::Connected
            && let Some(rec) = &mut self.recording
        {
            rec.extend_from_slice(&data);
        }
        self.track_input(&data);
        self.root_input(&data);
        self.send_raw(data);
    }

    /// Envía una secuencia de teclas ya preparada (macros).
    pub fn send_macro(&mut self, bytes: Vec<u8>) {
        self.track_input(&bytes);
        self.root_input(&bytes);
        self.send_raw(bytes);
    }

    /// Hay una aplicación ocupando el terminal (un editor, `htop`…): lo
    /// que se teclee no es para la shell.
    pub fn in_alternate_screen(&self) -> bool {
        self.parser.screen().alternate_screen()
    }

    /// Abre la barra de búsqueda (o le devuelve el foco).
    pub fn open_search(&mut self) {
        let search = self.search.get_or_insert_with(Search::default);
        search.focus = true;
    }

    pub fn is_searching(&self) -> bool {
        self.search.is_some()
    }

    fn close_search(&mut self) {
        self.search = None;
        self.want_focus = true;
    }

    /// Todas las líneas del terminal, de la más antigua a la última: el
    /// historial y la pantalla.
    fn history_lines(&mut self) -> Vec<Vec<char>> {
        let saved = self.parser.screen().scrollback();
        self.parser.screen_mut().set_scrollback(usize::MAX);
        let max = self.parser.screen().scrollback();
        let rows = self.rows as usize;
        let total = max + rows;
        let mut lines: Vec<Vec<char>> = Vec::with_capacity(total);
        let mut offset = max;
        loop {
            self.parser.screen_mut().set_scrollback(offset);
            // Esta página cubre las líneas [total - rows - offset, total - offset).
            let first = total - rows - offset;
            let page: Vec<String> = self.parser.screen().rows(0, self.cols).collect();
            for line in page.into_iter().skip(lines.len().saturating_sub(first)) {
                lines.push(line.chars().collect());
            }
            if offset == 0 {
                break;
            }
            offset = offset.saturating_sub(rows);
        }
        self.parser.screen_mut().set_scrollback(saved);
        lines
    }

    /// Salta a la coincidencia anterior (más antigua) o a la siguiente y
    /// desplaza el historial para que se vea.
    fn search_step(&mut self, older: bool) {
        let Some(query) = self.search.as_ref().map(|s| s.query.to_lowercase()) else {
            return;
        };
        let needle: Vec<char> = query.chars().collect();
        let lines = self.history_lines();
        let total_lines = lines.len();
        // (línea desde abajo, columna), de la más antigua a la más reciente.
        let matches: Vec<(usize, usize)> = lines
            .iter()
            .enumerate()
            .flat_map(|(i, line)| {
                find_all(line, &needle)
                    .into_iter()
                    .map(move |col| (total_lines - 1 - i, col))
            })
            .collect();
        let rows = self.rows as usize;
        let Some(search) = &mut self.search else {
            return;
        };
        if matches.is_empty() {
            search.current = None;
            search.position = (0, 0);
            return;
        }
        let index = match search
            .current
            .and_then(|c| matches.iter().position(|m| *m == c))
        {
            Some(i) if older => (i + matches.len() - 1) % matches.len(),
            Some(i) => (i + 1) % matches.len(),
            // Sin posición previa se empieza por la más reciente.
            None => matches.len() - 1,
        };
        let current = matches[index];
        search.current = Some(current);
        search.position = (index + 1, matches.len());
        // La línea encontrada, hacia el centro de la pantalla.
        let offset = current.0.saturating_sub(rows / 2);
        self.parser.screen_mut().set_scrollback(offset);
    }

    /// Coincidencias de la búsqueda en las filas visibles: por fila, los
    /// tramos de columnas [inicio, fin) y si es la coincidencia actual.
    fn visible_matches(&self, rows: u16, cols: u16) -> Vec<Vec<(u16, u16, bool)>> {
        let mut out = vec![vec![]; rows as usize];
        let Some(search) = &self.search else {
            return out;
        };
        let needle: Vec<char> = search.query.to_lowercase().chars().collect();
        if needle.is_empty() {
            return out;
        }
        let screen = self.parser.screen();
        let offset = screen.scrollback();
        for row in 0..rows {
            // Texto de la fila y la columna de cada carácter (los de ancho
            // doble ocupan dos columnas).
            let mut chars = vec![];
            let mut columns = vec![];
            for col in 0..cols {
                let Some(cell) = screen.cell(row, col) else {
                    continue;
                };
                if cell.is_wide_continuation() {
                    continue;
                }
                let contents = cell.contents();
                chars.push(contents.chars().next().unwrap_or(' '));
                columns.push(col);
            }
            let from_bottom = offset + (rows - 1 - row) as usize;
            for start in find_all(&chars, &needle) {
                let end = start + needle.len();
                let first = columns[start];
                let last = columns.get(end).copied().unwrap_or(cols);
                let current = search.current == Some((from_bottom, start));
                out[row as usize].push((first, last, current));
            }
        }
        out
    }

    /// Entrada del usuario en este terminal: se aplica y, si hay difusión,
    /// se anota para los demás.
    fn input(&mut self, input: TermInput) {
        self.apply_input(&input);
        if let Some(mirror) = &mut self.mirror {
            mirror.push(input);
        }
    }

    /// Aplica una entrada (propia o difundida desde otro terminal),
    /// traduciéndola según el estado de este terminal.
    pub fn apply_input(&mut self, input: &TermInput) {
        match input {
            TermInput::Bytes(bytes) => self.send(bytes.clone()),
            TermInput::Key(key, modifiers) => {
                let app_cursor = self.parser.screen().application_cursor();
                if let Some(bytes) = key_bytes(*key, *modifiers, app_cursor) {
                    self.send(bytes);
                }
            }
            TermInput::Paste(text) => self.paste(text),
        }
    }

    pub fn is_connected(&self) -> bool {
        self.state == ConnState::Connected
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    pub fn start_recording(&mut self) {
        self.recording = Some(vec![]);
    }

    /// Termina la grabación y devuelve lo tecleado.
    pub fn stop_recording(&mut self) -> Vec<u8> {
        self.recording.take().unwrap_or_default()
    }

    /// Pegado hecho por el usuario: si son varias líneas se pregunta antes,
    /// porque en una shell cada una se ejecutaría según llega.
    fn user_paste(&mut self, text: String) {
        if self.viewer {
            // En una reproducción no hay dónde pegar.
            return;
        }
        if PASTE_GUARD.load(std::sync::atomic::Ordering::Relaxed) && is_multiline(&text) {
            self.pending_paste = Some(text);
        } else {
            self.input(TermInput::Paste(text));
        }
    }

    /// Hay un pegado a la espera de confirmación.
    pub fn is_confirming_paste(&self) -> bool {
        self.pending_paste.is_some()
    }

    /// Resuelve el pegado pendiente: lo envía o lo descarta.
    fn resolve_paste(&mut self, accept: bool) {
        if let Some(text) = self.pending_paste.take()
            && accept
        {
            self.input(TermInput::Paste(text));
        }
        self.want_focus = true;
    }

    /// Diálogo de confirmación del pegado de varias líneas.
    fn paste_dialog(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let Some(text) = &self.pending_paste else {
            return;
        };
        let lines: Vec<&str> = text.lines().collect();
        // (Con otra pregunta delante, las teclas son suyas.)
        let ours = ui.memory(|m| m.top_modal_layer().is_none());
        let (accept_key, cancel_key) = ui.input_mut(|i| {
            (
                ours && i.consume_key(egui::Modifiers::NONE, Key::Enter),
                ours && i.consume_key(egui::Modifiers::NONE, Key::Escape),
            )
        });
        let mut decision = if cancel_key {
            Some(false)
        } else if accept_key {
            Some(true)
        } else {
            None
        };
        let width = 520.0_f32.min(rect.width() - 24.0).max(200.0);
        egui::Area::new(ui.scope_id().with("paste_confirm"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(
                rect.center().x - width / 2.0,
                rect.top() + (rect.height() * 0.18).min(90.0),
            ))
            .show(ui.ctx(), |ui| {
                egui::Frame::window(ui.style()).show(ui, |ui| {
                    ui.set_width(width);
                    ui.colored_label(
                        crate::theme::warn_color(),
                        trf!(
                            "⚠ Vas a pegar {lines} líneas ({chars} caracteres)",
                            lines = lines.len(),
                            chars = text.chars().count()
                        ),
                    );
                    ui.weak(tr(
                        "En una shell, cada línea se ejecuta según llega. Revisa lo que hay \
                         en el portapapeles antes de enviarlo.",
                    ));
                    egui::Frame::NONE
                        .fill(ui.visuals().extreme_bg_color)
                        .inner_margin(6.0)
                        .show(ui, |ui| {
                            egui::ScrollArea::both()
                                .max_height(170.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    const SHOWN: usize = 12;
                                    for line in lines.iter().take(SHOWN) {
                                        let line: String = line.chars().take(200).collect();
                                        ui.add(
                                            egui::Label::new(egui::RichText::new(line).monospace())
                                                .wrap_mode(egui::TextWrapMode::Extend),
                                        );
                                    }
                                    if lines.len() > SHOWN {
                                        ui.weak(trf!(
                                            "… y {n} líneas más",
                                            n = lines.len() - SHOWN
                                        ));
                                    }
                                });
                        });
                    ui.horizontal(|ui| {
                        if ui.button(tr("Pegar")).clicked() {
                            decision = Some(true);
                        }
                        if ui.button(tr("Cancelar")).clicked() {
                            decision = Some(false);
                        }
                        ui.weak(tr("Intro pega · Esc cancela"));
                    });
                });
            });
        if let Some(accept) = decision {
            self.resolve_paste(accept);
        }
    }

    pub fn paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        if self.parser.screen().bracketed_paste() {
            // Se eliminan los ESC para que el texto no pueda cerrar el modo.
            let clean = text.replace('\x1b', "");
            self.send(format!("\x1b[200~{clean}\x1b[201~").into_bytes());
        } else {
            self.send(text.into_bytes());
        }
    }

    pub fn close(&mut self) {
        let _ = self.backend.cmd.send(TermCmd::Close);
    }

    /// Se ha pedido «Abrir SFTP» desde el menú del terminal (lo recoge la
    /// aplicación, que sabe abrirlo sobre esta misma conexión).
    pub fn take_sftp_request(&mut self) -> bool {
        std::mem::take(&mut self.sftp_requested)
    }

    /// Se ha pedido «🌐 Navegador» desde el menú del terminal (lo recoge la
    /// aplicación, que abre el navegador tunelizado sobre esta conexión).
    pub fn take_browser_request(&mut self) -> bool {
        std::mem::take(&mut self.browser_requested)
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        if cols == self.cols && rows == self.rows {
            return;
        }
        let (Some(r), Some(c)) = (NonZeroU16::new(rows), NonZeroU16::new(cols)) else {
            return;
        };
        self.cols = cols;
        self.rows = rows;
        self.parser.set_size(r, c);
        self.selection = None;
        if let Some(cast) = &mut self.cast {
            cast.resize(cols, rows);
        }
        let _ = self.backend.cmd.send(TermCmd::Resize { cols, rows });
    }

    /// Zoom de esta pestaña, en porcentaje del tamaño de letra del tema.
    pub fn zoom_percent(&self) -> u32 {
        let base = crate::theme::terminal_palette().font_size;
        notice::percent(base, (base + self.font_delta).clamp(FONT_MIN, FONT_MAX))
    }

    /// Cambia el zoom de esta pestaña `steps` pasos (de un punto cada uno)
    /// y lo dice encima del terminal.
    pub fn zoom_by(&mut self, steps: f32, now: f64) {
        self.font_delta = (self.font_delta + steps).clamp(ZOOM_MIN, ZOOM_MAX);
        self.announce_zoom(now);
    }

    /// Vuelve al tamaño del tema (100 %).
    pub fn zoom_reset(&mut self, now: f64) {
        self.font_delta = 0.0;
        self.zoom_accum = 0.0;
        self.announce_zoom(now);
    }

    fn announce_zoom(&mut self, now: f64) {
        let text = notice::zoom_text(self.zoom_percent());
        self.notice.show(text, now);
    }

    /// Recordatorio de que el menú del terminal sale con Mayús + clic
    /// derecho mientras la aplicación remota tiene cogido el ratón (vim,
    /// nano, mc…). El clic sigue siendo de la aplicación.
    fn mouse_menu_hint(&mut self, now: f64) {
        if self.mouse_hints == 0 {
            return;
        }
        self.mouse_hints -= 1;
        self.notice
            .show(tr("Mayús + clic derecho para el menú del terminal"), now);
    }

    /// Tamaño de letra con el que la grabación que se reproduce cabe entera
    /// en el hueco disponible (nunca mayor que el del tema).
    fn fitting_font_size(&self, ui: &egui::Ui, palette: &TermPalette, size: f32) -> f32 {
        let avail = ui.available_size();
        let ppp = ui.ctx().pixels_per_point();
        let needed = |size: f32| -> Vec2 {
            let font = FontId::monospace(size);
            let (glyph_w, row_h) =
                ui.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
            Vec2::new(
                self.cols as f32 * whole_pixels(glyph_w + palette.letter_spacing, ppp),
                self.rows as f32 * whole_pixels(row_h * palette.line_height, ppp),
            ) + Vec2::splat(2.0 * palette.padding)
        };
        const SMALLEST: f32 = 4.0;
        let full = needed(size);
        let scale = (avail.x / full.x).min(avail.y / full.y);
        if !scale.is_finite() || scale >= 1.0 {
            return size;
        }
        // Una primera estimación proporcional y, si aún no cabe, a la baja.
        let mut size = ((size * scale * 2.0).floor() / 2.0).clamp(SMALLEST, size);
        while size > SMALLEST {
            let wanted = needed(size);
            if wanted.x <= avail.x && wanted.y <= avail.y {
                break;
            }
            size = (size - 0.5).max(SMALLEST);
        }
        size
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.poll();

        let palette = crate::theme::terminal_palette();
        let mut font_size = (palette.font_size + self.font_delta).clamp(FONT_MIN, FONT_MAX);
        if self.viewer {
            font_size = self.fitting_font_size(ui, &palette, font_size);
        }
        let font = FontId::monospace(font_size);
        let (glyph_w, narrow_w, row_h) = ui.fonts_mut(|f| {
            (
                f.glyph_width(&font, 'M'),
                f.glyph_width(&font, 'i'),
                f.row_height(&font),
            )
        });
        // Con una letra que no es de ancho fijo cada carácter se coloca en
        // su celda; si no, las columnas no cuadrarían.
        let per_cell = palette.letter_spacing != 0.0 || (glyph_w - narrow_w).abs() > 0.01;
        // El interlineado y la separación entre letras del tema agrandan la
        // celda; el texto se centra verticalmente en ella. La celda cae en un
        // número entero de píxeles de la pantalla (véase `whole_pixels`).
        let ppp = ui.ctx().pixels_per_point();
        let letter_spacing = palette.letter_spacing;
        let cell_w = whole_pixels(glyph_w + letter_spacing, ppp);
        let cell_h = whole_pixels(row_h * palette.line_height, ppp);
        let text_dy = ((cell_h - row_h) / 2.0).round_to_pixels(ppp);
        // Lo que hay que sumar a cada letra de un trozo de texto para que
        // avance exactamente una celda, ahora que la celda no es el avance
        // de la fuente; sin esto el texto de un trozo largo se iría yendo de
        // su columna.
        let run_spacing = cell_w - glyph_w;
        // Las imágenes se miden en píxeles de la pantalla.
        self.images_frame(ui.ctx(), cell_w * ppp, cell_h * ppp);

        let avail = ui.available_size();
        let pad = palette.padding;
        let (rect, response, cols, rows) = if self.viewer {
            // Una grabación tiene su tamaño: se ocupa solo lo que pide.
            let wanted = Vec2::new(
                self.cols as f32 * cell_w + 2.0 * pad,
                self.rows as f32 * cell_h + 2.0 * pad,
            );
            let (rect, response) = named_area(ui, self.id, wanted.min(avail));
            (rect, response, self.cols, self.rows)
        } else {
            let (rect, response) = named_area(ui, self.id, avail);
            let cols = (((rect.width() - 2.0 * pad) / cell_w).floor() as i32).clamp(2, 500) as u16;
            let rows = (((rect.height() - 2.0 * pad) / cell_h).floor() as i32).clamp(1, 300) as u16;
            self.resize(cols, rows);
            (rect, response, cols, rows)
        };

        // El origen, también en un píxel entero: así la rejilla entera (los
        // fondos, la selección, el cursor y las imágenes) cae donde la
        // pantalla la puede pintar sin medios píxeles.
        let origin = (rect.min + Vec2::splat(pad)).round_to_pixels(ppp);
        let cells = selection::Grid {
            origin,
            cell: Vec2::new(cell_w, cell_h),
            rows,
            cols,
        };
        let to_cell = |pos: Pos2| cells.cell_at(pos);
        // Lo que se haya caído del historial o de la pantalla ya no está
        // seleccionado.
        self.forget_lost_selection();

        // --- Foco y ratón -------------------------------------------------
        // Atajos de copiar y pegar, buscar…, y lo que hacen los botones.
        let keymap = crate::keymap::current();
        let now = ui.input(|i| i.time);
        if self.want_focus || response.clicked() || response.drag_started() {
            response.request_focus();
            self.want_focus = false;
        }
        if std::mem::take(&mut self.refocus_after_menu) && ui.memory(|m| m.focused().is_none()) {
            response.request_focus();
        }
        // Si la aplicación remota pide el ratón (htop, mc, vim…) se le envían
        // los eventos; con Mayús pulsada se vuelve a la selección local.
        let mouse_mode = self.parser.screen().mouse_protocol_mode();
        let mouse_encoding = self.parser.screen().mouse_protocol_encoding();
        let app_uses_mouse =
            mouse_mode != vt100::MouseProtocolMode::None && self.state == ConnState::Connected;
        let app_mouse = app_uses_mouse && !ui.input(|i| i.modifiers.shift);
        // La pulsación del botón izquierdo, si la hay, para los enlaces.
        let mut link_press = None;
        if app_mouse {
            // (Lo seleccionado con Mayús se queda hasta que se pulse en la
            // aplicación: así se puede copiar después de soltar Mayús.)
            let over = response.contains_pointer();
            for event in ui.input(|i| i.events.clone()) {
                match event {
                    Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers,
                    } => {
                        let code = match button {
                            egui::PointerButton::Primary => 0,
                            egui::PointerButton::Middle => 1,
                            egui::PointerButton::Secondary => 2,
                            _ => continue,
                        };
                        let (row, col) = to_cell(pos);
                        if pressed {
                            if !over || !rect.contains(pos) {
                                continue;
                            }
                            self.selection = None;
                            self.drag_end();
                            self.mouse_down = Some(code);
                            self.mouse_cell = (row, col);
                            if code == 2 {
                                // El clic derecho es suyo: se recuerda
                                // cómo sacar el menú del terminal.
                                self.mouse_menu_hint(now);
                            }
                            if code == 0 {
                                link_press = Some((pos, links::Press::Taken));
                            }
                            if let Some(r) =
                                mouse_report(mouse_encoding, code, modifiers, col, row, false)
                            {
                                self.send_raw(r);
                            }
                        } else if self.mouse_down.take().is_some()
                            && mouse_mode != vt100::MouseProtocolMode::Press
                            && let Some(r) =
                                mouse_report(mouse_encoding, code, modifiers, col, row, true)
                        {
                            self.send_raw(r);
                        }
                    }
                    Event::PointerMoved(pos) => {
                        let cell = to_cell(pos);
                        if cell == self.mouse_cell {
                            continue;
                        }
                        let code = match (mouse_mode, self.mouse_down) {
                            (vt100::MouseProtocolMode::AnyMotion, down) => {
                                (over && rect.contains(pos) || down.is_some())
                                    .then_some(down.unwrap_or(3))
                            }
                            (vt100::MouseProtocolMode::ButtonMotion, Some(down)) => Some(down),
                            _ => None,
                        };
                        if let Some(code) = code {
                            self.mouse_cell = cell;
                            let mods = ui.input(|i| i.modifiers);
                            if let Some(r) =
                                mouse_report(mouse_encoding, code + 32, mods, cell.1, cell.0, false)
                            {
                                self.send_raw(r);
                            }
                        }
                    }
                    _ => {}
                }
            }
        } else {
            self.mouse_down = None;
            // Doble clic: la palabra; triple clic: la línea. Se elige al
            // pulsar, para poder arrastrar después de palabra en palabra.
            // Mayús+clic amplía lo que ya hubiera seleccionado. (De los
            // eventos: pulsar y soltar pueden llegar en el mismo fotograma.)
            let presses: Vec<(Pos2, bool)> = ui.input(|i| {
                i.events
                    .iter()
                    .filter_map(|event| match event {
                        Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers,
                        } if rect.contains(*pos) => Some((*pos, modifiers.shift)),
                        _ => None,
                    })
                    .collect()
            });
            if response.hovered() {
                let delay = ui.ctx().options(|o| o.input_options.max_double_click_delay);
                for (pos, shift) in presses {
                    self.drag.extending = false;
                    // (Antes de que la pulsación cambie la selección.)
                    let opens = self.click_opens(ui.ctx(), shift, app_uses_mouse);
                    if shift && self.extend_selection(to_cell(pos), &keymap.word_chars) {
                        link_press = Some((pos, links::Press::Extending));
                        continue;
                    }
                    let count = self.picking.press(now, pos, delay);
                    link_press = Some((pos, links::Press::Plain { count, opens }));
                    self.pick_press(count, to_cell(pos), &keymap.word_chars);
                }
            }
            if response.drag_started()
                && let Some(pos) = response.interact_pointer_pos()
            {
                // Desde donde se pulsó, no desde donde egui se dio cuenta de
                // que era un arrastre (unos píxeles después).
                let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
                self.drag_begin(to_cell(start), pos);
            }
        }

        // --- Enlaces --------------------------------------------------------
        // Enlace bajo el puntero: se abre con un clic (o con Ctrl+clic, según
        // el ajuste; véase `links`) o desde el menú.
        let rules = crate::highlight::current();
        let grid = Rect::from_min_size(
            origin,
            Vec2::new(cols as f32 * cell_w, rows as f32 * cell_h),
        );
        let hovered_cell = (!app_mouse)
            .then(|| response.hover_pos())
            .flatten()
            .filter(|pos| grid.contains(*pos))
            .map(to_cell);
        let hovered_link = hovered_cell.and_then(|(row, col)| {
            let decor = self.decor(&rules);
            let index = decor.link_at(row, col)?;
            Some((index, links::Target::of(&decor.links[index])))
        });
        if response.secondary_clicked() {
            self.menu_link = hovered_link.as_ref().map(|(_, link)| link.clone());
            self.extras.menu_row =
                hovered_cell.map(|(row, _)| self.cell_view().view_top() + row as u64);
            self.extras.menu_image = response
                .interact_pointer_pos()
                .and_then(|pos| self.image_at(pos, origin, Vec2::new(cell_w, cell_h), grid));
        }
        if let Some((pos, press)) = link_press {
            let cell = grid.contains(pos).then(|| to_cell(pos));
            self.link_pressed(ui.ctx(), press, cell, &rules, now);
        }
        let hovered = hovered_link.as_ref().map(|(_, link)| link);
        self.links_frame(ui, &response, hovered, app_uses_mouse, now);

        let has_focus = response.has_focus();
        self.has_focus = has_focus;
        if has_focus {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                )
            });
        }

        // --- Rueda ---------------------------------------------------------
        if response.hovered() {
            // Ctrl + rueda: el zoom de esta pestaña. egui no pasa esa
            // rueda como desplazamiento, sino como un factor de zoom
            // repartido entre varios fotogramas: se suman sus logaritmos
            // y cada muesca es un paso.
            let zoom = ui.input(|i| i.zoom_delta());
            if zoom > 0.0 && zoom != 1.0 && !self.viewer {
                self.zoom_accum += zoom.ln();
                let steps = (self.zoom_accum / ZOOM_NOTCH).trunc();
                if steps != 0.0 {
                    self.zoom_accum -= steps * ZOOM_NOTCH;
                    self.zoom_by(steps.clamp(-4.0, 4.0), now);
                }
            }
            let dy = ui.input(|i| i.smooth_scroll_delta().y);
            if dy != 0.0 {
                self.scroll_accum += dy / cell_h;
                let lines = self.scroll_accum.trunc();
                if lines != 0.0 {
                    self.scroll_accum -= lines;
                    let count = (lines.abs() as usize).min(20);
                    if app_mouse {
                        // Un evento por cada ~3 líneas, como una muesca de rueda.
                        let count = count.div_ceil(3);
                        // La aplicación remota recibe la rueda.
                        let (row, col) = ui
                            .input(|i| i.pointer.hover_pos())
                            .map(to_cell)
                            .unwrap_or((0, 0));
                        let code = if lines > 0.0 { 64 } else { 65 };
                        let mods = ui.input(|i| i.modifiers);
                        for _ in 0..count {
                            if let Some(r) =
                                mouse_report(mouse_encoding, code, mods, col, row, false)
                            {
                                self.send_raw(r);
                            }
                        }
                    } else if self.parser.screen().alternate_screen() {
                        // Pantalla alternativa (less, man…): la rueda son flechas.
                        let key = if lines > 0.0 {
                            Key::ArrowUp
                        } else {
                            Key::ArrowDown
                        };
                        let app_cursor = self.parser.screen().application_cursor();
                        if let Some(bytes) = key_bytes(key, egui::Modifiers::NONE, app_cursor) {
                            self.send_raw(bytes.repeat(count));
                        }
                    } else {
                        // La selección se queda con su texto (y, si se está
                        // arrastrando, sigue al ratón: véase abajo).
                        self.scroll_view(lines as i64);
                    }
                }
            }
        }

        // --- Selección -----------------------------------------------------
        // Mientras se arrastra, el extremo sigue al ratón y, por encima o
        // por debajo de las filas, el historial se desplaza solo (también
        // con el ratón quieto o fuera de la ventana).
        if app_mouse {
            self.drag_end();
        } else {
            let pointer = response.interact_pointer_pos();
            let dt = ui.input(|i| i.stable_dt);
            if self.drag_update(&cells, pointer, dt, &keymap.word_chars) {
                ui.ctx().request_repaint();
            }
            if response.drag_stopped() {
                self.drag_end();
                self.selection_finished(&keymap).apply(ui.ctx());
            } else if response.clicked_by(egui::PointerButton::Primary) {
                // (Para egui, Intro y Espacio también son clics.)
                if self.drag.extending || self.picking_by_unit() {
                    self.selection_finished(&keymap).apply(ui.ctx());
                } else {
                    self.selection = None;
                }
                self.drag_end();
            } else if self.drag.active && !response.dragged() {
                // (La pestaña dejó de pintarse a medio arrastre, p. ej.)
                self.drag_end();
            }
        }

        // --- Teclado ------------------------------------------------------
        // (Con un pegado o un enlace por confirmar, o el selector de tmux
        // abierto, las teclas son para ellos.)
        if has_focus
            && self.pending_paste.is_none()
            && self.tmux.picker.is_none()
            && !self.is_asking_link()
        {
            let (events, mods) = ui.input(|i| (i.events.clone(), i.modifiers));
            let menu_open = egui::Popup::is_any_open(ui.ctx());
            let events = keys::past_menu(events, menu_open, self.clicks.menu_open);
            // Alt (Opción en macOS): Meta o caracteres, según el sistema y
            // el ajuste.
            let alt = crate::keymap::AltKeys::current();
            let mut typing = keys::Typing::new(mods, crate::keymap::right_ctrl_at_frame_start());
            for event in events {
                self.keyboard_event(&keymap, alt, &mut typing, event, rows, now)
                    .apply(ui.ctx());
            }
        }

        // --- Menú contextual ----------------------------------------------
        let selected = self.has_selection();
        let mut paste_request = false;
        let menu_link = self.menu_link.clone();
        let mut open_link = None;
        // Si el botón derecho pega (ajuste), el menú se abre con Ctrl+clic
        // derecho.
        let right_click = !app_mouse && response.secondary_clicked();
        // Quien ya saca el menú con Mayús mientras la aplicación remota
        // tiene el ratón no necesita que se le recuerde.
        if right_click && mouse_mode != vt100::MouseProtocolMode::None {
            self.mouse_hints = 0;
        }
        let with_ctrl = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
        let right_paste = right_click && keymap.right_click_paste && !with_ctrl;
        if right_paste {
            paste_request = true;
        }
        let first = |action| keymap.first(action);
        // (Si la aplicación remota usa el ratón, el clic derecho es suyo.
        // El menú que ya se abrió con Mayús sigue abierto aunque se suelte:
        // si no, desaparecería antes de poder elegir nada.)
        let menu_response = (!app_mouse || self.menu_was_open).then_some(&response);
        let shown = menu_response.map(|r| {
            keys::context_popup(r, right_click && !right_paste).show(|ui| {
                // Sobre una imagen: copiarla o guardarla.
                self.images_menu(ui);
                if let Some(link) = &menu_link {
                    let shown = crate::mask::foreign(&link.url);
                    if ui
                        .button(tr("🔗 Abrir enlace"))
                        .on_hover_text(&*shown)
                        .clicked()
                    {
                        open_link = Some((link.clone(), false));
                        ui.close();
                    }
                    // (Lo que es del propio servidor ya se abre por él.)
                    if self.carrier().is_some()
                        && crate::links::is_web(&link.url)
                        && !crate::links::is_own(&link.url)
                        && ui
                            .button(tr("🌐 Abrir por este servidor"))
                            .on_hover_text(tr(
                                "En el navegador que sale por este servidor: la página verá \
                                 llegar la visita desde él, no desde esta máquina",
                            ))
                            .clicked()
                    {
                        open_link = Some((link.clone(), true));
                        ui.close();
                    }
                    if ui.button(tr("Copiar enlace")).clicked() {
                        ui.ctx().copy_text(link.url.clone());
                        ui.close();
                    }
                    ui.separator();
                }
                if ui
                    .add_enabled(
                        selected,
                        egui::Button::new(tr("Copiar")).shortcut_text(first(Action::Copy)),
                    )
                    .clicked()
                {
                    // (El texto se lee ahora y no en cada fotograma: puede
                    // ser mucho historial.)
                    if let Some(text) = self.selected_text() {
                        ui.ctx().copy_text(text);
                    }
                    ui.close();
                }
                if ui
                    .add(egui::Button::new(tr("Pegar")).shortcut_text(first(Action::Paste)))
                    .clicked()
                {
                    paste_request = true;
                    ui.close();
                }
                if ui.button(tr("Copiar toda la pantalla")).clicked() {
                    ui.ctx().copy_text(self.parser.screen().contents());
                    ui.close();
                }
                if ui.button(tr("Limpiar historial")).clicked() {
                    self.clear_history();
                    ui.close();
                }
                // Sobre la conexión SSH de este terminal, mientras siga viva.
                if self.offers_console() {
                    ui.separator();
                    self.console_requested |= another::menu_entry(ui);
                }
                if self.ssh.is_some() {
                    if ui
                        .button(tr("📂 Abrir SFTP"))
                        .on_hover_text(tr("Explorar ficheros sobre esta misma conexión"))
                        .clicked()
                    {
                        self.sftp_requested = true;
                        ui.close();
                    }
                    if ui
                        .button(tr("🌐 Navegador"))
                        .on_hover_text(tr(
                            "Abre el navegador de esta máquina con todo su tráfico por este \
                             servidor: en él, localhost es el del servidor",
                        ))
                        .clicked()
                    {
                        self.browser_requested = true;
                        ui.close();
                    }
                }
                self.integration_menu(ui);
            })
        });
        // Al cerrarse el menú (por una entrada o pulsando fuera), el teclado
        // vuelve al terminal sin tener que pulsar en él.
        let menu_open = matches!(shown, Some(Some(_)));
        if self.menu_was_open && !menu_open {
            self.refocus_after_menu = true;
            ui.ctx().request_repaint();
        }
        self.menu_was_open = menu_open;
        self.note_open_menus(ui.ctx());
        if let Some((link, by_server)) = open_link {
            self.open_link(ui.ctx(), link, by_server);
        }
        if self.console_requested {
            // (La abre la ventana principal, aunque este vaya en otra.)
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
        self.save_image_dialog();
        if paste_request {
            // El portapapeles se pide al sistema; llega como Event::Paste.
            self.request_paste(now).apply(ui.ctx());
            self.want_focus = true;
        }

        // --- Dibujo -------------------------------------------------------
        if !ui.is_rect_visible(rect) {
            return;
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, palette.background);
        match &self.backdrop {
            Some((backdrop, key)) => backdrop.paint(&painter, rect, *key, palette.foreground),
            None => {
                palette
                    .backdrop
                    .paint(&painter, rect, palette.backdrop_key, palette.foreground)
            }
        }
        // Las imágenes (sixel, kitty, iTerm2), por debajo del texto.
        self.paint_images(
            &painter,
            origin,
            Vec2::new(cell_w, cell_h),
            grid,
            palette.background,
        );

        let selection = self.selection_ordered();
        let view_top = self.cell_view().view_top();
        let in_selection = |row: u16, col: u16| -> bool {
            let point = (view_top + row as u64, col);
            selection.is_some_and(|(s, e)| point >= s && point <= e)
        };

        // Coincidencias de la búsqueda, por debajo del texto.
        let warn = crate::theme::warn_color();
        for (row, spans) in self.visible_matches(rows, cols).iter().enumerate() {
            let y = origin.y + row as f32 * cell_h;
            for (start, end, current) in spans {
                let span = Rect::from_min_max(
                    Pos2::new(origin.x + *start as f32 * cell_w, y),
                    Pos2::new(origin.x + *end as f32 * cell_w, y + cell_h),
                );
                let alpha = if *current { 0.75 } else { 0.3 };
                painter.rect_filled(span, 2.0, warn.gamma_multiply(alpha));
            }
        }

        let decor = self.decor(&rules);
        if decor.pending.is_some() {
            // Lo que falta por resaltar, en el fotograma siguiente.
            ui.ctx().request_repaint();
        }
        let screen = self.parser.screen();
        // Colores de cada celda de la fila (`None`: la continuación de una
        // de ancho doble). Se resuelven una vez y se pintan en dos vueltas,
        // antes todos los fondos y después todo el texto: pintados a la vez,
        // el fondo de un tramo largo tapaba el texto de los tramos de color
        // que hubieran terminado antes.
        let mut colors: Vec<Option<(Color32, Color32)>> = Vec::with_capacity(cols as usize);
        for row in 0..rows {
            let y = origin.y + row as f32 * cell_h;
            // Fondo: tramos consecutivos del mismo color.
            let mut bg_run: Option<(u16, Color32)> = None;
            // Texto: tramos ASCII consecutivos con el mismo color.
            let mut text_run: Option<(u16, Color32, String)> = None;
            let flush_bg = |run: &mut Option<(u16, Color32)>, end: u16| {
                if let Some((start, color)) = run.take() {
                    painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(origin.x + start as f32 * cell_w, y),
                            Pos2::new(origin.x + end as f32 * cell_w, y + cell_h),
                        ),
                        0.0,
                        color,
                    );
                }
            };
            let flush_text = |run: &mut Option<(u16, Color32, String)>| {
                if let Some((start, color, text)) = run.take()
                    && !text.trim_end().is_empty()
                {
                    // Con el avance exacto de la celda, cada letra del trozo
                    // cae en su columna y no en la que diga la fuente.
                    let job = egui::text::LayoutJob::single_section(
                        text,
                        egui::TextFormat {
                            font_id: font.clone(),
                            color,
                            extra_letter_spacing: run_spacing,
                            ..Default::default()
                        },
                    );
                    painter.galley(
                        Pos2::new(origin.x + start as f32 * cell_w, y + text_dy),
                        painter.layout_job(job),
                        color,
                    );
                }
            };

            colors.clear();
            for col in 0..cols {
                let cell = screen.cell(row, col);
                colors.push(cell.filter(|c| !c.is_wide_continuation()).map(|cell| {
                    let fg = match decor.color(row, col) {
                        // Resaltado por una regla de los ajustes.
                        Some(color) => color.resolve(&palette),
                        None => resolve(cell.fgcolor(), palette.foreground, cell.bold(), &palette),
                    };
                    let bg = resolve(cell.bgcolor(), palette.background, false, &palette);
                    dim::cell_colors(
                        fg,
                        bg,
                        cell.inverse(),
                        cell.dim(),
                        in_selection(row, col)
                            .then_some((palette.selection_fg, palette.selection_bg)),
                    )
                }));
            }

            // Primera vuelta: los fondos.
            for (col, cell) in colors.iter().enumerate() {
                let Some((_, bg)) = cell else {
                    continue;
                };
                match &bg_run {
                    Some((_, c)) if c == bg => {}
                    _ => {
                        flush_bg(&mut bg_run, col as u16);
                        if *bg != palette.background {
                            bg_run = Some((col as u16, *bg));
                        }
                    }
                }
            }
            flush_bg(&mut bg_run, cols);

            // Segunda vuelta: el texto y los subrayados, por encima.
            for col in 0..cols {
                let (Some((fg, _)), Some(cell)) = (colors[col as usize], screen.cell(row, col))
                else {
                    continue;
                };
                let contents = cell.contents();
                // Con separación entre letras cada carácter va en su celda:
                // un tramo dibujado de una vez no la respetaría.
                let simple = contents.len() <= 1 && contents.is_ascii() && !per_cell;
                if simple {
                    let ch = contents.chars().next().unwrap_or(' ');
                    match &mut text_run {
                        Some((_, c, text)) if *c == fg => text.push(ch),
                        _ => {
                            flush_text(&mut text_run);
                            text_run = Some((col, fg, ch.to_string()));
                        }
                    }
                } else {
                    // No ASCII (o ancho doble): se dibuja en su celda exacta
                    // para no desalinear el resto de la fila.
                    flush_text(&mut text_run);
                    if !contents.trim().is_empty() {
                        painter.text(
                            Pos2::new(origin.x + col as f32 * cell_w, y + text_dy),
                            Align2::LEFT_TOP,
                            contents,
                            font.clone(),
                            fg,
                        );
                    }
                }
                if cell.underline() {
                    let x = origin.x + col as f32 * cell_w;
                    painter.line_segment(
                        [
                            Pos2::new(x, y + cell_h - 1.5),
                            Pos2::new(x + cell_w, y + cell_h - 1.5),
                        ],
                        Stroke::new(1.0, fg),
                    );
                }
            }
            flush_text(&mut text_run);
        }

        // Los enlaces del servidor (OSC 8) se subrayan siempre, más tenues;
        // el que está bajo el puntero, del todo.
        let link_color = ui.visuals().hyperlink_color;
        let underline = |link: &Link, stroke: Stroke| {
            for (row, start, end) in &link.spans {
                let y = origin.y + (*row + 1) as f32 * cell_h - 1.5;
                painter.line_segment(
                    [
                        Pos2::new(origin.x + *start as f32 * cell_w, y),
                        Pos2::new(origin.x + *end as f32 * cell_w, y),
                    ],
                    stroke,
                );
            }
        };
        for link in decor.links.iter().filter(|link| link.explicit.is_some()) {
            underline(link, Stroke::new(1.0, link_color.gamma_multiply(0.55)));
        }
        let hovered = hovered_link.as_ref().map(|(index, _)| *index);
        for link in [hovered, self.waiting_link(&decor)]
            .into_iter()
            .flatten()
            .filter_map(|index| decor.links.get(index))
        {
            underline(link, Stroke::new(1.0, link_color));
        }
        // Cómo terminó cada orden, en el margen.
        let pointer = (!app_mouse).then(|| response.hover_pos()).flatten();
        if let Some(code) = self.paint_result_marks(&painter, rect, origin, cell_h, pointer) {
            response.clone().on_hover_text_at_pointer(result_text(code));
        }

        // Cursor
        if !screen.hide_cursor()
            && screen.scrollback() == 0
            && (self.state == ConnState::Connected || self.viewer)
        {
            let (crow, ccol) = screen.cursor_position();
            let cursor = Rect::from_min_size(
                Pos2::new(
                    origin.x + ccol as f32 * cell_w,
                    origin.y + crow as f32 * cell_h,
                ),
                Vec2::new(cell_w, cell_h),
            );
            if has_focus {
                painter.rect_filled(cursor, 0.0, palette.cursor.gamma_multiply(0.6));
            } else {
                painter.rect_stroke(
                    cursor,
                    0.0,
                    Stroke::new(1.0, palette.cursor.gamma_multiply(0.7)),
                    egui::StrokeKind::Inside,
                );
            }
        }

        // Indicador de historial
        let offset = screen.scrollback();
        if offset > 0 {
            painter.text(
                rect.right_top() + Vec2::new(-8.0, 4.0),
                Align2::RIGHT_TOP,
                trf!("⬆ historial ({offset} líneas)", offset),
                FontId::proportional(12.0),
                crate::theme::warn_color(),
            );
        }
        // Aviso flotante (el porcentaje del zoom, la pista del ratón):
        // encima de todo lo demás y mientras dure, repintando para que se
        // vaya apagando.
        if self.notice.paint(&painter, rect, ui.visuals(), now) {
            ui.ctx().request_repaint();
        }
        self.search_bar(ui, rect);
        self.paste_dialog(ui, rect);
        self.link_question(ui, rect);
        // El servidor quiere copiar algo y los ajustes dicen «Preguntar».
        if let Some(text) = self.clipboard_question()
            && let Some(allow) =
                crate::ui::term_integration_view::clipboard_question(ui, rect, text)
        {
            self.answer_clipboard(allow);
        }
        // Lo que haya que copiar, ya (la aplicación lo recoge también de las
        // pestañas que no se ven).
        if let Some(text) = self.take_clipboard() {
            ui.ctx().copy_text(text);
        }
        let picked = crate::ui::tmux_view::picker(ui, rect, &mut self.tmux, has_focus);
        if let Some(choice) = picked.choice {
            self.tmux_choose(choice);
        }
        if picked.refocus {
            self.want_focus = true;
        }
    }

    /// Barra de búsqueda, superpuesta en la esquina superior derecha.
    fn search_bar(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let Some(search) = &mut self.search else {
            return;
        };
        let width = 380.0_f32.min(rect.width() - 16.0);
        let bar = Rect::from_min_size(
            Pos2::new(rect.right() - width - 8.0, rect.top() + 22.0),
            Vec2::new(width, 30.0),
        );
        let mut step = None;
        let mut close = false;
        let mut changed = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("🔍");
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut search.query)
                            .hint_text(tr("Buscar en el terminal"))
                            .desired_width(width - 190.0),
                    );
                    if search.focus {
                        field.request_focus();
                        search.focus = false;
                    }
                    changed = field.changed();
                    if field.lost_focus() {
                        if ui.input(|i| i.key_pressed(Key::Enter)) {
                            // Intro: anterior; Mayús+Intro: siguiente.
                            step = Some(!ui.input(|i| i.modifiers.shift));
                            search.focus = true;
                        } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                            close = true;
                        }
                    }
                    let (at, of) = search.position;
                    let count = if search.query.is_empty() {
                        String::new()
                    } else if of == 0 {
                        tr("sin resultados").to_string()
                    } else {
                        trf!("{at} de {of}", at, of)
                    };
                    ui.weak(count);
                    if ui
                        .small_button("⬆")
                        .on_hover_text(tr("Anterior (Intro)"))
                        .clicked()
                    {
                        step = Some(true);
                    }
                    if ui
                        .small_button("⬇")
                        .on_hover_text(tr("Siguiente (Mayús+Intro)"))
                        .clicked()
                    {
                        step = Some(false);
                    }
                    if ui
                        .small_button("×")
                        .on_hover_text(tr("Cerrar (Esc)"))
                        .clicked()
                    {
                        close = true;
                    }
                });
            });
        });
        if changed {
            // Al cambiar el texto se vuelve a la coincidencia más reciente.
            search.current = None;
            self.search_step(true);
        } else if let Some(older) = step {
            self.search_step(older);
        }
        if close {
            self.close_search();
        }
    }
}

impl Drop for TerminalView {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tamaños de letra de monoespaciadas de verdad (el avance de la «M»
    /// casi nunca es un número redondo) y un par de casos límite.
    const GLYPH_WIDTHS: &[f32] = &[4.8, 6.0, 7.37, 8.2651, 9.5, 11.1234, 14.0, 19.203];
    const SCALES: &[f32] = &[1.0, 1.25, 1.5, 2.0];

    /// Dónde cae en la pantalla la letra de la columna `col` cuando el trozo
    /// de texto que la contiene empieza en la columna `start`, con el mismo
    /// redondeo que hace egui: el trozo entero al píxel y, dentro del trozo,
    /// cada letra al píxel contando desde donde empieza el trozo.
    fn glyph_pixel(origin: f32, cell_w: f32, ppp: f32, start: u16, col: u16) -> f32 {
        let run = ((origin + start as f32 * cell_w) * ppp).round();
        let inside = ((col - start) as f32 * cell_w * ppp).round();
        run + inside
    }

    #[test]
    fn the_grid_falls_on_whole_pixels() {
        for &ppp in SCALES {
            for &glyph_w in GLYPH_WIDTHS {
                // Con y sin la separación entre letras del tema.
                for spacing in [0.0, 0.5, 1.0, 2.0, -0.5] {
                    let cell_w = whole_pixels(glyph_w + spacing, ppp);
                    let px = cell_w * ppp;
                    assert!(
                        (px - px.round()).abs() < 1e-3,
                        "celda de {px} píxeles con avance {glyph_w}+{spacing} y escala {ppp}"
                    );
                    assert!(px >= 1.0, "celda de menos de un píxel: {px}");
                    // El ajuste de cada letra no pasa de medio píxel.
                    let extra = cell_w - (glyph_w + spacing);
                    assert!(
                        extra.abs() <= 0.5 / ppp + 1e-4,
                        "ajuste de {extra} con avance {glyph_w}+{spacing} y escala {ppp}"
                    );
                }
            }
        }
        // Casos absurdos: nunca una celda de cero o de NaN.
        assert_eq!(whole_pixels(0.0, 1.0), 1.0);
        assert_eq!(whole_pixels(-3.0, 2.0), 0.5);
        assert_eq!(whole_pixels(f32::NAN, 2.0), 0.5);
        assert_eq!(whole_pixels(10.0, 0.0), 10.0);
        assert_eq!(whole_pixels(10.0, f32::NAN), 10.0);
    }

    #[test]
    fn glyphs_do_not_move_when_runs_are_split() {
        for &ppp in SCALES {
            for &glyph_w in GLYPH_WIDTHS {
                let cell_w = whole_pixels(glyph_w, ppp);
                for raw in [0.0, 7.0, 12.3, 100.7] {
                    let origin = raw.round_to_pixels(ppp);
                    for col in 0..64u16 {
                        // La columna pintada sola marca el sitio bueno.
                        let alone = glyph_pixel(origin, cell_w, ppp, col, col);
                        for start in 0..=col {
                            assert_eq!(
                                glyph_pixel(origin, cell_w, ppp, start, col),
                                alone,
                                "columna {col} en un trozo que empieza en {start} \
                                 (avance {glyph_w}, escala {ppp}, origen {origin})"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Lo que pasaba antes: con la celda en un ancho decimal, la misma letra
    /// se movía según dónde empezara su trozo. La prueba deja constancia de
    /// que el redondeo de egui lo provoca de verdad.
    #[test]
    fn a_fractional_cell_does_move_them() {
        let (cell_w, ppp, origin) = (8.2651_f32, 1.0, 0.0);
        let moved = (0..64u16)
            .filter(|&col| {
                (0..=col).any(|start| {
                    glyph_pixel(origin, cell_w, ppp, start, col)
                        != glyph_pixel(origin, cell_w, ppp, col, col)
                })
            })
            .count();
        assert!(moved > 32, "solo se movían {moved} columnas de 64");
    }

    #[test]
    fn key_sequences() {
        let none = egui::Modifiers::NONE;
        assert_eq!(key_bytes(Key::Enter, none, false).unwrap(), b"\r");
        assert_eq!(key_bytes(Key::ArrowUp, none, false).unwrap(), b"\x1b[A");
        assert_eq!(key_bytes(Key::ArrowUp, none, true).unwrap(), b"\x1bOA");
        assert_eq!(
            key_bytes(Key::ArrowRight, egui::Modifiers::CTRL, false).unwrap(),
            b"\x1b[1;5C"
        );
        assert_eq!(
            key_bytes(Key::D, egui::Modifiers::CTRL, false).unwrap(),
            [0x04]
        );
        assert_eq!(
            key_bytes(Key::B, egui::Modifiers::ALT, false).unwrap(),
            b"\x1bb"
        );
        assert_eq!(key_bytes(Key::Delete, none, false).unwrap(), b"\x1b[3~");
        assert!(key_bytes(Key::A, none, false).is_none());
    }

    #[test]
    fn mouse_reports() {
        use vt100::MouseProtocolEncoding as Enc;
        let none = egui::Modifiers::NONE;
        // SGR: coordenadas desde 1; soltar termina en 'm'.
        assert_eq!(
            mouse_report(Enc::Sgr, 0, none, 9, 4, false).unwrap(),
            b"\x1b[<0;10;5M"
        );
        assert_eq!(
            mouse_report(Enc::Sgr, 2, none, 0, 0, true).unwrap(),
            b"\x1b[<2;1;1m"
        );
        assert_eq!(
            mouse_report(Enc::Sgr, 64, egui::Modifiers::CTRL, 299, 99, false).unwrap(),
            b"\x1b[<80;300;100M"
        );
        // Clásico: todo desplazado 32; soltar es el botón 3.
        assert_eq!(
            mouse_report(Enc::Default, 0, none, 0, 0, false).unwrap(),
            [0x1b, b'[', b'M', 32, 33, 33]
        );
        assert_eq!(
            mouse_report(Enc::Default, 1, none, 1, 1, true).unwrap(),
            [0x1b, b'[', b'M', 35, 34, 34]
        );
        assert!(mouse_report(Enc::Default, 0, none, 250, 0, false).is_none());
        // UTF-8 admite columnas grandes.
        let r = mouse_report(Enc::Utf8, 0, none, 250, 0, false).unwrap();
        assert_eq!(&r[..3], b"\x1b[M");
        assert_eq!(
            std::str::from_utf8(&r[3..]).unwrap().chars().nth(1),
            char::from_u32(283)
        );
    }

    #[test]
    fn color_cube() {
        let palette = crate::theme::terminal_palette();
        assert_eq!(indexed_color(16, &palette), Color32::from_rgb(0, 0, 0));
        assert_eq!(
            indexed_color(231, &palette),
            Color32::from_rgb(255, 255, 255)
        );
        assert_eq!(indexed_color(232, &palette), Color32::from_rgb(8, 8, 8));
        // Los 16 primeros salen del tema.
        assert_eq!(indexed_color(1, &palette), palette.ansi[1]);
    }

    /// Terminal conectado a una shell de mentira: devuelve lo que se le
    /// envía y deja inyectarle la salida de la «aplicación remota».
    fn fake_terminal() -> (
        TerminalView,
        mpsc::UnboundedReceiver<TermCmd>,
        std::sync::mpsc::Sender<TermEvent>,
    ) {
        let (cmd, sent) = mpsc::unbounded_channel();
        let (remote, events) = std::sync::mpsc::channel();
        let mut view = TerminalView::new(TermBackend { cmd, events });
        remote.send(TermEvent::Connected(None)).unwrap();
        view.poll();
        (view, sent, remote)
    }

    /// Lo que escribe GodRemote en el terminal se ve tapado; a la grabación va
    /// lo de verdad, y lo que escribe el servidor no se toca.
    #[test]
    fn its_own_lines_hide_the_names_but_the_recording_keeps_them() {
        let dir = tempfile::tempdir().unwrap();
        let (mut view, _sent, remote) = fake_terminal();
        let cast = view.start_cast(dir.path(), "prueba").unwrap();
        crate::mask::presenting(|| {
            crate::mask::learn(&[(crate::mask::Kind::Host, "zzterminal.example.net".into())]);
            let line = "Conectando a zzterminal.example.net:22…";
            remote.send(TermEvent::Status(line.into())).unwrap();
            let prompt = b"root@zzterminal.example.net:~# ".to_vec();
            remote.send(TermEvent::Data(prompt)).unwrap();
            view.poll();
        });
        let shown = view.parser.screen().contents();
        assert!(!shown.contains("a zzterminal"), "{shown}");
        assert!(shown.contains("Conectando a ") && shown.contains("root@zzterminal"));
        view.stop_cast();
        let recorded = std::fs::read_to_string(cast).unwrap();
        assert!(recorded.contains("a zzterminal.example.net:22"));
    }

    fn sent_bytes(sent: &mut mpsc::UnboundedReceiver<TermCmd>) -> Vec<Vec<u8>> {
        let mut out = vec![];
        while let Ok(cmd) = sent.try_recv() {
            if let TermCmd::Input(bytes) = cmd {
                out.push(bytes);
            }
        }
        out
    }

    /// El teclado no se le va cuando cambia lo que tiene alrededor: un aviso
    /// encima, otra casilla del mosaico delante…
    #[test]
    fn the_keyboard_stays_when_its_surroundings_change() {
        let (mut view, _sent, _remote) = fake_terminal();
        let ctx = egui::Context::default();
        let shown = |view: &mut TerminalView, before: usize| {
            // (Lo que ya no se pinta pierde el teclado al acabar.)
            for _ in 0..2 {
                let out = ctx.run_ui(Default::default(), |ui| {
                    for n in 0..before {
                        ui.label(format!("aviso {n}"));
                    }
                    ui.push_id(before, |ui| view.ui(ui));
                });
                out.drop_without_applying_deltas();
            }
            view.has_focus
        };
        assert!(shown(&mut view, 0), "lo pide al abrirse");
        for before in [1, 3, 0] {
            assert!(shown(&mut view, before), "con {before} cosas antes");
        }
    }

    #[test]
    fn mirrored_input_is_translated_by_each_terminal() {
        let (mut a, mut sent_a, _remote_a) = fake_terminal();
        let (mut b, mut sent_b, remote_b) = fake_terminal();
        // En el segundo hay una aplicación a pantalla completa: flechas en
        // modo aplicación y pegado entre corchetes.
        remote_b
            .send(TermEvent::Data(b"\x1b[?1h\x1b[?2004h".to_vec()))
            .unwrap();
        b.poll();

        // Sin difusión no se anota nada.
        a.input(TermInput::Bytes(b"solo aqui".to_vec()));
        assert!(a.mirror.is_none());
        assert_eq!(sent_bytes(&mut sent_a), vec![b"solo aqui".to_vec()]);

        // Con difusión, lo tecleado en el primero se repite en el segundo.
        a.mirror = Some(vec![]);
        a.input(TermInput::Bytes(b"hola".to_vec()));
        a.input(TermInput::Key(Key::ArrowUp, egui::Modifiers::NONE));
        a.input(TermInput::Key(Key::Enter, egui::Modifiers::NONE));
        a.input(TermInput::Paste("uno\ndos".into()));
        let mirrored = a.mirror.take().unwrap();
        assert_eq!(mirrored.len(), 4);
        for input in &mirrored {
            b.apply_input(input);
        }
        assert_eq!(
            sent_bytes(&mut sent_a),
            vec![
                b"hola".to_vec(),
                b"\x1b[A".to_vec(),
                b"\r".to_vec(),
                b"uno\rdos".to_vec()
            ]
        );
        // Mismo contenido, pero traducido a su manera.
        assert_eq!(
            sent_bytes(&mut sent_b),
            vec![
                b"hola".to_vec(),
                b"\x1bOA".to_vec(),
                b"\r".to_vec(),
                b"\x1b[200~uno\rdos\x1b[201~".to_vec()
            ]
        );
        // Lo que llega por difusión no se vuelve a difundir.
        assert!(b.mirror.is_none());

        // Un terminal desconectado no recibe nada.
        remote_b.send(TermEvent::Closed(None)).unwrap();
        b.poll();
        b.apply_input(&TermInput::Bytes(b"perdido".to_vec()));
        assert!(sent_bytes(&mut sent_b).is_empty());
    }

    #[test]
    fn working_directory_is_read_from_the_shell() {
        let (mut view, _sent, remote) = fake_terminal();
        assert_eq!(view.working_dir(), None);
        // El título que pone el PS1 habitual de Debian, Ubuntu o Fedora.
        let feed = |view: &mut TerminalView, bytes: &[u8]| {
            remote.send(TermEvent::Data(bytes.to_vec())).unwrap();
            view.poll();
        };
        feed(&mut view, b"\x1b]0;root@web: ~\x07root@web:~# ");
        assert_eq!(view.working_dir().as_deref(), Some("~"));
        feed(&mut view, b"\x1b]2;deploy@web:/var/www/mi sitio\x07");
        assert_eq!(view.working_dir().as_deref(), Some("/var/www/mi sitio"));
        feed(&mut view, b"\x1b]0;root@web: ~/proyecto\x1b\\");
        assert_eq!(view.working_dir().as_deref(), Some("~/proyecto"));
        // Un título que no es una carpeta (vim, top…) no cuenta.
        feed(&mut view, b"\x1b]0;vim notas.txt\x07");
        assert_eq!(view.working_dir(), None);
        // La salida y la campana se anotan una sola vez.
        assert_eq!(view.take_activity(), (true, false));
        assert_eq!(view.take_activity(), (false, false));
        feed(&mut view, b"ya\x07");
        assert_eq!(view.take_activity(), (true, true));
        // OSC 7 manda sobre el título.
        feed(&mut view, b"\x1b]7;file://web/srv/datos%20nuevos\x07");
        assert_eq!(view.working_dir().as_deref(), Some("/srv/datos nuevos"));
        // Al reconectar, la carpeta es la de antes hasta que la shell nueva
        // dice la suya, y entonces es de otra shell.
        assert_eq!(view.shell_number(), 0);
        let (cmd, _sent) = mpsc::unbounded_channel();
        let (remote, events) = std::sync::mpsc::channel();
        view.restart(TermBackend { cmd, events }, "Reconectando");
        remote.send(TermEvent::Connected(None)).unwrap();
        view.poll();
        assert_eq!(view.working_dir().as_deref(), Some("/srv/datos nuevos"));
        assert_eq!(view.shell_number(), 0);
        for dir in ["~", "/etc"] {
            let title = format!("\x1b]0;root@web: {dir}\x07");
            remote.send(TermEvent::Data(title.into_bytes())).unwrap();
            view.poll();
            assert_eq!(view.working_dir().as_deref(), Some(dir));
            assert_eq!(view.shell_number(), 1);
        }
        assert_eq!(dir_from_url("http://x/y"), None);
        assert_eq!(dir_from_title("sin arroba: /tmp"), None);
        assert_eq!(dir_from_title("u@h: no-es-ruta"), None);
    }

    #[test]
    fn links_and_highlights_follow_the_screen() {
        let (mut view, _sent, events) = fake_terminal();
        let feed = |view: &mut TerminalView, data: &[u8]| {
            events.send(TermEvent::Data(data.to_vec())).unwrap();
            view.poll();
        };
        let rules = Compiled::new(&crate::highlight::Highlight::default());
        // Un enlace más largo que la fila sigue en la de debajo.
        let long = format!("https://ejemplo.com/{}", "a".repeat(100));
        feed(
            &mut view,
            format!("ver {long}.\r\nERROR: algo \x1b[32mfailed\x1b[0m; todo OK\r\n").as_bytes(),
        );
        let decor = view.decor(&rules);
        assert_eq!(decor.links.len(), 1);
        assert_eq!(decor.links[0].url, long);
        assert_eq!(decor.links[0].spans, [(0, 4, 100), (1, 0, 24)]);
        assert!(decor.link_at(0, 3).is_none());
        assert!(decor.link_at(0, 4).is_some());
        assert!(decor.link_at(1, 23).is_some());
        // El punto final no es del enlace.
        assert!(decor.link_at(1, 24).is_none());
        // «ERROR» y «OK» se pintan; «failed» ya venía en verde y se respeta.
        assert_eq!(decor.color(2, 0), Some(HlColor::Red));
        assert_eq!(decor.color(2, 4), Some(HlColor::Red));
        assert_eq!(decor.color(2, 5), None);
        assert_eq!(decor.color(2, 12), None);
        assert_eq!(decor.color(2, 25), Some(HlColor::Green));
        // Sin cambios en pantalla se reutiliza lo calculado.
        assert!(Arc::ptr_eq(&decor, &view.decor(&rules)));
        // Dentro de un enlace no se resalta, aunque contenga una palabra.
        feed(&mut view, b"warning http://a.example/error ok\r\n");
        let decor = view.decor(&rules);
        assert_eq!(decor.color(3, 0), Some(HlColor::Yellow));
        assert_eq!(decor.color(3, 25), None);
        assert_eq!(decor.color(3, 31), Some(HlColor::Green));
        // Al desplazar el historial, los enlaces se mueven con el texto.
        feed(&mut view, "\r\n".repeat(27).as_bytes());
        let decor = view.decor(&rules);
        assert_eq!(decor.links.len(), 1);
        assert_eq!(decor.links[0].spans, [(1, 8, 30)]);
        view.parser.screen_mut().set_scrollback(2);
        assert_eq!(view.decor(&rules).links[0].spans, [(0, 4, 100), (1, 0, 24)]);
        assert_eq!(view.decor(&rules).color(2, 0), Some(HlColor::Red));
        // Con las reglas apagadas no hay nada que pintar.
        let off = Compiled::new(&crate::highlight::Highlight {
            enabled: false,
            links: false,
            rules: vec![],
        });
        let decor = view.decor(&off);
        assert!(decor.links.is_empty() && decor.colors.iter().all(Option::is_none));
    }

    /// Las reglas de `rules`, con los enlaces.
    fn highlight_rules(rules: &[(&str, HlColor)]) -> Compiled {
        Compiled::new(&crate::highlight::Highlight {
            enabled: true,
            links: true,
            rules: rules
                .iter()
                .map(|(words, color)| crate::highlight::Rule::new(words, *color))
                .collect(),
        })
    }

    /// Direcciones y expresiones, también partidas entre dos filas; lo que
    /// el servidor ya traía de un color y los enlaces no se tocan.
    #[test]
    fn addresses_and_expressions_are_painted_on_the_screen() {
        let (mut view, _sent, events) = fake_terminal();
        let rules = highlight_rules(&[
            ("{{ip}}", HlColor::Cyan),
            ("{{mac}}", HlColor::Magenta),
            ("{{regex}}^una línea.*$", HlColor::Yellow),
        ]);
        let text = format!(
            "{}192.168.100.200 y 10.0.0.7\r\n\
             \x1b[32m10.0.0.8\x1b[0m 00:1a:2b:3c:4d:5e\r\n\
             una línea con 10.0.0.9 y http://10.0.0.1/x dentro\r\n",
            " ".repeat(96)
        );
        events.send(TermEvent::Data(text.into_bytes())).unwrap();
        view.poll();
        crate::mask::plain_mode(|| {
            let decor = view.decor(&rules);
            // Los tramos de una fila: columnas y color.
            let row = |row: u16| {
                let mut spans: Vec<(u16, u16, HlColor)> = vec![];
                for col in 0..100 {
                    let Some(color) = decor.color(row, col) else {
                        continue;
                    };
                    match spans.last_mut() {
                        Some(last) if last.1 == col && last.2 == color => last.1 += 1,
                        _ => spans.push((col, col + 1, color)),
                    }
                }
                spans
            };
            assert_eq!(row(0), [(96, 100, HlColor::Cyan)]);
            assert_eq!(row(1), [(0, 11, HlColor::Cyan), (14, 22, HlColor::Cyan)]);
            assert_eq!(row(2), [(9, 26, HlColor::Magenta)]);
            // Hasta donde llega el texto, no hasta el final de la fila.
            assert_eq!(
                row(3),
                [
                    (0, 14, HlColor::Yellow),
                    (14, 22, HlColor::Cyan),
                    (22, 25, HlColor::Yellow),
                    (42, 49, HlColor::Yellow),
                ]
            );
            assert_eq!(decor.links[0].spans, [(3, 25, 42)]);
        });
    }

    /// Si no da tiempo a buscar las expresiones en toda la pantalla, se
    /// sigue por donde se dejó, y al acabar queda como si se hubiera hecho
    /// de una vez.
    #[test]
    fn highlighting_goes_on_where_it_was_left() {
        let (mut view, _sent, events) = fake_terminal();
        let rules = highlight_rules(&[
            (r"{{regex}}fila \d+ con error", HlColor::Yellow),
            ("error", HlColor::Red),
        ]);
        let mut text = String::new();
        for row in 0..20 {
            text += &format!("fila {row} con error, http://a.example/{row}\r\n");
        }
        // Y un enlace de los que manda el servidor.
        text += "\x1b]8;;https://b.example/\x07informe\x1b]8;;\x07";
        events.send(TermEvent::Data(text.into_bytes())).unwrap();
        view.poll();
        let whole = view.decor(&rules);
        assert!(whole.pending.is_none());
        assert_eq!(whole.links.len(), 21);
        assert_eq!(whole.color(19, 0), Some(HlColor::Yellow));

        // Sin tiempo ninguno, solo salen las palabras y los enlaces.
        let mut none = Clock::new(std::time::Duration::ZERO);
        let mut half = decorate(view.parser.screen(), 30, 100, &rules, None, &mut none);
        assert_eq!(half.pending, Some(0));
        assert_eq!(half.links.len(), 20);
        assert_eq!(half.color(0, 0), None);
        assert_eq!(half.color(0, 11), Some(HlColor::Red));
        // Se sigue desde la fila pendiente, y lo de antes no se toca.
        half.pending = Some(12);
        view.explicit_links(&mut half);
        let (key, _) = view.decor.take().unwrap();
        view.decor = Some((key, Arc::new(half)));
        let rest = view.decor(&rules);
        assert!(rest.pending.is_none());
        assert_eq!(rest.links.len(), 21, "los enlaces no se repiten");
        assert_eq!(rest.colors[1200..], whole.colors[1200..]);
        assert_eq!(rest.color(11, 0), None);
        assert_eq!(rest.color(11, 12), Some(HlColor::Red));
        // Ya está entero: no se vuelve a calcular.
        assert!(Arc::ptr_eq(&rest, &view.decor(&rules)));
    }

    #[test]
    fn status_reports_are_answered() {
        let (mut view, mut sent, events) = fake_terminal();
        let feed = |view: &mut TerminalView, data: &[u8]| {
            events.send(TermEvent::Data(data.to_vec())).unwrap();
            view.poll();
        };
        // Posición del cursor: al principio, arriba a la izquierda.
        feed(&mut view, b"\x1b[6n");
        assert_eq!(sent_bytes(&mut sent), [b"\x1b[1;1R".to_vec()]);
        // Después de escribir, donde haya quedado.
        feed(&mut view, b"uno\r\ndos\x1b[6n");
        assert_eq!(sent_bytes(&mut sent), [b"\x1b[2;4R".to_vec()]);
        // Estado del terminal.
        feed(&mut view, b"\x1b[5n");
        assert_eq!(sent_bytes(&mut sent), [b"\x1b[0n".to_vec()]);
        // Qué terminal es (lo pregunta, por ejemplo, fish al arrancar): con
        // sixel, si se muestran imágenes.
        feed(&mut view, b"\x1b[c\x1b[0c");
        assert_eq!(sent_bytes(&mut sent), vec![b"\x1b[?62;4;22c".to_vec(); 2]);
        view.extras.images_on = Some(false);
        feed(&mut view, b"\x1b[c");
        assert_eq!(sent_bytes(&mut sent), [b"\x1b[?62;22c".to_vec()]);
        view.extras.images_on = None;
        // Otras consultas no se contestan, y una avalancha no se acumula.
        feed(&mut view, b"\x1b[?6n\x1b[7n\x1b[n\x1b[>c\x1b[1c");
        assert!(sent_bytes(&mut sent).is_empty());
        feed(&mut view, &b"\x1b[6n".repeat(100));
        assert_eq!(sent_bytes(&mut sent).len(), MAX_PENDING_REPLIES);
        // Contestar no es escribir: no se repite en otros terminales.
        view.mirror = Some(vec![]);
        feed(&mut view, b"\x1b[6n");
        assert_eq!(sent_bytes(&mut sent).len(), 1);
        assert!(view.mirror.as_ref().unwrap().is_empty());
    }

    #[test]
    fn connect_commands_wait_for_the_shell_greeting() {
        let (mut view, mut sent, events) = fake_terminal();
        view.set_on_connect(b"sudo -i\r".to_vec());
        view.login_quiet = std::time::Duration::from_millis(30);
        // Al conectar todavía no se envía nada: la shell no ha saludado.
        events.send(TermEvent::Connected(None)).unwrap();
        view.poll();
        assert!(view.is_waiting_login());
        assert!(sent_bytes(&mut sent).is_empty());
        // Llega el saludo; mientras siga llegando salida, se espera.
        events
            .send(TermEvent::Data(b"Last login\r\n$ ".to_vec()))
            .unwrap();
        view.poll();
        assert!(sent_bytes(&mut sent).is_empty());
        std::thread::sleep(std::time::Duration::from_millis(60));
        view.poll();
        assert!(!view.is_waiting_login());
        assert_eq!(sent_bytes(&mut sent), [b"sudo -i\r".to_vec()]);
        // Una sola vez por conexión…
        view.poll();
        assert!(sent_bytes(&mut sent).is_empty());
        // …y otra vez al reconectar.
        events.send(TermEvent::Connected(None)).unwrap();
        events.send(TermEvent::Data(b"$ ".to_vec())).unwrap();
        view.poll();
        std::thread::sleep(std::time::Duration::from_millis(60));
        view.poll();
        assert_eq!(sent_bytes(&mut sent), [b"sudo -i\r".to_vec()]);
        // Si la sesión se cierra antes, no se envía.
        events.send(TermEvent::Connected(None)).unwrap();
        events.send(TermEvent::Closed(None)).unwrap();
        view.poll();
        assert!(!view.is_waiting_login());
        assert!(sent_bytes(&mut sent).is_empty());
    }

    #[test]
    fn multiline_pastes_wait_for_confirmation() {
        assert!(!is_multiline("una sola línea"));
        assert!(!is_multiline("con salto final\n"));
        assert!(is_multiline("uno\ndos"));
        assert!(is_multiline("uno\r\ndos\r\n"));

        let (mut view, mut sent, _events) = fake_terminal();
        // Una línea se pega sin más.
        view.user_paste("ls -l".into());
        assert_eq!(sent_bytes(&mut sent), [b"ls -l".to_vec()]);
        // Varias: no se envía nada hasta confirmar.
        view.user_paste("rm -rf a\nrm -rf b\n".into());
        assert!(view.is_confirming_paste());
        assert!(sent_bytes(&mut sent).is_empty());
        // Cancelar lo descarta.
        view.resolve_paste(false);
        assert!(!view.is_confirming_paste());
        assert!(sent_bytes(&mut sent).is_empty());
        // Aceptar lo envía entero.
        view.user_paste("echo a\necho b".into());
        view.resolve_paste(true);
        assert_eq!(sent_bytes(&mut sent), [b"echo a\recho b".to_vec()]);
    }

    #[test]
    fn restart_keeps_the_history() {
        let (mut view, _sent, remote) = fake_terminal();
        remote
            .send(TermEvent::Data(b"antes de la caida\r\n".to_vec()))
            .unwrap();
        remote
            .send(TermEvent::Closed(Some("Connection reset".into())))
            .unwrap();
        view.poll();
        assert!(view.was_connected && !view.is_connected());

        let (cmd, mut sent) = mpsc::unbounded_channel();
        let (remote, events) = std::sync::mpsc::channel();
        view.restart(TermBackend { cmd, events }, "[Reconectando…]");
        assert_eq!(view.state, ConnState::Connecting);
        assert!(!view.was_connected);
        // A la conexión nueva se le dice el tamaño del terminal.
        assert!(matches!(sent.try_recv(), Ok(TermCmd::Resize { .. })));
        remote.send(TermEvent::Connected(None)).unwrap();
        remote
            .send(TermEvent::Data(b"despues\r\n".to_vec()))
            .unwrap();
        view.poll();
        let text = view.contents();
        assert!(text.contains("antes de la caida"), "{text}");
        assert!(
            text.contains("[Reconectando…]") && text.contains("despues"),
            "{text}"
        );
        assert!(view.is_connected() && view.was_connected);
    }

    #[test]
    fn search_walks_through_screen_and_history() {
        let (mut view, _sent, remote) = fake_terminal();
        view.resize(40, 5);
        // 30 líneas en un terminal de 5 filas: casi todo queda en el historial.
        let mut output = String::new();
        for i in 1..=30 {
            let word = if i % 10 == 0 { "ERROR" } else { "ok" };
            output.push_str(&format!("linea {i:02} {word}\r\n"));
        }
        output.push_str("fin error error");
        remote.send(TermEvent::Data(output.into_bytes())).unwrap();
        view.poll();
        let lines = view.history_lines();
        assert_eq!(lines.len(), 31);
        assert_eq!(lines[0].iter().collect::<String>(), "linea 01 ok");
        assert_eq!(lines[30].iter().collect::<String>(), "fin error error");
        // Leer el historial no mueve la vista.
        assert_eq!(view.parser.screen().scrollback(), 0);

        view.open_search();
        view.search.as_mut().unwrap().query = "Error".into();
        // Empieza por la más reciente (la segunda de la última línea)…
        view.search_step(true);
        let s = view.search.as_ref().unwrap();
        assert_eq!((s.current, s.position), (Some((0, 10)), (5, 5)));
        // …y hacia atrás: la primera de esa línea, luego la línea 30.
        view.search_step(true);
        assert_eq!(view.search.as_ref().unwrap().current, Some((0, 4)));
        view.search_step(true);
        let s = view.search.as_ref().unwrap();
        assert_eq!((s.current, s.position), (Some((1, 9)), (3, 5)));
        // La línea 10 está en el historial: la vista se desplaza hasta ella.
        view.search_step(true);
        view.search_step(true);
        let s = view.search.as_ref().unwrap();
        assert_eq!((s.current, s.position), (Some((21, 9)), (1, 5)));
        assert!(view.parser.screen().scrollback() >= 17);
        let shown = view.visible_matches(5, 40);
        assert!(
            shown
                .iter()
                .flatten()
                .any(|(start, end, current)| { (*start, *end, *current) == (9, 14, true) })
        );
        // Desde la primera se da la vuelta; hacia delante también.
        view.search_step(true);
        assert_eq!(view.search.as_ref().unwrap().position, (5, 5));
        view.search_step(false);
        assert_eq!(view.search.as_ref().unwrap().position, (1, 5));

        // Sin resultados.
        view.search.as_mut().unwrap().query = "no está".into();
        view.search_step(true);
        let s = view.search.as_ref().unwrap();
        assert_eq!((s.current, s.position), (None, (0, 0)));
        view.close_search();
        assert!(!view.is_searching());
    }

    /// Espera a que se cumpla algo que depende del tiempo, atendiendo
    /// mientras tanto al terminal.
    fn wait_until(
        view: &mut TerminalView,
        what: &str,
        mut done: impl FnMut(&mut TerminalView) -> bool,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            view.poll();
            if done(view) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no ha ocurrido: {what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn cursor_line_joins_wrapped_rows() {
        let (mut view, _sent, events) = fake_terminal();
        view.resize(20, 6);
        let feed = |view: &mut TerminalView, data: &[u8]| {
            events.send(TermEvent::Data(data.to_vec())).unwrap();
            view.poll();
        };
        let line = |view: &mut TerminalView| cursor_line(view.parser.screen_mut());
        assert_eq!(line(&mut view), (String::new(), String::new()));
        feed(&mut view, b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n");
        feed(&mut view, b"una\r\ndos\r\nana@web:~$ ");
        assert_eq!(line(&mut view), ("ana@web:~$ ".to_string(), String::new()));
        // Una pregunta más larga que la fila sigue en la de debajo.
        feed(&mut view, b"\r\nAre you really sure about this? [y/N] ");
        assert_eq!(
            line(&mut view),
            (
                "Are you really sure about this? [y/N] ".to_string(),
                String::new()
            )
        );
        // Con el cursor en medio, lo de detrás va aparte; y aunque se esté
        // mirando el historial se lee la pantalla de verdad.
        feed(&mut view, b"\r\n$ ls -la\x1b[3D");
        view.parser.screen_mut().set_scrollback(3);
        assert_eq!(line(&mut view), ("$ ls ".to_string(), "-la".to_string()));
        assert_eq!(view.parser.screen().scrollback(), 3);
        // Caracteres de ancho doble.
        view.parser.screen_mut().set_scrollback(0);
        feed(&mut view, "\r\n\x1b[K日本 $ ".as_bytes());
        assert_eq!(line(&mut view).0, "日本 $ ");
    }

    #[test]
    fn triggers_answer_questions_and_ignore_their_own_echo() {
        use crate::triggers::{Compiled as Rules, Scope, Trigger, TriggerSettings};
        let (mut view, mut sent, events) = fake_terminal();
        let feed = |view: &mut TerminalView, data: &[u8]| {
            events.send(TermEvent::Data(data.to_vec())).unwrap();
            view.poll();
        };
        let rules = Rules::new(&TriggerSettings {
            rules: vec![
                Trigger {
                    name: "confirmar".into(),
                    pattern: "[y/N]".into(),
                    send: Some("y\n".into()),
                    notify: false,
                    ..Default::default()
                },
                Trigger {
                    pattern: "error".into(),
                    cooldown_secs: 0,
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        let all = |_: &Scope| true;
        let names = |fired: Vec<crate::triggers::Fired>| -> Vec<String> {
            fired.into_iter().map(|f| f.name).collect()
        };
        // La primera llamada solo empieza a vigilar.
        assert!(view.run_triggers(&rules, &all).is_empty());
        assert_eq!(view.next_wake(), None);
        feed(
            &mut view,
            b"todo bien\r\n\x1b[31mERROR\x1b[0m grave\r\nContinue? [y/N] ",
        );
        // El aviso es inmediato; la respuesta espera a que la pregunta se
        // quede quieta.
        assert_eq!(names(view.run_triggers(&rules, &all)), ["error"]);
        assert!(sent_bytes(&mut sent).is_empty());
        assert!(view.next_wake().is_some());
        // Lo que conteste el disparador no se repite en otros terminales.
        view.mirror = Some(vec![]);
        let mut fired = vec![];
        wait_until(&mut view, "la respuesta del disparador", |view| {
            fired = view.run_triggers(&rules, &all);
            !fired.is_empty()
        });
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].name, "confirmar");
        assert_eq!(fired[0].line, "Continue? [y/N]");
        assert_eq!(sent_bytes(&mut sent), [b"y\r".to_vec()]);
        assert!(view.mirror.take().unwrap().is_empty());
        assert_eq!(view.next_wake(), None);
        // Su eco, y la pregunta ya contestada, no vuelven a dispararla.
        feed(&mut view, b"y\r\n");
        std::thread::sleep(crate::triggers::SETTLE + std::time::Duration::from_millis(50));
        assert!(view.run_triggers(&rules, &all).is_empty());
        assert!(sent_bytes(&mut sent).is_empty());
        // Fuera del ámbito de las reglas no pasa nada.
        feed(&mut view, b"otro error\r\n");
        assert!(view.run_triggers(&rules, &|_| false).is_empty());
        // Una aplicación a pantalla completa no se contesta.
        feed(&mut view, b"\x1b[?1049hDelete all? [y/N] ");
        std::thread::sleep(crate::triggers::SETTLE + std::time::Duration::from_millis(50));
        assert!(view.run_triggers(&rules, &all).is_empty());
        feed(&mut view, b"\x1b[?1049l");
        // Sin conexión no se envía nada, aunque la pregunta siga ahí.
        feed(&mut view, b"\r\nReally? [y/N] ");
        events.send(TermEvent::Closed(None)).unwrap();
        view.poll();
        std::thread::sleep(crate::triggers::SETTLE + std::time::Duration::from_millis(50));
        let fired = view.run_triggers(&rules, &all);
        assert!(fired.iter().all(|f| f.send.is_none()), "{fired:?}");
        assert!(sent_bytes(&mut sent).is_empty());
        // Sin reglas se deja de vigilar.
        view.run_triggers(&Rules::default(), &all);
        assert!(view.watch.is_none());
    }

    #[test]
    fn long_commands_are_reported_by_the_shell_marks() {
        use crate::triggers::{Compiled as Rules, LongCommand, TriggerSettings};
        let (mut view, _sent, events) = fake_terminal();
        let feed = |view: &mut TerminalView, data: &[u8]| {
            events.send(TermEvent::Data(data.to_vec())).unwrap();
            view.poll();
        };
        let rules = Rules::new(&TriggerSettings {
            long_command: LongCommand {
                enabled: true,
                seconds: 5,
                bell: false,
            },
            ..Default::default()
        });
        view.run_triggers(&rules, &|_| true);
        assert_eq!(view.long_command, Some(std::time::Duration::from_secs(5)));
        // Para la prueba, «larga» es mucho menos.
        view.long_command = Some(std::time::Duration::from_millis(40));

        feed(&mut view, b"\x1b]133;A\x07ana@web:~$ \x1b]133;B\x07");
        assert!(view.shell.is_integrated() && !view.shell.is_running());
        view.input(TermInput::Bytes(b"make".to_vec()));
        view.input(TermInput::Key(Key::Enter, egui::Modifiers::NONE));
        assert!(view.shell.is_running());
        feed(&mut view, b"make\r\n\x1b]133;C\x1b\\compilando\r\n");
        std::thread::sleep(std::time::Duration::from_millis(60));
        // Mientras corre no hay nada que mirar por tiempo.
        assert_eq!(view.next_wake(), None);
        feed(
            &mut view,
            b"fallo\r\n\x1b]133;D;2\x07\x1b]133;A\x07ana@web:~$ ",
        );
        assert!(!view.shell.is_running());
        let [Signal::CommandDone(done)] = view.signals.as_slice() else {
            panic!("{:?}", view.signals);
        };
        assert!(done.exact && done.exit_code == Some(2));
        assert!(done.duration >= std::time::Duration::from_millis(40));
        view.signals.clear();
        // Una orden corta no merece aviso.
        view.input(TermInput::Key(Key::Enter, egui::Modifiers::NONE));
        feed(
            &mut view,
            b"\r\n\x1b]133;C\x07hecho\r\n\x1b]133;D;0\x07\x1b]133;A\x07ana@web:~$ ",
        );
        assert!(view.signals.is_empty());
        // Con el aviso apagado tampoco.
        view.long_command = None;
        view.input(TermInput::Key(Key::Enter, egui::Modifiers::NONE));
        feed(&mut view, b"\r\n\x1b]133;C\x07");
        std::thread::sleep(std::time::Duration::from_millis(60));
        feed(&mut view, b"\x1b]133;D\x07");
        assert!(view.signals.is_empty());
        // Una avalancha de marcadores no se acumula.
        feed(&mut view, &b"\x1b]133;A\x07".repeat(10_000));
        assert!(view.parser.callbacks().marks.is_empty());
    }

    #[test]
    fn long_commands_are_guessed_without_shell_marks() {
        let (mut view, _sent, events) = fake_terminal();
        let feed = |view: &mut TerminalView, data: &[u8]| {
            events.send(TermEvent::Data(data.to_vec())).unwrap();
            view.poll();
        };
        view.long_command = Some(std::time::Duration::from_millis(40));
        view.shell.quiet = std::time::Duration::from_millis(60);
        feed(&mut view, b"ana@web:~$ ");
        // Sin haber pulsado Intro, el silencio no significa nada.
        assert_eq!(view.next_wake(), None);
        view.input(TermInput::Bytes(b"make".to_vec()));
        view.input(TermInput::Key(Key::Enter, egui::Modifiers::NONE));
        feed(&mut view, b"make\r\ncompilando 1\r\n");
        assert!(view.next_wake().is_some());
        std::thread::sleep(std::time::Duration::from_millis(50));
        feed(&mut view, b"compilando 2\r\n");
        // Silencio, pero el cursor no está en un indicador: sigue en marcha.
        wait_until(&mut view, "la comprobación del silencio", |view| {
            view.next_wake().is_none()
        });
        assert!(view.signals.is_empty() && view.shell.is_running());
        // Vuelve el indicador y, tras el silencio, se da por terminada.
        feed(&mut view, b"hecho\r\nana@web:~$ ");
        assert!(view.signals.is_empty());
        wait_until(&mut view, "el aviso de fin de orden", |view| {
            !view.signals.is_empty()
        });
        let [Signal::CommandDone(done)] = view.signals.as_slice() else {
            panic!("{:?}", view.signals);
        };
        assert!(!done.exact && done.exit_code.is_none());
        assert!(done.duration >= std::time::Duration::from_millis(40));
        assert!(!view.shell.is_running());
        view.signals.clear();
        // Una aplicación a pantalla completa (un editor) no es una orden
        // que termina, y lo que se teclea en ella no cuenta.
        view.input(TermInput::Bytes(b"vi".to_vec()));
        view.input(TermInput::Key(Key::Enter, egui::Modifiers::NONE));
        feed(&mut view, b"vi\r\n\x1b[?1049h~\r\n~\r\n:");
        std::thread::sleep(std::time::Duration::from_millis(50));
        feed(&mut view, b" ");
        wait_until(&mut view, "la comprobación del silencio", |view| {
            view.next_wake().is_none()
        });
        assert!(view.signals.is_empty());
        // Al cerrarse la sesión se olvida lo que hubiera en marcha.
        events.send(TermEvent::Closed(None)).unwrap();
        view.poll();
        assert!(!view.shell.is_running());
    }

    /// Reproduce entera una grabación en un terminal nuevo.
    fn play(path: &std::path::Path) -> TerminalView {
        let cast = crate::cast::Cast::load(path).unwrap();
        let mut copy = TerminalView::viewer(cast.cols, cast.rows);
        let mut player = crate::cast::Player::new(cast);
        player.seek(f64::MAX);
        let pending = player.drain(usize::MAX, |step| match step {
            crate::cast::Step::Output(bytes) => copy.viewer_feed(bytes),
            crate::cast::Step::Resize(cols, rows) => copy.viewer_resize(cols, rows),
        });
        assert!(!pending);
        copy
    }

    #[test]
    fn sessions_are_recorded_and_play_back_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let (mut view, _sent, events) = fake_terminal();
        let feed = |view: &mut TerminalView, data: &[u8]| {
            events.send(TermEvent::Data(data.to_vec())).unwrap();
            view.poll();
        };
        view.resize(40, 10);
        feed(&mut view, b"\x1b[1mantes\x1b[0m de grabar\r\nana@web:~$ ");
        assert!(view.stop_cast().is_none());
        let path = view.start_cast(dir.path(), "prueba").unwrap();
        assert!(view.cast.is_some());
        feed(&mut view, b"echo hola\r\nhola\r\nana@web:~$ ");
        // Un cambio de tamaño, colores y un carácter partido en dos bloques.
        view.resize(60, 12);
        feed(&mut view, b"\x1b[31mrojo\x1b[0m a\xc3");
        feed(&mut view, b"\xb1o\r\n");
        // Los avisos del propio terminal también quedan grabados.
        events.send(TermEvent::Closed(None)).unwrap();
        view.poll();
        assert_eq!(view.stop_cast(), Some(path.clone()));
        assert!(view.cast.is_none());

        let copy = play(&path);
        assert_eq!(copy.size(), (60, 12));
        let text = copy.contents();
        assert_eq!(text, view.contents());
        // Lo que había en pantalla al empezar a grabar está en la grabación.
        assert!(
            text.contains("antes de grabar") && text.contains("año"),
            "{text}"
        );
        assert!(text.contains("[Sesión finalizada]"), "{text}");
        // Y con sus atributos: la negrita de antes y el rojo de después.
        let bold = copy.parser.screen().cell(0, 0).unwrap();
        assert!(bold.bold() && bold.contents() == "a");
        let cast = crate::cast::Cast::load(&path).unwrap();
        assert_eq!(
            (cast.cols, cast.rows, cast.title.as_str()),
            (40, 10, "prueba")
        );

        // Si se empieza con una aplicación a pantalla completa, al
        // reproducir se dibuja en su pantalla y al salir vuelve lo de antes.
        let (mut view, _sent, events) = fake_terminal();
        let feed = |view: &mut TerminalView, data: &[u8]| {
            events.send(TermEvent::Data(data.to_vec())).unwrap();
            view.poll();
        };
        view.resize(40, 10);
        feed(&mut view, b"shell\r\n\x1b[?1049h\x1b[2J\x1b[Heditor");
        let path = view.start_cast(dir.path(), "editor").unwrap();
        feed(&mut view, b" abierto");
        assert_eq!(view.contents(), "editor abierto");
        assert!(play(&path).contents().contains("editor abierto"));
        feed(&mut view, b"\x1b[?1049l");
        view.stop_cast();
        let copy = play(&path);
        assert!(!copy.parser.screen().alternate_screen());
        assert!(!copy.contents().contains("editor"));
        assert!(!view.contents().contains("editor"));
        // Una carpeta en la que no se puede escribir es un error, sin más.
        let blocked = path.join("dentro");
        assert!(view.start_cast(&blocked, "x").is_err());
        assert!(view.cast.is_none());
    }

    #[test]
    fn a_viewer_shows_but_never_sends() {
        // Tamaños absurdos se acotan.
        let mut view = TerminalView::viewer(10_000, 0);
        assert_eq!(view.size(), (500, 1));
        view.viewer_resize(0, 9_999);
        assert_eq!(view.size(), (2, 300));
        view.viewer_reset(30, 5);
        // Lo que la grabación pregunte al terminal o haga sonar se ignora.
        view.viewer_feed(b"hola\x1b[6n\x1b[c\x07\x1b]133;A\x07");
        assert!(view.parser.callbacks().replies.is_empty());
        assert!(view.parser.callbacks().marks.is_empty());
        assert_eq!(view.take_activity(), (false, false));
        assert_eq!(view.contents(), "hola");
        // Teclear o pegar en él no hace nada.
        view.input(TermInput::Bytes(b"x".to_vec()));
        view.input(TermInput::Key(Key::Enter, egui::Modifiers::NONE));
        view.user_paste("uno\ndos".into());
        assert!(!view.is_confirming_paste());
        view.poll();
        assert!(!view.is_connected());
        assert_eq!(view.contents(), "hola");
        assert!(view.signals.is_empty());
        // Vaciarlo lo deja como nuevo.
        view.viewer_reset(30, 5);
        assert_eq!(view.contents(), "");
    }

    #[test]
    fn local_shell_sessions_can_be_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let waker: Waker = std::sync::Arc::new(|| {});
        let backend = spawn_local_shell(waker, 80, 24).unwrap();
        let mut view = TerminalView::new(backend);
        let path = view.start_cast(dir.path(), "local").unwrap();
        wait_until(&mut view, "la conexión de la shell local", |view| {
            view.is_connected()
        });
        let command: &[u8] = if cfg!(windows) {
            b"echo god^42remote\r"
        } else {
            b"echo god$((40+2))remote\r"
        };
        view.send(command.to_vec());
        wait_until(&mut view, "la salida de la orden", |view| {
            view.contents().contains("god42remote")
        });
        assert!(view.cast.as_ref().is_some_and(|cast| cast.error.is_none()));
        view.stop_cast();
        // La grabación es un asciicast válido, con tiempos crecientes, y al
        // reproducirla aparece lo mismo que se vio.
        let text = std::fs::read_to_string(&path).unwrap();
        let mut lines = text.lines();
        let header: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
        assert_eq!(header["version"], 2);
        let mut last = 0.0;
        let mut events = 0;
        for line in lines {
            let event: serde_json::Value = serde_json::from_str(line).unwrap();
            let time = event[0].as_f64().unwrap();
            assert!(time >= last, "{line}");
            last = time;
            assert!(event[1] == "o" || event[1] == "r", "{line}");
            assert!(event[2].is_string(), "{line}");
            events += 1;
        }
        assert!(events >= 1);
        assert!(play(&path).contents().contains("god42remote"));
    }

    /// Las órdenes que el terminal ha reconocido, vaciando la lista.
    fn commands(view: &mut TerminalView) -> Vec<String> {
        std::mem::take(&mut view.signals)
            .into_iter()
            .filter_map(|signal| match signal {
                Signal::Command(command) => Some(command),
                Signal::CommandDone(_) => None,
            })
            .collect()
    }

    /// Teclea texto carácter a carácter, como lo haría el usuario.
    fn type_text(view: &mut TerminalView, text: &str) {
        for c in text.chars() {
            view.input(TermInput::Bytes(c.to_string().into_bytes()));
        }
    }

    fn press_enter(view: &mut TerminalView) {
        view.input(TermInput::Key(Key::Enter, egui::Modifiers::NONE));
    }

    #[test]
    fn executed_commands_are_recognised_from_the_screen() {
        let (mut view, mut sent, events) = fake_terminal();
        let feed = |view: &mut TerminalView, data: &[u8]| {
            events.send(TermEvent::Data(data.to_vec())).unwrap();
            view.poll();
        };
        // Sin pedirlo no se sigue nada.
        feed(&mut view, b"ana@web:~$ ");
        type_text(&mut view, "ls");
        feed(&mut view, b"ls");
        press_enter(&mut view);
        feed(&mut view, b"\r\nfichero\r\nana@web:~$ ");
        assert!(view.signals.is_empty() && view.tracker.is_none());

        view.set_command_capture(true);
        // Lo normal: se teclea, la shell lo repite, Intro.
        type_text(&mut view, "ls -la /tmp");
        feed(&mut view, b"ls -la /tmp");
        press_enter(&mut view);
        assert!(view.signals.is_empty());
        feed(&mut view, b"\r\ntotal 0\r\nana@web:~$ ");
        assert_eq!(commands(&mut view), ["ls -la /tmp"]);
        // Lo tecleado llega a la shell tal cual.
        let typed: Vec<u8> = sent_bytes(&mut sent).concat();
        assert!(typed.ends_with(b"ls -la /tmp\r"));

        // Con retardo: se pulsa Intro antes de que llegue el eco, y el
        // final del eco viene en el mismo bloque que la salida.
        type_text(&mut view, "df -h");
        press_enter(&mut view);
        feed(&mut view, b"df ");
        assert!(view.signals.is_empty());
        feed(
            &mut view,
            b"-h\r\nFilesystem  Size  Used\r\n/dev/sda1   50G   20G\r\nana@web:~$ ",
        );
        assert_eq!(commands(&mut view), ["df -h"]);

        // Una contraseña: se teclea sin eco y no queda en ninguna parte.
        type_text(&mut view, "sudo -s");
        feed(&mut view, b"sudo -s");
        press_enter(&mut view);
        feed(&mut view, b"\r\n[sudo] password for ana: ");
        assert_eq!(commands(&mut view), ["sudo -s"]);
        type_text(&mut view, "hunter2");
        press_enter(&mut view);
        feed(&mut view, b"\r\nroot@web:~# ");
        assert!(view.signals.is_empty(), "{:?}", view.signals);

        // Una orden más larga que la fila sigue en la de debajo y se lee
        // entera; la flecha arriba (historial de la shell) también vale.
        view.resize(30, 10);
        let long = "echo uno dos tres cuatro cinco seis";
        type_text(&mut view, long);
        feed(&mut view, long.as_bytes());
        press_enter(&mut view);
        feed(
            &mut view,
            b"\r\nuno dos tres cuatro cinco seis\r\nroot@web:~# ",
        );
        assert_eq!(commands(&mut view), [long]);
        view.input(TermInput::Key(Key::ArrowUp, egui::Modifiers::NONE));
        feed(&mut view, b"uptime");
        press_enter(&mut view);
        feed(&mut view, b"\r\n 10:00 up 3 days\r\nroot@web:~# ");
        assert_eq!(commands(&mut view), ["uptime"]);

        // Lo que se teclea en una aplicación a pantalla completa no cuenta.
        type_text(&mut view, "vi notas");
        feed(&mut view, b"vi notas");
        press_enter(&mut view);
        feed(&mut view, b"\r\n\x1b[?1049h\x1b[H~\r\n~");
        assert_eq!(commands(&mut view), ["vi notas"]);
        type_text(&mut view, "ihola");
        press_enter(&mut view);
        feed(&mut view, b"hola\r\n");
        feed(&mut view, b"\x1b[?1049lroot@web:~# ");
        assert!(view.signals.is_empty());
        // Los snippets lanzados también son órdenes.
        view.send_macro(b"systemctl status nginx\r".to_vec());
        feed(
            &mut view,
            b"systemctl status nginx\r\nactive\r\nroot@web:~# ",
        );
        assert_eq!(commands(&mut view), ["systemctl status nginx"]);

        // Al dejar de recordar se deja de seguir.
        view.set_command_capture(false);
        type_text(&mut view, "secreto");
        feed(&mut view, b"secreto");
        press_enter(&mut view);
        feed(&mut view, b"\r\nroot@web:~# ");
        assert!(view.signals.is_empty() && view.tracker.is_none());
        // Un reproductor de grabaciones nunca sigue nada.
        let mut viewer = TerminalView::viewer(80, 24);
        viewer.set_command_capture(true);
        assert!(viewer.tracker.is_none());
    }

    #[test]
    fn shell_marks_tell_commands_from_program_input() {
        let (mut view, _sent, events) = fake_terminal();
        let feed = |view: &mut TerminalView, data: &[u8]| {
            events.send(TermEvent::Data(data.to_vec())).unwrap();
            view.poll();
        };
        view.set_command_capture(true);
        // Un indicador que no se parece a ninguno, marcado por la shell.
        feed(&mut view, "\x1b]133;A\x07web ~ ⟩ \x1b]133;B\x07".as_bytes());
        type_text(&mut view, "mysql");
        feed(&mut view, b"mysql");
        press_enter(&mut view);
        feed(&mut view, b"\r\n\x1b]133;C\x07Welcome\r\nmysql> ");
        assert_eq!(commands(&mut view), ["mysql"]);
        // Lo que se le escribe al programa no es una orden de la shell…
        type_text(&mut view, "select 1;");
        feed(&mut view, b"select 1;");
        press_enter(&mut view);
        feed(&mut view, b"\r\n1\r\nmysql> ");
        // …ni una contraseña que el programa enseñe al teclearla.
        type_text(&mut view, "set password = 'x';");
        feed(&mut view, b"set password = 'x';");
        press_enter(&mut view);
        feed(&mut view, b"\r\nOK\r\nmysql> ");
        assert!(view.signals.is_empty(), "{:?}", view.signals);
        // De vuelta en la shell se sigue anotando. La shell puede haber
        // reescrito lo tecleado (una abreviatura): vale lo que se ve.
        feed(
            &mut view,
            "Bye\r\n\x1b]133;D;0\x07\x1b]133;A\x07web ~ ⟩ \x1b]133;B\x07".as_bytes(),
        );
        type_text(&mut view, "gco main");
        feed(&mut view, b"gco main");
        press_enter(&mut view);
        feed(
            &mut view,
            "\r\x1b[Kweb ~ ⟩ git checkout main\r\n\x1b]133;C\x07".as_bytes(),
        );
        assert_eq!(commands(&mut view), ["git checkout main"]);
    }

    #[test]
    fn local_shell_commands_reach_the_history_but_hidden_input_does_not() {
        let waker: Waker = std::sync::Arc::new(|| {});
        let backend = spawn_local_shell(waker, 100, 24).unwrap();
        let mut view = TerminalView::new(backend);
        view.set_command_capture(true);
        // Se espera al indicador: algo escrito y la shell en silencio.
        wait_until(&mut view, "el indicador de la shell", |view| {
            view.is_connected() && !view.contents().trim().is_empty()
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        view.poll();
        let command = if cfg!(windows) {
            "echo god^42remote"
        } else {
            "echo god$((40+2))remote"
        };
        type_text(&mut view, command);
        // El eco completo, antes de pulsar Intro (no es obligado, pero así
        // la prueba no depende de cómo redibuje la línea cada shell).
        wait_until(&mut view, "el eco de lo tecleado", |view| {
            view.contents().contains(command)
        });
        press_enter(&mut view);
        wait_until(&mut view, "la salida de la orden", |view| {
            view.contents().contains("god42remote")
        });
        assert_eq!(commands(&mut view), [command]);
        if cfg!(windows) {
            return;
        }
        // Una lectura sin eco, como la de una contraseña: lo que se teclea
        // ahí no aparece en pantalla y no llega al historial.
        let hidden = "stty -echo; read x; stty echo; echo leido$((1+1))";
        type_text(&mut view, hidden);
        wait_until(&mut view, "el eco de lo tecleado", |view| {
            view.contents().contains(hidden)
        });
        press_enter(&mut view);
        wait_until(&mut view, "que la orden empiece", |view| {
            view.signals.contains(&Signal::Command(hidden.to_string()))
        });
        // (Un momento para que `stty -echo` haya hecho efecto.)
        std::thread::sleep(std::time::Duration::from_millis(400));
        view.poll();
        type_text(&mut view, "hunter2");
        press_enter(&mut view);
        wait_until(&mut view, "el final de la lectura", |view| {
            view.contents().contains("leido2")
        });
        assert!(!view.contents().contains("hunter2"), "{}", view.contents());
        assert_eq!(commands(&mut view), [hidden]);
    }

    #[test]
    fn local_shell_runs_commands() {
        let waker: Waker = std::sync::Arc::new(|| {});
        let backend = spawn_local_shell(waker, 80, 24).unwrap();
        let mut view = TerminalView::new(backend);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut sent = false;
        loop {
            view.poll();
            if view.state == ConnState::Connected && !sent {
                // Lo tecleado y su resultado difieren, para no confundir el
                // eco de la orden con su salida («^» es el escape de cmd).
                let command: &[u8] = if cfg!(windows) {
                    b"echo god^42remote\r"
                } else {
                    b"echo god$((40+2))remote\r"
                };
                view.send(command.to_vec());
                sent = true;
            }
            if view.contents().contains("god42remote") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "sin salida: {}",
                view.contents()
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
