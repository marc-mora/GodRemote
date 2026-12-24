//! El portapapeles que piden las ventanas que no son la principal.
//!
//! Pegar sin la tecla del sistema (el «Pegar» de un menú, el botón derecho,
//! Ctrl+Mayús+V) se le pide a eframe con [`ViewportCommand::RequestPaste`], y
//! lo pegado llega un par de fotogramas después, como [`Event::Paste`]. Pero
//! eframe 0.37 solo atiende ese encargo al terminar de pintar la ventana
//! principal: una pestaña suelta o la ventana de una aplicación X se pintan
//! dentro del fotograma de la principal, y lo que piden queda apuntado sin
//! que nadie lo mire.
//!
//! Este complemento de egui hace de recadero para todas: pide el
//! portapapeles en nombre de la principal y, cuando llega, lo saca de la
//! entrada de esta y lo pone en la de quien lo pidió. Así, quien pega lo hace
//! igual esté en la ventana que esté.

use std::collections::VecDeque;

use egui::{Context, Event, FullOutput, RawInput, ViewportCommand, ViewportId};

/// Fotogramas de la principal que se espera a que llegue. eframe contesta en
/// dos; con el portapapeles vacío no contesta, y entonces el siguiente pegado
/// ya no es la respuesta: es de quien pegue en la principal.
const PATIENCE: u8 = 10;

/// Un portapapeles pedido en nombre de otras ventanas.
struct Errand {
    windows: Vec<ViewportId>,
    /// Fotogramas que quedan de espera.
    left: u8,
}

#[derive(Default)]
pub(super) struct PasteRelay {
    /// Lo pedido y aún sin contestar, por orden.
    errands: VecDeque<Errand>,
    /// Lo que ha llegado en este fotograma y a qué ventana le toca.
    arrived: Vec<(ViewportId, Event)>,
}

fn is_paste(event: &Event) -> bool {
    matches!(event, Event::Paste(_) | Event::PasteImage(_))
}

impl PasteRelay {
    /// Saca de la entrada de la principal lo que contesta a los recados.
    fn collect(&mut self, events: &mut Vec<Event>) {
        // (Lo que nadie recogió era de una ventana que ya se ha cerrado.)
        self.arrived.clear();
        events.retain(|event| {
            if !is_paste(event) {
                return true;
            }
            let Some(errand) = self.errands.pop_front() else {
                return true;
            };
            for window in errand.windows {
                self.arrived.push((window, event.clone()));
            }
            false
        });
        self.errands.retain_mut(|errand| {
            errand.left = errand.left.saturating_sub(1);
            errand.left > 0
        });
    }

    /// Pone en la entrada de `window` lo que pidió.
    fn deliver(&mut self, window: ViewportId, events: &mut Vec<Event>) {
        self.arrived.retain(|(to, event)| {
            if *to == window {
                events.push(event.clone());
            }
            *to != window
        });
    }
}

impl egui::Plugin for PasteRelay {
    fn debug_name(&self) -> &'static str {
        "paste_relay"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        if input.viewport_id != ViewportId::ROOT {
            self.deliver(input.viewport_id, &mut input.events);
            return;
        }
        self.collect(&mut input.events);
        if !self.errands.is_empty() {
            // Llega con un fotograma: que lo haya.
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    }

    fn output_hook(&mut self, ctx: &Context, output: &mut FullOutput) {
        let mut windows = vec![];
        for (id, window) in &mut output.viewport_output {
            if *id == ViewportId::ROOT {
                continue;
            }
            let before = window.commands.len();
            window
                .commands
                .retain(|command| !matches!(command, ViewportCommand::RequestPaste));
            if window.commands.len() < before {
                windows.push(*id);
            }
        }
        if windows.is_empty() {
            return;
        }
        let Some(root) = output.viewport_output.get_mut(&ViewportId::ROOT) else {
            return;
        };
        root.commands.extend([
            // (Con la principal minimizada eframe no la pinta, y es al
            // pintarla cuando atiende lo demás.)
            ViewportCommand::RequestPaintWhileHidden,
            ViewportCommand::RequestPaste,
        ]);
        self.errands.push_back(Errand {
            windows,
            left: PATIENCE,
        });
        ctx.request_repaint_of(ViewportId::ROOT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::cell::RefCell;
    use std::rc::Rc;

    /// Dos ventanas sueltas.
    const NAMES: [&str; 2] = ["una", "otra"];

    fn window(name: &str) -> ViewportId {
        ViewportId::from_hash_of(name)
    }

    /// Lo que ha pasado en una ventana desde la última vez que se miró.
    type Seen = Rc<RefCell<Vec<(ViewportId, Event)>>>;

    /// Hace de eframe: pinta las ventanas sueltas dentro del fotograma de la
    /// principal y solo atiende el portapapeles que pide la principal, al
    /// terminar el fotograma siguiente al de la petición.
    struct Desk {
        ctx: Context,
        clipboard: Option<Event>,
        /// Lo que le ha llegado a la principal para el próximo fotograma.
        waiting: Vec<Event>,
        asked: usize,
        /// La principal está minimizada: solo se pinta si se pide.
        hidden: bool,
        paint: bool,
        seen: Seen,
    }

    impl Desk {
        fn new(clipboard: Option<Event>) -> Self {
            let ctx = Context::default();
            ctx.set_embed_viewports(false);
            ctx.add_plugin(PasteRelay::default());
            Context::set_immediate_viewport_renderer(|ctx, mut viewport| {
                let id = viewport.ids.this;
                let input = RawInput {
                    viewport_id: id,
                    viewports: [(id, egui::ViewportInfo::default())].into_iter().collect(),
                    ..RawInput::default()
                };
                let mut output = ctx.run_ui(input, |ui| (viewport.viewport_ui_cb)(ui));
                output.textures_delta.clear();
            });
            Self {
                ctx,
                clipboard,
                waiting: vec![],
                asked: 0,
                hidden: false,
                paint: false,
                seen: Seen::default(),
            }
        }

        /// Un fotograma en el que piden el portapapeles esas ventanas.
        fn frame(&mut self, asking: &[ViewportId]) {
            let input = RawInput {
                events: std::mem::take(&mut self.waiting),
                ..RawInput::default()
            };
            let seen = self.seen.clone();
            let look = |ui: &egui::Ui| {
                let id = ui.ctx().viewport_id();
                let events = ui.input(|i| i.events.clone());
                let events = events.into_iter().map(|event| (id, event));
                seen.borrow_mut().extend(events);
                if asking.contains(&id) {
                    ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
                }
            };
            let mut output = self.ctx.run_ui(input, |ui| {
                look(ui);
                for name in NAMES {
                    let builder = egui::ViewportBuilder::default();
                    ui.ctx()
                        .show_viewport_immediate(window(name), builder, |ui, _| look(ui));
                }
            });
            output.textures_delta.clear();
            if !self.hidden || std::mem::take(&mut self.paint) {
                for _ in 0..std::mem::take(&mut self.asked) {
                    self.waiting.extend(self.clipboard.clone());
                }
            }
            for command in &output.viewport_output[&ViewportId::ROOT].commands {
                match command {
                    ViewportCommand::RequestPaste => self.asked += 1,
                    ViewportCommand::RequestPaintWhileHidden => self.paint = true,
                    _ => {}
                }
            }
        }

        fn settle(&mut self) {
            for _ in 0..PATIENCE {
                self.frame(&[]);
            }
        }

        /// A quién le ha llegado cada pegado, en orden.
        fn pasted(&self) -> Vec<ViewportId> {
            let seen = self.seen.take();
            let pastes = seen.into_iter().filter(|(_, event)| is_paste(event));
            pastes.map(|(id, _)| id).collect()
        }
    }

    fn text() -> Option<Event> {
        Some(Event::Paste("hola".into()))
    }

    /// A quien pide pegar en una ventana suelta le llega lo pegado, una sola
    /// vez, y a la principal no.
    #[test]
    fn a_window_of_its_own_gets_what_it_asked_for() {
        let image = std::sync::Arc::new(egui::ColorImage::example());
        for clipboard in [text(), Some(Event::PasteImage(image))] {
            for hidden in [false, true] {
                let mut desk = Desk::new(clipboard.clone());
                desk.hidden = hidden;
                desk.frame(&[]);
                desk.frame(&[window("otra")]);
                desk.settle();
                assert_eq!(desk.pasted(), [window("otra")], "minimizada: {hidden}");
            }
        }
    }

    /// Lo que pide la principal se queda en ella, también si a la vez lo pide
    /// otra ventana (y si lo piden dos, a las dos).
    #[test]
    fn the_main_window_keeps_its_own() {
        let mut desk = Desk::new(text());
        desk.frame(&[ViewportId::ROOT]);
        desk.settle();
        assert_eq!(desk.pasted(), [ViewportId::ROOT]);
        desk.frame(&[ViewportId::ROOT, window("una"), window("otra")]);
        desk.settle();
        let mut pasted = desk.pasted();
        pasted.sort();
        let mut all = vec![ViewportId::ROOT, window("una"), window("otra")];
        all.sort();
        assert_eq!(pasted, all);
        // Pedirlo dos veces seguidas son dos pegados, y ninguno se escapa.
        desk.frame(&[window("una")]);
        desk.frame(&[window("una")]);
        desk.settle();
        assert_eq!(desk.pasted(), [window("una"); 2]);
    }

    /// Con el portapapeles vacío no llega nada, y lo que se pegue después en
    /// la principal es suyo.
    #[test]
    fn an_empty_clipboard_does_not_steal_the_next_paste() {
        let mut desk = Desk::new(None);
        desk.frame(&[window("una")]);
        desk.settle();
        assert_eq!(desk.pasted(), []);
        desk.waiting.push(Event::Paste("con el teclado".into()));
        desk.frame(&[]);
        assert_eq!(desk.pasted(), [ViewportId::ROOT]);
    }
}
