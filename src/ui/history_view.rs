//! Ventana del historial de órdenes: las que se han ejecutado en cada
//! equipo, con buscador, para volver a enviarlas o copiarlas.

use std::collections::BTreeMap;

use uuid::Uuid;

use crate::cmd_history::{
    HistorySettings, HistoryStore, LOCAL_KEY, MAX_PER_HOST, MIN_PER_HOST, ago,
};
use crate::i18n::tr;
use crate::mask;
use crate::model::Tree;
use crate::theme::warn_color;
use crate::trf;
use crate::ui::host_combo::{self, Choice, HostCombo};
use crate::ui::number::Number;
use crate::ui::term_tools::LOCAL_NAME;

/// Lo que la ventana pide a la aplicación.
pub enum HistoryRequest {
    None,
    /// Escribir la orden en el terminal activo, sin ejecutarla.
    Type(String),
    /// Escribirla y pulsar Intro.
    Run(String),
}

pub struct HistoryWindow {
    /// Clave del equipo cuyo historial se muestra.
    host: String,
    query: String,
    /// Posición elegida en la lista (tras filtrar).
    selected: usize,
    /// El buscador ya tiene el foco.
    focused: bool,
    /// Hay que desplazar la lista hasta la elegida.
    reveal: bool,
    /// Se ha pedido borrarlo todo y falta el «sí».
    confirming_clear: bool,
}

/// De dónde salen los equipos que se pueden elegir: los que tienen historial
/// (también los que ya no están en el árbol) y el de la pestaña activa, que
/// puede no tenerlo todavía.
pub struct Hosts<'a> {
    pub tree: &'a Tree,
    pub active: Option<&'a str>,
}

impl Hosts<'_> {
    /// El nombre de un equipo, el que tiene ahora en el árbol, para leer
    /// cuál está elegido (tapado, con el modo presentación).
    fn name(&self, store: &HistoryStore, key: &str) -> String {
        let stored = store.host(key).map(|host| host.name.as_str());
        let name = if stored.is_none() && self.active != Some(key) {
            tr("(sin historial)").to_string()
        } else if key == LOCAL_KEY {
            tr(LOCAL_NAME).to_string()
        } else {
            Uuid::parse_str(key)
                .ok()
                .and_then(|id| host_combo::path(self.tree, id))
                .unwrap_or_else(|| deleted(stored.unwrap_or_default()))
        };
        mask::names(&name).into_owned()
    }

    /// Los que se ofrecen: los terminales locales, los del árbol en su orden
    /// y, al final, los que ya no están.
    fn choices(&self, store: &HistoryStore) -> Vec<Choice<String>> {
        let mut left: BTreeMap<&str, &str> = store.hosts().collect();
        if let Some(active) = self.active {
            left.entry(active).or_default();
        }
        let mut out = vec![];
        if left.remove(LOCAL_KEY).is_some() {
            out.push(Choice::named(LOCAL_KEY.to_string(), tr(LOCAL_NAME)));
        }
        for host in host_combo::hosts(self.tree, |s| left.contains_key(s.id.to_string().as_str())) {
            let host = host.map(|id| id.to_string());
            left.remove(host.key().as_str());
            out.push(host);
        }
        let mut gone: Vec<(&str, String)> = left
            .iter()
            .map(|(key, name)| (*key, deleted(name)))
            .collect();
        gone.sort_by_key(|(_, name)| name.to_lowercase());
        out.extend(
            gone.iter()
                .map(|(key, name)| Choice::named(key.to_string(), name)),
        );
        out
    }
}

/// Un equipo con historial que ya no está en el árbol.
fn deleted(stored: &str) -> String {
    trf!("{stored} (eliminado)", stored)
}

impl HistoryWindow {
    pub fn new(host: String) -> Self {
        Self {
            host,
            query: String::new(),
            selected: 0,
            focused: false,
            reveal: false,
            confirming_clear: false,
        }
    }

    /// Muestra otro equipo.
    pub fn set_host(&mut self, host: String) {
        if host != self.host {
            self.host = host;
            self.selected = 0;
            self.reveal = true;
        }
        self.focused = false;
    }

    /// Dibuja la ventana.
    ///
    /// `hosts` dice qué equipos se pueden elegir y `target`, el título del
    /// terminal conectado que recibiría una orden.
    /// Devuelve si sigue abierta, si han cambiado los ajustes y qué hacer.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        store: &mut HistoryStore,
        settings: &mut HistorySettings,
        hosts: &Hosts<'_>,
        target: Option<&str>,
    ) -> (bool, bool, HistoryRequest) {
        let mut open = true;
        let mut close = false;
        let mut request = HistoryRequest::None;
        let before = settings.clone();
        egui::Window::new(tr("Historial de órdenes"))
            .id(egui::Id::unique("history_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([300.0, 70.0])
            .show(ctx, |ui| {
                ui.set_width(700.0);
                self.host_row(ui, store, settings, hosts);
                request = self.list(ui, store, target, &mut close);
                ui.separator();
                self.footer(ui, store, settings);
            });
        (open && !close, *settings != before, request)
    }

    fn host_row(
        &mut self,
        ui: &mut egui::Ui,
        store: &HistoryStore,
        settings: &mut HistorySettings,
        hosts: &Hosts<'_>,
    ) {
        ui.horizontal(|ui| {
            ui.label(tr("Equipo"));
            let text = hosts.name(store, &self.host);
            let picked = HostCombo::new("history_host", 300.0, text)
                .current(Some(&self.host))
                .show(ui, || hosts.choices(store));
            if let Some(key) = picked {
                self.set_host(key);
            }
            // Por equipo: dejar de recordar las de este.
            let mut remembered = !settings.is_excluded(&self.host);
            if ui
                .add_enabled(
                    settings.enabled,
                    egui::Checkbox::new(&mut remembered, tr("Recordar las órdenes de este equipo")),
                )
                .on_hover_text(tr(
                    "Desmarcado, lo que ejecutes en este equipo no se anota (lo ya anotado \
                     sigue ahí hasta que lo borres)",
                ))
                .changed()
            {
                settings.set_excluded(&self.host, !remembered);
            }
        });
    }

    fn list(
        &mut self,
        ui: &mut egui::Ui,
        store: &mut HistoryStore,
        target: Option<&str>,
        close: &mut bool,
    ) -> HistoryRequest {
        let mut request = HistoryRequest::None;
        let total = store.entries(&self.host).len();
        let found: Vec<(String, u32, i64)> = store
            .search(&self.host, &self.query)
            .into_iter()
            .map(|e| (e.command.clone(), e.count, e.last))
            .collect();
        if self.selected >= found.len() {
            self.selected = found.len().saturating_sub(1);
        }
        let mut remove = None;
        ui.horizontal(|ui| {
            ui.label("🔍");
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .desired_width(470.0)
                    .hint_text(tr("Buscar entre sus órdenes…")),
            );
            if !self.focused {
                edit.request_focus();
                self.focused = true;
            }
            if edit.changed() {
                self.selected = 0;
                self.reveal = true;
            }
            // Con el foco en el buscador, las flechas recorren la lista e
            // Intro escribe la orden elegida (con Mayús, además la ejecuta).
            if edit.has_focus() || edit.lost_focus() {
                let (down, up, enter, shift, escape) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::ArrowDown),
                        i.key_pressed(egui::Key::ArrowUp),
                        i.key_pressed(egui::Key::Enter),
                        i.modifiers.shift,
                        i.key_pressed(egui::Key::Escape),
                    )
                });
                if down && self.selected + 1 < found.len() {
                    self.selected += 1;
                    self.reveal = true;
                }
                if up && self.selected > 0 {
                    self.selected -= 1;
                    self.reveal = true;
                }
                if enter && let Some((command, ..)) = found.get(self.selected) {
                    request = if shift {
                        HistoryRequest::Run(command.clone())
                    } else {
                        HistoryRequest::Type(command.clone())
                    };
                }
                if escape {
                    *close = true;
                }
            }
            ui.weak(match (found.len(), total) {
                (_, 0) => tr("sin órdenes").to_string(),
                (1, 1) => tr("1 orden").to_string(),
                (shown, total) if shown == total => trf!("{total} órdenes", total),
                (shown, total) => trf!("{shown} de {total}", shown, total),
            });
        });
        let now = chrono::Utc::now().timestamp();
        egui::ScrollArea::vertical()
            .id_salt("history_list")
            .max_height(320.0)
            .min_scrolled_height(320.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if total == 0 {
                    ui.add_space(8.0);
                    ui.weak(tr("Aún no se ha anotado ninguna orden de este equipo."));
                } else if found.is_empty() {
                    ui.add_space(8.0);
                    ui.weak(tr("Nada coincide con lo buscado."));
                }
                for (row, (command, count, last)) in found.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("🗑")
                                .on_hover_text(tr("Borrar esta orden del historial"))
                                .clicked()
                            {
                                remove = Some(command.clone());
                            }
                            let times = match count {
                                0 | 1 => String::new(),
                                n => format!("×{n} · "),
                            };
                            ui.weak(format!("{times}{}", ago(*last, now)));
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    let label = ui
                                        .add(
                                            egui::Button::selectable(
                                                row == self.selected,
                                                egui::RichText::new(mask::foreign(command))
                                                    .monospace(),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(mask::foreign(command));
                                    if label.double_clicked() {
                                        request = HistoryRequest::Type(command.clone());
                                    }
                                    if label.clicked() {
                                        self.selected = row;
                                    }
                                    if row == self.selected && self.reveal {
                                        label.scroll_to_me(None);
                                    }
                                },
                            );
                        });
                    });
                }
            });
        self.reveal = false;
        if let Some(command) = remove {
            store.remove(&self.host, &command);
        }
        let chosen = found.get(self.selected).map(|(command, ..)| command);
        ui.horizontal(|ui| {
            let can_send = chosen.is_some() && target.is_some();
            if ui
                .add_enabled(can_send, egui::Button::new(tr("⌨ Escribir en el terminal")))
                .on_hover_text(tr("La deja escrita, sin ejecutarla (Intro, o doble clic)"))
                .on_disabled_hover_text(tr("Elige una orden y abre un terminal conectado"))
                .clicked()
                && let Some(command) = chosen
            {
                request = HistoryRequest::Type(command.clone());
            }
            if ui
                .add_enabled(can_send, egui::Button::new(tr("▶ Ejecutar")))
                .on_hover_text(tr("La escribe y pulsa Intro (Mayús+Intro)"))
                .on_disabled_hover_text(tr("Elige una orden y abre un terminal conectado"))
                .clicked()
                && let Some(command) = chosen
            {
                request = HistoryRequest::Run(command.clone());
            }
            if ui
                .add_enabled(chosen.is_some(), egui::Button::new(tr("📋 Copiar")))
                .clicked()
                && let Some(command) = chosen
            {
                ui.ctx().copy_text(command.clone());
            }
            match target {
                Some(title) => ui.weak(trf!("se envía a «{title}»", title = mask::names(title))),
                None => ui.weak(tr("no hay un terminal conectado a la vista")),
            };
        });
        request
    }

    fn footer(
        &mut self,
        ui: &mut egui::Ui,
        store: &mut HistoryStore,
        settings: &mut HistorySettings,
    ) {
        ui.horizontal(|ui| {
            ui.checkbox(
                &mut settings.enabled,
                tr("Recordar las órdenes que ejecuto"),
            )
            .on_hover_text(tr(
                "En todos los equipos, salvo los que se excluyan uno a uno",
            ));
            ui.label(tr("hasta"));
            ui.add_enabled(
                settings.enabled,
                Number::new(&mut settings.max_per_host).range(MIN_PER_HOST..=MAX_PER_HOST),
            );
            ui.label(tr("por equipo"));
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !store.entries(&self.host).is_empty(),
                    egui::Button::new(tr("🗑 Borrar el historial de este equipo")),
                )
                .clicked()
            {
                store.clear_host(&self.host);
                self.selected = 0;
            }
            if self.confirming_clear {
                ui.colored_label(warn_color(), tr("¿Borrar el de todos los equipos?"));
                if ui.button(tr("Sí, borrar todo")).clicked() {
                    store.clear();
                    self.selected = 0;
                    self.confirming_clear = false;
                }
                if ui.button(tr("No")).clicked() {
                    self.confirming_clear = false;
                }
            } else if ui
                .add_enabled(!store.is_empty(), egui::Button::new(tr("Borrar todo…")))
                .clicked()
            {
                self.confirming_clear = true;
            }
        });
        let mut help = tr(
            "Se anota lo que el terminal muestra al pulsar Intro, sin el indicador de la shell: \
             una contraseña tecleada sin eco no se guarda, y tampoco las respuestas a preguntas \
             («Usuario:», «¿Seguro? [s/N]») ni las órdenes que empiecen por un espacio. Si la \
             shell marca sus órdenes (OSC 133) solo se anotan las suyas; si no, también lo que \
             se escriba a otros programas con indicador propio, como mysql o python.",
        )
        .to_string();
        if self.host == LOCAL_KEY {
            help.push(' ');
            help.push_str(tr("Los terminales locales comparten un mismo historial."));
        }
        ui.weak(help);
    }
}
