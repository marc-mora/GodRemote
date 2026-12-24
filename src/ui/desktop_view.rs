//! Vista de un escritorio remoto integrado (RDP o VNC): muestra la imagen
//! y traduce ratón, teclado y portapapeles.

use std::collections::BTreeSet;

use egui::{Color32, Event, EventFilter, Key, Pos2, Rect, TextureHandle, TextureOptions};

use crate::desktop::{
    CursorShape, DesktopBackend, DesktopCursor, DesktopEvent, DesktopInput, KeyCode, MouseButton,
};
use crate::i18n::tr;
use crate::trf;

mod files;
mod header;
mod keyboard;
mod typing;

pub use keyboard::{keyboard_row, keyboard_setting};
pub use typing::KnownPassword;

/// Con `GODREMOTE_RDP_TRACE`, anota en la salida de errores lo que hace la
/// interfaz con el portapapeles y los ficheros de un escritorio remoto (sin
/// el contenido). Es un registro para depurar: no se traduce.
fn trace(what: std::fmt::Arguments<'_>) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("GODREMOTE_RDP_TRACE").is_some_and(|v| !v.is_empty())) {
        eprintln!("[rdp] interfaz: {what}");
    }
}

/// El texto del portapapeles local que se espera para ofrecer ficheros
/// (véase `files::begin_offer`).
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) enum Baseline {
    #[default]
    Idle,
    /// Se ha pedido al sistema.
    Waiting,
    /// El que había (`None`: ninguno; quizá unos ficheros o una imagen).
    Got(Option<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum DesktopState {
    Connecting(String),
    Connected,
    Closed(Option<String>),
}

/// Traduce una tecla de egui a una tecla física del escritorio remoto.
pub fn key_code(key: Key) -> Option<KeyCode> {
    Some(match key {
        Key::Enter => KeyCode::Enter,
        Key::Escape => KeyCode::Escape,
        Key::Backspace => KeyCode::Backspace,
        Key::Tab => KeyCode::Tab,
        Key::Space => KeyCode::Space,
        Key::ArrowLeft => KeyCode::Left,
        Key::ArrowRight => KeyCode::Right,
        Key::ArrowUp => KeyCode::Up,
        Key::ArrowDown => KeyCode::Down,
        Key::Home => KeyCode::Home,
        Key::End => KeyCode::End,
        Key::PageUp => KeyCode::PageUp,
        Key::PageDown => KeyCode::PageDown,
        Key::Insert => KeyCode::Insert,
        Key::Delete => KeyCode::Delete,
        Key::Minus => KeyCode::Minus,
        Key::Equals => KeyCode::Equal,
        Key::OpenBracket => KeyCode::BracketLeft,
        Key::CloseBracket => KeyCode::BracketRight,
        Key::Backslash => KeyCode::Backslash,
        Key::Semicolon => KeyCode::Semicolon,
        Key::Quote => KeyCode::Quote,
        Key::Backtick => KeyCode::Backquote,
        Key::Comma => KeyCode::Comma,
        Key::Period => KeyCode::Period,
        Key::Slash => KeyCode::Slash,
        Key::Num0 => KeyCode::Digit(0),
        Key::Num1 => KeyCode::Digit(1),
        Key::Num2 => KeyCode::Digit(2),
        Key::Num3 => KeyCode::Digit(3),
        Key::Num4 => KeyCode::Digit(4),
        Key::Num5 => KeyCode::Digit(5),
        Key::Num6 => KeyCode::Digit(6),
        Key::Num7 => KeyCode::Digit(7),
        Key::Num8 => KeyCode::Digit(8),
        Key::Num9 => KeyCode::Digit(9),
        Key::F1 => KeyCode::F(1),
        Key::F2 => KeyCode::F(2),
        Key::F3 => KeyCode::F(3),
        Key::F4 => KeyCode::F(4),
        Key::F5 => KeyCode::F(5),
        Key::F6 => KeyCode::F(6),
        Key::F7 => KeyCode::F(7),
        Key::F8 => KeyCode::F(8),
        Key::F9 => KeyCode::F(9),
        Key::F10 => KeyCode::F(10),
        Key::F11 => KeyCode::F(11),
        Key::F12 => KeyCode::F(12),
        other => {
            let name = other.name().as_bytes();
            if name.len() == 1 && name[0].is_ascii_alphabetic() {
                KeyCode::Letter(name[0].to_ascii_lowercase())
            } else {
                return None;
            }
        }
    })
}

/// `true` si la tecla produce texto por sí sola (se envía como texto, no
/// como tecla, salvo que forme parte de un atajo con Ctrl o Alt).
pub fn is_text_key(key: KeyCode) -> bool {
    matches!(
        key,
        KeyCode::Letter(_)
            | KeyCode::Digit(_)
            | KeyCode::Space
            | KeyCode::Minus
            | KeyCode::Equal
            | KeyCode::BracketLeft
            | KeyCode::BracketRight
            | KeyCode::Backslash
            | KeyCode::Semicolon
            | KeyCode::Quote
            | KeyCode::Backquote
            | KeyCode::Comma
            | KeyCode::Period
            | KeyCode::Slash
    )
}

/// Modificadores que deben estar pulsados en el equipo remoto. Ctrl+Alt a
/// la vez se trata como AltGr (no se reenvía: el carácter llega como texto).
pub fn wanted_modifiers(m: egui::Modifiers) -> [(KeyCode, bool); 3] {
    let altgr = m.ctrl && m.alt;
    [
        (KeyCode::Shift, m.shift),
        (KeyCode::Control, m.ctrl && !altgr),
        (KeyCode::Alt, m.alt && !altgr),
    ]
}

/// Puntero de egui para una de las formas habituales.
pub fn cursor_icon(shape: CursorShape) -> egui::CursorIcon {
    use egui::CursorIcon as Icon;
    match shape {
        CursorShape::Default => Icon::Default,
        CursorShape::Text => Icon::Text,
        CursorShape::Hand => Icon::PointingHand,
        CursorShape::Wait => Icon::Wait,
        CursorShape::Progress => Icon::Progress,
        CursorShape::Crosshair => Icon::Crosshair,
        CursorShape::Move => Icon::Move,
        CursorShape::NotAllowed => Icon::NotAllowed,
        CursorShape::Help => Icon::Help,
        CursorShape::Hidden => Icon::None,
        CursorShape::ResizeHorizontal => Icon::ResizeHorizontal,
        CursorShape::ResizeVertical => Icon::ResizeVertical,
        CursorShape::ResizeN => Icon::ResizeNorth,
        CursorShape::ResizeS => Icon::ResizeSouth,
        CursorShape::ResizeE => Icon::ResizeEast,
        CursorShape::ResizeW => Icon::ResizeWest,
        CursorShape::ResizeNe => Icon::ResizeNorthEast,
        CursorShape::ResizeNw => Icon::ResizeNorthWest,
        CursorShape::ResizeSe => Icon::ResizeSouthEast,
        CursorShape::ResizeSw => Icon::ResizeSouthWest,
    }
}

/// Qué hay que hacer con el puntero en este fotograma, ya decidido y sin
/// egui de por medio (así se puede probar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorPlan {
    /// No se toca: el puntero no está sobre la imagen remota, así que el del
    /// ordenador vuelve a ser el que la interfaz pida en cada sitio. egui
    /// olvida lo pedido al acabar cada fotograma, así que basta con callarse.
    Leave,
    /// Que lo dibuje el sistema con una de sus formas (`None`: sin puntero).
    Shape(egui::CursorIcon),
    /// Que el sistema use la imagen de este fotograma del puntero remoto
    /// como puntero suyo de verdad: no hay nada que esconder ni que pintar.
    System(usize),
    /// Que lo pinte la interfaz encima de la imagen remota, con el del
    /// sistema escondido: solo donde el sistema no sabe de imágenes.
    Painted(usize),
}

/// Decide qué hacer con el puntero.
///
/// - `cursor`: lo que pide el escritorio remoto, o `None` si el puntero no
///   está encima de su imagen.
/// - `os_images`: el sistema sabe poner una imagen como puntero suyo.
/// - `frame`: fotograma que toca de los animados (véase [`frame_now`]).
pub fn cursor_plan(cursor: Option<&DesktopCursor>, os_images: bool, frame: usize) -> CursorPlan {
    match cursor {
        None => CursorPlan::Leave,
        // Esconder el puntero es lo único que el sistema hace mejor con una
        // imagen (en blanco) que con su forma «sin puntero»: en Windows eso
        // se esconde con `ShowCursor`, que lleva una cuenta común a todas
        // las ventanas del programa, así que otra ventana puede volver a
        // enseñarlo; un puntero propio transparente es solo de esta.
        Some(DesktopCursor::Shape(CursorShape::Hidden)) if os_images => CursorPlan::System(frame),
        Some(DesktopCursor::Shape(shape)) => CursorPlan::Shape(cursor_icon(*shape)),
        Some(DesktopCursor::Image(frames)) if frames.is_empty() => {
            // No debería llegar vacía; si llega, al menos hay un puntero.
            CursorPlan::Shape(egui::CursorIcon::Default)
        }
        Some(DesktopCursor::Image(_)) if os_images => CursorPlan::System(frame),
        Some(DesktopCursor::Image(_)) => CursorPlan::Painted(frame),
    }
}

/// Fotograma que toca de un puntero animado en el instante `time_ms`, y
/// dentro de cuántos milisegundos cambia (los animados dan vueltas sin
/// parar). `None` en la espera: no hay nada que repintar.
pub fn frame_now(delays_ms: &[u32], time_ms: u64) -> (usize, Option<u64>) {
    let total: u64 = delays_ms.iter().map(|d| u64::from(*d)).sum();
    if delays_ms.len() < 2 || total == 0 {
        return (0, None);
    }
    let mut left = time_ms % total;
    for (i, delay) in delays_ms.iter().enumerate() {
        let delay = u64::from(*delay);
        if left < delay {
            return (i, Some((delay - left).max(1)));
        }
        left -= delay;
    }
    (0, None)
}

/// Puntero del escritorio remoto tal como lo pone la interfaz.
///
/// Las formas habituales las dibuja el sistema. Las imágenes propias del
/// escritorio remoto se le entregan también al sistema, como puntero suyo de
/// verdad (`egui::Context::set_cursor_image`), que es lo que hace que se vea
/// uno solo: egui no pinta nada y no hay que esconder el del ordenador. Donde
/// el sistema no las admite (las ventanas sueltas son «viewports» inmediatos
/// y eframe no se las pasa a winit) se vuelve a pintarla aquí encima de la
/// imagen remota con el puntero del sistema escondido.
pub struct CursorPainter {
    cursor: DesktopCursor,
    /// Texturas de los fotogramas de la imagen actual (solo al pintarla).
    textures: Vec<TextureHandle>,
    /// Los fotogramas de la imagen actual sin multiplicar por el alfa, que
    /// es como los quiere el sistema. Se guardan para que egui los reconozca
    /// por su dirección y no vuelva a cargarlos en cada fotograma.
    os_frames: Vec<std::sync::Arc<[u8]>>,
    /// Imagen de un punto transparente: un puntero del sistema invisible.
    blank: Option<std::sync::Arc<[u8]>>,
}

impl Default for CursorPainter {
    fn default() -> Self {
        Self {
            cursor: DesktopCursor::Shape(CursorShape::Default),
            textures: vec![],
            os_frames: vec![],
            blank: None,
        }
    }
}

impl CursorPainter {
    pub fn set(&mut self, cursor: DesktopCursor) {
        if self.cursor != cursor {
            self.cursor = cursor;
            self.textures.clear();
            self.os_frames.clear();
        }
    }

    /// Pone el puntero para este fotograma. `pos` es dónde está el puntero,
    /// o `None` si no está sobre la imagen remota, y `scale`, los puntos de
    /// pantalla por píxel remoto.
    ///
    /// Hay que llamarla en TODOS los fotogramas mientras se pinte la imagen
    /// remota, también con `pos` a `None`: egui olvida lo pedido al acabar
    /// cada uno, y en eso se confía para que el puntero del ordenador vuelva
    /// al salir de la imagen, al cambiar de pestaña y al cerrar la sesión.
    pub fn show(&mut self, ctx: &egui::Context, pos: Option<Pos2>, scale: f32) {
        // Las imágenes como puntero del sistema solo llegan a winit desde la
        // ventana principal: las sueltas son «viewports» inmediatos y eframe
        // las atiende sin el bucle de eventos, que es lo que hace falta para
        // registrar un puntero propio.
        let os_images = ctx.viewport_id() == egui::ViewportId::ROOT;
        let delays: Vec<u32> = match &self.cursor {
            DesktopCursor::Image(frames) => frames.iter().map(|f| f.delay_ms).collect(),
            DesktopCursor::Shape(_) => vec![],
        };
        let (index, wait) = frame_now(&delays, (ctx.input(|i| i.time) * 1000.0) as u64);
        match cursor_plan(pos.map(|_| &self.cursor), os_images, index) {
            CursorPlan::Leave => return,
            CursorPlan::Shape(icon) => ctx.set_cursor_icon(icon),
            CursorPlan::System(index) => self.system_cursor(ctx, index),
            // (`pos` es `Some`: lo acaba de decir `cursor_plan`.)
            CursorPlan::Painted(index) => self.paint(ctx, index, pos.unwrap_or_default(), scale),
        }
        if let Some(wait) = wait {
            ctx.request_repaint_after(std::time::Duration::from_millis(wait));
        }
    }

    /// Entrega la imagen al sistema para que la use como puntero suyo. Si no
    /// pudiera, egui recurre a la forma que se pida aquí, que nunca es «sin
    /// puntero»: más vale el del ordenador que ninguno.
    fn system_cursor(&mut self, ctx: &egui::Context, index: usize) {
        let frames = match &self.cursor {
            // Esconderlo es lo único que el sistema hace mejor con una
            // imagen (un punto transparente) que con su forma «sin puntero»
            // (véase el porqué en `cursor_plan`), que queda de reserva por
            // si no la admitiera. Aquí solo llega esa forma, pero cualquier
            // otra se pide tal cual, no en blanco.
            DesktopCursor::Shape(shape) => {
                ctx.set_cursor_icon(cursor_icon(*shape));
                if *shape == CursorShape::Hidden {
                    let rgba = self
                        .blank
                        .get_or_insert_with(|| std::sync::Arc::from(vec![0u8; 4]))
                        .clone();
                    ctx.set_cursor_image(Some(egui::CustomCursorImage {
                        rgba,
                        size: [1, 1],
                        hotspot: [0, 0],
                    }));
                }
                return;
            }
            DesktopCursor::Image(frames) => frames.clone(),
        };
        if self.os_frames.len() != frames.len() {
            self.os_frames = frames.iter().map(|f| straight_rgba(&f.image)).collect();
        }
        let (Some(frame), Some(rgba)) = (frames.get(index), self.os_frames.get(index).cloned())
        else {
            return;
        };
        let image = &frame.image;
        // La reserva si el sistema no lo admitiera: la flecha de siempre, no
        // «sin puntero» (más vale el del ordenador que ninguno).
        ctx.set_cursor_icon(egui::CursorIcon::Default);
        // winit no admite punteros de más de 2048 píxeles de lado.
        let (Ok(width), Ok(height)) = (u16::try_from(image.width), u16::try_from(image.height))
        else {
            return;
        };
        if width == 0 || height == 0 || width > 2048 || height > 2048 {
            return;
        }
        ctx.set_cursor_image(Some(egui::CustomCursorImage {
            rgba,
            size: [width, height],
            hotspot: [
                image.hot_x.min(image.width - 1) as u16,
                image.hot_y.min(image.height - 1) as u16,
            ],
        }));
    }

    /// Pinta la imagen del puntero remoto encima de todo y esconde el del
    /// sistema (solo donde el sistema no sabe de imágenes).
    fn paint(&mut self, ctx: &egui::Context, index: usize, pos: Pos2, scale: f32) {
        let DesktopCursor::Image(frames) = &self.cursor else {
            return;
        };
        let frames = frames.clone();
        if self.textures.len() != frames.len() {
            self.textures = frames
                .iter()
                .map(|frame| {
                    let size = [frame.image.width as usize, frame.image.height as usize];
                    let image = egui::ColorImage::from_rgba_premultiplied(size, &frame.image.rgba);
                    ctx.load_texture("puntero-remoto", image, TextureOptions::LINEAR)
                })
                .collect();
        }
        let (Some(frame), Some(texture)) = (frames.get(index), self.textures.get(index)) else {
            return;
        };
        ctx.set_cursor_icon(egui::CursorIcon::None);
        let image = &frame.image;
        let hot = egui::vec2(image.hot_x as f32, image.hot_y as f32) * scale;
        let size = egui::vec2(image.width as f32, image.height as f32) * scale;
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("puntero-remoto"),
        ));
        painter.image(
            texture.id(),
            Rect::from_min_size((pos - hot).round(), size),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

/// La imagen del puntero sin multiplicar por el alfa, que es como la quiere
/// el sistema (dentro va multiplicada, como la quiere egui para pintarla).
fn straight_rgba(image: &crate::desktop::CursorImage) -> std::sync::Arc<[u8]> {
    let mut out = Vec::with_capacity(image.rgba.len());
    for pixel in image.rgba.chunks_exact(4) {
        let alpha = pixel[3];
        if alpha == 0 || alpha == 255 {
            // Los dos casos de casi todos los píxeles de un puntero: la
            // vuelta es exacta.
            out.extend_from_slice(if alpha == 0 { &[0, 0, 0, 0] } else { pixel });
            continue;
        }
        let back =
            |v: u8| ((u32::from(v) * 255 + u32::from(alpha) / 2) / u32::from(alpha)).min(255);
        out.extend_from_slice(&[
            back(pixel[0]) as u8,
            back(pixel[1]) as u8,
            back(pixel[2]) as u8,
            alpha,
        ]);
    }
    std::sync::Arc::from(out)
}

/// Teclado hacia un escritorio remoto: lleva la cuenta de lo que está
/// pulsado allí y traduce los eventos de teclado de egui. `send` es por
/// donde se le mandan las órdenes.
#[derive(Default)]
pub struct KeyRelay {
    /// Teclas (incluidos modificadores) pulsadas en el equipo remoto.
    pressed: BTreeSet<u32>,
    pressed_keys: Vec<KeyCode>,
    /// Cuándo se pidió el portapapeles al sistema para sincronizarlo: el
    /// «pegar» que llegue enseguida no es una pulsación de Ctrl+V.
    pub clipboard_requested: Option<f64>,
    /// Lo pedido era para ofrecer ficheros: su texto no se envía, se guarda.
    baseline: Baseline,
    /// Se ha visto pulsar la V…
    v_down: bool,
    /// …o ha llegado un «pegar» de una pulsación, desde la última V soltada.
    /// Si no, la V soltada era de un Ctrl+V que el sistema se quedó: sin
    /// texto en el portapapeles local, egui no da ni el «pegar» ni la tecla.
    pasted: bool,
    /// Ctrl+Alt+Fin envía Ctrl+Alt+Supr (en RDP, como el cliente de Windows).
    ctrl_alt_end: bool,
    /// Se pulsó Ctrl+V mientras se esperaba el portapapeles para ofrecer
    /// ficheros: se reenvía tras la oferta (si fuera antes, el remoto
    /// pegaría lo que tuviera antes).
    paste_after_offer: bool,
    /// Cómo se trata Alt (la tecla Opción de macOS); `None`: como en este
    /// sistema y con el ajuste en vigor (las pruebas eligen otro).
    alt_keys: Option<crate::keymap::AltKeys>,
}

impl KeyRelay {
    /// Los modificadores que se pulsan en el equipo remoto. Opción en macOS,
    /// mientras escriba caracteres, es como AltGr: el carácter llega como
    /// texto y Alt no se pulsa allí (solo con una tecla que no escribe, como
    /// Opción+F4, que se envía con Alt).
    pub fn remote_modifiers(&self, modifiers: egui::Modifiers) -> egui::Modifiers {
        let alt_keys = self
            .alt_keys
            .unwrap_or_else(crate::keymap::AltKeys::current);
        if alt_keys.composes(modifiers) {
            egui::Modifiers {
                alt: false,
                ..modifiers
            }
        } else {
            modifiers
        }
    }

    /// Queda alguna tecla pulsada en el equipo remoto.
    pub fn any_pressed(&self) -> bool {
        !self.pressed_keys.is_empty()
    }

    /// Olvida lo que estuviera pulsado (la sesión se cerró).
    pub fn clear(&mut self) {
        self.pressed.clear();
        self.pressed_keys.clear();
        self.v_down = false;
        self.pasted = false;
        self.paste_after_offer = false;
    }

    /// ¿Hay ficheros a punto de ofrecerse (se espera, o se acaba de saber,
    /// el portapapeles local)?
    fn offer_pending(&self) -> bool {
        self.baseline != Baseline::Idle
    }

    /// Un Ctrl+V de verdad mientras hay ficheros a punto de ofrecerse: irá
    /// tras la oferta. `text` es lo que había en el portapapeles local, si
    /// aún no se sabía.
    fn paste_after_offer(&mut self, text: Option<&str>) {
        trace(format_args!(
            "Ctrl+V mientras se preparan los ficheros ofrecidos: se reenvía tras la oferta"
        ));
        if self.baseline == Baseline::Waiting {
            self.baseline = Baseline::Got(text.map(str::to_string));
        }
        self.pasted = true;
        self.paste_after_offer = true;
    }

    /// Reenvía Ctrl+V (como el «pegar» que lo acompaña).
    fn paste_shortcut(&mut self, send: &mut dyn FnMut(DesktopInput)) {
        self.pasted = true;
        self.ctrl_shortcut(b'v', send);
    }

    pub fn key(&mut self, key: KeyCode, pressed: bool, send: &mut dyn FnMut(DesktopInput)) {
        // Identificador estable de la tecla para llevar la cuenta.
        let id = key.keysym();
        let changed = if pressed {
            self.pressed.insert(id)
        } else {
            self.pressed.remove(&id)
        };
        if pressed && changed {
            self.pressed_keys.push(key);
        } else if !pressed {
            self.pressed_keys.retain(|k| *k != key);
        }
        // Las repeticiones de tecla se reenvían; soltar algo no pulsado, no.
        if pressed || changed {
            send(DesktopInput::Key { key, pressed });
        }
    }

    /// Pulsa y suelta una combinación (p. ej. Ctrl+Alt+Supr).
    pub fn combo(keys: &[KeyCode], send: &mut dyn FnMut(DesktopInput)) {
        for key in keys {
            send(DesktopInput::Key {
                key: *key,
                pressed: true,
            });
        }
        for key in keys.iter().rev() {
            send(DesktopInput::Key {
                key: *key,
                pressed: false,
            });
        }
    }

    /// Deja pulsados en el equipo remoto exactamente estos modificadores.
    pub fn sync_modifiers(
        &mut self,
        modifiers: egui::Modifiers,
        send: &mut dyn FnMut(DesktopInput),
    ) {
        for (key, wanted) in wanted_modifiers(modifiers) {
            if wanted != self.pressed.contains(&key.keysym()) {
                self.key(key, wanted, send);
            }
        }
    }

    /// Envía Ctrl+letra, pulsando Ctrl si aún no lo está en el equipo remoto.
    pub fn ctrl_shortcut(&mut self, letter: u8, send: &mut dyn FnMut(DesktopInput)) {
        let held = self.pressed.contains(&KeyCode::Control.keysym());
        if !held {
            self.key(KeyCode::Control, true, send);
        }
        Self::combo(&[KeyCode::Letter(letter)], send);
        if !held {
            self.key(KeyCode::Control, false, send);
        }
    }

    /// Suelta todas las teclas que estén pulsadas en el equipo remoto.
    pub fn release(&mut self, send: &mut dyn FnMut(DesktopInput)) {
        for key in std::mem::take(&mut self.pressed_keys) {
            send(DesktopInput::Key {
                key,
                pressed: false,
            });
        }
        self.pressed.clear();
    }

    /// Trata un evento de teclado (o de copiar y pegar) de quien tiene el
    /// foco. `held` son los modificadores pulsados en este fotograma,
    /// `clipboard` dice si se sincroniza el portapapeles y `now` es la hora
    /// de egui. Devuelve si el evento era de teclado.
    pub fn event(
        &mut self,
        event: &Event,
        held: egui::Modifiers,
        clipboard: bool,
        now: f64,
        send: &mut dyn FnMut(DesktopInput),
    ) -> bool {
        match event {
            Event::Text(text) => {
                // Alt+tecla ya se envía como tecla (atajos de menú), salvo
                // la tecla Opción de macOS escribiendo caracteres.
                let held = self.remote_modifiers(held);
                if !(held.alt && !held.ctrl) {
                    send(DesktopInput::Text(text.clone()));
                }
            }
            // Ctrl+Alt+Fin: Ctrl+Alt+Supr en el remoto (el de verdad no le
            // llega nunca a la aplicación en Windows).
            Event::Key {
                key: Key::End | Key::Delete,
                pressed: true,
                repeat,
                modifiers,
                ..
            } if self.ctrl_alt_end && modifiers.ctrl && modifiers.alt && !modifiers.shift => {
                if !repeat {
                    self.secure_attention(send);
                }
            }
            Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } => {
                if *key == Key::V {
                    if *pressed {
                        self.v_down = true;
                    } else {
                        let swallowed = !self.v_down && !self.pasted;
                        self.v_down = false;
                        self.pasted = false;
                        if swallowed && (modifiers.command || modifiers.ctrl) {
                            if self.offer_pending() {
                                self.paste_after_offer(None);
                            } else {
                                trace(format_args!(
                                    "Ctrl+V sin texto en el portapapeles local: se reenvía igual"
                                ));
                                self.ctrl_shortcut(b'v', send);
                            }
                            self.pasted = false;
                        }
                    }
                }
                let Some(code) = key_code(*key) else {
                    return true;
                };
                if !pressed {
                    self.key(code, false, send);
                    return true;
                }
                // (Opción+tecla que escribe, en macOS: su carácter llega
                // como texto, sin Alt.)
                let modifiers = if is_text_key(code) {
                    self.remote_modifiers(*modifiers)
                } else {
                    *modifiers
                };
                self.sync_modifiers(modifiers, send);
                let altgr = modifiers.ctrl && modifiers.alt;
                let shortcut = (modifiers.ctrl || modifiers.alt || modifiers.mac_cmd) && !altgr;
                if !is_text_key(code) || shortcut {
                    self.key(code, true, send);
                }
            }
            // egui convierte Ctrl+C / Ctrl+X / Ctrl+V en estos eventos: se
            // reenvían como la tecla correspondiente (Ctrl ya está pulsado).
            Event::Copy => self.ctrl_shortcut(b'c', send),
            Event::Cut => self.ctrl_shortcut(b'x', send),
            Event::Paste(text) => {
                // Si el portapapeles lo acabamos de pedir nosotros
                // para sincronizarlo, nadie ha pulsado Ctrl+V.
                let requested = self
                    .clipboard_requested
                    .take()
                    .is_some_and(|at| now - at < 0.5);
                if requested && self.baseline == Baseline::Waiting {
                    // Para ofrecer ficheros: viaja con la oferta.
                    trace(format_args!(
                        "texto del portapapeles local para la oferta: {} caracteres",
                        text.chars().count()
                    ));
                    self.baseline = Baseline::Got(Some(text.clone()));
                    return true;
                }
                if !requested && self.offer_pending() {
                    self.paste_after_offer(Some(text));
                    return true;
                }
                if clipboard {
                    send(DesktopInput::ClipboardText(text.clone()));
                }
                if !requested {
                    self.paste_shortcut(send);
                }
            }
            // Con una imagen en el portapapeles local (y sin texto), egui
            // da esto en vez del «pegar»: Ctrl+V se reenvía igual.
            Event::PasteImage(_) => {
                let requested = self
                    .clipboard_requested
                    .take()
                    .is_some_and(|at| now - at < 0.5);
                if requested {
                    if self.baseline == Baseline::Waiting {
                        self.baseline = Baseline::Got(None);
                    }
                } else if self.offer_pending() {
                    self.paste_after_offer(None);
                } else {
                    self.paste_shortcut(send);
                }
            }
            _ => return false,
        }
        true
    }
}

pub struct DesktopView {
    /// Su nombre en pantalla (véase el de un terminal).
    id: egui::Id,
    backend: DesktopBackend,
    pub state: DesktopState,
    texture: Option<TextureHandle>,
    texture_epoch: u64,
    /// Tamaño del escritorio remoto, en píxeles.
    size: (u32, u32),
    pub secrets_to_save: Vec<(String, String)>,
    /// Lo que cuentan sus saltos de sus algoritmos SSH (lo pone la app).
    pub algorithms: crate::old_algorithms::Notes,
    /// Teclado: lo que está pulsado en el equipo remoto.
    keys: KeyRelay,
    buttons: [bool; 3],
    last_pointer: Option<(u16, u16)>,
    wheel_accum: egui::Vec2,
    /// Sincronizar el portapapeles de texto.
    clipboard: bool,
    /// Texto del portapapeles remoto pendiente de copiar al local.
    remote_clipboard: Option<String>,
    want_focus: bool,
    /// Espacio que tuvo la imagen la última vez que se dibujó (en puntos).
    pub last_area: egui::Vec2,
    /// Avisar al escritorio remoto del espacio de la pestaña cada vez que
    /// cambie, para que se adapte a él si sabe (RDP con «Display Control»).
    pub follow_size: bool,
    /// Último espacio del que se avisó.
    announced_area: Option<(u32, u32)>,
    /// Entregar el portapapeles local al recibir el foco, sin esperar a
    /// Ctrl+V (las aplicaciones X pegan con el botón central o
    /// Mayús+Insert, no con Ctrl+V).
    pub clipboard_on_focus: bool,
    /// Tenía el foco del teclado la última vez que se dibujó, y en qué
    /// fotograma fue (una pestaña oculta no se dibuja).
    was_focused: bool,
    last_frame: u64,
    /// Puntero que pide el escritorio remoto.
    cursor: CursorPainter,
    /// Ficheros por el portapapeles (RDP).
    files: files::FileTransfers,
    /// Distribución de teclado anunciada al equipo remoto (abreviada y
    /// entera), si la sesión la ha dicho (hoy, RDP).
    keyboard: Option<(String, String)>,
    /// El portapapeles o la contraseña que se está tecleando.
    typing: typing::Typing,
    /// Medidas de la cabecera de la pestaña.
    header: header::Header,
}

impl DesktopView {
    pub fn new(backend: DesktopBackend, clipboard: bool) -> Self {
        Self {
            id: crate::terminal::own_id(),
            backend,
            state: DesktopState::Connecting(tr("Conectando…").into()),
            texture: None,
            texture_epoch: 0,
            size: (0, 0),
            secrets_to_save: vec![],
            algorithms: Default::default(),
            keys: KeyRelay::default(),
            buttons: [false; 3],
            last_pointer: None,
            wheel_accum: egui::Vec2::ZERO,
            clipboard,
            remote_clipboard: None,
            want_focus: true,
            last_area: egui::Vec2::ZERO,
            follow_size: false,
            announced_area: None,
            clipboard_on_focus: false,
            was_focused: false,
            last_frame: 0,
            cursor: CursorPainter::default(),
            files: files::FileTransfers::default(),
            keyboard: None,
            typing: typing::Typing::default(),
            header: header::Header::default(),
        }
    }

    pub fn request_focus(&mut self) {
        self.want_focus = true;
    }

    /// ¿Hay un diálogo encima? Mientras lo haya, el teclado es suyo.
    fn is_covered(ui: &egui::Ui) -> bool {
        !ui.memory(|m| m.allows_interaction(ui.layer_id()))
    }

    pub fn close(&mut self) {
        let _ = self.backend.input.send(DesktopInput::Close);
    }

    /// Puntero que pide el escritorio remoto (para quien pinte sus
    /// ventanas por su cuenta).
    pub fn cursor(&mut self) -> &mut CursorPainter {
        &mut self.cursor
    }

    /// Texto que el escritorio remoto dejó en su portapapeles y aún no se
    /// ha copiado al local.
    pub fn take_remote_clipboard(&mut self) -> Option<String> {
        self.remote_clipboard.take()
    }

    /// Tamaño del escritorio remoto, si ya se conoce.
    pub fn remote_size(&self) -> Option<(u32, u32)> {
        (self.state == DesktopState::Connected && self.size.0 > 0).then_some(self.size)
    }

    fn send(&self, input: DesktopInput) {
        if self.state == DesktopState::Connected {
            let _ = self.backend.input.send(input);
        }
    }

    /// Por dónde se mandan las órdenes al escritorio remoto (solo con la
    /// sesión establecida).
    fn sender(&self) -> impl FnMut(DesktopInput) + use<> {
        let (input, connected) = (
            self.backend.input.clone(),
            self.state == DesktopState::Connected,
        );
        move |order| {
            if connected {
                let _ = input.send(order);
            }
        }
    }

    /// Pulsa y suelta una combinación (p. ej. Ctrl+Alt+Supr).
    pub fn send_combo(&mut self, keys: &[KeyCode]) {
        KeyRelay::combo(keys, &mut self.sender());
    }

    /// Suelta todo lo que esté pulsado en el equipo remoto.
    fn release_all(&mut self) {
        let mut send = self.sender();
        self.keys.release(&mut send);
        if let Some((x, y)) = self.last_pointer {
            for (i, button) in [MouseButton::Left, MouseButton::Middle, MouseButton::Right]
                .into_iter()
                .enumerate()
            {
                if std::mem::take(&mut self.buttons[i]) {
                    self.send(DesktopInput::PointerButton {
                        button,
                        pressed: false,
                        x,
                        y,
                    });
                }
            }
        }
    }

    /// Procesa los avisos pendientes del escritorio remoto.
    pub fn poll(&mut self) {
        while let Ok(event) = self.backend.events.try_recv() {
            match event {
                DesktopEvent::Status(s) => {
                    if matches!(self.state, DesktopState::Connecting(_)) {
                        self.state = DesktopState::Connecting(s);
                    }
                }
                DesktopEvent::Connected => self.state = DesktopState::Connected,
                // Que el de allí esté vacío no es haber copiado nada: el de
                // aquí se queda como está. (Los servidores VNC lo mandan así
                // al conectar si no tienen nada copiado.)
                DesktopEvent::ClipboardText(text) => {
                    if self.clipboard && !text.is_empty() {
                        self.remote_clipboard = Some(text);
                    }
                }
                DesktopEvent::Cursor(cursor) => self.cursor.set(cursor),
                DesktopEvent::SaveSecrets(s) => self.secrets_to_save.extend(s),
                DesktopEvent::Files(event) => self.files.on_event(event),
                DesktopEvent::Notice { text, error } => {
                    self.files
                        .on_event(crate::desktop::files::FileEvent::Notice { text, error });
                }
                DesktopEvent::Keyboard { short, name } => self.keyboard = Some((short, name)),
                DesktopEvent::Typing(event) => self.on_typing(event),
                DesktopEvent::Closed(err) => {
                    self.files.closed();
                    self.typing_closed();
                    self.keys.clear();
                    self.buttons = [false; 3];
                    self.state = DesktopState::Closed(err);
                }
            }
        }
    }

    /// Copia a la textura lo que haya cambiado en la imagen remota.
    fn update_texture(&mut self, ctx: &egui::Context) {
        let mut frame = self.backend.frame.lock().unwrap();
        let (w, h) = (frame.width() as usize, frame.height() as usize);
        if w == 0 || h == 0 {
            return;
        }
        let options = TextureOptions::LINEAR;
        if self.texture.is_none() || self.texture_epoch != frame.epoch() {
            frame.take_dirty();
            let image = egui::ColorImage::from_rgba_premultiplied([w, h], &frame.pixels);
            match &mut self.texture {
                Some(texture) => texture.set(image, options),
                None => self.texture = Some(ctx.load_texture("escritorio-remoto", image, options)),
            }
            self.texture_epoch = frame.epoch();
            self.size = (w as u32, h as u32);
        } else if let Some(dirty) = frame.take_dirty()
            && let Some(texture) = &mut self.texture
        {
            let (dx, dy) = (dirty.x as usize, dirty.y as usize);
            let (dw, dh) = (dirty.width as usize, dirty.height as usize);
            let mut region = Vec::with_capacity(dw * dh * 4);
            for row in dy..dy + dh {
                let start = (row * w + dx) * 4;
                region.extend_from_slice(&frame.pixels[start..start + dw * 4]);
            }
            let image = egui::ColorImage::from_rgba_premultiplied([dw, dh], &region);
            texture.set_partial([dx, dy], image, options);
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.poll();
        match &self.state {
            DesktopState::Connecting(msg) => {
                ui.centered_and_justified(|ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(crate::mask::foreign(msg));
                    });
                });
                return;
            }
            DesktopState::Closed(err) => {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| match err {
                    Some(e) => {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            trf!("Sesión cerrada: {error}", error = crate::mask::foreign(e)),
                        );
                    }
                    None => {
                        ui.label(tr("Sesión de escritorio remoto finalizada."));
                    }
                });
                return;
            }
            DesktopState::Connected => {}
        }

        self.typing_ui(ui);
        self.update_texture(ui.ctx());
        if let Some(text) = self.remote_clipboard.take() {
            ui.ctx().copy_text(text);
        }

        let avail = ui.available_size();
        self.last_area = avail;
        if self.follow_size {
            // (Con la ventana minimizada o la pestaña casi sin sitio no hay
            // tamaño que merezca pedirse.)
            let area = (avail.x.round() as u32, avail.y.round() as u32);
            if area.0 >= 64 && area.1 >= 64 && self.announced_area != Some(area) {
                self.announced_area = Some(area);
                self.send(DesktopInput::Resize {
                    width: area.0,
                    height: area.1,
                });
            }
        }
        // Ficheros que se arrastran desde el sistema hasta la pestaña.
        let dragging_files = self.accept_dropped_files(ui);
        let (area, response) = crate::terminal::named_area(ui, self.id, avail);
        let (rw, rh) = (self.size.0.max(1) as f32, self.size.1.max(1) as f32);
        // Se reduce para caber, pero nunca se amplía (se vería borroso).
        let scale = (area.width() / rw).min(area.height() / rh).min(1.0);
        let shown = egui::vec2(rw * scale, rh * scale);
        let rect = Rect::from_center_size(area.center(), shown);
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, Color32::BLACK);
        if let Some(texture) = &self.texture {
            painter.image(
                texture.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        if dragging_files {
            Self::drop_hint(ui, area);
        }
        let size = self.size;
        let to_remote = |pos: Pos2| -> (u16, u16) {
            let x = ((pos.x - rect.min.x) / scale).clamp(0.0, (size.0.max(1) - 1) as f32);
            let y = ((pos.y - rect.min.y) / scale).clamp(0.0, (size.1.max(1) - 1) as f32);
            (x as u16, y as u16)
        };

        // --- Foco -----------------------------------------------------------
        // (Con un diálogo encima no se puede tener: se espera a que se quite.)
        let wanted = self.want_focus && !Self::is_covered(ui);
        if wanted || response.clicked() || response.drag_started() {
            response.request_focus();
            self.want_focus = false;
        }
        let has_focus = response.has_focus();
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
        } else if self.keys.any_pressed() {
            // Al perder el foco no deben quedar teclas «pegadas» en remoto.
            self.release_all();
        }

        // Los modificadores se sincronizan justo antes de cada tecla (con el
        // estado que tenían en ese instante) y otra vez al final: así una
        // combinación tecleada muy rápido no pierde su Ctrl o su Mayús.
        let modifiers = ui.input(|i| i.modifiers);

        // --- Eventos de ratón y teclado ----------------------------------------
        let over = response.contains_pointer();
        for event in ui.input(|i| i.events.clone()) {
            if self.holds_back(&event) {
                continue;
            }
            match event {
                Event::PointerMoved(pos) => {
                    if over || self.buttons.iter().any(|b| *b) {
                        let (x, y) = to_remote(pos);
                        if self.last_pointer != Some((x, y)) {
                            self.last_pointer = Some((x, y));
                            self.send(DesktopInput::PointerMove { x, y });
                        }
                    }
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } => {
                    let (index, button) = match button {
                        egui::PointerButton::Primary => (0, MouseButton::Left),
                        egui::PointerButton::Middle => (1, MouseButton::Middle),
                        egui::PointerButton::Secondary => (2, MouseButton::Right),
                        _ => continue,
                    };
                    let (x, y) = to_remote(pos);
                    if pressed {
                        if !over || !rect.contains(pos) {
                            continue;
                        }
                        self.buttons[index] = true;
                    } else if !std::mem::take(&mut self.buttons[index]) {
                        continue;
                    }
                    self.last_pointer = Some((x, y));
                    self.send(DesktopInput::PointerButton {
                        button,
                        pressed,
                        x,
                        y,
                    });
                }
                Event::MouseWheel { unit, delta, .. } if over => {
                    let notches = match unit {
                        egui::MouseWheelUnit::Point => delta / 50.0,
                        egui::MouseWheelUnit::Line => delta,
                        egui::MouseWheelUnit::Page => delta * 5.0,
                    };
                    self.wheel_accum += notches;
                    let (x, y) = self.last_pointer.unwrap_or((0, 0));
                    for (value, horizontal) in [
                        (&mut self.wheel_accum.y, false),
                        (&mut self.wheel_accum.x, true),
                    ] {
                        let whole = value.trunc();
                        if whole != 0.0 {
                            *value -= whole;
                            let _ = self.backend.input.send(DesktopInput::Wheel {
                                x,
                                y,
                                delta: whole.clamp(-20.0, 20.0) as i16,
                                horizontal,
                            });
                        }
                    }
                }
                // El portapapeles local pedido para ofrecer ficheros: se
                // atiende aunque la imagen no tenga el foco (se acaba de
                // soltar algo sobre ella desde otra aplicación).
                event @ (Event::Paste(_) | Event::PasteImage(_))
                    if !has_focus && self.keys.baseline == Baseline::Waiting =>
                {
                    let now = ui.input(|i| i.time);
                    let mut send = self.sender();
                    self.keys
                        .event(&event, modifiers, self.clipboard, now, &mut send);
                }
                // Teclado y copiar y pegar, de quien tiene el foco.
                event if has_focus => {
                    let now = ui.input(|i| i.time);
                    let mut send = self.sender();
                    self.keys
                        .event(&event, modifiers, self.clipboard, now, &mut send);
                }
                _ => {}
            }
        }
        let typing = self.is_typing();
        if has_focus && !typing {
            let mut send = self.sender();
            let modifiers = self.keys.remote_modifiers(modifiers);
            self.keys.sync_modifiers(modifiers, &mut send);
        }
        self.flush_pending_offer(ui);
        // El puntero que pide el escritorio remoto, mientras esté encima (o
        // se esté arrastrando algo que empezó en él). Se pide en todos los
        // fotogramas, y fuera no se pide nada: así el puntero del ordenador
        // vuelve al salir de la imagen, al cambiar de pestaña y al cerrar.
        let on_image = ui
            .input(|i| i.pointer.latest_pos())
            .filter(|pos| (over && rect.contains(*pos)) || self.buttons.iter().any(|b| *b));
        if typing && on_image.is_some() {
            // El ratón no llega al equipo remoto hasta que se acabe.
            ui.ctx().set_cursor_icon(egui::CursorIcon::Progress);
        }
        self.cursor
            .show(ui.ctx(), on_image.filter(|_| !typing), scale);
        // Al volver a esta pestaña (o a la ventana) el portapapeles local
        // puede haber cambiado: se pide para entregarlo.
        let window_back = ui.input(|i| {
            i.events
                .iter()
                .any(|event| matches!(event, Event::WindowFocused(true)))
        });
        // Si no se dibujó en el fotograma anterior, la pestaña estaba oculta.
        let frame = ui.ctx().cumulative_frame_nr();
        let shown_before = self.was_focused && frame <= self.last_frame + 1;
        self.last_frame = frame;
        if has_focus && (!shown_before || window_back) && self.clipboard && self.clipboard_on_focus
        {
            self.keys.clipboard_requested = Some(ui.input(|i| i.time));
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
        self.was_focused = has_focus;
    }
}

impl Drop for DesktopView {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::desktop::{CursorFrame, CursorImage, Framebuffer};
    use std::sync::Arc;

    fn image_cursor(frames: &[u32]) -> DesktopCursor {
        let frames: Vec<CursorFrame> = frames
            .iter()
            .map(|delay_ms| CursorFrame {
                image: Arc::new(CursorImage {
                    width: 2,
                    height: 2,
                    hot_x: 0,
                    hot_y: 1,
                    rgba: vec![255; 16],
                }),
                delay_ms: *delay_ms,
            })
            .collect();
        DesktopCursor::Image(Arc::from(frames))
    }

    /// Un fotograma con el puntero donde diga `pos`, y lo que de él sale
    /// hacia el sistema.
    fn frame(
        ctx: &egui::Context,
        painter: &mut CursorPainter,
        pos: Option<Pos2>,
    ) -> egui::PlatformOutput {
        let mut out = ctx.run_pass(Default::default(), |ctx| painter.show(ctx, pos, 1.0));
        let platform = std::mem::take(&mut out.platform_output);
        // (Las texturas de egui protestan si se tiran sin aplicar.)
        out.drop_without_applying_deltas();
        platform
    }

    /// Lo que de verdad sale de egui hacia el sistema en cada fotograma,
    /// que es lo que decide si se ven uno o dos punteros: encima de la
    /// imagen, el del servidor; fuera, nada (y así vuelve el del ordenador).
    #[test]
    fn what_egui_asks_the_system_for() {
        let ctx = egui::Context::default();
        let mut painter = CursorPainter::default();
        let over = Pos2::new(10.0, 10.0);
        // Con la imagen del servidor: se le entrega al sistema como puntero
        // suyo, con su punto caliente, y NO se le pide esconder el del
        // ordenador (eso es lo que no siempre funciona en Windows).
        painter.set(image_cursor(&[0]));
        let out = frame(&ctx, &mut painter, Some(over));
        let image = out
            .cursor_image
            .expect("el puntero del servidor va al sistema");
        assert_eq!(image.size, [2, 2]);
        assert_eq!(image.hotspot, [0, 1]);
        assert_ne!(out.cursor_icon, egui::CursorIcon::None);
        // Al salir de la imagen no se pide nada: el puntero del ordenador
        // vuelve a ser el que pida el resto de la interfaz.
        let out = frame(&ctx, &mut painter, None);
        assert!(out.cursor_image.is_none());
        assert_eq!(out.cursor_icon, egui::CursorIcon::Default);
        // Una forma conocida: la del sistema, sin imagen de por medio.
        painter.set(DesktopCursor::Shape(CursorShape::Text));
        let out = frame(&ctx, &mut painter, Some(over));
        assert!(out.cursor_image.is_none());
        assert_eq!(out.cursor_icon, egui::CursorIcon::Text);
        // Escondido: un puntero del sistema transparente (y «sin puntero»
        // de reserva), no una capa pintada encima.
        painter.set(DesktopCursor::Shape(CursorShape::Hidden));
        let out = frame(&ctx, &mut painter, Some(over));
        let image = out
            .cursor_image
            .expect("escondido es un puntero transparente");
        assert_eq!(image.size, [1, 1]);
        assert!(image.rgba.iter().all(|b| *b == 0));
        assert_eq!(out.cursor_icon, egui::CursorIcon::None);
        // Y también desde escondido vuelve el del ordenador al salir.
        let out = frame(&ctx, &mut painter, None);
        assert!(out.cursor_image.is_none());
        assert_eq!(out.cursor_icon, egui::CursorIcon::Default);
    }

    /// Qué puntero se pide en cada caso.
    #[test]
    fn cursor_plan_asks_for_one_pointer() {
        let shape = DesktopCursor::Shape(CursorShape::Text);
        let hidden = DesktopCursor::Shape(CursorShape::Hidden);
        let image = image_cursor(&[0]);
        // Fuera de la imagen remota no se toca: vuelve el del ordenador.
        assert_eq!(cursor_plan(None, true, 0), CursorPlan::Leave);
        assert_eq!(cursor_plan(None, false, 0), CursorPlan::Leave);
        // Una forma conocida la dibuja el sistema, haya imágenes o no.
        for os in [true, false] {
            assert_eq!(
                cursor_plan(Some(&shape), os, 0),
                CursorPlan::Shape(egui::CursorIcon::Text)
            );
        }
        // Una imagen: el puntero del sistema donde se pueda, pintada donde no.
        assert_eq!(cursor_plan(Some(&image), true, 0), CursorPlan::System(0));
        assert_eq!(cursor_plan(Some(&image), false, 0), CursorPlan::Painted(0));
        // Esconderlo: con un puntero en blanco del sistema si se puede.
        assert_eq!(cursor_plan(Some(&hidden), true, 0), CursorPlan::System(0));
        assert_eq!(
            cursor_plan(Some(&hidden), false, 0),
            CursorPlan::Shape(egui::CursorIcon::None)
        );
        // Una imagen sin fotogramas no deja al usuario sin puntero.
        let empty = DesktopCursor::Image(Arc::from(Vec::new()));
        assert_eq!(
            cursor_plan(Some(&empty), true, 0),
            CursorPlan::Shape(egui::CursorIcon::Default)
        );
    }

    /// El fotograma que toca de un puntero animado.
    #[test]
    fn animated_cursor_frames() {
        // Uno solo: ni fotograma que elegir ni repintado que pedir.
        assert_eq!(frame_now(&[], 0), (0, None));
        assert_eq!(frame_now(&[50], 1234), (0, None));
        // Sin duración tampoco hay vuelta que dar.
        assert_eq!(frame_now(&[0, 0], 1234), (0, None));
        // Dos de 100 ms: dan vueltas sin parar.
        assert_eq!(frame_now(&[100, 100], 0), (0, Some(100)));
        assert_eq!(frame_now(&[100, 100], 40), (0, Some(60)));
        assert_eq!(frame_now(&[100, 100], 100), (1, Some(100)));
        assert_eq!(frame_now(&[100, 100], 199), (1, Some(1)));
        assert_eq!(frame_now(&[100, 100], 200), (0, Some(100)));
    }

    /// La vuelta al alfa sin multiplicar (como lo quiere el sistema).
    #[test]
    fn straight_alpha_round_trip() {
        let image = CursorImage {
            width: 3,
            height: 1,
            hot_x: 0,
            hot_y: 0,
            // Opaco, transparente y medio transparente (ya multiplicado).
            rgba: vec![10, 20, 30, 255, 99, 99, 99, 0, 64, 32, 16, 128],
        };
        let out = straight_rgba(&image);
        assert_eq!(&out[..4], &[10, 20, 30, 255]);
        assert_eq!(&out[4..8], &[0, 0, 0, 0]);
        assert_eq!(out[7], 0);
        // 64/128 ≈ 0,5 → 128 (±1 por el redondeo).
        assert!((i32::from(out[8]) - 128).abs() <= 1, "{:?}", &out[8..12]);
        assert_eq!(out[11], 128);
    }

    #[test]
    fn key_mapping() {
        assert_eq!(key_code(Key::A), Some(KeyCode::Letter(b'a')));
        assert_eq!(key_code(Key::Z), Some(KeyCode::Letter(b'z')));
        assert_eq!(key_code(Key::Num7), Some(KeyCode::Digit(7)));
        assert_eq!(key_code(Key::F12), Some(KeyCode::F(12)));
        assert_eq!(key_code(Key::Delete), Some(KeyCode::Delete));
        // Variantes con Mayús (no son teclas físicas): llegan como texto.
        assert_eq!(key_code(Key::Colon), None);
        assert!(is_text_key(KeyCode::Letter(b'q')) && is_text_key(KeyCode::Space));
        assert!(!is_text_key(KeyCode::Enter) && !is_text_key(KeyCode::F(5)));
    }

    #[test]
    fn altgr_is_not_forwarded_as_ctrl_alt() {
        let m = |ctrl, alt, shift| egui::Modifiers {
            ctrl,
            alt,
            shift,
            ..Default::default()
        };
        let state = |mods| wanted_modifiers(mods).map(|(_, down)| down);
        assert_eq!(state(m(true, false, false)), [false, true, false]);
        assert_eq!(state(m(false, true, true)), [true, false, true]);
        // Ctrl+Alt (AltGr en teclados españoles): no se pulsa nada en remoto.
        assert_eq!(state(m(true, true, false)), [false, false, false]);
    }

    fn mods(ctrl: bool, alt: bool) -> egui::Modifiers {
        egui::Modifiers {
            ctrl,
            alt,
            command: ctrl,
            ..Default::default()
        }
    }

    fn key_event(key: Key, pressed: bool, repeat: bool, modifiers: egui::Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat,
            modifiers,
        }
    }

    /// Lo que la interfaz envía al remoto para estos eventos.
    fn relay(keys: &mut KeyRelay, events: &[Event]) -> Vec<DesktopInput> {
        let mut sent = Vec::new();
        for event in events {
            let held = match event {
                Event::Key { modifiers, .. } => *modifiers,
                _ => egui::Modifiers::default(),
            };
            keys.event(event, held, true, 10.0, &mut |input| sent.push(input));
        }
        sent
    }

    fn keys(list: &[(KeyCode, bool)]) -> Vec<DesktopInput> {
        list.iter()
            .map(|&(key, pressed)| DesktopInput::Key { key, pressed })
            .collect()
    }

    #[test]
    fn ctrl_alt_end_sends_ctrl_alt_del() {
        let ctrl_alt_del = keys(&[
            (KeyCode::Control, true),
            (KeyCode::Alt, true),
            (KeyCode::Delete, true),
            (KeyCode::Delete, false),
            (KeyCode::Alt, false),
            (KeyCode::Control, false),
        ]);
        let mut rdp = KeyRelay {
            ctrl_alt_end: true,
            ..Default::default()
        };
        let both = mods(true, true);
        assert_eq!(
            relay(
                &mut rdp,
                &[
                    key_event(Key::End, true, false, both),
                    // Si se deja pulsada, una sola vez.
                    key_event(Key::End, true, true, both),
                    key_event(Key::End, false, false, both),
                ]
            ),
            ctrl_alt_del
        );
        // El Ctrl+Alt+Supr local, si llega (fuera de Windows), igual.
        assert_eq!(
            relay(&mut rdp, &[key_event(Key::Delete, true, false, both)]),
            ctrl_alt_del
        );
        // Fin con solo Ctrl, o con Mayús además: Fin, como siempre.
        let ctrl = mods(true, false);
        assert_eq!(
            relay(&mut rdp, &[key_event(Key::End, true, false, ctrl)]),
            keys(&[(KeyCode::Control, true), (KeyCode::End, true)])
        );
        // Sin la opción (VNC, servidor X): Fin (Ctrl+Alt es AltGr).
        let mut other = KeyRelay::default();
        assert_eq!(
            relay(&mut other, &[key_event(Key::End, true, false, both)]),
            keys(&[(KeyCode::End, true)])
        );
    }

    #[test]
    fn the_mac_option_key_types_characters_on_the_remote() {
        use crate::keymap::{AltKeys, OptionKey, System};
        let option = mods(false, true);
        // Una tecla con Opción y su texto, y lo que queda pulsado al acabar
        // el fotograma.
        let typed = |alt_keys: AltKeys, key: Key, text: Option<&str>| {
            let mut keys = KeyRelay {
                alt_keys: Some(alt_keys),
                ..Default::default()
            };
            let mut sent = vec![];
            let mut events = vec![key_event(key, true, false, option)];
            events.extend(text.map(|t| Event::Text(t.into())));
            for event in &events {
                keys.event(event, option, true, 10.0, &mut |input| sent.push(input));
            }
            let held = keys.remote_modifiers(option);
            keys.sync_modifiers(held, &mut |input| sent.push(input));
            sent
        };
        let mac = AltKeys {
            system: System::Mac,
            option: OptionKey::Characters,
        };
        // Opción+2 en un Mac español: la @ llega como texto (el remoto la
        // teclea con su distribución) y Alt no se pulsa allí.
        assert_eq!(
            typed(mac, Key::Num2, Some("@")),
            vec![DesktopInput::Text("@".into())]
        );
        assert_eq!(
            typed(mac, Key::Pipe, Some("|")),
            vec![DesktopInput::Text("|".into())]
        );
        // Opción+F4 sí lleva Alt.
        assert_eq!(
            typed(mac, Key::F4, None),
            keys(&[
                (KeyCode::Alt, true),
                (KeyCode::F(4), true),
                (KeyCode::Alt, false)
            ])
        );
        // Con Opción como Meta, o fuera de macOS, Alt+2 es Alt+2 (un atajo
        // de menú), como siempre.
        for system in [System::Mac, System::Other] {
            let alt_keys = AltKeys {
                system,
                option: if system == System::Mac {
                    OptionKey::Meta
                } else {
                    OptionKey::Characters
                },
            };
            assert_eq!(
                typed(alt_keys, Key::Num2, Some("2")),
                keys(&[(KeyCode::Alt, true), (KeyCode::Digit(2), true)]),
                "{system:?}"
            );
        }
    }

    #[test]
    fn ctrl_v_reaches_the_remote_even_without_text_in_the_local_clipboard() {
        let ctrl_v = keys(&[
            (KeyCode::Control, true),
            (KeyCode::Letter(b'v'), true),
            (KeyCode::Letter(b'v'), false),
            (KeyCode::Control, false),
        ]);
        let ctrl = mods(true, false);
        // Sin texto en el portapapeles local egui no da ni el «pegar» ni la
        // pulsación de la V: solo la V al soltarla. Se reenvía Ctrl+V.
        let mut relay_keys = KeyRelay::default();
        assert_eq!(
            relay(&mut relay_keys, &[key_event(Key::V, false, false, ctrl)]),
            ctrl_v
        );
        // Con texto: el «pegar» (que entrega el texto y Ctrl+V) y la V
        // suelta, que ya no añade nada.
        let sent = relay(
            &mut relay_keys,
            &[
                Event::Paste("local".into()),
                key_event(Key::V, false, false, ctrl),
            ],
        );
        let mut expected = vec![DesktopInput::ClipboardText("local".into())];
        expected.extend(ctrl_v.clone());
        assert_eq!(sent, expected);
        // Con una imagen: Ctrl+V, sin texto.
        assert_eq!(
            relay(
                &mut relay_keys,
                &[
                    Event::PasteImage(std::sync::Arc::new(egui::ColorImage::filled(
                        [1, 1],
                        Color32::WHITE
                    ))),
                    key_event(Key::V, false, false, ctrl),
                ],
            ),
            ctrl_v
        );
        // Una V normal (sin Ctrl): se pulsa y se suelta como texto.
        assert_eq!(
            relay(
                &mut relay_keys,
                &[
                    key_event(Key::V, true, false, egui::Modifiers::default()),
                    Event::Text("v".into()),
                    key_event(Key::V, false, false, egui::Modifiers::default()),
                ],
            ),
            vec![DesktopInput::Text("v".into())]
        );
    }

    #[test]
    fn the_clipboard_asked_for_an_offer_is_kept_not_pasted() {
        let mut keys = KeyRelay {
            clipboard_requested: Some(9.9),
            baseline: Baseline::Waiting,
            ..Default::default()
        };
        assert_eq!(relay(&mut keys, &[Event::Paste("antes".into())]), vec![]);
        assert_eq!(keys.baseline, Baseline::Got(Some("antes".into())));
        // Con una imagen en el portapapeles: no había texto.
        let mut keys = KeyRelay {
            clipboard_requested: Some(9.9),
            baseline: Baseline::Waiting,
            ..Default::default()
        };
        let image = std::sync::Arc::new(egui::ColorImage::filled([1, 1], Color32::WHITE));
        assert_eq!(relay(&mut keys, &[Event::PasteImage(image)]), vec![]);
        assert_eq!(keys.baseline, Baseline::Got(None));
        // Un Ctrl+V de verdad mientras se espera (con texto, sin él o con una
        // imagen): no sale aún; irá tras la oferta.
        let ctrl = mods(true, false);
        for events in [
            vec![Event::Paste("pegado".into())],
            vec![key_event(Key::V, false, false, ctrl)],
            vec![Event::PasteImage(std::sync::Arc::new(
                egui::ColorImage::filled([1, 1], Color32::WHITE),
            ))],
        ] {
            let mut keys = KeyRelay {
                baseline: Baseline::Waiting,
                ..Default::default()
            };
            assert_eq!(relay(&mut keys, &events), vec![], "{events:?}");
            assert!(keys.paste_after_offer, "{events:?}");
            assert!(matches!(keys.baseline, Baseline::Got(_)));
        }

        // Pedido para sincronizarlo (no para ofrecer): se envía el texto,
        // pero no es un Ctrl+V.
        let mut keys = KeyRelay {
            clipboard_requested: Some(9.9),
            ..Default::default()
        };
        assert_eq!(
            relay(&mut keys, &[Event::Paste("sincronizado".into())]),
            vec![DesktopInput::ClipboardText("sincronizado".into())]
        );
    }

    /// Lo que se copia en el servidor llega al portapapeles de aquí. Que no
    /// tenga nada copiado, no: borraría lo que hubiera.
    #[test]
    fn an_empty_clipboard_from_the_other_side_erases_nothing() {
        let (input, _orders) = tokio::sync::mpsc::unbounded_channel();
        let (session, events) = std::sync::mpsc::channel();
        let backend = DesktopBackend {
            input,
            events,
            frame: Framebuffer::shared(800, 500),
        };
        let mut view = DesktopView::new(backend, true);
        let ctx = egui::Context::default();
        let copied = |view: &mut DesktopView| -> Vec<String> {
            let mut output = ctx.run_ui(Default::default(), |ui| view.ui(ui));
            output.textures_delta.clear();
            let commands = output.platform_output.commands.iter();
            commands
                .filter_map(|command| match command {
                    egui::OutputCommand::CopyText(text) => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        let send = |text: &str| {
            let event = DesktopEvent::ClipboardText(text.into());
            session.send(event).unwrap();
        };
        session.send(DesktopEvent::Connected).unwrap();
        send("");
        assert!(copied(&mut view).is_empty());
        send("lo de allí");
        assert_eq!(copied(&mut view), ["lo de allí"]);
        // Ni si es lo último que dice.
        send("otra cosa");
        send("");
        assert_eq!(copied(&mut view), ["otra cosa"]);
    }
}
