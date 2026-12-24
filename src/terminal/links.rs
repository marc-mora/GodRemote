//! Abrir con el ratón los enlaces del terminal.
//!
//! - De fábrica basta un clic; en los ajustes se puede volver a Ctrl+clic
//!   ([`set_link_click`]), que de todos modos abre siempre y al momento.
//! - Doble y triple clic siguen eligiendo la palabra y la línea: un clic
//!   suelto espera lo justo para saber que no viene otro detrás.
//! - Arrastrar desde un enlace selecciona. Con algo ya seleccionado, el clic
//!   solo lo suelta; y el que cierra un menú no abre nada.
//! - Un enlace que engaña (su texto aparenta otra dirección, o lleva un
//!   usuario delante del equipo) pregunta antes y enseña adónde va.
//!
//! El terminal no abre nada por su cuenta: deja una petición
//! ([`TerminalView::take_link_requests`]) y la atiende la aplicación, que es
//! quien sabe con qué navegador toca (véase `ui::links_view`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use egui::{CursorIcon, Key, PointerButton, Pos2, Rect, Response, Ui, ViewportId};

use super::select::Cell;
use super::selection::Point;
use super::{Decor, Link, TerminalView, osc};
use crate::highlight::Compiled;
use crate::i18n::tr;
use crate::trf;

/// Un clic abre los enlaces (ajuste de la aplicación); si no, Ctrl+clic.
static ONE_CLICK: AtomicBool = AtomicBool::new(true);

/// Elige cómo se abren los enlaces de los terminales: con un clic o, si no,
/// con Ctrl+clic.
pub fn set_link_click(one_click: bool) {
    ONE_CLICK.store(one_click, Ordering::Relaxed);
}

/// Lo que se espera como mucho, desde que se suelta el botón, por si el clic
/// era el primero de un doble clic.
const WAIT: f64 = 0.3;

/// Un clic que lleva más que esto esperando ya no abre nada: es que la
/// pestaña dejó de pintarse, y abrirlo al volver a ella sería una sorpresa.
const STALE: f64 = 3.0;

/// Veces que se recuerda, en cada pestaña, que con el ratón cogido por la
/// aplicación remota los enlaces se abren con Mayús + clic.
const HINTS: u8 = 3;

/// Una dirección que el usuario ha pedido abrir desde un terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRequest {
    pub url: String,
    /// «Abrir por este servidor»: con su navegador tunelizado, aunque la
    /// dirección no sea suya.
    pub by_server: bool,
}

/// Adónde lleva un enlace de los que se ven.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Target {
    pub url: String,
    /// Lo ha marcado el servidor con su propio texto (OSC 8): si ese texto
    /// aparenta otra dirección, cuál.
    pub explicit: Option<Option<String>>,
}

impl Target {
    pub(super) fn of(link: &Link) -> Self {
        Self {
            url: link.url.clone(),
            explicit: link.explicit.clone(),
        }
    }

    /// El equipo que aparenta su texto, si no es al que lleva.
    fn pretends(&self) -> Option<&str> {
        self.explicit.as_ref()?.as_deref()
    }

    /// No lleva a donde parece: hay que preguntar antes de abrirlo.
    fn deceives(&self) -> bool {
        self.pretends().is_some() || crate::links::carries_user(&self.url)
    }
}

/// Una pulsación del botón izquierdo sobre el terminal.
pub(super) enum Press {
    /// Es de la aplicación remota, que tiene cogido el ratón.
    Taken,
    /// Con Mayús, ampliando lo que ya había seleccionado.
    Extending,
    /// Las demás: cuántas van seguidas en el mismo sitio y si, de acabar en
    /// un clic suelto, abre el enlace que tenga debajo.
    Plain { count: u8, opens: bool },
}

/// El enlace que se está pulsando.
struct Pressed {
    target: Target,
    at: Point,
    opens: bool,
    /// Hasta cuándo puede llegar la segunda pulsación de un doble clic.
    until: f64,
}

/// Un clic a la espera de saber si viene otro detrás.
struct Waiting {
    target: Target,
    at: Point,
    until: f64,
}

/// Lo que hay que recordar de los enlaces entre un fotograma y otro.
#[derive(Default)]
pub(super) struct Clicks {
    pressed: Option<Pressed>,
    waiting: Option<Waiting>,
    /// Un enlace que engaña, hasta que se conteste si se abre.
    asking: Option<(Target, bool)>,
    /// Lo que se ha pedido abrir (lo recoge la aplicación).
    requests: Vec<LinkRequest>,
    /// Al terminar el fotograma anterior había un menú abierto. (Se cierra
    /// al pulsar fuera, y para cuando se mira aquí puede estar ya cerrado.)
    pub(super) menu_open: bool,
    /// Veces que se ha recordado lo de Mayús + clic.
    hinted: u8,
    /// La dirección bajo el puntero, si es de la propia máquina que la
    /// escribe (lo pregunta la aplicación, que sabe por dónde saldría).
    own: Option<String>,
    /// Esa dirección y por dónde se abriría, según la aplicación.
    note: Option<(String, String)>,
    /// En las pruebas, el ajuste de este terminal (el de verdad es de toda
    /// la aplicación, y las pruebas corren a la vez).
    #[cfg(test)]
    pub(super) one_click: Option<bool>,
}

impl TerminalView {
    /// Lo que se ha pedido abrir desde la última vez (con un clic o desde el
    /// menú).
    pub fn take_link_requests(&mut self) -> Vec<LinkRequest> {
        std::mem::take(&mut self.clicks.requests)
    }

    /// La dirección que hay bajo el puntero, si es de la propia máquina que
    /// la escribe (`localhost` y las demás formas de decirlo).
    pub fn take_own_link(&mut self) -> Option<String> {
        self.clicks.own.take()
    }

    /// Por dónde se abriría la dirección `url`, para decirlo al pasar el
    /// ratón por ella (vacío: no hay nada que decir). Devuelve si no era lo
    /// que ya se estaba diciendo.
    pub fn set_link_note(&mut self, url: String, note: String) -> bool {
        let note = Some((url, note));
        let changed = self.clicks.note != note;
        self.clicks.note = note;
        changed
    }

    /// En las pruebas, como si se hubieran elegido «Abrir SFTP», «Navegador»
    /// y «Otra consola aquí» en el menú, que solo los ofrece con una conexión
    /// SSH.
    #[cfg(test)]
    pub(crate) fn ask_from_menu(&mut self) {
        self.sftp_requested = true;
        self.browser_requested = true;
        self.console_requested = true;
    }

    fn one_click(&self) -> bool {
        #[cfg(test)]
        if let Some(one_click) = self.clicks.one_click {
            return one_click;
        }
        ONE_CLICK.load(Ordering::Relaxed)
    }

    /// El enlace de una celda de las que se ven.
    fn link_under(&mut self, cell: Cell, rules: &Compiled) -> Option<Target> {
        let decor = self.decor(rules);
        let index = decor.link_at(cell.0, cell.1)?;
        Some(Target::of(&decor.links[index]))
    }

    /// Con el ratón como está, un clic suelto abre el enlace que tenga
    /// debajo. `shift`: con Mayús, que amplía la selección o se salta a la
    /// aplicación remota si esta usa el ratón (`app_uses_mouse`).
    pub(super) fn click_opens(
        &self,
        ctx: &egui::Context,
        shift: bool,
        app_uses_mouse: bool,
    ) -> bool {
        self.one_click()
            && (!shift || app_uses_mouse)
            && !self.has_selection()
            && !self.drag.active
            && self.clicks.asking.is_none()
            && !self.clicks.menu_open
            && !egui::Popup::is_any_open(ctx)
    }

    /// Se acaba de pulsar el botón izquierdo en `cell` (`None`: en el
    /// margen): se apunta sobre qué enlace, que es el que cuenta al soltarlo
    /// (entretanto la pantalla puede cambiar).
    pub(super) fn link_pressed(
        &mut self,
        ctx: &egui::Context,
        press: Press,
        cell: Option<Cell>,
        rules: &Compiled,
        now: f64,
    ) {
        self.clicks.pressed = None;
        let link = cell.and_then(|cell| Some((cell, self.link_under(cell, rules)?)));
        let (count, opens) = match press {
            Press::Taken => {
                // El clic es suyo: se recuerda cómo abrir el enlace.
                if link.is_some() && self.one_click() && self.clicks.hinted < HINTS {
                    self.clicks.hinted += 1;
                    self.notice
                        .show(tr("Mayús + clic para abrir el enlace"), now);
                }
                return;
            }
            // (Con Ctrl además de Mayús, abre lo mismo.)
            Press::Extending => (1, false),
            Press::Plain { count, opens } => (count, opens),
        };
        if let Some(waiting) = self.clicks.waiting.take()
            && count == 1
            && now - waiting.until < STALE
        {
            // Se ha pulsado en otro sitio: el clic de antes era uno suelto.
            self.open_link(ctx, waiting.target, false);
        }
        let delay = ctx.options(|o| o.input_options.max_double_click_delay);
        self.clicks.pressed = link.map(|(cell, target)| Pressed {
            target,
            at: self.point_at(cell),
            opens,
            until: now + delay,
        });
    }

    /// Lo que hacen los enlaces en cada fotograma, una vez atendidas las
    /// pulsaciones: abrirse al soltar el botón, la espera del doble clic, la
    /// mano y la leyenda. `hovered`: el que hay bajo el puntero.
    pub(super) fn links_frame(
        &mut self,
        ui: &Ui,
        response: &Response,
        hovered: Option<&Target>,
        app_uses_mouse: bool,
        now: f64,
    ) {
        let modifiers = ui.input(|i| i.modifiers);
        if response.drag_started() {
            self.clicks.pressed = None;
        }
        // Solo los clics de verdad: con el teclado en el terminal, para egui
        // también lo son Intro y Espacio (`clicked`).
        if response.clicked_by(PointerButton::Primary)
            && let Some(pressed) = self.clicks.pressed.take()
        {
            // (El segundo de un doble clic que empezó en otra parte, como el
            // botón de cerrar de una ventana que había encima, no cuenta.)
            let repeated = response.double_clicked_by(PointerButton::Primary)
                || response.triple_clicked_by(PointerButton::Primary);
            if modifiers.command {
                self.open_link(ui.ctx(), pressed.target, false);
            } else if pressed.opens && !repeated {
                self.clicks.waiting = Some(Waiting {
                    target: pressed.target,
                    at: pressed.at,
                    until: pressed.until.min(now + WAIT),
                });
            }
        }
        if let Some(waiting) = &self.clicks.waiting {
            let left = waiting.until - now;
            if left > 0.0 {
                ui.ctx()
                    .request_repaint_after(Duration::from_secs_f64(left));
            } else if let Some(waiting) = self.clicks.waiting.take()
                && now - waiting.until < STALE
            {
                self.open_link(ui.ctx(), waiting.target, false);
            }
        }

        self.clicks.own = hovered
            .filter(|target| crate::links::is_own(&target.url))
            .map(|target| target.url.clone());
        let opens = hovered.is_some()
            && (modifiers.command || self.click_opens(ui.ctx(), modifiers.shift, app_uses_mouse));
        if opens || (self.clicks.waiting.is_some() && response.hovered()) {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if let Some(tip) = hovered.and_then(|target| self.link_tip(target)) {
            response.clone().on_hover_text_at_pointer(tip);
        }
    }

    /// Lo que se explica de un enlace al pasar el ratón: de los que llevan su
    /// propio texto, adónde van de verdad; y de los que son del servidor, por
    /// dónde se abren. En los demás no hace falta: la dirección ya se ve.
    fn link_tip(&self, target: &Target) -> Option<String> {
        let mut lines = vec![];
        if target.explicit.is_some() {
            lines.push(crate::mask::foreign(&target.url).into_owned());
        }
        if let Some(shown) = target.pretends() {
            lines.push(trf!(
                "⚠ El texto dice «{shown}», pero el enlace lleva a otro sitio",
                shown = crate::mask::foreign(shown)
            ));
        }
        if let Some((url, note)) = &self.clicks.note
            && *url == target.url
            && !note.is_empty()
        {
            lines.push(note.clone());
        }
        if !lines.is_empty() && !self.one_click() {
            lines.push(open_with_ctrl().to_string());
        }
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// El enlace que espera a abrirse sigue subrayado: su posición en
    /// `decor`, si aún se ve.
    pub(super) fn waiting_link(&self, decor: &Decor) -> Option<usize> {
        let waiting = self.clicks.waiting.as_ref()?;
        let row = self.cell_view().visible(waiting.at.0)?;
        decor
            .link_at(row, waiting.at.1)
            .filter(|index| decor.links[*index].url == waiting.target.url)
    }

    /// Pide a la aplicación que abra un enlace; si engaña, pregunta antes.
    pub(super) fn open_link(&mut self, ctx: &egui::Context, target: Target, by_server: bool) {
        // Quien ya los abre no necesita que se le recuerde cómo.
        self.clicks.hinted = HINTS;
        if target.deceives() {
            self.clicks.asking = Some((target, by_server));
            ctx.request_repaint();
        } else {
            self.request_link(ctx, target.url, by_server);
        }
    }

    fn request_link(&mut self, ctx: &egui::Context, url: String, by_server: bool) {
        self.clicks.requests.push(LinkRequest { url, by_server });
        // La aplicación lo recoge en el fotograma siguiente de su ventana
        // (esta puede ser la de una pestaña suelta).
        ctx.request_repaint();
        ctx.request_repaint_of(ViewportId::ROOT);
    }

    /// Se está preguntando si se abre un enlace que engaña: las teclas son
    /// para esa pregunta.
    pub(super) fn is_asking_link(&self) -> bool {
        self.clicks.asking.is_some()
    }

    /// Con el menú del terminal ya atendido: si queda alguno abierto, el
    /// clic que lo cierre no abrirá enlaces.
    pub(super) fn note_open_menus(&mut self, ctx: &egui::Context) {
        self.clicks.menu_open = egui::Popup::is_any_open(ctx);
    }

    /// La pregunta antes de abrir un enlace que engaña, con el sitio al que
    /// lleva de verdad.
    pub(super) fn link_question(&mut self, ui: &mut Ui, rect: Rect) {
        let Some((target, _)) = &self.clicks.asking else {
            return;
        };
        // (En el mosaico, el Esc puede ser para el terminal de al lado; y con un
        // diálogo delante, es suyo.)
        let ours = (self.has_focus || ui.memory(|m| m.focused().is_none()))
            && ui.memory(|m| m.top_modal_layer().is_none());
        let mut decision = (ours
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)))
        .then_some(false);
        // (Un nombre de equipo inventado puede ser larguísimo.)
        let real = osc::host_of(&target.url).unwrap_or_default();
        let real: String = real.chars().take(120).collect();
        let width = 520.0_f32.min(rect.width() - 24.0).max(200.0);
        egui::Area::new(ui.scope_id().with("link_question"))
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
                        tr("⚠ Este enlace no lleva a donde parece"),
                    );
                    ui.label(match target.pretends() {
                        Some(shown) => trf!(
                            "Su texto dice «{shown}», pero lleva a:",
                            shown = crate::mask::foreign(shown)
                        ),
                        None => tr(
                            "Lo que hay delante de la arroba es un nombre de usuario, no el \
                             sitio. Lleva a:",
                        )
                        .to_string(),
                    });
                    ui.label(
                        egui::RichText::new(crate::mask::foreign(&real))
                            .monospace()
                            .strong(),
                    );
                    egui::Frame::NONE
                        .fill(ui.visuals().extreme_bg_color)
                        .inner_margin(6.0)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(90.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    let url = crate::mask::foreign(&target.url);
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(url).monospace())
                                            .wrap_mode(egui::TextWrapMode::Wrap),
                                    );
                                });
                        });
                    ui.horizontal(|ui| {
                        if ui.button(tr("Abrir de todos modos")).clicked() {
                            decision = Some(true);
                        }
                        if ui.button(tr("Cancelar")).clicked() {
                            decision = Some(false);
                        }
                        ui.weak(tr("Esc cancela"));
                    });
                });
            });
        if let Some(open) = decision {
            if let Some((target, by_server)) = self.clicks.asking.take()
                && open
            {
                self.request_link(ui.ctx(), target.url, by_server);
            }
            self.want_focus = true;
            ui.ctx().request_repaint();
        }
    }
}

/// Cómo se abre un enlace cuando no basta un clic.
fn open_with_ctrl() -> &'static str {
    if cfg!(target_os = "macos") {
        tr("Cmd+clic para abrirlo")
    } else {
        tr("Ctrl+clic para abrirlo")
    }
}

#[cfg(test)]
pub(super) mod tests;
