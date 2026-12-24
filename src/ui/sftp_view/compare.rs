//! «Comparar…»: la carpeta local frente a la remota, con sus subcarpetas,
//! sin tocar nada. Ocupa el sitio de los dos paneles (la cola de
//! transferencias sigue debajo): en lista o en árbol, con filtros por tipo
//! de diferencia y por nombre, la opción de comparar también el contenido
//! (suma SHA-256) y, desde la selección, copiar hacia un lado u otro.
//!
//! El recorrido y la clasificación son los de la sincronización
//! ([`crate::sftp::compare`]); las copias van como un plan de sincronización
//! de un solo elemento (con nombre provisional y la fecha del origen), así
//! que al terminar el elemento queda igual en los dos lados.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use egui::RichText;

use super::{SftpState, SftpView};
use crate::i18n::tr;
use crate::mask;
use crate::sftp::compare::{self, Category, Checksums, CompareItem, Content};
use crate::sftp::{SftpCmd, SyncFile, SyncItem, SyncOp, SyncScan, SyncState};
use crate::trf;
use crate::ui::util::{format_size, format_time};

/// Qué grupos se enseñan. Los iguales, de fábrica, no.
struct Show {
    only_local: bool,
    only_remote: bool,
    different: bool,
    equal: bool,
    other: bool,
}

impl Show {
    fn get(&self, category: Category) -> bool {
        match category {
            Category::OnlyLocal => self.only_local,
            Category::OnlyRemote => self.only_remote,
            Category::Different => self.different,
            Category::Equal => self.equal,
            Category::Other => self.other,
        }
    }
}

/// Una fila de la lista: un elemento de la comparación o, en el árbol, una
/// carpeta que está en los dos lados.
struct Row {
    depth: usize,
    path: String,
    /// Lo que se pinta: la ruta entera en la lista, el nombre en el árbol.
    name: String,
    is_dir: bool,
    item: Option<usize>,
}

/// Lo que se pide a la vista.
pub(super) enum Action {
    Close,
    Rescan,
    Hash(Vec<(String, u64)>),
    CancelHash,
    Copy {
        upload: bool,
        label: String,
        items: Vec<SyncItem>,
    },
    /// Ver las diferencias de un fichero que está en los dos lados, con su
    /// ruta relativa a las dos carpetas.
    Diff(String),
}

pub(super) struct CompareView {
    pub(super) scan_id: u64,
    pub(super) local: PathBuf,
    pub(super) remote: String,
    /// Carpeta que se está recorriendo.
    current: String,
    error: Option<String>,
    scan: Option<SyncScan>,
    items: Vec<CompareItem>,
    /// Sumas calculadas hasta ahora.
    sums: Checksums,
    /// Cálculo de sumas en marcha.
    pub(super) hashing: Option<u64>,
    hash_done: (u64, u64),
    hash_current: String,
    hash_note: Option<(String, bool)>,
    /// Casilla «comparar también el contenido».
    content: bool,
    /// El servidor deja calcular sumas (hace falta SSH: en FTP, no).
    pub(super) can_hash: bool,
    /// Hay que pedir las sumas en cuanto se pueda.
    pending_hash: bool,
    show: Show,
    filter: String,
    tree: bool,
    collapsed: BTreeSet<String>,
    selected: Option<String>,
    /// Copias lanzadas desde aquí: transferencia → (lo copiado, hacia el
    /// servidor).
    pub(super) copies: HashMap<u64, (Vec<SyncItem>, bool)>,
    rows: Vec<Row>,
    dirty: bool,
    /// Sin conexión: se puede mirar lo comparado, pero no hacer nada.
    frozen: bool,
}

impl CompareView {
    pub(super) fn new(scan_id: u64, local: PathBuf, remote: String) -> Self {
        Self {
            scan_id,
            local,
            remote,
            current: String::new(),
            error: None,
            scan: None,
            items: vec![],
            sums: Checksums::default(),
            hashing: None,
            hash_done: (0, 0),
            hash_current: String::new(),
            hash_note: None,
            content: false,
            can_hash: true,
            pending_hash: false,
            show: Show {
                only_local: true,
                only_remote: true,
                different: true,
                equal: false,
                other: true,
            },
            filter: String::new(),
            tree: false,
            collapsed: BTreeSet::new(),
            selected: None,
            copies: HashMap::new(),
            rows: vec![],
            dirty: true,
            frozen: false,
        }
    }

    /// Se vuelve a comparar (con la comparación `scan_id`): se conservan los
    /// filtros y la selección.
    pub(super) fn restart(&mut self, scan_id: u64) {
        self.scan_id = scan_id;
        self.current.clear();
        self.error = None;
        self.scan = None;
        self.items.clear();
        self.sums = Checksums::default();
        self.hashing = None;
        self.hash_note = None;
        self.pending_hash = self.content;
        self.copies.clear();
        self.dirty = true;
    }

    /// Hay un recorrido o un cálculo de sumas en marcha.
    pub(super) fn running(&self) -> Vec<u64> {
        let scanning = (self.scan.is_none() && self.error.is_none()).then_some(self.scan_id);
        scanning.into_iter().chain(self.hashing).collect()
    }

    /// Se ha caído la conexión: lo que estaba en marcha (el recorrido, las
    /// sumas y las copias `cut`) ya no acaba.
    pub(super) fn interrupted(&mut self, cut: &HashSet<u64>, why: &str) {
        for id in self.running() {
            if id == self.scan_id && self.scan.is_none() {
                self.scanned(Err(why.to_string()));
            } else {
                self.checksummed(id, Err(why.to_string()));
            }
        }
        self.copies.retain(|id, _| !cut.contains(id));
    }

    pub(super) fn progress(&mut self, id: u64, done: u64, total: u64, current: String) {
        if id == self.scan_id && self.scan.is_none() {
            self.current = current;
        } else if self.hashing == Some(id) {
            self.hash_done = (done, total);
            self.hash_current = current;
        }
    }

    pub(super) fn scanned(&mut self, result: Result<SyncScan, String>) {
        match result {
            Ok(scan) => {
                self.items = compare::compare(&scan);
                self.scan = Some(scan);
                self.pending_hash = self.content;
            }
            Err(e) => self.error = Some(e),
        }
        self.dirty = true;
    }

    pub(super) fn checksummed(&mut self, id: u64, result: Result<Checksums, String>) {
        if self.hashing != Some(id) {
            return;
        }
        self.hashing = None;
        match result {
            Ok(sums) => {
                self.sums.local.extend(sums.local);
                self.sums.remote.extend(sums.remote);
                if let Some(why) = sums.remote_unavailable {
                    self.hash_note = Some((why.clone(), true));
                    self.sums.remote_unavailable = Some(why);
                }
                compare::apply_checksums(&mut self.items, &self.sums);
            }
            Err(e) => {
                let cancelled = e == tr("Cancelado");
                self.hash_note = Some(if cancelled {
                    (tr("Comparación del contenido cancelada").to_string(), false)
                } else {
                    (
                        trf!("No se pudo comparar el contenido: {error}", error = e),
                        true,
                    )
                });
                if cancelled {
                    self.content = false;
                }
            }
        }
        self.dirty = true;
    }

    /// Una transferencia ha terminado; si era una copia lanzada desde aquí
    /// y ha ido bien, lo copiado ya es igual en los dos lados.
    pub(super) fn transfer_finished(&mut self, id: u64, ok: bool) {
        let Some((items, upload)) = self.copies.remove(&id) else {
            return;
        };
        let Some(scan) = &mut self.scan else {
            return;
        };
        if !ok {
            return;
        }
        let (from, to) = if upload {
            (&scan.local, &mut scan.remote)
        } else {
            (&scan.remote, &mut scan.local)
        };
        for item in &items {
            if item.is_dir {
                to.dirs.insert(item.path.clone());
            } else if let Some(file) = from.files.get(&item.path) {
                to.files.insert(item.path.clone(), *file);
                // Copiado tal cual: su suma es la del origen.
                let (sums_from, sums_to) = if upload {
                    (&self.sums.local, &mut self.sums.remote)
                } else {
                    (&self.sums.remote, &mut self.sums.local)
                };
                match sums_from.get(&item.path) {
                    Some(Ok(sum)) => {
                        sums_to.insert(item.path.clone(), Ok(sum.clone()));
                    }
                    _ => {
                        sums_to.remove(&item.path);
                    }
                }
            }
        }
        self.items = compare::compare(scan);
        compare::apply_checksums(&mut self.items, &self.sums);
        self.dirty = true;
    }

    fn item(&self, path: &str) -> Option<&CompareItem> {
        self.items.iter().find(|i| i.path == path)
    }

    fn passes(&self, item: &CompareItem, needle: &str) -> bool {
        self.show.get(item.category())
            && (needle.is_empty() || crate::palette::normalize(&item.path).contains(needle))
    }

    /// Filas que se ven con los filtros y las carpetas plegadas de ahora.
    fn build_rows(&self) -> Vec<Row> {
        let needle = crate::palette::normalize(self.filter.trim());
        if !self.tree {
            return self
                .items
                .iter()
                .enumerate()
                .filter(|(_, item)| self.passes(item, &needle))
                .map(|(index, item)| Row {
                    depth: 0,
                    path: item.path.clone(),
                    name: item.path.clone(),
                    is_dir: item.is_dir,
                    item: Some(index),
                })
                .collect();
        }

        #[derive(Default)]
        struct Node {
            children: BTreeMap<String, Node>,
            item: Option<usize>,
            is_dir: bool,
        }
        let mut root = Node::default();
        for (index, item) in self.items.iter().enumerate() {
            let parts: Vec<&str> = item.path.split('/').collect();
            let mut node = &mut root;
            for (k, part) in parts.iter().enumerate() {
                node = node.children.entry(part.to_string()).or_default();
                node.is_dir |= k + 1 < parts.len();
            }
            node.item = Some(index);
            node.is_dir |= item.is_dir;
        }
        // Devuelve si el nodo o algo de dentro se ve; las filas de dentro
        // solo se añaden si la carpeta no está plegada.
        fn visit(
            view: &CompareView,
            node: &Node,
            path: &str,
            name: &str,
            depth: usize,
            needle: &str,
            rows: &mut Vec<Row>,
        ) -> bool {
            let mut children: Vec<(&String, &Node)> = node.children.iter().collect();
            children.sort_by_key(|(name, child)| (!child.is_dir, name.to_lowercase()));
            let mut inner = vec![];
            let mut any = false;
            for (child_name, child) in children {
                let child_path = if path.is_empty() {
                    child_name.clone()
                } else {
                    format!("{path}/{child_name}")
                };
                any |= visit(
                    view,
                    child,
                    &child_path,
                    child_name,
                    depth + 1,
                    needle,
                    &mut inner,
                );
            }
            let own = node
                .item
                .is_some_and(|i| view.passes(&view.items[i], needle));
            let visible = own || any;
            if visible && !path.is_empty() {
                rows.push(Row {
                    depth,
                    path: path.to_string(),
                    name: name.to_string(),
                    is_dir: node.is_dir,
                    item: node.item,
                });
            }
            if path.is_empty() || !view.collapsed.contains(path) {
                rows.append(&mut inner);
            }
            visible
        }
        let mut rows = vec![];
        visit(self, &root, "", "", 0, &needle, &mut rows);
        // Sin la raíz, la profundidad empieza en uno.
        for row in &mut rows {
            row.depth -= 1;
        }
        rows
    }

    /// Lo que se copiaría de `path` (un fichero, o una carpeta con lo que
    /// falta o difiere dentro) hacia el servidor (`upload`) o hacia aquí.
    fn copy_items(&self, path: &str, is_dir: bool, upload: bool) -> Vec<SyncItem> {
        let op = if upload {
            SyncOp::Upload
        } else {
            SyncOp::Download
        };
        let only_source = if upload {
            Category::OnlyLocal
        } else {
            Category::OnlyRemote
        };
        let source_file = |item: &CompareItem| if upload { item.local } else { item.remote };
        let wanted = |item: &CompareItem| match item.category() {
            Category::Other | Category::Equal => false,
            category if category == only_source => true,
            Category::Different => source_file(item).is_some(),
            _ => false,
        };
        let to_item = |item: &CompareItem| SyncItem {
            path: item.path.clone(),
            is_dir: item.is_dir,
            state: item.state,
            op,
            size: source_file(item).map_or(0, |f| f.size),
        };
        if !is_dir {
            return self
                .item(path)
                .filter(|item| !item.is_dir && item.category() != Category::Other)
                .filter(|item| source_file(item).is_some())
                .map(to_item)
                .into_iter()
                .collect();
        }
        let prefix = format!("{path}/");
        self.items
            .iter()
            .filter(|item| item.path == path || item.path.starts_with(&prefix))
            .filter(|item| wanted(item))
            .map(to_item)
            .collect()
    }

    /// Cuántos hay de cada grupo (ficheros y carpetas que están en un lado).
    fn counts(&self) -> BTreeMap<Category, usize> {
        let mut counts = BTreeMap::new();
        for item in &self.items {
            *counts.entry(item.category()).or_insert(0) += 1;
        }
        counts
    }

    pub(super) fn ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        ui.horizontal(|ui| {
            ui.heading(tr("Comparar carpetas"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr("✖ Cerrar la comparación")).clicked() {
                    action = Some(Action::Close);
                }
                if (self.scan.is_some() || self.error.is_some())
                    && ui
                        .add_enabled(!self.frozen, egui::Button::new(tr("⟳ Volver a comparar")))
                        .clicked()
                {
                    action = Some(Action::Rescan);
                }
            });
        });
        egui::Grid::new("sftp_compare_roots")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label(tr("Local:"));
                let local = self.local.display().to_string();
                let local = RichText::new(mask::names(&local)).monospace();
                ui.add(egui::Label::new(local).truncate());
                ui.end_row();
                ui.label(tr("Remoto:"));
                let remote = RichText::new(mask::names(&self.remote)).monospace();
                ui.add(egui::Label::new(remote).truncate());
                ui.end_row();
            });
        ui.separator();
        if let Some(error) = &self.error {
            ui.colored_label(
                ui.visuals().error_fg_color,
                trf!(
                    "No se pudieron comparar las carpetas: {error}",
                    error = mask::message(error)
                ),
            );
            return action;
        }
        if self.scan.is_none() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr("Comparando las dos carpetas…"));
            });
            ui.add(egui::Label::new(RichText::new(mask::names(&self.current)).weak()).truncate());
            if ui.button(tr("Cancelar")).clicked() {
                action = Some(Action::Close);
            }
            return action;
        }

        if self.pending_hash && self.hashing.is_none() && action.is_none() && !self.frozen {
            self.pending_hash = false;
            let (files, left_out) = compare::hash_candidates(&self.items);
            self.hash_note = match left_out {
                0 if files.is_empty() => Some((
                    tr("No hay ficheros del mismo tamaño en los dos lados: no hace falta mirar el contenido.")
                        .to_string(),
                    false,
                )),
                0 => None,
                n => Some((
                    trf!(
                        "Por los límites ({max} ficheros, {size} por lado), {n} ficheros se quedan sin comparar por contenido.",
                        max = compare::MAX_HASH_FILES,
                        size = format_size(compare::MAX_HASH_BYTES),
                        n
                    ),
                    true,
                )),
            };
            if !files.is_empty() {
                self.hash_done = (0, 0);
                action = Some(Action::Hash(files));
            }
        }

        self.filters_ui(ui, &mut action);
        ui.separator();

        if self.dirty {
            self.rows = self.build_rows();
            self.dirty = false;
        }
        if let Some(path) = self.selected.clone()
            && let Some(row) = self.rows.iter().find(|r| r.path == path)
        {
            let (is_dir, item) = (row.is_dir, row.item);
            egui::Panel::bottom("sftp_compare_detail").show(ui, |ui| {
                ui.add_space(4.0);
                if let Some(copy) = self.detail_ui(ui, &path, is_dir, item) {
                    action = Some(copy);
                }
            });
        }
        self.rows_ui(ui);
        action
    }

    fn filters_ui(&mut self, ui: &mut egui::Ui, action: &mut Option<Action>) {
        let counts = self.counts();
        let count = |category| counts.get(&category).copied().unwrap_or(0);
        ui.horizontal_wrapped(|ui| {
            let groups = [
                (
                    Category::OnlyLocal,
                    trf!("Solo en local ({n})", n = count(Category::OnlyLocal)),
                    &mut self.show.only_local,
                ),
                (
                    Category::OnlyRemote,
                    trf!("Solo en el servidor ({n})", n = count(Category::OnlyRemote)),
                    &mut self.show.only_remote,
                ),
                (
                    Category::Different,
                    trf!("Distintos ({n})", n = count(Category::Different)),
                    &mut self.show.different,
                ),
                (
                    Category::Equal,
                    trf!("Iguales ({n})", n = count(Category::Equal)),
                    &mut self.show.equal,
                ),
                (
                    Category::Other,
                    trf!("No se comparan ({n})", n = count(Category::Other)),
                    &mut self.show.other,
                ),
            ];
            for (_, label, flag) in groups {
                self.dirty |= ui.checkbox(flag, label).changed();
            }
        });
        ui.horizontal(|ui| {
            self.dirty |= ui.radio_value(&mut self.tree, false, tr("Lista")).changed();
            self.dirty |= ui.radio_value(&mut self.tree, true, tr("Árbol")).changed();
            ui.separator();
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text(tr("Filtrar por nombre…"))
                    .desired_width(220.0),
            );
            self.dirty |= resp.changed();
        });
        ui.horizontal(|ui| {
            let resp = ui
                .add_enabled(
                    self.hashing.is_none() && self.can_hash && !self.frozen,
                    egui::Checkbox::new(
                        &mut self.content,
                        tr("Comparar también el contenido (SHA-256)"),
                    ),
                )
                .on_hover_text(tr(
                    "Calcula la suma de los ficheros que están en los dos lados con el mismo \
                     tamaño: aquí leyéndolos y en el servidor con sha256sum. Con ficheros grandes \
                     puede tardar; se puede cancelar.",
                ));
            let resp = if self.can_hash {
                resp
            } else {
                resp.on_disabled_hover_text(tr(
                    "No disponible en FTP: hace falta ejecutar sha256sum en el servidor, y eso \
                     solo se puede por SSH",
                ))
            };
            if resp.changed() && self.content {
                self.pending_hash = true;
            }
            if self.hashing.is_some() {
                let (done, total) = self.hash_done;
                let frac = if total > 0 {
                    done as f32 / total as f32
                } else {
                    0.0
                };
                ui.add(
                    egui::ProgressBar::new(frac)
                        .desired_width(200.0)
                        .text(format!("{} / {}", format_size(done), format_size(total))),
                );
                if ui.small_button(tr("Cancelar")).clicked() {
                    *action = Some(Action::CancelHash);
                }
                ui.add(
                    egui::Label::new(RichText::new(mask::names(&self.hash_current)).weak())
                        .truncate(),
                );
            }
        });
        if let Some((note, warn)) = &self.hash_note {
            let color = if *warn {
                crate::theme::warn_color()
            } else {
                ui.visuals().weak_text_color()
            };
            ui.colored_label(color, mask::message(note));
        }
    }

    fn rows_ui(&mut self, ui: &mut egui::Ui) {
        if self.rows.is_empty() {
            ui.label(
                RichText::new(if self.items.is_empty() {
                    tr("Las dos carpetas están vacías.")
                } else if self.items.iter().all(|i| i.category() == Category::Equal) {
                    tr("Las dos carpetas tienen lo mismo.")
                } else {
                    tr("Nada que enseñar con estos filtros.")
                })
                .weak(),
            );
            return;
        }
        let row_height = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
        let rows = std::mem::take(&mut self.rows);
        let mut toggle = None;
        let mut select = None;
        let list_id = ui.scope_id().with("sftp_compare_rows");
        egui::ScrollArea::vertical()
            .id_salt("sftp_compare_rows")
            .auto_shrink([false, false])
            .show_rows(ui, row_height, rows.len(), |ui, range| {
                for row in &rows[range] {
                    let width = ui.available_width();
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(width, row_height), egui::Sense::hover());
                    let response = ui.interact(rect, list_id.with(&row.path), egui::Sense::click());
                    let selected = self.selected.as_deref() == Some(row.path.as_str());
                    if selected {
                        ui.painter()
                            .rect_filled(rect, 3.0, ui.visuals().selection.bg_fill);
                    } else if response.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            3.0,
                            ui.visuals().widgets.hovered.weak_bg_fill,
                        );
                    }
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let indent = 6.0 + row.depth as f32 * 16.0;
                    let mut x = rect.min.x + indent;
                    // El triángulo para plegar las carpetas del árbol.
                    let arrow = egui::Rect::from_center_size(
                        egui::pos2(x + 6.0, rect.center().y),
                        egui::vec2(12.0, 12.0),
                    );
                    if self.tree && row.is_dir {
                        let open = !self.collapsed.contains(&row.path);
                        let c = arrow.center();
                        let points = if open {
                            vec![
                                c + egui::vec2(-4.0, -2.5),
                                c + egui::vec2(4.0, -2.5),
                                c + egui::vec2(0.0, 3.0),
                            ]
                        } else {
                            vec![
                                c + egui::vec2(-2.5, -4.0),
                                c + egui::vec2(3.0, 0.0),
                                c + egui::vec2(-2.5, 4.0),
                            ]
                        };
                        ui.painter().add(egui::Shape::convex_polygon(
                            points,
                            ui.visuals().text_color(),
                            egui::Stroke::NONE,
                        ));
                    }
                    if self.tree {
                        x += 16.0;
                    }
                    let item = row.item.map(|i| &self.items[i]);
                    let (reason, color) = match item {
                        Some(item) => (reason(item), category_color(ui, item.category())),
                        None => (String::new(), ui.visuals().weak_text_color()),
                    };
                    let reason_rect = ui.painter().text(
                        egui::pos2(rect.max.x - 6.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        reason,
                        egui::FontId::proportional(font.size - 1.5),
                        color,
                    );
                    let icon = if row.is_dir { "📁" } else { "📄" };
                    let slash = if row.is_dir && !self.tree { "/" } else { "" };
                    let name_rect = egui::Rect::from_min_max(
                        egui::pos2(x, rect.min.y),
                        egui::pos2(reason_rect.min.x - 10.0, rect.max.y),
                    );
                    ui.painter().with_clip_rect(name_rect).text(
                        egui::pos2(x, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        format!("{icon} {}{slash}", mask::names(&row.name)),
                        font,
                        ui.visuals().text_color(),
                    );
                    let on_arrow = response.interact_pointer_pos().is_some_and(|p| p.x < x);
                    if row.is_dir
                        && self.tree
                        && (response.double_clicked() || (response.clicked() && on_arrow))
                    {
                        toggle = Some(row.path.clone());
                    } else if response.clicked() {
                        select = Some(row.path.clone());
                    }
                }
            });
        self.rows = rows;
        if let Some(path) = toggle {
            if !self.collapsed.remove(&path) {
                self.collapsed.insert(path);
            }
            self.dirty = true;
        }
        if let Some(path) = select {
            self.selected = Some(path);
        }
    }

    /// Lo que se sabe del elemento elegido y los botones para copiarlo.
    fn detail_ui(
        &self,
        ui: &mut egui::Ui,
        path: &str,
        is_dir: bool,
        item: Option<usize>,
    ) -> Option<Action> {
        let item = item.map(|i| &self.items[i]);
        ui.add(egui::Label::new(RichText::new(mask::names(path)).monospace().strong()).truncate());
        let side = |file: Option<SyncFile>, here: bool| match (file, here) {
            (Some(f), _) => format!(
                "{}   {}",
                format_size(f.size),
                f.mtime.map(format_time).unwrap_or_default()
            ),
            (None, true) => tr("carpeta").to_string(),
            (None, false) => tr("no está").to_string(),
        };
        if let Some(item) = item {
            let (in_local, in_remote) = match item.state {
                SyncState::OnlyLocal => (true, false),
                SyncState::OnlyRemote => (false, true),
                _ => (true, true),
            };
            egui::Grid::new("sftp_compare_detail_grid")
                .num_columns(2)
                .spacing([14.0, 2.0])
                .show(ui, |ui| {
                    ui.label(tr("Local:"));
                    ui.label(side(item.local, item.is_dir && in_local));
                    ui.end_row();
                    ui.label(tr("Servidor:"));
                    ui.label(side(item.remote, item.is_dir && in_remote));
                    ui.end_row();
                    let content = match &item.content {
                        Content::NotChecked => None,
                        Content::Same => Some(tr("el mismo (SHA-256)").to_string()),
                        Content::Different => Some(tr("distinto (SHA-256)").to_string()),
                        Content::Unknown(why) => {
                            Some(trf!("no se sabe: {why}", why = mask::message(why)))
                        }
                    };
                    if let Some(content) = content {
                        ui.label(tr("Contenido:"));
                        ui.label(content);
                        ui.end_row();
                    }
                });
            ui.label(RichText::new(reason(item)).weak());
        }
        let mut action = None;
        // Un fichero que está en los dos lados se puede abrir para ver en
        // qué se diferencia.
        if let Some(item) = item
            && !item.is_dir
            && item.local.is_some()
            && item.remote.is_some()
            && ui
                .button(tr("🔍 Ver las diferencias…"))
                .on_hover_text(tr(
                    "Abre los dos ficheros lado a lado, con las líneas que cambian marcadas",
                ))
                .clicked()
        {
            action = Some(Action::Diff(path.to_string()));
        }
        ui.horizontal(|ui| {
            for upload in [true, false] {
                let items = self.copy_items(path, is_dir, upload);
                let exists_there = item.is_some_and(|i| {
                    if upload {
                        i.remote.is_some()
                    } else {
                        i.local.is_some()
                    }
                });
                let label = match (is_dir, upload, exists_there) {
                    (true, true, _) => trf!(
                        "⬆ Copiar al servidor lo que falta o difiere ({n})",
                        n = items.len()
                    ),
                    (true, false, _) => trf!(
                        "⬇ Copiar a local lo que falta o difiere ({n})",
                        n = items.len()
                    ),
                    (false, true, true) => tr("⬆ Sustituir en el servidor").to_string(),
                    (false, true, false) => tr("⬆ Copiar al servidor").to_string(),
                    (false, false, true) => tr("⬇ Sustituir en local").to_string(),
                    (false, false, false) => tr("⬇ Copiar a local").to_string(),
                };
                if ui
                    .add_enabled(!items.is_empty(), egui::Button::new(label))
                    .clicked()
                {
                    let label = if upload {
                        trf!("Copiar {path} al servidor", path)
                    } else {
                        trf!("Copiar {path} a local", path)
                    };
                    action = Some(Action::Copy {
                        upload,
                        label,
                        items,
                    });
                }
            }
        });
        action
    }
}

/// Por qué un elemento está en su grupo.
fn reason(item: &CompareItem) -> String {
    use SyncState::*;
    let text = match (item.state, &item.content) {
        (OnlyLocal, _) => tr("solo en local"),
        (OnlyRemote, _) => tr("solo en el servidor"),
        (TypeConflict, _) => tr("fichero en un lado y carpeta en el otro"),
        (Ignored, _) => tr("enlace o fichero especial: no se compara"),
        (Equal, Content::Same) => tr("igual (mismo contenido)"),
        (Equal, Content::Different) => tr("mismo tamaño y fecha, distinto contenido"),
        (Equal, _) => tr("igual"),
        (_, Content::Same) => tr("mismo contenido, distinta fecha"),
        (LocalNewer, _) => tr("más reciente en local"),
        (RemoteNewer, _) => tr("más reciente en el servidor"),
        (Differ, _) => tr("misma fecha y distinto tamaño"),
    };
    match (item.local, item.remote) {
        (Some(l), Some(r)) if l.size != r.size => {
            format!(
                "{}  ·  {} / {}",
                text,
                format_size(l.size),
                format_size(r.size)
            )
        }
        (Some(f), _) | (None, Some(f)) => format!("{}  ·  {}", text, format_size(f.size)),
        (None, None) => text.to_string(),
    }
}

fn category_color(ui: &egui::Ui, category: Category) -> egui::Color32 {
    match category {
        Category::OnlyLocal | Category::OnlyRemote => crate::theme::warn_color(),
        Category::Different => ui.visuals().error_fg_color,
        Category::Equal => crate::theme::ok_color(),
        Category::Other => ui.visuals().weak_text_color(),
    }
}

impl SftpView {
    /// Abre la comparación de la carpeta local con la remota.
    pub(super) fn open_compare(&mut self) {
        if self.state != SftpState::Ready {
            return;
        }
        let id = self.new_id();
        let _ = self.remote.client.cmd.send(SftpCmd::SyncScan {
            id,
            local: self.local_path.clone(),
            remote: self.remote.path.clone(),
        });
        let mut compare = CompareView::new(id, self.local_path.clone(), self.remote.path.clone());
        compare.can_hash = self.remote.features.ssh;
        self.compare = Some(Box::new(compare));
    }

    pub(super) fn compare_ui(&mut self, ui: &mut egui::Ui) {
        let frozen = self.state != SftpState::Ready;
        let Some(action) = self.compare.as_mut().and_then(|c| {
            c.frozen = frozen;
            c.ui(ui)
        }) else {
            return;
        };
        let Some(compare) = self.compare.as_ref() else {
            return;
        };
        let (local, remote) = (compare.local.clone(), compare.remote.clone());
        match action {
            Action::Close => {
                for id in compare.running() {
                    let _ = self.remote.client.cmd.send(SftpCmd::Cancel(id));
                }
                self.compare = None;
            }
            Action::Rescan => {
                for id in compare.running() {
                    let _ = self.remote.client.cmd.send(SftpCmd::Cancel(id));
                }
                let id = self.new_id();
                let _ = self
                    .remote
                    .client
                    .cmd
                    .send(SftpCmd::SyncScan { id, local, remote });
                if let Some(compare) = &mut self.compare {
                    compare.restart(id);
                }
            }
            Action::Hash(files) => {
                let id = self.new_id();
                let _ = self.remote.client.cmd.send(SftpCmd::Checksums {
                    id,
                    local,
                    remote,
                    files,
                });
                if let Some(compare) = &mut self.compare {
                    compare.hashing = Some(id);
                }
            }
            Action::CancelHash => {
                if let Some(id) = compare.hashing {
                    let _ = self.remote.client.cmd.send(SftpCmd::Cancel(id));
                }
            }
            Action::Copy {
                upload,
                label,
                items,
            } => {
                let id = self.run_sync(label, local, remote, items.clone());
                if let Some(compare) = &mut self.compare {
                    compare.copies.insert(id, (items, upload));
                }
            }
            Action::Diff(rel) => {
                let here = rel.split('/').fold(local, |path, part| path.join(part));
                let there = rel
                    .split('/')
                    .fold(remote, |path, part| crate::sftp::join_remote(&path, part));
                self.requests.compare =
                    Some((super::FileRef::Local(here), super::FileRef::Tab(there)));
            }
        }
    }
}
