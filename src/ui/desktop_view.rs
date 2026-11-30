//! Vista de un escritorio remoto integrado (RDP o VNC): muestra la imagen
//! y traduce ratón, teclado y portapapeles.

use std::collections::BTreeSet;

use egui::{Color32, Event, EventFilter, Key, Pos2, Rect, Sense, TextureHandle, TextureOptions};

use crate::desktop::{
    CursorShape, DesktopBackend, DesktopCursor, DesktopEvent, DesktopInput, KeyCode, MouseButton,
};
use crate::i18n::tr;
use crate::trf;

mod files;
mod keyboard;

pub use keyboard::{keyboard_row, keyboard_setting};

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

/// Puntero del escritorio remoto tal como lo pone la interfaz: las formas
/// habituales las dibuja el sistema; las imágenes propias, egui, encima de
/// todo y con el puntero del sistema escondido.
pub struct CursorPainter {
    cursor: DesktopCursor,
    /// Texturas de los fotogramas de la imagen actual (se crean al usarla).
    textures: Vec<TextureHandle>,
}

impl Default for CursorPainter {
    fn default() -> Self {
        Self {
            cursor: DesktopCursor::Shape(CursorShape::Default),
            textures: vec![],
        }
    }
}

impl CursorPainter {
    pub fn set(&mut self, cursor: DesktopCursor) {
        if self.cursor != cursor {
            self.cursor = cursor;
            self.textures.clear();
        }
    }

    /// Pone el puntero para este fotograma. `pos` es dónde está y `scale`,
    /// los puntos de pantalla por píxel remoto.
    pub fn show(&mut self, ctx: &egui::Context, pos: Pos2, scale: f32) {
        let frames = match &self.cursor {
            DesktopCursor::Shape(shape) => {
                ctx.set_cursor_icon(cursor_icon(*shape));
                return;
            }
            DesktopCursor::Image(frames) => frames.clone(),
        };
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
        // Fotograma que toca (los animados dan vueltas sin parar).
        let total: u64 = frames.iter().map(|f| f.delay_ms as u64).sum();
        let mut index = 0;
        if frames.len() > 1 && total > 0 {
            let mut left = (ctx.input(|i| i.time) * 1000.0) as u64 % total;
            for (i, frame) in frames.iter().enumerate() {
                if left < frame.delay_ms as u64 {
                    index = i;
                    let wait = frame.delay_ms as u64 - left;
                    ctx.request_repaint_after(std::time::Duration::from_millis(wait.max(1)));
                    break;
                }
                left -= frame.delay_ms as u64;
            }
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
    backend: DesktopBackend,
    pub state: DesktopState,
    texture: Option<TextureHandle>,
    texture_epoch: u64,
    /// Tamaño del escritorio remoto, en píxeles.
    size: (u32, u32),
    pub secrets_to_save: Vec<(String, String)>,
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
}

impl DesktopView {
    pub fn new(backend: DesktopBackend, clipboard: bool) -> Self {
        Self {
            backend,
            state: DesktopState::Connecting(tr("Conectando…").into()),
            texture: None,
            texture_epoch: 0,
            size: (0, 0),
            secrets_to_save: vec![],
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
        }
    }

    pub fn request_focus(&mut self) {
        self.want_focus = true;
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
                DesktopEvent::ClipboardText(text) => {
                    if self.clipboard {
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
                DesktopEvent::Closed(err) => {
                    self.files.closed();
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
                        ui.label(msg);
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
                            trf!("Sesión cerrada: {error}", error = e),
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
        let (area, response) = ui.allocate_exact_size(avail, Sense::click_and_drag());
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
        if self.want_focus || response.clicked() || response.drag_started() {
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
        if has_focus {
            let mut send = self.sender();
            let modifiers = self.keys.remote_modifiers(modifiers);
            self.keys.sync_modifiers(modifiers, &mut send);
        }
        self.flush_pending_offer(ui);
        // El puntero que pide el escritorio remoto, mientras esté encima (o
        // se esté arrastrando algo que empezó en él).
        if let Some(pos) = ui.input(|i| i.pointer.latest_pos())
            && ((over && rect.contains(pos)) || self.buttons.iter().any(|b| *b))
        {
            self.cursor.show(ui.ctx(), pos, scale);
        }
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
}
