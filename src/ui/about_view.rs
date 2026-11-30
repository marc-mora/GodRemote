//! Ventana «Acerca de»: versión y edición, autor, licencia, enlaces y la
//! búsqueda de actualizaciones a mano.

use egui::RichText;

use super::update_view::{self, RUNNING};
use crate::i18n::tr;
use crate::trf;
use crate::update_check::{PROJECT_URL, RELEASES_URL, UpdateCheck};

/// Como figura en el empaquetado (`empaquetado/empaquetar.sh`).
const AUTHOR: &str = "marc-mora";
const LICENSE: &str = "GPL-3.0-or-later";

#[derive(Default)]
pub struct AboutWindow {
    /// El icono de la aplicación, ya cargado.
    icon: Option<egui::TextureHandle>,
}

impl AboutWindow {
    /// Pinta la ventana. Devuelve si sigue abierta.
    pub fn show(&mut self, ctx: &egui::Context, updates: &UpdateCheck) -> bool {
        let mut open = true;
        egui::Window::new(tr("Acerca de GodRemote"))
            .id(egui::Id::unique("about_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([360.0, 120.0])
            .show(ctx, |ui| {
                ui.set_width(460.0);
                self.header(ui);
                ui.separator();
                egui::Grid::new("about_grid")
                    .num_columns(2)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(tr("Creado por"));
                        ui.label(AUTHOR);
                        ui.end_row();
                        ui.label(tr("Licencia"));
                        ui.label(trf!(
                            "{license} (software libre, GNU GPL versión 3 o posterior)",
                            license = LICENSE
                        ));
                        ui.end_row();
                        ui.label(tr("Página del proyecto"));
                        link(ui, PROJECT_URL);
                        ui.end_row();
                        ui.label(tr("Descargas"));
                        link(ui, RELEASES_URL);
                        ui.end_row();
                    });
                ui.separator();
                ui.strong(tr("Actualizaciones"));
                if crate::update_check::AVAILABLE {
                    updates_part(ui, updates);
                } else {
                    no_updates_part(ui);
                }
            });
        open
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let icon = self.icon.get_or_insert_with(|| load_icon(ui.ctx()));
            ui.image((icon.id(), egui::vec2(72.0, 72.0)));
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.heading(RichText::new("GodRemote").strong());
                ui.label(trf!("Versión {version}", version = RUNNING));
                let edition = if crate::HAS_EMBEDDED_RDP {
                    tr("Edición completa")
                } else {
                    tr("Edición SSH reforzada")
                };
                ui.label(trf!(
                    "{edition} · librería SSH russh {version}",
                    edition,
                    version = crate::RUSSH_VERSION
                ));
                ui.weak(tr("Gestor de conexiones remotas"));
            });
        });
    }
}

/// Edición completa: el estado y «Buscar actualizaciones», que pregunta ya.
fn updates_part(ui: &mut egui::Ui, updates: &UpdateCheck) {
    let status = updates.status();
    update_view::status_ui(ui, &status);
    ui.add_space(4.0);
    if ui
        .add_enabled(
            !status.checking,
            egui::Button::new(tr("Buscar actualizaciones")),
        )
        .on_hover_text(tr(
            "Pregunta ya a github.com cuál es la última versión publicada (sin esperar a \
             las 24 h). No descarga ni instala nada",
        ))
        .clicked()
    {
        updates.check_now();
    }
}

/// Edición reforzada: no pregunta nada; el botón abre la página.
fn no_updates_part(ui: &mut egui::Ui) {
    ui.add(egui::Label::new(RichText::new(update_view::no_notice_text()).weak()).wrap());
    ui.add_space(4.0);
    if ui
        .button(tr("Buscar actualizaciones"))
        .on_hover_text(trf!("Abre {url} en el navegador", url = RELEASES_URL))
        .clicked()
    {
        let _ = crate::paths::open_url(RELEASES_URL);
    }
}

/// Una dirección que se abre en el navegador.
fn link(ui: &mut egui::Ui, url: &str) {
    let text = url.strip_prefix("https://").unwrap_or(url);
    if ui.link(text).on_hover_text(url).clicked() {
        let _ = crate::paths::open_url(url);
    }
}

/// El icono de la aplicación (el mismo que el de la ventana).
fn load_icon(ctx: &egui::Context) -> egui::TextureHandle {
    let image = image::load_from_memory_with_format(
        include_bytes!("../../assets/icono-256.png"),
        image::ImageFormat::Png,
    )
    .map(|image| {
        let rgba = image.to_rgba8();
        egui::ColorImage::from_rgba_unmultiplied(
            [rgba.width() as usize, rgba.height() as usize],
            rgba.as_raw(),
        )
    })
    // (No falla: el icono va dentro del programa. Por si acaso, un hueco.)
    .unwrap_or_else(|_| egui::ColorImage::filled([1, 1], egui::Color32::TRANSPARENT));
    ctx.load_texture("icono-acerca-de", image, egui::TextureOptions::LINEAR)
}
