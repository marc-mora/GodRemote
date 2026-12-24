//! Espacios de trabajo en la interfaz: su menú de la barra superior, sus
//! entradas de la paleta de órdenes, guardar lo abierto, la ventana para
//! gestionarlos y la pregunta al abrir uno con pestañas ya abiertas. Lo que
//! se guarda y su fichero están en [`crate::workspaces`]; las pestañas se
//! guardan y se reabren por el mismo camino que al arrancar
//! (`tabs_snapshot` y `reopen_tab`).

use egui::RichText;
use uuid::Uuid;

use super::palette_view::{Command, PaletteAction, PaletteItem};
use super::{App, TabKind, modal};
use crate::damaged;
use crate::i18n::tr;
use crate::launch::{Request, Target};
use crate::mask;
use crate::model::Node;
use crate::theme::{Settings, warn_color};
use crate::ui::util::masked_field;
use crate::workspaces::{
    MAX_NAME, MAX_WORKSPACES, Mosaic, Panel, Workspace, WorkspaceStore, WorkspaceTab,
};
use crate::{mark, trf};

/// Los espacios de trabajo y lo que se está haciendo con ellos.
#[derive(Default)]
pub(super) struct WorkspacesUi {
    store: WorkspaceStore,
    /// El fichero no se ha podido leer entero: por qué. (Antes de escribir
    /// encima se aparta: véase [`crate::damaged`].)
    problem: Option<String>,
    window: Option<ManagerWindow>,
    save: Option<SaveDialog>,
    asking: Option<OpenQuestion>,
    /// Se están cerrando las pestañas para abrir un espacio en su lugar.
    replacing: Option<Replacing>,
    /// Ya se ha decidido qué se abre al arrancar.
    started: bool,
    /// Se ha arrancado con `--espacio`: no se reabre nada más.
    launched: bool,
    /// Espacio que se abre al arrancar, en cuanto el baúl esté resuelto.
    startup: Option<Uuid>,
    /// Lo que se saltó la última vez que se abrió un espacio.
    report: Option<Report>,
}

/// El aviso de lo que se saltó al abrir un espacio.
struct Report {
    /// Con los nombres de verdad: se tapan al pintarlo.
    text: String,
    /// Los que lleva. Los equipos ya no están en el árbol, y el espacio se puede
    /// borrar: con el modo presentación no se reconocerían.
    names: Vec<(mask::Kind, String)>,
}

impl Report {
    /// `skipped`: lo que se ha saltado (véase [`why_skipped`]); `lost`: cómo se
    /// llamaban las pestañas que no se han abierto.
    fn new(workspace: &Workspace, skipped: &[String], lost: &[&str]) -> Self {
        let tabs = lost.iter().map(|name| (mask::Kind::Tab, name.to_string()));
        Self {
            text: trf!(
                "«{nombre}»: se ha saltado lo que ya no existe o no se puede abrir: {lista}",
                nombre = real_name(workspace),
                lista = skipped.join("; ")
            ),
            names: tabs
                .chain([(mask::Kind::Workspace, workspace.name.clone())])
                .collect(),
        }
    }
}

/// «Cerrar lo abierto y abrir»: las pestañas que había y el espacio.
struct Replacing {
    id: Uuid,
    tabs: Vec<u64>,
}

impl WorkspacesUi {
    pub(super) fn load() -> Self {
        let file = WorkspaceStore::file(&crate::paths::data_dir());
        let (store, problem) = read(&file);
        Self {
            store,
            problem,
            window: None,
            save: None,
            asking: None,
            replacing: None,
            started: false,
            launched: false,
            startup: None,
            report: None,
        }
    }

    /// Con el modo presentación, apunta los nombres de los espacios: salen en
    /// los avisos y en la paleta (véase [`crate::mask`]).
    pub(super) fn learn_names(&self) {
        for workspace in &self.store.workspaces {
            mask::learn_name(mask::Kind::Workspace, &workspace.name);
        }
        if let Some(report) = &self.report {
            mask::learn(&report.names);
        }
    }
}

/// Lee el fichero para la interfaz: lo que se entiende y, si algo no, por
/// qué.
fn read(file: &std::path::Path) -> (WorkspaceStore, Option<String>) {
    let mut left = 0;
    let read = damaged::read_partly(file, |file| {
        let loaded = WorkspaceStore::load_lenient(file)?;
        left = loaded.1;
        Ok(loaded)
    });
    match read {
        Ok(store) if left == 0 => (store, None),
        Ok(store) => (
            store,
            Some(trf!(
                "{n} espacio(s) de trabajo no se han podido leer y se han dejado fuera",
                n = left
            )),
        ),
        Err(e) => (
            WorkspaceStore::default(),
            Some(trf!(
                "No se pudieron leer los espacios de trabajo: {error}",
                error = format!("{e:#}")
            )),
        ),
    }
}

/// El nombre de un espacio, para enseñarlo (con el modo presentación,
/// tapado: `crate::mask`).
fn shown_name(workspace: &Workspace) -> String {
    match workspace.name.trim() {
        "" => tr("(sin nombre)").to_string(),
        name => mask::workspace(name).into_owned(),
    }
}

/// Su nombre de verdad, para lo que ya se tapa al pintarlo.
fn real_name(workspace: &Workspace) -> &str {
    match workspace.name.trim() {
        "" => tr("(sin nombre)"),
        name => name,
    }
}

/// Cómo se llamaba una pestaña de un espacio al guardarla, si se sabe.
fn saved_name(tab: &WorkspaceTab) -> Option<&str> {
    let name = tab.tab.title.as_deref().unwrap_or(&tab.label).trim();
    (!name.is_empty()).then_some(name)
}

/// Por qué no se puede abrir una pestaña de un espacio, si no se puede
/// (`missing`: su equipo ya no existe).
fn why_skipped(tab: &WorkspaceTab, missing: bool) -> Option<String> {
    let name = saved_name(tab).unwrap_or(tr("(sin nombre)"));
    if missing {
        Some(trf!("«{nombre}»: el equipo ya no existe", nombre = name))
    } else if !reopens_kind(&tab.tab.kind) {
        Some(trf!(
            "«{nombre}»: esta versión no sabe abrir pestañas de tipo «{tipo}»",
            nombre = name,
            tipo = tab.tab.kind
        ))
    } else {
        None
    }
}

/// Un espacio en la paleta, con su nombre de verdad, que es por el que se busca.
fn palette_item(workspace: &Workspace, detail: String) -> PaletteItem {
    PaletteItem {
        kind: mark!("Espacio"),
        label: trf!(
            "Espacio de trabajo: {nombre}",
            nombre = real_name(workspace)
        ),
        detail,
        action: PaletteAction::OpenWorkspace(workspace.id),
    }
}

/// Una pestaña de un espacio en la ventana de gestión: su nombre y qué es
/// (`kind` es el tipo guardado: `terminal`, `sftp`, `ftp`, `escritorio`…).
fn tab_line(kind: &str, name: String, gone: bool) -> String {
    match kind {
        _ if gone => trf!("{nombre} (ya no existe)", nombre = name),
        "terminal" => name,
        "sftp" => format!("{name} (SFTP)"),
        "ftp" => format!("{name} (FTP)"),
        "escritorio" => trf!("{nombre} (escritorio remoto)", nombre = name),
        "seguir" => trf!("{nombre} (fichero seguido)", nombre = name),
        other => format!("{name} ({other})"),
    }
}

/// Nota de los ajustes, junto a «reabrir las pestañas»: mientras haya un
/// espacio que se abre al arrancar, manda él.
pub(super) fn startup_note(ui: &mut egui::Ui, settings: &Settings) {
    if settings.startup_workspace.is_some() {
        ui.weak(tr(
            "Ahora se abre al arrancar un espacio de trabajo, en lugar de las pestañas de la \
             última vez (se cambia en «📑 Espacios ➡ Gestionar los espacios de trabajo…»).",
        ));
    }
}

// ----------------------------------------------------------------------
// Lo que hace la aplicación
// ----------------------------------------------------------------------

impl App {
    /// Menú de la barra superior: los espacios, guardar y gestionar.
    pub(super) fn workspaces_menu(&mut self, ui: &mut egui::Ui) {
        let mut open = None;
        let mut save = false;
        let mut manage = false;
        let startup = self.settings.startup_workspace;
        ui.menu_button(tr("📑 Espacios"), |ui| {
            ui.set_min_width(280.0);
            if let Some(problem) = &self.workspaces.problem {
                ui.colored_label(warn_color(), format!("⚠ {problem}"));
            }
            if self.workspaces.store.workspaces.is_empty() {
                ui.weak(tr("Aún no hay espacios de trabajo"));
            }
            for workspace in &self.workspaces.store.workspaces {
                let mut button = egui::Button::new(format!("▶ {}", shown_name(workspace)));
                if startup == Some(workspace.id) {
                    button = button.shortcut_text(tr("al arrancar"));
                }
                if ui
                    .add(button)
                    .on_hover_text(self.workspace_summary(workspace))
                    .clicked()
                {
                    open = Some(workspace.id);
                    ui.close();
                }
            }
            ui.separator();
            if ui
                .button(tr("💾 Guardar lo abierto como espacio…"))
                .on_hover_text(tr(
                    "Las pestañas en su orden, la vista dividida y, si quieres, los túneles \
                     en marcha y el panel de estado",
                ))
                .clicked()
            {
                save = true;
                ui.close();
            }
            if ui
                .button(tr("Gestionar los espacios de trabajo…"))
                .clicked()
            {
                manage = true;
                ui.close();
            }
        })
        .response
        .on_hover_text(tr(
            "Espacios de trabajo: conjuntos de pestañas con nombre que se abren de golpe",
        ));
        if let Some(id) = open {
            self.request_workspace(id);
        }
        if save {
            self.open_save_workspace(None);
        }
        if manage {
            self.open_workspaces_window();
        }
    }

    /// Sus entradas de la paleta: «Espacio de trabajo: Guardia» y las dos
    /// acciones.
    pub(super) fn workspace_palette_items(&self, items: &mut Vec<PaletteItem>) {
        items.push(PaletteItem {
            kind: mark!("Acción"),
            label: tr("Guardar lo abierto como espacio de trabajo…").into(),
            detail: tr("pestañas, vista dividida, túneles y panel de estado").into(),
            action: PaletteAction::Command(Command::SaveWorkspace),
        });
        items.push(PaletteItem {
            kind: mark!("Acción"),
            label: tr("Gestionar los espacios de trabajo").into(),
            detail: tr("renombrar, borrar, ordenar, abrir al arrancar").into(),
            action: PaletteAction::Command(Command::Workspaces),
        });
        for workspace in &self.workspaces.store.workspaces {
            items.push(palette_item(workspace, self.workspace_summary(workspace)));
        }
    }

    pub(super) fn open_workspaces_window(&mut self) {
        if self.workspaces.window.is_none() {
            self.workspaces.window = Some(ManagerWindow::default());
        }
    }

    /// Abre el diálogo de guardar: como espacio nuevo o, con `over`, encima
    /// de ese.
    pub(super) fn open_save_workspace(&mut self, over: Option<Uuid>) {
        let existing = over.and_then(|id| self.workspaces.store.get(id));
        let running = !self.running_tunnels().is_empty();
        let panel = self.dashboard_window.is_some();
        self.workspaces.save = Some(SaveDialog {
            over: existing.map(|w| w.id),
            name: existing.map(|w| w.name.clone()).unwrap_or_default(),
            // Al actualizar uno, lo que ya llevaba; si es nuevo, lo que haya.
            tunnels: existing.map_or(running, |w| !w.tunnels.is_empty() || running),
            panels: existing.map_or(panel, |w| !w.panels.is_empty() || panel),
            error: None,
        });
    }

    /// Hay algo suyo a medio editar (la sincronización espera).
    pub(super) fn workspaces_editing(&self) -> bool {
        self.workspaces.save.is_some()
            || self
                .workspaces
                .window
                .as_ref()
                .is_some_and(|w| w.renaming.is_some() || w.confirm_delete.is_some())
    }

    /// Hay algo suyo que debe ir antes que lo que llegue de fuera: la
    /// pregunta de cómo abrir uno, el cierre de lo abierto o el espacio del
    /// arranque.
    pub(super) fn workspaces_busy(&self) -> bool {
        self.workspaces.asking.is_some()
            || self.workspaces.replacing.is_some()
            || self.workspaces.startup.is_some()
    }

    /// Al arrancar: si la línea de órdenes pide un espacio, es lo que se
    /// abre (ni las pestañas de la última vez ni el del arranque).
    pub(super) fn workspaces_requested_at_launch(&mut self, requests: &[Request]) {
        self.workspaces.launched = requests
            .iter()
            .any(|r| matches!(r.target, Target::Workspace(_)));
    }

    /// Vuelve a leer el fichero (lo ha cambiado la sincronización o una
    /// copia restaurada).
    pub(super) fn workspaces_reload(&mut self) {
        let (store, problem) = read(&WorkspaceStore::file(&crate::paths::data_dir()));
        self.workspaces.store = store;
        self.workspaces.problem = problem;
        if let Some(window) = &mut self.workspaces.window {
            window.renaming = None;
            window.confirm_delete = None;
        }
    }

    /// En cada fotograma, antes de guardar las pestañas: decide al
    /// arrancar si se abre un espacio en lugar de las pestañas de la última
    /// vez, y lo abre cuando el baúl esté resuelto.
    pub(super) fn workspaces_tick(&mut self) {
        if !self.workspaces.started {
            self.workspaces.started = true;
            if self.workspaces.launched {
                self.pending_restore = None;
            } else if self.update.came_back() {
                // Se viene de actualizar: las pestañas que había.
            } else if let Some(id) = self.settings.startup_workspace {
                if self.workspaces.store.get(id).is_some() {
                    self.pending_restore = None;
                    self.workspaces.startup = Some(id);
                } else {
                    self.notify(
                        tr("El espacio de trabajo que se abría al arrancar ya no existe"),
                        true,
                    );
                }
            }
        }
        // Con el baúl aún sin abrir se pedirían contraseñas guardadas.
        if self.vault_dialog.is_none()
            && let Some(id) = self.workspaces.startup.take()
        {
            self.by_itself(|app| app.open_workspace_now(id));
        }
    }

    /// Pide abrir un espacio: si ya hay algo abierto, pregunta antes.
    pub(super) fn request_workspace(&mut self, id: Uuid) {
        if self.workspaces.replacing.is_some() {
            return;
        }
        let Some(workspace) = self.workspaces.store.get(id) else {
            self.notify(tr("El espacio de trabajo ya no existe"), true);
            return;
        };
        if self.nothing_open() {
            self.open_workspace_now(id);
        } else {
            self.workspaces.asking = Some(OpenQuestion {
                id,
                name: shown_name(workspace),
                open: self.tabs.len(),
            });
        }
    }

    /// Lo mismo, por su nombre (desde la línea de órdenes).
    pub(super) fn request_workspace_by_name(&mut self, name: &str) {
        match self.workspaces.store.find(name) {
            Ok(id) => self.request_workspace(id),
            Err(e) => self.notify(e, true),
        }
    }

    /// Ventanas, diálogos y preguntas de los espacios.
    pub(super) fn workspaces_ui(&mut self, ctx: &egui::Context) {
        self.resolve_replacing();
        if let Some(question) = &mut self.workspaces.asking
            && let Some(answer) = question.show(ctx)
        {
            let id = question.id;
            self.workspaces.asking = None;
            match answer {
                Answer::Add => self.open_workspace_now(id),
                Answer::Replace => self.replace_with_workspace(id),
                Answer::Cancel => self.focus_active_terminal(),
            }
        }
        if let Some(mut dialog) = self.workspaces.save.take() {
            let context = self.save_context();
            match dialog.show(ctx, &context, &self.workspaces.store) {
                SaveOutcome::Open => self.workspaces.save = Some(dialog),
                SaveOutcome::Cancelled => self.focus_active_terminal(),
                SaveOutcome::Save(request) => {
                    self.save_workspace(request);
                    self.focus_active_terminal();
                }
            }
        }
        if let Some(mut window) = self.workspaces.window.take() {
            let rows = self.workspace_rows();
            let (open, requests) = window.show(
                ctx,
                &rows,
                self.settings.startup_workspace,
                &self.workspaces.store,
                self.workspaces.problem.as_deref(),
                self.workspaces.report.as_ref().map(|r| r.text.as_str()),
            );
            if open {
                self.workspaces.window = Some(window);
            } else {
                self.focus_active_terminal();
            }
            for request in requests {
                self.manager_request(request);
            }
        }
    }

    fn manager_request(&mut self, request: ManagerRequest) {
        match request {
            ManagerRequest::Open(id) => self.request_workspace(id),
            ManagerRequest::Update(id) => self.open_save_workspace(Some(id)),
            ManagerRequest::New => self.open_save_workspace(None),
            ManagerRequest::Rename(id, name) => {
                if self.workspaces.store.rename(id, &name) {
                    self.store_workspaces();
                }
            }
            ManagerRequest::Delete(id) => {
                if let Some(removed) = self.workspaces.store.remove(id) {
                    if self.settings.startup_workspace == Some(id) {
                        self.set_startup_workspace(None);
                    }
                    if self.store_workspaces() {
                        self.notify(
                            trf!(
                                "Espacio de trabajo «{nombre}» borrado",
                                nombre = shown_name(&removed)
                            ),
                            false,
                        );
                    }
                }
            }
            ManagerRequest::Move(id, delta) => {
                if self.workspaces.store.move_by(id, delta) {
                    self.store_workspaces();
                }
            }
            ManagerRequest::Startup(choice) => self.set_startup_workspace(choice),
        }
    }

    fn set_startup_workspace(&mut self, choice: Option<Uuid>) {
        self.settings.startup_workspace = choice;
        if let Err(e) = self.settings.save(&crate::paths::settings_file()) {
            self.notify(
                trf!(
                    "No se pudieron guardar las preferencias: {error}",
                    error = format!("{e:#}")
                ),
                true,
            );
        }
    }

    /// Escribe el fichero. Devuelve `false` (y avisa) si no se ha podido.
    fn store_workspaces(&mut self) -> bool {
        let file = WorkspaceStore::file(&crate::paths::data_dir());
        match self.workspaces.store.save(&file) {
            Ok(()) => {
                self.workspaces.problem = None;
                true
            }
            Err(e) => {
                self.notify(
                    trf!(
                        "No se pudieron guardar los espacios de trabajo: {error}",
                        error = format!("{e:#}")
                    ),
                    true,
                );
                false
            }
        }
    }

    /// Los túneles del gestor que están en marcha, en el orden del gestor.
    fn running_tunnels(&self) -> Vec<Uuid> {
        self.tunnel_store
            .tunnels
            .iter()
            .filter(|t| {
                self.tunnel_runs
                    .get(&t.id)
                    .is_some_and(|run| run.running.is_running())
            })
            .map(|t| t.id)
            .collect()
    }

    /// El panel de estado abierto, como se guarda.
    fn open_panel(&self) -> Option<Panel> {
        let (folder, view) = self.dashboard_window.as_ref()?.watches();
        Some(match view {
            Some(view) => Panel {
                folder: None,
                view: Some(view.id),
            },
            None => Panel { folder, view: None },
        })
    }

    /// Cómo se llama lo que vigila el panel de estado abierto.
    fn open_panel_label(&self) -> Option<String> {
        let (folder, view) = self.dashboard_window.as_ref()?.watches();
        Some(match (view, folder) {
            (Some(view), _) => mask::view(view.title()).into_owned(),
            (None, None) => tr("todos los equipos").to_string(),
            (None, Some(id)) => self
                .tree
                .folder_paths()
                .into_iter()
                .find(|(known, _)| *known == id)
                .map(|(_, path)| mask::names(&path).into_owned())
                .unwrap_or_else(|| tr("(sin nombre)").to_string()),
        })
    }

    /// Por qué no se puede guardar una pestaña abierta.
    fn unsaved_reason(&self, tab: &super::Tab) -> &'static str {
        if self.containers.owns_tab(tab.id) {
            tr("contenedor: no se puede reabrir")
        } else if tab.x_server {
            tr("servidor X integrado")
        } else if matches!(tab.kind, TabKind::Editor(_)) {
            tr("editor de ficheros remotos")
        } else if matches!(tab.kind, TabKind::Diff(_)) {
            tr("comparación de dos ficheros")
        } else if tab.session.is_some() {
            tr("conexión rápida o enlace: no es un equipo guardado")
        } else {
            tr("no se puede reabrir")
        }
    }

    /// Lo que se guardaría ahora, para enseñarlo en el diálogo (con el modo
    /// presentación, ya tapado).
    fn save_context(&self) -> SaveContext {
        let (snapshot, ids) = self.tabs_snapshot_with_ids();
        let title = |id: &u64| {
            self.tabs
                .iter()
                .find(|t| t.id == *id)
                .map(|t| mask::names(&t.title).into_owned())
                .unwrap_or_default()
        };
        // (Las sueltas se reabren en su propia ventana: se dice.)
        let tabs: Vec<String> = ids
            .iter()
            .map(|id| {
                if self.detach.has(*id) {
                    trf!("{pestana} (en otra ventana)", pestana = title(id))
                } else {
                    title(id)
                }
            })
            .collect();
        let active = ids
            .get(snapshot.active)
            .map(title)
            .filter(|_| !ids.is_empty());
        let mosaic = Mosaic::capture(
            self.split.enabled,
            self.split.all,
            &self.split.chosen,
            self.split.columns,
            &ids,
        )
        .map(|mosaic| {
            let which = if mosaic.all {
                tr("todos los terminales").to_string()
            } else {
                let names: Vec<String> = mosaic
                    .tabs
                    .iter()
                    .filter_map(|index| tabs.get(*index).cloned())
                    .collect();
                names.join(", ")
            };
            match mosaic.columns {
                0 => trf!("{pestanas} (columnas automáticas)", pestanas = which),
                n => trf!("{pestanas} ({n} columnas)", pestanas = which, n),
            }
        });
        let unsaved = self
            .tabs
            .iter()
            .filter(|tab| !ids.contains(&tab.id))
            // (Las novedades no se echan en falta.)
            .filter(|tab| !matches!(tab.kind, TabKind::WhatsNew(_)))
            .map(|tab| {
                let title = mask::names(&tab.title).into_owned();
                (title, self.unsaved_reason(tab))
            })
            .collect();
        let tunnels = self
            .running_tunnels()
            .into_iter()
            .filter_map(|id| self.tunnel_store.get(id))
            .map(|t| mask::names(&t.display_name()).into_owned())
            .collect();
        let panel = self.open_panel_label();
        SaveContext {
            tabs,
            active,
            mosaic,
            unsaved,
            tunnels,
            panel,
        }
    }

    /// Guarda lo abierto como un espacio nuevo o encima de uno.
    fn save_workspace(&mut self, request: SaveRequest) {
        let (snapshot, ids) = self.tabs_snapshot_with_ids();
        let mosaic = Mosaic::capture(
            self.split.enabled,
            self.split.all,
            &self.split.chosen,
            self.split.columns,
            &ids,
        );
        let tabs: Vec<WorkspaceTab> = snapshot
            .tabs
            .into_iter()
            .zip(&ids)
            .map(|(tab, id)| WorkspaceTab {
                tab,
                label: self
                    .tabs
                    .iter()
                    .find(|t| t.id == *id)
                    .map(|t| t.title.clone())
                    .unwrap_or_default(),
            })
            .collect();
        let tunnels = if request.tunnels {
            self.running_tunnels()
        } else {
            vec![]
        };
        let panels = match request.panels {
            true => self.open_panel().into_iter().collect(),
            false => vec![],
        };
        let existing = request.over.and_then(|id| self.workspaces.store.get(id));
        let mut workspace = match existing {
            Some(existing) => Workspace {
                id: existing.id,
                name: existing.name.clone(),
                ..Workspace::new("")
            },
            None => Workspace::new(request.name.trim()),
        };
        workspace.tabs = tabs;
        workspace.active = snapshot.active;
        workspace.mosaic = mosaic;
        workspace.tunnels = tunnels;
        workspace.panels = panels;
        let name = shown_name(&workspace);
        if !self.workspaces.store.upsert(workspace) {
            self.notify(
                trf!(
                    "Como mucho se guardan {max} espacios de trabajo",
                    max = MAX_WORKSPACES
                ),
                true,
            );
            return;
        }
        if self.store_workspaces() {
            self.notify(
                trf!("Espacio de trabajo «{nombre}» guardado", nombre = name),
                false,
            );
        }
    }

    /// «Cerrar lo abierto y abrir»: se piden cerrar todas las pestañas, con
    /// las preguntas de siempre (sesiones vivas, ficheros sin guardar), y el
    /// espacio se abre cuando se hayan cerrado.
    fn replace_with_workspace(&mut self, id: Uuid) {
        let tabs = self.tabs.iter().map(|t| t.id).collect();
        let all: Vec<usize> = (0..self.tabs.len()).collect();
        self.workspaces.replacing = Some(Replacing { id, tabs });
        self.request_close(&all);
        self.resolve_replacing();
    }

    /// ¿Se han cerrado ya las pestañas que había? Si se ha dicho que no a
    /// cerrarlas, no se abre nada.
    fn resolve_replacing(&mut self) {
        let Some(replacing) = &self.workspaces.replacing else {
            return;
        };
        let remaining: Vec<&super::Tab> = self
            .tabs
            .iter()
            .filter(|tab| replacing.tabs.contains(&tab.id))
            .collect();
        let id = replacing.id;
        if remaining.is_empty() {
            self.workspaces.replacing = None;
            self.open_workspace_now(id);
            return;
        }
        // Mientras se pregunta (o se guarda un fichero para cerrarlo), se
        // espera.
        let deciding = self.pending_close.is_some()
            || self.editors.asking()
            || remaining.iter().any(|tab| {
                matches!(&tab.kind, TabKind::Editor(view) if view.is_saving() || view.close_requested)
            });
        if !deciding {
            self.workspaces.replacing = None;
            self.notify(
                tr("No se ha abierto el espacio de trabajo: lo abierto sigue abierto"),
                false,
            );
        }
    }

    /// Abre un espacio ya, junto a lo que haya abierto. Lo que ya no existe
    /// (equipos, carpetas, túneles) se salta y se avisa.
    ///
    /// Un fichero seguido entra aquí: se vuelve a abrir solo. Una comparación
    /// de dos ficheros no, porque cada lado es un fichero distinto y no se
    /// guarda (véase `unsaved_reason`).
    fn open_workspace_now(&mut self, id: Uuid) {
        let Some(workspace) = self.workspaces.store.get(id).cloned() else {
            self.notify(tr("El espacio de trabajo ya no existe"), true);
            return;
        };
        // Sin nada más abierto, el espacio es todo lo que hay.
        let alone = self.nothing_open();
        let notices_before = self.notices.given();
        let mut skipped: Vec<String> = vec![];
        let mut lost: Vec<&str> = vec![];
        let mut opened: Vec<Option<u64>> = vec![];
        // (Abrir un espacio no es conectarse a cada equipo: no llena los
        // recientes.)
        self.org.restoring = true;
        for tab in &workspace.tabs {
            let missing = tab
                .tab
                .session
                .is_some_and(|session| self.tree.resolved_session(session).is_none());
            if let Some(why) = why_skipped(tab, missing) {
                skipped.push(why);
                lost.extend(saved_name(tab));
                opened.push(None);
            } else {
                opened.push(self.reopen_tab(&tab.tab));
            }
        }
        self.org.restoring = false;

        let active = opened
            .get(workspace.active)
            .copied()
            .flatten()
            .or_else(|| opened.iter().flatten().next().copied());
        if let Some(index) = active.and_then(|id| self.tabs.iter().position(|t| t.id == id)) {
            self.active = index;
        }
        match &workspace.mosaic {
            Some(mosaic) => {
                self.split.enabled = true;
                self.split.columns = mosaic.columns;
                if alone && mosaic.all {
                    self.split.all = true;
                    self.split.chosen.clear();
                } else {
                    // Junto a otras pestañas, el mosaico es el del espacio.
                    self.split.all = false;
                    self.split.chosen = mosaic.tiles(&opened);
                }
            }
            None if alone => self.split.enabled = false,
            None => {}
        }

        for tunnel in &workspace.tunnels {
            let Some(saved) = self.tunnel_store.get(*tunnel) else {
                skipped.push(tr("un túnel del gestor que ya no existe").into());
                continue;
            };
            let name = saved.display_name();
            let running = self
                .tunnel_runs
                .get(tunnel)
                .is_some_and(|run| run.running.is_running());
            if !running && let Err(e) = self.start_tunnel(*tunnel) {
                skipped.push(trf!("túnel «{name}»: {error}", name, error = e));
            }
        }
        if let Some(panel) = workspace.panels.first() {
            self.open_workspace_panel(panel, &mut skipped);
        }
        self.focus_active_terminal();

        if skipped.is_empty() {
            self.workspaces.report = None;
            // (Si al abrir algo ha fallado, ese aviso es el que importa.)
            if self.notices.given() == notices_before {
                let name = shown_name(&workspace);
                self.notify(
                    trf!("Espacio de trabajo «{nombre}» abierto", nombre = name),
                    false,
                );
            }
        } else {
            let report = Report::new(&workspace, &skipped, &lost);
            self.notify(report.text.clone(), true);
            self.workspaces.report = Some(report);
            // (El aviso puede salir ya en este fotograma.)
            self.workspaces.learn_names();
        }
    }

    /// El panel de estado de un espacio, si lo que vigila sigue existiendo.
    fn open_workspace_panel(&mut self, panel: &Panel, skipped: &mut Vec<String>) {
        if let Some(id) = panel.view {
            let views = crate::views::ViewStore::load(&crate::views::ViewStore::file(
                &crate::paths::data_dir(),
            ))
            .unwrap_or_default();
            match views.get(id) {
                Some(view) => {
                    let same = self
                        .dashboard_window
                        .as_ref()
                        .is_some_and(|w| w.watches().1.is_some_and(|v| v.id == id));
                    if !same {
                        self.dashboard_window = Some(
                            super::dashboard_view::DashboardWindow::for_view(view.clone()),
                        );
                    }
                }
                None => skipped.push(tr("el panel de estado de una vista que ya no existe").into()),
            }
            return;
        }
        match panel.folder {
            Some(folder) if !matches!(self.tree.find(folder), Some(Node::Folder(_))) => {
                skipped.push(tr("el panel de estado de una carpeta que ya no existe").into());
            }
            folder => {
                // El mismo panel, ya a la vista, no se vuelve a arrancar.
                let same = self
                    .dashboard_window
                    .as_ref()
                    .is_some_and(|w| w.watches() == (folder, None));
                if !same {
                    self.open_dashboard(folder);
                }
            }
        }
    }

    /// Cómo se llama una pestaña de un espacio ahora: su nombre puesto a
    /// mano, el de su equipo o, si ya no existe, el que tenía al guardarla
    /// (con el modo presentación, tapado: `crate::mask`).
    fn workspace_tab_name(&self, tab: &WorkspaceTab) -> (String, bool) {
        if let Some(title) = &tab.tab.title {
            let missing = tab
                .tab
                .session
                .is_some_and(|id| self.tree.session(id).is_none());
            return (mask::tab(title).into_owned(), missing);
        }
        match tab.tab.session {
            None => (tr("Terminal local").to_string(), false),
            Some(id) => match self.tree.session(id) {
                Some(session) => (mask::names(&session.display_name()).into_owned(), false),
                None if tab.label.trim().is_empty() => (tr("(sin nombre)").to_string(), true),
                None => (mask::tab(&tab.label).into_owned(), true),
            },
        }
    }

    /// Una línea con lo que abre un espacio: «4 pestañas · vista dividida ·
    /// 1 túnel · panel de estado».
    fn workspace_summary(&self, workspace: &Workspace) -> String {
        let mut parts = vec![match workspace.tabs.len() {
            0 => tr("sin pestañas").to_string(),
            1 => tr("1 pestaña").to_string(),
            n => trf!("{n} pestañas", n),
        }];
        if workspace.mosaic.is_some() {
            parts.push(tr("vista dividida").to_string());
        }
        match workspace.tunnels.len() {
            0 => {}
            1 => parts.push(tr("1 túnel").to_string()),
            n => parts.push(trf!("{n} túneles", n)),
        }
        if !workspace.panels.is_empty() {
            parts.push(tr("panel de estado").to_string());
        }
        parts.join(" · ")
    }

    /// Las filas de la ventana de gestión.
    fn workspace_rows(&self) -> Vec<Row> {
        self.workspaces
            .store
            .workspaces
            .iter()
            .map(|workspace| {
                let mut missing = 0;
                let tabs = workspace
                    .tabs
                    .iter()
                    .map(|tab| {
                        let (name, gone) = self.workspace_tab_name(tab);
                        if gone {
                            missing += 1;
                        }
                        tab_line(&tab.tab.kind, name, gone)
                    })
                    .collect();
                Row {
                    id: workspace.id,
                    name: workspace.name.clone(),
                    shown: shown_name(workspace),
                    summary: self.workspace_summary(workspace),
                    tabs,
                    missing,
                }
            })
            .collect()
    }
}

// ----------------------------------------------------------------------
// Guardar lo abierto
// ----------------------------------------------------------------------

/// Lo abierto ahora, ya descrito.
pub(super) struct SaveContext {
    /// Las pestañas que se guardan, por su nombre.
    tabs: Vec<String>,
    active: Option<String>,
    /// La vista dividida, descrita; `None` si no está puesta.
    mosaic: Option<String>,
    /// Las que no se pueden guardar, con el porqué.
    unsaved: Vec<(String, &'static str)>,
    /// Los túneles del gestor en marcha.
    tunnels: Vec<String>,
    /// El panel de estado abierto: lo que vigila.
    panel: Option<String>,
}

pub(super) struct SaveDialog {
    /// Encima de cuál; `None`, uno nuevo.
    over: Option<Uuid>,
    name: String,
    tunnels: bool,
    panels: bool,
    error: Option<String>,
}

#[derive(Debug)]
pub(super) struct SaveRequest {
    over: Option<Uuid>,
    name: String,
    tunnels: bool,
    panels: bool,
}

pub(super) enum SaveOutcome {
    Open,
    Cancelled,
    Save(SaveRequest),
}

impl SaveDialog {
    fn show(
        &mut self,
        ctx: &egui::Context,
        context: &SaveContext,
        store: &WorkspaceStore,
    ) -> SaveOutcome {
        // El que se iba a sustituir ya no existe (lo ha borrado la
        // sincronización): será uno nuevo.
        if self.over.is_some_and(|id| store.get(id).is_none()) {
            self.over = None;
        }
        let mut outcome = SaveOutcome::Open;
        let mut submit = false;
        egui::Modal::new(egui::Id::unique("workspace_save")).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(520.0);
            ui.heading(tr("Guardar lo abierto como espacio de trabajo"));
            ui.add_space(4.0);
            let mut new = self.over.is_none();
            // Lo que puede tener el teclado dentro del diálogo.
            let mut ours: Vec<egui::Id> = vec![];
            let field = ui
                .horizontal(|ui| {
                    let radio = ui.radio_value(&mut new, true, tr("Como espacio nuevo:"));
                    ours.push(radio.id);
                    if radio.changed() {
                        self.over = None;
                        // (El nombre del que se iba a sustituir no vale.)
                        if store.name_taken(&self.name, None) {
                            self.name.clear();
                        }
                    }
                    let field = ui.add_enabled(
                        new,
                        egui::TextEdit::singleline(&mut self.name)
                            .char_limit(MAX_NAME)
                            .desired_width(260.0)
                            .hint_text(tr("nombre, p. ej. Guardia")),
                    );
                    ours.push(field.id);
                    if field.changed() {
                        self.error = None;
                    }
                    if field.lost_focus() && modal::pressed(ui, egui::Key::Enter) {
                        submit = true;
                    }
                    field
                })
                .inner;
            ui.horizontal(|ui| {
                let can_replace = !store.workspaces.is_empty();
                let radio = ui.add_enabled(
                    can_replace,
                    egui::RadioButton::new(!new, tr("Encima de uno que ya existe:")),
                );
                ours.push(radio.id);
                if radio.clicked() && new {
                    self.over = store.workspaces.first().map(|w| w.id);
                    self.error = None;
                }
                let selected = self
                    .over
                    .and_then(|id| store.get(id))
                    .map(shown_name)
                    .unwrap_or_default();
                ui.add_enabled_ui(!new, |ui| {
                    let combo = egui::ComboBox::from_id_salt("workspace_save_over")
                        .selected_text(selected)
                        .width(240.0)
                        .show_ui(ui, |ui| {
                            for workspace in &store.workspaces {
                                ui.selectable_value(
                                    &mut self.over,
                                    Some(workspace.id),
                                    shown_name(workspace),
                                );
                            }
                        });
                    ours.push(combo.response.id);
                });
            });

            ui.separator();
            ui.strong(tr("Se guardará:"));
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    if context.tabs.is_empty() {
                        ui.weak(tr("Ninguna pestaña que se pueda reabrir."));
                    } else {
                        ui.label(match context.tabs.len() {
                            1 => tr("1 pestaña, en este orden:").to_string(),
                            n => trf!("{n} pestañas, en este orden:", n),
                        });
                        for (index, title) in context.tabs.iter().enumerate() {
                            ui.label(format!("    {}. {title}", index + 1));
                        }
                        if let Some(active) = &context.active {
                            ui.label(trf!("Activa: {pestana}", pestana = active));
                        }
                        match &context.mosaic {
                            Some(mosaic) => {
                                ui.label(trf!("Vista dividida: {mosaico}", mosaico = mosaic));
                            }
                            None => {
                                ui.weak(tr("Sin vista dividida."));
                            }
                        }
                    }
                    if context.tunnels.is_empty() {
                        ui.add_enabled(
                            false,
                            egui::Checkbox::new(
                                &mut false,
                                tr("Los túneles del gestor en marcha (no hay ninguno)"),
                            ),
                        );
                    } else {
                        let check = ui
                            .checkbox(
                                &mut self.tunnels,
                                trf!(
                                    "Los túneles del gestor en marcha: {lista}",
                                    lista = context.tunnels.join(", ")
                                ),
                            )
                            .on_hover_text(tr("Se inician al abrir el espacio"));
                        ours.push(check.id);
                    }
                    match &context.panel {
                        Some(panel) => {
                            let check = ui.checkbox(
                                &mut self.panels,
                                trf!("El panel de estado abierto: {panel}", panel),
                            );
                            ours.push(check.id);
                        }
                        None => {
                            ui.add_enabled(
                                false,
                                egui::Checkbox::new(
                                    &mut false,
                                    tr("El panel de estado abierto (no hay ninguno)"),
                                ),
                            );
                        }
                    }
                    if !context.unsaved.is_empty() {
                        ui.add_space(4.0);
                        ui.colored_label(
                            warn_color(),
                            tr("⚠ No se guardarán (no se pueden reabrir):"),
                        );
                        for (title, reason) in &context.unsaved {
                            ui.label(format!("    • «{title}»: {reason}"));
                        }
                    }
                });

            let has_something = !context.tabs.is_empty()
                || (self.tunnels && !context.tunnels.is_empty())
                || (self.panels && context.panel.is_some());
            if !has_something {
                ui.colored_label(
                    warn_color(),
                    tr("No hay nada abierto que se pueda guardar."),
                );
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.add_space(6.0);
            let cancel = ui.horizontal(|ui| {
                let label = match self.over.and_then(|id| store.get(id)) {
                    Some(existing) => {
                        trf!("Sustituir «{nombre}»", nombre = shown_name(existing))
                    }
                    None => tr("Guardar").to_string(),
                };
                let save = ui.add_enabled(has_something, egui::Button::new(label));
                ours.push(save.id);
                if save.clicked() {
                    submit = true;
                }
                let cancel = ui.button(tr("Cancelar"));
                ours.push(cancel.id);
                if cancel.clicked() || modal::pressed(ui, egui::Key::Escape) {
                    outcome = SaveOutcome::Cancelled;
                }
                cancel
            });
            // El teclado, al nombre (o, si se sustituye uno, a «Cancelar»):
            // la pestaña de la que se viene (un terminal, al cerrarse la
            // paleta) puede quitárselo al pintarse. Se le devuelve mientras
            // no lo tenga algo de este diálogo.
            let focused = ui.memory(|m| m.focused());
            if !modal::covered(ui) && !focused.is_some_and(|id| ours.contains(&id)) {
                if new {
                    field.request_focus();
                } else {
                    cancel.inner.request_focus();
                }
                ui.ctx().request_repaint();
            }
            if submit && has_something {
                let name = self.name.trim();
                if self.over.is_none() && name.is_empty() {
                    self.error = Some(tr("Ponle un nombre").into());
                } else if self.over.is_none() && store.name_taken(name, None) {
                    self.error = Some(
                        tr(
                            "Ya hay un espacio de trabajo con ese nombre: elige otro, o guárdalo \
                            encima de él",
                        )
                        .into(),
                    );
                } else {
                    outcome = SaveOutcome::Save(SaveRequest {
                        over: self.over,
                        name: name.to_string(),
                        tunnels: self.tunnels && !context.tunnels.is_empty(),
                        panels: self.panels && context.panel.is_some(),
                    });
                }
            }
        });
        outcome
    }
}

// ----------------------------------------------------------------------
// Gestionar los espacios
// ----------------------------------------------------------------------

/// Un espacio, ya descrito, para la ventana de gestión.
pub(super) struct Row {
    id: Uuid,
    /// El de verdad, para rebautizarlo.
    name: String,
    /// Y el que se enseña (véase [`shown_name`]).
    shown: String,
    summary: String,
    /// Sus pestañas, por su nombre de ahora.
    tabs: Vec<String>,
    /// Pestañas cuyo equipo ya no existe.
    missing: usize,
}

#[derive(Debug)]
pub(super) enum ManagerRequest {
    Open(Uuid),
    /// «Actualizar con lo abierto ahora».
    Update(Uuid),
    /// Guardar lo abierto como uno nuevo.
    New,
    Rename(Uuid, String),
    Delete(Uuid),
    Move(Uuid, isize),
    /// El que se abre al arrancar (o ninguno).
    Startup(Option<Uuid>),
}

struct Renaming {
    id: Uuid,
    name: String,
    focused: bool,
}

#[derive(Default)]
pub(super) struct ManagerWindow {
    renaming: Option<Renaming>,
    confirm_delete: Option<Uuid>,
    error: Option<String>,
}

impl ManagerWindow {
    fn show(
        &mut self,
        ctx: &egui::Context,
        rows: &[Row],
        startup: Option<Uuid>,
        store: &WorkspaceStore,
        problem: Option<&str>,
        report: Option<&str>,
    ) -> (bool, Vec<ManagerRequest>) {
        let mut open = true;
        let mut requests = vec![];
        // Lo que se renombraba o se iba a borrar puede haber desaparecido.
        if let Some(renaming) = &self.renaming
            && !rows.iter().any(|r| r.id == renaming.id)
        {
            self.renaming = None;
        }
        if self
            .confirm_delete
            .is_some_and(|id| !rows.iter().any(|r| r.id == id))
        {
            self.confirm_delete = None;
        }
        egui::Window::new(tr("Espacios de trabajo"))
            .id(egui::Id::unique("workspaces_window"))
            .open(&mut open)
            .resizable(true)
            .default_width(640.0)
            .show(ctx, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.weak(tr(
                    "Un espacio de trabajo es un conjunto de pestañas con nombre que se abre de \
                     golpe: sus pestañas en su orden, la vista dividida y, si se guardaron, los \
                     túneles del gestor y el panel de estado.",
                ));
                if let Some(problem) = problem {
                    ui.colored_label(warn_color(), format!("⚠ {problem}"));
                }
                ui.add_space(4.0);
                if rows.is_empty() {
                    ui.weak(tr(
                        "Aún no hay espacios de trabajo. Abre las pestañas que quieras y pulsa \
                         «Guardar lo abierto como espacio nuevo…».",
                    ));
                }
                egui::ScrollArea::vertical()
                    .max_height(420.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (index, row) in rows.iter().enumerate() {
                            ui.push_id(row.id, |ui| {
                                self.row_ui(
                                    ui,
                                    row,
                                    index,
                                    rows.len(),
                                    startup,
                                    store,
                                    &mut requests,
                                );
                            });
                        }
                    });
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .button(tr("💾 Guardar lo abierto como espacio nuevo…"))
                        .clicked()
                    {
                        requests.push(ManagerRequest::New);
                    }
                });
                if let Some(report) = report {
                    ui.add_space(4.0);
                    ui.colored_label(
                        warn_color(),
                        trf!("Al abrir el último: {aviso}", aviso = mask::foreign(report)),
                    );
                }
            });
        (open, requests)
    }

    #[allow(clippy::too_many_arguments)]
    fn row_ui(
        &mut self,
        ui: &mut egui::Ui,
        row: &Row,
        index: usize,
        count: usize,
        startup: Option<Uuid>,
        store: &WorkspaceStore,
        requests: &mut Vec<ManagerRequest>,
    ) {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if ui
                    .button(tr("▶ Abrir"))
                    .on_hover_text(tr("Abrir sus pestañas"))
                    .clicked()
                {
                    requests.push(ManagerRequest::Open(row.id));
                }
                match &mut self.renaming {
                    Some(renaming) if renaming.id == row.id => {
                        let field =
                            masked_field(ui, &mut renaming.name, mask::workspace, |field| {
                                field.char_limit(MAX_NAME).desired_width(220.0)
                            });
                        // (Con el modo presentación no se destapa solo: hay que
                        // pulsarlo.)
                        if !renaming.focused {
                            if !mask::on() {
                                field.request_focus();
                            }
                            renaming.focused = true;
                        }
                        let enter =
                            field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        // (Con una pregunta encima, Escape es para ella.)
                        let escape =
                            !modal::covered(ui) && ui.input(|i| i.key_pressed(egui::Key::Escape));
                        if ui.button(tr("Guardar")).clicked() || enter {
                            let name = renaming.name.trim().to_string();
                            if name.is_empty() {
                                self.error = Some(tr("Ponle un nombre").into());
                            } else if store.name_taken(&name, Some(row.id)) {
                                self.error =
                                    Some(tr("Ya hay un espacio de trabajo con ese nombre").into());
                            } else {
                                requests.push(ManagerRequest::Rename(row.id, name));
                                self.renaming = None;
                                self.error = None;
                            }
                        } else if ui.button(tr("Cancelar")).clicked() || escape {
                            self.renaming = None;
                            self.error = None;
                        }
                    }
                    _ => {
                        let tabs = if row.tabs.is_empty() {
                            tr("Sin pestañas").to_string()
                        } else {
                            row.tabs.join("\n")
                        };
                        ui.label(RichText::new(&row.shown).strong())
                            .on_hover_text(tabs);
                        ui.weak(&row.summary);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(tr("⟳ Actualizar con lo abierto ahora"))
                    .on_hover_text(tr(
                        "Sustituye sus pestañas por las que hay abiertas ahora (se puede \
                         revisar antes de guardar)",
                    ))
                    .clicked()
                {
                    requests.push(ManagerRequest::Update(row.id));
                }
                if ui.button(tr("✏ Renombrar")).clicked() {
                    self.renaming = Some(Renaming {
                        id: row.id,
                        name: row.name.clone(),
                        focused: false,
                    });
                    self.error = None;
                }
                if ui
                    .add_enabled(index > 0, egui::Button::new("⬆"))
                    .on_hover_text(tr("Subir"))
                    .clicked()
                {
                    requests.push(ManagerRequest::Move(row.id, -1));
                }
                if ui
                    .add_enabled(index + 1 < count, egui::Button::new("⬇"))
                    .on_hover_text(tr("Bajar"))
                    .clicked()
                {
                    requests.push(ManagerRequest::Move(row.id, 1));
                }
                if ui.button(tr("🗑 Borrar")).clicked() {
                    self.confirm_delete = Some(row.id);
                }
                let mut at_startup = startup == Some(row.id);
                if ui
                    .checkbox(&mut at_startup, tr("Abrir este espacio al arrancar"))
                    .on_hover_text(tr(
                        "Mientras esté elegido, al arrancar se abre este espacio en lugar de \
                         las pestañas de la última vez",
                    ))
                    .changed()
                {
                    requests.push(ManagerRequest::Startup(at_startup.then_some(row.id)));
                }
            });
            if row.missing > 0 {
                ui.colored_label(
                    warn_color(),
                    match row.missing {
                        1 => tr("⚠ 1 pestaña es de un equipo que ya no existe: se saltará")
                            .to_string(),
                        n => trf!(
                            "⚠ {n} pestañas son de equipos que ya no existen: se saltarán",
                            n
                        ),
                    },
                );
            }
            if self.confirm_delete == Some(row.id) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(trf!(
                        "¿Borrar «{nombre}»? Lo que tenga abierto no se cierra.",
                        nombre = row.shown
                    ));
                    if ui.button(tr("Borrar")).clicked() {
                        requests.push(ManagerRequest::Delete(row.id));
                        self.confirm_delete = None;
                    }
                    if ui.button(tr("Cancelar")).clicked() {
                        self.confirm_delete = None;
                    }
                });
            }
        });
    }
}

// ----------------------------------------------------------------------
// La pregunta al abrir uno con pestañas abiertas
// ----------------------------------------------------------------------

pub(super) struct OpenQuestion {
    id: Uuid,
    name: String,
    /// Pestañas abiertas ahora.
    open: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Answer {
    Add,
    Replace,
    Cancel,
}

impl OpenQuestion {
    fn show(&mut self, ctx: &egui::Context) -> Option<Answer> {
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("workspace_open_question")).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(440.0);
            ui.heading(trf!("Abrir «{nombre}»", nombre = self.name));
            ui.label(match self.open {
                1 => tr("Ya hay una pestaña abierta.").to_string(),
                n => trf!("Ya hay {n} pestañas abiertas.", n),
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let add = ui
                    .button(tr("Añadir a lo abierto"))
                    .on_hover_text(tr("Lo abierto se queda y el espacio se abre a su lado"));
                if add.clicked() {
                    answer = Some(Answer::Add);
                }
                let replace = ui.button(tr("Cerrar lo abierto y abrir")).on_hover_text(tr(
                    "Si alguna pestaña tiene una sesión conectada, se pregunta antes de cerrarla",
                ));
                if replace.clicked() {
                    answer = Some(Answer::Replace);
                }
                let cancel = ui.button(tr("Cancelar"));
                if cancel.clicked() || modal::pressed(ui, egui::Key::Escape) {
                    answer = Some(Answer::Cancel);
                }
                // El teclado, en «Añadir a lo abierto» (no cierra nada). La
                // pestaña de la que se viene (un terminal, al cerrarse la
                // paleta) puede quitárselo al pintarse: se le devuelve
                // mientras no lo tenga uno de estos botones.
                let focused = ui.memory(|m| m.focused());
                if !modal::covered(ui)
                    && ![add.id, replace.id, cancel.id].map(Some).contains(&focused)
                {
                    add.request_focus();
                    ui.ctx().request_repaint();
                }
            });
        });
        answer
    }
}

/// Si un espacio de trabajo sabe volver a abrir una pestaña de este tipo.
///
/// Entra «seguir» (un fichero seguido se vuelve a abrir con su ruta) pero no
/// «comparar», que ni siquiera se guarda.
pub(super) fn reopens_kind(kind: &str) -> bool {
    matches!(kind, "terminal" | "sftp" | "ftp" | "escritorio" | "seguir")
}

#[cfg(test)]
mod tests;
