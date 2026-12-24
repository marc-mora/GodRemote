//! «Teclear», en la cabecera de un escritorio remoto: escribe en él, tecla a
//! tecla, el portapapeles local o la contraseña del equipo, para donde no se
//! puede pegar. Las teclas y el ritmo los pone la sesión (véase
//! [`crate::desktop::typing`]); aquí están el menú, la pregunta si el texto
//! es largo, cómo se ve que está tecleando y cómo se para.
//!
//! Mientras se teclea, nada de lo que haga el usuario llega al equipo
//! remoto: una tecla suya se mezclaría con el texto, y un clic podría mandar
//! lo que quede de una contraseña a un campo que la enseña. Se para con
//! Escape, con el mismo botón o al dejar de verse la pestaña.

use std::time::Duration;

use egui::containers::menu::MenuButton;
use egui::{Event, Key, Modifiers, RichText, ViewportCommand, ViewportId};

use super::{Baseline, DesktopState, DesktopView, key_code};
use crate::desktop::DesktopInput;
use crate::desktop::files::FileEvent;
use crate::desktop::typing::{TypedText, TypingEvent};
use crate::i18n::tr;
use crate::trf;
use crate::ui::modal;
use crate::ui::util::percent;

/// Lo más que se teclea de una vez, en caracteres: unos dos minutos.
const MAX_CHARS: usize = 5000;
/// Con más de tantos caracteres (unos cinco segundos) se pregunta antes.
const ASK_OVER: usize = 200;
/// Líneas del texto que se enseñan, como mucho, al preguntar.
const SHOWN_LINES: usize = 12;
/// Fotogramas que se espera al portapapeles desde que se pide. El sistema
/// contesta en dos; si no tiene texto, no contesta.
const CLIPBOARD_FRAMES: u8 = 10;

/// Qué se sabe de la contraseña del equipo, para ofrecer teclearla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownPassword {
    /// No la hay: no se ofrece.
    Missing,
    Ready,
    /// Puede estar en el baúl, que está bloqueado: al elegirla se pide.
    Locked,
}

/// Lo que se teclea, o está a punto de teclearse, en una pestaña.
#[derive(Default)]
pub(super) struct Typing {
    /// Se ha pedido el portapapeles al sistema: fotogramas que quedan de
    /// espera.
    clipboard: Option<u8>,
    /// Un texto largo o de varias líneas, a falta de que se confirme.
    confirm: Option<TypedText>,
    running: Option<Running>,
    /// La pestaña se ha pintado desde la última vez que se miró.
    seen: bool,
    /// Puede seguir pulsada una tecla con la que se ha contestado o parado
    /// (Intro, Escape): sus repeticiones no son para el equipo remoto.
    settling: bool,
    /// Lo que se ha averiguado de la contraseña al abrir el menú (con él
    /// cerrado, nada): así no se mira el disco en cada fotograma.
    known: Option<KnownPassword>,
}

struct Running {
    /// Es la contraseña: no se enseña ni cuántos caracteres lleva.
    password: bool,
    done: usize,
    total: usize,
    /// Se ha pedido parar y la sesión aún no ha contestado.
    stopping: bool,
}

enum Choice {
    Clipboard,
    Password,
}

/// Cuánto se tarda, en palabras.
fn about(time: Duration) -> String {
    match time.as_secs_f64().ceil() as u64 {
        0..=1 => tr("un segundo").to_string(),
        n @ ..=90 => trf!("unos {n} segundos", n),
        n => trf!("unos {n} minutos", n = (n + 30) / 60),
    }
}

impl DesktopView {
    /// El botón «Teclear» y su menú; mientras se teclea, el de parar y por
    /// dónde va. `password` dice si hay una contraseña de este equipo (solo
    /// se pregunta al abrir el menú). Devuelve si se ha pedido teclearla: la
    /// busca la aplicación, que la entrega con [`Self::type_password`].
    pub(super) fn typing_buttons(
        &mut self,
        ui: &mut egui::Ui,
        password: impl FnOnce() -> KnownPassword,
    ) -> bool {
        if let Some(running) = &self.typing.running {
            let stop = ui
                .add_enabled(!running.stopping, egui::Button::new(tr("⏹ Parar")))
                .on_hover_text(tr("Deja de teclear (también con Escape)"))
                .clicked();
            if running.password {
                ui.spinner();
                ui.label(tr("Tecleando la contraseña…"));
            } else {
                let fraction = running.done as f32 / running.total.max(1) as f32;
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .desired_width(130.0)
                        .text(trf!(
                            "Tecleando… {percent}",
                            percent = percent(fraction * 100.0)
                        )),
                )
                .on_hover_text(trf!(
                    "{done} de {total} caracteres",
                    done = running.done,
                    total = running.total
                ));
            }
            if stop {
                self.stop_typing();
                self.request_focus();
            }
            return false;
        }

        let mut choice = None;
        let known = &mut self.typing.known;
        let (button, menu) = MenuButton::new(tr("Teclear")).ui(ui, |ui| {
            if ui
                .button(tr("El portapapeles"))
                .on_hover_text(tr(
                    "Teclea el texto que haya en el portapapeles local. Al acabar no pulsa Intro.",
                ))
                .clicked()
            {
                choice = Some(Choice::Clipboard);
            }
            let (label, help) = match *known.get_or_insert_with(password) {
                KnownPassword::Missing => return,
                KnownPassword::Ready => (
                    tr("La contraseña de este equipo"),
                    tr(
                        "Teclea la contraseña con la que se entra en este equipo, sin enseñarla. \
                         Antes, pon el cursor en el campo de la contraseña. Al acabar no pulsa \
                         Intro.",
                    ),
                ),
                KnownPassword::Locked => (
                    tr("La contraseña de este equipo…"),
                    tr("El baúl está bloqueado: antes de teclearla se pide desbloquearlo."),
                ),
            };
            if ui.button(label).on_hover_text(help).clicked() {
                choice = Some(Choice::Password);
            }
        });
        if menu.is_none() {
            self.typing.known = None;
            button.on_hover_text(tr(
                "Escribe en el equipo remoto, como si lo teclearas, el portapapeles o la \
                 contraseña. Sirve donde no se puede pegar: la pantalla de inicio de sesión, la \
                 consola de una máquina virtual…",
            ));
        }
        let Some(choice) = choice else {
            return false;
        };
        // Lo que se dijera de la vez anterior ya no viene a cuento.
        self.files.dismiss_notice();
        self.request_focus();
        match choice {
            Choice::Clipboard => {
                self.ask_clipboard(ui.ctx());
                false
            }
            Choice::Password => true,
        }
    }

    /// Pide al sistema el portapapeles, que llega unos fotogramas después
    /// ([`Self::typing_tick`]).
    ///
    /// Se pide siempre a la ventana principal: en las sueltas eframe no
    /// atiende esta petición. Y como tampoco la atiende si no se pinta, desde
    /// una suelta se le pide que se pinte aunque esté minimizada.
    fn ask_clipboard(&mut self, ctx: &egui::Context) {
        self.typing.clipboard = Some(CLIPBOARD_FRAMES);
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaste);
        if ctx.viewport_id() != ViewportId::ROOT {
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
        }
    }

    /// Se llama en cada fotograma de la ventana principal, antes de que nadie
    /// mire sus eventos: recoge el portapapeles que se haya pedido y, si la
    /// pestaña ha dejado de verse, para de teclear.
    pub fn typing_tick(&mut self, ctx: &egui::Context) {
        let seen = std::mem::take(&mut self.typing.seen);
        if !seen {
            if self.stop_typing() {
                self.typing_notice(tr("Se ha dejado de teclear al cambiar de pestaña"), false);
            }
            if self.typing.confirm.take().is_some() {
                self.not_typed_notice();
            }
        }
        let Some(left) = self.typing.clipboard else {
            return;
        };
        // El texto se quita de en medio: si no, lo pegaría el terminal que
        // tuviera el foco en la ventana principal.
        let answer = ctx.input_mut(|i| {
            let is_paste = |e: &Event| matches!(e, Event::Paste(_) | Event::PasteImage(_));
            let at = i.events.iter().position(is_paste)?;
            Some(i.events.remove(at))
        });
        if answer.is_none() && left > 0 {
            self.typing.clipboard = Some(left - 1);
            ctx.request_repaint();
            return;
        }
        self.typing.clipboard = None;
        if seen && self.state == DesktopState::Connected {
            self.type_clipboard(match &answer {
                Some(Event::Paste(text)) => text,
                _ => "",
            });
        }
    }

    /// Teclea el texto del portapapeles, o pregunta antes si es largo o
    /// tiene varias líneas.
    fn type_clipboard(&mut self, text: &str) {
        let text = TypedText::from_clipboard(text);
        let chars = text.chars();
        if chars == 0 {
            self.typing_notice(tr("El portapapeles está vacío o no tiene texto"), true);
        } else if chars > MAX_CHARS {
            self.typing_notice(
                &trf!(
                    "El portapapeles tiene {chars} caracteres y como mucho se teclean {max} de \
                     una vez: cópialo por partes",
                    chars,
                    max = MAX_CHARS
                ),
                true,
            );
        } else if chars > ASK_OVER || text.lines().nth(1).is_some() {
            self.release_all();
            self.typing.confirm = Some(text);
        } else {
            self.start_typing(text, false);
        }
    }

    /// Teclea la contraseña del equipo, que se ha pedido en el menú.
    pub fn type_password(&mut self, password: TypedText) {
        if self.typing.seen {
            self.start_typing(password, true);
        } else {
            // Entre que se pidió y se desbloqueó el baúl.
            self.not_typed_notice();
        }
    }

    /// Lo que se iba a teclear se queda sin teclear: la pestaña ya no se ve.
    fn not_typed_notice(&mut self) {
        self.typing_notice(tr("No se ha tecleado nada: has cambiado de pestaña"), false);
    }

    fn start_typing(&mut self, text: TypedText, password: bool) {
        if self.state != DesktopState::Connected || self.typing.running.is_some() {
            return;
        }
        // Lo que siguiera pulsado cambiaría lo que se escribe.
        self.release_all();
        self.typing.running = Some(Running {
            password,
            done: 0,
            total: text.chars(),
            stopping: false,
        });
        self.typing.settling = true;
        self.send(DesktopInput::Type(text));
        self.request_focus();
    }

    /// Pide a la sesión que pare. Devuelve si estaba tecleando.
    fn stop_typing(&mut self) -> bool {
        let Some(running) = self.typing.running.as_mut().filter(|r| !r.stopping) else {
            return false;
        };
        running.stopping = true;
        self.send(DesktopInput::StopTyping);
        true
    }

    /// Lo que cuenta la sesión de lo que está tecleando.
    pub(super) fn on_typing(&mut self, event: TypingEvent) {
        match event {
            TypingEvent::Progress { done, total } => {
                if let Some(running) = &mut self.typing.running {
                    (running.done, running.total) = (done, total);
                }
            }
            TypingEvent::Finished { missing } => {
                self.typing.running = None;
                if missing {
                    self.typing_notice(
                        tr("Algún carácter no se ha podido teclear: el equipo remoto no lo admite"),
                        true,
                    );
                }
            }
        }
    }

    /// La sesión ha terminado: ya no hay dónde teclear.
    pub(super) fn typing_closed(&mut self) {
        self.typing.running = None;
        self.typing.confirm = None;
    }

    /// Un aviso en la cabecera, durante un rato.
    pub fn typing_notice(&mut self, text: &str, error: bool) {
        self.files.on_event(FileEvent::Notice {
            text: text.to_string(),
            error,
        });
    }

    /// La parte de «Teclear» que va en la propia pestaña: Escape para, y la
    /// pregunta si el texto es largo.
    pub(super) fn typing_ui(&mut self, ui: &egui::Ui) {
        self.typing.seen = true;
        // (Con un diálogo encima, o si el teclado lo tiene algo que también
        // usa Escape, esa tecla es suya.)
        let free = ui.memory(|m| m.focused().is_none());
        let ours = self.want_focus || self.was_focused || free;
        if self.typing.running.is_some()
            && ours
            && !Self::is_covered(ui)
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.stop_typing();
        }
        self.confirm_typing(ui.ctx());
        // Sin nada pulsado (y sin que se acabe de soltar), las teclas que
        // vengan ya son otras.
        if self.typing.running.is_none()
            && ui.input(|i| {
                i.keys_down.is_empty() && !i.events.iter().any(|e| matches!(e, Event::Key { .. }))
            })
        {
            self.typing.settling = false;
        }
    }

    /// ¿Se está tecleando un texto, o preguntando si se teclea? Mientras
    /// tanto, nada de lo que haga el usuario llega al equipo remoto.
    pub(super) fn is_typing(&self) -> bool {
        self.typing.running.is_some() || self.typing.confirm.is_some()
    }

    /// ¿Se queda aquí este evento, sin llegar al equipo remoto? Todos
    /// mientras se teclea o se pregunta, menos el portapapeles que se haya
    /// pedido para ofrecer ficheros. Y, después, las repeticiones de una
    /// tecla que no se ha pulsado allí: la de contestar o la de parar, que
    /// sigue pulsada.
    pub(super) fn holds_back(&mut self, event: &Event) -> bool {
        if self.is_typing() {
            match event {
                Event::Paste(_) | Event::PasteImage(_) => {
                    if self.keys.baseline == Baseline::Waiting {
                        return false;
                    }
                    // Que al soltar la V, si ya se ha acabado, no parezca un
                    // Ctrl+V que el sistema se quedó.
                    self.keys.pasted = true;
                }
                Event::Key {
                    key: Key::V,
                    pressed: false,
                    ..
                } => self.keys.pasted = false,
                _ => {}
            }
            return true;
        }
        match event {
            Event::Key {
                key,
                pressed: true,
                repeat: true,
                ..
            } if self.typing.settling => {
                key_code(*key).is_some_and(|code| !self.keys.pressed.contains(&code.keysym()))
            }
            _ => false,
        }
    }

    /// La pregunta antes de teclear un texto largo o de varias líneas.
    fn confirm_typing(&mut self, ctx: &egui::Context) {
        let Some(text) = &self.typing.confirm else {
            return;
        };
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("desktop_typing_confirm"));
        let modal = modal.show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(480.0);
            ui.heading(tr("Teclear el portapapeles"));
            let (chars, time) = (text.chars(), about(text.duration()));
            let lines: Vec<&str> = text.lines().collect();
            ui.label(match lines.len() {
                1 => trf!(
                    "Son {chars} caracteres: se tarda {time} en teclearlos.",
                    chars,
                    time
                ),
                n => trf!(
                    "Son {chars} caracteres en {n} líneas: se tarda {time} en teclearlos, y en \
                     cada salto de línea se pulsa Intro.",
                    chars,
                    n,
                    time
                ),
            });
            egui::Frame::NONE
                .fill(ui.visuals().extreme_bg_color)
                .inner_margin(6.0)
                .show(ui, |ui| {
                    egui::ScrollArea::both()
                        .max_height(170.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for line in lines.iter().take(SHOWN_LINES) {
                                let line: String = line.chars().take(200).collect();
                                let line = RichText::new(crate::mask::names(&line)).monospace();
                                ui.add(
                                    egui::Label::new(line).wrap_mode(egui::TextWrapMode::Extend),
                                );
                            }
                            if lines.len() > SHOWN_LINES {
                                ui.weak(trf!("… y {n} líneas más", n = lines.len() - SHOWN_LINES));
                            }
                        });
                });
            ui.horizontal(|ui| {
                if ui.button(tr("Teclear")).clicked() {
                    answer = Some(true);
                }
                if ui.button(tr("Cancelar")).clicked() {
                    answer = Some(false);
                }
                ui.weak(tr("Intro teclea · Esc cancela"));
            });
        });
        // (Con otro diálogo encima las teclas son suyas. Y si uno de los
        // botones tiene el foco, Intro ya lo ha pulsado.)
        if modal.is_top_modal {
            let (enter, escape) = ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::Enter),
                    i.consume_key(Modifiers::NONE, Key::Escape),
                )
            });
            if escape {
                answer = Some(false);
            } else if enter {
                answer.get_or_insert(true);
            }
        }
        let Some(accepted) = answer else {
            return;
        };
        let Some(text) = self.typing.confirm.take() else {
            return;
        };
        if accepted {
            self.start_typing(text, false);
        } else {
            self.typing.settling = true;
            self.request_focus();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{DesktopBackend, DesktopEvent, Framebuffer, KeyCode, MouseButton};
    use egui::{PointerButton, Pos2, Rect};

    const HOST: &str = "VNC · consola@equipo.ejemplo.test:5900";

    /// Una pestaña de escritorio de verdad, con su cabecera, pintada con egui
    /// y sin ventana; lo que envía a la sesión se mira en `orders`.
    struct Rig {
        ctx: egui::Context,
        view: DesktopView,
        orders: tokio::sync::mpsc::UnboundedReceiver<DesktopInput>,
        session: std::sync::mpsc::Sender<DesktopEvent>,
        known: KnownPassword,
        /// Veces que se ha preguntado si hay contraseña.
        asked: usize,
        /// Veces que se ha pedido teclearla.
        wanted: usize,
        /// La pestaña está a la vista.
        visible: bool,
        /// Un campo de texto al lado.
        beside: Option<String>,
        /// Se ha pedido el portapapeles al sistema.
        requested: bool,
        /// Un «pegar» que ha llegado a los demás.
        leaked: bool,
        width: f32,
        image: Rect,
        texts: Vec<(String, Rect)>,
        time: f64,
    }

    impl Rig {
        fn new() -> Self {
            let (input, orders) = tokio::sync::mpsc::unbounded_channel();
            let (session, events) = std::sync::mpsc::channel();
            let backend = DesktopBackend {
                input,
                events,
                frame: Framebuffer::shared(800, 500),
            };
            session.send(DesktopEvent::Connected).unwrap();
            let mut rig = Self {
                ctx: egui::Context::default(),
                view: DesktopView::new(backend, true),
                orders,
                session,
                known: KnownPassword::Missing,
                asked: 0,
                wanted: 0,
                visible: true,
                beside: None,
                requested: false,
                leaked: false,
                width: 1000.0,
                image: Rect::NOTHING,
                texts: vec![],
                time: 0.0,
            };
            rig.settle();
            rig
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(self.width, 700.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let ctx = self.ctx.clone();
            let mut output = ctx.run_ui(input, |ui| {
                self.view.typing_tick(ui.ctx());
                self.leaked |= ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Paste(_))));
                if let Some(text) = &mut self.beside {
                    ui.add(egui::TextEdit::singleline(text).hint_text("al lado"));
                }
                if !self.visible {
                    return;
                }
                self.view.header(ui, |ui, view| {
                    view.host_label(ui).show(HOST.into());
                    if let Some((w, h)) = view.remote_size() {
                        view.size_label(ui, w, h);
                        let wanted = view.key_buttons(ui, || {
                            self.asked += 1;
                            self.known
                        });
                        self.wanted += usize::from(wanted);
                        view.header_extras(ui);
                    }
                });
                self.image = ui.available_rect_before_wrap();
                self.view.ui(ui);
            });
            output.textures_delta.clear();
            let root = &output.viewport_output[&ViewportId::ROOT];
            self.requested |= root.commands.contains(&ViewportCommand::RequestPaste);
            fn collect(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
                match shape {
                    egui::Shape::Text(text) => {
                        let rect = text.galley.rect.translate(text.pos.to_vec2());
                        out.push((text.galley.text().to_string(), rect));
                    }
                    egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
                    _ => {}
                }
            }
            self.texts.clear();
            for clipped in &output.shapes {
                collect(&clipped.shape, &mut self.texts);
            }
        }

        fn settle(&mut self) {
            for _ in 0..4 {
                self.frame(vec![]);
            }
        }

        fn sees(&self, text: &str) -> bool {
            self.texts.iter().any(|(t, _)| t.contains(text))
        }

        fn button(pos: Pos2, pressed: bool) -> Event {
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }
        }

        fn click_at(&mut self, pos: Pos2) {
            self.time += 1.0;
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![Self::button(pos, true)]);
            self.frame(vec![Self::button(pos, false)]);
        }

        /// Pulsa sobre este texto: si está más de una vez, el de más abajo
        /// (el botón «Teclear» de la pregunta y no el de la cabecera).
        fn click(&mut self, text: &str) {
            let found = self.texts.iter().filter(|(t, _)| t == text);
            let lowest = found.max_by(|a, b| a.1.top().total_cmp(&b.1.top()));
            let Some((_, rect)) = lowest else {
                panic!("no se ve {text:?} entre {:?}", self.texts);
            };
            let pos = rect.center();
            self.click_at(pos);
        }

        fn key(key: Key, pressed: bool, repeat: bool) -> Event {
            Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat,
                modifiers: Modifiers::NONE,
            }
        }

        fn press(&mut self, key: Key) {
            self.frame(vec![Self::key(key, true, false)]);
            self.frame(vec![Self::key(key, false, false)]);
        }

        /// Elige «El portapapeles», y el sistema contesta con esto un par de
        /// fotogramas después.
        fn type_clipboard(&mut self, answer: Option<Event>) {
            self.requested = false;
            self.click("Teclear");
            self.settle();
            self.click("El portapapeles");
            assert!(self.requested, "no se ha pedido el portapapeles");
            self.frame(vec![]);
            self.frame(answer.into_iter().collect());
        }

        /// Lo que se ha enviado a la sesión, sin los movimientos del ratón:
        /// lo que se teclea, tal cual.
        fn sent(&mut self) -> Vec<String> {
            let mut out = vec![];
            while let Ok(order) = self.orders.try_recv() {
                match order {
                    DesktopInput::PointerMove { .. } => {}
                    DesktopInput::Type(text) => out.push(format!("teclea {}", text.exposed())),
                    other => out.push(format!("{other:?}")),
                }
            }
            out
        }

        fn tell(&mut self, event: TypingEvent) {
            self.session.send(DesktopEvent::Typing(event)).unwrap();
            self.settle();
        }

        fn finish(&mut self) {
            self.tell(TypingEvent::Finished { missing: false });
        }
    }

    fn paste(text: &str) -> Option<Event> {
        Some(Event::Paste(text.into()))
    }

    #[test]
    fn the_password_is_offered_only_if_there_is_one() {
        const READY: &str = "La contraseña de este equipo";
        const LOCKED: &str = "La contraseña de este equipo…";
        for (known, ready, locked) in [
            (KnownPassword::Missing, false, false),
            (KnownPassword::Ready, true, false),
            (KnownPassword::Locked, false, true),
        ] {
            let mut rig = Rig::new();
            rig.known = known;
            rig.settle();
            // Con el menú cerrado no se pregunta: puede haber que mirar el
            // disco. Con él abierto, una sola vez.
            assert_eq!(rig.asked, 0);
            assert!(!rig.sees("El portapapeles"));
            for times in 1..=2 {
                rig.click("Teclear");
                rig.settle();
                assert!(rig.sees("El portapapeles"));
                let see = |label: &str| rig.texts.iter().any(|(t, _)| t == label);
                assert_eq!((see(READY), see(LOCKED)), (ready, locked), "{known:?}");
                assert_eq!(rig.asked, times);
                rig.press(Key::Escape);
                rig.settle();
                assert!(!rig.sees("El portapapeles"));
            }
            if known == KnownPassword::Missing {
                continue;
            }
            rig.click("Teclear");
            rig.settle();
            rig.sent();
            rig.click(if ready { READY } else { LOCKED });
            assert_eq!(rig.wanted, 1);
            rig.settle();
            assert_eq!(rig.wanted, 1);
            // La pone la aplicación: aquí solo se ha pedido.
            assert_eq!(rig.sent(), Vec::<String>::new());
        }
    }

    #[test]
    fn the_clipboard_is_typed_and_not_pasted() {
        let mut rig = Rig::new();
        rig.sent();
        rig.type_clipboard(paste("Contraseña: ñ€\n"));
        rig.settle();
        // Ni se entrega al portapapeles remoto ni se pulsa Ctrl+V. Y el texto
        // no le llega a nadie más.
        assert_eq!(rig.sent(), ["teclea Contraseña: ñ€"]);
        assert!(!rig.leaked);
        assert!(rig.sees("⏹ Parar") && rig.sees("Tecleando… 0 %"));
        assert!(!rig.sees("Teclear"));
        rig.tell(TypingEvent::Progress { done: 7, total: 14 });
        assert!(rig.sees("Tecleando… 50 %"));
        rig.finish();
        assert!(rig.sees("Teclear") && !rig.sees("Tecleando"));
        // Lo que se pegue después es un «pegar» como los de siempre.
        rig.frame(vec![Event::Paste("otra cosa".into())]);
        assert!(rig.sent().iter().any(|order| order.contains("otra cosa")));
    }

    #[test]
    fn a_clipboard_without_text_says_so() {
        let mut rig = Rig::new();
        let image = std::sync::Arc::new(egui::ColorImage::example());
        // Vacío (el sistema no contesta), con una imagen o con nada que se
        // pueda teclear.
        for answer in [None, Some(Event::PasteImage(image)), paste("\n\n")] {
            rig.sent();
            let silent = answer.is_none();
            rig.type_clipboard(answer);
            if silent {
                assert!(!rig.sees("El portapapeles está vacío"));
                for _ in 0..CLIPBOARD_FRAMES {
                    rig.frame(vec![]);
                }
            }
            rig.settle();
            assert!(rig.sees("El portapapeles está vacío o no tiene texto"));
            assert_eq!(rig.sent(), Vec::<String>::new());
            assert!(rig.view.typing.clipboard.is_none());
            assert!(rig.sees("Teclear"));
        }
        // Con texto ya se teclea, y el aviso de antes se quita.
        rig.type_clipboard(paste("hola"));
        rig.settle();
        assert_eq!(rig.sent(), ["teclea hola"]);
        assert!(!rig.sees("El portapapeles está vacío"));
    }

    #[test]
    fn a_long_text_asks_first() {
        let mut rig = Rig::new();
        // Justo en el límite, no.
        rig.type_clipboard(paste(&"a".repeat(ASK_OVER)));
        assert_eq!(rig.sent().len(), 1);
        rig.finish();

        let long = "b".repeat(ASK_OVER + 1);
        rig.type_clipboard(paste(&long));
        rig.settle();
        assert!(rig.sees("Son 201 caracteres: se tarda unos 5 segundos"));
        // Mientras se pregunta no llega nada al equipo remoto. Con Escape
        // se deja, y tampoco le llega esa tecla.
        rig.frame(vec![
            Event::Text("x".into()),
            Rig::key(Key::ArrowDown, true, false),
        ]);
        rig.frame(vec![Rig::key(Key::ArrowDown, false, false)]);
        rig.press(Key::Escape);
        rig.settle();
        assert_eq!(rig.sent(), Vec::<String>::new());
        assert!(!rig.sees("Son 201 caracteres"));

        // Con Intro, o con el botón, se teclea.
        for enter in [true, false] {
            rig.type_clipboard(paste(&long));
            rig.settle();
            if enter {
                rig.press(Key::Enter);
            } else {
                rig.click("Teclear");
            }
            rig.settle();
            assert_eq!(rig.sent(), [format!("teclea {long}")]);
            assert!(!rig.sees("Son 201 caracteres"));
            rig.finish();
        }

        // Varias líneas, aunque sean cortas: cada una pulsa Intro.
        rig.type_clipboard(paste("uno\r\ndos\r\ntres\r\n"));
        rig.settle();
        assert!(rig.sees("Son 12 caracteres en 3 líneas"));
        assert!(rig.sees("se pulsa Intro"));
        rig.click("Cancelar");
        rig.settle();
        assert_eq!(rig.sent(), Vec::<String>::new());

        // Y hasta un tope.
        rig.type_clipboard(paste(&"c".repeat(MAX_CHARS + 1)));
        rig.settle();
        assert!(rig.sees("El portapapeles tiene 5001 caracteres"));
        assert!(!rig.sees("se tarda"));
        assert_eq!(rig.sent(), Vec::<String>::new());
    }

    #[test]
    fn the_keyboard_goes_back_to_the_desktop_after_the_question() {
        for key in [Key::Enter, Key::Escape] {
            let mut rig = Rig::new();
            rig.type_clipboard(paste("uno\ndos"));
            rig.settle();
            rig.press(key);
            rig.settle();
            rig.finish();
            rig.sent();
            // Sin tener que pulsar antes en la imagen.
            rig.frame(vec![Event::Text("x".into())]);
            assert_eq!(rig.sent(), ["Text(\"x\")"], "tras {key:?}");
        }
    }

    #[test]
    fn enter_presses_the_focused_button_of_the_question() {
        let mut rig = Rig::new();
        rig.type_clipboard(paste("uno\ndos"));
        rig.settle();
        // Tabulador hasta «Cancelar».
        rig.press(Key::Tab);
        rig.press(Key::Tab);
        rig.press(Key::Enter);
        rig.settle();
        assert!(!rig.sees("Teclear el portapapeles"));
        assert_eq!(rig.sent(), Vec::<String>::new());
    }

    #[test]
    fn while_typing_nothing_else_reaches_the_remote_host() {
        let mut rig = Rig::new();
        // Lo que estuviera pulsado se suelta antes de empezar.
        let middle = rig.image.center();
        rig.click_at(middle);
        rig.frame(vec![Rig::key(Key::F5, true, false)]);
        rig.sent();
        rig.view
            .start_typing(TypedText::from_clipboard("hola"), false);
        assert_eq!(
            rig.sent(),
            ["Key { key: F(5), pressed: false }", "teclea hola"]
        );
        rig.settle();

        // Ni teclas, ni ratón, ni los botones de la cabecera, ni pegar.
        rig.frame(vec![
            Event::Text("x".into()),
            Rig::key(Key::Enter, true, false),
            Rig::key(Key::Enter, false, false),
            Event::Paste("pegado".into()),
            Event::Copy,
        ]);
        rig.click_at(middle);
        rig.click("Ctrl+Alt+Supr");
        rig.click("⊞ Win");
        rig.settle();
        assert_eq!(rig.sent(), Vec::<String>::new());
        // La V de ese Ctrl+V, soltada ya al acabar, no lo repite.
        rig.finish();
        rig.frame(vec![Event::Key {
            key: Key::V,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::COMMAND | Modifiers::CTRL,
        }]);
        rig.settle();
        assert_eq!(rig.sent(), Vec::<String>::new());

        // Al acabar todo vuelve a llegar.
        rig.click_at(middle);
        rig.frame(vec![Event::Text("x".into())]);
        let sent = rig.sent();
        assert!(sent.contains(&"Text(\"x\")".to_string()), "{sent:?}");
        let click = |pressed| {
            let (x, y) = rig.view.last_pointer.unwrap();
            let click = DesktopInput::PointerButton {
                button: MouseButton::Left,
                pressed,
                x,
                y,
            };
            format!("{click:?}")
        };
        assert!(sent.contains(&click(true)) && sent.contains(&click(false)));
    }

    #[test]
    fn escape_stops_and_never_gets_there() {
        let mut rig = Rig::new();
        rig.view
            .start_typing(TypedText::from_clipboard("hola"), false);
        rig.settle();
        rig.sent();
        rig.frame(vec![Rig::key(Key::Escape, true, false)]);
        // Se pide una sola vez, aunque se siga pulsando.
        for _ in 0..3 {
            rig.frame(vec![Rig::key(Key::Escape, true, true)]);
        }
        assert_eq!(rig.sent(), ["StopTyping"]);
        // Las repeticiones que lleguen cuando ya ha parado, tampoco.
        rig.finish();
        assert!(rig.sees("Teclear"));
        rig.frame(vec![Rig::key(Key::Escape, true, true)]);
        rig.frame(vec![Rig::key(Key::Escape, false, false)]);
        rig.settle();
        assert_eq!(rig.sent(), Vec::<String>::new());
        // Y el siguiente Escape ya es para el equipo remoto.
        rig.frame(vec![Rig::key(Key::Escape, true, false)]);
        rig.frame(vec![Rig::key(Key::Escape, true, true)]);
        let escape = format!(
            "{:?}",
            DesktopInput::Key {
                key: KeyCode::Escape,
                pressed: true
            }
        );
        assert_eq!(rig.sent(), [escape.clone(), escape]);
    }

    #[test]
    fn the_same_button_stops() {
        let mut rig = Rig::new();
        rig.view
            .start_typing(TypedText::from_clipboard("hola"), false);
        rig.settle();
        rig.sent();
        rig.click("⏹ Parar");
        rig.click("⏹ Parar");
        assert_eq!(rig.sent(), ["StopTyping"]);
        rig.finish();
        assert!(rig.sees("Teclear") && !rig.sees("⏹ Parar"));
    }

    /// Algo que aparece encima de la imagen (un aviso, otra fila de botones)
    /// no le quita el teclado.
    #[test]
    fn the_keyboard_stays_when_something_appears_above() {
        let mut rig = Rig::new();
        assert!(rig.view.was_focused);
        for beside in [Some(String::new()), None] {
            rig.beside = beside;
            rig.settle();
            assert!(rig.view.was_focused);
        }
    }

    #[test]
    fn escape_belongs_to_whoever_has_the_keyboard() {
        let mut rig = Rig::new();
        rig.beside = Some("junto a la pestaña".into());
        rig.view
            .start_typing(TypedText::from_clipboard("hola"), false);
        rig.settle();
        rig.sent();
        // Se pasa a escribir al lado, en algo que también usa Escape.
        rig.click("junto a la pestaña");
        let id = rig.ctx.memory(|m| m.focused()).unwrap();
        let all = egui::EventFilter {
            escape: true,
            ..Default::default()
        };
        rig.ctx.memory_mut(|m| m.set_focus_lock_filter(id, all));
        rig.press(Key::Escape);
        assert_eq!(rig.sent(), Vec::<String>::new());
        // De vuelta en la pestaña, para.
        let middle = rig.image.center();
        rig.click_at(middle);
        rig.settle();
        rig.press(Key::Escape);
        assert_eq!(rig.sent(), ["StopTyping"]);
    }

    #[test]
    fn leaving_the_tab_stops_it() {
        let mut rig = Rig::new();
        rig.view
            .start_typing(TypedText::from_clipboard("hola"), false);
        rig.settle();
        rig.sent();
        rig.visible = false;
        rig.settle();
        assert_eq!(rig.sent(), ["StopTyping"]);
        rig.session
            .send(DesktopEvent::Typing(TypingEvent::Finished {
                missing: false,
            }))
            .unwrap();
        rig.visible = true;
        rig.settle();
        assert!(rig.sees("Se ha dejado de teclear al cambiar de pestaña"));
        assert!(rig.sees("Teclear"));

        // Lo que aún se estaba preguntando se olvida.
        rig.type_clipboard(paste("uno\ndos"));
        rig.settle();
        assert!(rig.sees("Teclear el portapapeles"));
        rig.visible = false;
        rig.settle();
        rig.visible = true;
        rig.settle();
        assert!(!rig.sees("Teclear el portapapeles"));
        assert!(rig.sees("No se ha tecleado nada: has cambiado de pestaña"));

        // Y la contraseña que llegue con la pestaña oculta no se teclea.
        rig.visible = false;
        rig.settle();
        rig.view.type_password(TypedText::password("secreta"));
        rig.visible = true;
        rig.settle();
        assert_eq!(rig.sent(), Vec::<String>::new());

        // El portapapeles que se pidió tampoco, y no le llega a nadie.
        rig.leaked = false;
        rig.click("Teclear");
        rig.settle();
        rig.click("El portapapeles");
        rig.visible = false;
        rig.frame(vec![]);
        rig.frame(vec![Event::Paste("hola".into())]);
        rig.settle();
        assert!(!rig.leaked);
        assert_eq!(rig.sent(), Vec::<String>::new());
    }

    #[test]
    fn the_password_is_typed_without_showing_anything() {
        let mut rig = Rig::new();
        rig.view.type_password(TypedText::password("Secretísima1"));
        rig.settle();
        assert!(rig.sent().contains(&"teclea Secretísima1".to_string()));
        rig.tell(TypingEvent::Progress { done: 3, total: 12 });
        assert!(rig.sees("Tecleando la contraseña…") && rig.sees("⏹ Parar"));
        // Ni ella, ni cuánto mide, ni por dónde va.
        for (text, _) in &rig.texts {
            let shows = ["Secret", "12", "25"].iter().any(|t| text.contains(t));
            assert!(!shows, "{text:?}");
        }
        rig.finish();
        assert!(rig.sees("Teclear"));
    }

    #[test]
    fn a_lost_connection_forgets_what_was_left() {
        for typing in [true, false] {
            let mut rig = Rig::new();
            if typing {
                rig.view.start_typing(TypedText::password("hola"), true);
            } else {
                rig.type_clipboard(paste("uno\ndos"));
            }
            rig.settle();
            rig.sent();
            rig.session.send(DesktopEvent::Closed(None)).unwrap();
            rig.settle();
            assert!(!rig.view.is_typing() && rig.view.typing.confirm.is_none());
            assert!(!rig.sees("Tecle"), "{:?}", rig.texts);
            assert_eq!(rig.sent(), Vec::<String>::new());
        }
    }

    #[test]
    fn what_could_not_be_typed_is_told() {
        let mut rig = Rig::new();
        rig.view
            .start_typing(TypedText::from_clipboard("a☃"), false);
        rig.tell(TypingEvent::Finished { missing: true });
        assert!(rig.sees("Algún carácter no se ha podido teclear"));
    }

    #[test]
    fn typing_never_changes_the_size_of_the_tab() {
        // Cambiaría con él el que se le pide al escritorio remoto. Tampoco en
        // una ventana en la que la cabecera no quepa.
        for width in [1000.0, 300.0] {
            let mut rig = Rig::new();
            rig.width = width;
            rig.settle();
            let image = rig.image;
            rig.view
                .start_typing(TypedText::from_clipboard("hola"), false);
            rig.settle();
            assert_eq!(rig.image, image);
            rig.finish();
            rig.view.start_typing(TypedText::password("hola"), true);
            rig.settle();
            assert!(rig.sees("Tecleando la contraseña…"));
            assert_eq!(rig.image, image);
            rig.tell(TypingEvent::Finished { missing: true });
            assert!(rig.sees("Algún carácter"));
            assert_eq!(rig.image, image);
        }
    }

    #[test]
    fn in_a_narrow_window_the_host_gives_way_to_the_buttons() {
        let mut rig = Rig::new();
        let find = |rig: &Rig, text: &str| {
            let found = rig.texts.iter().find(|(t, _)| t.contains(text));
            found.unwrap_or_else(|| panic!("no se ve {text:?}")).1
        };
        rig.session
            .send(DesktopEvent::Keyboard {
                short: "ES".into(),
                name: "español".into(),
            })
            .unwrap();
        rig.settle();
        let whole = find(&rig, HOST).width();
        assert!(rig.sees("800×500"));
        // Lo que queda en la ventana más pequeña con el árbol a la vista,
        // quitando el estado de la conexión.
        rig.width = 390.0;
        rig.settle();
        let host = find(&rig, HOST).width();
        assert!(host > 60.0 && host < whole, "{host} de {whole}");
        assert!(find(&rig, "⌨ ES").right() < rig.width);
        assert!(!rig.sees("800×500"));

        // Tampoco se salen ni el progreso ni el botón de parar.
        rig.view
            .start_typing(TypedText::from_clipboard("hola"), false);
        rig.settle();
        assert!(find(&rig, "⏹ Parar").right() < rig.width);
        rig.tell(TypingEvent::Progress { done: 4, total: 4 });
        let percent = find(&rig, "Tecleando… 100 %");
        assert!(percent.right() < rig.width, "{percent:?}");
        assert!(!rig.sees("⌨ ES"));
        rig.finish();
        assert_eq!(find(&rig, HOST).width(), host);
        assert!(rig.sees("⌨ ES"));

        // Un aviso dura un rato: también cede ante él.
        rig.view
            .typing_notice(tr("El portapapeles está vacío o no tiene texto"), true);
        rig.settle();
        assert!(find(&rig, HOST).width() < 20.0);
        assert!(find(&rig, "El portapapeles está vacío").width() > 100.0);

        // Donde cabe, se ve entero, y con el tamaño del escritorio.
        rig.width = 1000.0;
        rig.settle();
        assert_eq!(find(&rig, HOST).width(), whole);
        assert!(rig.sees("800×500"));
    }

    #[test]
    fn the_header_settles_at_any_width() {
        let mut rig = Rig::new();
        for width in (240..700).step_by(3) {
            rig.width = width as f32;
            rig.settle();
            let before = rig.texts.clone();
            rig.frame(vec![]);
            assert_eq!(rig.texts, before, "con {width} de ancho");
        }
    }

    #[test]
    fn the_time_is_told_in_words() {
        let about = |seconds| about(Duration::from_secs_f64(seconds));
        assert_eq!(about(0.3), "un segundo");
        assert_eq!(about(4.9), "unos 5 segundos");
        assert_eq!(about(90.0), "unos 90 segundos");
        assert_eq!(about(121.0), "unos 2 minutos");
    }
}
