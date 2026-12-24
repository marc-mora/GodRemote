//! Traducción de la entrada de la interfaz a eventos RDP.

use ironrdp_connector::DesktopSize;
use ironrdp_pdu::input::MousePdu;
use ironrdp_pdu::input::fast_path::{FastPathInputEvent, KeyboardFlags, SynchronizeFlags};
use ironrdp_pdu::input::mouse::PointerFlags;
use ironrdp_pdu::rdp::capability_sets::InputFlags;

use crate::desktop::{DesktopInput, KeyCode, MouseButton};
use crate::rdp::keyboard::{self, Layout, Stroke};

/// Una muesca de rueda, en las unidades de RDP.
const WHEEL_NOTCH: i16 = 120;
const SCANCODE_ENTER: u8 = 0x1C;
const SCANCODE_TAB: u8 = 0x0F;
/// Alt derecho (AltGr), con el prefijo extendido.
const SCANCODE_ALT: u8 = 0x38;

/// Traduce la entrada de la interfaz a eventos RDP de vía rápida.
///
/// El teclado remoto tiene la distribución que se anunció al conectar
/// (`layout`; véase [`crate::rdp::keyboard`]). Cada carácter de un
/// [`DesktopInput::Text`] se teclea con la tecla que lo produce en ella, con
/// su Mayús o su AltGr: es lo que entienden todos los servidores y
/// aplicaciones, y permite combinarlo con Alt. Solo lo que no tiene tecla
/// propia viaja como evento Unicode, que no todos los servidores saben
/// inyectar. Con una distribución fuera del catálogo (`layout` vacío) todo
/// el texto va como Unicode, salvo el espacio, Intro y el tabulador.
///
/// Las teclas sueltas ([`DesktopInput::Key`], los atajos) van con la tecla
/// que da esa letra o ese signo en la distribución; las que no son texto
/// (flechas, F1…), con su posición de siempre.
pub(super) struct InputEncoder {
    width: u16,
    height: u16,
    /// Distribución anunciada al servidor, si es del catálogo.
    layout: Option<&'static Layout>,
    /// El servidor admite eventos de teclado Unicode.
    unicode: bool,
    /// El servidor admite la rueda horizontal.
    horizontal_wheel: bool,
    /// Última posición del puntero enviada al servidor.
    pointer: Option<(u16, u16)>,
    /// Modificadores que la interfaz mantiene pulsados.
    shift: bool,
    control: bool,
    alt: bool,
}

impl InputEncoder {
    pub(super) fn new(
        size: DesktopSize,
        flags: InputFlags,
        layout: Option<&'static Layout>,
    ) -> Self {
        let mut encoder = Self {
            width: size.width,
            height: size.height,
            layout,
            unicode: false,
            horizontal_wheel: false,
            pointer: None,
            shift: false,
            control: false,
            alt: false,
        };
        encoder.set_capabilities(flags);
        encoder
    }

    /// Lo que el servidor dice admitir (puede cambiar al reactivar la sesión).
    pub(super) fn set_capabilities(&mut self, flags: InputFlags) {
        self.unicode = flags.contains(InputFlags::UNICODE);
        self.horizontal_wheel = flags.contains(InputFlags::TS_MOUSE_HWHEEL);
    }

    /// El escritorio remoto ha cambiado de tamaño.
    pub(super) fn set_size(&mut self, size: DesktopSize) {
        self.width = size.width;
        self.height = size.height;
    }

    /// Los eventos con que se pone al día el servidor cada vez que la sesión
    /// se activa (al conectar y después de cada desactivación-reactivación):
    /// los bloqueos del teclado en un estado conocido (sin Bloq Mayús),
    /// porque el texto se teclea contando con ello, y la última posición del
    /// puntero.
    ///
    /// Hace falta repetirlos porque el servidor **descarta** la entrada que
    /// le llegue mientras renegocia las capacidades (FreeRDP 3.33 avisa con
    /// «Input event before activation, ignoring»), y el cliente no se entera
    /// de que ha dejado de estar activo hasta que lee su Deactivate All: lo
    /// enviado por el camino se pierde sin más. Es justo lo que pasa al
    /// conectar con un servidor que impone otro tamaño de escritorio, que
    /// reactiva la sesión en cuanto termina de activarla.
    pub(super) fn activation_events(&mut self) -> Vec<FastPathInputEvent> {
        let mut out = vec![FastPathInputEvent::SyncEvent(SynchronizeFlags::NUM_LOCK)];
        if let Some((x, y)) = self.pointer {
            // Con el escritorio nuevo puede caer fuera: `move_to` lo recorta.
            self.move_to(x, y, &mut out);
        }
        out
    }

    /// Añade a `out` los eventos RDP que corresponden a una entrada.
    pub(super) fn push(&mut self, input: DesktopInput, out: &mut Vec<FastPathInputEvent>) {
        match input {
            DesktopInput::Key { key, pressed } => {
                match key {
                    KeyCode::Shift => self.shift = pressed,
                    KeyCode::Control => self.control = pressed,
                    KeyCode::Alt => self.alt = pressed,
                    _ => {}
                }
                let (code, extended) = self.scancode(key);
                out.push(scancode_event(code, extended, pressed));
            }
            DesktopInput::Text(text) => self.push_text(&text, out),
            DesktopInput::PointerMove { x, y } => self.move_to(x, y, out),
            DesktopInput::PointerButton {
                button,
                pressed,
                x,
                y,
            } => {
                let mut flags = match button {
                    MouseButton::Left => PointerFlags::LEFT_BUTTON,
                    MouseButton::Right => PointerFlags::RIGHT_BUTTON,
                    MouseButton::Middle => PointerFlags::MIDDLE_BUTTON_OR_WHEEL,
                };
                if pressed {
                    flags |= PointerFlags::DOWN;
                }
                self.ensure_at(x, y, out);
                out.push(FastPathInputEvent::MouseEvent(self.mouse(flags, 0, x, y)));
            }
            DesktopInput::Wheel {
                x,
                y,
                delta,
                horizontal,
            } => {
                if horizontal && !self.horizontal_wheel {
                    return;
                }
                let flags = if horizontal {
                    PointerFlags::HORIZONTAL_WHEEL
                } else {
                    PointerFlags::VERTICAL_WHEEL
                };
                // El protocolo solo admite 9 bits de giro por evento: se
                // envía una muesca cada vez.
                let notch = if delta > 0 { WHEEL_NOTCH } else { -WHEEL_NOTCH };
                self.ensure_at(x, y, out);
                for _ in 0..delta.unsigned_abs().min(20) {
                    out.push(FastPathInputEvent::MouseEvent(
                        self.mouse(flags, notch, x, y),
                    ));
                }
            }
            // El portapapeles (texto y ficheros), el cambio de tamaño, el
            // texto que se teclea a su ritmo y el cierre se atienden en el
            // bucle de sesión.
            DesktopInput::ClipboardText(_)
            | DesktopInput::Files(_)
            | DesktopInput::Resize { .. }
            | DesktopInput::Type(_)
            | DesktopInput::StopTyping
            | DesktopInput::Close => {}
        }
    }

    /// Deja el teclado del servidor como hace falta para teclear un texto:
    /// nada pulsado y sin Bloq Mayús, que cambiaría las mayúsculas de una
    /// contraseña sin que se viera.
    pub(super) fn before_typing(&mut self, out: &mut Vec<FastPathInputEvent>) {
        (self.shift, self.control, self.alt) = (false, false, false);
        out.push(FastPathInputEvent::SyncEvent(SynchronizeFlags::NUM_LOCK));
    }

    /// Las teclas de un carácter de [`DesktopInput::Type`]: como al teclear
    /// texto, la suya si la tiene en la distribución y si no un evento
    /// Unicode. Vacío: no hay forma de teclearlo en este servidor.
    pub(super) fn type_char(&self, c: char) -> Vec<FastPathInputEvent> {
        let mut out = Vec::new();
        self.push_char(c, &mut out);
        out
    }

    /// Código de exploración de una tecla en la distribución anunciada: las
    /// letras y los signos, en la tecla que los da en ella (así Ctrl+Z es
    /// Ctrl+Z también en un teclado francés o alemán); lo demás, en su
    /// posición de siempre.
    fn scancode(&self, key: KeyCode) -> (u8, bool) {
        let layout = self.layout.unwrap_or(&keyboard::US);
        match key.character().and_then(|c| layout.key_for(c)) {
            Some(code) => (code, false),
            None => key.scancode(),
        }
    }

    /// Recorta unas coordenadas a los límites del escritorio remoto.
    fn clamp(&self, x: u16, y: u16) -> (u16, u16) {
        (
            x.min(self.width.saturating_sub(1)),
            y.min(self.height.saturating_sub(1)),
        )
    }

    fn mouse(&self, flags: PointerFlags, wheel: i16, x: u16, y: u16) -> MousePdu {
        let (x_position, y_position) = self.clamp(x, y);
        MousePdu {
            flags,
            number_of_wheel_rotation_units: wheel,
            x_position,
            y_position,
        }
    }

    fn move_to(&mut self, x: u16, y: u16, out: &mut Vec<FastPathInputEvent>) {
        let event = self.mouse(PointerFlags::MOVE, 0, x, y);
        self.pointer = Some((event.x_position, event.y_position));
        // De una ráfaga de movimientos solo importa el último.
        match out.last_mut() {
            Some(FastPathInputEvent::MouseEvent(last)) if last.flags == PointerFlags::MOVE => {
                *last = event;
            }
            _ => out.push(FastPathInputEvent::MouseEvent(event)),
        }
    }

    /// Los botones y la rueda llevan su posición, pero hay servidores que
    /// solo mueven el puntero con los eventos de movimiento: si la posición
    /// no es la última enviada, se manda antes un movimiento.
    fn ensure_at(&mut self, x: u16, y: u16, out: &mut Vec<FastPathInputEvent>) {
        if self.pointer != Some(self.clamp(x, y)) {
            self.move_to(x, y, out);
        }
    }

    fn push_text(&self, text: &str, out: &mut Vec<FastPathInputEvent>) {
        // Control y Alt pulsados a la vez y aun así llega texto: es AltGr en
        // el teclado local (Windows lo presenta así). El carácter ya viene
        // compuesto, de modo que el remoto no debe ver esos modificadores.
        let alt_gr = self.control && self.alt;
        if alt_gr {
            out.push(key_event(KeyCode::Control, false));
            out.push(key_event(KeyCode::Alt, false));
        }
        for c in text.chars() {
            self.push_char(c, out);
        }
        if alt_gr {
            out.push(key_event(KeyCode::Control, true));
            out.push(key_event(KeyCode::Alt, true));
        }
    }

    /// Cómo se teclea un carácter con tecla propia, si la tiene.
    fn stroke(&self, c: char) -> Option<Stroke> {
        match self.layout {
            Some(layout) => layout.stroke(c),
            // Una distribución fuera del catálogo: el espacio está en su
            // sitio en todas; lo demás, como Unicode si el servidor lo
            // admite (y si no, como en un teclado estadounidense: es lo
            // mejor que se puede hacer).
            None if c == ' ' || !self.unicode => keyboard::US.stroke(c),
            None => None,
        }
    }

    fn push_char(&self, c: char, out: &mut Vec<FastPathInputEvent>) {
        match c {
            '\r' => {}
            '\n' => tap(SCANCODE_ENTER, out),
            '\t' => tap(SCANCODE_TAB, out),
            c if c.is_control() => {}
            c => match self.stroke(c) {
                Some(Stroke { code, shift, altgr }) => {
                    // Mayús se pone como pide el carácter y después se deja
                    // como la tiene la interfaz; AltGr, solo para él.
                    if shift != self.shift {
                        out.push(key_event(KeyCode::Shift, shift));
                    }
                    if altgr {
                        out.push(scancode_event(SCANCODE_ALT, true, true));
                    }
                    tap(code, out);
                    if altgr {
                        out.push(scancode_event(SCANCODE_ALT, true, false));
                    }
                    if shift != self.shift {
                        out.push(key_event(KeyCode::Shift, self.shift));
                    }
                }
                None if self.unicode => {
                    let mut units = [0u16; 2];
                    for unit in c.encode_utf16(&mut units) {
                        out.push(FastPathInputEvent::UnicodeKeyboardEvent(
                            KeyboardFlags::empty(),
                            *unit,
                        ));
                        out.push(FastPathInputEvent::UnicodeKeyboardEvent(
                            KeyboardFlags::RELEASE,
                            *unit,
                        ));
                    }
                }
                // Ni tiene tecla en la distribución ni el servidor admite
                // Unicode: no hay forma de teclearlo.
                None => {}
            },
        }
    }
}

fn key_event(key: KeyCode, pressed: bool) -> FastPathInputEvent {
    let (code, extended) = key.scancode();
    scancode_event(code, extended, pressed)
}

fn scancode_event(code: u8, extended: bool, pressed: bool) -> FastPathInputEvent {
    let mut flags = KeyboardFlags::empty();
    if extended {
        flags |= KeyboardFlags::EXTENDED;
    }
    if !pressed {
        flags |= KeyboardFlags::RELEASE;
    }
    FastPathInputEvent::KeyboardEvent(flags, code)
}

/// Pulsa y suelta una tecla.
fn tap(code: u8, out: &mut Vec<FastPathInputEvent>) {
    out.push(scancode_event(code, false, true));
    out.push(scancode_event(code, false, false));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoder(unicode: bool) -> InputEncoder {
        with_layout(unicode, Some(&keyboard::US))
    }

    fn with_layout(unicode: bool, layout: Option<&'static Layout>) -> InputEncoder {
        let flags = if unicode {
            InputFlags::UNICODE
        } else {
            InputFlags::empty()
        };
        InputEncoder::new(
            DesktopSize {
                width: 800,
                height: 600,
            },
            flags,
            layout,
        )
    }

    fn layout(id: &str) -> Option<&'static Layout> {
        Some(keyboard::by_id(id).expect("distribución del catálogo"))
    }

    fn text(encoder: &mut InputEncoder, text: &str) -> Vec<FastPathInputEvent> {
        let mut out = vec![];
        encoder.push(DesktopInput::Text(text.into()), &mut out);
        out
    }

    fn hold(encoder: &mut InputEncoder, key: KeyCode, pressed: bool) {
        encoder.push(DesktopInput::Key { key, pressed }, &mut vec![]);
    }

    /// Evento de tecla por su código de exploración.
    fn key(code: u8, pressed: bool) -> FastPathInputEvent {
        scancode_event(code, false, pressed)
    }

    const SHIFT: u8 = 0x2A;
    const CONTROL: u8 = 0x1D;
    const ALT: u8 = 0x38;

    #[test]
    fn keys_become_scancodes() {
        let mut out = vec![];
        let mut enc = encoder(true);
        enc.push(
            DesktopInput::Key {
                key: KeyCode::Letter(b'a'),
                pressed: true,
            },
            &mut out,
        );
        enc.push(
            DesktopInput::Key {
                key: KeyCode::Delete,
                pressed: false,
            },
            &mut out,
        );
        assert_eq!(
            out,
            vec![
                FastPathInputEvent::KeyboardEvent(KeyboardFlags::empty(), 0x1E),
                FastPathInputEvent::KeyboardEvent(
                    KeyboardFlags::EXTENDED | KeyboardFlags::RELEASE,
                    0x53
                ),
            ]
        );
    }

    #[test]
    fn non_ascii_text_is_unicode() {
        let unit = |flags, unit| FastPathInputEvent::UnicodeKeyboardEvent(flags, unit);
        let down = KeyboardFlags::empty();
        let up = KeyboardFlags::RELEASE;
        assert_eq!(
            text(&mut encoder(true), "ñ\n😀\r\u{7}"),
            vec![
                unit(down, 0xF1),
                unit(up, 0xF1),
                key(SCANCODE_ENTER, true),
                key(SCANCODE_ENTER, false),
                // Fuera del plano básico: un par subrogado.
                unit(down, 0xD83D),
                unit(up, 0xD83D),
                unit(down, 0xDE00),
                unit(up, 0xDE00),
                // El retorno de carro y los caracteres de control se omiten.
            ]
        );
        // Si el servidor no admite Unicode no hay cómo teclearlo.
        assert_eq!(text(&mut encoder(false), "ñ€"), vec![]);
    }

    #[test]
    fn ascii_text_is_typed_on_a_us_keyboard() {
        for unicode in [true, false] {
            assert_eq!(
                text(&mut encoder(unicode), "aA1!\t"),
                vec![
                    key(0x1E, true),
                    key(0x1E, false),
                    key(SHIFT, true),
                    key(0x1E, true),
                    key(0x1E, false),
                    key(SHIFT, false),
                    key(0x02, true),
                    key(0x02, false),
                    key(SHIFT, true),
                    key(0x02, true),
                    key(0x02, false),
                    key(SHIFT, false),
                    key(SCANCODE_TAB, true),
                    key(SCANCODE_TAB, false),
                ]
            );
        }
        let us = |c| keyboard::US.stroke(c).map(|s| (s.code, s.shift));
        assert_eq!(us('`'), Some((0x29, false)));
        assert_eq!(us('0'), Some((0x0B, false)));
        assert_eq!(us('='), Some((0x0D, false)));
        assert_eq!(us('q'), Some((0x10, false)));
        assert_eq!(us(']'), Some((0x1B, false)));
        assert_eq!(us('?'), Some((0x35, true)));
        assert_eq!(us('|'), Some((0x2B, true)));
        assert_eq!(us(' '), Some((0x39, false)));
        assert_eq!(us('ñ'), None);
        // Las letras y los signos coinciden con las teclas «físicas» de la
        // interfaz.
        for letter in b'a'..=b'z' {
            assert_eq!(
                us(char::from(letter)),
                Some((KeyCode::Letter(letter).scancode().0, false))
            );
        }
        for digit in 0..=9u8 {
            assert_eq!(
                us(char::from(b'0' + digit)),
                Some((KeyCode::Digit(digit).scancode().0, false))
            );
        }
        for key in [
            KeyCode::Minus,
            KeyCode::Equal,
            KeyCode::BracketLeft,
            KeyCode::BracketRight,
            KeyCode::Backslash,
            KeyCode::Semicolon,
            KeyCode::Quote,
            KeyCode::Backquote,
            KeyCode::Comma,
            KeyCode::Period,
            KeyCode::Slash,
        ] {
            let c = key.character().unwrap();
            assert_eq!(us(c), Some((key.scancode().0, false)), "{key:?}");
        }
    }

    /// AltGr pulsado y suelto (Alt derecho, con prefijo extendido).
    fn altgr(pressed: bool) -> FastPathInputEvent {
        scancode_event(SCANCODE_ALT, true, pressed)
    }

    #[test]
    fn text_is_typed_with_the_announced_layout() {
        let unit = |flags, unit| FastPathInputEvent::UnicodeKeyboardEvent(flags, unit);
        let up = KeyboardFlags::RELEASE;
        let down = KeyboardFlags::empty();
        let mut es = with_layout(true, layout("es"));
        // ñ y ç tienen tecla; @ # € [ ] { } \ | van con AltGr; los signos con
        // Mayús, con ella; las vocales con tilde (tecla muerta en el
        // teclado local), como Unicode.
        assert_eq!(
            text(&mut es, "ñ@/á"),
            vec![
                key(0x27, true),
                key(0x27, false),
                altgr(true),
                key(0x03, true),
                key(0x03, false),
                altgr(false),
                key(SHIFT, true),
                key(0x08, true),
                key(0x08, false),
                key(SHIFT, false),
                unit(down, 0xE1),
                unit(up, 0xE1),
            ]
        );
        for (c, code) in [
            ('#', 0x04),
            ('€', 0x12),
            ('[', 0x1A),
            (']', 0x1B),
            ('{', 0x28),
            ('}', 0x2B),
            ('\\', 0x29),
            ('|', 0x02),
        ] {
            assert_eq!(
                text(&mut es, &c.to_string()),
                vec![altgr(true), key(code, true), key(code, false), altgr(false)],
                "{c}"
            );
        }
        // Con Mayús pulsada en la interfaz, para AltGr se suelta un momento.
        hold(&mut es, KeyCode::Shift, true);
        assert_eq!(
            text(&mut es, "@"),
            vec![
                key(SHIFT, false),
                altgr(true),
                key(0x03, true),
                key(0x03, false),
                altgr(false),
                key(SHIFT, true),
            ]
        );
        // Sin Unicode en el servidor, lo que no tiene tecla no se teclea.
        assert_eq!(text(&mut with_layout(false, layout("es")), "á"), vec![]);

        // En un teclado francés, la «a» está donde la «q» del americano y
        // los números van con Mayús.
        let mut fr = with_layout(true, layout("fr"));
        assert_eq!(
            text(&mut fr, "a1"),
            vec![
                key(0x10, true),
                key(0x10, false),
                key(SHIFT, true),
                key(0x02, true),
                key(0x02, false),
                key(SHIFT, false),
            ]
        );
    }

    #[test]
    fn shortcuts_use_the_key_of_the_letter_in_the_layout() {
        let press = |encoder: &mut InputEncoder, key| {
            let mut out = vec![];
            encoder.push(DesktopInput::Key { key, pressed: true }, &mut out);
            encoder.push(
                DesktopInput::Key {
                    key,
                    pressed: false,
                },
                &mut out,
            );
            out
        };
        // Ctrl+Z en un teclado francés y en uno alemán.
        let mut fr = with_layout(true, layout("fr"));
        assert_eq!(
            press(&mut fr, KeyCode::Letter(b'z')),
            [key(0x11, true), key(0x11, false)]
        );
        let mut de = with_layout(true, layout("de"));
        assert_eq!(
            press(&mut de, KeyCode::Letter(b'z')),
            [key(0x15, true), key(0x15, false)]
        );
        // Ctrl+- (alejar) en un teclado español: la tecla del guion.
        let mut es = with_layout(true, layout("es"));
        assert_eq!(
            press(&mut es, KeyCode::Minus),
            [key(0x35, true), key(0x35, false)]
        );
        // Un signo que en la distribución va con AltGr: su posición de
        // siempre. Y las teclas que no son texto no cambian.
        assert_eq!(
            press(&mut es, KeyCode::BracketLeft),
            [key(0x1A, true), key(0x1A, false)]
        );
        assert_eq!(
            press(&mut es, KeyCode::Digit(1)),
            [key(0x02, true), key(0x02, false)]
        );
        let delete = press(&mut fr, KeyCode::Delete);
        assert_eq!(
            delete[0],
            FastPathInputEvent::KeyboardEvent(KeyboardFlags::EXTENDED, 0x53)
        );
    }

    #[test]
    fn other_layouts_type_text_as_unicode() {
        let unit = |flags, unit| FastPathInputEvent::UnicodeKeyboardEvent(flags, unit);
        let up = KeyboardFlags::RELEASE;
        let down = KeyboardFlags::empty();
        // Una distribución fuera del catálogo: todo como Unicode, menos el
        // espacio, Intro y el tabulador.
        assert_eq!(
            text(&mut with_layout(true, None), "a å\n"),
            vec![
                unit(down, 0x61),
                unit(up, 0x61),
                key(0x39, true),
                key(0x39, false),
                unit(down, 0xE5),
                unit(up, 0xE5),
                key(SCANCODE_ENTER, true),
                key(SCANCODE_ENTER, false),
            ]
        );
        // Sin Unicode en el servidor, como en un teclado estadounidense.
        assert_eq!(
            text(&mut with_layout(false, None), "a"),
            vec![key(0x1E, true), key(0x1E, false)]
        );
    }

    #[test]
    fn typed_text_respects_held_modifiers() {
        // Con Mayús pulsada en la interfaz no se vuelve a pulsar, y para una
        // minúscula (Bloq Mayús local) se suelta un momento.
        let mut enc = encoder(true);
        hold(&mut enc, KeyCode::Shift, true);
        assert_eq!(
            text(&mut enc, "Ab"),
            vec![
                key(0x1E, true),
                key(0x1E, false),
                key(SHIFT, false),
                key(0x30, true),
                key(0x30, false),
                key(SHIFT, true),
            ]
        );
        hold(&mut enc, KeyCode::Shift, false);
        assert_eq!(text(&mut enc, "b"), vec![key(0x30, true), key(0x30, false)]);

        // Alt + letra: la letra se teclea con Alt puesta (atajos de menú).
        hold(&mut enc, KeyCode::Alt, true);
        assert_eq!(text(&mut enc, "f"), vec![key(0x21, true), key(0x21, false)]);

        // Control + Alt y aun así texto: era AltGr; el remoto no debe verlos.
        hold(&mut enc, KeyCode::Control, true);
        assert_eq!(
            text(&mut enc, "@"),
            vec![
                key(CONTROL, false),
                key(ALT, false),
                key(SHIFT, true),
                key(0x03, true),
                key(0x03, false),
                key(SHIFT, false),
                key(CONTROL, true),
                key(ALT, true),
            ]
        );
    }

    #[test]
    fn what_is_typed_does_not_depend_on_what_was_held() {
        // Lo que se teclea carácter a carácter empieza con el teclado del
        // servidor limpio: ni Mayús ni AltGr de antes cambian una contraseña.
        let mut enc = with_layout(true, layout("es"));
        for key in [KeyCode::Shift, KeyCode::Control, KeyCode::Alt] {
            hold(&mut enc, key, true);
        }
        let mut out = vec![];
        enc.before_typing(&mut out);
        assert_eq!(
            out,
            vec![FastPathInputEvent::SyncEvent(SynchronizeFlags::NUM_LOCK)]
        );
        assert_eq!(enc.type_char('a'), vec![key(0x1E, true), key(0x1E, false)]);
        assert_eq!(
            enc.type_char('A'),
            vec![
                key(SHIFT, true),
                key(0x1E, true),
                key(0x1E, false),
                key(SHIFT, false),
            ]
        );
        assert_eq!(
            enc.type_char('€'),
            vec![altgr(true), key(0x12, true), key(0x12, false), altgr(false)]
        );
        assert_eq!(
            enc.type_char('\n'),
            vec![key(SCANCODE_ENTER, true), key(SCANCODE_ENTER, false)]
        );
        // Sin tecla en la distribución: Unicode. Y sin Unicode en el
        // servidor, nada: se sabe que no se ha podido.
        assert_eq!(enc.type_char('á').len(), 2);
        assert_eq!(with_layout(false, layout("es")).type_char('á'), vec![]);
    }

    #[test]
    fn activating_the_session_syncs_the_keyboard_locks_and_the_pointer() {
        let sync = FastPathInputEvent::SyncEvent(SynchronizeFlags::NUM_LOCK);
        let move_to = |x, y| {
            FastPathInputEvent::MouseEvent(MousePdu {
                flags: PointerFlags::MOVE,
                number_of_wheel_rotation_units: 0,
                x_position: x,
                y_position: y,
            })
        };
        let mut enc = encoder(true);
        // Sin puntero todavía: solo los bloqueos del teclado.
        assert_eq!(enc.activation_events(), vec![sync]);
        enc.push(DesktopInput::PointerMove { x: 300, y: 200 }, &mut vec![]);
        assert_eq!(enc.activation_events(), vec![sync, move_to(300, 200)]);
        // Con un escritorio nuevo más pequeño, la posición se recorta.
        enc.set_size(DesktopSize {
            width: 256,
            height: 192,
        });
        assert_eq!(enc.activation_events(), vec![sync, move_to(255, 191)]);
    }

    #[test]
    fn pointer_events() {
        let mouse = |flags, wheel, x, y| {
            FastPathInputEvent::MouseEvent(MousePdu {
                flags,
                number_of_wheel_rotation_units: wheel,
                x_position: x,
                y_position: y,
            })
        };
        let mut out = vec![];
        let mut enc = encoder(true);
        enc.push(DesktopInput::PointerMove { x: 1, y: 2 }, &mut out);
        // Fuera del escritorio: se recorta al borde. Y de dos movimientos
        // seguidos solo queda el último.
        enc.push(DesktopInput::PointerMove { x: 5000, y: 5000 }, &mut out);
        assert_eq!(out, vec![mouse(PointerFlags::MOVE, 0, 799, 599)]);
        enc.push(
            DesktopInput::PointerButton {
                button: MouseButton::Right,
                pressed: true,
                x: 10,
                y: 20,
            },
            &mut out,
        );
        enc.push(
            DesktopInput::Wheel {
                x: 10,
                y: 20,
                delta: -2,
                horizontal: false,
            },
            &mut out,
        );
        // Rueda horizontal no admitida por el servidor: se descarta.
        enc.push(
            DesktopInput::Wheel {
                x: 10,
                y: 20,
                delta: 1,
                horizontal: true,
            },
            &mut out,
        );
        assert_eq!(
            out,
            vec![
                // El botón llega en otra posición: antes va un movimiento
                // hasta ella (que sustituye al que estaba pendiente).
                mouse(PointerFlags::MOVE, 0, 10, 20),
                mouse(PointerFlags::RIGHT_BUTTON | PointerFlags::DOWN, 0, 10, 20),
                // La rueda ya está donde el puntero: sin movimiento extra.
                mouse(PointerFlags::VERTICAL_WHEEL, -120, 10, 20),
                mouse(PointerFlags::VERTICAL_WHEEL, -120, 10, 20),
            ]
        );
    }
}
