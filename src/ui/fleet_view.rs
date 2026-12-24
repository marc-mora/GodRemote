//! Ventana para ejecutar una orden en todos los equipos SSH de una carpeta
//! y ver, de cada uno, lo que contesta.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::fleet::{FleetRun, HostState};
use crate::fleet_groups::{self, Diff, DiffLine, Group, GroupKind, Op};
use crate::i18n::{decimal, tr};
use crate::macros::MacroStore;
use crate::mask;
use crate::model::Tree;
use crate::tags::Found;
use crate::theme::{error_color, ok_color, warn_color};
use crate::trf;
use crate::ui::number::Number;
use crate::ui::{notes_view, tree_look_view};

/// Lo que la ventana pide a la aplicación.
pub enum FleetRequest {
    None,
    /// Lanzar la orden en estos equipos.
    Start {
        sessions: Vec<Uuid>,
        command: String,
        parallel: usize,
        timeout_secs: u64,
    },
}

pub struct FleetWindow {
    /// Carpeta cuyos equipos se listan; `None` son todos.
    folder: Option<Uuid>,
    /// Vista guardada cuyos equipos se listan, en lugar de una carpeta.
    view: Option<crate::views::View>,
    /// Equipos desmarcados de la lista.
    skipped: BTreeSet<Uuid>,
    command: String,
    parallel: usize,
    timeout_secs: u64,
    pub run: Option<FleetRun>,
    /// Equipo cuya salida se está viendo.
    shown: Option<Uuid>,
    /// Se ha pulsado «Ejecutar» y falta el «sí».
    confirming: bool,
    message: Option<(String, bool)>,
    /// Enseñar una vez cada salida distinta, con los equipos que la dan.
    grouped: bool,
    /// Los grupos ya calculados, y para qué estado de la ejecución.
    groups: Option<GroupCache>,
    /// Del grupo elegido, la salida entera en vez de sus diferencias.
    whole_output: bool,
}

/// Los grupos se calculan cuando cambia algo, no en cada fotograma.
struct GroupCache {
    revision: u64,
    at: Instant,
    groups: Vec<Group>,
}

/// Mientras siguen llegando salidas, cada cuánto se reagrupa como mucho.
const REGROUP_EVERY: Duration = Duration::from_millis(400);

impl FleetWindow {
    pub fn new(folder: Option<Uuid>) -> Self {
        Self {
            folder,
            view: None,
            skipped: BTreeSet::new(),
            command: String::new(),
            parallel: 4,
            timeout_secs: 60,
            run: None,
            shown: None,
            confirming: false,
            message: None,
            grouped: false,
            groups: None,
            whole_output: false,
        }
    }

    /// Para los equipos que cumplen una vista guardada, estén donde estén.
    pub fn for_view(view: crate::views::View) -> Self {
        Self {
            view: Some(view),
            ..Self::new(None)
        }
    }

    /// Pone al día los grupos, si se están enseñando.
    fn regroup(&mut self, ctx: &egui::Context) {
        let Some(run) = self.run.as_ref().filter(|_| self.grouped) else {
            self.groups = None;
            return;
        };
        if let Some(cache) = &self.groups {
            if cache.revision == run.revision {
                return;
            }
            // Con salidas largas llegando a trozos, agrupar a cada trozo
            // sería trabajar de más.
            let waited = cache.at.elapsed();
            if !run.is_finished() && waited < REGROUP_EVERY {
                ctx.request_repaint_after(REGROUP_EVERY - waited);
                return;
            }
        }
        self.groups = Some(GroupCache {
            revision: run.revision,
            at: Instant::now(),
            groups: fleet_groups::group(&run.answers()),
        });
    }

    /// Los equipos que cumplen la vista, si es para una.
    fn in_view(&self, ctx: &egui::Context, tree: &Tree) -> Option<Arc<Found>> {
        let view = self.view.as_ref()?;
        let found = tree_look_view::of_view(ctx, view);
        Some(found.unwrap_or_else(|| Arc::new(view.found(tree))))
    }

    /// Devuelve si la ventana sigue abierta y lo que haya que hacer.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        tree: &Tree,
        macros: &MacroStore,
    ) -> (bool, FleetRequest) {
        let mut open = true;
        let mut request = FleetRequest::None;
        // Los equipos SSH de la carpeta elegida (con sus subcarpetas) o de la
        // vista.
        let in_view = self.in_view(ctx, tree);
        let hosts = crate::views::ssh_hosts_among(tree, self.folder, in_view.as_deref());
        let running = self.run.as_ref().is_some_and(|run| !run.is_finished());
        self.regroup(ctx);
        egui::Window::new(tr("Ejecutar en varios equipos"))
            .id(egui::Id::unique("fleet_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([230.0, 60.0])
            .show(ctx, |ui| {
                ui.set_width(860.0);
                ui.horizontal(|ui| {
                    ui.label(tr("Equipos de"));
                    let folders = tree.folder_paths();
                    let current = match (&self.view, self.folder) {
                        (Some(view), _) => {
                            trf!("la vista «{name}»", name = mask::view(view.title()))
                        }
                        (None, None) => tr("todas las carpetas").to_string(),
                        (None, Some(id)) => folders
                            .iter()
                            .find(|(fid, _)| *fid == id)
                            .map(|(_, path)| mask::names(path).into_owned())
                            .unwrap_or_else(|| tr("(carpeta eliminada)").into()),
                    };
                    ui.add_enabled_ui(!running, |ui| {
                        egui::ComboBox::from_id_salt("fleet_folder")
                            .selected_text(current)
                            .width(300.0)
                            .show_ui(ui, |ui| {
                                // Elegir una carpeta deja la vista.
                                let mut picked = self.view.is_none().then_some(self.folder);
                                ui.selectable_value(
                                    &mut picked,
                                    Some(None),
                                    tr("todas las carpetas"),
                                );
                                for (id, path) in &folders {
                                    ui.selectable_value(
                                        &mut picked,
                                        Some(Some(*id)),
                                        mask::names(path),
                                    );
                                }
                                if let Some(folder) = picked
                                    && (self.view.is_some() || folder != self.folder)
                                {
                                    self.folder = folder;
                                    self.view = None;
                                }
                            });
                    });
                    ui.separator();
                    ui.label(tr("A la vez"));
                    ui.add_enabled(!running, Number::new(&mut self.parallel).range(1..=32));
                    ui.label(tr("Tiempo máximo"));
                    ui.add_enabled(
                        !running,
                        Number::new(&mut self.timeout_secs)
                            .range(2..=3600)
                            .suffix(" s"),
                    )
                    .on_hover_text(tr("Lo que cada equipo puede tardar en conectar y terminar"));
                });
                ui.separator();
                ui.allocate_ui_with_layout(
                    egui::vec2(860.0, 430.0),
                    egui::Layout::left_to_right(egui::Align::TOP),
                    |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(300.0);
                            self.host_list(ui, &hosts, in_view.as_deref(), running);
                        });
                        ui.separator();
                        ui.vertical(|ui| {
                            ui.set_width(540.0);
                            request = self.command_panel(ui, &hosts, macros, running);
                            ui.separator();
                            self.output_panel(ui);
                        });
                    },
                );
            });
        (open, request)
    }

    fn host_list(
        &mut self,
        ui: &mut egui::Ui,
        hosts: &[(Uuid, String)],
        in_view: Option<&Found>,
        running: bool,
    ) {
        ui.horizontal(|ui| {
            ui.strong(match &self.run {
                Some(run) => trf!("Resultado ({n})", n = run.hosts.len()),
                None => trf!("Equipos SSH ({n})", n = hosts.len()),
            });
            if self.run.is_none() {
                if ui.small_button(tr("Todos")).clicked() {
                    self.skipped.clear();
                }
                if ui.small_button(tr("Ninguno")).clicked() {
                    self.skipped = hosts.iter().map(|(id, _)| *id).collect();
                }
            } else if !running && ui.small_button(tr("Elegir de nuevo")).clicked() {
                self.run = None;
                self.shown = None;
            }
        });
        let mut list_height = 400.0;
        if self.run.is_some() {
            let top = ui.cursor().top();
            ui.checkbox(&mut self.grouped, tr("Agrupar las salidas iguales"))
                .on_hover_text(tr(
                    "Enseña una vez cada salida distinta, con los equipos que la han dado, y \
                     en qué líneas se apartan los demás de la mayoritaria. Al comparar no \
                     cuentan los espacios al final de línea ni las líneas vacías finales",
                ));
            list_height -= ui.cursor().top() - top;
        }
        egui::ScrollArea::vertical()
            .id_salt("fleet_hosts")
            .max_height(list_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if hosts.is_empty() {
                    ui.weak(if self.view.is_some() {
                        tr("Ningún equipo SSH cumple esta vista.")
                    } else {
                        tr("No hay equipos SSH en esta carpeta.")
                    });
                }
                match (&self.run, &self.groups) {
                    // Agrupados: cada salida distinta, una vez.
                    (Some(run), Some(cache)) => {
                        let chosen = chosen_group(&cache.groups, run, self.shown);
                        for (index, group) in cache.groups.iter().enumerate() {
                            let names: Vec<&str> = group
                                .members
                                .iter()
                                .map(|member| run.hosts[*member].name.as_str())
                                .collect();
                            let all = mask::names(&names.join(", ")).into_owned();
                            ui.horizontal(|ui| {
                                super::status_dot(ui, group_color(ui, &group.kind));
                                let mut title = mask::message(&group.title()).into_owned();
                                if group.reference && cache.groups.len() > 1 {
                                    title = trf!("{title} (mayoritario)", title);
                                }
                                let label = ui
                                    .add(
                                        egui::Button::selectable(chosen == Some(index), title)
                                            .truncate(),
                                    )
                                    .on_hover_text(format!(
                                        "{}\n{all}",
                                        mask::message(&group.title())
                                    ));
                                if label.clicked() {
                                    self.shown = Some(run.hosts[group.sample()].id);
                                    self.whole_output = false;
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.add_space(18.0);
                                ui.add(
                                    egui::Label::new(egui::RichText::new(&all).weak()).truncate(),
                                )
                                .on_hover_text(&all);
                            });
                        }
                    }
                    // Con una ejecución hecha (o en curso): su estado.
                    (Some(run), None) => {
                        for host in &run.hosts {
                            ui.horizontal(|ui| {
                                let (color, text) = match &host.state {
                                    HostState::Waiting => {
                                        (ui.visuals().weak_text_color(), tr("en cola").to_string())
                                    }
                                    HostState::Connecting(_) => {
                                        (warn_color(), tr("conectando").to_string())
                                    }
                                    HostState::Running => {
                                        (warn_color(), tr("en marcha").to_string())
                                    }
                                    HostState::Done(Some(0)) => {
                                        (ok_color(), tr("bien").to_string())
                                    }
                                    HostState::Done(Some(code)) => {
                                        (error_color(), trf!("código {code}", code))
                                    }
                                    HostState::Done(None) => {
                                        (ok_color(), tr("terminado").to_string())
                                    }
                                    HostState::Failed(_) => {
                                        (error_color(), tr("error").to_string())
                                    }
                                    HostState::Cancelled => (
                                        ui.visuals().weak_text_color(),
                                        tr("cancelado").to_string(),
                                    ),
                                };
                                super::status_dot(ui, color);
                                let label = ui
                                    .selectable_label(
                                        self.shown == Some(host.id),
                                        mask::names(&host.name),
                                    )
                                    .on_hover_text(match &host.state {
                                        HostState::Failed(error) => mask::message(error),
                                        HostState::Connecting(step) => mask::message(step),
                                        _ => text.as_str().into(),
                                    });
                                if label.clicked() {
                                    self.shown = Some(host.id);
                                }
                                ui.weak(format!(
                                    "{text} · {} s",
                                    decimal(host.elapsed.as_secs_f64(), 1)
                                ));
                            });
                        }
                    }
                    // Antes de ejecutar: en cuáles se va a lanzar.
                    (None, _) => {
                        for (id, path) in hosts {
                            let mut included = !self.skipped.contains(id);
                            let mut label = egui::Atoms::new(mask::names(path));
                            // (Está en la vista solo por sus notas: que se
                            // sepa antes de lanzarle nada.)
                            if in_view.is_some_and(|found| found.only_in_notes(*id)) {
                                label.push_right(notes_view::found_here());
                            }
                            if ui.checkbox(&mut included, label).changed() {
                                if included {
                                    self.skipped.remove(id);
                                } else {
                                    self.skipped.insert(*id);
                                }
                            }
                        }
                    }
                }
            });
    }

    fn command_panel(
        &mut self,
        ui: &mut egui::Ui,
        hosts: &[(Uuid, String)],
        macros: &MacroStore,
        running: bool,
    ) -> FleetRequest {
        let mut request = FleetRequest::None;
        ui.horizontal(|ui| {
            ui.strong(tr("Orden"));
            ui.add_enabled_ui(!running && !macros.macros.is_empty(), |ui| {
                ui.menu_button(tr("Usar un snippet"), |ui| {
                    for snippet in &macros.macros {
                        if ui.button(mask::names(&snippet.name)).clicked() {
                            self.command = snippet.text.trim_end().to_string();
                            ui.close();
                        }
                    }
                });
            });
        });
        ui.add_enabled(
            !running,
            egui::TextEdit::multiline(&mut self.command)
                .font(egui::TextStyle::Monospace)
                .desired_rows(4)
                .desired_width(f32::INFINITY)
                .hint_text(tr("por ejemplo: uptime; df -h /")),
        );
        ui.weak(tr(
            "Se ejecuta sin terminal, como «ssh equipo 'orden'»: no sirve para órdenes que \
             preguntan algo. Admite las variables de los snippets ({{host}}, {{usuario}}, \
             {{nombre}}, {{fecha}}…), que se sustituyen en cada equipo.",
        ));
        let chosen: Vec<Uuid> = hosts
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| !self.skipped.contains(id))
            .collect();
        ui.horizontal(|ui| {
            if running {
                if ui.button(tr("⏹ Cancelar")).clicked()
                    && let Some(run) = &self.run
                {
                    run.cancel();
                }
            } else if self.confirming {
                ui.colored_label(
                    warn_color(),
                    trf!("Se ejecutará en {n} equipos. ¿Seguro?", n = chosen.len()),
                );
                if ui.button(tr("Sí, ejecutar")).clicked() {
                    self.confirming = false;
                    request = self.start(&chosen);
                }
                if ui.button(tr("No")).clicked() {
                    self.confirming = false;
                }
            } else {
                let ready = !chosen.is_empty() && !self.command.trim().is_empty();
                let label = match chosen.len() {
                    1 => tr("▶ Ejecutar en 1 equipo").to_string(),
                    n => trf!("▶ Ejecutar en {n} equipos", n),
                };
                if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                    // Con varios equipos, una pregunta más: es fácil
                    // lanzar algo donde no se quería.
                    if chosen.len() > 1 {
                        self.confirming = true;
                    } else {
                        request = self.start(&chosen);
                    }
                }
            }
            if let Some(run) = &self.run {
                let (ok, failed, pending) = run.summary();
                ui.colored_label(ok_color(), trf!("{ok} bien", ok));
                if failed > 0 {
                    ui.colored_label(error_color(), trf!("{failed} con error", failed));
                }
                if pending > 0 {
                    ui.colored_label(warn_color(), trf!("{pending} sin terminar", pending));
                }
            }
        });
        if let Some((message, is_error)) = &self.message {
            let color = if *is_error { error_color() } else { ok_color() };
            ui.colored_label(color, mask::message(message));
        }
        request
    }

    fn start(&mut self, chosen: &[Uuid]) -> FleetRequest {
        self.message = None;
        self.shown = None;
        FleetRequest::Start {
            sessions: chosen.to_vec(),
            command: self.command.trim().to_string(),
            parallel: self.parallel,
            timeout_secs: self.timeout_secs,
        }
    }

    fn output_panel(&mut self, ui: &mut egui::Ui) {
        let Some(run) = &self.run else {
            ui.weak(tr("Aquí aparecerá lo que conteste cada equipo."));
            return;
        };
        if let Some(cache) = &self.groups {
            let saved = grouped_output(ui, run, &cache.groups, self.shown, &mut self.whole_output);
            if saved.is_some() {
                self.message = saved;
            }
            return;
        }
        // Sin elegir ninguno se enseña el primero que tenga algo que decir.
        let shown = self
            .shown
            .and_then(|id| run.hosts.iter().find(|h| h.id == id))
            .or_else(|| run.hosts.iter().find(|h| !h.output.is_empty()))
            .or(run.hosts.first());
        let Some(host) = shown else {
            return;
        };
        let mut save = false;
        ui.horizontal(|ui| {
            ui.strong(mask::names(&host.name));
            if ui.button(tr("Copiar su salida")).clicked() {
                ui.ctx().copy_text(host.output.clone());
            }
            if ui
                .button(tr("Copiar todo"))
                .on_hover_text(tr(
                    "La salida de todos los equipos, con una cabecera por equipo",
                ))
                .clicked()
            {
                ui.ctx().copy_text(run.report());
            }
            if ui.button(tr("Guardar todo…")).clicked() {
                save = true;
            }
        });
        if let HostState::Failed(error) = &host.state {
            ui.colored_label(error_color(), mask::message(error));
        }
        egui::ScrollArea::both()
            .id_salt("fleet_output")
            .max_height(210.0)
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(&host.output).monospace())
                        .wrap_mode(egui::TextWrapMode::Extend),
                );
                if host.truncated {
                    ui.colored_label(warn_color(), tr("[salida recortada: era demasiado larga]"));
                }
            });
        if save {
            let saved = save_report(run.report());
            if saved.is_some() {
                self.message = saved;
            }
        }
    }
}

/// Pregunta dónde y guarda el informe. Devuelve el mensaje para la ventana;
/// `None` si se cancela.
fn save_report(report: String) -> Option<(String, bool)> {
    let path = rfd::FileDialog::new()
        .set_title(tr("Guardar la salida de todos los equipos"))
        .set_file_name(tr("salida-equipos.txt"))
        .save_file()?;
    Some(match std::fs::write(&path, report) {
        Ok(()) => (trf!("Guardado en {ruta}", ruta = path.display()), false),
        Err(error) => (trf!("No se pudo guardar: {error}", error), true),
    })
}

/// El grupo que se está viendo: el del equipo elegido o, sin elegir, el
/// primero (el más numeroso).
fn chosen_group(groups: &[Group], run: &FleetRun, shown: Option<Uuid>) -> Option<usize> {
    shown
        .and_then(|id| run.hosts.iter().position(|host| host.id == id))
        .and_then(|host| groups.iter().position(|g| g.members.contains(&host)))
        .or(if groups.is_empty() { None } else { Some(0) })
}

fn group_color(ui: &egui::Ui, kind: &GroupKind) -> egui::Color32 {
    match kind {
        GroupKind::Output {
            code: None | Some(0),
            ..
        } => ok_color(),
        GroupKind::Output { .. } | GroupKind::Failed(_) => error_color(),
        GroupKind::Cancelled => ui.visuals().weak_text_color(),
        GroupKind::Pending => warn_color(),
    }
}

/// La salida del grupo elegido: entera en el mayoritario y, en los demás,
/// en qué se apartan de él. Devuelve el mensaje de haber guardado, si se
/// guarda.
fn grouped_output(
    ui: &mut egui::Ui,
    run: &FleetRun,
    groups: &[Group],
    shown: Option<Uuid>,
    whole_output: &mut bool,
) -> Option<(String, bool)> {
    let group = &groups[chosen_group(groups, run, shown)?];
    let host = &run.hosts[group.sample()];
    let mut saved = None;
    // (Lo que ocupe de más la cabecera se le quita a la salida, para que la
    // ventana mida lo mismo agrupada que sin agrupar.)
    let top = ui.cursor().top();
    ui.horizontal(|ui| {
        ui.strong(match group.members.len() {
            1 => mask::names(&host.name).into_owned(),
            n => trf!("{n} equipos", n),
        });
        if ui.button(tr("Copiar su salida")).clicked() {
            ui.ctx().copy_text(host.output.clone());
        }
        if ui
            .button(tr("Copiar todo"))
            .on_hover_text(tr(
                "El informe agrupado: cada salida distinta una vez, con sus equipos y sus \
                 diferencias",
            ))
            .clicked()
        {
            ui.ctx().copy_text(run.grouped_report());
        }
        if ui
            .button(tr("Guardar todo…"))
            .on_hover_text(tr("Guarda el informe agrupado en un fichero de texto"))
            .clicked()
        {
            saved = save_report(run.grouped_report());
        }
    });
    let row = ui.cursor().top() - top;
    let names: Vec<&str> = group
        .members
        .iter()
        .map(|member| run.hosts[*member].name.as_str())
        .collect();
    let names = mask::names(&names.join(", ")).into_owned();
    ui.add(
        egui::Label::new(trf!(
            "{estado} · {equipos}",
            estado = mask::message(&group.kind.label()),
            equipos = names
        ))
        .truncate(),
    )
    .on_hover_text(&names);
    let lines = match &group.diff {
        Some(diff) => {
            ui.horizontal(|ui| {
                let color = match diff {
                    Diff::TooBig => warn_color(),
                    Diff::Lines { .. } => ui.visuals().text_color(),
                };
                ui.colored_label(color, sentence(&fleet_groups::diff_summary(diff)));
                if matches!(diff, Diff::Lines { .. }) {
                    ui.checkbox(whole_output, tr("Ver la salida entera"));
                }
            });
            match diff {
                Diff::Lines { lines, .. } if !*whole_output => Some(lines),
                // Demasiado grande para compararla: se enseña entera.
                _ => None,
            }
        }
        None => None,
    };
    let height = (210.0 + row - (ui.cursor().top() - top)).max(60.0);
    let area = egui::ScrollArea::both()
        .id_salt(("fleet_group_output", lines.is_some()))
        .max_height(height)
        .auto_shrink([false, false]);
    match lines {
        Some(lines) => {
            let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
            area.show_rows(ui, row_height, lines.len(), |ui, range| {
                let weak = ui.visuals().weak_text_color();
                let normal = ui.visuals().text_color();
                for line in &lines[range] {
                    let (text, color) = match line {
                        DiffLine::Line(Op::Same, text) => (format!("  {text}"), normal),
                        DiffLine::Line(Op::Added, text) => (format!("+ {text}"), ok_color()),
                        DiffLine::Line(Op::Removed, text) => (format!("- {text}"), error_color()),
                        DiffLine::Gap(n) => (trf!("  … {n} línea(s) iguales", n), weak),
                    };
                    ui.add(
                        egui::Label::new(egui::RichText::new(text).monospace().color(color))
                            .wrap_mode(egui::TextWrapMode::Extend),
                    );
                }
            });
        }
        None => {
            area.show(ui, |ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(&host.output).monospace())
                        .wrap_mode(egui::TextWrapMode::Extend),
                );
                if host.truncated {
                    ui.colored_label(warn_color(), tr("[salida recortada: era demasiado larga]"));
                }
            });
        }
    }
    saved
}

/// Con la primera letra en mayúscula, para empezar una línea con una frase
/// que también se usa a mitad de otra.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::host_combo::tests::{Screen, note, sample};

    /// Antes de lanzar nada en los equipos de una vista, se ve cuáles están
    /// en ella solo porque su nota dice lo que busca.
    #[test]
    fn the_hosts_of_a_view_say_if_they_are_there_only_by_their_notes() {
        crate::mask::plain_mode(|| {
            let mut tree = sample();
            note(&mut tree, "bastión", "Por aquí se entra a Acme");
            let view = crate::views::View::new("Acme", "acme");
            let state = (FleetWindow::for_view(view), tree, true);
            let mut screen = Screen::new(state, |(window, tree, publish), ui| {
                if *publish {
                    tree_look_view::publish(ui.ctx(), tree, false);
                }
                window.show(ui.ctx(), tree, &MacroStore::default());
            });
            assert!(screen.sees("Equipos SSH (3)"));
            for path in ["Clientes / Acme / tienda", "Clientes / Acme / mostrador"] {
                assert!(screen.sees(path), "{path}");
            }
            let marks = |screen: &Screen<_>| {
                let texts = Screen::texts(screen);
                texts.iter().filter(|t| **t == "en las notas").count()
            };
            assert_eq!(marks(&screen), 1);
            let mark = screen.rect_of("en las notas").center().y;
            assert!(screen.rect_of("bastión").y_range().contains(mark));

            // Los de una carpeta están porque sí: no hay nada que explicar.
            screen.state.0 = FleetWindow::new(None);
            screen.settle();
            assert!(screen.sees("Equipos SSH (4)"));
            assert_eq!(marks(&screen), 0);
        });
    }

    /// Si no hay un árbol ya buscado, se busca: nunca se lanza en unos
    /// equipos que no son.
    #[test]
    fn without_a_published_tree_the_view_is_searched_anyway() {
        let tree = sample();
        let view = crate::views::View::new("Acme", "#web");
        let ctx = egui::Context::default();
        let found = FleetWindow::for_view(view).in_view(&ctx, &tree).unwrap();
        assert_eq!(found.len(), 2);
        assert!(FleetWindow::new(None).in_view(&ctx, &tree).is_none());
    }

    /// Una vista de la 0.15 no lanza la orden en más equipos que allí, haya o
    /// no un árbol ya buscado.
    #[test]
    fn a_view_from_0_15_runs_where_it_used_to() {
        let tree = sample();
        let new = crate::views::View::new("Usuario", "despliegue");
        let old = crate::views::View {
            wide: false,
            ..new.clone()
        };
        let ctx = egui::Context::default();
        for published in [false, true] {
            if published {
                tree_look_view::publish(&ctx, &tree, false);
            }
            // Es el usuario que da la carpeta de «tienda».
            let hosts = |view: &crate::views::View| {
                let window = FleetWindow::for_view(view.clone());
                window.in_view(&ctx, &tree).unwrap().len()
            };
            assert_eq!((hosts(&old), hosts(&new)), (0, 1), "{published}");
        }
    }
}
