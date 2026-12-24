//! Paleta de órdenes: una caja de búsqueda para saltar a un equipo, una
//! pestaña, un snippet, un túnel o una acción sin usar el ratón.

use uuid::Uuid;

use super::modal;
use super::tags_view::without_palette_suffix;
use crate::i18n::tr;
use crate::mask;

/// Acciones de la aplicación que se pueden lanzar desde la paleta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    LocalTerminal,
    NewSession,
    /// Conexión temporal: conecta sin guardar nada (véase `temp_connect`).
    TempConnect,
    NewFolder,
    Keys,
    Snippets,
    Tunnels,
    Themes,
    Settings,
    Transfer,
    VaultLock,
    VaultUnlock,
    ToggleSplit,
    ToggleBroadcast,
    SearchTerminal,
    /// Saltar al indicador anterior o al siguiente, o copiar la salida de
    /// la última orden (marcas OSC 133 de la shell).
    PreviousPrompt,
    NextPrompt,
    CopyLastOutput,
    CloseTab,
    /// Volver a abrir la última pestaña cerrada.
    ReopenTab,
    NextTab,
    PreviousTab,
    XServer,
    RunOnFolder,
    VaultContents,
    /// Lo que antes solo estaba en los menús de la barra superior, para
    /// que la paleta llegue a todo aunque se oculten (véase `menu_bar`).
    NewSnippet,
    RecordSnippet,
    LocalContainers,
    Containers,
    RecordingsFolder,
    VaultPassword,
    VaultCreate,
    Dashboard,
    Triggers,
    ToggleCast,
    PlayCast,
    History,
    Sync,
    Shares,
    /// Abrir un fichero del equipo de la pestaña activa en el editor.
    EditRemoteFile,
    NewInventory,
    RefreshInventories,
    /// Guardar lo abierto como espacio de trabajo.
    SaveWorkspace,
    /// La ventana de los espacios de trabajo.
    Workspaces,
    /// «Acerca de», en ⚙ Ajustes.
    About,
    /// La pestaña de las novedades.
    WhatsNew,
    /// Llevar la pestaña activa a su propia ventana, o devolverla a la
    /// principal (véase `detach`).
    DetachTab,
    AttachTab,
    /// Abrir el navegador tunelizado del equipo de la pestaña activa
    /// (véase `crate::browser`).
    Browser,
    /// Abrir otra consola por la conexión de la pestaña activa (véase
    /// `crate::console`).
    Console,
    /// La ventana de las copias programadas de carpetas (véase
    /// `crate::sftp::schedule`).
    CopyTasks,
    /// La ventana de los ficheros del servidor que se vigilan (véase
    /// `crate::sftp::watch`).
    WatchedFiles,
    /// Poner o quitar el modo presentación (véase `crate::mask`).
    Presentation,
    /// El panel de actividad: lo que está pasando ahora mismo (véase
    /// `crate::activity`).
    Activity,
    /// Ver otra vez la felicitación de estas fechas (véase `greeting_view`).
    Greeting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteAction {
    SwitchTab(u64),
    Connect(Uuid),
    RunSnippet(Uuid),
    StartTunnel(Uuid),
    StopTunnel(Uuid),
    /// Escribir en el terminal activo una orden de su historial.
    TypeCommand(String),
    Command(Command),
    /// Abrir un espacio de trabajo.
    OpenWorkspace(Uuid),
}

pub struct PaletteItem {
    /// Tipo de resultado, a la izquierda: «Pestaña», «Equipo»… Va sin
    /// traducir (`mark!`): se traduce al pintarlo y al buscar.
    pub kind: &'static str,
    pub label: String,
    /// Texto secundario (destino, atajo…); también se busca en él. Como
    /// `label`, llega ya en el idioma en uso.
    pub detail: String,
    pub action: PaletteAction,
}

pub enum PaletteResult {
    Open,
    Closed,
    Chosen(PaletteAction),
}

/// Resultados que se muestran como mucho.
const MAX_SHOWN: usize = 80;

#[derive(Default)]
pub struct Palette {
    query: String,
    selected: usize,
    focused: bool,
    /// Hay que desplazar la lista hasta el elegido (se movió con el teclado).
    reveal: bool,
}

impl Palette {
    pub fn show(&mut self, ctx: &egui::Context, items: &[PaletteItem]) -> PaletteResult {
        // Se busca en lo que se ve: los textos en el idioma en uso.
        let texts: Vec<String> = items
            .iter()
            .map(|item| format!("{} {} {}", item.label, item.detail, tr(item.kind)))
            .collect();
        let mut matches = crate::palette::rank(&self.query, texts.iter().map(String::as_str));
        matches.truncate(MAX_SHOWN);
        if self.selected >= matches.len() {
            self.selected = matches.len().saturating_sub(1);
        }

        // Las flechas mueven la selección; Intro la lanza.
        // (Con una pregunta encima, las teclas son suyas.)
        let id = egui::Id::unique("command_palette");
        let ours = !modal::another(ctx, id);
        let (down, up, enter, escape) = ctx.input_mut(|i| {
            let mut take = |key| ours && i.consume_key(egui::Modifiers::NONE, key);
            (
                take(egui::Key::ArrowDown),
                take(egui::Key::ArrowUp),
                take(egui::Key::Enter),
                take(egui::Key::Escape),
            )
        });
        if down && self.selected + 1 < matches.len() {
            self.selected += 1;
            self.reveal = true;
        }
        if up && self.selected > 0 {
            self.selected -= 1;
            self.reveal = true;
        }
        if escape {
            return PaletteResult::Closed;
        }
        let mut chosen = enter.then(|| matches.get(self.selected).copied()).flatten();

        let modal = egui::Modal::new(id).show(ctx, |ui| {
            modal::hold(ui);
            ui.set_width(620.0);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .desired_width(f32::INFINITY)
                    .hint_text(tr("Equipo, pestaña, snippet, túnel o acción…")),
            );
            if !self.focused {
                edit.request_focus();
                self.focused = true;
            }
            if edit.changed() {
                self.selected = 0;
                self.reveal = true;
            }
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .max_height(380.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if matches.is_empty() {
                        ui.weak(tr("Nada coincide con lo escrito."));
                    }
                    for (row, index) in matches.iter().enumerate() {
                        let item = &items[*index];
                        // Con el modo presentación, los nombres de los equipos
                        // salen tapados; se sigue buscando por los de verdad,
                        // que es lo que teclea quien está delante (`mask`).
                        let label = match &item.action {
                            PaletteAction::TypeCommand(_) => mask::foreign(&item.label),
                            _ => mask::names(&item.label),
                        };
                        let detail = if mask::on() {
                            mask::names(without_palette_suffix(&item.detail))
                        } else {
                            item.detail.as_str().into()
                        };
                        let response = ui
                            .horizontal(|ui| {
                                ui.add_sized(
                                    [70.0, 18.0],
                                    egui::Label::new(
                                        egui::RichText::new(tr(item.kind)).weak().small(),
                                    ),
                                );
                                let label = ui.selectable_label(row == self.selected, label);
                                if !detail.is_empty() {
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(detail).weak())
                                            .truncate(),
                                    );
                                }
                                label
                            })
                            .inner;
                        if response.clicked() {
                            chosen = Some(*index);
                        }
                        if row == self.selected && self.reveal {
                            response.scroll_to_me(None);
                        }
                    }
                });
            self.reveal = false;
            ui.add_space(2.0);
            ui.weak(tr(
                "Flechas para moverse · Intro para abrir · Esc para cerrar",
            ));
        });
        if let Some(index) = chosen {
            return PaletteResult::Chosen(items[index].action.clone());
        }
        if modal.should_close() {
            return PaletteResult::Closed;
        }
        PaletteResult::Open
    }
}
