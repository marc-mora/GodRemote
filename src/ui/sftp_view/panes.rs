//! Los paneles con un servidor. El de la derecha es siempre el de la
//! pestaña; el de la izquierda enseña este equipo o, si se elige en su
//! cabecera, otro servidor guardado (SFTP o FTP), con su propia conexión.
//! Entre dos paneles con servidor, pasar ficheros es copiar de un servidor a
//! otro a través de este equipo ([`crate::sftp::SftpCmd::CopyRemote`]): el
//! servidor de origen lee y escribe en el sistema de ficheros que le presta
//! la tarea del otro panel ([`crate::sftp::SftpCmd::ShareFs`]).
//!
//! La vista no conoce el árbol de equipos: pide a la aplicación la lista
//! para elegir ([`super::Requests::left_hosts`]) y la conexión del elegido
//! ([`super::Requests::open_left`], que contesta con
//! [`SftpView::attach_left`]). Lo único que mira por su cuenta son las notas
//! de los equipos ([`crate::ui::tree_look_view`]).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use egui::RichText;
use tokio::sync::oneshot;
use uuid::Uuid;

use super::drop::{self, DropSpot};
use super::select::Selection;
use super::sudo::Sudo;
use super::{Dialog, SftpState, SftpView, TransferKind, TransferRow, TransferState, ftp};
use crate::i18n::tr;
use crate::old_algorithms::{Notes, Refused};
use crate::sftp::root::PaneLink;
use crate::sftp::{
    Features, OnConflict, RemoteEntry, RemoteTarget, SftpClient, SftpCmd, join_remote,
};
use crate::tags::{self, Query, Searchable};
use crate::trf;
use crate::ui::Reconnect;
use crate::ui::tags_view::completions_ui;
use crate::ui::watch_view::Declined;
use crate::ui::{chrome, notes_view, tree_look_view};

/// Qué enseña un panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::ui) enum Place {
    /// Este equipo, en el panel izquierdo.
    Local,
    /// Otro servidor, en el panel izquierdo.
    Left,
    /// El servidor de la pestaña, en el panel derecho.
    Right,
}

/// Un panel con un servidor: su conexión y lo que se ve de él.
pub(super) struct RemotePane {
    pub(super) client: SftpClient,
    /// Carpeta inicial del usuario en el servidor (para expandir `~`).
    pub(super) home: String,
    /// Lo que admite la conexión (SFTP: todo).
    pub(super) features: Features,
    /// Carpeta en la que abrir al conectar (la de un enlace sftp://, la
    /// última que se vio de ese equipo…).
    pub(super) start_dir: Option<String>,
    /// FTP sin cifrar: pregunta antes de enviar la contraseña.
    pub(super) plain_warning: Option<ftp::PlainPrompt>,
    /// Carpeta que se ve y lo escrito en su barra de ruta.
    pub(super) path: String,
    pub(super) edit: String,
    pub(super) entries: Vec<RemoteEntry>,
    pub(super) sel: Selection,
    pub(super) loading: bool,
    /// Modo sudo de este panel (véase [`super::sudo`]).
    pub(super) sudo: Sudo,
    /// Estaba encendido al caerse la conexión: al volver se dice que ya no.
    pub(super) sudo_lost: bool,
    /// Por aquí usan su sesión de root los ficheros que se abren desde él.
    pub(super) root: PaneLink,
    /// Carpeta a la que se quiere volver al conectar (la de la última vez, al
    /// reabrir la pestaña); hasta llegar a ella, sigue siendo la suya.
    pub(super) back_to: Option<String>,
    /// Esta conexión ha llegado a estar lista.
    pub(super) was_ready: bool,
    /// Los intentos de volver a conectar (véase [`super::outage`]).
    pub(super) reconnect: Option<Reconnect>,
    /// El siguiente espera a que vuelva el terminal del que salió: va por su
    /// conexión.
    pub(super) after_terminal: bool,
    /// Lo que habría preguntado el intento en curso, si va solo.
    pub(super) declined: Option<Arc<Declined>>,
}

impl RemotePane {
    pub(super) fn new(client: SftpClient) -> Self {
        Self {
            client,
            home: String::new(),
            features: Features::SFTP,
            start_dir: None,
            plain_warning: None,
            path: String::new(),
            edit: String::new(),
            entries: vec![],
            sel: Selection::default(),
            loading: false,
            sudo: Sudo::default(),
            sudo_lost: false,
            root: PaneLink::default(),
            back_to: None,
            was_ready: false,
            reconnect: None,
            after_terminal: false,
            declined: None,
        }
    }

    /// Pide el contenido de una carpeta. (Sin conexión no hay quien lo dé.)
    pub(super) fn list(&mut self, path: String) {
        self.loading = self.client.cmd.send(SftpCmd::List(path)).is_ok();
    }

    /// Una ruta del servidor con `~` expandido a la carpeta del usuario.
    pub(super) fn expand_home(&self, path: &str) -> String {
        match path.strip_prefix('~') {
            Some(rest) if !self.home.is_empty() && (rest.is_empty() || rest.starts_with('/')) => {
                format!("{}{rest}", self.home.trim_end_matches('/'))
            }
            _ => path.to_string(),
        }
    }

    /// La conexión está lista: se va a la carpeta en la que se estaba, a la
    /// pedida o a la inicial.
    pub(super) fn ready(&mut self, home: String) {
        self.home = home.clone();
        self.was_ready = true;
        self.declined = None;
        let back = match &self.back_to {
            Some(dir) => Some(self.expand_home(dir)),
            None => self.known().then(|| self.path.clone()),
        };
        if let Some(dir) = back {
            self.loading = true;
            let _ = self.client.cmd.send(SftpCmd::ListNearest(dir));
            return;
        }
        self.path = home.clone();
        self.edit = home.clone();
        self.list(home);
        if let Some(dir) = self.start_dir.take() {
            let dir = self.expand_home(&dir);
            self.list(if dir.is_empty() { "/".into() } else { dir });
        }
    }

    /// Ha llegado el contenido de una carpeta.
    pub(super) fn listing(&mut self, path: String, entries: Vec<RemoteEntry>) {
        self.loading = false;
        self.back_to = None;
        if path != self.path {
            self.sel.clear();
        }
        self.edit = path.clone();
        self.path = path;
        self.entries = entries;
        let names: BTreeSet<&str> = self.entries.iter().map(|e| e.name.as_str()).collect();
        self.sel.retain(|n| names.contains(n));
    }

    /// Una orden falló: la barra de ruta vuelve a la carpeta que se ve.
    pub(super) fn failed(&mut self) {
        self.loading = false;
        self.edit = self.path.clone();
        // Ni la carpeta a la que se volvía ni ninguna de las de encima: a la
        // inicial.
        if self.was_ready && !self.known() && self.back_to.take().is_some() {
            self.list(self.home.clone());
        }
    }
}

/// Un equipo guardado que se puede abrir en el panel izquierdo (lo da la
/// aplicación, que conoce el árbol).
#[derive(Debug, Clone, PartialEq)]
pub struct PaneHost {
    pub id: Uuid,
    pub name: String,
    /// Su carpeta del árbol y `usuario@equipo:puerto`.
    pub detail: String,
    /// Sus etiquetas, con las que le da su carpeta.
    pub tags: Vec<String>,
    /// «SFTP» o «FTP».
    pub protocol: &'static str,
    pub favorite: bool,
    /// Puesto entre las últimas conexiones (0, la última).
    pub recent: Option<usize>,
}

/// El panel izquierdo cuando enseña otro servidor.
pub(super) struct LeftHost {
    pub(super) pane: RemotePane,
    pub(super) state: SftpState,
    pub(super) host: PaneHost,
}

/// El selector del panel izquierdo, abierto.
#[derive(Default)]
pub(super) struct HostPicker {
    filter: String,
    focused: bool,
    /// Por qué se ha abierto (copiar a otro servidor), si no es a mano.
    note: Option<String>,
}

/// Lo que se elige en el selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeftChoice {
    Local,
    Host(Uuid),
}

/// Lo que se arrastra de un panel a otro.
#[derive(Debug, Clone)]
pub(super) struct PaneDrag {
    pub(super) from: Place,
    pub(super) names: Vec<String>,
}

/// Última carpeta que se vio de cada equipo en el panel izquierdo (mientras
/// dura la aplicación): al volver a elegirlo, se abre ahí.
static LAST_FOLDERS: Mutex<Vec<(Uuid, String)>> = Mutex::new(Vec::new());
const MAX_LAST_FOLDERS: usize = 64;

fn remember_folder(id: Uuid, path: &str) {
    let mut last = LAST_FOLDERS.lock().unwrap_or_else(|e| e.into_inner());
    last.retain(|(other, _)| *other != id);
    last.insert(0, (id, path.to_string()));
    last.truncate(MAX_LAST_FOLDERS);
}

fn last_folder(id: Uuid) -> Option<String> {
    let last = LAST_FOLDERS.lock().unwrap_or_else(|e| e.into_inner());
    last.iter()
        .find(|(other, _)| *other == id)
        .map(|(_, path)| path.clone())
}

/// El equipo con el que no se ha podido por sus algoritmos SSH, con la
/// conexión ya cerrada.
fn refused(state: &SftpState, client: &SftpClient) -> Option<Refused> {
    match state {
        SftpState::Closed(_) => client.algorithms.refused(),
        _ => None,
    }
}

/// La cabecera de un panel, para lo que tiene que caber en ella
/// ([`chrome::header_name`]).
pub(super) fn header_id(ui: &egui::Ui, place: Place) -> egui::Id {
    ui.make_persistent_id(("header", place as usize))
}

/// Un botón con aspecto de desplegable: el texto y un triángulo a la
/// derecha.
fn dropdown(ui: &mut egui::Ui, text: RichText) -> egui::Response {
    let response = ui.add(egui::Button::new(text).right_text("   ").truncate());
    let rect = response.rect;
    let center = egui::pos2(rect.right() - 10.0, rect.center().y);
    let size = 3.5;
    let color = ui.visuals().widgets.style(&response).fg_stroke.color;
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            center + egui::vec2(-size, -size * 0.6),
            center + egui::vec2(size, -size * 0.6),
            center + egui::vec2(0.0, size * 0.8),
        ],
        color,
        egui::Stroke::NONE,
    ));
    response
}

impl SftpView {
    pub(super) fn pane(&self, place: Place) -> Option<&RemotePane> {
        match place {
            Place::Right => Some(&self.remote),
            Place::Left => self.left.as_deref().map(|left| &left.pane),
            Place::Local => None,
        }
    }

    pub(super) fn pane_mut(&mut self, place: Place) -> Option<&mut RemotePane> {
        match place {
            Place::Right => Some(&mut self.remote),
            Place::Left => self.left.as_deref_mut().map(|left| &mut left.pane),
            Place::Local => None,
        }
    }

    /// Lo que enseña el panel izquierdo.
    pub(super) fn left_place(&self) -> Place {
        if self.left.is_some() {
            Place::Left
        } else {
            Place::Local
        }
    }

    /// La conexión de ese panel está lista.
    pub(super) fn place_ready(&self, place: Place) -> bool {
        match place {
            Place::Right => self.state == SftpState::Ready,
            Place::Left => self
                .left
                .as_ref()
                .is_some_and(|left| left.state == SftpState::Ready),
            Place::Local => true,
        }
    }

    /// Cómo se nombra lo que enseña un panel (el nombre de verdad: al
    /// pintarlo se tapa, véase [`crate::mask`]).
    pub(super) fn place_name(&self, place: Place) -> String {
        match place {
            Place::Local => tr("Este equipo").to_string(),
            Place::Left => self
                .left
                .as_ref()
                .map(|left| left.host.name.clone())
                .unwrap_or_default(),
            Place::Right if self.host.is_empty() => tr("el servidor").to_string(),
            Place::Right => self.host.clone(),
        }
    }

    /// Equipo guardado que enseña el panel izquierdo, si enseña uno.
    pub fn left_session(&self) -> Option<Uuid> {
        self.left.as_ref().map(|left| left.host.id)
    }

    /// Los dos paneles enseñan el mismo equipo guardado: son dos conexiones
    /// al mismo servidor, así que una misma ruta es el mismo sitio.
    pub(super) fn same_host(&self) -> bool {
        match (self.left_session(), self.right_session) {
            (Some(left), Some(right)) => left == right,
            _ => false,
        }
    }

    /// Nombre del equipo del panel izquierdo, si enseña uno.
    pub fn left_name(&self) -> Option<&str> {
        self.left.as_ref().map(|left| left.host.name.as_str())
    }

    /// Texto emergente de la pestaña cuando enseña dos servidores.
    pub fn tab_hint(&self) -> Option<String> {
        let left = self.left.as_ref()?;
        let right = match (self.host.is_empty(), self.host_detail.is_empty()) {
            (true, _) => tr("el servidor").to_string(),
            (false, true) => self.host.clone(),
            (false, false) => format!("{} ({})", self.host, self.host_detail),
        };
        // (Con el modo presentación, tapados: véase `crate::mask`.)
        let right = crate::mask::names(&right).into_owned();
        Some(trf!(
            "Izquierda: {left} ({detail}, {protocol})\nDerecha: {right}\nArrastra para \
             cambiarla de sitio; doble clic para renombrarla",
            left = crate::mask::names(&left.host.name),
            detail = crate::mask::target(&left.host.detail),
            protocol = left.host.protocol,
            right
        ))
    }

    /// Equipos para el selector del panel izquierdo (respuesta de la
    /// aplicación a [`super::Requests::left_hosts`]).
    pub fn offer_hosts(&mut self, hosts: Vec<PaneHost>) {
        self.hosts = Some(hosts);
    }

    /// Abre el selector del panel izquierdo.
    pub(super) fn open_host_picker(&mut self, note: Option<String>) {
        if self.dialog.is_some() {
            return;
        }
        self.requests.left_hosts = true;
        self.dialog = Some(Dialog::Hosts(Box::new(HostPicker {
            note,
            ..HostPicker::default()
        })));
    }

    /// Lo elegido en el selector.
    pub(super) fn choose_left(&mut self, choice: LeftChoice) {
        match choice {
            LeftChoice::Local => self.close_left(),
            LeftChoice::Host(id) if self.left_session() == Some(id) => {
                // El mismo: si se había caído, se vuelve a conectar.
                if matches!(
                    self.left.as_ref().map(|l| &l.state),
                    Some(SftpState::Closed(_))
                ) {
                    self.requests.open_left = Some(id);
                }
            }
            LeftChoice::Host(id) => self.requests.open_left = Some(id),
        }
    }

    /// Pone en el panel izquierdo otro servidor, con la conexión que abre
    /// la aplicación. Empieza en `start_dir` o, si no se da, en la última
    /// carpeta que se vio de ese equipo (o en la inicial).
    pub fn attach_left(&mut self, client: SftpClient, host: PaneHost, start_dir: Option<String>) {
        self.close_left();
        let mut pane = RemotePane::new(client);
        pane.start_dir = start_dir.or_else(|| last_folder(host.id));
        self.left = Some(Box::new(LeftHost {
            pane,
            state: SftpState::Connecting(tr("Conectando…").into()),
            host,
        }));
        self.bookmarks.left.clear();
        self.requests.title_changed = true;
    }

    /// La aplicación no ha podido conectar el panel izquierdo.
    pub fn left_failed(&mut self, error: String) {
        self.message = Some(super::Notice::new(error, true));
    }

    /// Transferencias en marcha que dependen del panel izquierdo.
    fn left_transfers(&self) -> Vec<(u64, Place)> {
        self.transfers
            .iter()
            .filter(|t| matches!(t.state, TransferState::Running))
            .filter(|t| t.runner == Place::Left || t.kind == TransferKind::ToLeft)
            .map(|t| (t.id, t.runner))
            .collect()
    }

    /// Vuelve a enseñar este equipo a la izquierda: la conexión con el otro
    /// servidor se cierra y lo que se copiaba con él se cancela.
    pub(super) fn close_left(&mut self) {
        let Some(left) = self.left.take() else {
            return;
        };
        for (id, runner) in self.left_transfers() {
            let client = match runner {
                Place::Left => &left.pane.client,
                _ => &self.remote.client,
            };
            let _ = client.cmd.send(SftpCmd::Cancel(id));
        }
        // (Las preguntas de esas copias ya no tienen a quién contestar.)
        if !left.pane.path.is_empty() {
            remember_folder(left.host.id, &left.pane.path);
        }
        self.bookmarks.left.clear();
        self.bookmarks.left_locked = None;
        self.requests.title_changed = true;
    }

    /// Ha llegado una carpeta del panel izquierdo: se recuerda.
    pub(super) fn left_listed(&mut self) {
        if let Some(left) = &self.left {
            remember_folder(left.host.id, &left.pane.path);
        }
    }

    /// Lleva lo seleccionado (`names`) de un panel al otro: subir, descargar
    /// o, entre dos servidores, copiar de uno a otro. Va a la carpeta que se
    /// ve en el panel de destino.
    pub(super) fn transfer_from(&mut self, from: Place, names: Vec<String>) {
        self.transfer_into(from, &DropSpot::Pane, names);
    }

    /// Lo mismo, pero dentro de la carpeta sobre la que se ha soltado
    /// (`spot`), si se ha soltado encima de una.
    pub(super) fn transfer_into(&mut self, from: Place, spot: &DropSpot, names: Vec<String>) {
        if names.is_empty() {
            return;
        }
        match (from, self.left_place()) {
            (Place::Local, _) => {
                let (local_dir, remote_dir) =
                    (self.local_path.clone(), spot.remote(&self.remote.path));
                self.request_transfer_in(true, names, local_dir, remote_dir);
            }
            (Place::Right, Place::Local) => {
                let (local_dir, remote_dir) =
                    (spot.local(&self.local_path), self.remote.path.clone());
                self.request_transfer_in(false, names, local_dir, remote_dir);
            }
            (Place::Right, _) => self.copy_between(Place::Right, Place::Left, spot, names),
            (Place::Left, _) => self.copy_between(Place::Left, Place::Right, spot, names),
        }
    }

    /// Copia de un servidor al otro, a la carpeta que se ve en el destino o,
    /// si se ha soltado encima de una de su lista, dentro de ella. La hace
    /// la tarea del origen, sobre el sistema de ficheros que le presta la
    /// del destino.
    pub(super) fn copy_between(
        &mut self,
        from: Place,
        to: Place,
        spot: &DropSpot,
        names: Vec<String>,
    ) {
        if !self.place_ready(from) || !self.place_ready(to) {
            self.message = Some(super::Notice::new(
                tr("Los dos servidores tienen que estar conectados para copiar").to_string(),
                true,
            ));
            return;
        }
        let (Some(source), Some(dest)) = (self.pane(from), self.pane(to)) else {
            return;
        };
        let source_dir = source.path.clone();
        let sources: Vec<String> = names.iter().map(|n| join_remote(&source_dir, n)).collect();
        let dest_dir = spot.remote(&dest.path);
        // Los dos paneles enseñan el mismo servidor: copiar una carpeta
        // dentro de sí misma (o de una subcarpeta suya) no terminaría nunca.
        if self.same_host()
            && let Some(no) = drop::self_copy(&source_dir, &names, &dest_dir)
        {
            self.message = Some(super::Notice::new(no.text(), true));
            return;
        }
        let (reply, fs) = oneshot::channel();
        if let Some(dest) = self.pane(to) {
            let _ = dest.client.cmd.send(SftpCmd::ShareFs(reply));
        }
        let host = self.place_name(to);
        let id = self.new_id();
        let label = match &names[..] {
            [name] => trf!("{name} ➡ {host}", name, host),
            many => trf!("{n} elementos ➡ {host}", n = many.len(), host),
        };
        let kind = if to == Place::Left {
            TransferKind::ToLeft
        } else {
            TransferKind::ToRight
        };
        let mut row = TransferRow::new(id, kind, label, id);
        row.runner = from;
        self.transfers.push(row);
        if let Some(source) = self.pane(from) {
            let _ = source.client.cmd.send(SftpCmd::CopyRemote {
                id,
                sources,
                target: RemoteTarget::Fs(fs),
                dest_dir,
                host,
                on_conflict: OnConflict::Ask,
            });
        }
    }

    /// El botón de la cabecera del panel izquierdo (`header`): qué enseña, y
    /// al pulsarlo, el selector.
    pub(super) fn left_selector(&mut self, ui: &mut egui::Ui, header: egui::Id) {
        let text = match &self.left {
            Some(left) => format!("🖧 {}", crate::mask::names(&left.host.name)),
            None => format!("🖥 {}", tr("Este equipo")),
        };
        let hint = match &self.left {
            Some(left) => trf!(
                "{detail} · {protocol}. Pulsa para volver a este equipo o elegir otro servidor",
                detail = crate::mask::target(&left.host.detail),
                protocol = left.host.protocol
            ),
            None => tr(
                "Pulsa para enseñar aquí otro servidor guardado y copiar entre los dos \
                 servidores",
            )
            .to_string(),
        };
        // (El nombre de un servidor puede ser largo: la pestaña lo dice
        // entero.)
        let selector =
            chrome::header_name(ui, header, |ui| dropdown(ui, RichText::new(text).strong()));
        if selector.on_hover_text(hint).clicked() {
            self.open_host_picker(None);
        }
        notes_view::tab_button(ui, self.left_session());
    }

    /// Con qué equipo no se ha podido conectar la pestaña porque no hay
    /// algoritmos SSH en común (véase [`crate::old_algorithms`]).
    pub fn refused(&self) -> Option<Refused> {
        refused(&self.state, &self.remote.client)
    }

    /// Lo mismo, el panel izquierdo.
    pub fn left_refused(&self) -> Option<Refused> {
        let left = self.left.as_ref()?;
        refused(&left.state, &left.pane.client)
    }

    /// Lo que cuentan de sus algoritmos las conexiones de los dos paneles.
    pub fn algorithms(&self) -> Vec<&Notes> {
        let left = self.left.as_ref().map(|left| &left.pane.client.algorithms);
        let right = &self.remote.client.algorithms;
        std::iter::once(right).chain(left).collect()
    }

    /// El panel izquierdo con un servidor que aún no está listo: conectando
    /// o con la conexión cerrada.
    pub(super) fn left_status_ui(&mut self, ui: &mut egui::Ui) -> bool {
        // (Si ya se ha visto algo suyo, se sigue viendo: véase `outage`.)
        let Some(left) = self.left.as_ref().filter(|left| !left.pane.known()) else {
            return false;
        };
        let mut retry = false;
        let mut back = false;
        match &left.state {
            SftpState::Ready => return false,
            SftpState::Connecting(status) => {
                let status = status.clone();
                let header = header_id(ui, Place::Left);
                ui.horizontal(|ui| self.left_selector(ui, header));
                ui.separator();
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    ui.spinner();
                    ui.label(crate::mask::message(&status));
                    if ui.button(tr("Cancelar")).clicked() {
                        back = true;
                    }
                });
            }
            SftpState::Closed(error) => {
                let error = error.clone();
                let header = header_id(ui, Place::Left);
                ui.horizontal(|ui| self.left_selector(ui, header));
                ui.separator();
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    match error {
                        Some(e) => {
                            ui.colored_label(
                                ui.visuals().error_fg_color,
                                trf!(
                                    "Conexión cerrada: {error}",
                                    error = crate::mask::message(&e)
                                ),
                            );
                        }
                        None => {
                            ui.label(tr("Conexión cerrada."));
                        }
                    }
                    ui.add_space(6.0);
                    if ui.button(tr("⟳ Reconectar")).clicked() {
                        retry = true;
                    }
                    if ui
                        .button(format!("🖥 {}", tr("Volver a este equipo")))
                        .clicked()
                    {
                        back = true;
                    }
                });
            }
        }
        if retry && let Some(id) = self.left_session() {
            self.requests.open_left = Some(id);
        }
        if back {
            self.close_left();
        }
        true
    }

    /// El selector: este equipo o un equipo guardado, con búsqueda; los
    /// favoritos y los últimos usados, arriba. `Some(..)` al elegir y
    /// `Some(None)` al cancelar.
    pub(super) fn host_picker_ui(
        &self,
        ui: &mut egui::Ui,
        picker: &mut HostPicker,
    ) -> Option<Option<LeftChoice>> {
        ui.heading(tr("Panel izquierdo"));
        if let Some(note) = &picker.note {
            ui.label(RichText::new(crate::mask::names(note)).strong());
        }
        ui.label(
            RichText::new(tr(
                "Este equipo u otro servidor guardado. Entre dos servidores, lo que pases de \
                 un panel a otro se copia de servidor a servidor, a través de este equipo.",
            ))
            .weak(),
        );
        let running = self.left_transfers().len();
        if running > 0 {
            ui.colored_label(
                crate::theme::warn_color(),
                trf!(
                    "Hay copias en marcha con el servidor de la izquierda ({n}): si cambias, \
                     se cancelan.",
                    n = running
                ),
            );
        }
        let field = ui.add(
            egui::TextEdit::singleline(&mut picker.filter)
                .hint_text(tr("🔍 Equipo o #etiqueta…"))
                .desired_width(f32::INFINITY),
        );
        if !picker.focused {
            field.request_focus();
            picker.focused = true;
        }
        // (Con el foco en una de las etiquetas que se ofrecen, Intro es para
        // ella.)
        let enter = crate::ui::modal::pressed(ui, egui::Key::Enter)
            && (field.lost_focus() || ui.memory(|m| m.focused().is_none()));
        let hosts = self.hosts.as_deref().unwrap_or_default();
        completions_ui(ui, field.id, &mut picker.filter, || {
            tags::distinct(hosts.iter().flat_map(|h| h.tags.iter().map(String::as_str)))
        });
        // La misma búsqueda que en el árbol. (Las notas se buscan aparte, que
        // esto se hace en cada fotograma y pueden ser largas.)
        let noted = tree_look_view::searched(ui.ctx(), &picker.filter).unwrap_or_default();
        let query = Query::parse(&picker.filter);
        let matches = |host: &PaneHost| {
            query.is_empty()
                || query.finds(&Searchable::new(
                    [host.name.as_str(), &host.detail],
                    host.tags.iter().map(String::as_str),
                ))
        };
        let mut chosen = None;
        let current = self.left_session();
        egui::ScrollArea::vertical()
            .id_salt("sftp_left_hosts")
            .max_height(320.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let this = format!("🖥 {}", tr("Este equipo"));
                if query.finds(&Searchable::new([this.as_str()], []))
                    && ui.selectable_label(current.is_none(), this).clicked()
                {
                    chosen = Some(LeftChoice::Local);
                }
                let Some(hosts) = &self.hosts else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak(tr("Leyendo los equipos guardados…"));
                    });
                    return;
                };
                let in_notes = |h: &PaneHost| !matches(h) && noted.only_in_notes(h.id);
                let shown: Vec<&PaneHost> =
                    hosts.iter().filter(|h| matches(h) || in_notes(h)).collect();
                if enter
                    && !query.is_empty()
                    && let Some(first) = shown.first()
                {
                    chosen = Some(LeftChoice::Host(first.id));
                }
                let mut row = |ui: &mut egui::Ui, host: &PaneHost| {
                    let resp = ui
                        .horizontal(|ui| {
                            // (Se busca por los nombres de verdad y se
                            // enseñan tapados: véase `crate::mask`.)
                            let resp = ui.selectable_label(
                                current == Some(host.id),
                                format!("🖧 {}", crate::mask::names(&host.name)),
                            );
                            let target = crate::mask::target(&host.detail);
                            // (Una etiqueta puede llevar el nombre de un
                            // cliente: con el modo presentación, no sale.)
                            let tags = if crate::mask::on() {
                                String::new()
                            } else {
                                tags::label(&host.tags)
                            };
                            let mut detail = vec![
                                notes_view::found_by_notes(in_notes(host)),
                                &target,
                                &tags,
                                host.protocol,
                            ];
                            detail.retain(|part| !part.is_empty());
                            let detail = RichText::new(detail.join(" · ")).weak();
                            ui.add(egui::Label::new(detail).truncate());
                            resp
                        })
                        .inner;
                    if resp.clicked() {
                        chosen = Some(LeftChoice::Host(host.id));
                    }
                };
                if query.is_empty() {
                    let favorites: Vec<&PaneHost> =
                        shown.iter().copied().filter(|h| h.favorite).collect();
                    let mut recents: Vec<&PaneHost> = shown
                        .iter()
                        .copied()
                        .filter(|h| h.recent.is_some())
                        .collect();
                    recents.sort_by_key(|h| h.recent);
                    for (title, list) in [
                        (tr("⭐ Favoritos"), favorites),
                        (tr("🕘 Recientes"), recents),
                        (tr("Todos los equipos"), shown.clone()),
                    ] {
                        if list.is_empty() {
                            continue;
                        }
                        ui.add_space(4.0);
                        ui.label(RichText::new(title).strong());
                        for host in list {
                            row(ui, host);
                        }
                    }
                } else {
                    for host in &shown {
                        row(ui, host);
                    }
                }
                if hosts.is_empty() {
                    ui.weak(tr("No hay equipos SSH, SFTP ni FTP guardados."));
                } else if shown.is_empty() {
                    ui.weak(tr("Ningún equipo coincide."));
                }
            });
        ui.add_space(4.0);
        let mut outcome = chosen.map(Some);
        if ui.button(tr("Cancelar")).clicked() {
            outcome = Some(None);
        }
        outcome
    }
}
