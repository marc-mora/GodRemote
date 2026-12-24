//! La fila de la cabecera de un escritorio remoto. No agranda la pestaña
//! aunque no quepa entera, porque cambiaría el tamaño que se le pide al
//! escritorio remoto: el nombre del equipo cede sitio a lo que va detrás
//! (los botones, los ficheros y los avisos).

use egui::{Align, Layout, Rect, RichText, Ui, UiBuilder};

use super::DesktopView;

/// Medidas de la cabecera, en puntos. Lo que va detrás del nombre del
/// equipo se mide en un fotograma para guardarle sitio en el siguiente.
#[derive(Default)]
pub(super) struct Header {
    /// Lo que va detrás del nombre del equipo, sin contar el tamaño del
    /// escritorio.
    rest: f32,
    /// Dónde acaba el nombre del equipo y cuánto sobra tras él.
    host: Option<(f32, f32)>,
    /// Lo que ocupa el tamaño del escritorio.
    size: f32,
    /// Lo que le falta al último aviso para verse entero.
    pub(super) missing: f32,
}

/// El hueco del nombre del equipo (véase [`DesktopView::host_label`]).
pub struct HostLabel<'a> {
    ui: &'a mut Ui,
    header: &'a mut Header,
}

impl HostLabel<'_> {
    /// Pone el nombre, recortado si no cabe.
    pub fn show(self, host: String) {
        let room = (self.ui.available_width() - self.header.rest).max(0.0);
        let label = self.ui.scope(|ui| {
            ui.set_max_width(room);
            ui.add(egui::Label::new(RichText::new(host).weak()).truncate());
        });
        let rect = label.response.rect;
        self.header.host = Some((rect.right(), room - rect.width()));
    }
}

impl DesktopView {
    /// La fila de la cabecera, con lo que ponga `contents`.
    pub fn header(&mut self, ui: &mut Ui, contents: impl FnOnce(&mut Ui, &mut Self)) {
        let mut area = ui.available_rect_before_wrap();
        area.set_height(ui.spacing().interact_size.y);
        let mut row = ui.new_child(
            UiBuilder::new()
                .max_rect(area)
                .layout(Layout::left_to_right(Align::Center)),
        );
        self.header = Header {
            rest: self.header.rest,
            ..Header::default()
        };
        contents(&mut row, self);
        let used = row.min_rect();
        ui.advance_cursor_after_rect(used.intersect(Rect::everything_left_of(area.right())));

        let header = &mut self.header;
        if let Some((host, _)) = header.host {
            let rest = used.right() - host - header.size + header.missing;
            if (rest - header.rest).abs() > 0.5 {
                header.rest = rest;
                ui.ctx().request_repaint();
            }
        }
    }

    /// Dónde va el nombre del equipo en la cabecera.
    pub fn host_label<'a>(&'a mut self, ui: &'a mut Ui) -> HostLabel<'a> {
        HostLabel {
            ui,
            header: &mut self.header,
        }
    }

    /// El tamaño del escritorio remoto, si cabe junto al nombre entero.
    pub fn size_label(&mut self, ui: &mut Ui, width: u32, height: u32) {
        let text = format!("{width}×{height}");
        let font = egui::TextStyle::Body.resolve(ui.style());
        let galley = ui
            .painter()
            .layout_no_wrap(text.clone(), font, egui::Color32::WHITE);
        let needed = galley.size().x + ui.spacing().item_spacing.x;
        if self.header.host.is_none_or(|(_, spare)| needed <= spare) {
            ui.weak(text);
            self.header.size = needed;
        }
    }
}
