//! Ventana del diagnóstico de conexión («🩺 Probar conexión…»): pregunta si
//! se prueba también la autenticación, enseña cada paso según llega y deja
//! copiar o exportar el informe (véase [`crate::diagnostics`]).

use egui::{Color32, RichText};
use uuid::Uuid;

use super::{App, TabKind, TreeAction};
use crate::diagnostics::{self, Diagnosis, Origins, Plan, Report, Status};
use crate::i18n::tr;
use crate::model::{Protocol, Session};
use crate::theme::{error_color, ok_color, warn_color};
use crate::trf;

/// Las ventanas de diagnóstico abiertas.
#[derive(Default)]
pub(super) struct DiagnosticsUi {
    windows: Vec<DiagnosticsWindow>,
    next_id: u64,
}

struct DiagnosticsWindow {
    id: u64,
    /// El equipo tal como está guardado (o en su ficha) y su carpeta: lo
    /// heredado se resuelve al empezar, con el árbol de ese momento.
    raw: Session,
    parent: Option<Uuid>,
    /// Resumen del destino, con lo heredado, para la cabecera.
    target: String,
    /// Tiene saltos (hace falta autenticarse en ellos para pasar).
    has_jumps: bool,
    /// El error que enseñaba la pestaña desde la que se abrió.
    error: Option<String>,
    test_auth: bool,
    /// Ocultar nombres y direcciones al copiar o exportar.
    hide: bool,
    run: Option<Diagnosis>,
    message: Option<(String, bool)>,
    open: bool,
}

impl DiagnosticsWindow {
    /// Pinta la ventana; `true` si hay que empezar (o repetir) el diagnóstico.
    fn show(&mut self, ctx: &egui::Context) -> bool {
        let mut open = true;
        let mut start = false;
        let report = self.run.as_ref().map(Diagnosis::report);
        let running = report.as_ref().is_some_and(|r| !r.finished);
        egui::Window::new(trf!(
            "Diagnóstico de conexión: {name}",
            name = crate::mask::names(&self.raw.display_name())
        ))
        .id(egui::Id::unique(("diagnostics_window", self.id)))
        .open(&mut open)
        .default_pos([270.0, 50.0])
        .default_size([720.0, 640.0])
        .resizable(true)
        .show(ctx, |ui| {
            ui.set_min_width(560.0);
            if let Some(error) = &self.error {
                ui.add(
                    egui::Label::new(
                        RichText::new(trf!(
                            "La pestaña dice: {error}",
                            error = crate::mask::message(error)
                        ))
                        .color(error_color()),
                    )
                    .wrap(),
                );
            }
            ui.weak(plain(&self.target));
            let can_test_auth = diagnostics::tests_auth(self.raw.protocol) || self.has_jumps;
            ui.horizontal_wrapped(|ui| {
                if can_test_auth {
                    ui.add_enabled_ui(!running, |ui| {
                        ui.checkbox(&mut self.test_auth, tr("Probar también la autenticación"))
                            .on_hover_text(tr(
                                "Puede pedir un segundo factor o contar como un intento fallido \
                                 en el servidor. Usa las credenciales como una conexión normal \
                                 (baúl, agente, KeePass, Bitwarden…).",
                            ));
                    });
                }
                if running {
                    if ui.button(tr("⏹ Detener")).clicked()
                        && let Some(run) = &self.run
                    {
                        run.cancel();
                    }
                    ui.spinner();
                } else {
                    let label = if report.is_some() {
                        tr("⟳ Repetir")
                    } else {
                        tr("▶ Empezar")
                    };
                    if ui.button(label).clicked() {
                        start = true;
                    }
                }
            });
            if self.has_jumps && !self.test_auth {
                ui.weak(tr(
                    "Para pasar por los saltos hay que autenticarse en ellos: sin probar la \
                     autenticación solo se llega al primero.",
                ));
            }
            ui.separator();
            // Lo que el informe sabe que es privado, para taparlo también
            // en la pantalla si el modo presentación está puesto.
            if let Some(report) = &report {
                crate::mask::learn(&report.private);
            }
            let Some(report) = &report else {
                ui.weak(tr(
                    "Se prueba la conexión con este equipo paso a paso, como al conectar, sin \
                     abrir ninguna pestaña. Solo se usan su dirección y su puerto (y los de sus \
                     saltos).",
                ));
                return;
            };
            // Abajo, fijos, la conclusión y lo que se hace con el informe;
            // los pasos ocupan el resto.
            egui::Panel::bottom(("diagnostics_footer", self.id))
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    ui.add_space(4.0);
                    if let Some((status, text)) = &report.verdict {
                        ui.colored_label(
                            status_color(ui, *status),
                            RichText::new(format!("{} {}", status.icon(), plain(text))).strong(),
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(tr("📋 Copiar"))
                            .on_hover_text(tr("Copia el informe al portapapeles"))
                            .clicked()
                        {
                            ui.ctx().copy_text(report.text(self.hide));
                            self.message = Some((tr("Copiado al portapapeles").into(), false));
                        }
                        if ui.button(tr("💾 Exportar informe…")).clicked()
                            && let Some(message) = export(report, self.hide)
                        {
                            self.message = Some(message);
                        }
                        ui.checkbox(&mut self.hide, tr("Ocultar nombres y direcciones"))
                        .on_hover_text(tr(
                            "Cambia los nombres de los equipos, las direcciones IP, los usuarios, \
                             las carpetas y las rutas personales por marcadores (equipo-1, ip-1, \
                             usuario-1…). Las contraseñas, las claves y los códigos no van nunca \
                             en el informe.",
                        ));
                    });
                    if let Some((text, is_error)) = &self.message {
                        let color = if *is_error {
                            error_color()
                        } else {
                            ui.visuals().weak_text_color()
                        };
                        ui.add(egui::Label::new(RichText::new(text).color(color)).truncate());
                    }
                });
            egui::ScrollArea::vertical()
                .id_salt("diagnostics_steps")
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| steps_ui(ui, report));
        });
        self.open = open;
        start
    }
}

/// Un texto del informe como se lee (sin las marcas de los datos
/// variables) y, con el modo presentación, con los nombres y las
/// direcciones tapados: la ventana es pantalla (véase [`crate::mask`]). Lo
/// que se copia y lo que se exporta no pasa por aquí: eso lo decide la
/// casilla «Ocultar nombres y direcciones».
fn plain(text: &str) -> String {
    crate::mask::message(text).into_owned()
}

fn status_color(ui: &egui::Ui, status: Status) -> Color32 {
    match status {
        Status::Ok => ok_color(),
        Status::Warn => warn_color(),
        Status::Fail => error_color(),
        Status::Running | Status::Skipped | Status::Info => ui.visuals().weak_text_color(),
    }
}

/// Los pasos, por tramos.
fn steps_ui(ui: &mut egui::Ui, report: &Report) {
    for (s, section) in report.sections.iter().enumerate() {
        if !section.title.is_empty() {
            ui.add_space(4.0);
            ui.strong(plain(&section.title));
        }
        for (i, step) in section.steps.iter().enumerate() {
            ui.horizontal(|ui| {
                if step.status == Status::Running {
                    ui.spinner();
                } else {
                    ui.colored_label(
                        status_color(ui, step.status),
                        RichText::new(step.status.icon()).strong(),
                    );
                }
                ui.label(plain(&step.title));
                if let Some(elapsed) = step.elapsed {
                    ui.weak(diagnostics::duration_text(elapsed));
                }
            });
            ui.indent(("diagnostics_step", s, i), |ui| {
                for line in &step.lines {
                    ui.add(egui::Label::new(plain(line)).wrap());
                }
                for text in &step.server_text {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("> {}", plain(text)))
                                .monospace()
                                .weak(),
                        )
                        .wrap(),
                    );
                }
                if let Some(meaning) = &step.meaning {
                    ui.add(
                        egui::Label::new(
                            RichText::new(trf!(
                                "Qué suele significar: {text}",
                                text = plain(meaning)
                            ))
                            .italics(),
                        )
                        .wrap(),
                    );
                }
                if let Some(advice) = &step.advice {
                    ui.add(
                        egui::Label::new(
                            RichText::new(trf!("Qué probar: {text}", text = plain(advice)))
                                .italics(),
                        )
                        .wrap(),
                    );
                }
            });
        }
    }
}

/// Pregunta dónde y guarda el informe. `None` si se cancela.
fn export(report: &Report, hide: bool) -> Option<(String, bool)> {
    let path = rfd::FileDialog::new()
        .set_title(tr("Exportar el informe del diagnóstico"))
        .set_file_name(tr("diagnostico-conexion.txt"))
        .save_file()?;
    Some(match std::fs::write(&path, report.text(hide)) {
        Ok(()) => (trf!("Guardado en {ruta}", ruta = path.display()), false),
        Err(error) => (trf!("No se pudo guardar: {error}", error), true),
    })
}

/// El protocolo de lo que muestra una pestaña, que es lo que se diagnostica:
/// el explorador de un equipo SSH es SFTP (y el de uno FTP, FTP); el
/// terminal de uno SFTP, SSH.
fn shown_protocol(kind: &TabKind, protocol: Protocol) -> Protocol {
    match kind {
        TabKind::Sftp(_) if protocol == Protocol::Ftp => Protocol::Ftp,
        TabKind::Sftp(_) => Protocol::Sftp,
        TabKind::Terminal(_) if protocol == Protocol::Sftp => Protocol::Ssh,
        _ => protocol,
    }
}

/// Entrada «🩺 Probar conexión…» del menú de un equipo del árbol.
pub(super) fn menu_entry(ui: &mut egui::Ui, session: &Session, actions: &mut Vec<TreeAction>) {
    if icon_button(ui, tr("🩺 Probar conexión…"))
        .on_hover_text(tr(
            "Recorre paso a paso la conexión con este equipo y dice dónde falla y por qué",
        ))
        .clicked()
    {
        actions.push(TreeAction::Diagnose(session.id));
        ui.close();
    }
}

/// Botón «🩺 Diagnosticar», junto al error de conexión de una pestaña.
pub(super) fn diagnose_button(ui: &mut egui::Ui) -> bool {
    icon_button(ui, tr("🩺 Diagnosticar"))
        .on_hover_text(tr("Prueba la conexión paso a paso para ver dónde falla"))
        .clicked()
}

/// Un botón con un fonendo dibujado delante del texto: el glifo 🩺 no está
/// en las fuentes de egui, así que se dibuja en su lugar.
pub(super) fn icon_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let text = label
        .strip_prefix('🩺')
        .map(str::trim_start)
        .unwrap_or(label)
        .to_string();
    let side = ui.text_style_height(&egui::TextStyle::Button);
    let icon = egui::Atom::paint(egui::Vec2::splat(side), |ui, args| {
        paint_stethoscope(ui.painter(), args.rect, args.fallback_text_color);
    });
    ui.add(egui::Button::new((icon, text)))
}

/// El fonendo: dos tubos en «U» desde los auriculares y, desde abajo, el
/// tubo que sube hasta la campana.
fn paint_stethoscope(painter: &egui::Painter, rect: egui::Rect, color: Color32) {
    use std::f32::consts::PI;
    let rect = rect.shrink(rect.width() * 0.06);
    let point = |x: f32, y: f32| rect.min + egui::vec2(x * rect.width(), y * rect.height());
    let stroke = egui::Stroke::new((rect.width() / 10.0).max(1.1), color);
    let mut tubes = vec![point(0.18, 0.08)];
    for i in 0..=10 {
        let angle = PI * i as f32 / 10.0;
        tubes.push(point(0.38 - 0.20 * angle.cos(), 0.36 + 0.24 * angle.sin()));
    }
    tubes.push(point(0.58, 0.08));
    painter.add(egui::Shape::line(tubes, stroke));
    for x in [0.18, 0.58] {
        painter.circle_filled(point(x, 0.08), stroke.width * 0.9, color);
    }
    let mut lead = vec![point(0.38, 0.60), point(0.38, 0.74)];
    for i in 0..=8 {
        let angle = PI * i as f32 / 8.0;
        lead.push(point(0.59 - 0.21 * angle.cos(), 0.74 + 0.16 * angle.sin()));
    }
    lead.push(point(0.80, 0.62));
    painter.add(egui::Shape::line(lead, stroke));
    painter.circle_stroke(point(0.80, 0.50), rect.width() * 0.12, stroke);
}

impl App {
    /// Abre el diagnóstico de un equipo. `raw` es el equipo tal como está
    /// guardado y `parent` su carpeta; `error`, el que mostraba su pestaña.
    pub(super) fn open_diagnostics(
        &mut self,
        raw: Session,
        parent: Option<Uuid>,
        error: Option<String>,
    ) {
        let resolved = self.tree.resolve(&raw, parent);
        let target = format!("{} · {}", resolved.protocol.label(), resolved.target());
        let has_jumps = !resolved.jumps.is_empty();
        // Ya hay una para ese equipo: se reutiliza (sin perder lo que tenga).
        if let Some(window) = self
            .diagnostics
            .windows
            .iter_mut()
            .find(|w| w.raw.id == raw.id && w.raw.protocol == raw.protocol)
        {
            if window.run.as_ref().is_none_or(Diagnosis::is_finished) {
                window.raw = raw;
                window.parent = parent;
                window.target = target;
                window.has_jumps = has_jumps;
            }
            if error.is_some() {
                window.error = error;
            }
            return;
        }
        self.diagnostics.next_id += 1;
        self.diagnostics.windows.push(DiagnosticsWindow {
            id: self.diagnostics.next_id,
            raw,
            parent,
            target,
            has_jumps,
            error,
            test_auth: false,
            hide: true,
            run: None,
            message: None,
            open: true,
        });
    }

    /// Diagnóstico de un equipo del árbol (menú contextual).
    pub(super) fn diagnose_tree_session(&mut self, id: Uuid) {
        if let Some(raw) = self.tree.session(id).cloned() {
            let parent = self.tree.parent_of(id);
            self.open_diagnostics(raw, parent, None);
        }
    }

    /// Diagnóstico del equipo de la pestaña activa, que muestra `error`.
    pub(super) fn diagnose_active_tab(&mut self, error: String) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let Some(mut session) = tab.session.clone() else {
            return;
        };
        session.protocol = shown_protocol(&tab.kind, session.protocol);
        match self.tree.session(session.id).cloned() {
            Some(mut raw) => {
                // Como se abrió la pestaña (con el cliente RDP externo o el
                // integrado…).
                raw.protocol = session.protocol;
                raw.rdp.embedded = session.rdp.embedded;
                raw.old_algorithms_here = session.old_algorithms_here;
                let parent = self.tree.parent_of(session.id);
                self.open_diagnostics(raw, parent, Some(error));
            }
            // Una conexión rápida, temporal o abierta desde fuera: no está en
            // el árbol. (La temporal dice de qué carpeta son sus ajustes.)
            None => {
                let folder = session.temporary_folder;
                self.open_diagnostics(session, folder, Some(error));
            }
        }
    }

    /// Lo que hace falta para diagnosticar el equipo de una ventana.
    fn diagnosis_plan(&self, window: &DiagnosticsWindow) -> Plan {
        let mut session = self.tree.resolve(&window.raw, window.parent);
        crate::credentials::fill_username(&mut session, self.vault.as_ref());
        self.tree.note_if_saved(&mut session);
        // La credencial de la que sale el secreto: la contraseña (o la
        // passphrase) o, con una clave pegada, la de la clave.
        let credential = session
            .key_credential
            .or(session.credential)
            .zip(self.vault.as_ref())
            .and_then(|(id, vault)| crate::credentials::get(vault, id))
            .map(|c| c.name);
        let creds = self.creds_for(&session);
        let (hops, route_error) = match self.tree.jump_path(&session) {
            Ok(hops) => (
                hops.into_iter()
                    .map(|hop| {
                        let creds = self.creds_for(&hop);
                        (hop, creds)
                    })
                    .collect(),
                None,
            ),
            Err(error) => (vec![], Some(error)),
        };
        let inherited = self.tree.inherited(window.parent);
        let raw = &window.raw;
        let origins = Origins {
            username: inherited
                .username
                .filter(|_| raw.username.trim().is_empty())
                .map(|(folder, _)| folder),
            auth: inherited
                .auth
                .filter(|_| raw.protocol.is_ssh() && raw.inherit_auth)
                .map(|(folder, ..)| folder),
            jumps: inherited
                .jumps
                .filter(|_| raw.inherit_jumps)
                .map(|(folder, _)| folder),
        };
        let embedded_rdp = session.rdp.embedded && self.embedded_rdp_enabled();
        let mut plan = Plan::new(session, creds);
        plan.hops = hops;
        plan.route_error = route_error;
        plan.test_auth = window.test_auth;
        plan.origins = origins;
        plan.embedded_rdp = embedded_rdp;
        plan.credential = credential;
        plan
    }

    /// Pinta las ventanas de diagnóstico y guarda los secretos validados.
    pub(super) fn diagnostics_ui(&mut self, ctx: &egui::Context) {
        let mut windows = std::mem::take(&mut self.diagnostics.windows);
        let mut secrets = vec![];
        for window in &mut windows {
            if let Some(run) = &window.run {
                secrets.append(&mut run.take_secrets());
            }
            if window.show(ctx) {
                let plan = self.diagnosis_plan(window);
                window.message = None;
                window.run = Some(diagnostics::start(
                    self.rt.handle(),
                    plan,
                    self.prompter.clone(),
                ));
            }
        }
        // Cerrar la ventana detiene lo que tuviera en marcha.
        windows.retain(|w| w.open);
        windows.append(&mut self.diagnostics.windows);
        self.diagnostics.windows = windows;
        // Solo los de equipos que siguen en el árbol.
        secrets.retain(|(key, _)| {
            key.split('/')
                .next()
                .and_then(|id| Uuid::parse_str(id).ok())
                .is_some_and(|id| self.tree.find(id).is_some())
        });
        self.store_secrets(secrets);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sftp::SftpClient;

    /// Una pestaña del explorador de ficheros (sin conexión detrás).
    fn explorer() -> TabKind {
        let (cmd, _) = tokio::sync::mpsc::unbounded_channel();
        let (_, events) = std::sync::mpsc::channel();
        TabKind::Sftp(Box::new(super::super::SftpView::new(SftpClient {
            cmd,
            events,
            algorithms: Default::default(),
        })))
    }

    #[test]
    fn a_tab_is_diagnosed_with_the_protocol_it_shows() {
        // El explorador de un equipo FTP que no conectó se diagnostica por
        // FTP, no por SSH ni por SFTP.
        assert_eq!(shown_protocol(&explorer(), Protocol::Ftp), Protocol::Ftp);
        // El de un equipo SSH (o SFTP) es SFTP.
        assert_eq!(shown_protocol(&explorer(), Protocol::Ssh), Protocol::Sftp);
        assert_eq!(shown_protocol(&explorer(), Protocol::Sftp), Protocol::Sftp);
    }
}
