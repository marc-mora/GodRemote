//! Lo que se ve de los informes de fallo (véase [`crate::crash`]): el
//! aviso discreto de la barra de estado cuando hay informes nuevos, la
//! ventana que los enseña (con «Copiar» y «Borrar») y su apartado de los
//! ajustes.

use egui::RichText;

use super::App;
use super::settings_view::SettingsRequest;
use crate::crash;
use crate::i18n::tr;
use crate::mask;
use crate::theme::warn_color;
use crate::trf;

/// Lo que se recuerda de los informes mientras GodRemote está abierto.
#[derive(Default)]
pub(super) struct CrashUi {
    /// Ya se ha mirado la carpeta (se mira una vez, al arrancar).
    looked: bool,
    /// Informes nuevos de los que todavía no se ha dicho nada.
    pending: usize,
    window: Option<Window>,
}

/// La ventana de los informes.
struct Window {
    /// Los informes de la carpeta, del más reciente al más antiguo.
    names: Vec<String>,
    /// Cuál se está viendo.
    shown: usize,
    /// Su texto (se lee al cambiar de informe).
    text: String,
    /// «Borrar todos» pide confirmación.
    confirm_all: bool,
    /// Lo último que se ha hecho, para decirlo.
    message: Option<String>,
}

impl Window {
    fn open(shown: usize) -> Self {
        let mut window = Self {
            names: crash::list(&crash::dir()),
            shown,
            text: String::new(),
            confirm_all: false,
            message: None,
        };
        window.load();
        window
    }

    /// Lee el informe que toca enseñar.
    fn load(&mut self) {
        self.shown = self.shown.min(self.names.len().saturating_sub(1));
        self.text = self
            .names
            .get(self.shown)
            .and_then(|name| crash::read(&crash::dir(), name))
            .unwrap_or_default();
    }
}

impl App {
    /// Al arrancar: si hay informes nuevos, se prepara el aviso.
    pub(super) fn crash_tick(&mut self) {
        if std::mem::replace(&mut self.crashes.looked, true) {
            return;
        }
        self.crashes.pending = crash::unseen(&crash::dir()).len();
    }

    /// El aviso de la barra de estado, discreto: un enlace que abre la
    /// ventana y una cruz para no volver a verlo.
    pub(super) fn crash_notice(&mut self, ui: &mut egui::Ui) {
        let pending = self.crashes.pending;
        if pending == 0 {
            return;
        }
        ui.separator();
        let label = match pending {
            1 => tr("⚠ GodRemote falló la última vez").to_string(),
            n => trf!("⚠ GodRemote falló {n} veces", n),
        };
        if ui
            .link(RichText::new(label).color(warn_color()))
            .on_hover_text(tr("Ver el informe de lo que pasó"))
            .clicked()
        {
            self.open_crashes();
        }
        if super::chrome::close_button(ui)
            .on_hover_text(tr("No volver a avisar de estos informes"))
            .clicked()
        {
            self.dismiss_crashes();
        }
    }

    /// Abre la ventana de los informes (y deja de avisar de ellos).
    pub(super) fn open_crashes(&mut self) {
        self.dismiss_crashes();
        if self.crashes.window.is_none() {
            self.crashes.window = Some(Window::open(0));
        }
    }

    /// Los informes de ahora ya están vistos: no se vuelve a avisar.
    fn dismiss_crashes(&mut self) {
        if self.crashes.pending > 0 {
            self.crashes.pending = 0;
            crash::mark_seen(&crash::dir());
        }
    }

    pub(super) fn crash_window_ui(&mut self, ctx: &egui::Context) {
        let Some(mut window) = self.crashes.window.take() else {
            return;
        };
        let mut open = true;
        egui::Window::new(tr("Informes de fallo"))
            .id(egui::Id::unique("crash_window"))
            .frame(super::chrome::window_frame(ctx))
            .open(&mut open)
            .default_pos([280.0, 70.0])
            .default_size([680.0, 520.0])
            .resizable(true)
            .show(ctx, |ui| window.ui(ui));
        if open {
            self.crashes.window = Some(window);
        } else {
            self.focus_active_terminal();
        }
    }
}

impl Window {
    fn ui(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(460.0);
        if self.names.is_empty() {
            ui.label(tr("No hay ningún informe guardado."));
            folder_line(ui);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(trf!(
                "Informe {n} de {total}",
                n = self.shown + 1,
                total = self.names.len()
            ));
            if self.names.len() > 1 {
                if ui
                    .add_enabled(self.shown > 0, egui::Button::new("⏴"))
                    .on_hover_text(tr("El informe anterior (más reciente)"))
                    .clicked()
                {
                    self.shown = self.shown.saturating_sub(1);
                    self.load();
                }
                if ui
                    .add_enabled(self.shown + 1 < self.names.len(), egui::Button::new("⏵"))
                    .on_hover_text(tr("El informe siguiente (más antiguo)"))
                    .clicked()
                {
                    self.shown += 1;
                    self.load();
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(tr("📋 Copiar"))
                .on_hover_text(tr("Copia el informe al portapapeles"))
                .clicked()
            {
                ui.ctx().copy_text(self.text.clone());
                self.message = Some(tr("Copiado al portapapeles").to_string());
            }
            if ui
                .button(tr("🗑 Borrar"))
                .on_hover_text(tr("Borra este informe del equipo"))
                .clicked()
            {
                self.delete_shown();
            }
            if self.names.len() > 1 {
                let label = if self.confirm_all {
                    tr("¿Seguro? Borrar todos")
                } else {
                    tr("🗑 Borrar todos")
                };
                if ui.button(label).clicked() && std::mem::replace(&mut self.confirm_all, true) {
                    let gone = crash::remove_all(&crash::dir());
                    self.names.clear();
                    self.text.clear();
                    self.confirm_all = false;
                    self.message = Some(trf!("{n} informes borrados", n = gone));
                }
            }
        });
        if let Some(message) = &self.message {
            ui.weak(message);
        }
        ui.separator();
        egui::Panel::bottom("crash_footer")
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                ui.add_space(4.0);
                ui.weak(tr(
                    "El informe no se envía a ninguna parte: se queda en tu equipo. Si lo copias \
                     para pedir ayuda, míralo antes.",
                ));
                folder_line(ui);
            });
        egui::ScrollArea::vertical()
            .id_salt("crash_text")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(RichText::new(mask::foreign(&self.text)).monospace())
                        .wrap()
                        .selectable(true),
                );
            });
    }

    /// Borra el informe que se está viendo y pasa al siguiente.
    fn delete_shown(&mut self) {
        let Some(name) = self.names.get(self.shown).cloned() else {
            return;
        };
        if crash::remove(&crash::dir(), &name) {
            self.names.remove(self.shown);
            self.message = Some(tr("Informe borrado").to_string());
        } else {
            self.message = Some(tr("No se pudo borrar el informe").to_string());
        }
        self.load();
    }
}

/// La carpeta donde están, con un botón que la abre.
fn folder_line(ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        let dir = crash::dir().display().to_string();
        ui.weak(trf!("Se guardan en {ruta}", ruta = mask::names(&dir)));
        if ui.small_button(tr("📂 Abrir la carpeta")).clicked() {
            let dir = crash::dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = crate::paths::open_with_system(&dir);
        }
    });
}

/// Su apartado de ⚙ Ajustes ➡ General.
pub(super) fn settings_section(ui: &mut egui::Ui, request: &mut SettingsRequest) {
    let count = crash::list(&crash::dir()).len();
    ui.strong(tr("Informes de fallo"));
    ui.weak(trf!(
        "Si GodRemote se cierra solo —o se le cae una tarea de fondo sin llevarse la \
         aplicación— deja un informe con lo que pasó: fecha, versión, sistema y dónde falló. No \
         se envía a ninguna parte, se guarda en tu equipo, y solo los {keep} últimos.",
        keep = crash::KEEP
    ));
    ui.horizontal_wrapped(|ui| {
        let label = match count {
            0 => tr("No hay ningún informe").to_string(),
            1 => tr("Ver el informe…").to_string(),
            n => trf!("Ver los {n} informes…", n),
        };
        if ui
            .add_enabled(count > 0, egui::Button::new(label))
            .clicked()
        {
            request.open_crashes = true;
        }
        if ui.button(tr("📂 Abrir la carpeta")).clicked() {
            request.open_folder = Some(crash::dir());
        }
    });
}
