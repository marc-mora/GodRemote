//! «Conectar con todos (8)…»: la entrada en los menús del árbol, la lista
//! con casillas y la tanda en marcha.
//!
//! A quién le toca y cuándo lo decide [`crate::connect_all`]. Aquí se abre
//! cada pestaña por el mismo camino que con «Conectar» ([`App::connect_now`]),
//! se mira cómo va y, al acabar, se cuenta una sola vez. Mientras dura, la
//! tanda está en el panel de actividad (véase `activity_view`), y desde allí
//! se para.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use egui::RichText;
use uuid::Uuid;

use super::desktop_view::DesktopState;
use super::sftp_view::SftpState;
use super::{App, MAX_TILES, SplitView, Tab, TabKind, TreeAction, VaultDialog, notes_view};
use crate::activity::{self, Item};
use crate::connect_all::{self, AT_ONCE, Batch, CONFIRM_FROM, Listed, Opens, Seen, Source, State};
use crate::i18n::tr;
use crate::model::{Folder, Node, Session};
use crate::terminal::ConnState;
use crate::theme::{ok_color, warn_color};
use crate::trf;
use crate::vault::Vault;

/// Cada cuánto se mira una tanda aunque no llegue nada (con la ventana
/// oculta no hay otro motivo para volver a pasar por aquí).
const LOOK_EVERY: Duration = Duration::from_millis(250);

/// Ancho de la ventana, y alto de la lista entre el que hay y el que cabe
/// (la ventana de GodRemote puede ser de 760 × 480).
const WIDTH: f32 = 700.0;
const LIST_HEIGHT: std::ops::RangeInclusive<f32> = 100.0..=340.0;
/// Lo que ocupa todo lo demás de la ventana, para saber cuánto le queda a
/// la lista.
const AROUND_LIST: f32 = 340.0;

/// Tandas acabadas que se recuerdan (para ir a sus pestañas).
const MAX_FINISHED: usize = 50;

// ----------------------------------------------------------------------
// En los menús del árbol
// ----------------------------------------------------------------------

/// «Conectar con todos (8)…» en un menú. Sin equipos no sale. Devuelve si se
/// ha pulsado.
pub(super) fn menu_entry(ui: &mut egui::Ui, hosts: usize) -> bool {
    hosts > 0
        && ui
            .button(trf!("🔌 Conectar con todos ({n})…", n = hosts))
            .on_hover_text(tr(
                "Elige con cuáles en una lista y se abren de una vez, si quieres en mosaico y \
                 escribiendo en todos a la vez",
            ))
            .clicked()
}

/// La de una carpeta, con los equipos de sus subcarpetas (la misma para las
/// de inventario y las compartidas).
pub(super) fn folder_entry(ui: &mut egui::Ui, folder: &Folder, actions: &mut Vec<TreeAction>) {
    if menu_entry(ui, connect_all::count(&folder.children)) {
        actions.push(TreeAction::ConnectAll(folder.id));
        ui.close();
    }
}

// ----------------------------------------------------------------------
// La lista
// ----------------------------------------------------------------------

/// Un equipo de la lista.
struct Row {
    host: Listed,
    chosen: bool,
    /// Ya hay una pestaña conectada con él: se aprovecha.
    open: bool,
}

/// Lo que se decide en la ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    /// Nada todavía.
    Wait,
    Close,
    Connect,
}

/// La ventana «Conectar con todos».
struct ConnectAllWindow {
    /// La carpeta o la vista de la que salen.
    name: String,
    rows: Vec<Row>,
    mosaic: bool,
    broadcast: bool,
    /// Se ha pulsado «Conectar» con muchos: falta confirmarlo.
    confirming: bool,
}

impl ConnectAllWindow {
    fn new(name: String, rows: Vec<Row>, mosaic: bool) -> Self {
        Self {
            name,
            rows,
            mosaic,
            // Escribir en todos sin haberlo pedido esta vez sería peligroso:
            // no se recuerda.
            broadcast: false,
            confirming: false,
        }
    }

    fn chosen(&self) -> usize {
        self.rows.iter().filter(|row| row.chosen).count()
    }

    /// Los elegidos que se abren en un terminal: los que pueden ir en el
    /// mosaico y a los que se puede escribir a la vez.
    fn terminals(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.chosen && row.host.opens == Opens::Terminal)
            .count()
    }

    /// `busy`: lo que lleva otra tanda que aún no ha acabado, si la hay.
    fn show(&mut self, ctx: &egui::Context, busy: Option<(usize, usize)>) -> Decision {
        let mut open = true;
        let mut decision = Decision::Wait;
        egui::Window::new(tr("Conectar con todos"))
            .id(egui::Id::unique("connect_all_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([230.0, 60.0])
            .show(ctx, |ui| {
                ui.set_width(WIDTH);
                self.header(ui);
                self.list(ui);
                ui.add_space(4.0);
                self.options(ui);
                ui.separator();
                decision = self.buttons(ui, busy);
            });
        if open { decision } else { Decision::Close }
    }

    /// De dónde son, cuántos van y elegirlos todos o ninguno.
    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            // Los botones primero: si el nombre es largo, se recorta él.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut all = None;
                if ui.small_button(tr("Ninguno")).clicked() {
                    all = Some(false);
                }
                if ui.small_button(tr("Todos")).clicked() {
                    all = Some(true);
                }
                if let Some(all) = all {
                    for row in &mut self.rows {
                        row.chosen = all && row.host.opens != Opens::Nowhere;
                    }
                    self.confirming = false;
                }
                ui.weak(trf!(
                    "{n} de {total}",
                    n = self.chosen(),
                    total = self.rows.len()
                ));
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let title = trf!(
                        "Equipos de «{nombre}»",
                        nombre = crate::mask::names(&self.name)
                    );
                    ui.add(egui::Label::new(RichText::new(title).strong()).truncate());
                });
            });
        });
        ui.separator();
    }

    /// La lista con sus casillas. Solo se pinta lo que se ve: una carpeta
    /// puede tener mil equipos.
    fn list(&mut self, ui: &mut egui::Ui) {
        let folders = self.rows.iter().any(|row| !row.host.folder.is_empty());
        let room = ui.ctx().content_rect().height() - AROUND_LIST;
        let row_height = ui.spacing().interact_size.y;
        let mut changed = false;
        egui::ScrollArea::vertical()
            .id_salt("connect_all_hosts")
            .max_height(room.clamp(*LIST_HEIGHT.start(), *LIST_HEIGHT.end()))
            .auto_shrink([false, true])
            .show_rows(ui, row_height, self.rows.len(), |ui, range| {
                for row in &mut self.rows[range] {
                    changed |= row_ui(ui, row, folders, row_height);
                }
            });
        if changed {
            self.confirming = false;
        }
    }

    /// Qué hacer con los terminales que se abran. Lo que hay que saber de cada
    /// opción va a su lado: debajo, al marcarla se moverían los botones.
    fn options(&mut self, ui: &mut egui::Ui) {
        let terminals = self.terminals();
        let several = terminals > 1;
        let few = tr("Hacen falta dos terminales o más");
        ui.horizontal(|ui| {
            ui.add_enabled(
                several,
                egui::Checkbox::new(&mut self.mosaic, tr("Ponerlos en mosaico")),
            )
            .on_hover_text(tr(
                "Los terminales se ven a la vez en la vista dividida. Los escritorios y los \
                 exploradores de ficheros se quedan en su pestaña",
            ))
            .on_disabled_hover_text(few);
            if several && self.mosaic && terminals > MAX_TILES {
                let note = match terminals - MAX_TILES {
                    1 => trf!(
                        "Caben {max} a la vez: el otro se queda en su pestaña.",
                        max = MAX_TILES
                    ),
                    more => trf!(
                        "Caben {max} a la vez: los otros {n} se quedan en su pestaña.",
                        max = MAX_TILES,
                        n = more
                    ),
                };
                ui.add(egui::Label::new(RichText::new(note).color(warn_color())).truncate());
            }
        });
        ui.horizontal(|ui| {
            ui.add_enabled(
                several,
                egui::Checkbox::new(&mut self.broadcast, tr("Escribir en todos a la vez")),
            )
            .on_hover_text(tr(
                "Lo que teclees en uno de estos terminales va a todos ellos. Se apaga en \
                 «📡 Difusión»",
            ))
            .on_disabled_hover_text(few);
            if several && self.broadcast {
                let note =
                    tr("Se activa cuando acaben de conectar, y solo en los que hayan entrado.");
                ui.add(egui::Label::new(RichText::new(note).weak()).truncate());
            }
        });
    }

    fn buttons(&mut self, ui: &mut egui::Ui, busy: Option<(usize, usize)>) -> Decision {
        let mut decision = Decision::Wait;
        let chosen = self.chosen();
        if let Some((done, total)) = busy {
            ui.colored_label(
                warn_color(),
                trf!(
                    "Aún se está conectando con otros equipos ({hechos} de {total}): espera a \
                     que acabe o páralo en «⏱ Actividad».",
                    hechos = done,
                    total
                ),
            );
        }
        let ready = chosen > 0 && busy.is_none();
        self.confirming &= ready;
        ui.horizontal(|ui| {
            if self.confirming {
                ui.colored_label(
                    warn_color(),
                    trf!(
                        "Vas a conectar con {n} equipos de una vez. ¿Seguro?",
                        n = chosen
                    ),
                );
                if ui.button(tr("Sí, conectar")).clicked() {
                    decision = Decision::Connect;
                }
                if ui.button(tr("No")).clicked() {
                    self.confirming = false;
                }
                return;
            }
            let label = trf!("Conectar con {n}", n = chosen);
            if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                if chosen >= CONFIRM_FROM {
                    self.confirming = true;
                } else {
                    decision = Decision::Connect;
                }
            }
            if ui.button(tr("Cancelar")).clicked() {
                decision = Decision::Close;
            }
        });
        decision
    }
}

/// Una fila de la lista. Devuelve si ha cambiado su casilla.
fn row_ui(ui: &mut egui::Ui, row: &mut Row, folders: bool, height: f32) -> bool {
    let host = &row.host;
    let gap = ui.spacing().item_spacing.x;
    let columns: &[f32] = if folders {
        &[0.30, 0.20, 0.29, 0.21]
    } else {
        &[0.38, 0.38, 0.24]
    };
    let room = ui.available_width() - gap * (columns.len() - 1) as f32;
    let mut widths = columns.iter().map(|part| part * room);
    let mut cell = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
        let size = egui::vec2(widths.next().unwrap_or_default(), height);
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            ui.set_min_size(size);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            add(ui);
        });
    };
    let mut changed = false;
    ui.horizontal(|ui| {
        // (Con el modo presentación, todo lo que diga de quién es sale
        // tapado: véase `crate::mask`.)
        let name = format!(
            "{} {}",
            host.protocol.icon(),
            crate::mask::names(&host.name)
        );
        cell(ui, &mut |ui| {
            let mut label = egui::Atoms::new(name.as_str());
            // (Está en la vista solo por sus notas: que se sepa antes de
            // conectar con él.)
            if host.only_in_notes {
                label.push_right(notes_view::found_here());
            }
            changed = ui
                .add_enabled(
                    host.opens != Opens::Nowhere,
                    egui::Checkbox::new(&mut row.chosen, label),
                )
                .changed();
        });
        if folders {
            cell(ui, &mut |ui| {
                ui.weak(crate::mask::names(&host.folder));
            });
        }
        cell(ui, &mut |ui| {
            ui.weak(crate::mask::target(&host.target));
        });
        cell(ui, &mut |ui| {
            if row.open {
                ui.colored_label(ok_color(), tr("ya conectado"));
            } else {
                match host.opens {
                    Opens::Outside => ui.weak(tr("se abre en otro programa")),
                    Opens::Nowhere => ui.weak(tr("esta edición no lo tiene")),
                    _ => return,
                };
            }
        });
    });
    changed
}

// ----------------------------------------------------------------------
// La tanda
// ----------------------------------------------------------------------

/// Una tanda en marcha.
struct Run {
    /// Qué tanda es, para que en el panel de actividad cada una tenga su
    /// fila.
    number: u64,
    name: String,
    batch: Batch,
    /// Los terminales que se abran van al mosaico.
    mosaic: bool,
    /// La vista dividida que había antes de ese mosaico.
    split_before: Option<SplitView>,
    /// Al acabar, se escribe en todos a la vez.
    broadcast: bool,
    /// Ya se ha pedido el baúl: con él o sin él, se sigue.
    vault_asked: bool,
    /// Ya se ha llevado al usuario a la primera de sus pestañas.
    shown: bool,
    /// Ya se ha avisado de que solo falta que conteste en alguna.
    reminded: bool,
}

/// Una tanda que ya ha acabado: lo que se cuenta de ella en el panel de
/// actividad y a dónde ir (primero, a las que no han entrado).
struct Finished {
    number: u64,
    item: Item,
    tabs: Vec<u64>,
}

/// Lo de «Conectar con todos» que hay que recordar entre fotogramas.
#[derive(Default)]
pub(super) struct ConnectAllUi {
    window: Option<ConnectAllWindow>,
    run: Option<Run>,
    finished: Vec<Finished>,
    /// Cuántas tandas se han empezado (numera la siguiente).
    started: u64,
    /// «Ponerlos en mosaico», como se dejó la última vez.
    mosaic: bool,
    /// El último equipo que se ha abierto con el cliente RDP de fuera y, si
    /// no se ha podido, por qué.
    launched: Option<(Uuid, Option<String>)>,
}

impl ConnectAllUi {
    /// Se ha abierto un equipo con el cliente RDP de fuera (o no se ha
    /// podido): como no tiene pestaña, la tanda lo sabe por aquí.
    pub(super) fn launched(&mut self, host: Uuid, error: Option<String>) {
        self.launched = Some((host, error));
    }

    /// Bajo la pregunta de una conexión (contraseña, huella, código…) o la
    /// del baúl, que tapan todo lo demás, panel de actividad incluido: cómo
    /// va la tanda y cómo pararla sin cancelar las preguntas una a una.
    /// Devuelve si se ha pulsado.
    pub(super) fn prompt_row(&self, ui: &mut egui::Ui) -> bool {
        let Some(run) = &self.run else {
            return false;
        };
        let (done, total) = (run.batch.done(), run.batch.total());
        // Con el último, cancelar la pregunta ya es pararla.
        if total - done < 2 {
            return false;
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.weak(trf!(
                "Conectando con todos: {hechos} de {total}",
                hechos = done,
                total
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.small_button(tr("⏹ Parar"))
                    .on_hover_text(tr(STOP_HINT))
                    .clicked()
            })
            .inner
        })
        .inner
    }
}

/// Qué hace «⏹ Parar» con una tanda (sin traducir).
pub(super) const STOP_HINT: &str =
    crate::mark!("No conectar con los que faltan. Los que ya han entrado se quedan abiertos");

impl App {
    /// Abre la lista de los equipos de una carpeta o de una vista.
    pub(super) fn open_connect_all(&mut self, source: Source) {
        let name = match &source {
            Source::Folder(id) => match self.tree.find(*id) {
                Some(Node::Folder(folder)) => folder.name.clone(),
                _ => return,
            },
            Source::View(view) => view.title().to_string(),
        };
        // Los que tienen alguna pestaña: solo de esos se mira si vale.
        let with_tab: BTreeSet<Uuid> = self
            .tabs
            .iter()
            .filter_map(|tab| tab.session.as_ref())
            .map(|session| session.id)
            .collect();
        let rows: Vec<Row> = connect_all::list(&self.tree, &source, self.embedded_rdp_enabled())
            .into_iter()
            .map(|host| {
                let open = with_tab.contains(&host.id)
                    && self
                        .tree
                        .resolved_session(host.id)
                        .and_then(|session| self.reusable_tab(&session, host.opens))
                        .is_some_and(|(_, connected)| connected);
                Row {
                    chosen: host.opens.in_a_tab(),
                    open,
                    host,
                }
            })
            .collect();
        self.connect_all.window = Some(ConnectAllWindow::new(name, rows, self.connect_all.mosaic));
    }

    /// La ventana con la lista, en cada fotograma.
    pub(super) fn connect_all_ui(&mut self, ctx: &egui::Context) {
        let Some(mut window) = self.connect_all.window.take() else {
            return;
        };
        let busy = self
            .connect_all
            .run
            .as_ref()
            .map(|run| (run.batch.done(), run.batch.total()));
        match window.show(ctx, busy) {
            Decision::Wait => self.connect_all.window = Some(window),
            Decision::Close => self.focus_active_terminal(),
            Decision::Connect => {
                self.start_connect_all(window);
                ctx.request_repaint();
            }
        }
    }

    /// Empieza la tanda con lo elegido en la lista.
    fn start_connect_all(&mut self, window: ConnectAllWindow) {
        // Con un terminal solo no hay mosaico ni a quién más escribir.
        let several = window.terminals() > 1;
        let (mosaic, broadcast) = (window.mosaic && several, window.broadcast && several);
        self.connect_all.mosaic = window.mosaic;
        let split_before = mosaic.then(|| {
            // Se van poniendo según se abren.
            let empty = SplitView {
                enabled: true,
                all: false,
                chosen: BTreeSet::new(),
                columns: self.split.columns,
            };
            std::mem::replace(&mut self.split, empty)
        });
        if broadcast {
            // Va a ser solo entre los de esta tanda y cuando hayan entrado:
            // hasta entonces, lo que se escriba no va a ningún otro.
            self.broadcast.enabled = false;
        }
        let hosts = window
            .rows
            .into_iter()
            .filter(|row| row.chosen)
            .map(|row| (row.host.id, row.host.name));
        self.connect_all.started += 1;
        self.connect_all.run = Some(Run {
            number: self.connect_all.started,
            name: window.name,
            batch: Batch::new(hosts),
            mosaic,
            split_before,
            broadcast,
            vault_asked: false,
            shown: false,
            reminded: false,
        });
    }

    /// Un paso de la tanda en marcha, si la hay: mira cómo van los que están
    /// conectando y empieza con los que quepan. Se llama en cada fotograma y
    /// también con la ventana oculta.
    pub(super) fn connect_all_tick(&mut self, ctx: &egui::Context) {
        let Some(mut run) = self.connect_all.run.take() else {
            return;
        };
        self.look_at(&mut run);
        let mut more = false;
        if self.vault_ready(&mut run) {
            // Los que ya estaban abiertos y los que fallan al momento no
            // ocupan sitio: con un tope por paso, mil seguidos no dejan la
            // ventana parada.
            for turn in 1..=AT_ONCE {
                let Some(index) = run.batch.next() else {
                    break;
                };
                if !self.open_next(&mut run, index) {
                    break;
                }
                more = turn == AT_ONCE;
            }
        }
        self.keep_keyboard(&run);
        if run.batch.is_finished() {
            self.finish_connect_all(run);
            ctx.request_repaint();
        } else {
            // La pregunta puede estar en una pestaña que no se ve.
            if run.batch.only_answers_left() && !run.reminded {
                run.reminded = true;
                self.notify(run.batch.doing(), false);
            }
            self.connect_all.run = Some(run);
            ctx.request_repaint_after(if more { Duration::ZERO } else { LOOK_EVERY });
        }
    }

    /// Pone al día los que estaban conectando.
    fn look_at(&mut self, run: &mut Run) {
        let waiting: Vec<u64> = run.batch.waiting_tabs().collect();
        for tab in self.tabs.iter_mut().filter(|t| waiting.contains(&t.id)) {
            // Con la ventana oculta, nadie más lee lo que les llega a estas
            // (a los terminales, sí: véase `keepalive_view`).
            match &mut tab.kind {
                TabKind::Sftp(view) => view.poll(),
                TabKind::Desktop(view) => view.poll(),
                _ => {}
            }
        }
        run.batch.look(|id| {
            self.tabs
                .iter()
                .find(|tab| tab.id == id)
                .map_or(Seen::Gone, seen)
        });
        let asking = !self.prompts.is_empty() || self.vault_dialog.is_some();
        run.batch.give_up(Instant::now(), asking);
        // El programa de fuera que esperaba a que se escribiera la
        // contraseña (o a que la encontrara KeePass).
        if let Some(index) = run.batch.asking() {
            let host = run.batch.members()[index].id;
            let state = match self.connect_all.launched.take_if(|(id, _)| *id == host) {
                Some((_, None)) => State::In { tab: None },
                Some((_, Some(why))) => State::Failed { tab: None, why },
                None if self.rdp_prompt.is_some() || self.keepass.looking_for_rdp() => return,
                // Se ha cancelado la pregunta.
                None => State::Closed,
            };
            run.batch.set(index, state);
        }
    }

    /// Se puede seguir con los que faltan. Con el baúl bloqueado se pide
    /// antes de empezar, una vez para todos.
    fn vault_ready(&mut self, run: &mut Run) -> bool {
        if self.vault_dialog.is_some() {
            return false;
        }
        if self.vault.is_some() {
            // (Si se bloquea solo a mitad de la tanda, se vuelve a pedir.)
            run.vault_asked = false;
            return true;
        }
        if run.vault_asked {
            return true;
        }
        run.vault_asked = true;
        let needed = Vault::exists(&crate::paths::vault_file())
            && run.batch.queued().any(|member| {
                self.tree
                    .resolved_session(member.id)
                    .is_some_and(|session| self.may_need_vault(&session))
            });
        if needed {
            self.vault_dialog = Some(VaultDialog::Unlock {
                password: String::new(),
                error: Some(
                    tr(
                        "Con el baúl abierto, todos entran con lo que tienes guardado. Sin él, \
                         cada equipo preguntará lo suyo.",
                    )
                    .into(),
                ),
                focus: true,
            });
        }
        !needed
    }

    /// Al conectar con este equipo puede hacer falta algo del baúl (si ya
    /// tiene una pestaña que se va a aprovechar, no).
    fn may_need_vault(&self, session: &Session) -> bool {
        let opens = Opens::of(session, self.embedded_rdp_enabled());
        connect_all::may_need_vault(session) && self.reusable_tab(session, opens).is_none()
    }

    /// La pestaña que ya lleva a este equipo, si hay una conectada o
    /// conectando, y si está conectada. Mejor una conectada que una a
    /// medias, y mejor en la ventana principal que suelta.
    fn reusable_tab(&self, session: &Session, opens: Opens) -> Option<(u64, bool)> {
        self.tabs
            .iter()
            .filter(|tab| {
                tab.session
                    .as_ref()
                    .is_some_and(|open| connect_all::same_place(open, session))
                    // (La shell de un contenedor no es la de su equipo.)
                    && !self.containers.owns_tab(tab.id)
            })
            .filter_map(|tab| {
                let (kind, connected) = match &tab.kind {
                    TabKind::Terminal(term) => (Opens::Terminal, open_state(&term.state)?),
                    TabKind::Sftp(view) => (
                        Opens::Files,
                        match view.state {
                            SftpState::Ready => true,
                            SftpState::Connecting(_) => false,
                            SftpState::Closed(_) => return None,
                        },
                    ),
                    TabKind::Desktop(view) => (
                        Opens::Desktop,
                        match view.state {
                            DesktopState::Connected => true,
                            DesktopState::Connecting(_) => false,
                            DesktopState::Closed(_) => return None,
                        },
                    ),
                    _ => return None,
                };
                (kind == opens).then_some((tab.id, connected))
            })
            .min_by_key(|(id, connected)| (!connected, self.detach.has(*id)))
    }

    /// Conecta con el equipo que toca, o aprovecha la pestaña que ya tiene.
    /// Devuelve `false` si hay que esperar antes de seguir.
    fn open_next(&mut self, run: &mut Run, index: usize) -> bool {
        let id = run.batch.members()[index].id;
        let Some(session) = self.tree.resolved_session(id) else {
            let why = tr("ya no está en el árbol").to_string();
            run.batch.set(index, State::Failed { tab: None, why });
            return true;
        };
        let opens = Opens::of(&session, self.embedded_rdp_enabled());
        if let Some((tab, connected)) = self.reusable_tab(&session, opens) {
            run.batch.set(
                index,
                if connected {
                    State::In { tab: Some(tab) }
                } else {
                    State::Connecting { tab, own: false }
                },
            );
            self.tab_joined(run, tab);
            return true;
        }
        // Las contraseñas de los programas de fuera se piden de una en una.
        if opens == Opens::Outside && (self.rdp_prompt.is_some() || run.batch.asking().is_some()) {
            return false;
        }
        let tabs = self.tabs.len();
        let active = self.tabs.get(self.active).map(|tab| tab.id);
        self.connect_all.launched = None;
        // Lo que se diga al abrirlo no sale ahora: se cuenta al final, todo
        // junto. Y una tanda no echa a los demás de «Recientes».
        let notices = std::mem::take(&mut self.notices);
        self.org.restoring = true;
        self.connect_now(session, None);
        self.org.restoring = false;
        let said = std::mem::replace(&mut self.notices, notices);
        let opened = self.tabs.last().filter(|_| self.tabs.len() > tabs);
        if let Some(tab) = opened.map(|tab| tab.id) {
            run.batch.set(index, State::Connecting { tab, own: true });
            // La que se estuviera viendo sigue a la vista.
            if let Some(active) =
                active.and_then(|id| self.tabs.iter().position(|tab| tab.id == id))
            {
                self.active = active;
            }
            self.tab_joined(run, tab);
            return true;
        }
        let failed = said.last().filter(|notice| notice.is_error);
        let state = match (self.connect_all.launched.take(), failed) {
            (Some((_, None)), _) => State::In { tab: None },
            (Some((_, Some(why))), _) => State::Failed { tab: None, why },
            (None, Some(notice)) => State::Failed {
                tab: None,
                why: notice.text.clone(),
            },
            (None, None) => State::Asking,
        };
        run.batch.set(index, state);
        true
    }

    /// Una pestaña acaba de entrar en la tanda (recién abierta o ya
    /// abierta): al mosaico, si se ha pedido, y a la vista si es la primera.
    fn tab_joined(&mut self, run: &mut Run, tab: u64) {
        let Some(index) = self.tabs.iter().position(|t| t.id == tab) else {
            return;
        };
        let terminal = matches!(self.tabs[index].kind, TabKind::Terminal(_));
        let detached = self.detach.has(tab);
        // (Si a mitad se apaga el mosaico o se cambia lo que enseña, manda
        // quien lo ha tocado.)
        run.mosaic &= self.split.enabled && !self.split.all;
        if run.mosaic && terminal && !detached {
            self.split.chosen.insert(tab);
        }
        if !run.shown && !detached && (terminal || !run.mosaic) {
            self.active = index;
            self.focus_active_terminal();
            run.shown = true;
        }
    }

    /// Un terminal pide el teclado al abrirse, y al preguntar en qué sesión
    /// de tmux entrar. En un mosaico se lo quitarían unos a otros con el
    /// usuario escribiendo: solo lo pide el que se está usando.
    fn keep_keyboard(&mut self, run: &Run) {
        let active = self.tabs.get(self.active).map(|tab| tab.id);
        let waiting: Vec<u64> = run.batch.waiting_tabs().collect();
        for tab in &mut self.tabs {
            if Some(tab.id) != active
                && waiting.contains(&tab.id)
                && let TabKind::Terminal(term) = &mut tab.kind
            {
                term.yield_focus();
            }
        }
    }

    /// No conecta con los que faltan. Los que ya han entrado se quedan.
    pub(super) fn stop_connect_all(&mut self) {
        let Some(mut run) = self.connect_all.run.take() else {
            return;
        };
        if let Some(index) = run.batch.asking() {
            let host = run.batch.members()[index].id;
            self.rdp_prompt.take_if(|prompt| prompt.session.id == host);
        }
        for tab in run.batch.stop() {
            if let Some(index) = self.tabs.iter().position(|t| t.id == tab) {
                self.close_tab(index);
            }
        }
        self.finish_connect_all(run);
    }

    /// Han acabado todos (o se ha parado): se escribe en todos a la vez si
    /// se pidió, y se cuenta cómo ha ido.
    fn finish_connect_all(&mut self, mut run: Run) {
        let entered: BTreeSet<u64> = run.batch.entered().collect();
        let terminals: BTreeSet<u64> = self
            .tabs
            .iter()
            .filter(|tab| entered.contains(&tab.id))
            .filter(|tab| matches!(&tab.kind, TabKind::Terminal(term) if term.is_connected()))
            .map(|tab| tab.id)
            .collect();
        let mut typing = 0;
        if run.broadcast && !run.batch.is_stopped() && terminals.len() > 1 {
            typing = terminals.len();
            self.broadcast.enabled = true;
            self.broadcast.all = false;
            self.broadcast.chosen = terminals.clone();
        }
        // Con menos de dos no hay mosaico (se ha parado, o se han cerrado):
        // vuelve lo que hubiera.
        run.mosaic &= self.split.enabled && !self.split.all;
        if run.mosaic
            && self.split_tiles().len() < 2
            && let Some(before) = run.split_before.take()
        {
            self.split = before;
            run.mosaic = false;
        }
        self.settle_view(&run, &terminals, typing > 0);

        let report = run.batch.report(typing);
        if !report.text.is_empty() {
            self.notify(report.text, report.failed.is_some());
        }
        let mut item = run.item(run.batch.inside());
        if run.batch.is_stopped() {
            item = item.detail(tr("Parado"));
        }
        let ui = &mut self.connect_all;
        ui.finished.push(Finished {
            number: run.number,
            item: item.finished(report.failed.as_deref()),
            tabs: run.batch.failed_tabs().chain(entered).collect(),
        });
        if ui.finished.len() > MAX_FINISHED {
            ui.finished.remove(0);
        }
    }

    /// Al acabar, que se vea lo que se ha pedido: si la pestaña a la vista
    /// es una de la tanda que no ha entrado, o una que no cabe en el
    /// mosaico, se pasa a una que sí. En cualquier otra, es que el usuario
    /// se ha ido a ella: no se le mueve.
    fn settle_view(&mut self, run: &Run, terminals: &BTreeSet<u64>, typing: bool) {
        let mosaic = run.mosaic;
        let tiles: Vec<u64> = self
            .split_tiles()
            .into_iter()
            .map(|index| self.tabs[index].id)
            .collect();
        let active = self.tabs.get(self.active).map(|tab| tab.id);
        let lost = active.is_some_and(|id| {
            let failed = run.batch.failed_tabs().any(|tab| tab == id);
            let hidden = mosaic && tiles.len() > 1 && !tiles.contains(&id);
            (failed && (mosaic || typing))
                || (hidden && (failed || run.batch.entered().any(|tab| tab == id)))
        });
        if run.shown && !lost {
            return;
        }
        let wanted = terminals
            .iter()
            .copied()
            .find(|tab| !self.detach.has(*tab) && (!mosaic || tiles.contains(tab)))
            // Nada a la vista todavía: todas van sueltas, en su ventana.
            .or_else(|| run.batch.entered().next().filter(|_| !run.shown));
        if let Some(index) = wanted.and_then(|tab| self.tabs.iter().position(|t| t.id == tab)) {
            self.show_tab(index);
        }
    }

    /// Las tandas, para el panel de actividad.
    pub(super) fn connect_all_items(&self, items: &mut Vec<Item>) {
        if let Some(run) = &self.connect_all.run {
            let detail = if self.vault_dialog.is_some() {
                tr("Esperando al baúl…").to_string()
            } else {
                run.batch.doing()
            };
            items.push(run.item(run.batch.done()).detail(detail).stoppable());
        }
        items.extend(self.connect_all.finished.iter().map(|f| f.item.clone()));
    }

    /// Lleva a la pestaña de una tanda que más interesa: la que pregunta
    /// algo, la primera que no ha entrado, la que está conectando o, si no,
    /// la primera de todas.
    pub(super) fn show_connect_all(&mut self, number: u64) {
        let ui = &self.connect_all;
        let tabs: Vec<u64> = match (&ui.run, ui.finished.iter().find(|f| f.number == number)) {
            (Some(run), _) if run.number == number => run
                .batch
                .asking_tabs()
                .chain(run.batch.failed_tabs())
                .chain(run.batch.waiting_tabs())
                .chain(run.batch.entered())
                .collect(),
            (_, Some(finished)) => finished.tabs.clone(),
            _ => return,
        };
        let index = tabs
            .into_iter()
            .find_map(|id| self.tabs.iter().position(|tab| tab.id == id));
        match index {
            Some(index) => self.show_tab(index),
            None => self.notify(tr("Ya no queda abierta ninguna de sus pestañas"), false),
        }
    }
}

impl Run {
    /// Su fila en el panel de actividad, con `done` equipos hechos.
    fn item(&self, done: usize) -> Item {
        let total = self.batch.total();
        let what = match self.batch.members() {
            [only] => only.name.clone(),
            _ => trf!("{n} equipos de «{nombre}»", n = total, nombre = self.name),
        };
        Item::new(activity::Source::ConnectAll(self.number), what)
            .count(total)
            .steps(done as u64, total as u64)
    }
}

/// Un terminal abierto que se puede aprovechar: `Some(true)` si está
/// conectado, `Some(false)` si está en ello.
fn open_state(state: &ConnState) -> Option<bool> {
    match state {
        ConnState::Connected => Some(true),
        ConnState::Connecting => Some(false),
        ConnState::Closed(_) => None,
    }
}

/// Cómo va la pestaña de un equipo de la tanda.
fn seen(tab: &Tab) -> Seen {
    let failed = |why: &Option<String>| Seen::Failed(why.clone().unwrap_or_default());
    match &tab.kind {
        TabKind::Terminal(term) => match &term.state {
            ConnState::Connected => Seen::In,
            ConnState::Connecting if term.tmux.picker.is_some() => Seen::Choosing { inside: true },
            ConnState::Connecting => Seen::Connecting,
            // Entró y ya ha terminado (una orden al conectar que acaba con
            // la sesión): no es que no haya entrado.
            ConnState::Closed(_) if term.was_connected => Seen::In,
            ConnState::Closed(why) => failed(why),
        },
        TabKind::Sftp(view) => match &view.state {
            SftpState::Connecting(_) if view.asks_to_go_on_unencrypted() => {
                Seen::Choosing { inside: false }
            }
            SftpState::Connecting(_) => Seen::Connecting,
            SftpState::Ready => Seen::In,
            SftpState::Closed(why) => failed(why),
        },
        TabKind::Desktop(view) => match &view.state {
            DesktopState::Connecting(_) => Seen::Connecting,
            DesktopState::Connected => Seen::In,
            DesktopState::Closed(why) => failed(why),
        },
        // (Las demás no son la de ningún equipo.)
        _ => Seen::Gone,
    }
}

#[cfg(test)]
mod tests;
